use super::*;

pub(super) const MAX_ACCOUNT_ID_LENGTH: usize = 64;

pub(super) fn validate(value: &Value) -> AppResult<String> {
    let value = value.as_str().unwrap_or("");
    if value.is_empty()
        || value.len() > MAX_ACCOUNT_ID_LENGTH
        || !value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
    {
        return Err(bad("IDは1〜64文字の英数字・アンダーバーで指定してください"));
    }
    Ok(value.into())
}

pub(super) fn available(db: &Connection, account_id: &str, except: Option<&str>) -> AppResult<()> {
    if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM users WHERE account_id=? COLLATE NOCASE AND (? IS NULL OR id<>?))",
        params![account_id, except, except], |r| r.get::<_, bool>(0),
    )? {
        return Err(bad("このIDは既に使用されています"));
    }
    Ok(())
}

// Additive migration: public IDs never replace internal UUIDs or expose email addresses.
pub(super) fn initialize(db: &mut Connection) -> AppResult<()> {
    let tx = db.transaction()?;
    let exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('users') WHERE name='account_id')",
        [],
        |r| r.get(0),
    )?;
    if !exists {
        tx.execute_batch("ALTER TABLE users ADD COLUMN account_id TEXT COLLATE NOCASE;")?;
    }
    let missing = list(&tx, "SELECT id FROM users WHERE account_id IS NULL", &[])?;
    for row in missing {
        let account_id = loop {
            let candidate = format!("user_{}", id().replace('-', ""));
            let used: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM users WHERE account_id=? COLLATE NOCASE)",
                [&candidate],
                |r| r.get(0),
            )?;
            if !used {
                break candidate;
            }
        };
        tx.execute(
            "UPDATE users SET account_id=? WHERE id=?",
            params![account_id, row["id"].as_str().unwrap()],
        )?;
    }
    tx.execute_batch(
        "CREATE UNIQUE INDEX IF NOT EXISTS users_account_id ON users(account_id COLLATE NOCASE);",
    )?;
    // Registration/settings validate syntax; also reject missing IDs at the storage boundary.
    tx.execute_batch("CREATE TRIGGER IF NOT EXISTS users_account_id_insert BEFORE INSERT ON users WHEN NEW.account_id IS NULL OR NEW.account_id='' BEGIN SELECT RAISE(ABORT,'account ID is required'); END;
        CREATE TRIGGER IF NOT EXISTS users_account_id_update BEFORE UPDATE OF account_id ON users WHEN NEW.account_id IS NULL OR NEW.account_id='' BEGIN SELECT RAISE(ABORT,'account ID is required'); END;")?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_migration_is_additive_private_and_idempotent() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            &include_str!("schema.sql").replace(", account_id TEXT COLLATE NOCASE", ""),
        )
        .unwrap();
        for uid in ["first", "second"] {
            db.execute(
                "INSERT INTO users(id,name,email,password) VALUES(?,?,?,?)",
                params![uid, "同じ名前", format!("{uid}@example.test"), "hash"],
            )
            .unwrap();
        }
        db.execute(
            "INSERT INTO sessions VALUES('session','first',9999999999999)",
            [],
        )
        .unwrap();
        db.execute("INSERT INTO projects VALUES('project','所属')", [])
            .unwrap();
        db.execute("INSERT INTO members VALUES('project','first')", [])
            .unwrap();
        initialize(&mut db).unwrap();
        let before = list(
            &db,
            "SELECT id,name,email,password,account_id FROM users ORDER BY id",
            &[],
        )
        .unwrap();
        for row in &before {
            validate(&row["account_id"]).unwrap();
            assert!(!row["account_id"].as_str().unwrap().contains("example"));
            assert_eq!(row["password"], "hash");
        }
        assert_ne!(before[0]["account_id"], before[1]["account_id"]);
        initialize(&mut db).unwrap();
        assert_eq!(
            list(
                &db,
                "SELECT id,name,email,password,account_id FROM users ORDER BY id",
                &[]
            )
            .unwrap(),
            before
        );
        assert_eq!(
            db.query_row(
                "SELECT user_id FROM sessions WHERE token='session'",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            "first"
        );
        assert_eq!(
            db.query_row(
                "SELECT user_id FROM members WHERE project_id='project'",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            "first"
        );
        let upper = before[0]["account_id"].as_str().unwrap().to_uppercase();
        assert!(
            db.execute("UPDATE users SET account_id=? WHERE id='second'", [upper])
                .is_err()
        );
        assert!(db.execute("INSERT INTO users(id,name,email,password) VALUES('third','名前','third@example.test','hash')", []).is_err());
    }
}
