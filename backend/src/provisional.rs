use super::*;

#[cfg(test)]
mod tests;

pub(super) fn development(db: &Connection, sid: &str) -> AppResult<Option<String>> {
    Ok(db
        .query_row(
            "SELECT development_id FROM provisional_specs WHERE spec_id=?",
            [sid],
            |r| r.get(0),
        )
        .optional()?)
}
fn active(db: &Connection, did: &str) -> AppResult<bool> {
    Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM implementations WHERE development_id=? AND status='in_progress')",[did],|r|r.get(0))?)
}
pub(super) fn notify_lock(app: &App, did: &str, read_only: bool) -> AppResult<()> {
    let rows = list_specs(&app.db(), did)?;
    for row in rows {
        let _ = app
            .room(row["id"].as_str().unwrap())
            .send(json!({"type":"access","read_only":read_only}));
    }
    Ok(())
}
pub(super) fn locked(db: &Connection, sid: &str) -> AppResult<bool> {
    development(db, sid)?
        .map(|did| active(db, &did))
        .transpose()
        .map(|v| v.unwrap_or(false))
}
pub(super) fn writable(db: &Connection, sid: &str) -> AppResult<()> {
    if locked(db, sid)? {
        return Err(AppError(
            StatusCode::CONFLICT,
            "実装進行中の暫定仕様書はワーカーのみ編集できます".into(),
        ));
    }
    Ok(())
}
pub(super) fn list_specs(db: &Connection, did: &str) -> AppResult<Vec<Value>> {
    list(
        db,
        "SELECT s.id,s.title,s.updated FROM specs s JOIN provisional_specs p ON p.spec_id=s.id WHERE p.development_id=? ORDER BY s.updated DESC,s.id",
        &[&did],
    )
}
fn create(db: &Connection, did: &str, title: &str) -> AppResult<String> {
    let pid: String = db.query_row(
        "SELECT project_id FROM developments WHERE id=?",
        [did],
        |r| r.get(0),
    )?;
    let sid = id();
    let snapshot = LoroDoc::new()
        .export(ExportMode::Snapshot)
        .map_err(|_| bad("共同編集データを作成できません"))?;
    db.execute(
        "INSERT INTO specs(id,project_id,title,snapshot,updated) VALUES(?,?,?,?,?)",
        params![sid, pid, title, snapshot, now()],
    )?;
    db.execute(
        "INSERT INTO provisional_specs VALUES(?,?)",
        params![sid, did],
    )?;
    Ok(sid)
}
pub(super) async fn user_list(
    State(app): State<App>,
    headers: HeaderMap,
    Path(did): Path<String>,
) -> AppResult<Json<Value>> {
    let user = current(&app, &headers)?;
    let db = app.db();
    dev_project(&db, &did, &user)?;
    Ok(Json(json!(list_specs(&db, &did)?)))
}
pub(super) async fn user_create(
    State(app): State<App>,
    headers: HeaderMap,
    Path(did): Path<String>,
) -> AppResult<Json<Value>> {
    let user = current(&app, &headers)?;
    let mut db = app.db();
    let tx = db.transaction()?;
    dev_project(&tx, &did, &user)?;
    if active(&tx, &did)? {
        return Err(AppError(
            StatusCode::CONFLICT,
            "実装進行中は暫定仕様書を作成できません".into(),
        ));
    }
    let sid = create(&tx, &did, "無題の暫定仕様書")?;
    tx.commit()?;
    Ok(Json(json!({"id":sid})))
}
// Recheck the exact live key inside the mutation transaction, including scope.
fn worker_access(
    db: &Connection,
    headers: &HeaderMap,
    wid: &str,
    did: &str,
    sid: Option<&str>,
) -> AppResult<()> {
    let key = headers
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .ok_or(forbidden())?;
    let valid: bool=db.query_row("SELECT EXISTS(SELECT 1 FROM workers WHERE id=? AND development_id=? AND key_hash=? AND revoked IS NULL)",params![wid,did,digest(key)],|r|r.get(0))?;
    if !valid || sid.is_some_and(|s| development(db, s).ok().flatten().as_deref() != Some(did)) {
        return Err(forbidden());
    }
    Ok(())
}
fn get(db: &Connection, sid: &str) -> AppResult<Value> {
    let mut rows = list(
        db,
        "SELECT s.id,s.title,s.body,s.updated,p.development_id FROM specs s JOIN provisional_specs p ON p.spec_id=s.id WHERE s.id=?",
        &[&sid],
    )?;
    let mut row = rows.pop().ok_or(forbidden())?;
    row["assets"] = json!(list(
        db,
        "SELECT id,name FROM assets WHERE spec_id=? ORDER BY id",
        &[&sid]
    )?);
    Ok(row)
}
pub(super) async fn worker_list(
    State(app): State<App>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    let (wid, did, _) = workflow::worker(&app, &headers)?;
    let db = app.db();
    worker_access(&db, &headers, &wid, &did, None)?;
    Ok(Json(json!(list_specs(&db, &did)?)))
}
pub(super) async fn worker_get(
    State(app): State<App>,
    headers: HeaderMap,
    Path(sid): Path<String>,
) -> AppResult<Json<Value>> {
    let (wid, did, _) = workflow::worker(&app, &headers)?;
    let db = app.db();
    worker_access(&db, &headers, &wid, &did, Some(&sid))?;
    Ok(Json(get(&db, &sid)?))
}
pub(super) async fn worker_history(
    State(app): State<App>,
    headers: HeaderMap,
    Path(sid): Path<String>,
) -> AppResult<Json<Value>> {
    let (wid, did, _) = workflow::worker(&app, &headers)?;
    let db = app.db();
    worker_access(&db, &headers, &wid, &did, Some(&sid))?;
    Ok(Json(collaboration::history(&db, &sid)?))
}
fn version(db: &Connection, sid: &str, value: &Value) -> AppResult<()> {
    let expected = value["expected_updated"]
        .as_i64()
        .ok_or(bad("expected_updatedに取得時のupdatedを指定してください"))?;
    let actual: i64 = db.query_row("SELECT updated FROM specs WHERE id=?", [sid], |r| r.get(0))?;
    if expected != actual {
        return Err(AppError(
            StatusCode::CONFLICT,
            "暫定仕様書が更新されています。再取得してください".into(),
        ));
    }
    Ok(())
}
fn edit(db: &Connection, sid: &str, user: &User, value: &Value) -> AppResult<Option<Value>> {
    let body = value
        .get("body")
        .map(|b| {
            b.as_str()
                .filter(|b| b.len() <= MAX_TEXT)
                .ok_or(bad("本文は2MBまでの文字列で指定してください"))
        })
        .transpose()?;
    let title = value
        .get("title")
        .map(|_| text(value, "title"))
        .transpose()?;
    if body.is_none() && title.is_none() {
        return Err(bad("titleまたはbodyが必要です"));
    }
    // Worker identities have no users FK. Close grouping around each worker
    // operation so two nullable revision user IDs can never be coalesced.
    collaboration::close_units(db, sid)?;
    let sync = if let Some(body) = body {
        let snapshot: Vec<u8> =
            db.query_row("SELECT snapshot FROM specs WHERE id=?", [sid], |r| r.get(0))?;
        let doc = LoroDoc::new();
        doc.import(&snapshot)
            .map_err(|_| bad("共同編集データを読み込めません"))?;
        let vv = doc.oplog_vv();
        doc.get_text("content")
            .update(body, loro::UpdateOptions::default())
            .map_err(|_| bad("本文の更新に失敗しました"))?;
        let bytes = doc
            .export(ExportMode::Updates {
                from: std::borrow::Cow::Borrowed(&vv),
            })
            .map_err(|_| bad("本文の更新に失敗しました"))?;
        let data = STANDARD.encode(&bytes);
        Some(collaboration::merge_transaction(
            db,
            sid,
            user,
            &data,
            &bytes,
            now(),
        )?)
    } else {
        None
    };
    if let Some(title) = title {
        let (old, body, updated): (String, String, i64) = db.query_row(
            "SELECT title,body,updated FROM specs WHERE id=?",
            [sid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        if title != old {
            let time = next_spec_timestamp(db, sid, updated)?;
            db.execute(
                "UPDATE specs SET title=?,updated=? WHERE id=?",
                params![title, time, sid],
            )?;
            db.execute(
                "INSERT INTO revisions VALUES(?,?,NULL,?,?,?,?,?)",
                params![id(), sid, user.name, title, body, body, time],
            )?;
        }
    }
    collaboration::close_units(db, sid)?;
    Ok(sync)
}
pub(super) async fn worker_create(
    State(app): State<App>,
    headers: HeaderMap,
    Json(value): Json<Value>,
) -> AppResult<Json<Value>> {
    let (wid, did, name) = workflow::worker(&app, &headers)?;
    let mut db = app.db();
    let tx = db.transaction()?;
    worker_access(&tx, &headers, &wid, &did, None)?;
    let title = text(&value, "title")?;
    let sid = create(&tx, &did, &title)?;
    let user = User {
        id: format!("worker:{wid}"),
        name,
        email: String::new(),
        admin: false,
    };
    // Record creation even for an empty document.
    tx.execute(
        "INSERT INTO revisions VALUES(?,?,NULL,?,?,'','',?)",
        params![id(), sid, user.name, title, now()],
    )?;
    if value.get("body").is_some() {
        edit(&tx, &sid, &user, &value)?;
    }
    let result = get(&tx, &sid)?;
    tx.commit()?;
    Ok(Json(result))
}
pub(super) async fn worker_update(
    State(app): State<App>,
    headers: HeaderMap,
    Path(sid): Path<String>,
    Json(value): Json<Value>,
) -> AppResult<Json<Value>> {
    let (wid, did, name) = workflow::worker(&app, &headers)?;
    let (result, sync) = {
        let mut db = app.db();
        let tx = db.transaction()?;
        worker_access(&tx, &headers, &wid, &did, Some(&sid))?;
        version(&tx, &sid, &value)?;
        let user = User {
            id: format!("worker:{wid}"),
            name,
            email: String::new(),
            admin: false,
        };
        let sync = edit(&tx, &sid, &user, &value)?;
        let result = get(&tx, &sid)?;
        tx.commit()?;
        (result, sync)
    };
    if let Some(sync) = sync {
        let _ = app.room(&sid).send(sync);
    }
    let _ = app
        .room(&sid)
        .send(json!({"type":"title","title":result["title"]}));
    Ok(Json(result))
}
pub(super) async fn worker_delete(
    State(app): State<App>,
    headers: HeaderMap,
    Path(sid): Path<String>,
    Json(value): Json<Value>,
) -> AppResult<Json<Value>> {
    let (wid, did, _) = workflow::worker(&app, &headers)?;
    {
        let mut db = app.db();
        let tx = db.transaction()?;
        worker_access(&tx, &headers, &wid, &did, Some(&sid))?;
        version(&tx, &sid, &value)?;
        tx.execute("DELETE FROM specs WHERE id=?", [&sid])?;
        tx.commit()?;
    }
    let _ = app.room(&sid).send(json!({"type":"deleted"}));
    Ok(Json(json!({"ok":true})))
}
