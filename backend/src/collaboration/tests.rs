use super::*;

struct Fixture {
    app: App,
    sid: String,
    a: User,
    b: User,
    left: LoroDoc,
    right: LoroDoc,
}
fn fixture() -> Fixture {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(include_str!("../schema.sql")).unwrap();
    let a = User {
        id: id(),
        name: "Alice".into(),
        email: "a@example.test".into(),
        admin: false,
    };
    let b = User {
        id: id(),
        name: "Bob".into(),
        email: "b@example.test".into(),
        admin: false,
    };
    let pid = id();
    let sid = id();
    db.execute("INSERT INTO projects VALUES(?,?)", params![pid, "共同編集"])
        .unwrap();
    for user in [&a, &b] {
        db.execute(
            "INSERT INTO users(id,name,email,password) VALUES(?,?,?,?)",
            params![user.id, user.name, user.email, "test"],
        )
        .unwrap();
        db.execute("INSERT INTO members VALUES(?,?)", params![pid, user.id])
            .unwrap();
    }
    let empty = LoroDoc::new().export(ExportMode::Snapshot).unwrap();
    db.execute(
        "INSERT INTO specs VALUES(?,?,?,?,?,?)",
        params![sid, pid, "仕様", "", empty, now()],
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
        sid,
        a,
        b,
        left: LoroDoc::new(),
        right: LoroDoc::new(),
    }
}
fn push(f: &Fixture, doc: &LoroDoc, user: &User, time: i64) -> Value {
    doc.commit();
    merge_at(
        &f.app,
        &f.sid,
        user,
        &STANDARD.encode(doc.export(ExportMode::Snapshot).unwrap()),
        time,
    )
    .unwrap()
}
fn sync(f: &Fixture, doc: &LoroDoc) {
    let snapshot: Vec<u8> = f
        .app
        .db()
        .query_row("SELECT snapshot FROM specs WHERE id=?", [&f.sid], |r| {
            r.get(0)
        })
        .unwrap();
    doc.import(&snapshot).unwrap();
}
fn count(f: &Fixture, table: &str) -> i64 {
    f.app
        .db()
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

#[test]
fn typing_is_one_revision_and_one_composed_patch() {
    let f = fixture();
    for (index, c) in "abcdef".chars().enumerate() {
        f.left
            .get_text("content")
            .insert(index, &c.to_string())
            .unwrap();
        push(&f, &f.left, &f.a, 100_000 + index as i64 * 20);
    }
    assert_eq!(count(&f, "revisions"), 1);
    assert_eq!(count(&f, "revision_patches"), 1);
    assert_eq!(count(&f, "authorship_ops"), 1);
    let history = history(&f.app.db(), &f.sid).unwrap();
    assert_eq!(history[0]["patches"][0]["inserted"], "abcdef");
    assert_eq!(history[0]["patches"][0]["removed"], "");
    assert_eq!(history[0]["changed_chars"], 6);
}

#[test]
fn deleting_restoring_and_deleting_lines_is_one_net_patch() {
    for removed in ["対象🙂\n", "対象🙂\n次の行\n"] {
        let f = fixture();
        let text = f.left.get_text("content");
        text.insert(0, &format!("先頭\n{removed}末尾")).unwrap();
        push(&f, &f.left, &f.a, 100_000);
        close_units(&f.app.db(), &f.sid).unwrap();
        text.delete(3, removed.chars().count()).unwrap();
        push(&f, &f.left, &f.a, 101_000);
        text.insert(3, removed).unwrap();
        push(&f, &f.left, &f.a, 102_000);
        let restored = history(&f.app.db(), &f.sid).unwrap();
        assert_eq!(restored[0]["patches"].as_array().unwrap().len(), 1);
        assert_eq!(restored[0]["patches"][0]["removed"], removed);
        assert_eq!(restored[0]["patches"][0]["inserted"], removed);
        text.delete(3, removed.chars().count()).unwrap();
        push(&f, &f.left, &f.a, 103_000);
        let h = history(&f.app.db(), &f.sid).unwrap();
        assert_eq!(h[0]["patches"].as_array().unwrap().len(), 1);
        assert_eq!(h[0]["patches"][0]["removed"], removed);
        assert_eq!(h[0]["patches"][0]["inserted"], "");
    }
}

#[test]
fn multiline_history_does_not_compose_across_another_users_edit_or_a_long_pause() {
    for intervening_user in [false, true] {
        let f = fixture();
        let text = f.left.get_text("content");
        text.insert(0, "先頭\n対象\n末尾").unwrap();
        push(&f, &f.left, &f.a, 100_000);
        close_units(&f.app.db(), &f.sid).unwrap();
        text.delete(3, 3).unwrap();
        push(&f, &f.left, &f.a, 101_000);
        if intervening_user {
            sync(&f, &f.right);
            f.right.get_text("content").insert(5, "他").unwrap();
            push(&f, &f.right, &f.b, 102_000);
            sync(&f, &f.left);
        }
        text.insert(3, "対象\n").unwrap();
        push(
            &f,
            &f.left,
            &f.a,
            if intervening_user { 103_000 } else { 120_000 },
        );
        let patches: i64 = f.app.db().query_row(
            "SELECT count(*) FROM revision_patches p JOIN revisions r ON r.id=p.revision_id WHERE r.user_id=?",
            [&f.a.id], |r| r.get(0),
        ).unwrap();
        assert_eq!(patches, 3);
    }
}

#[test]
fn composing_into_an_older_other_users_revision_breaks_multiline_continuity() {
    let f = fixture();
    let text = f.left.get_text("content");
    text.insert(0, "先頭\n対象\n末尾").unwrap();
    push(&f, &f.left, &f.a, 100_000);
    close_units(&f.app.db(), &f.sid).unwrap();
    sync(&f, &f.right);
    f.right.get_text("content").insert(0, "他").unwrap();
    push(&f, &f.right, &f.b, 101_000);
    sync(&f, &f.left);
    text.delete(4, 3).unwrap();
    push(&f, &f.left, &f.a, 102_000);
    sync(&f, &f.right);
    f.right.get_text("content").insert(1, "者").unwrap();
    push(&f, &f.right, &f.b, 103_000);
    sync(&f, &f.left);
    text.insert(5, "対象\n").unwrap();
    push(&f, &f.left, &f.a, 104_000);
    let h = history(&f.app.db(), &f.sid).unwrap();
    assert_eq!(h[0]["patches"].as_array().unwrap().len(), 2);
    let bob = h
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["user_name"] == "Bob")
        .unwrap();
    assert_eq!(bob["patches"].as_array().unwrap().len(), 1);
    assert_eq!(bob["patches"][0]["inserted"], "他者");
}

#[test]
fn two_hundred_characters_or_ten_seconds_bound_the_unit() {
    let f = fixture();
    f.left
        .get_text("content")
        .insert(0, &"a".repeat(100))
        .unwrap();
    push(&f, &f.left, &f.a, 100_000);
    f.left
        .get_text("content")
        .insert(100, &"a".repeat(100))
        .unwrap();
    push(&f, &f.left, &f.a, 111_000);
    assert_eq!(count(&f, "revisions"), 1);
    f.left.get_text("content").insert(200, "a").unwrap();
    push(&f, &f.left, &f.a, 112_000);
    assert_eq!(count(&f, "revisions"), 2);
    let g = fixture();
    g.left
        .get_text("content")
        .insert(0, &"a".repeat(300))
        .unwrap();
    push(&g, &g.left, &g.a, 100_000);
    g.left
        .get_text("content")
        .insert(300, &"a".repeat(300))
        .unwrap();
    push(&g, &g.left, &g.a, 110_000);
    assert_eq!(count(&g, "revisions"), 1);
    g.left.get_text("content").insert(600, "a").unwrap();
    push(&g, &g.left, &g.a, 110_001);
    assert_eq!(count(&g, "revisions"), 2);
}

#[test]
fn same_line_edits_are_split_and_each_character_keeps_its_author() {
    let f = fixture();
    f.left.get_text("content").insert(0, "あ🙂あ").unwrap();
    push(&f, &f.left, &f.a, 100_000);
    sync(&f, &f.right);
    f.right.get_text("content").insert(1, "B").unwrap();
    push(&f, &f.right, &f.b, 101_000);
    sync(&f, &f.left);
    f.left.get_text("content").insert(2, "A").unwrap();
    push(&f, &f.left, &f.a, 102_000);
    assert_eq!(count(&f, "revisions"), 3);
    let text = f.left.get_text("content");
    assert_eq!(text.to_string(), "あBA🙂あ");
    let db = f.app.db();
    for (pos, expected) in [&f.a.id, &f.b.id, &f.a.id, &f.a.id, &f.a.id]
        .into_iter()
        .enumerate()
    {
        let id = text.get_cursor(pos, Side::Middle).unwrap().id.unwrap();
        let owner:String=db.query_row("SELECT user_id FROM authorship_ops WHERE spec_id=? AND peer=? AND start_counter<=? AND end_counter>?",params![f.sid,id.peer.to_string(),id.counter,id.counter],|r|r.get(0)).unwrap();
        assert_eq!(&owner, expected);
    }
    let h = history(&db, &f.sid).unwrap();
    assert_eq!(h[0]["patches"][0]["inserted"], "A");
    assert_eq!(h[1]["patches"][0]["inserted"], "B");
}

#[test]
fn concurrent_changes_converge_without_reassigning_existing_letters() {
    let f = fixture();
    f.left.get_text("content").insert(0, "base").unwrap();
    push(&f, &f.left, &f.a, 100_000);
    sync(&f, &f.right);
    f.left.get_text("content").insert(1, "X").unwrap();
    push(&f, &f.left, &f.a, 101_000);
    f.right.get_text("content").insert(1, "Y").unwrap();
    push(&f, &f.right, &f.b, 101_001);
    sync(&f, &f.left);
    sync(&f, &f.right);
    assert_eq!(
        f.left.get_text("content").to_string(),
        f.right.get_text("content").to_string()
    );
    let text = f.left.get_text("content");
    for (pos, c) in text.to_string().chars().enumerate() {
        let id = text.get_cursor(pos, Side::Middle).unwrap().id.unwrap();
        let owner:String=f.app.db().query_row("SELECT user_id FROM authorship_ops WHERE spec_id=? AND peer=? AND start_counter<=? AND end_counter>?",params![f.sid,id.peer.to_string(),id.counter,id.counter],|r|r.get(0)).unwrap();
        assert_eq!(
            owner,
            if c == 'Y' {
                f.b.id.clone()
            } else {
                f.a.id.clone()
            }
        );
    }
}

#[test]
fn different_lines_can_share_a_unit_without_contaminating_the_diff() {
    let f = fixture();
    f.left.get_text("content").insert(0, "one\ntwo").unwrap();
    push(&f, &f.left, &f.a, 100_000);
    sync(&f, &f.right);
    close_units(&f.app.db(), &f.sid).unwrap();
    f.left.get_text("content").insert(0, "X").unwrap();
    push(&f, &f.left, &f.a, 101_000);
    f.right.get_text("content").insert(4, "Y").unwrap();
    push(&f, &f.right, &f.b, 102_000);
    sync(&f, &f.left);
    f.left.get_text("content").insert(1, "Z").unwrap();
    push(&f, &f.left, &f.a, 103_000);
    assert_eq!(count(&f, "revisions"), 3);
    let h = history(&f.app.db(), &f.sid).unwrap();
    assert_eq!(h[0]["user_name"], "Alice");
    assert_eq!(h[0]["patches"][0]["inserted"], "XZ");
    assert_eq!(h[1]["patches"][0]["inserted"], "Y");
}

#[test]
fn a_peer_cannot_be_reused_by_another_authenticated_user() {
    let f = fixture();
    f.left.get_text("content").insert(0, "A").unwrap();
    push(&f, &f.left, &f.a, 100_000);
    f.left.get_text("content").insert(1, "B").unwrap();
    f.left.commit();
    let result = merge_at(
        &f.app,
        &f.sid,
        &f.b,
        &STANDARD.encode(f.left.export(ExportMode::Snapshot).unwrap()),
        101_000,
    );
    assert_eq!(result.unwrap_err().0, StatusCode::FORBIDDEN);
    assert_eq!(count(&f, "revisions"), 1);
    let body: String = f
        .app
        .db()
        .query_row("SELECT body FROM specs WHERE id=?", [&f.sid], |r| r.get(0))
        .unwrap();
    assert_eq!(body, "A");
}

#[test]
fn cursor_updates_are_ephemeral_and_cannot_forge_a_user() {
    let f = fixture();
    let cursor = STANDARD.encode(
        f.left
            .get_text("content")
            .get_cursor(0, Side::Middle)
            .unwrap()
            .encode(),
    );
    let result = update_cursor(
        &f.app,
        &f.sid,
        "client",
        &f.a,
        &json!({"anchor":cursor,"head":cursor,"user_id":f.b.id,"user_name":"偽名"}),
    )
    .unwrap();
    assert_eq!(result["cursors"][0]["user_id"], f.a.id);
    assert_eq!(result["cursors"][0]["user_name"], "Alice");
    assert_eq!(count(&f, "revisions"), 0);
    assert_eq!(count(&f, "authorship_ops"), 0);
    let cleared = update_cursor(
        &f.app,
        &f.sid,
        "client",
        &f.a,
        &json!({"anchor":null,"head":null}),
    )
    .unwrap();
    assert!(cleared["cursors"].as_array().unwrap().is_empty());
}

#[test]
fn legacy_text_is_not_retroactively_attributed() {
    let f = fixture();
    f.left.get_text("content").insert(0, "古い本文").unwrap();
    f.left.commit();
    f.app
        .db()
        .execute(
            "UPDATE specs SET body=?,snapshot=? WHERE id=?",
            params![
                "古い本文",
                f.left.export(ExportMode::Snapshot).unwrap(),
                f.sid
            ],
        )
        .unwrap();
    let initial = initial_state(&f.app, &f.sid).unwrap();
    assert!(initial["authorship"].as_array().unwrap().is_empty());
    f.left.get_text("content").insert(4, "新").unwrap();
    push(&f, &f.left, &f.a, 100_000);
    let ops = initial_state(&f.app, &f.sid).unwrap();
    assert_eq!(ops["authorship"][0]["start"], 4);
}

#[test]
fn grouping_survives_a_new_app_instance_and_is_persisted_immediately() {
    let f = fixture();
    f.left.get_text("content").insert(0, "A").unwrap();
    push(&f, &f.left, &f.a, 100_000);
    let saved: String = f
        .app
        .db()
        .query_row("SELECT body FROM specs WHERE id=?", [&f.sid], |r| r.get(0))
        .unwrap();
    assert_eq!(saved, "A");
    let restarted = App {
        db: f.app.db.clone(),
        rooms: Default::default(),
        presence: Default::default(),
        cursors: Default::default(),
        rates: Default::default(),
    };
    f.left.get_text("content").insert(1, "B").unwrap();
    f.left.commit();
    merge_at(
        &restarted,
        &f.sid,
        &f.a,
        &STANDARD.encode(f.left.export(ExportMode::Snapshot).unwrap()),
        101_000,
    )
    .unwrap();
    assert_eq!(count(&f, "revisions"), 1);
    assert_eq!(
        history(&f.app.db(), &f.sid).unwrap()[0]["patches"][0]["inserted"],
        "AB"
    );
}

#[test]
fn deleting_a_spec_cleans_the_additional_audit_tables() {
    let f = fixture();
    f.left.get_text("content").insert(0, "A").unwrap();
    push(&f, &f.left, &f.a, 100_000);
    f.app
        .db()
        .execute("DELETE FROM specs WHERE id=?", [&f.sid])
        .unwrap();
    for table in [
        "revisions",
        "revision_units",
        "revision_patches",
        "authorship_ops",
        "collab_peers",
    ] {
        assert_eq!(count(&f, table), 0);
    }
}

#[test]
fn cursor_expiry_and_container_validation_do_not_write_history() {
    let f = fixture();
    let cursor = STANDARD.encode(
        f.left
            .get_text("other")
            .get_cursor(0, Side::Middle)
            .unwrap()
            .encode(),
    );
    let result = update_cursor(
        &f.app,
        &f.sid,
        "client",
        &f.a,
        &json!({"anchor":cursor,"head":cursor}),
    );
    assert_eq!(result.unwrap_err().0, StatusCode::BAD_REQUEST);
    f.app
        .cursors
        .lock()
        .unwrap()
        .entry(f.sid.clone())
        .or_default()
        .insert("old".into(), json!({"updated":now()-CURSOR_TTL_MS-1}));
    assert!(
        cursors_message(&f.app, &f.sid)["cursors"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(count(&f, "revisions"), 0);
}
