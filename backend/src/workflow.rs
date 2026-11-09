use super::*;

mod diff;
mod events;
mod worker_access;
pub(super) use events::events as worker_events;
pub(super) use worker_access::{
    initialize as initialize_workers, permissions as worker_permissions, update as worker_update,
};
#[cfg(test)]
mod tests;
pub(super) use diff::implementation_diff;
pub(super) use diff::{completion_diff, end_asset};

const MAX_REVIEW_FILES: usize = 10;
const MAX_REVIEW_BYTES: usize = 5 * 1024 * 1024;
// Includes Base64 expansion and worst-case JSON escaping of a 2MiB body.
pub(super) const REVIEW_BODY_LIMIT: usize = 20 * 1024 * 1024;

fn conflict(message: &str) -> AppError {
    AppError(StatusCode::CONFLICT, message.into())
}
fn missing() -> AppError {
    AppError(StatusCode::NOT_FOUND, "対象がありません".into())
}

// A supplied bearer token must be valid; never fall back to a cookie on failure.
pub(super) fn worker(app: &App, headers: &HeaderMap) -> AppResult<(String, String, String)> {
    let key = headers
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .filter(|key| key.len() <= 256)
        .ok_or(AppError(
            StatusCode::UNAUTHORIZED,
            "有効なAPIキーが必要です".into(),
        ))?;
    app.db()
        .query_row(
            "SELECT id,development_id,name FROM workers WHERE key_hash=? AND revoked IS NULL",
            [digest(key)],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .ok_or(AppError(
            StatusCode::UNAUTHORIZED,
            "APIキーが無効です".into(),
        ))
}
fn actor(app: &App, headers: &HeaderMap, did: &str) -> AppResult<String> {
    if headers.contains_key(header::AUTHORIZATION) {
        let (_, development, name) = worker(app, headers)?;
        if development != did {
            return Err(forbidden());
        }
        Ok(name)
    } else {
        let user = current(app, headers)?;
        dev_project(&app.db(), did, &user)?;
        Ok(user.name)
    }
}
fn implementation_dev(db: &Connection, iid: &str) -> AppResult<String> {
    db.query_row(
        "SELECT development_id FROM implementations WHERE id=?",
        [iid],
        |r| r.get(0),
    )
    .optional()?
    .ok_or(missing())
}
fn request_dev(db: &Connection, rid: &str) -> AppResult<String> {
    db.query_row("SELECT i.development_id FROM review_requests r JOIN implementations i ON i.id=r.implementation_id WHERE r.id=?",[rid],|r|r.get(0)).optional()?.ok_or(missing())
}
pub(super) fn overview(db: &Connection, pid: &str, did: Option<&str>) -> AppResult<Value> {
    let implementations = list(
        db,
        "SELECT i.*,d.name AS development_name FROM implementations i JOIN developments d ON d.id=i.development_id WHERE d.project_id=? AND (? IS NULL OR d.id=?) ORDER BY i.started DESC,i.id",
        &[&pid, &did, &did],
    )?;
    let reviews = list(
        db,
        "SELECT r.id,r.implementation_id,r.title,r.status,r.created,r.created_by,i.development_id,d.name AS development_name FROM review_requests r JOIN implementations i ON i.id=r.implementation_id JOIN developments d ON d.id=i.development_id WHERE d.project_id=? AND (? IS NULL OR d.id=?) AND r.status='open' ORDER BY r.created,r.id",
        &[&pid, &did, &did],
    )?;
    Ok(json!({"implementations":implementations,"reviews":reviews}))
}
pub(super) fn worker_list(db: &Connection, did: &str) -> AppResult<Vec<Value>> {
    let mut rows = list(
        db,
        "SELECT id,name,created,revoked,permissions FROM workers WHERE development_id=? ORDER BY created DESC,id",
        &[&did],
    )?;
    for row in &mut rows {
        row["permissions"] = serde_json::from_str(row["permissions"].as_str().unwrap_or("[]"))
            .map_err(|_| forbidden())?;
    }
    Ok(rows)
}

pub(super) async fn pending_reviews(
    State(app): State<App>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    let user = current(&app, &headers)?;
    Ok(Json(json!(list(
        &app.db(),
        "SELECT r.id,r.implementation_id,r.title,r.status,r.created,r.created_by,i.development_id,d.name AS development_name,p.id AS project_id,p.name AS project_name FROM review_requests r JOIN implementations i ON i.id=r.implementation_id JOIN developments d ON d.id=i.development_id JOIN projects p ON p.id=d.project_id JOIN members m ON m.project_id=p.id WHERE m.user_id=? AND r.status='open' AND i.status='in_progress' ORDER BY r.created,r.id",
        &[&user.id]
    )?)))
}

pub(super) async fn start(
    State(app): State<App>,
    headers: HeaderMap,
    Path(did): Path<String>,
) -> AppResult<Json<Value>> {
    let user = current(&app, &headers)?;
    let mut db = app.db();
    let tx = db.transaction()?;
    dev_project(&tx, &did, &user)?;
    let active: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM implementations WHERE development_id=? AND status='in_progress')",[&did],|r|r.get(0))?;
    if active {
        return Err(conflict(
            "進行中の実装があります。完了後に次の反映作業を開始してください",
        ));
    }
    let latest: Option<i64> = tx.query_row("SELECT max(s.updated) FROM specs s JOIN development_specs ds ON ds.spec_id=s.id WHERE ds.development_id=?",[&did],|r|r.get(0))?;
    let provisional_updated: Option<i64> = tx.query_row("SELECT max(s.updated) FROM specs s JOIN provisional_specs p ON p.spec_id=s.id WHERE p.development_id=?",[&did],|r|r.get(0))?;
    let started = now()
        .max(latest.ok_or(bad("仕様書が必要です"))?)
        .max(provisional_updated.unwrap_or(0));
    let iid = id();
    tx.execute(
        "INSERT INTO implementations VALUES(?,?,'in_progress',?,NULL,?,NULL)",
        params![iid, did, started, user.name],
    )?;
    tx.execute("INSERT INTO implementation_specs SELECT ?,s.id,s.title,s.body,s.updated FROM specs s JOIN development_specs ds ON ds.spec_id=s.id WHERE ds.development_id=?",params![iid,did])?;
    tx.execute("INSERT INTO implementation_assets SELECT ?,a.id,a.name,a.bytes FROM assets a JOIN development_specs ds ON ds.spec_id=a.spec_id WHERE ds.development_id=?",params![iid,did])?;
    tx.execute("INSERT INTO implementation_specs SELECT ?,s.id,s.title,s.body,s.updated FROM specs s JOIN provisional_specs p ON p.spec_id=s.id WHERE p.development_id=?",params![iid,did])?;
    tx.execute("INSERT INTO implementation_provisional SELECT ?,spec_id FROM provisional_specs WHERE development_id=?",params![iid,did])?;
    tx.execute("INSERT INTO implementation_assets SELECT ?,a.id,a.name,a.bytes FROM assets a JOIN provisional_specs p ON p.spec_id=a.spec_id WHERE p.development_id=?",params![iid,did])?;
    tx.execute("INSERT INTO implementation_provisional_assets SELECT ?,a.id FROM assets a JOIN provisional_specs p ON p.spec_id=a.spec_id WHERE p.development_id=?",params![iid,did])?;
    tx.execute(
        "UPDATE development_specs SET applied=? WHERE development_id=?",
        params![started, did],
    )?;
    tx.execute(
        "UPDATE developments SET updated=? WHERE id=?",
        params![started, did],
    )?;
    tx.execute("INSERT INTO worker_events(development_id,kind,entity_id,created) VALUES(?,'implementation_started',?,?)",params![did,iid,started])?;
    tx.commit()?;
    drop(db);
    provisional::notify_lock(&app, &did, true)?;
    Ok(Json(
        json!({"id":iid,"status":"in_progress","started":started}),
    ))
}
pub(super) async fn implementation(
    State(app): State<App>,
    headers: HeaderMap,
    Path(iid): Path<String>,
) -> AppResult<Json<Value>> {
    let did = implementation_dev(&app.db(), &iid)?;
    actor(&app, &headers, &did)?;
    let db = app.db();
    let mut rows = list(
        &db,
        "SELECT i.*,d.name AS development_name,d.project_id,p.name AS project_name FROM implementations i JOIN developments d ON d.id=i.development_id JOIN projects p ON p.id=d.project_id WHERE i.id=?",
        &[&iid],
    )?;
    let row = rows.first_mut().ok_or(missing())?;
    row["specs"] = json!(list(
        &db,
        "SELECT s.spec_id AS id,s.title,s.body,s.updated,EXISTS(SELECT 1 FROM implementation_provisional p WHERE p.implementation_id=s.implementation_id AND p.spec_id=s.spec_id) AS provisional FROM implementation_specs s WHERE s.implementation_id=? ORDER BY title,spec_id",
        &[&iid]
    )?);
    row["assets"] = json!(list(
        &db,
        "SELECT asset_id AS id,name FROM implementation_assets WHERE implementation_id=? ORDER BY asset_id",
        &[&iid]
    )?);
    row["reviews"] = json!(list(
        &db,
        "SELECT r.id,r.title,r.status,r.created,r.created_by,c.decision,CASE WHEN r.status='closed' AND c.id IS NULL AND EXISTS(SELECT 1 FROM implementations i WHERE i.id=r.implementation_id AND i.status='completed') THEN 'implementation_completed' END AS close_reason FROM review_requests r LEFT JOIN review_comments c ON c.request_id=r.id WHERE r.implementation_id=? ORDER BY r.created DESC,r.id",
        &[&iid]
    )?);
    Ok(Json(rows.remove(0)))
}
pub(super) async fn complete(
    State(app): State<App>,
    headers: HeaderMap,
    Path(iid): Path<String>,
) -> AppResult<Json<Value>> {
    let did = implementation_dev(&app.db(), &iid)?;
    let name = actor(&app, &headers, &did)?;
    let mut db = app.db();
    let tx = db.transaction()?;
    worker_access::authorize_operation(&tx, &headers, &did, worker_access::COMPLETE_PERMISSION)?;
    let latest: Option<i64> = tx.query_row("SELECT max(s.updated) FROM specs s JOIN provisional_specs p ON p.spec_id=s.id WHERE p.development_id=?",[&did],|r|r.get(0))?;
    let time = now().max(latest.unwrap_or(0));
    if tx.execute("UPDATE implementations SET status='completed',completed=max(started,?),completed_by=? WHERE id=? AND status='in_progress'",params![time,name,iid])? == 0 { return Err(conflict("この実装は完了しています")) }
    tx.execute("INSERT INTO implementation_end_specs SELECT ?,s.id,s.title,s.body,s.updated FROM specs s JOIN provisional_specs p ON p.spec_id=s.id WHERE p.development_id=?",params![iid,did])?;
    tx.execute("INSERT INTO implementation_end_assets SELECT ?,a.id,a.name,a.bytes FROM assets a JOIN provisional_specs p ON p.spec_id=a.spec_id WHERE p.development_id=?",params![iid,did])?;
    tx.execute("INSERT INTO implementation_end_capture VALUES(?)", [&iid])?;
    tx.execute(
        "UPDATE review_requests SET status='closed' WHERE implementation_id=? AND status='open'",
        [&iid],
    )?;
    tx.execute(
        "UPDATE developments SET updated=max(updated,?) WHERE id=?",
        params![time, did],
    )?;
    tx.commit()?;
    drop(db);
    provisional::notify_lock(&app, &did, false)?;
    Ok(Json(json!({"ok":true})))
}
pub(super) async fn worker_create(
    State(app): State<App>,
    headers: HeaderMap,
    Path(did): Path<String>,
    Json(value): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = current(&app, &headers)?;
    let name = text(&value, "name")?;
    let permissions =
        worker_access::parse_permissions(value.get("permissions").unwrap_or(&json!([])))?;
    let db = app.db();
    dev_project(&db, &did, &user)?;
    let wid = id();
    let key = format!("sdw_{}", secret());
    db.execute(
        "INSERT INTO workers(id,development_id,name,key_hash,created,revoked,permissions) VALUES(?,?,?,?,?,NULL,?)",
        params![wid, did, name, digest(&key), now(),serde_json::to_string(&permissions).unwrap()],
    )?;
    Ok(Json(
        json!({"id":wid,"name":name,"api_key":key,"permissions":permissions}),
    ))
}
pub(super) async fn worker_revoke(
    State(app): State<App>,
    headers: HeaderMap,
    Path((did, wid)): Path<(String, String)>,
) -> AppResult<Json<Value>> {
    let user = current(&app, &headers)?;
    let db = app.db();
    dev_project(&db, &did, &user)?;
    if db.execute(
        "UPDATE workers SET revoked=coalesce(revoked,?) WHERE id=? AND development_id=?",
        params![now(), wid, did],
    )? == 0
    {
        return Err(missing());
    }
    Ok(Json(json!({"ok":true})))
}
pub(super) async fn worker_development(
    State(app): State<App>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    let (wid, did, _) = worker(&app, &headers)?;
    let permissions = worker_access::permissions(&app, &headers)?;
    let db = app.db();
    let mut rows = list(
        &db,
        "SELECT id,name,project_id FROM developments WHERE id=?",
        &[&did],
    )?;
    let row = rows.first_mut().ok_or(missing())?;
    row["worker_id"] = json!(wid);
    row["permissions"] = json!(permissions);
    row["provisional_specs"] = json!(provisional::list_specs(&db, &did)?);
    row["specs"] = json!(list(
        &db,
        "SELECT s.id,s.title,s.body,s.updated,ds.applied FROM specs s JOIN development_specs ds ON ds.spec_id=s.id WHERE ds.development_id=? ORDER BY s.updated DESC,s.id",
        &[&did]
    )?);
    row["implementations"] = json!(list(
        &db,
        "SELECT * FROM implementations WHERE development_id=? ORDER BY started DESC,id",
        &[&did]
    )?);
    Ok(Json(rows.remove(0)))
}
pub(super) async fn worker_spec(
    State(app): State<App>,
    headers: HeaderMap,
    Path(sid): Path<String>,
) -> AppResult<Json<Value>> {
    let (_, did, _) = worker(&app, &headers)?;
    let db = app.db();
    let mut rows = list(
        &db,
        "SELECT s.id,s.title,s.body,s.updated FROM specs s JOIN development_specs ds ON ds.spec_id=s.id WHERE s.id=? AND ds.development_id=?",
        &[&sid, &did],
    )?;
    let row = rows.first_mut().ok_or(forbidden())?;
    row["assets"] = json!(list(
        &db,
        "SELECT id,name FROM assets WHERE spec_id=?",
        &[&sid]
    )?);
    Ok(Json(rows.remove(0)))
}
pub(super) async fn worker_asset(
    State(app): State<App>,
    headers: HeaderMap,
    Path(aid): Path<String>,
) -> AppResult<Response> {
    let (_, did, _) = worker(&app, &headers)?;
    let db = app.db();
    let bytes: Vec<u8> = db.query_row("SELECT a.bytes FROM assets a WHERE a.id=? AND (EXISTS(SELECT 1 FROM development_specs ds WHERE ds.spec_id=a.spec_id AND ds.development_id=?) OR EXISTS(SELECT 1 FROM provisional_specs p WHERE p.spec_id=a.spec_id AND p.development_id=?))",params![aid,did,did],|r|r.get(0)).optional()?.ok_or(forbidden())?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "private, no-store"),
        ],
        bytes,
    )
        .into_response())
}
pub(super) async fn implementation_asset(
    State(app): State<App>,
    headers: HeaderMap,
    Path((iid, aid)): Path<(String, String)>,
) -> AppResult<Response> {
    let did = implementation_dev(&app.db(), &iid)?;
    actor(&app, &headers, &did)?;
    let bytes: Vec<u8> = app
        .db()
        .query_row(
            "SELECT bytes FROM implementation_assets WHERE implementation_id=? AND asset_id=?",
            params![iid, aid],
            |r| r.get(0),
        )
        .optional()?
        .ok_or(missing())?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "private, no-store"),
        ],
        bytes,
    )
        .into_response())
}

fn markdown_body(value: &Value) -> AppResult<String> {
    let body = value["body"]
        .as_str()
        .ok_or(bad("Markdown本文を指定してください"))?;
    if body.len() > MAX_TEXT {
        return Err(bad("本文は2MiB以下にしてください"));
    }
    Ok(body.into())
}
struct ReviewFile {
    name: String,
    bytes: Vec<u8>,
}
fn files(value: &Value) -> AppResult<Vec<ReviewFile>> {
    let Some(items) = value.get("attachments") else {
        return Ok(Vec::new());
    };
    let items = items.as_array().ok_or(bad("添付ファイルが不正です"))?;
    if items.len() > MAX_REVIEW_FILES {
        return Err(bad("添付ファイルは10件までです"));
    }
    let mut result = Vec::new();
    let mut total = 0;
    for item in items {
        let name = text(item, "name")?;
        let data = item["data"]
            .as_str()
            .ok_or(bad("添付ファイルはBase64で指定してください"))?;
        if data.len() > MAX_REVIEW_BYTES * 4 / 3 + 4 {
            return Err(bad("添付ファイルの合計は5MiB以下にしてください"));
        }
        let bytes = STANDARD
            .decode(data)
            .map_err(|_| bad("添付ファイルが不正です"))?;
        total += bytes.len();
        if total > MAX_REVIEW_BYTES {
            return Err(bad("添付ファイルの合計は5MiB以下にしてください"));
        }
        result.push(ReviewFile { name, bytes });
    }
    Ok(result)
}
fn save_files(
    db: &Connection,
    rid: &str,
    comment: Option<&str>,
    files: Vec<ReviewFile>,
) -> AppResult<()> {
    for file in files {
        db.execute(
            "INSERT INTO review_files VALUES(?,?,?,?,?)",
            params![id(), rid, comment, file.name, file.bytes],
        )?;
    }
    Ok(())
}
pub(super) async fn review_create(
    State(app): State<App>,
    headers: HeaderMap,
    Path(iid): Path<String>,
    Json(value): Json<Value>,
) -> AppResult<Json<Value>> {
    let did = implementation_dev(&app.db(), &iid)?;
    let name = actor(&app, &headers, &did)?;
    let title = text(&value, "title")?;
    let body = markdown_body(&value)?;
    let files = files(&value)?;
    let mut db = app.db();
    let tx = db.transaction()?;
    worker_access::authorize_operation(&tx, &headers, &did, worker_access::REVIEW_PERMISSION)?;
    let active: bool = tx.query_row(
        "SELECT status='in_progress' FROM implementations WHERE id=?",
        [&iid],
        |r| r.get(0),
    )?;
    if !active {
        return Err(conflict("完了した実装にはレビューを要求できません"));
    }
    let rid = id();
    tx.execute(
        "INSERT INTO review_requests VALUES(?,?,?,?,'open',?,?)",
        params![rid, iid, title, body, now(), name],
    )?;
    save_files(&tx, &rid, None, files)?;
    tx.commit()?;
    Ok(Json(json!({"id":rid})))
}
pub(super) async fn review(
    State(app): State<App>,
    headers: HeaderMap,
    Path(rid): Path<String>,
) -> AppResult<Json<Value>> {
    let did = request_dev(&app.db(), &rid)?;
    actor(&app, &headers, &did)?;
    let db = app.db();
    let mut rows = list(
        &db,
        "SELECT r.*,i.development_id,i.status AS implementation_status,d.name AS development_name,d.project_id,p.name AS project_name FROM review_requests r JOIN implementations i ON i.id=r.implementation_id JOIN developments d ON d.id=i.development_id JOIN projects p ON p.id=d.project_id WHERE r.id=?",
        &[&rid],
    )?;
    let row = rows.first_mut().ok_or(missing())?;
    row["comments"] = json!(list(
        &db,
        "SELECT id,body,decision,created,user_name FROM review_comments WHERE request_id=? ORDER BY created,id",
        &[&rid]
    )?);
    row["attachments"] = json!(list(
        &db,
        "SELECT id,comment_id,name FROM review_files WHERE request_id=? ORDER BY rowid",
        &[&rid]
    )?);
    Ok(Json(rows.remove(0)))
}
pub(super) async fn review_answer(
    State(app): State<App>,
    headers: HeaderMap,
    Path(rid): Path<String>,
    Json(value): Json<Value>,
) -> AppResult<Json<Value>> {
    if headers.contains_key(header::AUTHORIZATION) {
        return Err(forbidden());
    }
    let user = current(&app, &headers)?;
    let body = markdown_body(&value)?;
    let decision = value["decision"]
        .as_str()
        .filter(|s| ["approved", "changes_requested"].contains(s))
        .ok_or(bad("承認または差し戻しを選択してください"))?;
    let files = files(&value)?;
    let mut db = app.db();
    let tx = db.transaction()?;
    let did = request_dev(&tx, &rid)?;
    dev_project(&tx, &did, &user)?;
    if tx.execute("UPDATE review_requests SET status='closed' WHERE id=? AND status='open' AND EXISTS(SELECT 1 FROM implementations i WHERE i.id=review_requests.implementation_id AND i.status='in_progress')",[&rid])? == 0 { return Err(conflict("このレビューリクエストはクローズしています")) }
    let cid = id();
    tx.execute(
        "INSERT INTO review_comments VALUES(?,?,?,?,?,?,?)",
        params![cid, rid, body, decision, now(), user.id, user.name],
    )?;
    tx.execute("INSERT INTO worker_events(development_id,kind,entity_id,created) VALUES(?,'review_comment_created',?,?)",params![did,cid,now()])?;
    save_files(&tx, &rid, Some(&cid), files)?;
    tx.commit()?;
    Ok(Json(json!({"id":cid})))
}
pub(super) async fn review_file(
    State(app): State<App>,
    headers: HeaderMap,
    Path(fid): Path<String>,
) -> AppResult<Response> {
    let rid: String = app
        .db()
        .query_row(
            "SELECT request_id FROM review_files WHERE id=?",
            [&fid],
            |r| r.get(0),
        )
        .optional()?
        .ok_or(missing())?;
    let did = request_dev(&app.db(), &rid)?;
    actor(&app, &headers, &did)?;
    let (name, bytes): (String, Vec<u8>) = app.db().query_row(
        "SELECT name,bytes FROM review_files WHERE id=?",
        [&fid],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let encoded: String = name.bytes().map(|b| format!("%{b:02X}")).collect();
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"attachment\"; filename*=UTF-8''{encoded}"),
            ),
            (header::CACHE_CONTROL, "private, no-store".into()),
        ],
        bytes,
    )
        .into_response())
}
