use super::*;
use loro::{
    ContainerID, ContainerType, TextDelta,
    cursor::{Cursor as RelativeCursor, Side},
};
use std::collections::HashSet;

#[cfg(test)]
mod tests;

pub(super) const HISTORY_CHAR_LIMIT: usize = 200;
pub(super) const HISTORY_WINDOW_MS: i64 = 10_000;
const AUTHORSHIP_PRECISION_MS: i64 = 1000;
const CURSOR_TTL_MS: i64 = 30_000;
const MAX_CURSOR_BYTES: usize = 1024;
const CURSOR_REQUESTS_PER_MINUTE: u32 = 1200;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Patch {
    pub line: usize,
    pub column: usize,
    pub line_key: String,
    pub removed: String,
    pub inserted: String,
    pub started: i64,
    pub updated: i64,
}

struct Change {
    patch: Patch,
    old_from: usize,
    old_to: usize,
    new_from: usize,
    new_to: usize,
}

fn text_id(doc: &LoroDoc, pos: usize) -> AppResult<String> {
    let id = doc
        .get_text("content")
        .get_cursor(pos, Side::Middle)
        .and_then(|c| c.id)
        .ok_or(bad("文字IDを取得できません"))?;
    Ok(format!("{}:{}", id.peer, id.counter))
}

fn line_key(doc: &LoroDoc, chars: &[char], pos: usize) -> AppResult<String> {
    match chars[..pos.min(chars.len())]
        .iter()
        .rposition(|c| *c == '\n')
    {
        Some(index) => Ok(format!("line:{}", text_id(doc, index)?)),
        None => Ok("line:root".into()),
    }
}

fn line_keys(doc: &LoroDoc, chars: &[char], from: usize, to: usize) -> AppResult<HashSet<String>> {
    let mut keys = HashSet::from([line_key(doc, chars, from)?]);
    for (index, c) in chars
        .iter()
        .enumerate()
        .take(to.min(chars.len()))
        .skip(from)
    {
        if *c == '\n' {
            keys.insert(format!("line:{}", text_id(doc, index)?));
        }
    }
    Ok(keys)
}

fn changes_from_delta(
    before: &[char],
    delta: &[TextDelta],
    received: i64,
) -> AppResult<(Vec<Change>, Vec<char>)> {
    let mut result = Vec::new();
    let mut after = Vec::new();
    let mut old = 0;
    let mut current: Option<Change> = None;
    for part in delta {
        match part {
            TextDelta::Retain { retain, .. } => {
                if let Some(change) = current.take() {
                    result.push(change);
                }
                let end = old + retain;
                if end > before.len() {
                    return Err(bad("編集差分の範囲が不正です"));
                }
                after.extend_from_slice(&before[old..end]);
                old = end;
            }
            TextDelta::Insert { insert, .. } => {
                let change = current.get_or_insert_with(|| Change {
                    patch: Patch {
                        line: 0,
                        column: 0,
                        line_key: String::new(),
                        removed: String::new(),
                        inserted: String::new(),
                        started: received,
                        updated: received,
                    },
                    old_from: old,
                    old_to: old,
                    new_from: after.len(),
                    new_to: after.len(),
                });
                change.patch.inserted.push_str(insert);
                after.extend(insert.chars());
                change.new_to = after.len();
            }
            TextDelta::Delete { delete } => {
                if old + delete > before.len() {
                    return Err(bad("編集差分の範囲が不正です"));
                }
                let change = current.get_or_insert_with(|| Change {
                    patch: Patch {
                        line: 0,
                        column: 0,
                        line_key: String::new(),
                        removed: String::new(),
                        inserted: String::new(),
                        started: received,
                        updated: received,
                    },
                    old_from: old,
                    old_to: old,
                    new_from: after.len(),
                    new_to: after.len(),
                });
                change
                    .patch
                    .removed
                    .extend(before[old..old + delete].iter());
                old += delete;
                change.old_to = old;
            }
        }
    }
    if let Some(change) = current {
        result.push(change);
    }
    after.extend_from_slice(&before[old..]);
    Ok((result, after))
}

pub(super) fn close_units(db: &Connection, sid: &str) -> AppResult<()> {
    db.execute("UPDATE revision_units SET closed=1 WHERE revision_id IN (SELECT id FROM revisions WHERE spec_id=?)", [sid])?;
    Ok(())
}

#[derive(Clone, Copy)]
struct EditContext<'a> {
    sid: &'a str,
    user: &'a User,
    previous: &'a str,
    body: &'a str,
    title: &'a str,
    received: i64,
    updated: i64,
}

fn choose_unit(
    db: &Connection,
    edit: &EditContext<'_>,
    keys: &HashSet<String>,
    characters: usize,
) -> AppResult<String> {
    let EditContext {
        sid,
        user,
        previous,
        body,
        title,
        received,
        updated,
    } = *edit;
    let open = list(
        db,
        "SELECT ru.*,r.user_id,r.user_name FROM revision_units ru JOIN revisions r ON r.id=ru.revision_id WHERE r.spec_id=? AND ru.closed=0 ORDER BY r.rowid DESC",
        &[&sid],
    )?;
    let mut collision = false;
    for row in &open {
        if row["user_id"] == user.id {
            continue;
        }
        let other: HashSet<String> =
            serde_json::from_str(row["line_keys"].as_str().unwrap_or("[]"))
                .map_err(|_| bad("履歴の行情報を読み込めません"))?;
        if !keys.is_disjoint(&other) {
            collision = true;
            db.execute(
                "UPDATE revision_units SET closed=1 WHERE revision_id=?",
                [row["revision_id"].as_str().unwrap()],
            )?;
        }
    }
    if !collision && let Some(row) = open.iter().find(|r| r["user_id"] == user.id) {
        let started = row["started"].as_i64().unwrap();
        let count = row["changed_chars"].as_u64().unwrap() as usize;
        if row["user_name"] == user.name
            && received >= started
            && (count.saturating_add(characters) <= HISTORY_CHAR_LIMIT
                || received - started <= HISTORY_WINDOW_MS)
        {
            let rid = row["revision_id"].as_str().unwrap();
            let mut all_keys: HashSet<String> =
                serde_json::from_str(row["line_keys"].as_str().unwrap())
                    .map_err(|_| bad("履歴の行情報を読み込めません"))?;
            all_keys.extend(keys.iter().cloned());
            db.execute(
                "UPDATE revisions SET body=?,updated=? WHERE id=?",
                params![body, updated, rid],
            )?;
            db.execute("UPDATE revision_units SET last_at=?,changed_chars=?,line_keys=? WHERE revision_id=?",params![received,count+characters,serde_json::to_string(&all_keys).unwrap(),rid])?;
            return Ok(rid.into());
        }
    }
    db.execute("UPDATE revision_units SET closed=1 WHERE revision_id IN (SELECT id FROM revisions WHERE spec_id=? AND user_id=?)", params![sid,user.id])?;
    let rid = id();
    db.execute(
        "INSERT INTO revisions VALUES(?,?,(SELECT id FROM users WHERE id=?),?,?,?,?,?)",
        params![rid, sid, user.id, user.name, title, body, previous, updated],
    )?;
    db.execute(
        "INSERT INTO revision_units VALUES(?,?,?,?,0,?)",
        params![
            rid,
            received,
            received,
            characters,
            serde_json::to_string(keys).unwrap()
        ],
    )?;
    Ok(rid)
}

fn compose_patch(previous: &mut Patch, next: &Patch, consecutive: bool) -> bool {
    // A restored newline has a new CRDT identity. Only use its textual position
    // when no other patch intervened, and both edits start at exactly the same place.
    let same_origin = consecutive
        && previous.line == next.line
        && previous.column == next.column
        && next.updated >= previous.updated
        && next.updated - previous.updated <= HISTORY_WINDOW_MS;
    if !same_origin
        && (previous.line_key != next.line_key
            || previous.inserted.contains('\n')
            || previous.removed.contains('\n')
            || next.inserted.contains('\n')
            || next.removed.contains('\n'))
    {
        return false;
    }
    let mut inserted: Vec<char> = previous.inserted.chars().collect();
    let removed_count = next.removed.chars().count();
    if next.column >= previous.column {
        let offset = next.column - previous.column;
        if offset + removed_count <= inserted.len()
            && inserted[offset..offset + removed_count]
                .iter()
                .collect::<String>()
                == next.removed
        {
            inserted.splice(offset..offset + removed_count, next.inserted.chars());
            previous.inserted = inserted.iter().collect();
            previous.line = next.line;
            previous.updated = next.updated;
            return true;
        }
        if previous.inserted.is_empty()
            && next.inserted.is_empty()
            && previous.column == next.column
        {
            previous.removed.push_str(&next.removed);
            previous.updated = next.updated;
            return true;
        }
    } else if previous.inserted.is_empty()
        && next.inserted.is_empty()
        && next.column + removed_count == previous.column
    {
        previous.removed = format!("{}{}", next.removed, previous.removed);
        previous.column = next.column;
        previous.line = next.line;
        previous.updated = next.updated;
        return true;
    }
    false
}

fn append_patch(db: &Connection, rid: &str, patch: Patch, uninterrupted: bool) -> AppResult<()> {
    let last: Option<(i64, String)> = db
        .query_row(
            "SELECT id,patch FROM revision_patches WHERE revision_id=? ORDER BY id DESC LIMIT 1",
            [rid],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((pid, json)) = last {
        let mut previous: Patch =
            serde_json::from_str(&json).map_err(|_| bad("履歴差分を読み込めません"))?;
        let latest: i64 = db.query_row(
            "SELECT p.id FROM revision_patches p JOIN revisions r ON r.id=p.revision_id WHERE r.spec_id=(SELECT spec_id FROM revisions WHERE id=?) ORDER BY p.id DESC LIMIT 1",
            [rid], |r| r.get(0),
        )?;
        if compose_patch(&mut previous, &patch, uninterrupted && latest == pid) {
            db.execute(
                "UPDATE revision_patches SET patch=? WHERE id=?",
                params![serde_json::to_string(&previous).unwrap(), pid],
            )?;
            return Ok(());
        }
    }
    db.execute(
        "INSERT INTO revision_patches(revision_id,patch) VALUES(?,?)",
        params![rid, serde_json::to_string(&patch).unwrap()],
    )?;
    Ok(())
}

fn record_ops(
    db: &Connection,
    edit: &EditContext<'_>,
    range: (u64, i32, i32),
    unit: Option<&str>,
) -> AppResult<Value> {
    let EditContext {
        sid,
        user,
        received,
        ..
    } = *edit;
    let (peer, start, end) = range;
    let peer = peer.to_string();
    let owner: Option<String> = db
        .query_row(
            "SELECT user_id FROM collab_peers WHERE spec_id=? AND peer=?",
            params![sid, peer],
            |r| r.get(0),
        )
        .optional()?;
    if owner.as_ref().is_some_and(|owner| owner != &user.id) {
        return Err(forbidden());
    }
    db.execute(
        "INSERT OR IGNORE INTO collab_peers VALUES(?,?,?)",
        params![sid, peer, user.id],
    )?;
    let written = received / AUTHORSHIP_PRECISION_MS * AUTHORSHIP_PRECISION_MS;
    let last: Option<(i32,i32,i64,Option<String>)> = db.query_row("SELECT start_counter,end_counter,written_at,unit_id FROM authorship_ops WHERE spec_id=? AND peer=? ORDER BY start_counter DESC LIMIT 1",params![sid,peer],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
    let mut from = start;
    if let Some((old_start, old_end, time, old_unit)) = last
        && old_end == start
        && time == written
        && old_unit.as_deref() == unit
    {
        from = old_start;
        db.execute("UPDATE authorship_ops SET end_counter=? WHERE spec_id=? AND peer=? AND start_counter=?",params![end,sid,peer,from])?;
    }
    if from == start {
        db.execute(
            "INSERT INTO authorship_ops VALUES(?,?,?,?,?,?,?,?)",
            params![sid, peer, start, end, user.id, user.name, written, unit],
        )?;
    }
    Ok(
        json!({"peer":peer,"start":from,"end":end,"user_id":user.id,"user_name":user.name,"written_at":written,"unit_id":unit}),
    )
}

pub(super) fn initial_state(app: &App, sid: &str) -> AppResult<Value> {
    let db = app.db();
    let snapshot: Vec<u8> =
        db.query_row("SELECT snapshot FROM specs WHERE id=?", [sid], |r| r.get(0))?;
    let attribution = list(
        &db,
        "SELECT peer,start_counter AS start,end_counter AS end,user_id,user_name,written_at,unit_id FROM authorship_ops WHERE spec_id=? ORDER BY peer,start_counter",
        &[&sid],
    )?;
    Ok(
        json!({"type":"sync","data":STANDARD.encode(snapshot),"authorship_full":true,"authorship":attribution}),
    )
}

pub(super) fn merge(app: &App, sid: &str, user: &User, data: &str) -> AppResult<Value> {
    merge_at(app, sid, user, data, now())
}

fn merge_at(app: &App, sid: &str, user: &User, data: &str, received: i64) -> AppResult<Value> {
    let bytes = STANDARD
        .decode(data)
        .map_err(|_| bad("共同編集データが不正です"))?;
    if bytes.len() > MAX_TEXT * 2 {
        return Err(bad("編集データが大きすぎます"));
    }
    let mut db = app.db();
    spec_project(&db, sid, user)?;
    let tx = db.transaction()?;
    provisional::writable(&tx, sid)?;
    let result = merge_transaction(&tx, sid, user, data, &bytes, received)?;
    tx.commit()?;
    Ok(result)
}

pub(super) fn merge_transaction(
    tx: &Connection,
    sid: &str,
    user: &User,
    data: &str,
    bytes: &[u8],
    received: i64,
) -> AppResult<Value> {
    let (snapshot, previous, title, updated): (Vec<u8>, String, String, i64) = tx.query_row(
        "SELECT snapshot,body,title,updated FROM specs WHERE id=?",
        [sid],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    let before_doc = LoroDoc::new();
    before_doc
        .import(&snapshot)
        .map_err(|_| bad("共同編集データを読み込めません"))?;
    let doc = before_doc.fork();
    let vv = doc.oplog_vv();
    let captured = Arc::new(Mutex::new(Vec::<Vec<TextDelta>>::new()));
    let sink = captured.clone();
    let _subscription = doc.subscribe(
        &ContainerID::new_root("content", ContainerType::Text),
        Arc::new(move |event| {
            for event in event.events {
                if let loro::event::Diff::Text(delta) = event.diff {
                    sink.lock().unwrap().push(delta);
                }
            }
        }),
    );
    let status = doc
        .import(bytes)
        .map_err(|_| bad("共同編集データが不正です"))?;
    if status
        .pending
        .is_some_and(|range| range.iter().any(|(_, (start, end))| end > start))
    {
        return Err(bad("依存する編集が不足しています。再接続してください"));
    }
    let new_ranges: Vec<_> = doc
        .oplog_vv()
        .iter()
        .filter_map(|(peer, end)| {
            let start = vv.get(peer).copied().unwrap_or(0);
            (*end > start).then_some((*peer, start, *end))
        })
        .collect();
    if new_ranges.is_empty() {
        return Ok(json!({"type":"sync","data":data,"authorship":[]}));
    }
    let body = doc.get_text("content").to_string();
    if body.len() > MAX_TEXT {
        return Err(bad("仕様書は2MBまでです"));
    }
    let before: Vec<char> = previous.chars().collect();
    let deltas = captured.lock().unwrap();
    // One import produces one composed Text delta. Reject an unexpected shape rather than misattribute it.
    if deltas.len() > 1 {
        return Err(bad("編集差分を安全に記録できません。再接続してください"));
    }
    let (mut changes, after) = changes_from_delta(
        &before,
        deltas.first().map(Vec::as_slice).unwrap_or(&[]),
        received,
    )?;
    if after.iter().collect::<String>() != body {
        return Err(bad("編集差分と本文が一致しません"));
    }
    let mut keys = HashSet::new();
    let mut count = 0;
    for change in &mut changes {
        keys.extend(line_keys(
            &before_doc,
            &before,
            change.old_from,
            change.old_to,
        )?);
        keys.extend(line_keys(&doc, &after, change.new_from, change.new_to)?);
        change.patch.line_key = line_key(&before_doc, &before, change.old_from)?;
        change.patch.line = before[..change.old_from]
            .iter()
            .filter(|c| **c == '\n')
            .count()
            + 1;
        let line_start = before[..change.old_from]
            .iter()
            .rposition(|c| *c == '\n')
            .map(|i| i + 1)
            .unwrap_or(0);
        change.patch.column = change.old_from - line_start;
        count += change.patch.removed.chars().count() + change.patch.inserted.chars().count();
    }
    let t = if changes.is_empty() {
        updated
    } else {
        next_spec_timestamp(tx, sid, updated)?
    };
    let edit = EditContext {
        sid,
        user,
        previous: &previous,
        body: &body,
        title: &title,
        received,
        updated: t,
    };
    // Read before choose_unit updates the revision timestamp. Patch IDs alone
    // cannot detect another editor composing into an older open revision.
    let latest_revision: Option<String> = tx
        .query_row(
            "SELECT id FROM revisions WHERE spec_id=? ORDER BY updated DESC,rowid DESC LIMIT 1",
            [sid],
            |r| r.get(0),
        )
        .optional()?;
    let unit = if changes.is_empty() {
        None
    } else {
        Some(choose_unit(tx, &edit, &keys, count)?)
    };
    if let Some(rid) = &unit {
        for change in changes {
            append_patch(tx, rid, change.patch, latest_revision.as_ref() == Some(rid))?;
        }
    }
    let mut attribution = Vec::new();
    for (peer, start, end) in new_ranges {
        attribution.push(record_ops(tx, &edit, (peer, start, end), unit.as_deref())?);
    }
    let snapshot = doc
        .export(ExportMode::Snapshot)
        .map_err(|_| bad("共同編集データを保存できません"))?;
    tx.execute(
        "UPDATE specs SET snapshot=?,body=?,updated=? WHERE id=?",
        params![snapshot, body, t, sid],
    )?;
    Ok(json!({"type":"sync","data":data,"authorship":attribution}))
}

pub(super) fn history(db: &Connection, sid: &str) -> AppResult<Value> {
    let mut revisions = list(
        db,
        "SELECT r.id,r.user_name,r.title,r.body,r.previous_body,r.updated,u.started,u.changed_chars FROM revisions r LEFT JOIN revision_units u ON u.revision_id=r.id WHERE r.spec_id=? ORDER BY r.updated DESC,r.rowid DESC",
        &[&sid],
    )?;
    let patches = list(
        db,
        "SELECT p.revision_id,p.patch FROM revision_patches p JOIN revisions r ON r.id=p.revision_id WHERE r.spec_id=? ORDER BY p.id",
        &[&sid],
    )?;
    let mut grouped: HashMap<String, Vec<Value>> = HashMap::new();
    for patch in patches {
        let parsed: Value = serde_json::from_str(patch["patch"].as_str().unwrap())
            .map_err(|_| bad("履歴差分を読み込めません"))?;
        grouped
            .entry(patch["revision_id"].as_str().unwrap().into())
            .or_default()
            .push(parsed);
    }
    for revision in &mut revisions {
        if let Some(patches) = grouped.remove(revision["id"].as_str().unwrap()) {
            revision["patches"] = json!(patches);
        }
    }
    Ok(json!(revisions))
}

pub(super) fn cursors_message(app: &App, sid: &str) -> Value {
    let mut all = app.cursors.lock().unwrap();
    let Some(room) = all.get_mut(sid) else {
        return json!({"type":"cursors","cursors":[]});
    };
    room.retain(|_, value| now() - value["updated"].as_i64().unwrap_or(0) <= CURSOR_TTL_MS);
    json!({"type":"cursors","cursors":room.values().collect::<Vec<_>>()})
}

pub(super) fn update_cursor(
    app: &App,
    sid: &str,
    client: &str,
    user: &User,
    value: &Value,
) -> AppResult<Value> {
    spec_project(&app.db(), sid, user)?;
    app.throttle(format!("cursor:{client}"), CURSOR_REQUESTS_PER_MINUTE)?;
    if value["anchor"].is_null() && value["head"].is_null() {
        if let Some(room) = app.cursors.lock().unwrap().get_mut(sid) {
            room.remove(client);
        }
    } else {
        for key in ["anchor", "head"] {
            let encoded = value[key]
                .as_str()
                .filter(|s| s.len() <= MAX_CURSOR_BYTES)
                .ok_or(bad("カーソル情報が不正です"))?;
            let bytes = STANDARD
                .decode(encoded)
                .map_err(|_| bad("カーソル情報が不正です"))?;
            let cursor =
                RelativeCursor::decode(&bytes).map_err(|_| bad("カーソル情報が不正です"))?;
            if cursor.container != ContainerID::new_root("content", ContainerType::Text) {
                return Err(bad("カーソルの対象が不正です"));
            }
        }
        app.cursors.lock().unwrap().entry(sid.into()).or_default().insert(client.into(),json!({"client_id":client,"user_id":user.id,"user_name":user.name,"anchor":value["anchor"],"head":value["head"],"updated":now()}));
    }
    Ok(cursors_message(app, sid))
}
