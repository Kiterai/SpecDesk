use super::*;

fn setup() -> (App, User, HeaderMap) {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(include_str!("schema.sql")).unwrap();
    let user = User {
        id: id(),
        name: "管理者".into(),
        email: "admin@example.test".into(),
        admin: true,
    };
    db.execute(
        "INSERT INTO users(id,name,email,password,admin) VALUES(?,?,?,?,1)",
        params![user.id, user.name, user.email, "old-hash"],
    )
    .unwrap();
    let token = secret();
    db.execute(
        "INSERT INTO sessions VALUES(?,?,?)",
        params![digest(&token), user.id, now() + SESSION_SECONDS * 1000],
    )
    .unwrap();
    let mut headers = HeaderMap::new();
    headers.insert(header::COOKIE, format!("session={token}").parse().unwrap());
    (
        App {
            db: Arc::new(Mutex::new(db)),
            rooms: Default::default(),
            presence: Default::default(),
            cursors: Default::default(),
            rates: Default::default(),
        },
        user,
        headers,
    )
}

fn insert_token(app: &App, kind: &str, user: Option<&str>, email: &str, expires: i64) -> String {
    let raw = secret();
    app.db()
        .execute(
            "INSERT INTO tokens VALUES(?,?,?,?,?)",
            params![digest(&raw), kind, user, email, expires],
        )
        .unwrap();
    raw
}

#[tokio::test]
async fn invite_is_single_use_and_never_grants_admin() {
    let (app, _, _) = setup();
    let token = insert_token(
        &app,
        "invite",
        None,
        "member@example.test",
        now() + INVITE_SECONDS * 1000,
    );
    let payload = json!({"token":token,"name":"参加者","account_id":"Member_2026","password":"Valid-password-2026","admin":true});
    let _ = consume_token(State(app.clone()), Json(payload.clone()))
        .await
        .unwrap();
    assert!(
        consume_token(State(app.clone()), Json(payload))
            .await
            .is_err()
    );
    let admin: bool = app
        .db()
        .query_row(
            "SELECT admin FROM users WHERE email='member@example.test'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!admin);
}

#[tokio::test]
async fn account_ids_are_required_unique_case_insensitively_and_failed_registration_keeps_token() {
    let (app, _, _) = setup();
    accounts::initialize(&mut app.db()).unwrap();
    let first = insert_token(
        &app,
        "invite",
        None,
        "first@example.test",
        now() + INVITE_SECONDS * 1000,
    );
    let second = insert_token(
        &app,
        "invite",
        None,
        "second@example.test",
        now() + INVITE_SECONDS * 1000,
    );
    for invalid in [
        Value::Null,
        json!(""),
        json!("with space"),
        json!("日本語"),
        json!("bad-id"),
        json!("a".repeat(65)),
    ] {
        assert!(consume_token(State(app.clone()), Json(json!({"token":first,"name":"同じ名前","account_id":invalid,"password":"Valid-password-2026"}))).await.is_err());
    }
    let _ = consume_token(State(app.clone()), Json(json!({"token":first,"name":"同じ名前","account_id":"Mixed_CASE1","password":"Valid-password-2026"}))).await.unwrap();
    assert!(consume_token(State(app.clone()), Json(json!({"token":second,"name":"同じ名前","account_id":"mixed_case1","password":"Valid-password-2026"}))).await.is_err());
    let _ = consume_token(State(app.clone()), Json(json!({"token":second,"name":"同じ名前","account_id":"another_2","password":"Valid-password-2026"}))).await.unwrap();
}

#[tokio::test]
async fn account_id_changes_require_confirmation_and_leave_membership_and_sessions_intact() {
    let (app, u, headers) = setup();
    accounts::initialize(&mut app.db()).unwrap();
    let old = me(State(app.clone()), headers.clone()).await.unwrap().0["account_id"].clone();
    let pid = project_create(
        State(app.clone()),
        headers.clone(),
        Json(json!({"name":"所属"})),
    )
    .await
    .unwrap()
    .0["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let payload = json!({"name":"変更後","email":u.email,"account_id":"New_ID"});
    assert!(
        settings(State(app.clone()), headers.clone(), Json(payload.clone()))
            .await
            .is_err()
    );
    assert_eq!(current(&app, &headers).unwrap().name, u.name);
    assert_eq!(
        me(State(app.clone()), headers.clone()).await.unwrap().0["account_id"],
        old
    );
    let mut confirmed = payload;
    confirmed["confirm_account_id_change"] = json!(true);
    let _ = settings(State(app.clone()), headers.clone(), Json(confirmed.clone()))
        .await
        .unwrap();
    let updated = me(State(app.clone()), headers.clone()).await.unwrap().0;
    assert_eq!(updated["id"], u.id);
    assert_eq!(updated["account_id"], "New_ID");
    member(&app.db(), &pid, &u).unwrap();
    let other = insert_token(
        &app,
        "invite",
        None,
        "other@example.test",
        now() + INVITE_SECONDS * 1000,
    );
    let _ = consume_token(State(app.clone()), Json(json!({"token":other,"name":"他の人","account_id":"Taken_ID","password":"Valid-password-2026"}))).await.unwrap();
    confirmed["account_id"] = json!("TAKEN_id");
    confirmed["name"] = json!("保存されない名前");
    confirmed["password"] = json!("Changed-password-2026");
    assert!(
        settings(State(app.clone()), headers.clone(), Json(confirmed))
            .await
            .is_err()
    );
    assert_eq!(current(&app, &headers).unwrap().name, "変更後");
    assert_eq!(
        me(State(app.clone()), headers.clone()).await.unwrap().0["account_id"],
        "New_ID"
    );
    let directory = users(State(app.clone()), headers.clone()).await.unwrap().0;
    assert!(
        directory
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row.get("email").is_none() && row["account_id"].is_string())
    );
    let detail = project(State(app.clone()), headers.clone(), Path(pid))
        .await
        .unwrap()
        .0;
    assert!(detail["members"][0].get("email").is_none());
    assert_eq!(detail["members"][0]["account_id"], "New_ID");
    assert!(
        admin_users(State(app), headers).await.unwrap().0[0]
            .get("email")
            .is_some()
    );
}

#[tokio::test]
async fn expired_invitation_is_rejected_without_creating_user() {
    let (app, _, _) = setup();
    let token = insert_token(&app, "invite", None, "expired@example.test", now() - 1);
    assert!(
        consume_token(
            State(app.clone()),
            Json(json!({"token":token,"name":"期限切れ","password":"Valid-password-2026"}))
        )
        .await
        .is_err()
    );
    let count: i64 = app
        .db()
        .query_row("SELECT count(*) FROM users", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn reset_revokes_sessions_and_all_reset_tokens() {
    let (app, user, headers) = setup();
    let first = insert_token(
        &app,
        "reset",
        Some(&user.id),
        &user.email,
        now() + VERIFY_SECONDS * 1000,
    );
    let second = insert_token(
        &app,
        "reset",
        Some(&user.id),
        &user.email,
        now() + VERIFY_SECONDS * 1000,
    );
    let _ = consume_token(
        State(app.clone()),
        Json(json!({"token":first,"password":"New-password-2026"})),
    )
    .await
    .unwrap();
    assert!(current(&app, &headers).is_err());
    assert!(
        consume_token(
            State(app.clone()),
            Json(json!({"token":second,"password":"Another-password-2026"}))
        )
        .await
        .is_err()
    );
    let hash: String = app
        .db()
        .query_row("SELECT password FROM users WHERE id=?", [user.id], |r| {
            r.get(0)
        })
        .unwrap();
    assert!(
        Argon2::default()
            .verify_password(b"New-password-2026", &PasswordHash::new(&hash).unwrap())
            .is_ok()
    );
}

#[tokio::test]
async fn email_changes_only_after_confirmation_and_invalidates_other_links() {
    let (app, user, headers) = setup();
    let first = insert_token(
        &app,
        "email",
        Some(&user.id),
        "new@example.test",
        now() + VERIFY_SECONDS * 1000,
    );
    let second = insert_token(
        &app,
        "email",
        Some(&user.id),
        "other@example.test",
        now() + VERIFY_SECONDS * 1000,
    );
    assert_eq!(current(&app, &headers).unwrap().email, user.email);
    let _ = consume_token(State(app.clone()), Json(json!({"token":first})))
        .await
        .unwrap();
    assert_eq!(current(&app, &headers).unwrap().email, "new@example.test");
    assert!(
        consume_token(State(app.clone()), Json(json!({"token":second})))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn self_demotion_and_deletion_are_blocked() {
    let (app, user, headers) = setup();
    for payload in [json!({"admin":false}), json!({"delete":true})] {
        assert!(
            user_manage(
                State(app.clone()),
                headers.clone(),
                Path(user.id.clone()),
                Json(payload)
            )
            .await
            .is_err()
        );
    }
    assert!(current(&app, &headers).unwrap().admin);
}

#[test]
fn throttle_and_image_validation() {
    let (app, _, _) = setup();
    for _ in 0..EMAIL_REQUESTS_PER_WINDOW {
        app.throttle("mail:test".into(), EMAIL_REQUESTS_PER_WINDOW)
            .unwrap();
    }
    assert_eq!(
        app.throttle("mail:test".into(), EMAIL_REQUESTS_PER_WINDOW)
            .unwrap_err()
            .0,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert!(normalized_image(b"not an image", false).is_err());
    let input = image::DynamicImage::new_rgb8(250, 180);
    let mut bytes = Cursor::new(Vec::new());
    input.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    let output = normalized_image(&bytes.into_inner(), true).unwrap();
    let output = image::load_from_memory(&output).unwrap();
    assert_eq!((output.width(), output.height()), (128, 128));
}
