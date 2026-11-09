use argon2::{
    Argon2, PasswordHasher, PasswordVerifier,
    password_hash::{PasswordHash, SaltString},
};
use axum::{
    Json, Router,
    extract::{
        DefaultBodyLimit, Multipart, Path, Request, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt};
use lettre::{
    AsyncSmtpTransport, AsyncTransport, Tokio1Executor,
    transport::smtp::authentication::Credentials,
};
use loro::{ExportMode, LoroDoc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    io::Cursor,
    sync::{Arc, Mutex},
};
use tokio::sync::broadcast;
use tower_http::services::{ServeDir, ServeFile};

mod operations;
use operations::*;
mod collaboration;
use collaboration::merge;
mod accounts;
mod mcp;
mod membership;
mod provisional;
mod signup;
mod workflow;

const SESSION_SECONDS: i64 = 60 * 60 * 24 * 7;
const INVITE_SECONDS: i64 = 60 * 60 * 48;
const VERIFY_SECONDS: i64 = 60 * 15;
const MAX_UPLOAD: usize = 8 * 1024 * 1024;
const MAX_TEXT: usize = 2 * 1024 * 1024;
const MIN_PASSWORD: usize = 12;
const MAX_PASSWORD_BYTES: usize = 256;
const MAX_FIELD_CHARACTERS: usize = 200;
const AVATAR_SIZE: u32 = 128;
const MAX_IMAGE_DIMENSION: u32 = 8192;
const MAX_IMAGE_DECODE_BYTES: u64 = 128 * 1024 * 1024;
const WS_CHANNEL_CAPACITY: usize = 128;
const WS_HEARTBEAT_SECONDS: u64 = 30;
const RATE_WINDOW_MS: i64 = 60_000;
const AUTH_REQUESTS_PER_WINDOW: u32 = 30;
const EMAIL_REQUESTS_PER_WINDOW: u32 = 3;
const MAX_RATE_KEYS: usize = 10_000;
const CSP: &str = "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'";
type AppResult<T> = Result<T, AppError>;
#[derive(Debug)]
struct AppError(StatusCode, String);
impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":self.1}))).into_response()
    }
}
impl From<rusqlite::Error> for AppError {
    fn from(e: rusqlite::Error) -> Self {
        tracing::error!(%e, "database error");
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            "データの処理に失敗しました".into(),
        )
    }
}
fn bad(s: &str) -> AppError {
    AppError(StatusCode::BAD_REQUEST, s.into())
}
fn forbidden() -> AppError {
    AppError(StatusCode::FORBIDDEN, "アクセス権限がありません".into())
}
fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}
fn secret() -> String {
    format!("{}{}", id(), id())
}
fn digest(s: &str) -> String {
    format!("{:x}", Sha256::digest(s.as_bytes()))
}
fn env(k: &str, default: &str) -> String {
    std::env::var(k).unwrap_or_else(|_| default.into())
}
fn text(v: &Value, k: &str) -> AppResult<String> {
    let s = v[k].as_str().unwrap_or("").trim();
    if s.is_empty() || s.chars().count() > MAX_FIELD_CHARACTERS {
        return Err(bad("入力は1〜200文字で指定してください"));
    }
    Ok(s.into())
}
fn email(s: String) -> AppResult<String> {
    if !s.contains('@') || s.contains(['\r', '\n', ' ']) {
        Err(bad("メールアドレスが不正です"))
    } else {
        Ok(s.to_lowercase())
    }
}
fn password(s: &str) -> AppResult<String> {
    if s.len() < MIN_PASSWORD || s.len() > MAX_PASSWORD_BYTES {
        return Err(bad("パスワードは12〜256バイトで指定してください"));
    }
    Argon2::default()
        .hash_password(s.as_bytes(), &SaltString::generate(&mut rand_core::OsRng))
        .map(|h| h.to_string())
        .map_err(|_| bad("パスワードを処理できません"))
}
#[derive(Clone, Serialize, Deserialize)]
struct User {
    id: String,
    name: String,
    email: String,
    admin: bool,
}
#[derive(Clone)]
struct App {
    db: Arc<Mutex<Connection>>,
    rooms: Arc<Mutex<HashMap<String, broadcast::Sender<Value>>>>,
    presence: Arc<Mutex<HashMap<String, HashMap<String, User>>>>,
    cursors: Arc<Mutex<HashMap<String, HashMap<String, Value>>>>,
    rates: Arc<Mutex<HashMap<String, (i64, u32)>>>,
}
impl App {
    fn throttle(&self, key: String, maximum: u32) -> AppResult<()> {
        let mut rates = self.rates.lock().unwrap();
        let time = now();
        rates.retain(|_, (started, _)| time - *started < RATE_WINDOW_MS);
        if rates.len() >= MAX_RATE_KEYS && !rates.contains_key(&key) {
            return Err(AppError(
                StatusCode::TOO_MANY_REQUESTS,
                "しばらく待ってからお試しください".into(),
            ));
        }
        let entry = rates.entry(key).or_insert((time, 0));
        entry.1 += 1;
        if entry.1 > maximum {
            return Err(AppError(
                StatusCode::TOO_MANY_REQUESTS,
                "操作が多すぎます。1分後にお試しください".into(),
            ));
        }
        Ok(())
    }
    fn db(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.db.lock().expect("database mutex")
    }
    fn room(&self, s: &str) -> broadcast::Sender<Value> {
        self.rooms
            .lock()
            .unwrap()
            .entry(s.into())
            .or_insert_with(|| broadcast::channel(WS_CHANNEL_CAPACITY).0)
            .clone()
    }
    fn presence(&self, s: &str) -> Value {
        let p = self.presence.lock().unwrap();
        let mut users: Vec<User> = p
            .get(s)
            .map(|p| p.values().cloned().collect())
            .unwrap_or_default();
        users.sort_by(|a, b| a.id.cmp(&b.id));
        users.dedup_by(|a, b| a.id == b.id);
        json!({"type":"presence","users":users})
    }
}
fn current(app: &App, h: &HeaderMap) -> AppResult<User> {
    let cookie = h
        .get(header::COOKIE)
        .and_then(|x| x.to_str().ok())
        .unwrap_or("");
    let token = cookie
        .split(';')
        .find_map(|x| x.trim().strip_prefix("session="));
    let Some(token) = token else {
        return Err(AppError(
            StatusCode::UNAUTHORIZED,
            "ログインしてください".into(),
        ));
    };
    app.db().query_row("SELECT u.id,u.name,u.email,u.admin FROM users u JOIN sessions s ON s.user_id=u.id WHERE s.token=? AND s.expires>?",params![digest(token),now()],|r|Ok(User{id:r.get(0)?,name:r.get(1)?,email:r.get(2)?,admin:r.get(3)?})).optional()?.ok_or(AppError(StatusCode::UNAUTHORIZED,"ログインしてください".into()))
}
fn member(db: &Connection, p: &str, u: &User) -> AppResult<()> {
    if !db.query_row(
        "SELECT EXISTS(SELECT 1 FROM members WHERE project_id=? AND user_id=?)",
        params![p, u.id],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(forbidden());
    }
    Ok(())
}
fn spec_project(db: &Connection, s: &str, u: &User) -> AppResult<String> {
    let p = db
        .query_row("SELECT project_id FROM specs WHERE id=?", [s], |r| {
            r.get::<_, String>(0)
        })
        .optional()?
        .ok_or(AppError(StatusCode::NOT_FOUND, "仕様書がありません".into()))?;
    member(db, &p, u)?;
    Ok(p)
}
fn dev_project(db: &Connection, s: &str, u: &User) -> AppResult<String> {
    let p = db
        .query_row("SELECT project_id FROM developments WHERE id=?", [s], |r| {
            r.get::<_, String>(0)
        })
        .optional()?
        .ok_or(bad("開発がありません"))?;
    member(db, &p, u)?;
    Ok(p)
}
// Keep changes newer than every recorded application, including edits in the same millisecond.
fn next_spec_timestamp(db: &Connection, sid: &str, previous: i64) -> AppResult<i64> {
    let applied: Option<i64> = db.query_row(
        "SELECT max(applied) FROM development_specs WHERE spec_id=?",
        [sid],
        |row| row.get(0),
    )?;
    Ok(now().max(previous + 1).max(applied.unwrap_or(0) + 1))
}
fn admin(u: &User) -> AppResult<()> {
    if u.admin { Ok(()) } else { Err(forbidden()) }
}
fn list(db: &Connection, sql: &str, args: &[&dyn rusqlite::ToSql]) -> AppResult<Vec<Value>> {
    let mut stmt = db.prepare(sql)?;
    let names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let rows = stmt.query_map(args, |r| {
        let mut o = serde_json::Map::new();
        for (i, n) in names.iter().enumerate() {
            use rusqlite::types::ValueRef;
            let v = match r.get_ref(i)? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(n) => json!(n),
                ValueRef::Real(n) => json!(n),
                ValueRef::Text(s) => json!(String::from_utf8_lossy(s)),
                ValueRef::Blob(_) => Value::Null,
            };
            o.insert(n.clone(), v);
        }
        Ok(Value::Object(o))
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}
async fn origin_guard(State(app): State<App>, req: Request, next: Next) -> Response {
    if req.uri().path() == "/api/login"
        || req.uri().path() == "/api/reset"
        || req.uri().path() == "/api/tokens"
        || req.uri().path() == "/api/signup"
    {
        let ip = req
            .extensions()
            .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
            .map(|v| v.0.ip().to_string())
            .unwrap_or_else(|| "local".into());
        if let Err(e) = app.throttle(format!("auth:{ip}"), AUTH_REQUESTS_PER_WINDOW) {
            return e.into_response();
        }
    }
    let unsafe_method = !matches!(req.method().as_str(), "GET" | "HEAD" | "OPTIONS");
    let websocket = req.headers().contains_key(header::UPGRADE);
    if unsafe_method || websocket {
        if let Some(origin) = req
            .headers()
            .get(header::ORIGIN)
            .and_then(|v| v.to_str().ok())
        {
            let expected = env("PUBLIC_URL", "http://localhost:8080");
            if origin != expected.trim_end_matches('/') {
                return forbidden().into_response();
            }
        } else if websocket {
            return forbidden().into_response();
        }
    }
    next.run(req).await
}
async fn me(State(a): State<App>, h: HeaderMap) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    let account_id: Option<String> =
        a.db()
            .query_row("SELECT account_id FROM users WHERE id=?", [&u.id], |r| {
                r.get(0)
            })?;
    let mut result = json!(u);
    result["account_id"] = json!(account_id);
    Ok(Json(result))
}
async fn login(State(a): State<App>, Json(v): Json<Value>) -> AppResult<Response> {
    let e = email(text(&v, "email")?)?;
    let p = v["password"].as_str().unwrap_or("");
    if p.len() > MAX_PASSWORD_BYTES {
        return Err(bad("認証に失敗しました"));
    }
    let row = a
        .db()
        .query_row("SELECT id,password FROM users WHERE email=?", [e], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .optional()?;
    let Some((uid, hash)) = row else {
        return Err(bad("メールアドレスまたはパスワードが違います"));
    };
    if Argon2::default()
        .verify_password(
            p.as_bytes(),
            &PasswordHash::new(&hash).map_err(|_| bad("認証に失敗しました"))?,
        )
        .is_err()
    {
        return Err(bad("メールアドレスまたはパスワードが違います"));
    }
    let token = secret();
    a.db()
        .execute("DELETE FROM sessions WHERE expires<?", [now()])?;
    a.db().execute(
        "INSERT INTO sessions VALUES(?,?,?)",
        params![digest(&token), uid, now() + SESSION_SECONDS * 1000],
    )?;
    let secure = if env("COOKIE_SECURE", "false") == "true" {
        "; Secure"
    } else {
        ""
    };
    Ok(([(header::SET_COOKIE,format!("session={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={SESSION_SECONDS}{secure}"))],Json(json!({"ok":true}))).into_response())
}
async fn logout(State(a): State<App>, h: HeaderMap) -> AppResult<Response> {
    let u = current(&a, &h)?;
    a.db()
        .execute("DELETE FROM sessions WHERE user_id=?", [u.id])?;
    Ok((
        [(
            header::SET_COOKIE,
            "session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0",
        )],
        Json(json!({"ok":true})),
    )
        .into_response())
}
async fn send_mail(to: &str, subject: &str, body: String) -> AppResult<()> {
    let from = env("SMTP_FROM", "specdesk@example.com");
    let message = lettre::Message::builder()
        .from(from.parse().map_err(|_| bad("SMTP_FROMが不正です"))?)
        .to(to.parse().map_err(|_| bad("メールアドレスが不正です"))?)
        .subject(subject)
        .body(body)
        .map_err(|_| bad("メール作成に失敗しました"))?;
    let host = env("SMTP_HOST", "localhost");
    let port = env("SMTP_PORT", "1025")
        .parse()
        .map_err(|_| bad("SMTP_PORTが不正です"))?;
    let mut builder = if port == 465 {
        AsyncSmtpTransport::<Tokio1Executor>::relay(&host).map_err(|_| bad("SMTP設定が不正です"))?
    } else if port == 587 {
        AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&host)
            .map_err(|_| bad("SMTP設定が不正です"))?
    } else {
        AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&host)
    }
    .port(port);
    let username = env("SMTP_USERNAME", "");
    if !username.is_empty() {
        builder = builder.credentials(Credentials::new(username, env("SMTP_PASSWORD", "")));
    }
    builder.build().send(message).await.map_err(|e| {
        tracing::error!(%e,"mail failed");
        AppError(
            StatusCode::BAD_GATEWAY,
            "メールを送信できませんでした。SMTP設定を確認してください".into(),
        )
    })?;
    Ok(())
}
async fn issue(
    a: &App,
    kind: &str,
    uid: Option<&str>,
    e: &str,
    seconds: i64,
    path: &str,
) -> AppResult<()> {
    a.throttle(format!("mail:{e}"), EMAIL_REQUESTS_PER_WINDOW)?;
    let raw = secret();
    a.db().execute(
        "INSERT INTO tokens VALUES(?,?,?,?,?)",
        params![digest(&raw), kind, uid, e, now() + seconds * 1000],
    )?;
    let result = send_mail(
        e,
        "SpecDesk 確認用リンク",
        format!(
            "次のURLを開いて手続きを完了してください。\n{}/{path}?token={raw}\n有効期限: {}分",
            env("PUBLIC_URL", "http://localhost:8080"),
            seconds / 60
        ),
    )
    .await;
    if result.is_err() {
        a.db()
            .execute("DELETE FROM tokens WHERE token=?", [digest(&raw)])?;
    }
    result
}
async fn reset_request(State(a): State<App>, Json(v): Json<Value>) -> AppResult<Json<Value>> {
    let e = email(text(&v, "email")?)?;
    let uid = a
        .db()
        .query_row("SELECT id FROM users WHERE email=?", [&e], |r| {
            r.get::<_, String>(0)
        })
        .optional()?;
    if let Some(uid) = uid {
        issue(&a, "reset", Some(&uid), &e, VERIFY_SECONDS, "reset").await?;
    }
    Ok(Json(json!({"ok":true})))
}
async fn token_info(State(a): State<App>, Path(token): Path<String>) -> AppResult<Json<Value>> {
    token_info_with_signup(&a, &token, signup::enabled())
}
fn token_info_with_signup(a: &App, token: &str, allowed: bool) -> AppResult<Json<Value>> {
    let db = a.db();
    let (kind, e) = db
        .query_row(
            "SELECT kind,email FROM tokens WHERE token=? AND expires>?",
            params![digest(token), now()],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
        .ok_or(bad("リンクは無効または期限切れです"))?;
    signup::check_token(&kind, allowed)?;
    Ok(Json(json!({"kind":kind,"email":e})))
}
async fn consume_token(State(a): State<App>, Json(v): Json<Value>) -> AppResult<Json<Value>> {
    consume_token_with_signup(a, v, signup::enabled()).await
}
async fn consume_token_with_signup(a: App, v: Value, allowed: bool) -> AppResult<Json<Value>> {
    let token = text(&v, "token")?;
    let mut db = a.db();
    let tx = db.transaction()?;
    let (kind, uid, e) = tx
        .query_row(
            "SELECT kind,user_id,email FROM tokens WHERE token=? AND expires>?",
            params![digest(&token), now()],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?
        .ok_or(bad("リンクは無効または期限切れです"))?;
    signup::check_token(&kind, allowed)?;
    match kind.as_str() {
        "invite" | "signup" => {
            let name = text(&v, "name")?;
            let account_id = accounts::validate(&v["account_id"])?;
            accounts::available(&tx, &account_id, None)?;
            let hash = password(v["password"].as_str().unwrap_or(""))?;
            if tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM users WHERE email=?)",
                [&e],
                |r| r.get::<_, bool>(0),
            )? {
                return Err(bad("登録済みのメールアドレスです"));
            }
            tx.execute(
                "INSERT INTO users(id,name,email,password,account_id) VALUES(?,?,?,?,?)",
                params![id(), name, e, hash, account_id],
            )?;
            tx.execute(
                "DELETE FROM tokens WHERE email=? AND kind IN ('invite','signup')",
                [&e],
            )?;
        }
        "reset" => {
            let hash = password(v["password"].as_str().unwrap_or(""))?;
            tx.execute("UPDATE users SET password=? WHERE id=?", params![hash, uid])?;
            tx.execute("DELETE FROM sessions WHERE user_id=?", [&uid])?;
            tx.execute(
                "DELETE FROM tokens WHERE user_id=? AND kind='reset'",
                [&uid],
            )?;
        }
        "email" => {
            if tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM users WHERE email=?)",
                [&e],
                |r| r.get::<_, bool>(0),
            )? {
                return Err(bad("登録済みのメールアドレスです"));
            }
            tx.execute("UPDATE users SET email=? WHERE id=?", params![e, uid])?;
            tx.execute("DELETE FROM tokens WHERE user_id=? AND kind='email'", [uid])?;
        }
        _ => return Err(bad("リンクが不正です")),
    }
    tx.execute("DELETE FROM tokens WHERE token=?", [digest(&token)])?;
    tx.commit()?;
    Ok(Json(json!({"ok":true})))
}
async fn settings(
    State(a): State<App>,
    h: HeaderMap,
    Json(v): Json<Value>,
) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    let name = text(&v, "name")?;
    let e = email(text(&v, "email")?)?;
    let hash = if let Some(p) = v["password"].as_str().filter(|p| !p.is_empty()) {
        Some(password(p)?)
    } else {
        None
    };
    {
        let mut db = a.db();
        let tx = db.transaction()?;
        let old: Option<String> =
            tx.query_row("SELECT account_id FROM users WHERE id=?", [&u.id], |r| {
                r.get(0)
            })?;
        let account_id = if v.get("account_id").is_some() {
            let value = accounts::validate(&v["account_id"])?;
            if old.as_deref() != Some(&value) && v["confirm_account_id_change"] != true {
                return Err(bad("IDの変更には警告の確認が必要です"));
            }
            accounts::available(&tx, &value, Some(&u.id))?;
            Some(value)
        } else {
            old
        };
        tx.execute(
            "UPDATE users SET name=?,account_id=? WHERE id=?",
            params![name, account_id, u.id],
        )?;
        if let Some(hash) = hash {
            tx.execute(
                "UPDATE users SET password=? WHERE id=?",
                params![hash, u.id],
            )?;
            tx.execute("DELETE FROM sessions WHERE user_id=?", [&u.id])?;
        }
        tx.commit()?;
    }
    if e != u.email {
        issue(&a, "email", Some(&u.id), &e, VERIFY_SECONDS, "verify").await?;
    }
    Ok(Json(json!({"email_pending":e!=u.email})))
}
fn normalized_image(bytes: &[u8], avatar: bool) -> AppResult<Vec<u8>> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| bad("画像を読み込めません"))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
    limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
    limits.max_alloc = Some(MAX_IMAGE_DECODE_BYTES);
    reader.limits(limits);
    let img = reader
        .decode()
        .map_err(|_| bad("PNG・JPEG・GIF・WebP画像を指定してください"))?;
    let img = if avatar {
        img.resize_to_fill(
            AVATAR_SIZE,
            AVATAR_SIZE,
            image::imageops::FilterType::Lanczos3,
        )
    } else {
        img
    };
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .map_err(|_| bad("画像変換に失敗しました"))?;
    Ok(out.into_inner())
}
async fn avatar_upload(
    State(a): State<App>,
    h: HeaderMap,
    mut form: Multipart,
) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    let field = form
        .next_field()
        .await
        .map_err(|_| bad("アップロードに失敗しました"))?
        .ok_or(bad("画像が必要です"))?;
    let bytes = field.bytes().await.map_err(|_| bad("画像が大きすぎます"))?;
    let bytes = normalized_image(&bytes, true)?;
    a.db()
        .execute("UPDATE users SET avatar=? WHERE id=?", params![bytes, u.id])?;
    Ok(Json(json!({"ok":true})))
}
async fn avatar(
    State(a): State<App>,
    h: HeaderMap,
    Path(uid): Path<String>,
) -> AppResult<Response> {
    current(&a, &h)?;
    let bytes = a
        .db()
        .query_row("SELECT avatar FROM users WHERE id=?", [&uid], |r| {
            r.get::<_, Option<Vec<u8>>>(0)
        })
        .optional()?
        .ok_or(bad("ユーザがありません"))?;
    if let Some(bytes) = bytes {
        return Ok((
            [
                (header::CONTENT_TYPE, "image/png"),
                (header::CACHE_CONTROL, "private, no-cache"),
            ],
            bytes,
        )
            .into_response());
    }
    let hash = Sha256::digest(uid.as_bytes());
    let color = format!("#{:02x}{:02x}{:02x}", hash[0] / 2, hash[1] / 2, hash[2] / 2);
    let mut svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 5 5'><path fill='#edf3ef' d='M0 0h5v5H0z'/><g fill='{color}'>"
    );
    for y in 0..5 {
        for x in 0..3 {
            if hash[3 + y * 3 + x] % 2 == 0 {
                svg += &format!("<path d='M{x} {y}h1v1h-1z'/>");
                if x < 2 {
                    svg += &format!("<path d='M{} {y}h1v1h-1z'/>", 4 - x);
                }
            }
        }
    }
    svg += "</g></svg>";
    Ok((
        [
            (header::CONTENT_TYPE, "image/svg+xml"),
            (header::CACHE_CONTROL, "private, no-cache"),
        ],
        svg,
    )
        .into_response())
}
async fn projects(State(a): State<App>, h: HeaderMap) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    Ok(Json(json!(list(
        &a.db(),
        "SELECT p.id,p.name FROM projects p JOIN members m ON m.project_id=p.id WHERE m.user_id=? ORDER BY p.name",
        &[&u.id]
    )?)))
}
async fn project_create(
    State(a): State<App>,
    h: HeaderMap,
    Json(v): Json<Value>,
) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    let name = text(&v, "name")?;
    let pid = id();
    let mut db = a.db();
    let tx = db.transaction()?;
    tx.execute("INSERT INTO projects VALUES(?,?)", params![pid, name])?;
    tx.execute("INSERT INTO members VALUES(?,?)", params![pid, u.id])?;
    tx.execute(
        "INSERT INTO project_managers VALUES(?,?)",
        params![pid, u.id],
    )?;
    tx.commit()?;
    Ok(Json(json!({"id":pid})))
}
async fn project(
    State(a): State<App>,
    h: HeaderMap,
    Path(pid): Path<String>,
) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    let db = a.db();
    member(&db, &pid, &u)?;
    let name = db.query_row("SELECT name FROM projects WHERE id=?", [&pid], |r| {
        r.get::<_, String>(0)
    })?;
    let specs = list(
        &db,
        "SELECT id,title,updated FROM specs WHERE project_id=? AND id NOT IN (SELECT spec_id FROM provisional_specs) ORDER BY updated DESC,id",
        &[&pid],
    )?;
    let developments = list(
        &db,
        "SELECT id,name,updated FROM developments WHERE project_id=? ORDER BY updated DESC,id",
        &[&pid],
    )?;
    let members = membership::members(&db, &pid)?;
    let mut result = workflow::overview(&db, &pid, None)?;
    result["id"] = json!(pid);
    result["name"] = json!(name);
    result["specs"] = json!(specs);
    result["developments"] = json!(developments);
    result["members"] = json!(members);
    result["can_manage_members"] = json!(membership::is_manager(&db, &pid, &u.id)?);
    Ok(Json(result))
}
async fn users(State(a): State<App>, h: HeaderMap) -> AppResult<Json<Value>> {
    current(&a, &h)?;
    Ok(Json(json!(list(
        &a.db(),
        "SELECT id,name,account_id FROM users ORDER BY name",
        &[]
    )?)))
}
async fn admin_users(State(a): State<App>, h: HeaderMap) -> AppResult<Json<Value>> {
    admin(&current(&a, &h)?)?;
    Ok(Json(json!(list(
        &a.db(),
        "SELECT id,name,account_id,email,admin FROM users ORDER BY name",
        &[]
    )?)))
}
async fn add_members(
    State(a): State<App>,
    h: HeaderMap,
    Path(pid): Path<String>,
    Json(v): Json<Value>,
) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    let ids = v["users"]
        .as_array()
        .filter(|ids| !ids.is_empty())
        .ok_or(bad("ユーザを選択してください"))?;
    let mut db = a.db();
    membership::require_manager(&db, &pid, &u)?;
    let tx = db.transaction()?;
    for uid in ids {
        let uid = uid.as_str().ok_or(bad("ユーザが不正です"))?;
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM users WHERE id=?)",
            [uid],
            |r| r.get(0),
        )?;
        if !exists {
            return Err(bad("ユーザがありません"));
        }
        tx.execute(
            "INSERT OR IGNORE INTO members VALUES(?,?)",
            params![pid, uid],
        )?;
    }
    tx.commit()?;
    Ok(Json(json!({"ok":true})))
}
async fn spec_create(
    State(a): State<App>,
    h: HeaderMap,
    Path(pid): Path<String>,
) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    let db = a.db();
    member(&db, &pid, &u)?;
    let sid = id();
    let doc = LoroDoc::new();
    let snapshot = doc
        .export(ExportMode::Snapshot)
        .map_err(|_| bad("共同編集データを作成できません"))?;
    db.execute(
        "INSERT INTO specs(id,project_id,title,snapshot,updated) VALUES(?,?,?,?,?)",
        params![sid, pid, "無題の仕様書", snapshot, now()],
    )?;
    Ok(Json(json!({"id":sid})))
}
async fn spec(
    State(a): State<App>,
    h: HeaderMap,
    Path(sid): Path<String>,
) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    let db = a.db();
    spec_project(&db, &sid, &u)?;
    let mut specs = list(
        &db,
        "SELECT s.id,s.project_id,s.title,s.body,s.updated,p.name AS project_name FROM specs s JOIN projects p ON p.id=s.project_id WHERE s.id=?",
        &[&sid],
    )?;
    let assets = list(
        &db,
        "SELECT id,name FROM assets WHERE spec_id=? ORDER BY rowid",
        &[&sid],
    )?;
    specs[0]["assets"] = json!(assets);
    specs[0]["development_id"] = json!(provisional::development(&db, &sid)?);
    specs[0]["read_only"] = json!(provisional::locked(&db, &sid)?);
    Ok(Json(specs.remove(0)))
}
async fn spec_title(
    State(a): State<App>,
    h: HeaderMap,
    Path(sid): Path<String>,
    Json(v): Json<Value>,
) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    let title = text(&v, "title")?;
    let mut db = a.db();
    spec_project(&db, &sid, &u)?;
    let tx = db.transaction()?;
    provisional::writable(&tx, &sid)?;
    let (old, body) = tx.query_row("SELECT title,body FROM specs WHERE id=?", [&sid], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    if title != old {
        collaboration::close_units(&tx, &sid)?;
        let mut t = now();
        if provisional::development(&tx, &sid)?.is_some() {
            let updated: i64 =
                tx.query_row("SELECT updated FROM specs WHERE id=?", [&sid], |r| r.get(0))?;
            let updated = next_spec_timestamp(&tx, &sid, updated)?;
            t = updated;
            tx.execute(
                "UPDATE specs SET title=?,updated=? WHERE id=?",
                params![title, updated, sid],
            )?;
        } else {
            tx.execute("UPDATE specs SET title=? WHERE id=?", params![title, sid])?;
        }
        tx.execute(
            "INSERT INTO revisions VALUES(?,?,?,?,?,?,?,?)",
            params![id(), sid, u.id, u.name, title, body, body, t],
        )?;
    }
    tx.commit()?;
    let _ = a.room(&sid).send(json!({"type":"title","title":title}));
    Ok(Json(json!({"ok":true})))
}
async fn history(
    State(a): State<App>,
    h: HeaderMap,
    Path(sid): Path<String>,
) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    let db = a.db();
    spec_project(&db, &sid, &u)?;
    Ok(Json(collaboration::history(&db, &sid)?))
}
async fn upload(
    State(a): State<App>,
    h: HeaderMap,
    Path(sid): Path<String>,
    mut form: Multipart,
) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    spec_project(&a.db(), &sid, &u)?;
    let field = form
        .next_field()
        .await
        .map_err(|_| bad("アップロードに失敗しました"))?
        .ok_or(bad("画像が必要です"))?;
    let name = field
        .file_name()
        .unwrap_or("image.png")
        .chars()
        .take(200)
        .collect::<String>();
    let bytes = field.bytes().await.map_err(|_| bad("画像が大きすぎます"))?;
    let bytes = normalized_image(&bytes, false)?;
    let aid = id();
    let db = a.db();
    spec_project(&db, &sid, &u)?;
    provisional::writable(&db, &sid)?;
    db.execute(
        "INSERT INTO assets VALUES(?,?,?,?)",
        params![aid, sid, name, bytes],
    )?;
    Ok(Json(
        json!({"id":aid,"name":name,"url":format!("/api/assets/{aid}")}),
    ))
}
async fn asset(State(a): State<App>, h: HeaderMap, Path(aid): Path<String>) -> AppResult<Response> {
    let u = current(&a, &h)?;
    let db = a.db();
    let (sid, bytes) = db
        .query_row("SELECT spec_id,bytes FROM assets WHERE id=?", [aid], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
        })
        .optional()?
        .ok_or(bad("画像がありません"))?;
    spec_project(&db, &sid, &u)?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "private, no-cache"),
        ],
        bytes,
    )
        .into_response())
}
async fn asset_delete(
    State(a): State<App>,
    h: HeaderMap,
    Path(aid): Path<String>,
) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    let db = a.db();
    let sid = db
        .query_row("SELECT spec_id FROM assets WHERE id=?", [&aid], |r| {
            r.get::<_, String>(0)
        })
        .optional()?
        .ok_or(bad("画像がありません"))?;
    spec_project(&db, &sid, &u)?;
    provisional::writable(&db, &sid)?;
    db.execute("DELETE FROM assets WHERE id=?", [aid])?;
    Ok(Json(json!({"ok":true})))
}
fn add_specs(db: &Connection, did: &str, pid: &str, v: &Value) -> AppResult<()> {
    let specs = v["specs"]
        .as_array()
        .filter(|s| !s.is_empty())
        .ok_or(bad("仕様書を1個以上選択してください"))?;
    for s in specs {
        let sid = s.as_str().ok_or(bad("仕様書が不正です"))?;
        let exists = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM specs WHERE id=? AND project_id=? AND id NOT IN (SELECT spec_id FROM provisional_specs))",
            params![sid, pid],
            |r| r.get::<_, bool>(0),
        )?;
        if !exists {
            return Err(bad("別プロジェクトの仕様書は追加できません"));
        }
        db.execute(
            "INSERT OR IGNORE INTO development_specs VALUES(?,?,NULL)",
            params![did, sid],
        )?;
    }
    Ok(())
}
async fn dev_create(
    State(a): State<App>,
    h: HeaderMap,
    Path(pid): Path<String>,
    Json(v): Json<Value>,
) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    let name = text(&v, "name")?;
    let mut db = a.db();
    member(&db, &pid, &u)?;
    let tx = db.transaction()?;
    let did = id();
    tx.execute(
        "INSERT INTO developments VALUES(?,?,?,?)",
        params![did, pid, name, now()],
    )?;
    add_specs(&tx, &did, &pid, &v)?;
    tx.commit()?;
    Ok(Json(json!({"id":did})))
}
async fn development(
    State(a): State<App>,
    h: HeaderMap,
    Path(did): Path<String>,
) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    let db = a.db();
    let pid = dev_project(&db, &did, &u)?;
    let mut devs = list(&db, "SELECT * FROM developments WHERE id=?", &[&did])?;
    let overview = workflow::overview(&db, &pid, Some(&did))?;
    devs[0]["implementations"] = overview["implementations"].clone();
    devs[0]["reviews"] = overview["reviews"].clone();
    devs[0]["workers"] = json!(workflow::worker_list(&db, &did)?);
    devs[0]["provisional_specs"] = json!(provisional::list_specs(&db, &did)?);
    devs[0]["specs"] = json!(list(
        &db,
        "SELECT s.id,s.title,s.updated,ds.applied FROM specs s JOIN development_specs ds ON ds.spec_id=s.id WHERE ds.development_id=? ORDER BY s.updated DESC,s.id",
        &[&did]
    )?);
    Ok(Json(devs.remove(0)))
}
async fn dev_add(
    State(a): State<App>,
    h: HeaderMap,
    Path(did): Path<String>,
    Json(v): Json<Value>,
) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    let mut db = a.db();
    let pid = dev_project(&db, &did, &u)?;
    let tx = db.transaction()?;
    add_specs(&tx, &did, &pid, &v)?;
    tx.execute(
        "UPDATE developments SET updated=? WHERE id=?",
        params![now(), did],
    )?;
    tx.commit()?;
    Ok(Json(json!({"ok":true})))
}
async fn dev_apply(
    State(a): State<App>,
    h: HeaderMap,
    Path(did): Path<String>,
) -> AppResult<Json<Value>> {
    workflow::start(State(a), h, Path(did)).await
}
async fn invite(
    State(a): State<App>,
    h: HeaderMap,
    Json(v): Json<Value>,
) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    admin(&u)?;
    let e = email(text(&v, "email")?)?;
    if a.db().query_row(
        "SELECT EXISTS(SELECT 1 FROM users WHERE email=?)",
        [&e],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(bad("登録済みです"));
    }
    issue(&a, "invite", None, &e, INVITE_SECONDS, "register").await?;
    Ok(Json(json!({"ok":true})))
}
async fn user_manage(
    State(a): State<App>,
    h: HeaderMap,
    Path(uid): Path<String>,
    Json(v): Json<Value>,
) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    admin(&u)?;
    if uid == u.id {
        return Err(bad("自分自身の削除・管理者権限剥奪はできません"));
    }
    let mut db = a.db();
    let tx = db.transaction()?;
    if v["delete"] == true {
        let orphan=tx.query_row("SELECT EXISTS(SELECT 1 FROM members m WHERE m.user_id=? AND (SELECT count(*) FROM members n WHERE n.project_id=m.project_id)=1)",[&uid],|r|r.get::<_,bool>(0))?;
        if orphan {
            return Err(bad(
                "唯一のプロジェクトメンバーは削除できません。先に別メンバーを追加してください",
            ));
        }
        let sole_manager: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM project_managers pm WHERE pm.user_id=? AND (SELECT count(*) FROM project_managers n WHERE n.project_id=pm.project_id)=1)", [&uid], |r|r.get(0))?;
        if sole_manager {
            return Err(bad(
                "唯一の管理メンバーは削除できません。先に別の管理メンバーを指定してください",
            ));
        }
        tx.execute("DELETE FROM users WHERE id=?", [uid])?;
    } else {
        let admin = v["admin"].as_bool().ok_or(bad("権限指定が不正です"))?;
        tx.execute("UPDATE users SET admin=? WHERE id=?", params![admin, uid])?;
    }
    tx.commit()?;
    Ok(Json(json!({"ok":true})))
}
async fn presence(
    State(a): State<App>,
    h: HeaderMap,
    Path(pid): Path<String>,
) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    let db = a.db();
    member(&db, &pid, &u)?;
    let ids = list(&db, "SELECT id FROM specs WHERE project_id=?", &[&pid])?;
    let mut result = serde_json::Map::new();
    for s in ids {
        let sid = s["id"].as_str().unwrap();
        result.insert(sid.into(), a.presence(sid)["users"].clone());
    }
    Ok(Json(Value::Object(result)))
}
async fn ws(
    State(a): State<App>,
    h: HeaderMap,
    Path(sid): Path<String>,
    upgrade: WebSocketUpgrade,
) -> AppResult<Response> {
    let u = current(&a, &h)?;
    spec_project(&a.db(), &sid, &u)?;
    Ok(upgrade
        .max_message_size(MAX_TEXT * 4)
        .on_upgrade(move |socket| socket_loop(a, h, sid, u, socket)))
}
async fn socket_loop(a: App, h: HeaderMap, sid: String, u: User, socket: WebSocket) {
    let room = a.room(&sid);
    let mut rx = room.subscribe();
    let cid = id();
    let (mut out, mut input) = socket.split();
    if out
        .send(Message::Text(
            json!({"type":"hello","client_id":cid}).to_string().into(),
        ))
        .await
        .is_err()
    {
        return;
    }
    let initial = collaboration::initial_state(&a, &sid);
    if let Ok(data) = initial {
        let access = provisional::locked(&a.db(), &sid).unwrap_or(true);
        if out
            .send(Message::Text(
                json!({"type":"access","read_only":access})
                    .to_string()
                    .into(),
            ))
            .await
            .is_err()
        {
            return;
        }
        if out
            .send(Message::Text(data.to_string().into()))
            .await
            .is_err()
        {
            return;
        }
    } else {
        return;
    }
    a.presence
        .lock()
        .unwrap()
        .entry(sid.clone())
        .or_default()
        .insert(cid.clone(), u.clone());
    let _ = room.send(a.presence(&sid));
    let _ = room.send(collaboration::cursors_message(&a, &sid));
    let mut interval = tokio::time::interval(std::time::Duration::from_secs(WS_HEARTBEAT_SECONDS));
    loop {
        tokio::select! {
            msg = input.next() => {
                match msg {
                    Some(Ok(Message::Text(text))) => {
                        let result = (|| {
                            let user = current(&a, &h)?;
                            let value: Value = serde_json::from_str(&text).map_err(|_| bad("メッセージが不正です"))?;
                            if value["type"] == "cursor" {
                                collaboration::update_cursor(&a,&sid,&cid,&user,&value)
                            } else {
                                merge(&a, &sid, &user, value["data"].as_str().ok_or(bad("データが必要です"))?)
                            }
                        })();
                        match result {
                            Ok(value) => { let _ = room.send(value); }
                            Err(error) => {
                                let _ = out.send(Message::Text(json!({"type":"error","message":error.1}).to_string().into())).await;
                                break;
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                }
            }
            msg = rx.recv() => {
                if current(&a, &h).is_err() || spec_project(&a.db(), &sid, &u).is_err() { break; }
                match msg {
                    Ok(value) => {
                        if out.send(Message::Text(value.to_string().into())).await.is_err() { break; }
                    }
                    Err(_) => break,
                }
            }
            _ = interval.tick() => {
                if current(&a, &h).is_err() || spec_project(&a.db(), &sid, &u).is_err() { break; }
                if out.send(Message::Ping(Vec::new().into())).await.is_err() { break; }
                let _ = room.send(collaboration::cursors_message(&a,&sid));
            }
        }
    }
    {
        let mut p = a.presence.lock().unwrap();
        if let Some(users) = p.get_mut(&sid) {
            users.remove(&cid);
            if users.is_empty() {
                p.remove(&sid);
            }
        }
    }
    let _ = room.send(a.presence(&sid));
    {
        let mut cursors = a.cursors.lock().unwrap();
        if let Some(room) = cursors.get_mut(&sid) {
            room.remove(&cid);
            if room.is_empty() {
                cursors.remove(&sid);
            }
        }
    }
    let _ = room.send(collaboration::cursors_message(&a, &sid));
}
#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(env("RUST_LOG", "specdesk=info,tower_http=info"))
        .init();
    let path = env("DATABASE_PATH", "data/specdesk.db");
    if let Some(parent) = std::path::Path::new(&path)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent).expect("create data directory");
    }
    let mut db = Connection::open(path).expect("open database");
    db.execute_batch(include_str!("schema.sql"))
        .expect("initialize schema");
    accounts::initialize(&mut db).expect("initialize account IDs");
    membership::initialize(&db).expect("initialize project managers");
    workflow::initialize_workers(&mut db).expect("initialize worker permissions and events");
    if db
        .query_row("SELECT count(*) FROM users", [], |r| r.get::<_, i64>(0))
        .unwrap()
        == 0
    {
        let e =
            email(std::env::var("INITIAL_ADMIN_EMAIL").expect("INITIAL_ADMIN_EMAIL is required"))
                .expect("valid initial email");
        let hash = password(
            &std::env::var("INITIAL_ADMIN_PASSWORD").expect("INITIAL_ADMIN_PASSWORD is required"),
        )
        .expect("initial password must be at least 12 bytes");
        db.execute(
            "INSERT INTO users(id,name,email,password,admin,account_id) VALUES(?,?,?,?,1,?)",
            params![
                id(),
                env("INITIAL_ADMIN_NAME", "管理者"),
                e,
                hash,
                accounts::validate(&json!(env("INITIAL_ADMIN_ID", "admin")))
                    .expect("valid initial account ID")
            ],
        )
        .unwrap();
    }
    let a = App {
        db: Arc::new(Mutex::new(db)),
        rooms: Default::default(),
        presence: Default::default(),
        cursors: Default::default(),
        rates: Default::default(),
    };
    let api = Router::new()
        .route("/me", get(me).put(settings))
        .route("/me/avatar", post(avatar_upload))
        .route("/login", post(login))
        .route("/auth/config", get(signup::config))
        .route("/signup", post(signup::request))
        .route("/logout", post(logout))
        .route("/reset", post(reset_request))
        .route("/tokens/{token}", get(token_info))
        .route("/tokens", post(consume_token))
        .route("/users", get(users))
        .route("/users/{id}/avatar", get(avatar))
        .route("/admin/invite", post(invite))
        .route("/admin/users", get(admin_users))
        .route("/admin/users/{id}", post(user_manage))
        .route("/projects", get(projects).post(project_create))
        .route("/projects/{id}", get(project))
        .route(
            "/projects/{id}/members",
            get(membership::management).post(add_members),
        )
        .route(
            "/projects/{id}/members/{user_id}",
            axum::routing::put(membership::set_role).delete(membership::remove),
        )
        .route("/projects/{id}/presence", get(presence))
        .route("/projects/{id}/specs", post(spec_create))
        .route("/projects/{id}/developments", post(dev_create))
        .route("/specs/{id}", get(spec).put(spec_title).delete(spec_delete))
        .route("/specs/{id}/references", get(spec_references))
        .route("/specs/{id}/history", get(history))
        .route("/specs/{id}/assets", post(upload))
        .route("/specs/{id}/ws", get(ws))
        .route("/assets/{id}", get(asset).delete(asset_delete))
        .route(
            "/developments/{id}",
            get(development)
                .put(development_rename)
                .delete(development_delete),
        )
        .route(
            "/developments/{id}/specs/{sid}",
            axum::routing::delete(development_remove_spec),
        )
        .route("/developments/{id}/specs", post(dev_add))
        .route("/developments/{id}/apply", post(dev_apply))
        .route("/developments/{id}/workers", post(workflow::worker_create))
        .route(
            "/developments/{id}/workers/{wid}",
            axum::routing::delete(workflow::worker_revoke).put(workflow::worker_update),
        )
        .route("/worker/development", get(workflow::worker_development))
        .route(
            "/implementations/{id}/completion-diff",
            get(workflow::completion_diff),
        )
        .route(
            "/implementations/{id}/end-assets/{aid}",
            get(workflow::end_asset),
        )
        .route(
            "/developments/{id}/provisional-specs",
            get(provisional::user_list).post(provisional::user_create),
        )
        .route(
            "/worker/provisional-specs",
            get(provisional::worker_list).post(provisional::worker_create),
        )
        .route(
            "/worker/provisional-specs/{id}",
            get(provisional::worker_get)
                .put(provisional::worker_update)
                .delete(provisional::worker_delete),
        )
        .route(
            "/worker/provisional-specs/{id}/history",
            get(provisional::worker_history),
        )
        .route(
            "/worker/events",
            get(workflow::worker_events).layer(
                tower_http::set_header::SetResponseHeaderLayer::if_not_present(
                    header::CACHE_CONTROL,
                    axum::http::HeaderValue::from_static("private, no-store"),
                ),
            ),
        )
        .route("/worker/specs/{id}", get(workflow::worker_spec))
        .route("/worker/assets/{id}", get(workflow::worker_asset))
        .route("/implementations/{id}", get(workflow::implementation))
        .route(
            "/implementations/{id}/diff",
            get(workflow::implementation_diff),
        )
        .route("/implementations/{id}/complete", post(workflow::complete))
        .route(
            "/implementations/{id}/reviews",
            post(workflow::review_create).layer(DefaultBodyLimit::max(workflow::REVIEW_BODY_LIMIT)),
        )
        .route(
            "/implementations/{id}/assets/{aid}",
            get(workflow::implementation_asset),
        )
        .route("/reviews", get(workflow::pending_reviews))
        .route("/reviews/{id}", get(workflow::review))
        .route(
            "/reviews/{id}/comments",
            post(workflow::review_answer).layer(DefaultBodyLimit::max(workflow::REVIEW_BODY_LIMIT)),
        )
        .route("/review-files/{id}", get(workflow::review_file))
        .route(
            "/mcp",
            post(mcp::handle)
                .get(mcp::unsupported)
                .delete(mcp::unsupported)
                .layer(DefaultBodyLimit::max(workflow::REVIEW_BODY_LIMIT)),
        )
        .fallback(|| async {
            (
                StatusCode::NOT_FOUND,
                Json(json!({"error":"APIがありません"})),
            )
        });
    let static_path = env("STATIC_PATH", "../frontend/dist");
    let app = Router::new()
        .nest("/api", api)
        .route("/health", get(|| async { "ok" }))
        .fallback_service(
            ServeDir::new(&static_path)
                .fallback(ServeFile::new(format!("{static_path}/index.html"))),
        )
        .layer(DefaultBodyLimit::max(MAX_UPLOAD))
        .layer(middleware::from_fn_with_state(a.clone(), origin_guard))
        .layer(
            tower_http::set_header::SetResponseHeaderLayer::if_not_present(
                header::X_CONTENT_TYPE_OPTIONS,
                axum::http::HeaderValue::from_static("nosniff"),
            ),
        )
        .layer(
            tower_http::set_header::SetResponseHeaderLayer::if_not_present(
                header::CONTENT_SECURITY_POLICY,
                axum::http::HeaderValue::from_static(CSP),
            ),
        )
        .layer(
            tower_http::set_header::SetResponseHeaderLayer::if_not_present(
                header::REFERRER_POLICY,
                axum::http::HeaderValue::from_static("no-referrer"),
            ),
        )
        .with_state(a);
    let address = env("BIND_ADDRESS", "127.0.0.1:8080");
    let listener = tokio::net::TcpListener::bind(&address)
        .await
        .expect("bind server");
    tracing::info!(%address,"SpecDesk started");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await
    .unwrap();
}

#[cfg(test)]
mod token_tests;

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> (App, User, String) {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("schema.sql")).unwrap();
        let u = User {
            id: id(),
            name: "テスト".into(),
            email: "test@example.com".into(),
            admin: true,
        };
        db.execute(
            "INSERT INTO users(id,name,email,password,admin) VALUES(?,?,?,?,1)",
            params![u.id, u.name, u.email, "test"],
        )
        .unwrap();
        let p = id();
        db.execute("INSERT INTO projects VALUES(?,?)", params![p, "テスト"])
            .unwrap();
        db.execute("INSERT INTO members VALUES(?,?)", params![p, u.id])
            .unwrap();
        (
            App {
                db: Arc::new(Mutex::new(db)),
                rooms: Default::default(),
                presence: Default::default(),
                cursors: Default::default(),
                rates: Default::default(),
            },
            u,
            p,
        )
    }
    #[test]
    fn password_policy() {
        assert!(password("short").is_err());
        let h = password("valid-password-123!").unwrap();
        assert!(
            Argon2::default()
                .verify_password(b"valid-password-123!", &PasswordHash::new(&h).unwrap())
                .is_ok()
        );
    }
    #[test]
    fn membership_is_required() {
        let (a, mut u, p) = setup();
        assert!(member(&a.db(), &p, &u).is_ok());
        u.id = id();
        assert!(member(&a.db(), &p, &u).is_err());
    }
    #[test]
    fn cross_project_references_rejected() {
        let (a, _, p) = setup();
        let db = a.db();
        assert!(add_specs(&db, "dev", &p, &json!({"specs":["missing"]})).is_err());
        assert!(add_specs(&db, "dev", &p, &json!({"specs":[]})).is_err());
    }
    #[test]
    fn edits_are_newer_than_recorded_applications() {
        let (app, user, project) = setup();
        let doc = LoroDoc::new();
        let sid = id();
        let did = id();
        let applied = now() + 1000;
        {
            let db = app.db();
            db.execute(
                "INSERT INTO specs VALUES(?,?,?,?,?,?)",
                params![
                    sid,
                    project,
                    "仕様",
                    "",
                    doc.export(ExportMode::Snapshot).unwrap(),
                    now()
                ],
            )
            .unwrap();
            db.execute(
                "INSERT INTO developments VALUES(?,?,?,?)",
                params![did, project, "開発", now()],
            )
            .unwrap();
            db.execute(
                "INSERT INTO development_specs VALUES(?,?,?)",
                params![did, sid, applied],
            )
            .unwrap();
        }
        doc.get_text("content").insert(0, "変更").unwrap();
        doc.commit();
        merge(
            &app,
            &sid,
            &user,
            &STANDARD.encode(doc.export(ExportMode::Snapshot).unwrap()),
        )
        .unwrap();
        let updated: i64 = app
            .db()
            .query_row("SELECT updated FROM specs WHERE id=?", [sid], |row| {
                row.get(0)
            })
            .unwrap();
        assert!(updated > applied);
    }
    #[test]
    fn loro_merge_persists_history() {
        let (a, u, p) = setup();
        let d = LoroDoc::new();
        let sid = id();
        a.db()
            .execute(
                "INSERT INTO specs VALUES(?,?,?,?,?,?)",
                params![
                    sid,
                    p,
                    "仕様",
                    "",
                    d.export(ExportMode::Snapshot).unwrap(),
                    now()
                ],
            )
            .unwrap();
        d.get_text("content").insert(0, "# hello").unwrap();
        d.commit();
        merge(
            &a,
            &sid,
            &u,
            &STANDARD.encode(d.export(ExportMode::Snapshot).unwrap()),
        )
        .unwrap();
        let db = a.db();
        assert_eq!(
            db.query_row("SELECT body FROM specs WHERE id=?", [sid], |r| r
                .get::<_, String>(0))
                .unwrap(),
            "# hello"
        );
        assert_eq!(
            db.query_row("SELECT count(*) FROM revisions", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
    }
}
