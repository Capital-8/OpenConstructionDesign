// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Issues in a merge, matched by guid: new ones arrive with comments, documents and elements, and
//! a known one takes the comments and the fields only the colleague changed.

use std::collections::BTreeMap;

use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, Statement};

use super::analyze::lookup;
use super::settings::{has_row, has_table, no_base};
use super::Prepared;
use crate::{Error, Snapshots};

const FIELDS: [&str; 13] = [
    "title", "status", "priority", "assignee", "description", "author", "created", "source", "source_key", "viewpoint",
    "snapshot", "markup", "bcf",
];
/// [`FIELDS`] that say who made an issue and from what: they stay.
const MADE_FROM: std::ops::Range<usize> = 5..9;
/// The exchange fields name the documents: both come together.
const BCF: usize = 12;

type Elem = (String, i64, Option<String>);

struct Row {
    id: i64,
    modified: i64,
    vals: Vec<Value>,
}

/// What an apply writes for one issue of the colleague.
pub(crate) struct Take {
    /// The issue here; none: it is new.
    mine: Option<i64>,
    their: i64,
    set: Vec<(usize, Value)>,
    /// Linked elements with the numbers of this file.
    elems: Option<Vec<Elem>>,
    comments: Vec<i64>,
}

fn rows(db: &Connection, schema: &str) -> Result<BTreeMap<String, Row>, Error> {
    if !has_table(db, schema, "issue")? {
        return Ok(BTreeMap::new());
    }
    let mut st = db.prepare(&format!("SELECT id, guid, modified, {} FROM {schema}.issue", FIELDS.join(",")))?;
    let v = st
        .query_map([], |r| {
            let vals = (0..FIELDS.len()).map(|i| r.get(i + 3)).collect::<Result<_, _>>()?;
            Ok((r.get::<_, String>(1)?.to_lowercase(), Row { id: r.get(0)?, modified: r.get(2)?, vals }))
        })?
        .collect::<Result<_, _>>()?;
    Ok(v)
}

fn elems(db: &Connection, schema: &str, issue: i64, st: Option<&mut Statement>) -> Result<Vec<Elem>, Error> {
    let mut q = db.prepare(&format!("SELECT tbl, ref, guid FROM {schema}.issue_elem WHERE issue=?1 ORDER BY pos"))?;
    let mut out: Vec<Elem> =
        q.query_map([issue], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
    if let Some(st) = st {
        for e in out.iter_mut().filter(|e| !e.0.is_empty()) {
            e.1 = lookup(st, &e.0, e.1)?;
        }
    }
    Ok(out)
}

/// The same elements, whatever the guid of a linked one says.
fn same_elems(a: &[Elem], b: &[Elem]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| (&x.0, x.1) == (&y.0, y.1) && (!x.0.is_empty() || x.2 == y.2))
}

/// Whether an issue with this guid was in this model before, by its undo log.
fn was_here(db: &Connection, guid: &str) -> Result<bool, Error> {
    let sql = "SELECT EXISTS(SELECT 1 FROM main.op WHERE kind LIKE 'remark%' AND instr(lower(inv), ?1)>0)";
    Ok(db.query_row(sql, [guid], |r| r.get(0))?)
}

/// Issues to take over and how many differ but stay as they are here. `then` is this file as the
/// colleague took it over, if they did.
pub(crate) fn compare(
    db: &Connection,
    p: &Prepared,
    st: &mut Statement,
    then: Option<&Connection>,
) -> Result<(Vec<Take>, usize), Error> {
    let (mine, their) = (rows(db, "main")?, rows(db, "their")?);
    let base = if no_base(p) { BTreeMap::new() } else { rows(db, "base")? };
    let sent = then.map_or(Ok(BTreeMap::new()), |c| rows(c, "main"))?;
    let (mut out, mut left) = (vec![], 0);
    for (guid, t) in &their {
        let from_base = base.get(guid);
        let b = from_base.or_else(|| sent.get(guid));
        let Some(m) = mine.get(guid) else {
            // an earlier merge may have left it out: only the undo log tells that from deleted here
            if let Some(b) = b.filter(|_| p.peer.is_none() || from_base.is_none()) {
                left += usize::from(b.vals != t.vals || b.modified != t.modified);
                continue;
            }
            if p.peer.is_some() && was_here(db, guid)? {
                left += usize::from(b.is_some_and(|b| b.vals != t.vals || b.modified != t.modified));
                continue;
            }
            let comments = comments(db, t.id, None)?;
            let set = t.vals.iter().cloned().enumerate().collect();
            out.push(Take { mine: None, their: t.id, set, elems: Some(elems(db, "their", t.id, Some(&mut *st))?), comments });
            continue;
        };
        let (mut set, mut kept) = (vec![], false);
        for (i, v) in t.vals.iter().enumerate().filter(|(i, _)| !MADE_FROM.contains(i)) {
            let was = b.map(|b| &b.vals[i]);
            if was == Some(v) || *v == m.vals[i] {
                continue;
            }
            if was == Some(&m.vals[i]) {
                set.push((i, v.clone()));
            } else {
                kept = true;
            }
        }
        let (te, me) = (elems(db, "their", t.id, Some(&mut *st))?, elems(db, "main", m.id, None)?);
        let be = match (from_base, sent.get(guid), then) {
            (Some(b), ..) => Some(elems(db, "base", b.id, Some(&mut *st))?),
            (None, Some(b), Some(c)) => Some(elems(c, "main", b.id, None)?),
            _ => None,
        };
        let news = !same_elems(&te, &me) && !be.as_ref().is_some_and(|b| same_elems(b, &te));
        let take = news && be.is_some_and(|b| same_elems(&b, &me));
        kept |= news && !take;
        left += usize::from(kept);
        let comments = comments(db, t.id, Some(m.id))?;
        if !set.is_empty() || take || !comments.is_empty() {
            out.push(Take { mine: Some(m.id), their: t.id, set, elems: take.then_some(te), comments });
        }
    }
    // deleted there: it stays here
    left += base.keys().filter(|g| !their.contains_key(*g) && mine.contains_key(*g)).count();
    Ok((out, left))
}

/// Comments of their issue that are not under this issue here.
fn comments(db: &Connection, their: i64, mine: Option<i64>) -> Result<Vec<i64>, Error> {
    let mut st = db.prepare(
        "SELECT id FROM their.issue_comment t WHERE issue=?1 AND NOT EXISTS(SELECT 1 FROM main.issue_comment m \
         WHERE m.issue=?2 AND lower(m.guid)=lower(t.guid)) ORDER BY ts, id",
    )?;
    let v = st.query_map(params![their, mine], |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok(v)
}

pub(crate) fn write(db: &Connection, snaps: &mut Snapshots, takes: &[Take]) -> Result<(), Error> {
    if takes.is_empty() {
        return Ok(());
    }
    const PARTS: [&str; 3] = ["issue_elem", "issue_comment", "issue_doc"];
    for t in ["issue"].iter().chain(&PARTS) {
        snaps.watermark(db, t)?;
    }
    for t in takes {
        let id = match t.mine {
            Some(id) => {
                snaps.save(db, "issue", "id", id)?;
                for part in PARTS {
                    snaps.save(db, part, "issue", id)?;
                }
                db.execute(
                    "UPDATE main.issue SET modified=max(modified, (SELECT modified FROM their.issue WHERE id=?2)) WHERE id=?1",
                    params![id, t.their],
                )?;
                id
            }
            None => {
                db.execute(
                    "INSERT INTO main.issue(guid,title,status,priority,created,modified) \
                     SELECT guid,title,status,priority,created,modified FROM their.issue WHERE id=?1",
                    [t.their],
                )?;
                db.last_insert_rowid()
            }
        };
        // rows written anew may take numbers below the watermark that were free
        for part in ["issue_elem", "issue_doc"] {
            snaps.push_front(&format!("DELETE FROM {part} WHERE issue=?1"), vec![Value::Integer(id)]);
        }
        if !t.set.is_empty() {
            let cols: Vec<String> = t.set.iter().enumerate().map(|(n, (i, _))| format!("{}=?{}", FIELDS[*i], n + 2)).collect();
            let args = [Value::Integer(id)].into_iter().chain(t.set.iter().map(|x| x.1.clone()));
            db.execute(&format!("UPDATE main.issue SET {} WHERE id=?1", cols.join(",")), params_from_iter(args))?;
        }
        if t.set.iter().any(|x| x.0 == BCF) {
            db.execute("DELETE FROM main.issue_doc WHERE issue=?1", [id])?;
            db.execute(
                "INSERT INTO main.issue_doc(issue,guid,name,data) SELECT ?1,guid,name,data FROM their.issue_doc WHERE issue=?2",
                params![id, t.their],
            )?;
        }
        if let Some(list) = &t.elems {
            put_elems(db, id, t, list)?;
        }
        for c in &t.comments {
            db.execute(
                "INSERT INTO main.issue_comment(issue,guid,ts,author,text) \
                 SELECT ?1,guid,ts,author,text FROM their.issue_comment WHERE id=?2",
                params![id, c],
            )?;
        }
    }
    Ok(())
}

fn put_elems(db: &Connection, id: i64, t: &Take, list: &[Elem]) -> Result<(), Error> {
    db.execute("DELETE FROM main.issue_elem WHERE issue=?1", [id])?;
    for (pos, (tbl, el, guid)) in list.iter().enumerate() {
        // an element that did not come along stays known by its guid, never by a number of another
        let here = crate::phases::PHASED.contains(&tbl.as_str()) && has_row(db, "main", tbl, *el)?;
        if !here && guid.is_none() {
            continue;
        }
        let (tbl, el) = if here { (tbl.as_str(), *el) } else { ("", 0) };
        db.execute(
            "INSERT INTO main.issue_elem(issue,pos,tbl,ref,guid) VALUES (?1,?2,?3,?4,?5)",
            params![id, pos as i64, tbl, el, guid],
        )?;
    }
    let same = same_elems(&elems(db, "main", id, None)?, &elems(db, "their", t.their, None)?);
    if t.mine.is_none() && !same {
        // the key holds element numbers of the other file: here it would name another cause
        db.execute("UPDATE main.issue SET source_key='' WHERE id=?1", [id])?;
    }
    Ok(())
}
