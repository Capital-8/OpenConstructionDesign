// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Diagnostic, never merged: after every undo step a copy of the model takes it back, and every
//! table is compared with the one before the step. Differences go to the process's stderr.
use crate::Model;
use rusqlite::types::Value;
use rusqlite::Connection;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Write;

type Rows = Vec<(i64, Vec<Value>)>;
type Dump = BTreeMap<String, (Vec<String>, Rows)>;

pub(crate) struct Before {
    top: i64,
    dump: Dump,
}

const SKIP: &[&str] = &["op", "ai_audit", "ai_policy", "ai_chat", "mesh_proto", "mesh_geo", "comp_thumb", "join_cache", "clash_item"];
const MAX_BYTES: i64 = 3_000_000;
const PER_KIND: usize = 12;

thread_local! {
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static DONE: RefCell<HashMap<String, usize>> = RefCell::new(HashMap::new());
    static SAID: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

fn say(line: String) {
    let _ = std::io::stderr().write_all((line + "\n").as_bytes());
}

fn dump(db: &Connection) -> rusqlite::Result<Dump> {
    let mut out = Dump::new();
    let names: Vec<String> = db
        .prepare("SELECT name FROM main.sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for t in names {
        if SKIP.contains(&t.as_str()) {
            continue;
        }
        let tail = if t == "meta" { " WHERE key NOT IN ('project_uid','writer_stamp','finite_seal','content_checksum')" } else { "" };
        let (mut st, first) = match db.prepare(&format!("SELECT rowid, * FROM main.\"{t}\"{tail}")) {
            Ok(s) => (s, 1),
            Err(_) => (db.prepare(&format!("SELECT * FROM main.\"{t}\"{tail}"))?, 0),
        };
        let cols: Vec<String> = st.column_names().iter().skip(first).map(|c| c.to_string()).collect();
        let n = st.column_count();
        let rows: Rows = st
            .query_map([], |r| {
                let id = if first == 1 { r.get(0)? } else { 0 };
                Ok((id, (first..n).map(|i| r.get::<_, Value>(i)).collect::<Result<Vec<Value>, _>>()?))
            })?
            .collect::<Result<_, _>>()?;
        if !rows.is_empty() {
            out.insert(t, (cols, rows));
        }
    }
    Ok(out)
}

fn size(db: &Connection) -> i64 {
    let get = |p: &str| db.query_row(p, [], |r| r.get::<_, i64>(0)).unwrap_or(i64::MAX / 100_000);
    get("PRAGMA main.page_count") * get("PRAGMA main.page_size")
}

fn quiet(m: &Model) -> bool {
    !BUSY.with(Cell::get) && m.db.is_autocommit() && !m.regen.held && !m.regen.owed && size(&m.db) < MAX_BYTES
}

pub(crate) fn before(m: &Model, label: &str) -> Option<Before> {
    if !quiet(m) || DONE.with(|d| d.borrow().get(label).copied().unwrap_or(0) >= PER_KIND) {
        return None;
    }
    Some(Before { top: m.op_top().ok()?, dump: dump(&m.db).ok()? })
}

fn short(v: &Value) -> String {
    format!("{v:?}").chars().take(90).collect()
}

pub(crate) fn after(m: &Model, label: &str, was: Option<Before>) {
    let Some(was) = was else { return };
    if !quiet(m) || m.op_top().ok() == Some(was.top) {
        return;
    }
    let steps: i64 = m.db.query_row("SELECT COUNT(*) FROM op WHERE seq>?1", [was.top], |r| r.get(0)).unwrap_or(0);
    if steps != 1 {
        return;
    }
    let kind: String = m.db.query_row("SELECT kind FROM op ORDER BY seq DESC LIMIT 1", [], |r| r.get(0)).unwrap_or_default();
    let test = std::thread::current().name().unwrap_or("?").to_string();
    if DONE.with(|d| {
        let mut d = d.borrow_mut();
        let n = d.entry(label.to_string()).or_default();
        *n += 1;
        *n == 1
    }) {
        say(format!("UNDOCHECK kind {label}/{kind} [{test}]"));
    }
    BUSY.with(|b| b.set(true));
    let undone = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut copy = m.worker_copy()?.open()?;
        copy.undo()?;
        Ok::<Dump, crate::Error>(dump(&copy.db)?)
    }));
    BUSY.with(|b| b.set(false));
    let now = match undone {
        Ok(Ok(d)) => d,
        Ok(Err(e)) => return say(format!("UNDOCHECK REFUSED {label}/{kind} [{test}] {e}")),
        Err(_) => return say(format!("UNDOCHECK PANIC {label}/{kind} [{test}]")),
    };
    let none = (vec![], vec![]);
    let names: BTreeSet<&String> = was.dump.keys().chain(now.keys()).collect();
    for t in names {
        let (c0, a) = was.dump.get(t).unwrap_or(&none);
        let (c1, b) = now.get(t).unwrap_or(&none);
        if a == b {
            continue;
        }
        let cols = if c0.is_empty() { c1 } else { c0 };
        let mut extra: Vec<&(i64, Vec<Value>)> = b.iter().collect();
        let mut gone = vec![];
        for row in a {
            match extra.iter().position(|x| x.1 == row.1) {
                Some(i) => {
                    extra.swap_remove(i);
                }
                None => gone.push(row),
            }
        }
        if gone.is_empty() && extra.is_empty() {
            continue;
        }
        // rows that only carry another row id: the same values without `id`
        let bare = |r: &(i64, Vec<Value>)| -> Vec<Value> {
            r.1.iter().zip(cols).filter(|(_, c)| *c != "id").map(|(v, _)| v.clone()).collect()
        };
        let mut left: Vec<Vec<Value>> = extra.iter().map(|r| bare(*r)).collect();
        let only_ids = gone.len() == extra.len()
            && gone.iter().all(|g| left.iter().position(|x| *x == bare(*g)).map(|i| left.swap_remove(i)).is_some());
        let (mut cells, mut sample) = (BTreeSet::new(), String::new());
        for g in &gone {
            if let Some(x) = extra.iter().find(|x| x.0 == g.0 && g.0 != 0) {
                for (i, c) in cols.iter().enumerate() {
                    if g.1.get(i) != x.1.get(i) {
                        cells.insert(c.as_str());
                        if sample.is_empty() {
                            sample = format!("row {} {c}: was {} now {}", g.0, g.1.get(i).map_or(String::new(), short), x.1.get(i).map_or(String::new(), short));
                        }
                    }
                }
            }
        }
        if sample.is_empty() {
            let row = |r: Option<&&(i64, Vec<Value>)>| r.map_or("-".into(), |r| r.1.iter().map(short).collect::<Vec<_>>().join("|").chars().take(260).collect::<String>());
            sample = format!("lost {} | more {}", row(gone.first()), row(extra.first()));
        }
        let cells: Vec<&str> = cells.into_iter().collect();
        let sig = format!("{label}/{kind} {t} {}", cells.join(","));
        if SAID.with(|s| s.borrow_mut().insert(sig.clone())) {
            let ids = if only_ids { " IDS-ONLY" } else { "" };
            say(format!("UNDOCHECK DIFF{ids} {sig} [{test}] lost {} more {} of {} | {sample}", gone.len(), extra.len(), a.len()));
        }
    }
}
