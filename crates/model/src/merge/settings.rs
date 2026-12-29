// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Project settings a merge takes over from `meta`: the schedules of the project and the IFC class
//! of a component category, the look of a view (crops, scale, line overrides, section jogs), the
//! pens, line patterns and hatches of the project, area schemes without areas.
//! What only the colleague changed arrives; what both sides changed stays as it is here and is
//! counted. Schedules are compared field by field, like elements.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Statement};
use serde_json::{json, Value as J};

use super::analyze::{lookup, map_lookup};
use super::left::add;
use super::{issues, Prepared};
use crate::area_scheme::{like, register, AREAS, SCHEME};
use crate::drawq::PenTable;
use crate::materials::LIB_HATCH_PREFIX;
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
    /// Pens, patterns, hatches and the overrides of the 3D view, by their key.
    libs: Vec<(&'static str, Option<J>)>,
    issues: Vec<issues::Take>,
    /// Entries by kind an apply takes over, and those that differ but stay as they are here.
    pub more: Vec<(&'static str, usize)>,
    pub kept: Vec<(&'static str, usize)>,
}

/// Table and id of a view, and the prefix of its key in `drawq_style`; empty: its annotation scale.
type ViewLook = (&'static str, i64, &'static str);

/// What `drawq_style` keeps per view: crop, annotation crop, overrides by category, section jogs.
const LOOKS: [&str; 4] = ["crop", "acrop", OVERRIDES, STEPS];
const OVERRIDES: &str = "ov";
const STEPS: &str = "steps";
const OVERRIDES_3D: &str = "ov:3d:0";
/// Named entries of the project in `drawq_style`.
const LIBS: [&str; 3] = ["pens", "patterns", "hatches"];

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
pub(super) fn no_base(p: &Prepared) -> bool {
    p.by_key && p.peer.is_none()
}

fn stored(db: &Connection, schema: &str) -> Result<Option<String>, Error> {
    crate::schedule_defs::read(db, schema)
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
        let more = crate::schedule_defs::more_of(&text).map(Value::Text);
        out.write.push((crate::schedule_defs::MORE_KEY.into(), more));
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

pub(super) fn has_table(db: &Connection, schema: &str, table: &str) -> Result<bool, Error> {
    let sql = format!("SELECT EXISTS(SELECT 1 FROM {schema}.sqlite_master WHERE type='table' AND name=?1)");
    Ok(db.query_row(&sql, [table], |r| r.get(0))?)
}

pub(super) fn has_row(db: &Connection, schema: &str, table: &str, id: i64) -> Result<bool, Error> {
    let sql = format!("SELECT EXISTS(SELECT 1 FROM {schema}.{table} WHERE id=?1)");
    Ok(has_table(db, schema, table)? && db.query_row(&sql, [id], |r| r.get::<_, bool>(0))?)
}

/// The kind of a view in the key of a look: jogs are named by the section, the rest by the table.
fn view_word(view: &(&str, &'static str, &'static str), look: &str) -> &'static str {
    match (look, view.2) {
        (STEPS, "section") => "section",
        (STEPS, _) => "",
        _ => view.1,
    }
}

fn looks(db: &Connection, schema: &str) -> Result<BTreeMap<ViewLook, Value>, Error> {
    let mut out = BTreeMap::new();
    if has_table(db, schema, "drawq_style")? {
        let mut st = db.prepare(&format!("SELECT key, spec FROM {schema}.drawq_style"))?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))?;
        for row in rows {
            let (key, v) = row?;
            let part: Vec<&str> = key.split(':').collect();
            let [look, kind, id] = part[..] else { continue };
            let (Some(look), Ok(id)) = (LOOKS.iter().find(|l| **l == look), id.parse()) else { continue };
            if let Some(t) = VIEWS.iter().find(|t| view_word(t, look) == kind && !kind.is_empty()) {
                out.insert((t.0, id, *look), v);
            }
        }
    }
    if has_table(db, schema, "anno_view_scale")? {
        let mut st = db.prepare(&format!("SELECT view_kind, view_id, scale FROM {schema}.anno_view_scale"))?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?)))?;
        for row in rows {
            let (kind, id, v) = row?;
            if let Some(t) = VIEWS.iter().find(|t| t.2 == kind) {
                out.insert((t.0, id, ""), v);
            }
        }
    }
    Ok(out)
}

type Parts = BTreeMap<String, J>;

fn json_of(v: Option<&Value>) -> Result<Option<J>, ()> {
    match v {
        None => Ok(None),
        Some(Value::Text(s)) => serde_json::from_str(s).map(Some).map_err(|_| ()),
        Some(_) => Err(()),
    }
}

/// Overrides by category, or entries by name; none when they cannot be told apart.
fn parts(key: &str, v: Option<&Value>) -> Option<Parts> {
    match (json_of(v).ok()?, key) {
        (Some(J::Object(o)), OVERRIDES | OVERRIDES_3D) => Some(o.into_iter().collect()),
        (Some(J::Array(a)), k) if LIBS.contains(&k) => {
            a.into_iter().map(|x| Some((x["name"].as_str()?.to_string(), x))).collect()
        }
        // without a table of its own a project draws with the built-in pens
        (None, "pens") => parts(key, Some(&Value::Text(PenTable::default().to_json().to_string()))),
        (None, _) => Some(Parts::new()),
        _ => None,
    }
}

/// `m` with the parts only the colleague changed, how many those are and how many both changed.
/// What is there as `then`, when they took it from here, is no change of theirs.
fn by_part(mut m: Parts, b: &Parts, t: &Parts, then: &Parts) -> (Parts, usize, usize) {
    let (mut taken, mut kept) = (0, 0);
    for k in b.keys().chain(t.keys()).collect::<BTreeSet<_>>() {
        let (bv, tv) = (b.get(k), t.get(k));
        if tv == bv || tv == m.get(k) || (tv.is_some() && tv == then.get(k)) {
            continue;
        }
        if m.get(k) != bv {
            kept += 1;
            continue;
        }
        taken += 1;
        match tv {
            Some(v) => m.insert(k.clone(), v.clone()),
            None => m.remove(k),
        };
    }
    (m, taken, kept)
}

fn views(
    db: &Connection,
    p: &Prepared,
    st: &mut Statement,
    then: Option<&Connection>,
    out: &mut Settings,
) -> Result<(), Error> {
    let (mine, their) = (looks(db, "main")?, looks(db, "their")?);
    let base = if no_base(p) { BTreeMap::new() } else { looks(db, "base")? };
    let sent = then.map_or(Ok(BTreeMap::new()), |c| looks(c, "main"))?;
    for k in base.keys().chain(their.keys()).collect::<BTreeSet<_>>() {
        let (table, id, look) = *k;
        // a view deleted there takes its look along by itself
        if !has_row(db, "their", table, id)? {
            continue;
        }
        let here = (table, lookup(st, table, id)?, look);
        let (m, b, t) = (mine.get(&here), base.get(k), their.get(k));
        if t == b || t == m || (t.is_some() && t == sent.get(&here)) {
            continue;
        }
        if !look.is_empty() && json_of(t).is_err() {
            out.left += 1;
            continue;
        }
        let comes = has_row(db, "main", table, here.1)?
            || db.query_row(
                "SELECT EXISTS(SELECT 1 FROM temp.mg_add WHERE tbl=?1 AND their=?2)",
                params![table, id],
                |r| r.get(0),
            )?;
        // a view deleted here may still be restored by a choice: `write` looks again
        if !comes || m == b {
            out.views += usize::from(comes);
            out.looks.push((here, t.cloned()));
            continue;
        }
        let all = (parts(look, m), parts(look, b), parts(look, t), parts(look, sent.get(&here)));
        let (OVERRIDES, (Some(m), Some(b), Some(t), Some(r))) = (look, all) else {
            out.left += 1;
            continue;
        };
        let (now, taken, kept) = by_part(m, &b, &t, &r);
        out.left += usize::from(kept > 0);
        if taken > 0 {
            out.views += 1;
            out.looks.push((here, whole(now).map(|j| Value::Text(j.to_string()))));
        }
    }
    Ok(())
}

fn whole(o: Parts) -> Option<J> {
    (!o.is_empty()).then(|| J::Object(o.into_iter().collect()))
}

fn spec(db: &Connection, schema: &str, key: &str) -> Result<Option<Value>, Error> {
    if !has_table(db, schema, "drawq_style")? {
        return Ok(None);
    }
    let sql = format!("SELECT spec FROM {schema}.drawq_style WHERE key=?1");
    Ok(db.query_row(&sql, [key], |r| r.get(0)).optional()?)
}

/// Names of the pens (or line patterns) the overrides of one view draw with.
fn drawn_with(v: Option<&Value>, what: &str, names: &mut BTreeSet<String>) {
    for style in parts(OVERRIDES, v).unwrap_or_default().values() {
        let lines = ["cut", "projection"].iter().filter_map(|b| style[*b][what].as_str());
        names.extend(lines.map(str::to_string));
    }
}

/// Entries of a library in use here after this merge, and those what arrives draws with.
fn in_use(db: &Connection, p: &Prepared, lib: &str, out: &Settings) -> Result<[BTreeSet<String>; 2], Error> {
    let (mut here, mut comes) = (BTreeSet::new(), BTreeSet::new());
    if lib == "hatches" {
        let read = |sql: &str, to: &mut BTreeSet<String>| -> Result<(), Error> {
            let mut st = db.prepare(sql)?;
            for h in st.query_map([], |r| r.get::<_, String>(0))? {
                to.extend(h?.strip_prefix(LIB_HATCH_PREFIX).map(str::to_string));
            }
            Ok(())
        };
        read("SELECT hatch FROM main.material", &mut here)?;
        let known = if no_base(p) { "" } else { " EXCEPT SELECT id, hatch FROM base.material" };
        read(&format!("SELECT hatch FROM (SELECT id, hatch FROM their.material{known})"), &mut comes)?;
        return Ok([here, comes]);
    }
    let what = if lib == "pens" { "pen" } else { "pattern" };
    for (k, v) in looks(db, "main")?.iter().filter(|(k, _)| k.2 == OVERRIDES) {
        if !out.looks.iter().any(|l| l.0 == *k) {
            drawn_with(Some(v), what, &mut here);
        }
    }
    for (_, v) in out.looks.iter().filter(|l| l.0 .2 == OVERRIDES) {
        drawn_with(v.as_ref(), what, &mut comes);
    }
    match out.libs.iter().find(|l| l.0 == OVERRIDES_3D) {
        Some((_, v)) => drawn_with(v.as_ref().map(|j| Value::Text(j.to_string())).as_ref(), what, &mut comes),
        None => drawn_with(spec(db, "main", OVERRIDES_3D)?.as_ref(), what, &mut here),
    }
    here.extend(comes.iter().cloned());
    Ok([here, comes])
}

/// Overrides of the 3D view by category; pens, line patterns and hatches by name.
fn libs(db: &Connection, p: &Prepared, then: Option<&Connection>, out: &mut Settings) -> Result<(), Error> {
    for key in [OVERRIDES_3D].into_iter().chain(LIBS) {
        let (mine, their) = (spec(db, "main", key)?, spec(db, "their", key)?);
        let base = if no_base(p) { None } else { spec(db, "base", key)? };
        if their == mine || their == base {
            continue;
        }
        let sent = match then {
            Some(c) => parts(key, spec(c, "main", key)?.as_ref()).unwrap_or_default(),
            None => Parts::new(),
        };
        let all = (parts(key, mine.as_ref()), parts(key, base.as_ref()), parts(key, their.as_ref()));
        let (Some(m), Some(b), Some(t)) = all else {
            match key {
                OVERRIDES_3D => out.left += 1,
                lib => add(&mut out.kept, lib, 1),
            }
            continue;
        };
        let (mut now, mut taken, mut kept) = by_part(m.clone(), &b, &t, &sent);
        if key == OVERRIDES_3D {
            out.views += usize::from(taken > 0);
            out.left += usize::from(kept > 0);
            if taken > 0 {
                out.libs.push((key, whole(now)));
            }
            continue;
        }
        let [used, wanted] = in_use(db, p, key, out)?;
        // deleted there and still in use here: it stays
        for (name, v) in m.iter().filter(|(n, _)| used.contains(*n)) {
            if !now.contains_key(name) {
                now.insert(name.clone(), v.clone());
                taken -= 1;
                kept += 1;
            }
        }
        // deleted here, but what arrives draws with it
        for (name, v) in t.iter().filter(|(n, _)| wanted.contains(*n)) {
            if !now.contains_key(name) {
                now.insert(name.clone(), v.clone());
                taken += 1;
            }
        }
        add(&mut out.kept, key, kept);
        if taken == 0 || (key == "pens" && now.is_empty()) {
            add(&mut out.kept, key, taken);
            continue;
        }
        add(&mut out.more, key, taken);
        // the order of the list here, then what is new
        let first = order(key, mine.as_ref()).into_iter().chain(order(key, their.as_ref()));
        let list: Vec<J> = first.filter_map(|n| now.remove(&n)).collect();
        out.libs.push((key, (!list.is_empty()).then_some(J::Array(list))));
    }
    Ok(())
}

fn order(key: &str, v: Option<&Value>) -> Vec<String> {
    let list = match json_of(v) {
        Ok(None) if key == "pens" => PenTable::default().to_json(),
        Ok(Some(j)) => j,
        _ => J::Null,
    };
    list.as_array().into_iter().flatten().filter_map(|x| x["name"].as_str().map(str::to_string)).collect()
}

/// Schemes the colleague added. One with areas is listed by them, so only an empty one is counted.
fn schemes(db: &Connection, p: &Prepared, then: Option<&Connection>, out: &mut Settings) -> Result<(), Error> {
    let read = |db: &Connection, schema: &str| -> Result<Vec<String>, Error> {
        let sql = format!(
            "SELECT key FROM {schema}.prop WHERE kind=?1 AND ref=0 AND typeof(value)='integer' ORDER BY value, key"
        );
        let mut st = db.prepare(&sql)?;
        let v = st.query_map([SCHEME], |r| r.get(0))?.collect::<Result<_, _>>()?;
        Ok(v)
    };
    let plain = |s: &String| s.trim().to_lowercase();
    let mut known: BTreeSet<String> = read(db, "main")?.iter().map(plain).collect();
    if !no_base(p) {
        known.extend(read(db, "base")?.iter().map(plain));
    }
    let sent = then.map_or(Ok(vec![]), |c| read(c, "main"))?;
    for name in read(db, "their")? {
        if !known.insert(plain(&name)) {
            continue;
        }
        let drawn: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM their.prop WHERE kind='level' AND key=?1)",
            [format!("{AREAS}{name}")],
            |r| r.get(0),
        )?;
        // taken over from here and deleted here since
        if !drawn && sent.contains(&name) {
            continue;
        }
        out.views += usize::from(!drawn);
        out.schemes.push(name);
    }
    Ok(())
}

/// Writes a look or the annotation scale of a view that is here.
fn put_look(db: &Connection, snaps: &mut Snapshots, (table, id, look): ViewLook, v: Option<&Value>) -> Result<(), Error> {
    let Some(kind) = VIEWS.iter().find(|t| t.0 == table) else { return Ok(()) };
    if !has_row(db, "main", table, id)? {
        return Ok(());
    }
    if !look.is_empty() {
        let v: Option<J> = match v {
            Some(Value::Text(s)) => Some(serde_json::from_str(s)?),
            _ => None,
        };
        snaps.push(crate::drawq::store(db, &format!("{look}:{}:{id}", view_word(kind, look)), v.as_ref())?);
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

/// Tables [`then`] rebuilds.
const REBUILT: [&str; 6] = ["drawq_style", "anno_view_scale", "prop", "issue", "issue_elem", "merge_peer"];

/// What this file held when the colleague last merged it, from its undo log: looks, area schemes
/// and issues. None when they never did, when a later merge of their file knows better, or when
/// the log cannot be read apart.
fn then(db: &Connection, p: &Prepared) -> Result<Option<Connection>, Error> {
    let mut seq: Option<i64> = None;
    for id in &p.reverse {
        let at = db.query_row("SELECT their_seq FROM their.merge_peer WHERE id=?1", [id], |r| r.get(0)).optional()?;
        seq = seq.max(at);
    }
    let Some(seq) = seq else { return Ok(None) };
    let old = Connection::open_in_memory()?;
    old.execute_batch("PRAGMA foreign_keys=OFF")?;
    for t in REBUILT {
        let sql: Option<String> = db
            .query_row("SELECT sql FROM main.sqlite_master WHERE type='table' AND name=?1", [t], |r| r.get(0))
            .optional()?;
        let Some(sql) = sql else { continue };
        old.execute_batch(&sql)?;
        let only = if t == "prop" { format!(" WHERE kind='{SCHEME}'") } else { String::new() };
        let mut st = db.prepare(&format!("SELECT rowid AS rowid_, * FROM main.{t}{only}"))?;
        let mut cols: Vec<String> = st.column_names().iter().map(|c| c.to_string()).collect();
        cols[0] = "rowid".into();
        let marks = vec!["?"; cols.len()].join(",");
        let mut put = old.prepare(&format!("INSERT INTO {t}({}) VALUES ({marks})", cols.join(",")))?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let row = (0..cols.len()).map(|i| r.get::<_, Value>(i)).collect::<Result<Vec<_>, _>>()?;
            put.execute(params_from_iter(row))?;
        }
    }
    let mut st = db.prepare("SELECT inv FROM main.op WHERE seq>?1 ORDER BY seq DESC")?;
    let mut rows = st.query([seq])?;
    while let Some(r) = rows.next()? {
        let inv: String = r.get(0)?;
        if REBUILT.iter().any(|t| inv.contains(t)) && !crate::ops::replay_some(&old, &inv, &REBUILT)? {
            return Ok(None);
        }
    }
    if let Some(peer) = p.peer {
        let at = |c: &Connection| -> Result<Option<(i64, i64)>, Error> {
            let sql = "SELECT their_seq, their_hash FROM main.merge_peer WHERE id=?1";
            Ok(c.query_row(sql, [peer], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
        };
        if at(&old)? != at(db)? {
            return Ok(None);
        }
    }
    Ok(Some(old))
}

/// Decides every setting; runs after the rows are compared, writes nothing.
pub(crate) fn compare(db: &Connection, p: &Prepared, s: &Schedules) -> Result<Settings, Error> {
    let mut out = Settings::default();
    let st = &mut map_lookup(db)?;
    schedules(db, s, st, &mut out)?;
    let then = then(db, p)?;
    views(db, p, st, then.as_ref(), &mut out)?;
    libs(db, p, then.as_ref(), &mut out)?;
    schemes(db, p, then.as_ref(), &mut out)?;
    classes(db, p, &mut out)?;
    let (takes, left) = issues::compare(db, p, st, then.as_ref())?;
    add(&mut out.more, "issues", takes.len());
    add(&mut out.kept, "issues", left);
    out.issues = takes;
    Ok(out)
}

pub(crate) fn write(db: &Connection, snaps: &mut Snapshots, s: &Settings) -> Result<(), Error> {
    for (look, v) in &s.looks {
        put_look(db, snaps, *look, v.as_ref())?;
    }
    for (key, v) in &s.libs {
        snaps.push(crate::drawq::store(db, key, v.as_ref())?);
    }
    issues::write(db, snaps, &s.issues)?;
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
