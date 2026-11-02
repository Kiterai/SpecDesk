use super::*;
use axum::extract::Query;

const EVENT_PAGE_SIZE: i64 = 100;

#[derive(Deserialize)]
pub(crate) struct EventQuery {
    after: Option<i64>,
}

fn event(db: &Connection, row: &Value) -> AppResult<Option<Value>> {
    let kind = row["kind"].as_str().unwrap();
    let entity = row["entity_id"].as_str().unwrap();
    let mut value = json!({"sequence":row["sequence"],"type":kind,"development_id":row["development_id"],"created":row["created"]});
    if kind == "implementation_started" {
        let active: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM implementations WHERE id=? AND status='in_progress')",
            [entity],
            |r| r.get(0),
        )?;
        if !active {
            return Ok(None);
        }
        value["implementation_id"] = json!(entity);
    } else {
        let rows = list(
            db,
            "SELECT c.id AS comment_id,c.request_id AS review_id,r.implementation_id,c.decision FROM review_comments c JOIN review_requests r ON r.id=c.request_id WHERE c.id=?",
            &[&entity],
        )?;
        let Some(comment) = rows.first() else {
            return Ok(None);
        };
        for (key, item) in comment.as_object().unwrap() {
            value[key] = item.clone();
        }
    }
    Ok(Some(value))
}

pub(crate) async fn events(
    State(app): State<App>,
    headers: HeaderMap,
    Query(query): Query<EventQuery>,
) -> AppResult<Json<Value>> {
    let (wid, did, _) = worker(&app, &headers)?;
    let permissions = worker_access::permissions(&app, &headers)?;
    let db = app.db();
    let latest: i64 = db.query_row(
        "SELECT coalesce(max(sequence),0) FROM worker_events WHERE development_id=?",
        [&did],
        |r| r.get(0),
    )?;
    let (rows, cursor, has_more) = if let Some(after) = query.after {
        if after < 0 {
            return Err(bad("カーソルが不正です"));
        }
        if after > latest {
            return Err(conflict(
                "イベントのカーソルがサーバの記録より先です。CLIの状態を確認してください",
            ));
        }
        let rows = list(
            &db,
            "SELECT * FROM worker_events WHERE development_id=? AND sequence>? ORDER BY sequence LIMIT ?",
            &[&did, &after, &EVENT_PAGE_SIZE],
        )?;
        let cursor = rows
            .last()
            .and_then(|r| r["sequence"].as_i64())
            .unwrap_or(after);
        let more = cursor < latest;
        (rows, cursor, more)
    } else {
        // First connection executes the current active implementation, but never
        // replays a project's old review comments. The returned cursor is a baseline.
        let rows = list(
            &db,
            "SELECT e.* FROM worker_events e JOIN implementations i ON i.id=e.entity_id WHERE e.development_id=? AND e.kind='implementation_started' AND i.status='in_progress' ORDER BY e.sequence",
            &[&did],
        )?;
        (rows, latest, false)
    };
    let events: Vec<Value> = rows
        .iter()
        .map(|row| event(&db, row))
        .collect::<AppResult<Vec<_>>>()?
        .into_iter()
        .flatten()
        .collect();
    Ok(Json(
        json!({"worker_id":wid,"development_id":did,"permissions":permissions,"cursor":cursor,"has_more":has_more,"events":events}),
    ))
}
