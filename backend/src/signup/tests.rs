use super::*;

fn app() -> App {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(include_str!("../schema.sql")).unwrap();
    accounts::initialize(&mut db).unwrap();
    App {
        db: Arc::new(Mutex::new(db)),
        rooms: Default::default(),
        presence: Default::default(),
        cursors: Default::default(),
        rates: Default::default(),
    }
}

#[tokio::test]
async fn signup_tokens_last_fifteen_minutes_require_confirmation_and_are_single_use() {
    let app = app();
    let before = now();
    let token = create_token(&app.db(), "new@example.test", true)
        .unwrap()
        .unwrap();
    let sibling = create_token(&app.db(), "new@example.test", true)
        .unwrap()
        .unwrap();
    let expires: i64 = app
        .db()
        .query_row(
            "SELECT expires FROM tokens WHERE token=?",
            [digest(&token)],
            |r| r.get(0),
        )
        .unwrap();
    assert!(expires >= before + SIGNUP_SECONDS * 1000 && expires <= now() + SIGNUP_SECONDS * 1000);
    assert_eq!(
        app.db()
            .query_row("SELECT count(*) FROM users", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        token_info_with_signup(&app, &token, true).unwrap().0["kind"],
        "signup"
    );
    assert!(token_info_with_signup(&app, &token, false).is_err());
    let payload = json!({"token":token,"name":"新規ユーザ","account_id":"New_User","password":"Signup-password-2026","admin":true});
    assert!(
        consume_token_with_signup(app.clone(), payload.clone(), false)
            .await
            .is_err()
    );
    let _ = consume_token_with_signup(app.clone(), payload.clone(), true)
        .await
        .unwrap();
    assert!(
        consume_token_with_signup(app.clone(), payload, true)
            .await
            .is_err()
    );
    assert!(token_info_with_signup(&app, &sibling, true).is_err());
    let row = list(&app.db(), "SELECT email,account_id,admin FROM users", &[]).unwrap();
    assert_eq!(row[0]["account_id"], "New_User");
    assert_eq!(row[0]["email"], "new@example.test");
    assert_eq!(row[0]["admin"], 0);
    assert!(
        create_token(&app.db(), "NEW@example.test", true)
            .unwrap()
            .is_none()
    );
    assert!(create_token(&app.db(), "other@example.test", false).is_err());
}

#[tokio::test]
async fn expired_signup_rejects_completion_and_disabled_signup_keeps_invites_working() {
    let app = app();
    let expired = create_token(&app.db(), "expired@example.test", true)
        .unwrap()
        .unwrap();
    app.db()
        .execute(
            "UPDATE tokens SET expires=? WHERE token=?",
            params![now() - 1, digest(&expired)],
        )
        .unwrap();
    assert!(token_info_with_signup(&app, &expired, true).is_err());
    assert!(consume_token_with_signup(app.clone(),json!({"token":expired,"name":"期限切れ","account_id":"Expired","password":"Signup-password-2026"}),true).await.is_err());
    let invite = secret();
    app.db()
        .execute(
            "INSERT INTO tokens VALUES(?,?,?,?,?)",
            params![
                digest(&invite),
                "invite",
                Option::<String>::None,
                "invite@example.test",
                now() + INVITE_SECONDS * 1000
            ],
        )
        .unwrap();
    assert_eq!(
        token_info_with_signup(&app, &invite, false).unwrap().0["kind"],
        "invite"
    );
    let _ = consume_token_with_signup(app.clone(),json!({"token":invite,"name":"招待","account_id":"Invited","password":"Signup-password-2026"}),false).await.unwrap();
}
