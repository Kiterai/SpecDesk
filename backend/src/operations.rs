use super::*;

#[cfg(test)]
mod tests;

fn references(db: &Connection, sid: &str) -> AppResult<Vec<Value>> {
    list(
        db,
        "SELECT d.id,d.name FROM developments d JOIN development_specs ds ON ds.development_id=d.id WHERE ds.spec_id=? ORDER BY d.name,d.id",
        &[&sid],
    )
}

pub(super) async fn development_delete(
    State(app): State<App>,
    headers: HeaderMap,
    Path(did): Path<String>,
) -> AppResult<Json<Value>> {
    let user = current(&app, &headers)?;
    let db = app.db();
    dev_project(&db, &did, &user)?;
    db.execute("DELETE FROM developments WHERE id=?", [&did])?;
    Ok(Json(json!({"ok":true})))
}

pub(super) async fn spec_references(
    State(app): State<App>,
    headers: HeaderMap,
    Path(sid): Path<String>,
) -> AppResult<Json<Value>> {
    let user = current(&app, &headers)?;
    let db = app.db();
    spec_project(&db, &sid, &user)?;
    Ok(Json(json!(references(&db, &sid)?)))
}

pub(super) async fn spec_delete(
    State(app): State<App>,
    headers: HeaderMap,
    Path(sid): Path<String>,
) -> AppResult<Response> {
    let user = current(&app, &headers)?;
    {
        let mut db = app.db();
        let tx = db.transaction()?;
        spec_project(&tx, &sid, &user)?;
        provisional::writable(&tx, &sid)?;
        let developments = references(&tx, &sid)?;
        if !developments.is_empty() {
            return Ok((StatusCode::CONFLICT, Json(json!({"error":"開発から参照されている仕様書は削除できません", "developments":developments}))).into_response());
        }
        tx.execute("DELETE FROM specs WHERE id=?", [&sid])?;
        tx.commit()?;
    }
    let _ = app.room(&sid).send(json!({"type":"deleted"}));
    Ok(Json(json!({"ok":true})).into_response())
}

pub(super) async fn development_rename(
    State(app): State<App>,
    headers: HeaderMap,
    Path(did): Path<String>,
    Json(value): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = current(&app, &headers)?;
    let name = text(&value, "name")?;
    let db = app.db();
    dev_project(&db, &did, &user)?;
    db.execute(
        "UPDATE developments SET name=? WHERE id=?",
        params![name, did],
    )?;
    Ok(Json(json!({"ok":true})))
}

pub(super) async fn development_remove_spec(
    State(app): State<App>,
    headers: HeaderMap,
    Path((did, sid)): Path<(String, String)>,
) -> AppResult<Json<Value>> {
    let user = current(&app, &headers)?;
    let mut db = app.db();
    let tx = db.transaction()?;
    dev_project(&tx, &did, &user)?;
    let exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM development_specs WHERE development_id=? AND spec_id=?)",
        params![did, sid],
        |r| r.get(0),
    )?;
    if !exists {
        return Err(AppError(
            StatusCode::NOT_FOUND,
            "仕様書への参照がありません".into(),
        ));
    }
    let count: i64 = tx.query_row(
        "SELECT count(*) FROM development_specs WHERE development_id=?",
        [&did],
        |r| r.get(0),
    )?;
    if count <= 1 {
        return Err(AppError(
            StatusCode::CONFLICT,
            "開発には仕様書が1個以上必要です。最後の参照は削除できません".into(),
        ));
    }
    tx.execute(
        "DELETE FROM development_specs WHERE development_id=? AND spec_id=?",
        params![did, sid],
    )?;
    tx.execute(
        "UPDATE developments SET updated=? WHERE id=?",
        params![now(), did],
    )?;
    tx.commit()?;
    Ok(Json(json!({"ok":true})))
}
