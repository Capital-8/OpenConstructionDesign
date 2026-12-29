// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Project settings a merge takes over from `meta`: the schedules of the project and the IFC class
//! of a component category, the crop and annotation scale of a view, area schemes without areas.
//! What only the colleague changed arrives; what both sides changed stays as it is here and is
//! counted. Schedules are compared field by field, like elements.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::types::Value;
use rusqlite::{params, Connection, OptionalExtension, Statement};
use serde_json::{json, Value as J};

use super::analyze::{lookup, map_lookup};
use super::Prepared;
use crate::area_scheme::{like, register, AREAS, SCHEME};
use crate::ops::Inv;
use crate::{Error, Snapshots, SCHEDULE_DEFS_KEY};

/// Numbers of schedules in `mg_map`, beside the ids of rows.
pub(crate) const NUMBERS: &str = "schedule_def";
/// Sheet key of a schedule with a number.
const PLACED: &str = "sched:";

/// What a merge writes to `meta`.
#[derive(Default)]
pub(crate) struct Settings {
    pub taken: usize,
    /// Changed on both sides: they stay as they are here.
    pub left: usize,
    /// Crops and scales of views and area schemes without an area that arrive.
    pub views: usize,
    write: Vec<(String, Option<Value>)>,
    looks: Vec<(ViewLook, Option<Value>)>,
    pub schemes: Vec<String>,
}

/// Table and id of a view, and whether it is its crop (`drawq_style`) or its annotation scale.
type ViewLook = (&'static str, i64, bool);

/// Table of a view, its kind in a crop key and in `anno_view_scale`.
const VIEWS: [(&str, &str, &str); 4] = [
    ("level", "level", "plan"),
    ("view_def", "view_def", "section"),
    ("anno_legend", "", "legend"),
    ("anno_drafting", "", "drafting"),
];

/// A schedule of the colleague's file, its state in the base and its place in the list here.
struct Pair {
    their: usize,
    base: Option<usize>,
    mine: Option<usize>,
    /// Number in this file; 0: never given one.
    number: i64,
    /// The number of the base schedule belongs to another schedule here.
    replaced: bool,
}

/// Schedules of the three files and which of them are the same one.
#[derive(Default)]
pub(crate) struct Schedules {
    mine: Vec<J>,
    base: Vec<J>,
    their: Vec<J>,
    pairs: Vec<Pair>,
    /// Numbers of the colleague and here, as earlier merges left them.
    before: BTreeMap<i64, i64>,
    /// A list that cannot be read, or one of a newer version, is left alone.
    unreadable: bool,
}

/// A copy without shared history: nothing is known about how a setting was before.
fn no_base(p: &Prepared) -> bool {
    p.by_key && p.peer.is_none()
}

fn stored(db: &Connection, schema: &str) -> Result<Option<String>, Error> {
    let sql = format!("SELECT CAST(value AS TEXT) FROM {schema}.meta WHERE key=?1");
    Ok(db.query_row(&sql, [SCHEDULE_DEFS_KEY], |r| r.get(0)).optional()?)
}

/// `None`: the text is not a list of schedules this build can read.
fn listed(text: Option<&str>) -> Option<Vec<J>> {
    let Some(text) = text else { return Some(vec![]) };
    let v: J = serde_json::from_str(text).ok()?;
    if v["v"].as_i64().unwrap_or(1) != 1 {
        return None;
    }
    let list = v["schedules"].as_array()?;
    list.iter().all(J::is_object).then(|| list.clone())
}

fn number(d: &J) -> i64 {
    d["id"].as_i64().unwrap_or(0)
}

fn name(d: &J) -> &str {
    d["name"].as_str().unwrap_or_default().trim()
}

/// The schedule `id`, or one of that name when one of the two never had a number.
fn find(list: &[J], id: i64, called: &str) -> Option<usize> {
    let by_id = list.iter().position(|d| id != 0 && number(d) == id);
    by_id.or_else(|| list.iter().position(|d| name(d) == called && (id == 0 || number(d) == 0)))
}

/// Whether `d` is `was` after some edits: a number is given again once its schedule is deleted, so
/// two of name, categories and columns must agree. `Walls 2` is the name a merge gives `Walls`.
fn same_origin(was: &J, d: &J) -> bool {
    let numbered = |a: &str, b: &str| {
        a.strip_prefix(b).and_then(|r| r.strip_prefix(' ')).is_some_and(|n| n.parse::<u32>().is_ok())
    };
    let (a, b) = (name(was), name(d));
    let named = a == b || numbered(a, b) || numbered(b, a);
    // a project parameter has another id in the other file
    let columns = |d: &J| {
        let mut c = d["columns"].clone();
        keys_in(&mut c, "", &mut |_, _| Ok(0)).map(|()| c).ok()
    };
    [named, was["cats"] == d["cats"], columns(was) == columns(d)].into_iter().filter(|x| *x).count() > 1
}

/// Pairs the schedules and gives those of the colleague their numbers here (`mg_map`), so the
/// keys of schedules placed on sheets are translated with the rows.
pub(crate) fn number_schedules(db: &Connection, p: &Prepared) -> Result<Schedules, Error> {
    let base = if no_base(p) { None } else { stored(db, "base")? };
    let (mine, their) = (stored(db, "main")?, stored(db, "their")?);
    let (Some(mine), Some(base), Some(their)) =
        (listed(mine.as_deref()), listed(base.as_deref()), listed(their.as_deref()))
    else {
        return Ok(Schedules { unreadable: true, ..Default::default() });
    };
    let mut taken: BTreeSet<i64> = mine.iter().chain(&base).chain(&their).map(number).collect();
    let before: Vec<(i64, i64)> = db
        .prepare("SELECT their, mine FROM temp.mg_map WHERE tbl=?1")?
        .query_map([NUMBERS], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    taken.extend(before.iter().map(|x| x.1));
    let before: BTreeMap<i64, i64> = before.into_iter().collect();
    let mut next = taken.last().copied().unwrap_or(0).max(0) + 1;
    let here: BTreeSet<i64> = mine.iter().map(number).filter(|n| *n != 0).collect();
    let mut given: BTreeSet<i64> = before.values().copied().collect();
    let (mut seen, mut met, mut numbered) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    let mut pairs = vec![];
    for (i, t) in their.iter().enumerate() {
        let id = number(t);
        let mut b = find(&base, id, name(t)).filter(|b| same_origin(&base[*b], t) && seen.insert(*b));
        // one the colleague took from this file is not in the base
        let taken_here = |n: i64| mine.iter().any(|d| number(d) == n && same_origin(d, t));
        let known = before.get(&id).copied().filter(|n| b.is_some() || taken_here(*n));
        let mut m = match (known, b) {
            (Some(n), _) => mine.iter().position(|d| number(d) == n),
            // merged earlier by a release that left the schedules behind: a number alone says nothing
            (None, Some(x)) if p.peer.is_some() && id != 0 => {
                let same = |d: &J| name(d) == name(&base[x]) && [0, id].contains(&number(d));
                let at = mine.iter().position(same);
                b = b.filter(|_| at.is_some());
                at
            }
            (None, Some(x)) => find(&mine, number(&base[x]), name(&base[x])),
            // the copy may have been this very project
            (None, None) if no_base(p) => mine.iter().position(|d| name(d) == name(t)),
            (None, None) => None,
        };
        let replaced = matches!((m, b), (Some(m), Some(b)) if !same_origin(&base[b], &mine[m]));
        m = m.filter(|m| !replaced && met.insert(*m));
        let to = match (known.filter(|_| !replaced), m) {
            (Some(n), _) => n,
            (None, _) if id == 0 => m.map_or(0, |m| number(&mine[m])),
            (None, Some(m)) if number(&mine[m]) != 0 => number(&mine[m]),
            (None, None) if !here.contains(&id) && !given.contains(&id) => id,
            _ => {
                next += 1;
                next - 1
            }
        };
        if id != 0 && numbered.insert(id) && before.get(&id) != Some(&to) {
            given.insert(to);
            db.execute("INSERT OR REPLACE INTO temp.mg_map(tbl,their,mine) VALUES (?1,?2,?3)", params![NUMBERS, id, to])?;
        }
        pairs.push(Pair { their: i, base: b, mine: m, number: to, replaced });
    }
    Ok(Schedules { mine, base, their, pairs, before, unreadable: false })
}

/// `p:<id>` inside a column key or a formula, with the id the project parameter has here.
fn params_in(text: &str, map: &mut dyn FnMut(&str, i64) -> Result<i64, Error>) -> Result<String, Error> {
    let (mut out, mut rest) = (String::new(), text);
    while let Some(i) = rest.find("p:") {
        let before = rest[..i].chars().next_back().or_else(|| out.chars().next_back());
        let word = before.is_some_and(|c| c.is_alphanumeric() || c == '_');
        let end = i + 2 + rest[i + 2..].bytes().take_while(u8::is_ascii_digit).count();
        out.push_str(&rest[..i + 2]);
        match rest[i + 2..end].parse::<i64>() {
            Ok(id) if !word => out.push_str(&map("pparam", id)?.to_string()),
            _ => out.push_str(&rest[i + 2..end]),
        }
        rest = &rest[end..];
    }
    Ok(out + rest)
}

fn keys_in(v: &mut J, under: &str, map: &mut dyn FnMut(&str, i64) -> Result<i64, Error>) -> Result<(), Error> {
    match v {
        J::String(s) => *s = params_in(s, map)?,
        J::Array(a) => {
            for x in a {
                match x {
                    // the second text of a filter is what the user typed
                    J::Array(f) if under == "filters" => {
                        if let Some(k) = f.first_mut() {
                            keys_in(k, "", map)?;
                        }
                    }
                    x => keys_in(x, under, map)?,
                }
            }
        }
        J::Object(o) => {
            for (k, x) in o.iter_mut().filter(|(k, _)| *k != "name") {
                keys_in(x, k, map)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// A schedule of the other file with the parameters and levels of this one, without its number.
fn local(d: &J, map: &mut dyn FnMut(&str, i64) -> Result<i64, Error>) -> Result<J, Error> {
    let mut d = bare(d);
    if let Some(levels) = d.get_mut("levels").and_then(J::as_array_mut) {
        for l in levels {
            if let Some(id) = l.as_i64() {
                *l = json!(map("level", id)?);
            }
        }
    }
    keys_in(&mut d, "", map)?;
    Ok(d)
}

fn bare(d: &J) -> J {
    let mut d = d.clone();
    if let Some(o) = d.as_object_mut() {
        o.remove("id");
    }
    d
}

/// Key of a schedule placed on a sheet: `sched:<number>` and the levels after `~` (`walls~1+3`).
pub(crate) fn placed_key(key: &str, map: &mut dyn FnMut(&str, i64) -> Result<i64, Error>) -> Result<String, Error> {
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let mut out = String::new();
    let mut rest = key;
    if let Some(n) = key.strip_prefix(PLACED) {
        let end = digits(n);
        out.push_str(PLACED);
        rest = n;
        if let Ok(id) = n[..end].parse::<i64>() {
            out.push_str(&map(NUMBERS, id)?.to_string());
            rest = &n[end..];
        }
    }
    let Some(at) = rest.find('~') else { return Ok(out + rest) };
    out.push_str(&rest[..=at]);
    rest = &rest[at + 1..];
    loop {
        let end = digits(rest);
        let Ok(id) = rest[..end].parse::<i64>() else { break };
        out.push_str(&map("level", id)?.to_string());
        rest = &rest[end..];
        if !rest.starts_with('+') || digits(&rest[1..]) == 0 {
            break;
        }
        out.push('+');
        rest = &rest[1..];
    }
    Ok(out + rest)
}

fn placed_number(key: &str) -> Option<i64> {
    let n = key.strip_prefix(PLACED)?;
    n[..n.bytes().take_while(u8::is_ascii_digit).count()].parse().ok()
}

/// Numbers of schedules on the sheets `sql` finds.
fn on_sheets(db: &Connection, schema: &str, rows: &str) -> Result<BTreeSet<i64>, Error> {
    let sql = format!("SELECT EXISTS(SELECT 1 FROM {schema}.sqlite_master WHERE type='table' AND name='sheet_schedule')");
    if !db.query_row(&sql, [], |r| r.get::<_, bool>(0))? {
        return Ok(BTreeSet::new());
    }
    let keys: Vec<String> = db
        .prepare(&format!("SELECT schedule FROM {schema}.sheet_schedule WHERE {rows}"))?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(keys.iter().filter_map(|k| placed_number(k)).collect())
}

/// `base`, else `base 2`, `base 3`, ...: a name no other schedule of `list` has.
fn free_name(list: &[J], base: &str) -> String {
    let taken = |n: &str| list.iter().any(|d| name(d) == n);
    let mut n = base.to_string();
    let mut k = 2;
    while taken(&n) {
        n = format!("{base} {k}");
        k += 1;
    }
    n
}

fn schedules(db: &Connection, s: &Schedules, st: &mut Statement, out: &mut Settings) -> Result<(), Error> {
    if s.unreadable {
        let (m, b, t) = (stored(db, "main")?, stored(db, "base")?, stored(db, "their")?);
        out.left += usize::from(t != b && t != m);
        return Ok(());
    }
    let map = &mut |tbl: &str, id: i64| lookup(st, tbl, id);
    let came = on_sheets(db, "their", "id IN (SELECT their FROM temp.mg_add WHERE tbl='sheet_schedule')")?;
    let kept = on_sheets(db, "main", "id NOT IN (SELECT mine FROM temp.mg_ch WHERE tbl='sheet_schedule' AND act=2)")?;
    // a place in the list here stays until the end, so the pairs keep pointing at their schedules
    let mut list: Vec<Option<J>> = s.mine.iter().cloned().map(Some).collect();
    let mut added: Vec<(J, i64)> = vec![];
    let mut renamed: Vec<usize> = vec![];
    for x in &s.pairs {
        let t = local(&s.their[x.their], map)?;
        let b = x.base.map(|b| local(&s.base[b], map)).transpose()?;
        let Some(i) = x.mine else {
            // deleted here: it comes back only with a sheet that shows it, or changed where another
            // schedule has its number here (it may be this one, renamed and rebuilt)
            let back = came.contains(&number(&s.their[x.their])) || x.replaced && b.as_ref() != Some(&t);
            if b.is_some() && !back {
                out.left += usize::from(b != Some(t));
                continue;
            }
            added.push((t, x.number));
            out.taken += 1;
            continue;
        };
        let m = bare(&s.mine[i]);
        let (mut took, mut both) = (false, false);
        match &b {
            None => both = m != t,
            Some(b) => {
                let fields: BTreeSet<&String> =
                    [&m, b, &t].into_iter().filter_map(J::as_object).flat_map(|o| o.keys()).collect();
                for f in fields {
                    let (mv, bv, tv) = (m.get(f), b.get(f), t.get(f));
                    if tv == bv || tv == mv {
                        continue;
                    }
                    if mv != bv {
                        both = true;
                        continue;
                    }
                    if let Some(o) = list[i].as_mut().and_then(J::as_object_mut) {
                        match tv {
                            Some(v) => o.insert(f.clone(), v.clone()),
                            None => o.remove(f),
                        };
                    }
                    if f == "name" {
                        renamed.push(i);
                    }
                    took = true;
                }
            }
        }
        if x.number != number(&s.mine[i]) {
            if let Some(o) = list[i].as_mut().and_then(J::as_object_mut) {
                o.insert("id".into(), json!(x.number));
            }
        }
        out.taken += usize::from(took);
        out.left += usize::from(both);
    }
    let known: BTreeSet<usize> = s.pairs.iter().filter_map(|x| x.base).collect();
    let used: BTreeSet<usize> = s.pairs.iter().filter_map(|x| x.mine).collect();
    for (_, b) in s.base.iter().enumerate().filter(|(i, _)| !known.contains(i)) {
        let id = s.before.get(&number(b)).copied().unwrap_or(number(b));
        let same = |d: &J| if id == 0 { number(d) == 0 && name(d) == name(b) } else { number(d) == id };
        let Some(i) = s.mine.iter().position(same).filter(|i| !used.contains(i)) else { continue };
        // the colleague deleted it; it goes when nothing changed here and no sheet here shows it
        if bare(&s.mine[i]) == local(b, map)? && !kept.contains(&number(&s.mine[i])) {
            list[i] = None;
            out.taken += 1;
        } else if name(&s.mine[i]) == name(b) {
            out.left += 1;
        }
    }
    for i in renamed {
        let Some(mut d) = list[i].take() else { continue };
        let others: Vec<J> = list.iter().flatten().cloned().collect();
        d["name"] = json!(free_name(&others, name(&d)));
        list[i] = Some(d);
    }
    let mut list: Vec<J> = list.into_iter().flatten().collect();
    for (mut d, id) in added {
        d["name"] = json!(free_name(&list, name(&d)));
        if id != 0 {
            d["id"] = json!(id);
        }
        list.push(d);
    }
    if list != s.mine {
        let text = json!({ "v": 1, "schedules": list }).to_string();
        out.write.push((SCHEDULE_DEFS_KEY.into(), Some(Value::Text(text))));
    }
    Ok(())
}

fn classes(db: &Connection, p: &Prepared, out: &mut Settings) -> Result<(), Error> {
    let read = |schema: &str| -> Result<BTreeMap<String, Value>, Error> {
        let sql = format!("SELECT key, value FROM {schema}.meta WHERE key LIKE 'ifc_class:%'");
        let mut st = db.prepare(&sql)?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        Ok(v)
    };
    let (mine, their) = (read("main")?, read("their")?);
    let base = if no_base(p) { BTreeMap::new() } else { read("base")? };
    for k in base.keys().chain(their.keys()).collect::<BTreeSet<_>>() {
        let (m, b, t) = (mine.get(k), base.get(k), their.get(k));
        if t == b || t == m {
            continue;
        }
        if m == b {
            out.write.push((k.clone(), t.cloned()));
            out.taken += 1;
        } else {
            out.left += 1;
        }
    }
    Ok(())
}

fn has_table(db: &Connection, schema: &str, table: &str) -> Result<bool, Error> {
    let sql = format!("SELECT EXISTS(SELECT 1 FROM {schema}.sqlite_master WHERE type='table' AND name=?1)");
    Ok(db.query_row(&sql, [table], |r| r.get(0))?)
}

fn has_row(db: &Connection, schema: &str, table: &str, id: i64) -> Result<bool, Error> {
    let sql = format!("SELECT EXISTS(SELECT 1 FROM {schema}.{table} WHERE id=?1)");
    Ok(has_table(db, schema, table)? && db.query_row(&sql, [id], |r| r.get::<_, bool>(0))?)
}

fn looks(db: &Connection, schema: &str) -> Result<BTreeMap<ViewLook, Value>, Error> {
    let mut out = BTreeMap::new();
    if has_table(db, schema, "drawq_style")? {
        let mut st = db.prepare(&format!("SELECT key, spec FROM {schema}.drawq_style WHERE key LIKE 'crop:%'"))?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))?;
        for row in rows {
            let (key, v) = row?;
            let mut part = key.split(':').skip(1);
            let (kind, id) = (part.next().unwrap_or_default(), part.next().and_then(|x| x.parse().ok()));
            if let (Some(t), Some(id)) = (VIEWS.iter().find(|t| !t.1.is_empty() && t.1 == kind), id) {
                out.insert((t.0, id, true), v);
            }
        }
    }
    if has_table(db, schema, "anno_view_scale")? {
        let mut st = db.prepare(&format!("SELECT view_kind, view_id, scale FROM {schema}.anno_view_scale"))?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?)))?;
        for row in rows {
            let (kind, id, v) = row?;
            if let Some(t) = VIEWS.iter().find(|t| t.2 == kind) {
                out.insert((t.0, id, false), v);
            }
        }
    }
    Ok(out)
}

fn views(db: &Connection, p: &Prepared, st: &mut Statement, out: &mut Settings) -> Result<(), Error> {
    let (mine, their) = (looks(db, "main")?, looks(db, "their")?);
    let base = if no_base(p) { BTreeMap::new() } else { looks(db, "base")? };
    for k in base.keys().chain(their.keys()).collect::<BTreeSet<_>>() {
        let (table, id, crop) = *k;
        // a view deleted there takes its look along by itself
        if !has_row(db, "their", table, id)? {
            continue;
        }
        let here = (table, lookup(st, table, id)?, crop);
        let (m, b, t) = (mine.get(&here), base.get(k), their.get(k));
        if t == b || t == m {
            continue;
        }
        let comes = has_row(db, "main", table, here.1)?
            || db.query_row(
                "SELECT EXISTS(SELECT 1 FROM temp.mg_add WHERE tbl=?1 AND their=?2)",
                params![table, id],
                |r| r.get(0),
            )?;
        // a view deleted here may still be restored by a choice: `write` looks again
        if comes && m != b {
            out.left += 1;
        } else {
            out.views += usize::from(comes);
            out.looks.push((here, t.cloned()));
        }
    }
    Ok(())
}

/// Schemes the colleague added. One with areas is listed by them, so only an empty one is counted.
fn schemes(db: &Connection, p: &Prepared, out: &mut Settings) -> Result<(), Error> {
    let read = |schema: &str| -> Result<Vec<String>, Error> {
        let sql = format!(
            "SELECT key FROM {schema}.prop WHERE kind=?1 AND ref=0 AND typeof(value)='integer' ORDER BY value, key"
        );
        let mut st = db.prepare(&sql)?;
        let v = st.query_map([SCHEME], |r| r.get(0))?.collect::<Result<_, _>>()?;
        Ok(v)
    };
    let plain = |s: &String| s.trim().to_lowercase();
    let mut known: BTreeSet<String> = read("main")?.iter().map(plain).collect();
    if !no_base(p) {
        known.extend(read("base")?.iter().map(plain));
    }
    for name in read("their")? {
        if !known.insert(plain(&name)) {
            continue;
        }
        let drawn: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM their.prop WHERE kind='level' AND key=?1)",
            [format!("{AREAS}{name}")],
            |r| r.get(0),
        )?;
        out.views += usize::from(!drawn);
        out.schemes.push(name);
    }
    Ok(())
}

/// Writes the crop or the annotation scale of a view that is here.
fn put_look(db: &Connection, snaps: &mut Snapshots, (table, id, crop): ViewLook, v: Option<&Value>) -> Result<(), Error> {
    let Some(kind) = VIEWS.iter().find(|t| t.0 == table) else { return Ok(()) };
    if !has_row(db, "main", table, id)? {
        return Ok(());
    }
    if crop {
        let v: Option<J> = match v {
            Some(Value::Text(s)) => Some(serde_json::from_str(s)?),
            _ => None,
        };
        snaps.push(crate::drawq::store(db, &format!("crop:{}:{id}", kind.1), v.as_ref())?);
        return Ok(());
    }
    let key = || vec![Value::Text(kind.2.into()), Value::Integer(id)];
    let was: Option<Value> = db
        .query_row("SELECT scale FROM main.anno_view_scale WHERE view_kind=?1 AND view_id=?2", params![kind.2, id], |r| r.get(0))
        .optional()?;
    const PUT: &str = "INSERT OR REPLACE INTO anno_view_scale(view_kind,view_id,scale) VALUES (?1,?2,?3)";
    const DROP: &str = "DELETE FROM anno_view_scale WHERE view_kind=?1 AND view_id=?2";
    snaps.push(match was {
        Some(s) => Inv::default().sql(PUT, key().into_iter().chain([s]).collect()),
        None => Inv::default().sql(DROP, key()),
    });
    match v {
        Some(v) => db.execute(PUT, params![kind.2, id, v])?,
        None => db.execute(DROP, params![kind.2, id])?,
    };
    Ok(())
}

/// Decides every setting; runs after the rows are compared, writes nothing.
pub(crate) fn compare(db: &Connection, p: &Prepared, s: &Schedules) -> Result<Settings, Error> {
    let mut out = Settings::default();
    let st = &mut map_lookup(db)?;
    schedules(db, s, st, &mut out)?;
    views(db, p, st, &mut out)?;
    schemes(db, p, &mut out)?;
    classes(db, p, &mut out)?;
    Ok(out)
}

pub(crate) fn write(db: &Connection, snaps: &mut Snapshots, s: &Settings) -> Result<(), Error> {
    for (look, v) in &s.looks {
        put_look(db, snaps, *look, v.as_ref())?;
    }
    for name in &s.schemes {
        if like(db, name)?.is_none() {
            register(db, name)?;
        }
    }
    for (key, value) in &s.write {
        let was = db.query_row("SELECT value FROM main.meta WHERE key=?1", [key], |r| r.get(0)).optional()?;
        snaps.meta(key, was);
        match value {
            Some(v) => db.execute(
                "INSERT INTO main.meta(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![key, v],
            )?,
            None => db.execute("DELETE FROM main.meta WHERE key=?1", [key])?,
        };
    }
    Ok(())
}
