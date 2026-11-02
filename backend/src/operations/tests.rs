use super::*;

struct Fixture {
    app: App,
    headers: HeaderMap,
    outsider: HeaderMap,
    specs: [String; 2],
    development: String,
    updated: i64,
}

fn fixture() -> Fixture {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(include_str!("../schema.sql")).unwrap();
    let mut headers = Vec::new();
    let member_id = id();
    for uid in [&member_id, &id()] {
        db.execute(
            "INSERT INTO users(id,name,email,password) VALUES(?,?,?,?)",
            params![uid, uid, format!("{uid}@example.test"), "test-hash"],
        )
        .unwrap();
        let raw = secret();
        db.execute(
            "INSERT INTO sessions VALUES(?,?,?)",
            params![digest(&raw), uid, now() + SESSION_SECONDS * 1000],
        )
        .unwrap();
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, format!("session={raw}").parse().unwrap());
        headers.push(h);
    }
    let pid = id();
    db.execute(
        "INSERT INTO projects VALUES(?,?)",
        params![pid, "プロジェクト"],
    )
    .unwrap();
    db.execute("INSERT INTO members VALUES(?,?)", params![pid, member_id])
        .unwrap();
    let specs = [id(), id()];
    let updated = now() - 1000;
    let snapshot = LoroDoc::new().export(ExportMode::Snapshot).unwrap();
    for sid in &specs {
        db.execute(
            "INSERT INTO specs VALUES(?,?,?,?,?,?)",
            params![sid, pid, "仕様書", "", snapshot, updated],
        )
        .unwrap();
    }
    let development = id();
    db.execute(
        "INSERT INTO developments VALUES(?,?,?,?)",
        params![development, pid, "開発 A", updated],
    )
    .unwrap();
    for sid in &specs {
        db.execute(
            "INSERT INTO development_specs VALUES(?,?,?)",
            params![development, sid, updated],
        )
        .unwrap();
    }
    db.execute(
        "INSERT INTO assets VALUES(?,?,?,?)",
        params![id(), specs[0], "test.png", b"test".as_slice()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO revisions VALUES(?,?,?,?,?,?,?,?)",
        params![
            id(),
            specs[0],
            member_id,
            "ユーザ",
            "仕様書",
            "",
            "",
            updated
        ],
    )
    .unwrap();
    Fixture {
        app: App {
            db: Arc::new(Mutex::new(db)),
            rooms: Default::default(),
            presence: Default::default(),
            cursors: Default::default(),
            rates: Default::default(),
        },
        headers: headers.remove(0),
        outsider: headers.remove(0),
        specs,
        development,
        updated,
    }
}

#[tokio::test]
async fn renaming_preserves_timestamps_and_application_state() {
    let f = fixture();
    let _ = spec_title(
        State(f.app.clone()),
        f.headers.clone(),
        Path(f.specs[0].clone()),
        Json(json!({"title":"改名した仕様"})),
    )
    .await
    .unwrap();
    let _ = development_rename(
        State(f.app.clone()),
        f.headers.clone(),
        Path(f.development.clone()),
        Json(json!({"name":"改名した開発"})),
    )
    .await
    .unwrap();
    let db = f.app.db();
    let (title, updated): (String, i64) = db
        .query_row(
            "SELECT title,updated FROM specs WHERE id=?",
            [&f.specs[0]],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(title, "改名した仕様");
    assert_eq!(updated, f.updated);
    let (name, updated): (String, i64) = db
        .query_row(
            "SELECT name,updated FROM developments WHERE id=?",
            [&f.development],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(name, "改名した開発");
    assert_eq!(updated, f.updated);
    assert_eq!(
        db.query_row(
            "SELECT applied FROM development_specs WHERE development_id=? AND spec_id=?",
            params![f.development, f.specs[0]],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        f.updated
    );
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM revisions WHERE spec_id=?",
            [&f.specs[0]],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        2
    );
}

#[tokio::test]
async fn referenced_spec_cannot_be_deleted_and_lists_referencing_developments() {
    let f = fixture();
    let references = spec_references(
        State(f.app.clone()),
        f.headers.clone(),
        Path(f.specs[0].clone()),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(references[0]["name"], "開発 A");
    let response = spec_delete(
        State(f.app.clone()),
        f.headers.clone(),
        Path(f.specs[0].clone()),
    )
    .await
    .unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let bytes = axum::body::to_bytes(response.into_body(), MAX_TEXT)
        .await
        .unwrap();
    let result: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(result["developments"][0]["id"], f.development);
    assert_eq!(result["developments"][0]["name"], "開発 A");
    assert_eq!(
        f.app
            .db()
            .query_row("SELECT count(*) FROM specs", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );
}

#[tokio::test]
async fn removing_a_reference_retains_the_spec_and_rejects_the_last_reference() {
    let f = fixture();
    let _ = development_remove_spec(
        State(f.app.clone()),
        f.headers.clone(),
        Path((f.development.clone(), f.specs[0].clone())),
    )
    .await
    .unwrap();
    let result = development_remove_spec(
        State(f.app.clone()),
        f.headers.clone(),
        Path((f.development.clone(), f.specs[1].clone())),
    )
    .await
    .unwrap_err();
    assert_eq!(result.0, StatusCode::CONFLICT);
    let db = f.app.db();
    for table in ["specs", "assets", "revisions"] {
        assert!(
            db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                .get::<_, i64>(0))
                .unwrap()
                > 0
        );
    }
    assert_eq!(
        db.query_row("SELECT count(*) FROM development_specs", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        db.query_row("SELECT updated FROM specs WHERE id=?", [&f.specs[0]], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        f.updated
    );
}

#[tokio::test]
async fn deleting_a_development_retains_specs_but_removes_references() {
    let f = fixture();
    let _ = development_delete(
        State(f.app.clone()),
        f.headers.clone(),
        Path(f.development.clone()),
    )
    .await
    .unwrap();
    let db = f.app.db();
    assert_eq!(
        db.query_row("SELECT count(*) FROM development_specs", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM specs", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );
}

#[tokio::test]
async fn deleting_an_unreferenced_spec_cascades_its_assets_and_history_only() {
    let f = fixture();
    let _ = development_remove_spec(
        State(f.app.clone()),
        f.headers.clone(),
        Path((f.development.clone(), f.specs[0].clone())),
    )
    .await
    .unwrap();
    let response = spec_delete(
        State(f.app.clone()),
        f.headers.clone(),
        Path(f.specs[0].clone()),
    )
    .await
    .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let db = f.app.db();
    assert_eq!(
        db.query_row("SELECT count(*) FROM specs", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    for table in ["assets", "revisions"] {
        assert_eq!(
            db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
    assert_eq!(
        db.query_row("SELECT count(*) FROM development_specs", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn non_members_cannot_manage_names_references_or_deletions() {
    let f = fixture();
    assert_eq!(
        spec_title(
            State(f.app.clone()),
            f.outsider.clone(),
            Path(f.specs[0].clone()),
            Json(json!({"title":"不正"}))
        )
        .await
        .unwrap_err()
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        development_rename(
            State(f.app.clone()),
            f.outsider.clone(),
            Path(f.development.clone()),
            Json(json!({"name":"不正"}))
        )
        .await
        .unwrap_err()
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        spec_references(
            State(f.app.clone()),
            f.outsider.clone(),
            Path(f.specs[0].clone())
        )
        .await
        .unwrap_err()
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        spec_delete(
            State(f.app.clone()),
            f.outsider.clone(),
            Path(f.specs[0].clone())
        )
        .await
        .unwrap_err()
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        development_delete(
            State(f.app.clone()),
            f.outsider.clone(),
            Path(f.development.clone())
        )
        .await
        .unwrap_err()
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        development_remove_spec(
            State(f.app.clone()),
            f.outsider.clone(),
            Path((f.development.clone(), f.specs[0].clone()))
        )
        .await
        .unwrap_err()
        .0,
        StatusCode::FORBIDDEN
    );
}
