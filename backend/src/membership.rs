use super::*;

pub(super) fn initialize(db: &Connection) -> AppResult<()> {
    // Legacy projects did not record a creator; the earliest membership is the
    // best available bootstrap owner. Never promote every existing member.
    db.execute_batch(
        "INSERT INTO project_managers(project_id,user_id)
        SELECT m.project_id,m.user_id FROM members m
        WHERE m.rowid=(SELECT min(n.rowid) FROM members n WHERE n.project_id=m.project_id)
        AND NOT EXISTS(SELECT 1 FROM project_managers pm WHERE pm.project_id=m.project_id);",
    )?;
    Ok(())
}

pub(super) fn is_manager(db: &Connection, pid: &str, uid: &str) -> AppResult<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM project_managers WHERE project_id=? AND user_id=?)",
        params![pid, uid],
        |r| r.get(0),
    )?)
}

pub(super) fn require_manager(db: &Connection, pid: &str, u: &User) -> AppResult<()> {
    if !is_manager(db, pid, &u.id)? {
        return Err(forbidden());
    }
    Ok(())
}

pub(super) fn members(db: &Connection, pid: &str) -> AppResult<Vec<Value>> {
    let mut rows = list(
        db,
        "SELECT u.id,u.name,u.account_id,EXISTS(SELECT 1 FROM project_managers pm WHERE pm.project_id=m.project_id AND pm.user_id=m.user_id) AS manager FROM users u JOIN members m ON m.user_id=u.id WHERE m.project_id=? ORDER BY manager DESC,u.name,u.id",
        &[&pid],
    )?;
    for row in &mut rows {
        row["manager"] = json!(row["manager"].as_i64() == Some(1));
    }
    Ok(rows)
}

#[cfg(test)]
mod tests;

pub(super) async fn management(
    State(a): State<App>,
    h: HeaderMap,
    Path(pid): Path<String>,
) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    let db = a.db();
    require_manager(&db, &pid, &u)?;
    let name: String =
        db.query_row("SELECT name FROM projects WHERE id=?", [&pid], |r| r.get(0))?;
    Ok(Json(
        json!({"id":pid,"name":name,"members":members(&db,&pid)?}),
    ))
}

fn check_target(db: &Connection, pid: &str, actor: &User, uid: &str) -> AppResult<()> {
    require_manager(db, pid, actor)?;
    if actor.id == uid {
        return Err(bad("自分自身の権限変更・脱退はできません"));
    }
    let exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM members WHERE project_id=? AND user_id=?)",
        params![pid, uid],
        |r| r.get(0),
    )?;
    if !exists {
        return Err(AppError(
            StatusCode::NOT_FOUND,
            "メンバーがありません".into(),
        ));
    }
    Ok(())
}

pub(super) async fn set_role(
    State(a): State<App>,
    h: HeaderMap,
    Path((pid, uid)): Path<(String, String)>,
    Json(v): Json<Value>,
) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    let manager = v["manager"]
        .as_bool()
        .ok_or(bad("管理権限を指定してください"))?;
    let mut db = a.db();
    let tx = db.transaction()?;
    check_target(&tx, &pid, &u, &uid)?;
    if manager {
        tx.execute(
            "INSERT OR IGNORE INTO project_managers VALUES(?,?)",
            params![pid, uid],
        )?;
    } else {
        tx.execute(
            "DELETE FROM project_managers WHERE project_id=? AND user_id=?",
            params![pid, uid],
        )?;
    }
    tx.commit()?;
    Ok(Json(json!({"ok":true})))
}

pub(super) async fn remove(
    State(a): State<App>,
    h: HeaderMap,
    Path((pid, uid)): Path<(String, String)>,
) -> AppResult<Json<Value>> {
    let u = current(&a, &h)?;
    let mut db = a.db();
    let tx = db.transaction()?;
    check_target(&tx, &pid, &u, &uid)?;
    tx.execute(
        "DELETE FROM members WHERE project_id=? AND user_id=?",
        params![pid, uid],
    )?;
    tx.commit()?;
    Ok(Json(json!({"ok":true})))
}
