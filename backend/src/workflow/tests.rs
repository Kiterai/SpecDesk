use super::*;

struct Fixture {
    app: App,
    member: HeaderMap,
    outsider: HeaderMap,
}

#[tokio::test]
async fn implementation_review_cards_distinguish_answers_from_completion_closure() {
    let f = fixture();
    let iid = begin(&f).await;
    let mut answered = Vec::new();
    for decision in ["approved", "changes_requested"] {
        let rid = request(&f, &iid, &f.member).await;
        let _ = review_answer(
            State(f.app.clone()),
            f.member.clone(),
            Path(rid.clone()),
            Json(json!({"body":"回答","decision":decision})),
        )
        .await
        .unwrap();
        answered.push((rid, decision));
    }
    let unanswered = request(&f, &iid, &f.member).await;
    let _ = complete(State(f.app.clone()), f.member.clone(), Path(iid.clone()))
        .await
        .unwrap();
    let detail = implementation(State(f.app.clone()), f.member.clone(), Path(iid))
        .await
        .unwrap()
        .0;
    let reviews = detail["reviews"].as_array().unwrap();
    for (rid, decision) in answered {
        let row = reviews.iter().find(|row| row["id"] == rid).unwrap();
        assert_eq!(row["decision"], decision);
        assert!(row["close_reason"].is_null());
    }
    let row = reviews.iter().find(|row| row["id"] == unanswered).unwrap();
    assert!(row["decision"].is_null());
    assert_eq!(row["close_reason"], "implementation_completed");
}

#[tokio::test]
async fn first_implementation_diff_is_an_addition_and_has_no_invented_legacy_baseline() {
    let f = fixture();
    f.app
        .db()
        .execute(
            "UPDATE development_specs SET applied=42 WHERE development_id='d'",
            [],
        )
        .unwrap();
    let iid = begin(&f).await;
    let row = implementation_diff(State(f.app.clone()), f.member.clone(), Path(iid))
        .await
        .unwrap()
        .0;
    assert_eq!(row["initial"], true);
    assert!(row["previous_implementation_id"].is_null());
    assert_eq!(row["specs"][0]["change"], "added");
    assert!(row["specs"][0]["previous"].is_null());
    assert!(
        row["specs"][0]["unified_diff"]
            .as_str()
            .unwrap()
            .contains("+開始時の本文")
    );
    assert_eq!(row["assets"][0]["change"], "added");
}

#[tokio::test]
async fn implementation_diff_compares_frozen_starts_and_includes_reference_title_and_asset_changes()
{
    let f = fixture();
    f.app.db().execute_batch("INSERT INTO specs SELECT 'removed',project_id,'外した仕様','old body',snapshot,updated FROM specs WHERE id='s'; INSERT INTO development_specs VALUES('d','removed',NULL);").unwrap();
    let first = begin(&f).await;
    let _ = complete(State(f.app.clone()), f.member.clone(), Path(first.clone()))
        .await
        .unwrap();
    f.app.db().execute_batch("UPDATE specs SET title='改名',body='新しい本文',updated=updated+1 WHERE id='s'; DELETE FROM development_specs WHERE spec_id='removed'; INSERT INTO specs SELECT 'added',project_id,'追加した仕様','added body',snapshot,updated FROM specs WHERE id='s'; INSERT INTO development_specs VALUES('d','added',NULL); DELETE FROM assets WHERE spec_id='s'; INSERT INTO assets VALUES('new-asset','added','new.png',x'010203');").unwrap();
    let second = begin(&f).await;
    let before = implementation_diff(State(f.app.clone()), f.member.clone(), Path(second.clone()))
        .await
        .unwrap()
        .0;
    assert_eq!(before["previous_implementation_id"], first);
    let changes = before["specs"].as_array().unwrap();
    assert_eq!(changes.len(), 3);
    assert_eq!(
        changes
            .iter()
            .find(|row| row["spec_id"] == "removed")
            .unwrap()["change"],
        "removed"
    );
    assert_eq!(
        changes
            .iter()
            .find(|row| row["spec_id"] == "added")
            .unwrap()["change"],
        "added"
    );
    let edited = changes.iter().find(|row| row["spec_id"] == "s").unwrap();
    assert_eq!(edited["previous"]["title"], "s");
    assert_eq!(edited["current"]["title"], "改名");
    assert_eq!(edited["current"]["body"], "新しい本文");
    assert_eq!(before["assets"].as_array().unwrap().len(), 2);
    let _ = complete(State(f.app.clone()), f.member.clone(), Path(second.clone()))
        .await
        .unwrap();
    f.app
        .db()
        .execute("UPDATE specs SET body='さらに新しい本文' WHERE id='s'", [])
        .unwrap();
    let third = begin(&f).await;
    let after = implementation_diff(State(f.app.clone()), f.member.clone(), Path(second.clone()))
        .await
        .unwrap()
        .0;
    assert_eq!(before, after);
    // Same-clock starts still use creation order, not random UUID ordering.
    f.app
        .db()
        .execute("UPDATE implementations SET started=1", [])
        .unwrap();
    assert_eq!(
        implementation_diff(State(f.app.clone()), f.member.clone(), Path(third))
            .await
            .unwrap()
            .0["previous_implementation_id"],
        second
    );
}

#[tokio::test]
async fn unchanged_and_title_only_snapshots_do_not_invent_body_changes() {
    let f = fixture();
    let first = begin(&f).await;
    let _ = complete(State(f.app.clone()), f.member.clone(), Path(first))
        .await
        .unwrap();
    let second = begin(&f).await;
    let row = implementation_diff(State(f.app.clone()), f.member.clone(), Path(second.clone()))
        .await
        .unwrap()
        .0;
    assert!(row["specs"].as_array().unwrap().is_empty());
    assert!(row["assets"].as_array().unwrap().is_empty());
    let _ = complete(State(f.app.clone()), f.member.clone(), Path(second))
        .await
        .unwrap();
    f.app
        .db()
        .execute("UPDATE specs SET title='タイトルだけ' WHERE id='s'", [])
        .unwrap();
    let third = begin(&f).await;
    let row = implementation_diff(State(f.app.clone()), f.member.clone(), Path(third))
        .await
        .unwrap()
        .0;
    assert_eq!(row["specs"][0]["change"], "modified");
    assert_eq!(row["specs"][0]["unified_diff"], "");
}

#[tokio::test]
async fn implementation_diff_is_scoped_for_members_and_revocable_workers() {
    let f = fixture();
    let iid = begin(&f).await;
    assert_eq!(
        implementation_diff(State(f.app.clone()), f.outsider.clone(), Path(iid.clone()))
            .await
            .unwrap_err()
            .0,
        StatusCode::FORBIDDEN
    );
    let (wid, headers) = register(&f).await;
    assert_eq!(
        implementation_diff(State(f.app.clone()), headers.clone(), Path(iid.clone()))
            .await
            .unwrap()
            .0["implementation_id"],
        iid
    );
    let other = start(State(f.app.clone()), f.member.clone(), Path("other".into()))
        .await
        .unwrap()
        .0["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        implementation_diff(State(f.app.clone()), headers.clone(), Path(other))
            .await
            .unwrap_err()
            .0,
        StatusCode::FORBIDDEN
    );
    let _ = worker_revoke(
        State(f.app.clone()),
        f.member.clone(),
        Path(("d".into(), wid)),
    )
    .await
    .unwrap();
    assert_eq!(
        implementation_diff(State(f.app.clone()), headers, Path(iid))
            .await
            .unwrap_err()
            .0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn home_reviews_include_only_open_requests_in_member_projects() {
    let f = fixture();
    let iid = begin(&f).await;
    let rid = request(&f, &iid, &f.member).await;
    f.app.db().execute_batch("INSERT INTO projects VALUES('private','別プロジェクト'); INSERT INTO members VALUES('private','outsider'); INSERT INTO developments VALUES('private-dev','private','別開発',1); INSERT INTO implementations VALUES('private-implementation','private-dev','in_progress',1,NULL,'outsider',NULL); INSERT INTO review_requests VALUES('private-review','private-implementation','非公開レビュー','','open',1,'outsider');").unwrap();
    let visible = pending_reviews(State(f.app.clone()), f.member.clone())
        .await
        .unwrap()
        .0;
    assert_eq!(visible.as_array().unwrap().len(), 1);
    assert_eq!(visible[0]["id"], rid);
    assert_eq!(visible[0]["project_name"], "プロジェクト");
    assert_eq!(visible[0]["development_name"], "d");
    let outsider = pending_reviews(State(f.app.clone()), f.outsider.clone())
        .await
        .unwrap()
        .0;
    assert_eq!(outsider.as_array().unwrap().len(), 1);
    assert_eq!(outsider[0]["id"], "private-review");
    let _ = review_answer(
        State(f.app.clone()),
        f.member.clone(),
        Path(rid),
        Json(json!({"body":"承認","decision":"approved"})),
    )
    .await
    .unwrap();
    assert!(
        pending_reviews(State(f.app.clone()), f.member.clone())
            .await
            .unwrap()
            .0
            .as_array()
            .unwrap()
            .is_empty()
    );
    request(&f, &iid, &f.member).await;
    let _ = complete(State(f.app.clone()), f.member.clone(), Path(iid))
        .await
        .unwrap();
    assert!(
        pending_reviews(State(f.app.clone()), f.member.clone())
            .await
            .unwrap()
            .0
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        pending_reviews(State(f.app.clone()), HeaderMap::new())
            .await
            .unwrap_err()
            .0,
        StatusCode::UNAUTHORIZED
    );
}
fn fixture() -> Fixture {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(include_str!("../schema.sql")).unwrap();
    for uid in ["member", "outsider"] {
        db.execute(
            "INSERT INTO users(id,name,email,password) VALUES(?,?,?,?)",
            params![uid, uid, format!("{uid}@example.test"), "hash"],
        )
        .unwrap();
        db.execute(
            "INSERT INTO sessions VALUES(?,?,?)",
            params![digest(uid), uid, now() + 100_000],
        )
        .unwrap();
    }
    db.execute("INSERT INTO projects VALUES('p','プロジェクト')", [])
        .unwrap();
    db.execute("INSERT INTO members VALUES('p','member')", [])
        .unwrap();
    let snapshot = LoroDoc::new().export(ExportMode::Snapshot).unwrap();
    for (did, sid) in [("d", "s"), ("other", "other-spec")] {
        db.execute(
            "INSERT INTO developments VALUES(?,'p',?,1)",
            params![did, did],
        )
        .unwrap();
        db.execute(
            "INSERT INTO specs VALUES(?,'p',?,'開始時の本文',?,1)",
            params![sid, sid, snapshot],
        )
        .unwrap();
        db.execute(
            "INSERT INTO development_specs VALUES(?,?,NULL)",
            params![did, sid],
        )
        .unwrap();
        db.execute(
            "INSERT INTO assets VALUES(?,?,?,?)",
            params![format!("asset-{sid}"), sid, "test.png", b"png".as_slice()],
        )
        .unwrap();
    }
    let headers = |token: &str| {
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, format!("session={token}").parse().unwrap());
        h
    };
    Fixture {
        app: App {
            db: Arc::new(Mutex::new(db)),
            rooms: Default::default(),
            presence: Default::default(),
            cursors: Default::default(),
            rates: Default::default(),
        },
        member: headers("member"),
        outsider: headers("outsider"),
    }
}

async fn draft(f: &Fixture, h: &HeaderMap, title: &str, body: &str) -> Value {
    provisional::worker_create(
        State(f.app.clone()),
        h.clone(),
        Json(json!({"title":title,"body":body})),
    )
    .await
    .unwrap()
    .0
}
async fn update_draft(f: &Fixture, h: &HeaderMap, row: &Value, body: &str) -> Value {
    provisional::worker_update(
        State(f.app.clone()),
        h.clone(),
        Path(row["id"].as_str().unwrap().into()),
        Json(json!({"expected_updated":row["updated"],"body":body})),
    )
    .await
    .unwrap()
    .0
}
#[tokio::test]
async fn provisional_workers_keep_history_and_unchanged_character_authorship_and_reject_stale_writes()
 {
    let f = fixture();
    let (_, h) = register(&f).await;
    // Baseline capability does not require review/complete permissions.
    f.app
        .db()
        .execute("UPDATE workers SET permissions='[]'", [])
        .unwrap();
    let row = draft(&f, &h, "暫定", "unchanged 🙂\nold\n").await;
    let sid = row["id"].as_str().unwrap().to_owned();
    let before = collaboration::initial_state(&f.app, &sid).unwrap();
    let next = update_draft(&f, &h, &row, "unchanged 🙂\nnew\n").await;
    assert!(next["updated"].as_i64() > row["updated"].as_i64());
    let after = collaboration::initial_state(&f.app, &sid).unwrap();
    let old = LoroDoc::new();
    old.import(&STANDARD.decode(before["data"].as_str().unwrap()).unwrap())
        .unwrap();
    let new = LoroDoc::new();
    new.import(&STANDARD.decode(after["data"].as_str().unwrap()).unwrap())
        .unwrap();
    // Loro's update diff retains the original IDs of unchanged characters.
    assert_eq!(
        old.get_text("content")
            .get_cursor(0, loro::cursor::Side::Middle)
            .unwrap()
            .id,
        new.get_text("content")
            .get_cursor(0, loro::cursor::Side::Middle)
            .unwrap()
            .id
    );
    let history = provisional::worker_history(State(f.app.clone()), h.clone(), Path(sid.clone()))
        .await
        .unwrap()
        .0;
    assert!(history.as_array().unwrap().len() >= 3);
    assert!(
        history
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["user_name"] == "AI worker")
    );
    assert!(
        history
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["body"] == "unchanged 🙂\nnew\n")
    );
    let error = provisional::worker_update(
        State(f.app.clone()),
        h.clone(),
        Path(sid.clone()),
        Json(json!({"expected_updated":row["updated"],"title":"stale","body":"overwrite"})),
    )
    .await
    .unwrap_err();
    assert_eq!(error.0, StatusCode::CONFLICT);
    assert_eq!(
        provisional::worker_get(State(f.app.clone()), h.clone(), Path(sid.clone()))
            .await
            .unwrap()
            .0,
        next
    );
    // Title/body must commit atomically when validation fails.
    assert!(
        provisional::worker_update(
            State(f.app.clone()),
            h.clone(),
            Path(sid.clone()),
            Json(json!({"expected_updated":next["updated"],"title":"changed","body":123}))
        )
        .await
        .is_err()
    );
    assert_eq!(
        provisional::worker_get(State(f.app.clone()), h.clone(), Path(sid.clone()))
            .await
            .unwrap()
            .0,
        next
    );
    assert!(
        provisional::worker_delete(
            State(f.app.clone()),
            h.clone(),
            Path(sid.clone()),
            Json(json!({"expected_updated":row["updated"]}))
        )
        .await
        .is_err()
    );
    let _ = provisional::worker_delete(
        State(f.app.clone()),
        h,
        Path(sid.clone()),
        Json(json!({"expected_updated":next["updated"]})),
    )
    .await
    .unwrap();
    assert!(collaboration::initial_state(&f.app, &sid).is_err());
    assert_eq!(
        f.app
            .db()
            .query_row(
                "SELECT count(*) FROM revisions WHERE spec_id=?",
                [sid],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn provisional_user_lock_covers_existing_editors_titles_deletion_and_reference_injection() {
    let f = fixture();
    let (_, h) = register(&f).await;
    let row = draft(&f, &h, "draft", "body").await;
    let sid = row["id"].as_str().unwrap().to_owned();
    let user = current(&f.app, &f.member).unwrap();
    assert!(
        project(State(f.app.clone()), f.member.clone(), Path("p".into()))
            .await
            .unwrap()
            .0["specs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["id"] != sid)
    );
    assert!(add_specs(&f.app.db(), "other", "p", &json!({"specs":[sid]})).is_err());
    let doc = LoroDoc::new();
    let snapshot: Vec<u8> = f
        .app
        .db()
        .query_row("SELECT snapshot FROM specs WHERE id=?", [&sid], |r| {
            r.get(0)
        })
        .unwrap();
    doc.import(&snapshot).unwrap();
    doc.get_text("content").insert(4, " before").unwrap();
    collaboration::merge(
        &f.app,
        &sid,
        &user,
        &STANDARD.encode(doc.export(ExportMode::Snapshot).unwrap()),
    )
    .unwrap();
    let iid = begin(&f).await;
    assert!(
        spec(State(f.app.clone()), f.member.clone(), Path(sid.clone()))
            .await
            .unwrap()
            .0["read_only"]
            .as_bool()
            .unwrap()
    );
    assert_eq!(
        spec_title(
            State(f.app.clone()),
            f.member.clone(),
            Path(sid.clone()),
            Json(json!({"title":"blocked"}))
        )
        .await
        .unwrap_err()
        .0,
        StatusCode::CONFLICT
    );
    assert!(
        operations::spec_delete(State(f.app.clone()), f.member.clone(), Path(sid.clone()))
            .await
            .is_err()
    );
    assert!(
        provisional::user_create(State(f.app.clone()), f.member.clone(), Path("d".into()))
            .await
            .is_err()
    );
    doc.get_text("content").insert(0, "blocked").unwrap();
    assert_eq!(
        collaboration::merge(
            &f.app,
            &sid,
            &user,
            &STANDARD.encode(doc.export(ExportMode::Snapshot).unwrap())
        )
        .unwrap_err()
        .0,
        StatusCode::CONFLICT
    );
    let live = provisional::worker_get(State(f.app.clone()), h.clone(), Path(sid.clone()))
        .await
        .unwrap()
        .0;
    let updated = update_draft(&f, &h, &live, "worker during implementation").await;
    assert_eq!(updated["body"], "worker during implementation");
    let other =
        provisional::user_create(State(f.app.clone()), f.member.clone(), Path("other".into()))
            .await
            .unwrap()
            .0;
    assert!(
        provisional::worker_get(
            State(f.app.clone()),
            h.clone(),
            Path(other["id"].as_str().unwrap().into())
        )
        .await
        .is_err()
    );
    assert!(
        provisional::worker_get(State(f.app.clone()), h.clone(), Path("s".into()))
            .await
            .is_err()
    );
    let _ = complete(State(f.app.clone()), f.member.clone(), Path(iid))
        .await
        .unwrap();
    let _ = spec_title(
        State(f.app.clone()),
        f.member.clone(),
        Path(sid.clone()),
        Json(json!({"title":"unlocked"})),
    )
    .await
    .unwrap();
    let wid = worker(&f.app, &h).unwrap().0;
    let _ = worker_revoke(
        State(f.app.clone()),
        f.member.clone(),
        Path(("d".into(), wid)),
    )
    .await
    .unwrap();
    assert!(
        provisional::worker_get(State(f.app.clone()), h.clone(), Path(sid))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn provisional_diffs_freeze_start_and_completion_including_added_removed_and_assets() {
    let f = fixture();
    let (_, h) = register(&f).await;
    let row = draft(&f, &h, "draft", "start").await;
    let removed = draft(&f, &h, "removed", "remove me").await;
    let sid = row["id"].as_str().unwrap();
    f.app
        .db()
        .execute(
            "INSERT INTO assets VALUES('draft-image',?,'start.png',x'0102')",
            [sid],
        )
        .unwrap();
    let iid = begin(&f).await;
    assert!(
        completion_diff(State(f.app.clone()), h.clone(), Path(iid.clone()))
            .await
            .is_err()
    );
    let first = implementation_diff(State(f.app.clone()), h.clone(), Path(iid.clone()))
        .await
        .unwrap()
        .0;
    assert!(
        first["specs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["spec_id"] == sid && s["provisional"] == true)
    );
    let updated = update_draft(&f, &h, &row, "finish").await;
    let added = draft(&f, &h, "added during implementation", "new").await;
    let _ = provisional::worker_delete(
        State(f.app.clone()),
        h.clone(),
        Path(removed["id"].as_str().unwrap().into()),
        Json(json!({"expected_updated":removed["updated"]})),
    )
    .await
    .unwrap();
    f.app
        .db()
        .execute(
            "UPDATE assets SET name='finish.png',bytes=x'0304' WHERE id='draft-image'",
            [],
        )
        .unwrap();
    let _ = complete(State(f.app.clone()), f.member.clone(), Path(iid.clone()))
        .await
        .unwrap();
    let ending = completion_diff(State(f.app.clone()), h.clone(), Path(iid.clone()))
        .await
        .unwrap()
        .0;
    let specs = ending["specs"].as_array().unwrap();
    assert_eq!(specs.len(), 3);
    assert!(specs.iter().all(|s| s["provisional"] == true));
    assert!(specs.iter().any(|s| s["spec_id"] == sid
        && s["previous"]["body"] == "start"
        && s["current"]["body"] == "finish"));
    assert!(
        specs
            .iter()
            .any(|s| s["spec_id"] == removed["id"] && s["change"] == "removed")
    );
    assert!(
        specs
            .iter()
            .any(|s| s["spec_id"] == added["id"] && s["change"] == "added")
    );
    assert_eq!(ending["assets"][0]["change"], "modified");
    assert!(
        ending["assets"][0]["current"]["url"]
            .as_str()
            .unwrap()
            .contains("end-assets")
    );
    let _ = update_draft(&f, &h, &updated, "later").await;
    f.app
        .db()
        .execute("DELETE FROM assets WHERE id='draft-image'", [])
        .unwrap();
    assert_eq!(
        completion_diff(State(f.app.clone()), h.clone(), Path(iid.clone()))
            .await
            .unwrap()
            .0,
        ending
    );
    assert_eq!(
        implementation_diff(State(f.app.clone()), h.clone(), Path(iid.clone()))
            .await
            .unwrap()
            .0,
        first
    );
    assert!(
        end_asset(
            State(f.app.clone()),
            h.clone(),
            Path((iid.clone(), "draft-image".into()))
        )
        .await
        .is_ok()
    );
    assert!(
        end_asset(
            State(f.app.clone()),
            f.outsider.clone(),
            Path((iid.clone(), "draft-image".into()))
        )
        .await
        .is_err()
    );
    let next = begin(&f).await;
    let diff = implementation_diff(State(f.app.clone()), h, Path(next))
        .await
        .unwrap()
        .0;
    assert!(
        diff["specs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["spec_id"] == sid
                && s["previous"]["body"] == "start"
                && s["current"]["body"] == "later")
    );
}
async fn begin(f: &Fixture) -> String {
    start(State(f.app.clone()), f.member.clone(), Path("d".into()))
        .await
        .unwrap()
        .0["id"]
        .as_str()
        .unwrap()
        .into()
}
async fn register(f: &Fixture) -> (String, HeaderMap) {
    let value = worker_create(
        State(f.app.clone()),
        f.member.clone(),
        Path("d".into()),
        Json(json!({"name":"AI worker","permissions":["review","complete"]})),
    )
    .await
    .unwrap()
    .0;
    let mut headers = HeaderMap::new();
    headers.insert(
        header::AUTHORIZATION,
        format!("Bearer {}", value["api_key"].as_str().unwrap())
            .parse()
            .unwrap(),
    );
    (value["id"].as_str().unwrap().into(), headers)
}

#[tokio::test]
async fn worker_permissions_default_to_baseline_and_change_without_reissuing_keys() {
    let f = fixture();
    let iid = begin(&f).await;
    let created = worker_create(
        State(f.app.clone()),
        f.member.clone(),
        Path("d".into()),
        Json(json!({"name":"read only"})),
    )
    .await
    .unwrap()
    .0;
    let wid = created["id"].as_str().unwrap().to_owned();
    let mut h = HeaderMap::new();
    h.insert(
        header::AUTHORIZATION,
        format!("Bearer {}", created["api_key"].as_str().unwrap())
            .parse()
            .unwrap(),
    );
    assert_eq!(created["permissions"], json!([]));
    assert!(
        implementation(State(f.app.clone()), h.clone(), Path(iid.clone()))
            .await
            .is_ok()
    );
    assert_eq!(
        complete(State(f.app.clone()), h.clone(), Path(iid.clone()))
            .await
            .unwrap_err()
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        review_create(
            State(f.app.clone()),
            h.clone(),
            Path(iid.clone()),
            Json(json!({"title":"確認","body":""}))
        )
        .await
        .unwrap_err()
        .0,
        StatusCode::FORBIDDEN
    );
    for invalid in [json!(["admin"]), json!("review"), json!([true])] {
        assert!(
            worker_update(
                State(f.app.clone()),
                f.member.clone(),
                Path(("d".into(), wid.clone())),
                Json(json!({"permissions":invalid}))
            )
            .await
            .is_err()
        );
    }
    assert!(
        worker_update(
            State(f.app.clone()),
            f.outsider.clone(),
            Path(("d".into(), wid.clone())),
            Json(json!({"permissions":["complete"]}))
        )
        .await
        .is_err()
    );
    assert!(
        worker_update(
            State(f.app.clone()),
            f.member.clone(),
            Path(("other".into(), wid.clone())),
            Json(json!({"permissions":["complete"]}))
        )
        .await
        .is_err()
    );
    let _ = worker_update(
        State(f.app.clone()),
        f.member.clone(),
        Path(("d".into(), wid.clone())),
        Json(json!({"permissions":["review","review"]})),
    )
    .await
    .unwrap();
    let _ = request(&f, &iid, &h).await;
    assert_eq!(worker_permissions(&f.app, &h).unwrap(), vec!["review"]);
    assert!(
        complete(State(f.app.clone()), h.clone(), Path(iid.clone()))
            .await
            .is_err()
    );
    let _ = worker_update(
        State(f.app.clone()),
        f.member.clone(),
        Path(("d".into(), wid.clone())),
        Json(json!({"permissions":["complete"]})),
    )
    .await
    .unwrap();
    assert!(
        review_create(
            State(f.app.clone()),
            h.clone(),
            Path(iid.clone()),
            Json(json!({"title":"拒否","body":""}))
        )
        .await
        .is_err()
    );
    let _ = complete(State(f.app.clone()), h.clone(), Path(iid))
        .await
        .unwrap();
    let _ = worker_revoke(
        State(f.app.clone()),
        f.member.clone(),
        Path(("d".into(), wid.clone())),
    )
    .await
    .unwrap();
    assert!(
        worker_update(
            State(f.app.clone()),
            f.member.clone(),
            Path(("d".into(), wid)),
            Json(json!({"permissions":["review"]}))
        )
        .await
        .is_err()
    );
    assert!(worker_permissions(&f.app, &h).is_err());
}

#[tokio::test]
async fn worker_event_cursor_is_scoped_durable_and_does_not_replay_old_comments_on_bootstrap() {
    use axum::extract::Query;
    let f = fixture();
    let iid = begin(&f).await;
    let (_, h) = register(&f).await;
    let old = request(&f, &iid, &h).await;
    let _ = review_answer(
        State(f.app.clone()),
        f.member.clone(),
        Path(old),
        Json(json!({"body":"過去の回答","decision":"approved"})),
    )
    .await
    .unwrap();
    let first = worker_events(
        State(f.app.clone()),
        h.clone(),
        Query(serde_json::from_value(json!({})).unwrap()),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(first["events"].as_array().unwrap().len(), 1);
    assert_eq!(first["events"][0]["implementation_id"], iid);
    assert_eq!(first["events"][0]["type"], "implementation_started");
    let rid = request(&f, &iid, &h).await;
    let cid = review_answer(
        State(f.app.clone()),
        f.member.clone(),
        Path(rid.clone()),
        Json(json!({"body":"新しい回答","decision":"changes_requested"})),
    )
    .await
    .unwrap()
    .0["id"]
        .clone();
    let next = worker_events(
        State(f.app.clone()),
        h.clone(),
        Query(serde_json::from_value(json!({"after":first["cursor"]})).unwrap()),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(next["events"].as_array().unwrap().len(), 1);
    assert_eq!(next["events"][0]["comment_id"], cid);
    assert_eq!(next["events"][0]["review_id"], rid);
    assert!(next["events"][0].get("body").is_none());
    initialize_workers(&mut f.app.db()).unwrap();
    initialize_workers(&mut f.app.db()).unwrap();
    let empty = worker_events(
        State(f.app.clone()),
        h.clone(),
        Query(serde_json::from_value(json!({"after":next["cursor"]})).unwrap()),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(empty["events"], json!([]));
    assert_eq!(empty["cursor"], next["cursor"]);
    assert!(
        worker_events(
            State(f.app.clone()),
            h.clone(),
            Query(serde_json::from_value(json!({"after":-1})).unwrap())
        )
        .await
        .is_err()
    );
    assert!(
        worker_events(
            State(f.app.clone()),
            h.clone(),
            Query(serde_json::from_value(json!({"after":i64::MAX})).unwrap())
        )
        .await
        .is_err()
    );
    let _ = complete(State(f.app.clone()), f.member.clone(), Path(iid))
        .await
        .unwrap();
    let filtered = worker_events(
        State(f.app.clone()),
        h.clone(),
        Query(serde_json::from_value(json!({"after":0})).unwrap()),
    )
    .await
    .unwrap()
    .0;
    assert!(
        filtered["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["type"] != "implementation_started")
    );
    for n in 0..101 {
        f.app.db().execute("INSERT INTO worker_events(development_id,kind,entity_id,created) VALUES('d','implementation_started',?,1)",[format!("removed-{n}")]).unwrap();
    }
    let page = worker_events(
        State(f.app.clone()),
        h.clone(),
        Query(serde_json::from_value(json!({"after":filtered["cursor"]})).unwrap()),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(page["has_more"], true);
    assert_eq!(page["events"], json!([]));
    let last = worker_events(
        State(f.app.clone()),
        h.clone(),
        Query(serde_json::from_value(json!({"after":page["cursor"]})).unwrap()),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(last["has_more"], false);
    assert!(last["cursor"].as_i64() > page["cursor"].as_i64());
    let other = worker_create(
        State(f.app.clone()),
        f.member.clone(),
        Path("other".into()),
        Json(json!({"name":"other"})),
    )
    .await
    .unwrap()
    .0;
    let mut other_h = HeaderMap::new();
    other_h.insert(
        header::AUTHORIZATION,
        format!("Bearer {}", other["api_key"].as_str().unwrap())
            .parse()
            .unwrap(),
    );
    assert_eq!(
        worker_events(
            State(f.app.clone()),
            other_h,
            Query(serde_json::from_value(json!({"after":0})).unwrap())
        )
        .await
        .unwrap()
        .0["events"],
        json!([])
    );
}

#[tokio::test]
async fn legacy_worker_permission_migration_preserves_keys_but_never_regrants_removed_permissions()
{
    let f = fixture();
    let (wid, h) = register(&f).await;
    f.app
        .db()
        .execute_batch("ALTER TABLE workers DROP COLUMN permissions;")
        .unwrap();
    initialize_workers(&mut f.app.db()).unwrap();
    assert_eq!(
        worker_permissions(&f.app, &h).unwrap(),
        vec!["review", "complete"]
    );
    let _ = worker_update(
        State(f.app.clone()),
        f.member.clone(),
        Path(("d".into(), wid)),
        Json(json!({"permissions":[]})),
    )
    .await
    .unwrap();
    initialize_workers(&mut f.app.db()).unwrap();
    assert!(worker_permissions(&f.app, &h).unwrap().is_empty());
}
async fn request(f: &Fixture, iid: &str, headers: &HeaderMap) -> String {
    review_create(State(f.app.clone()),headers.clone(),Path(iid.into()),Json(json!({"title":"確認依頼","body":"# 確認","attachments":[{"name":"資料.txt","data":STANDARD.encode("添付")}]}))).await.unwrap().0["id"].as_str().unwrap().into()
}

#[tokio::test]
async fn applying_starts_once_and_freezes_specs_and_assets() {
    let f = fixture();
    let iid = begin(&f).await;
    assert_eq!(
        start(State(f.app.clone()), f.member.clone(), Path("d".into()))
            .await
            .unwrap_err()
            .0,
        StatusCode::CONFLICT
    );
    f.app
        .db()
        .execute("UPDATE specs SET body='新しい本文' WHERE id='s'", [])
        .unwrap();
    f.app
        .db()
        .execute("DELETE FROM assets WHERE spec_id='s'", [])
        .unwrap();
    let row = implementation(State(f.app.clone()), f.member.clone(), Path(iid.clone()))
        .await
        .unwrap()
        .0;
    assert_eq!(row["status"], "in_progress");
    assert_eq!(row["specs"][0]["body"], "開始時の本文");
    assert_eq!(row["assets"].as_array().unwrap().len(), 1);
    implementation_asset(
        State(f.app.clone()),
        f.member.clone(),
        Path((iid, "asset-s".into())),
    )
    .await
    .unwrap();
}
#[tokio::test]
async fn completing_does_not_mark_later_edits_as_started_and_closes_requests() {
    let f = fixture();
    let iid = begin(&f).await;
    let applied: i64 = f
        .app
        .db()
        .query_row(
            "SELECT applied FROM development_specs WHERE development_id='d'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let rid = request(&f, &iid, &f.member).await;
    f.app
        .db()
        .execute("UPDATE specs SET updated=? WHERE id='s'", [applied + 1])
        .unwrap();
    let _ = complete(State(f.app.clone()), f.member.clone(), Path(iid.clone()))
        .await
        .unwrap();
    let unchanged: i64 = f
        .app
        .db()
        .query_row(
            "SELECT applied FROM development_specs WHERE development_id='d'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(unchanged, applied);
    assert_eq!(
        review(State(f.app.clone()), f.member.clone(), Path(rid))
            .await
            .unwrap()
            .0["status"],
        "closed"
    );
    assert_eq!(
        complete(State(f.app.clone()), f.member.clone(), Path(iid.clone()))
            .await
            .unwrap_err()
            .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        review_create(
            State(f.app.clone()),
            f.member.clone(),
            Path(iid),
            Json(json!({"title":"x","body":""}))
        )
        .await
        .unwrap_err()
        .0,
        StatusCode::CONFLICT
    );
    begin(&f).await;
}
#[tokio::test]
async fn workers_are_scoped_revocable_and_keys_are_not_listed_or_stored_raw() {
    let f = fixture();
    let (wid, headers) = register(&f).await;
    let key = headers[header::AUTHORIZATION]
        .to_str()
        .unwrap()
        .strip_prefix("Bearer ")
        .unwrap();
    let hash: String = f
        .app
        .db()
        .query_row("SELECT key_hash FROM workers WHERE id=?", [&wid], |r| {
            r.get(0)
        })
        .unwrap();
    assert_ne!(hash, key);
    assert!(
        !serde_json::to_string(&worker_list(&f.app.db(), "d").unwrap())
            .unwrap()
            .contains("key")
    );
    assert_eq!(
        worker_development(State(f.app.clone()), headers.clone())
            .await
            .unwrap()
            .0["specs"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let _ = worker_spec(State(f.app.clone()), headers.clone(), Path("s".into()))
        .await
        .unwrap();
    assert_eq!(
        worker_spec(
            State(f.app.clone()),
            headers.clone(),
            Path("other-spec".into())
        )
        .await
        .unwrap_err()
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        worker_asset(
            State(f.app.clone()),
            headers.clone(),
            Path("asset-other-spec".into())
        )
        .await
        .unwrap_err()
        .0,
        StatusCode::FORBIDDEN
    );
    let _ = worker_revoke(
        State(f.app.clone()),
        f.member.clone(),
        Path(("d".into(), wid)),
    )
    .await
    .unwrap();
    assert_eq!(
        worker_development(State(f.app.clone()), headers)
            .await
            .unwrap_err()
            .0,
        StatusCode::UNAUTHORIZED
    );
}
#[tokio::test]
async fn workers_can_request_and_complete_but_cannot_answer_or_cross_developments() {
    let f = fixture();
    let (_, headers) = register(&f).await;
    let iid = begin(&f).await;
    let other = start(State(f.app.clone()), f.member.clone(), Path("other".into()))
        .await
        .unwrap()
        .0["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        complete(State(f.app.clone()), headers.clone(), Path(other))
            .await
            .unwrap_err()
            .0,
        StatusCode::FORBIDDEN
    );
    let rid = request(&f, &iid, &headers).await;
    assert_eq!(
        review_answer(
            State(f.app.clone()),
            headers.clone(),
            Path(rid),
            Json(json!({"body":"OK","decision":"approved"}))
        )
        .await
        .unwrap_err()
        .0,
        StatusCode::FORBIDDEN
    );
    let _ = complete(State(f.app.clone()), headers, Path(iid))
        .await
        .unwrap();
}
#[tokio::test]
async fn approval_and_changes_requested_close_only_the_request_and_keep_implementation_running() {
    let f = fixture();
    let iid = begin(&f).await;
    for decision in ["approved", "changes_requested"] {
        let rid = request(&f, &iid, &f.member).await;
        let _ = review_answer(State(f.app.clone()),f.member.clone(),Path(rid.clone()),Json(json!({"body":"回答","decision":decision,"attachments":[{"name":"回答.txt","data":"YWJj"}]}))).await.unwrap();
        let row = review(State(f.app.clone()), f.member.clone(), Path(rid.clone()))
            .await
            .unwrap()
            .0;
        assert_eq!(row["status"], "closed");
        assert_eq!(row["implementation_status"], "in_progress");
        assert_eq!(row["comments"][0]["decision"], decision);
        assert_eq!(row["attachments"].as_array().unwrap().len(), 2);
        assert_eq!(
            review_answer(
                State(f.app.clone()),
                f.member.clone(),
                Path(rid),
                Json(json!({"body":"再回答","decision":decision}))
            )
            .await
            .unwrap_err()
            .0,
            StatusCode::CONFLICT
        );
    }
}
#[tokio::test]
async fn invalid_reviews_and_outsiders_cannot_change_workflow() {
    let f = fixture();
    let iid = begin(&f).await;
    assert_eq!(
        start(State(f.app.clone()), f.outsider.clone(), Path("d".into()))
            .await
            .unwrap_err()
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        complete(State(f.app.clone()), f.outsider.clone(), Path(iid.clone()))
            .await
            .unwrap_err()
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        worker_create(
            State(f.app.clone()),
            f.outsider.clone(),
            Path("d".into()),
            Json(json!({"name":"x"}))
        )
        .await
        .unwrap_err()
        .0,
        StatusCode::FORBIDDEN
    );
    let invalid = json!({"title":"x","body":"x","attachments":[{"name":"x","data":"invalid!"}]});
    assert_eq!(
        review_create(
            State(f.app.clone()),
            f.member.clone(),
            Path(iid.clone()),
            Json(invalid)
        )
        .await
        .unwrap_err()
        .0,
        StatusCode::BAD_REQUEST
    );
    let rid = request(&f, &iid, &f.member).await;
    assert_eq!(
        review_answer(
            State(f.app.clone()),
            f.outsider.clone(),
            Path(rid.clone()),
            Json(json!({"body":"x","decision":"approved"}))
        )
        .await
        .unwrap_err()
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        review_answer(
            State(f.app.clone()),
            f.member.clone(),
            Path(rid.clone()),
            Json(json!({"body":"x","decision":"invalid"}))
        )
        .await
        .unwrap_err()
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        review(State(f.app.clone()), f.member.clone(), Path(rid))
            .await
            .unwrap()
            .0["status"],
        "open"
    );
    let mut invalid_key = f.member.clone();
    invalid_key.insert(header::AUTHORIZATION, "Bearer invalid".parse().unwrap());
    assert_eq!(
        complete(State(f.app.clone()), invalid_key, Path(iid))
            .await
            .unwrap_err()
            .0,
        StatusCode::UNAUTHORIZED
    );
}
#[tokio::test]
async fn overview_filters_active_reviews_and_deletion_cascades_without_deleting_specs() {
    let f = fixture();
    let iid = begin(&f).await;
    let rid = request(&f, &iid, &f.member).await;
    let _ = review_answer(State(f.app.clone()),f.member.clone(),Path(rid),Json(json!({"body":"承認","decision":"approved","attachments":[{"name":"answer.txt","data":"YWJj"}]}))).await.unwrap();
    request(&f, &iid, &f.member).await;
    register(&f).await;
    let summary = overview(&f.app.db(), "p", Some("d")).unwrap();
    assert_eq!(summary["implementations"][0]["development_name"], "d");
    assert_eq!(summary["reviews"].as_array().unwrap().len(), 1);
    f.app
        .db()
        .execute("DELETE FROM developments WHERE id='d'", [])
        .unwrap();
    for table in [
        "implementations",
        "implementation_specs",
        "implementation_assets",
        "workers",
        "review_requests",
        "review_comments",
        "review_files",
    ] {
        let count: i64 = f
            .app
            .db()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0, "{table}");
    }
    let count: i64 = f
        .app
        .db()
        .query_row("SELECT count(*) FROM specs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 2);
}

#[tokio::test]
async fn review_files_require_membership_or_a_worker_from_the_same_development() {
    let f = fixture();
    let iid = begin(&f).await;
    let rid = request(&f, &iid, &f.member).await;
    let row = review(State(f.app.clone()), f.member.clone(), Path(rid.clone()))
        .await
        .unwrap()
        .0;
    let fid = row["attachments"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(
        review_file(State(f.app.clone()), f.outsider.clone(), Path(fid.clone()))
            .await
            .unwrap_err()
            .0,
        StatusCode::FORBIDDEN
    );
    let (_, headers) = register(&f).await;
    let response = review_file(State(f.app.clone()), headers, Path(fid.clone()))
        .await
        .unwrap();
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "application/octet-stream"
    );
    assert!(
        response.headers()[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .starts_with("attachment;")
    );
    let other = worker_create(
        State(f.app.clone()),
        f.member.clone(),
        Path("other".into()),
        Json(json!({"name":"別ワーカー"})),
    )
    .await
    .unwrap()
    .0;
    let mut headers = HeaderMap::new();
    headers.insert(
        header::AUTHORIZATION,
        format!("Bearer {}", other["api_key"].as_str().unwrap())
            .parse()
            .unwrap(),
    );
    assert_eq!(
        review(State(f.app.clone()), headers.clone(), Path(rid))
            .await
            .unwrap_err()
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        review_file(State(f.app.clone()), headers, Path(fid))
            .await
            .unwrap_err()
            .0,
        StatusCode::FORBIDDEN
    );
}

#[test]
fn attachment_limits_and_malformed_payloads_are_rejected() {
    assert!(files(&json!({"attachments":{}})).is_err());
    assert!(
        files(&json!({"attachments":vec![json!({"name":"x","data":""});MAX_REVIEW_FILES+1]}))
            .is_err()
    );
    assert!(files(&json!({"attachments":[{"name":"x","data":STANDARD.encode(vec![0;MAX_REVIEW_BYTES+1])}]})).is_err());
    assert!(markdown_body(&json!({"body":"a".repeat(MAX_TEXT+1)})).is_err());
}

#[tokio::test]
async fn additive_schema_is_idempotent_and_keeps_legacy_application_times() {
    let f = fixture();
    f.app
        .db()
        .execute(
            "UPDATE development_specs SET applied=42 WHERE development_id='d'",
            [],
        )
        .unwrap();
    f.app
        .db()
        .execute_batch(include_str!("../schema.sql"))
        .unwrap();
    let legacy: i64 = f
        .app
        .db()
        .query_row(
            "SELECT applied FROM development_specs WHERE development_id='d'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(legacy, 42);
    assert!(
        overview(&f.app.db(), "p", Some("d")).unwrap()["implementations"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let iid = begin(&f).await;
    f.app
        .db()
        .execute_batch(include_str!("../schema.sql"))
        .unwrap();
    assert_eq!(
        implementation(State(f.app.clone()), f.member.clone(), Path(iid))
            .await
            .unwrap()
            .0["status"],
        "in_progress"
    );
    let other: Option<i64> = f
        .app
        .db()
        .query_row(
            "SELECT applied FROM development_specs WHERE development_id='other'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(other, None);
}
