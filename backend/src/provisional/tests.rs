use super::*;

#[test]
fn provisional_lock_tracks_only_its_own_development() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(include_str!("../schema.sql")).unwrap();
    db.execute("INSERT INTO projects VALUES('p','project')", [])
        .unwrap();
    for did in ["d", "other"] {
        db.execute("INSERT INTO developments VALUES(?,'p','dev',1)", [did])
            .unwrap();
    }
    let sid = create(&db, "d", "draft").unwrap();
    assert!(!locked(&db, &sid).unwrap());
    db.execute(
        "INSERT INTO implementations VALUES('i','other','in_progress',1,NULL,'user',NULL)",
        [],
    )
    .unwrap();
    assert!(!locked(&db, &sid).unwrap());
    db.execute(
        "INSERT INTO implementations VALUES('j','d','in_progress',1,NULL,'user',NULL)",
        [],
    )
    .unwrap();
    assert!(writable(&db, &sid).is_err());
    db.execute("DELETE FROM developments WHERE id='d'", [])
        .unwrap();
    assert!(list_specs(&db, "d").unwrap().is_empty());
    assert_eq!(
        db.query_row("SELECT count(*) FROM specs WHERE id=?", [sid], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}
