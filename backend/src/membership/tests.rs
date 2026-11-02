use super::*;

fn fixture() -> (App, HeaderMap, HeaderMap, HeaderMap) {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(include_str!("../schema.sql")).unwrap();
    let mut headers = Vec::new();
    for (uid, admin) in [("alice", false), ("bob", false), ("outsider", true)] {
        db.execute(
            "INSERT INTO users(id,name,email,password,account_id,admin) VALUES(?,?,?,?,?,?)",
            params![uid, uid, format!("{uid}@example.test"), "hash", uid, admin],
        )
        .unwrap();
        db.execute(
            "INSERT INTO sessions VALUES(?,?,?)",
            params![digest(uid), uid, now() + SESSION_SECONDS * 1000],
        )
        .unwrap();
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, format!("session={uid}").parse().unwrap());
        headers.push(h);
    }
    let app = App {
        db: Arc::new(Mutex::new(db)),
        rooms: Default::default(),
        presence: Default::default(),
        cursors: Default::default(),
        rates: Default::default(),
    };
    (
        app,
        headers[0].clone(),
        headers[1].clone(),
        headers[2].clone(),
    )
}

async fn create(app: &App, h: &HeaderMap) -> String {
    project_create(
        State(app.clone()),
        h.clone(),
        Json(json!({"name":"プロジェクト"})),
    )
    .await
    .unwrap()
    .0["id"]
        .as_str()
        .unwrap()
        .into()
}

#[tokio::test]
async fn only_project_managers_can_add_manage_or_remove_members() {
    let (app, alice, bob, outsider) = fixture();
    let pid = create(&app, &alice).await;
    let _ = add_members(
        State(app.clone()),
        alice.clone(),
        Path(pid.clone()),
        Json(json!({"users":["bob"],"manager":true})),
    )
    .await
    .unwrap();
    let detail = project(State(app.clone()), bob.clone(), Path(pid.clone()))
        .await
        .unwrap()
        .0;
    assert_eq!(detail["can_manage_members"], false);
    assert!(
        detail["members"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["id"] == "bob" && m["manager"] == false)
    );
    assert!(
        detail["members"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m.get("email").is_none())
    );
    for h in [&bob, &outsider] {
        assert_eq!(
            management(State(app.clone()), h.clone(), Path(pid.clone()))
                .await
                .unwrap_err()
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            add_members(
                State(app.clone()),
                h.clone(),
                Path(pid.clone()),
                Json(json!({"users":["outsider"]}))
            )
            .await
            .unwrap_err()
            .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            set_role(
                State(app.clone()),
                h.clone(),
                Path((pid.clone(), "bob".into())),
                Json(json!({"manager":true}))
            )
            .await
            .unwrap_err()
            .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            remove(
                State(app.clone()),
                h.clone(),
                Path((pid.clone(), "alice".into()))
            )
            .await
            .unwrap_err()
            .0,
            StatusCode::FORBIDDEN
        );
    }
    let other = create(&app, &outsider).await;
    assert!(
        set_role(
            State(app.clone()),
            alice.clone(),
            Path((other, "outsider".into())),
            Json(json!({"manager":false}))
        )
        .await
        .is_err()
    );
    let _ = set_role(
        State(app.clone()),
        alice.clone(),
        Path((pid.clone(), "bob".into())),
        Json(json!({"manager":true})),
    )
    .await
    .unwrap();
    assert_eq!(
        management(State(app.clone()), bob.clone(), Path(pid.clone()))
            .await
            .unwrap()
            .0["members"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let _ = set_role(
        State(app.clone()),
        bob.clone(),
        Path((pid.clone(), "alice".into())),
        Json(json!({"manager":false})),
    )
    .await
    .unwrap();
    assert!(
        add_members(
            State(app.clone()),
            alice.clone(),
            Path(pid.clone()),
            Json(json!({"users":["outsider"]}))
        )
        .await
        .is_err()
    );
    assert!(
        set_role(
            State(app.clone()),
            bob.clone(),
            Path((pid.clone(), "bob".into())),
            Json(json!({"manager":false}))
        )
        .await
        .is_err()
    );
    assert!(
        remove(
            State(app.clone()),
            bob.clone(),
            Path((pid.clone(), "bob".into()))
        )
        .await
        .is_err()
    );
    let _ = remove(
        State(app.clone()),
        bob.clone(),
        Path((pid.clone(), "alice".into())),
    )
    .await
    .unwrap();
    assert!(
        project(State(app.clone()), alice, Path(pid.clone()))
            .await
            .is_err()
    );
    assert_eq!(members(&app.db(), &pid).unwrap().len(), 1);
    assert!(is_manager(&app.db(), &pid, "bob").unwrap());
    // System administration must not delete the last manager even if ordinary members remain.
    let _ = add_members(
        State(app.clone()),
        bob.clone(),
        Path(pid.clone()),
        Json(json!({"users":["alice"]})),
    )
    .await
    .unwrap();
    assert!(
        user_manage(
            State(app.clone()),
            outsider,
            Path("bob".into()),
            Json(json!({"delete":true}))
        )
        .await
        .is_err()
    );
    // A failed batch does not add any partial members.
    assert!(
        add_members(
            State(app.clone()),
            bob,
            Path(pid.clone()),
            Json(json!({"users":["outsider","missing"]}))
        )
        .await
        .is_err()
    );
    assert!(
        !members(&app.db(), &pid)
            .unwrap()
            .iter()
            .any(|m| m["id"] == "outsider")
    );
}

#[test]
fn legacy_projects_promote_only_the_first_member_and_keep_existing_roles() {
    let (app, _, _, _) = fixture();
    let db = app.db();
    db.execute_batch("INSERT INTO projects VALUES('p','既存'); INSERT INTO members VALUES('p','bob'); INSERT INTO members VALUES('p','alice');").unwrap();
    initialize(&db).unwrap();
    assert!(is_manager(&db, "p", "bob").unwrap());
    assert!(!is_manager(&db, "p", "alice").unwrap());
    db.execute("INSERT INTO project_managers VALUES('p','alice')", [])
        .unwrap();
    db.execute("DELETE FROM project_managers WHERE user_id='bob'", [])
        .unwrap();
    initialize(&db).unwrap();
    assert!(!is_manager(&db, "p", "bob").unwrap());
    assert!(is_manager(&db, "p", "alice").unwrap());
    db.execute(
        "DELETE FROM members WHERE project_id='p' AND user_id='alice'",
        [],
    )
    .unwrap();
    assert!(!is_manager(&db, "p", "alice").unwrap());
}
