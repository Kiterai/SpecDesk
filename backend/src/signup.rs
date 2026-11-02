use super::*;

pub(super) const SIGNUP_SECONDS: i64 = 15 * 60;

pub(super) fn enabled() -> bool {
    env("ALLOW_SIGNUP", "false") == "true"
}

pub(super) async fn config() -> Json<Value> {
    Json(json!({"allow_signup":enabled()}))
}

pub(super) fn check_token(kind: &str, allowed: bool) -> AppResult<()> {
    if kind == "signup" && !allowed {
        return Err(forbidden());
    }
    Ok(())
}

pub(super) fn create_token(
    db: &Connection,
    email: &str,
    allowed: bool,
) -> AppResult<Option<String>> {
    if !allowed {
        return Err(forbidden());
    }
    let exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM users WHERE email=?)",
        [email],
        |r| r.get(0),
    )?;
    if exists {
        return Ok(None);
    }
    let raw = secret();
    db.execute(
        "INSERT INTO tokens VALUES(?,?,?,?,?)",
        params![
            digest(&raw),
            "signup",
            Option::<String>::None,
            email,
            now() + SIGNUP_SECONDS * 1000
        ],
    )?;
    Ok(Some(raw))
}

pub(super) async fn request(State(a): State<App>, Json(v): Json<Value>) -> AppResult<Json<Value>> {
    if !enabled() {
        return Err(forbidden());
    }
    let e = email(text(&v, "email")?)?;
    a.throttle(format!("mail:{e}"), EMAIL_REQUESTS_PER_WINDOW)?;
    let raw = create_token(&a.db(), &e, true)?;
    if let Some(raw) = raw {
        let result = send_mail(&e,"SpecDesk アカウント登録",format!("次のURLを開いてアカウント登録を完了してください。\n{}/register?token={raw}\n有効期限: {}分",env("PUBLIC_URL","http://localhost:8080"), SIGNUP_SECONDS/60)).await;
        if result.is_err() {
            a.db()
                .execute("DELETE FROM tokens WHERE token=?", [digest(&raw)])?;
        }
        result?;
    }
    // Do not reveal whether this email already belongs to an account.
    Ok(Json(json!({"ok":true})))
}

#[cfg(test)]
mod tests;
