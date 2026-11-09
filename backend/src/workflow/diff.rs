use super::*;
use std::collections::{BTreeMap, BTreeSet};

const CONTEXT: usize = 3;
const MAX_DIFF_CELLS: usize = 1_000_000;

#[derive(Serialize)]
struct SpecSnapshot {
    id: String,
    title: String,
    body: String,
    updated: i64,
    provisional: bool,
}
#[derive(Serialize, PartialEq)]
struct AssetSnapshot {
    name: String,
    sha256: String,
    url: String,
}
struct Snapshot {
    specs: BTreeMap<String, SpecSnapshot>,
    assets: BTreeMap<String, AssetSnapshot>,
}
fn snapshot(db: &Connection, iid: &str) -> AppResult<Snapshot> {
    phase_snapshot(db, iid, false)
}
fn phase_snapshot(db: &Connection, iid: &str, end: bool) -> AppResult<Snapshot> {
    let query = if end {
        "SELECT spec_id,title,body,updated,1 FROM implementation_end_specs WHERE implementation_id=? ORDER BY spec_id"
    } else {
        "SELECT s.spec_id,s.title,s.body,s.updated,EXISTS(SELECT 1 FROM implementation_provisional p WHERE p.implementation_id=s.implementation_id AND p.spec_id=s.spec_id) FROM implementation_specs s WHERE s.implementation_id=? ORDER BY s.spec_id"
    };
    let mut statement = db.prepare(query)?;
    let specs = statement
        .query_map([iid], |r| {
            let spec = SpecSnapshot {
                id: r.get(0)?,
                title: r.get(1)?,
                body: r.get(2)?,
                updated: r.get(3)?,
                provisional: r.get(4)?,
            };
            Ok((spec.id.clone(), spec))
        })?
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    let mut statement = db.prepare(if end {"SELECT asset_id,name,bytes FROM implementation_end_assets WHERE implementation_id=? ORDER BY asset_id"} else {"SELECT asset_id,name,bytes FROM implementation_assets WHERE implementation_id=? ORDER BY asset_id"})?;
    let assets = statement
        .query_map([iid], |r| {
            let aid: String = r.get(0)?;
            let bytes: Vec<u8> = r.get(2)?;
            Ok((
                aid.clone(),
                AssetSnapshot {
                    name: r.get(1)?,
                    sha256: format!("{:x}", Sha256::digest(&bytes)),
                    url: if end {
                        format!("/api/implementations/{iid}/end-assets/{aid}")
                    } else {
                        format!("/api/implementations/{iid}/assets/{aid}")
                    },
                },
            ))
        })?
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    Ok(Snapshot { specs, assets })
}

#[derive(Clone, Copy)]
struct Line<'a> {
    kind: char,
    text: &'a str,
}

// Bound the LCS table. Large replacements remain exact, but need not be minimal.
fn line_changes<'a>(old: &'a [&'a str], new: &'a [&'a str]) -> (Vec<Line<'a>>, bool) {
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let a = &old[prefix..old.len() - suffix];
    let b = &new[prefix..new.len() - suffix];
    let fallback = !a.is_empty()
        && !b.is_empty()
        && a.len()
            .saturating_add(1)
            .saturating_mul(b.len().saturating_add(1))
            > MAX_DIFF_CELLS;
    let mut result: Vec<Line<'a>> = old[..prefix]
        .iter()
        .map(|text| Line { kind: ' ', text })
        .collect();
    if fallback || a.is_empty() || b.is_empty() {
        result.extend(a.iter().map(|text| Line { kind: '-', text }));
        result.extend(b.iter().map(|text| Line { kind: '+', text }));
    } else {
        let width = b.len() + 1;
        let mut table = vec![0u32; (a.len() + 1) * width];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                table[i * width + j] = if a[i] == b[j] {
                    table[(i + 1) * width + j + 1] + 1
                } else {
                    table[(i + 1) * width + j].max(table[i * width + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < a.len() || j < b.len() {
            if i < a.len() && j < b.len() && a[i] == b[j] {
                result.push(Line {
                    kind: ' ',
                    text: a[i],
                });
                i += 1;
                j += 1;
            } else if i < a.len()
                && (j == b.len() || table[(i + 1) * width + j] >= table[i * width + j + 1])
            {
                result.push(Line {
                    kind: '-',
                    text: a[i],
                });
                i += 1;
            } else {
                result.push(Line {
                    kind: '+',
                    text: b[j],
                });
                j += 1;
            }
        }
    }
    result.extend(
        old[old.len() - suffix..]
            .iter()
            .map(|text| Line { kind: ' ', text }),
    );
    (result, fallback)
}
fn unified_diff(sid: &str, old: Option<&str>, new: Option<&str>) -> (String, bool) {
    let before = old.unwrap_or("");
    let after = new.unwrap_or("");
    if before == after {
        return (String::new(), false);
    }
    let old_lines: Vec<_> = before.split_inclusive('\n').collect();
    let new_lines: Vec<_> = after.split_inclusive('\n').collect();
    let (lines, fallback) = line_changes(&old_lines, &new_lines);
    let mut windows: Vec<(usize, usize)> = Vec::new();
    for (index, _) in lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.kind != ' ')
    {
        let from = index.saturating_sub(CONTEXT);
        let to = (index + 1 + CONTEXT).min(lines.len());
        if let Some(last) = windows.last_mut()
            && from <= last.1
        {
            last.1 = to;
        } else {
            windows.push((from, to));
        }
    }
    let old_path = old
        .map(|_| format!("a/specs/{sid}.md"))
        .unwrap_or("/dev/null".into());
    let new_path = new
        .map(|_| format!("b/specs/{sid}.md"))
        .unwrap_or("/dev/null".into());
    let mut output = format!("--- {old_path}\n+++ {new_path}\n");
    let (mut position, mut old_line, mut new_line) = (0, 1, 1);
    for (from, to) in windows {
        for line in &lines[position..from] {
            old_line += usize::from(line.kind != '+');
            new_line += usize::from(line.kind != '-');
        }
        let old_count = lines[from..to]
            .iter()
            .filter(|line| line.kind != '+')
            .count();
        let new_count = lines[from..to]
            .iter()
            .filter(|line| line.kind != '-')
            .count();
        output.push_str(&format!(
            "@@ -{},{} +{},{} @@\n",
            if old_count == 0 {
                old_line - 1
            } else {
                old_line
            },
            old_count,
            if new_count == 0 {
                new_line - 1
            } else {
                new_line
            },
            new_count
        ));
        for line in &lines[from..to] {
            output.push(line.kind);
            output.push_str(line.text);
            if !line.text.ends_with('\n') {
                output.push_str("\n\\ No newline at end of file\n");
            }
        }
        old_line += old_count;
        new_line += new_count;
        position = to;
    }
    (output, fallback)
}
fn compare(previous: Option<Snapshot>, current: Snapshot) -> (Vec<Value>, Vec<Value>) {
    let empty = Snapshot {
        specs: BTreeMap::new(),
        assets: BTreeMap::new(),
    };
    let before = previous.as_ref().unwrap_or(&empty);
    let keys: BTreeSet<_> = before.specs.keys().chain(current.specs.keys()).collect();
    let mut specs = Vec::new();
    for sid in keys {
        let old = before.specs.get(sid);
        let new = current.specs.get(sid);
        if old
            .zip(new)
            .is_some_and(|(a, b)| a.title == b.title && a.body == b.body)
        {
            continue;
        }
        let (diff, fallback) = unified_diff(
            sid,
            old.map(|s| s.body.as_str()),
            new.map(|s| s.body.as_str()),
        );
        let change = if old.is_none() {
            "added"
        } else if new.is_none() {
            "removed"
        } else {
            "modified"
        };
        specs.push(json!({"spec_id":sid,"provisional":new.or(old).is_some_and(|s|s.provisional),"change":change,"previous":old,"current":new,"unified_diff":diff,"diff_mode":if fallback {"bounded_replacement"} else {"line"}}));
    }
    let keys: BTreeSet<_> = before.assets.keys().chain(current.assets.keys()).collect();
    let mut assets = Vec::new();
    for aid in keys {
        let old = before.assets.get(aid);
        let new = current.assets.get(aid);
        if old
            .zip(new)
            .is_some_and(|(a, b)| a.name == b.name && a.sha256 == b.sha256)
        {
            continue;
        }
        assets.push(json!({"asset_id":aid,"change":if old.is_none() {"added"} else if new.is_none() {"removed"} else {"modified"},"previous":old,"current":new}));
    }
    (specs, assets)
}

pub(crate) async fn implementation_diff(
    State(app): State<App>,
    headers: HeaderMap,
    Path(iid): Path<String>,
) -> AppResult<Json<Value>> {
    let did = implementation_dev(&app.db(), &iid)?;
    actor(&app, &headers, &did)?;
    let (previous_id, previous_started, started, previous, current) = {
        let db = app.db();
        let started: i64 = db.query_row(
            "SELECT started FROM implementations WHERE id=?",
            [&iid],
            |r| r.get(0),
        )?;
        // Creation order is unambiguous even when two starts have the same timestamp.
        let prior:Option<(String,i64)>=db.query_row("SELECT p.id,p.started FROM implementations p JOIN implementations c ON c.id=? WHERE p.development_id=c.development_id AND p.rowid<c.rowid ORDER BY p.rowid DESC LIMIT 1",[&iid],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        let previous = prior
            .as_ref()
            .map(|(id, _)| snapshot(&db, id))
            .transpose()?;
        let (pid, time) = prior
            .map(|(id, time)| (Some(id), Some(time)))
            .unwrap_or_default();
        (pid, time, started, previous, snapshot(&db, &iid)?)
    };
    let (specs, assets) = tokio::task::spawn_blocking(move || compare(previous, current))
        .await
        .map_err(|_| {
            AppError(
                StatusCode::INTERNAL_SERVER_ERROR,
                "仕様書diffの生成に失敗しました".into(),
            )
        })?;
    Ok(Json(
        json!({"implementation_id":iid,"previous_implementation_id":previous_id,"started":started,"previous_started":previous_started,"initial":previous_id.is_none(),"specs":specs,"assets":assets}),
    ))
}

pub(crate) async fn completion_diff(
    State(app): State<App>,
    headers: HeaderMap,
    Path(iid): Path<String>,
) -> AppResult<Json<Value>> {
    let did = implementation_dev(&app.db(), &iid)?;
    actor(&app, &headers, &did)?;
    let (before, after, started, completed) = {
        let db = app.db();
        let captured: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM implementation_end_capture WHERE implementation_id=?)",
            [&iid],
            |r| r.get(0),
        )?;
        if !captured {
            return Err(conflict("完了時点の暫定仕様書は記録されていません"));
        }
        let (started, completed): (i64, i64) = db.query_row(
            "SELECT started,completed FROM implementations WHERE id=?",
            [&iid],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let mut before = snapshot(&db, &iid)?;
        before.specs.retain(|_, s| s.provisional);
        let ids = list(
            &db,
            "SELECT asset_id FROM implementation_provisional_assets WHERE implementation_id=?",
            &[&iid],
        )?;
        before
            .assets
            .retain(|id, _| ids.iter().any(|r| r["asset_id"] == *id));
        (before, phase_snapshot(&db, &iid, true)?, started, completed)
    };
    let (specs, assets) = tokio::task::spawn_blocking(move || compare(Some(before), after))
        .await
        .map_err(|_| bad("diffの生成に失敗しました"))?;
    Ok(Json(
        json!({"implementation_id":iid,"previous_implementation_id":iid,"initial":false,"started":completed,"previous_started":started,"specs":specs,"assets":assets}),
    ))
}
pub(crate) async fn end_asset(
    State(app): State<App>,
    headers: HeaderMap,
    Path((iid, aid)): Path<(String, String)>,
) -> AppResult<Response> {
    let did = implementation_dev(&app.db(), &iid)?;
    actor(&app, &headers, &did)?;
    let bytes: Vec<u8> = app
        .db()
        .query_row(
            "SELECT bytes FROM implementation_end_assets WHERE implementation_id=? AND asset_id=?",
            params![iid, aid],
            |r| r.get(0),
        )
        .optional()?
        .ok_or(missing())?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "private, no-store"),
        ],
        bytes,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unified_diff_preserves_unicode_line_endings_and_context() {
        let (diff, fallback) = unified_diff(
            "s",
            Some("# 日本語\n古い🙂\n末尾"),
            Some("# 日本語\n新しい🙂\n末尾\n"),
        );
        assert!(!fallback);
        assert!(diff.contains("@@ -1,3 +1,3 @@"));
        assert!(diff.contains("-古い🙂\n+新しい🙂\n") || diff.contains("-古い🙂\n-末尾\n"));
        assert!(diff.contains("\\ No newline at end of file"));
        assert_eq!(
            unified_diff("s", Some("a\r\n"), Some("b\r\n")).0,
            "--- a/specs/s.md\n+++ b/specs/s.md\n@@ -1,1 +1,1 @@\n-a\r\n+b\r\n"
        );
    }
    #[test]
    fn empty_files_additions_deletions_and_no_change() {
        assert!(
            unified_diff("s", None, Some("a\n"))
                .0
                .contains("@@ -0,0 +1,1 @@\n+a\n")
        );
        assert!(
            unified_diff("s", Some("a"), None)
                .0
                .contains("@@ -1,1 +0,0 @@\n-a\n\\ No newline")
        );
        assert_eq!(unified_diff("s", Some(""), Some("")).0, "");
    }
    #[test]
    fn separated_changes_have_separate_context_hunks() {
        let old = (0..30).map(|i| format!("line {i}\n")).collect::<String>();
        let new = old
            .replace("line 1\n", "changed 1\n")
            .replace("line 28\n", "changed 28\n");
        assert_eq!(
            unified_diff("s", Some(&old), Some(&new))
                .0
                .matches("@@ -")
                .count(),
            2
        );
    }
    #[test]
    fn large_changes_use_bounded_memory_and_preserve_both_inputs() {
        let old = (0..1200).map(|i| format!("old {i}\n")).collect::<Vec<_>>();
        let new = (0..1200).map(|i| format!("new {i}\n")).collect::<Vec<_>>();
        let a = old.iter().map(String::as_str).collect::<Vec<_>>();
        let b = new.iter().map(String::as_str).collect::<Vec<_>>();
        let (lines, fallback) = line_changes(&a, &b);
        assert!(fallback);
        assert_eq!(
            lines
                .iter()
                .filter(|l| l.kind != '+')
                .map(|l| l.text)
                .collect::<String>(),
            old.concat()
        );
        assert_eq!(
            lines
                .iter()
                .filter(|l| l.kind != '-')
                .map(|l| l.text)
                .collect::<String>(),
            new.concat()
        );
    }
}
