use super::*;

pub(super) const REVIEW_PERMISSION: &str = "review";
pub(super) const COMPLETE_PERMISSION: &str = "complete";

pub(crate) fn initialize(db: &mut Connection) -> AppResult<()> {
    let tx = db.transaction()?;
    let exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('workers') WHERE name='permissions')",
        [],
        |r| r.get(0),
    )?;
    if !exists {
        // Preserve the authority of existing keys; new keys explicitly select permissions.
        tx.execute_batch("ALTER TABLE workers ADD COLUMN permissions TEXT NOT NULL DEFAULT '[\"review\",\"complete\"]';")?;
    }
    tx.execute_batch("INSERT OR IGNORE INTO worker_events(development_id,kind,entity_id,created)
        SELECT development_id,kind,entity_id,created FROM (
          SELECT development_id,'implementation_started' AS kind,id AS entity_id,started AS created FROM implementations
          UNION ALL
          SELECT i.development_id,'review_comment_created',c.id,c.created FROM review_comments c JOIN review_requests r ON r.id=c.request_id JOIN implementations i ON i.id=r.implementation_id
        ) ORDER BY created,kind,entity_id;")?;
    tx.commit()?;
    Ok(())
}

pub(super) fn parse_permissions(value: &Value) -> AppResult<Vec<String>> {
    let values = value
        .as_array()
        .ok_or(bad("権限はreview・completeの配列で指定してください"))?;
    let mut result = Vec::new();
    for value in values {
        let permission = value
            .as_str()
            .filter(|p| [REVIEW_PERMISSION, COMPLETE_PERMISSION].contains(p))
            .ok_or(bad("不明なワーカー権限です"))?;
        if !result.iter().any(|p| p == permission) {
            result.push(permission.to_string());
        }
    }
    Ok(result)
}

pub(crate) fn permissions(app: &App, headers: &HeaderMap) -> AppResult<Vec<String>> {
    let (wid, _, _) = worker(app, headers)?;
    let stored: String =
        app.db()
            .query_row("SELECT permissions FROM workers WHERE id=?", [&wid], |r| {
                r.get(0)
            })?;
    parse_permissions(&serde_json::from_str::<Value>(&stored).map_err(|_| forbidden())?)
}

// Recheck under the same transaction as the mutation, so revocation or permission
// changes cannot race a previously authenticated worker operation.
pub(super) fn authorize_operation(
    db: &Connection,
    headers: &HeaderMap,
    did: &str,
    permission: &str,
) -> AppResult<()> {
    if !headers.contains_key(header::AUTHORIZATION) {
        return Ok(());
    }
    let key = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or(forbidden())?;
    let stored: Option<String> = db.query_row("SELECT permissions FROM workers WHERE key_hash=? AND development_id=? AND revoked IS NULL", params![digest(key),did], |r|r.get(0)).optional()?;
    let permissions = stored
        .and_then(|v| serde_json::from_str::<Value>(&v).ok())
        .ok_or(forbidden())?;
    if !parse_permissions(&permissions)?
        .iter()
        .any(|p| p == permission)
    {
        return Err(forbidden());
    }
    Ok(())
}

pub(crate) async fn update(
    State(app): State<App>,
    headers: HeaderMap,
    Path((did, wid)): Path<(String, String)>,
    Json(value): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = current(&app, &headers)?;
    let permissions = parse_permissions(&value["permissions"])?;
    let db = app.db();
    dev_project(&db, &did, &user)?;
    if db.execute(
        "UPDATE workers SET permissions=? WHERE id=? AND development_id=? AND revoked IS NULL",
        params![serde_json::to_string(&permissions).unwrap(), wid, did],
    )? == 0
    {
        return Err(missing());
    }
    Ok(Json(json!({"ok":true,"permissions":permissions})))
}
