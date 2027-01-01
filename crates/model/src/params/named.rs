// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Named values: one project value (a storey height, a grid spacing, a window width) that sets
//! every element it drives. Kept in `meta`, so a build that does not know them leaves them alone.
//! The sizes are written to the elements when the value changes; lengths are in metres.

use std::cell::RefCell;
use std::collections::BTreeMap;

use ddc_geom::component::expr::{self, q, Code, Cx, Fail, Q};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::ext::{key, parse, pieces, Piece};
use crate::ops::Inv;
use crate::{Error, GridSpec, Model, OpeningSpec};

const KEY: &str = "named_value:";
const EPS: f64 = 1e-9;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NamedKind {
    #[default]
    Length,
    Number,
}

/// A size of an element that follows a named value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Drives {
    /// Height from this level to the next one up; the levels above keep their own heights.
    Storey { level: i64 },
    /// Distance from grid `from` to the parallel grid `to`; the grids beyond `to` move with it.
    Spacing { from: i64, to: i64 },
    /// The middle of the opening stays where it is.
    Width { opening: i64 },
    Height { opening: i64 },
    Sill { opening: i64 },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NamedSpec {
    pub name: String,
    pub kind: NamedKind,
    /// The typed value; not read while there is a formula.
    pub value: f64,
    /// Reads other named values: `Storey - 0.3m`.
    pub formula: Option<String>,
    pub drives: Vec<Drives>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    pub id: i64,
    pub spec: NamedSpec,
    /// The typed value or the result of the formula.
    pub value: f64,
}

type All = BTreeMap<i64, NamedSpec>;

fn bad<T>(m: impl Into<String>) -> Result<T, Error> {
    Err(Error::Invalid(m.into()))
}

fn dim(k: NamedKind) -> expr::Dim {
    match k {
        NamedKind::Length => expr::LENGTH,
        NamedKind::Number => expr::NUMBER,
    }
}

/// Values already computed: a chain that reads each link twice would double its work per step.
type Memo = RefCell<BTreeMap<i64, f64>>;

fn eval(all: &All, id: i64, path: &mut Vec<i64>, memo: &Memo) -> Result<f64, Error> {
    let s = &all[&id];
    let Some(src) = &s.formula else { return Ok(s.value) };
    if let Some(&v) = memo.borrow().get(&id) {
        return Ok(v);
    }
    if path.contains(&id) {
        return bad(format!("the formula of '{}' goes in a circle", s.name));
    }
    path.push(id);
    let e = parse(src).map_err(|e| Error::Invalid(format!("formula of '{}': {e}", s.name)))?;
    let hit = RefCell::new(None);
    let trail = RefCell::new(path.clone());
    let env = |n: &str| -> Result<Q, Fail> {
        let Some((other, o)) = all.iter().find(|(_, o)| key(&o.name) == n) else {
            return Err(Fail::new(Code::UnknownName(n.into()), format!("unknown name '{n}'")));
        };
        match eval(all, *other, &mut trail.borrow_mut(), memo) {
            Ok(v) => Ok(q(v, dim(o.kind))),
            Err(e) => {
                let msg = e.to_string();
                *hit.borrow_mut() = Some(e);
                Err(Fail::env(msg))
            }
        }
    };
    let out = e.eval_with(&Cx { env: &env, lenient: false, dry: false });
    path.pop();
    let r = match out {
        Ok(r) => r,
        Err(f) => {
            return Err(hit.take().unwrap_or_else(|| {
                Error::Invalid(format!("formula of '{}': {}", s.name, f))
            }))
        }
    };
    let want = dim(s.kind);
    if r.d != want && !expr::zero_fits(r, want) {
        return bad(format!("formula of '{}' gives a {}, not a {}", s.name, r.d, want));
    }
    if !r.v.is_finite() {
        return bad(format!("formula of '{}': the result is not a number", s.name));
    }
    memo.borrow_mut().insert(id, r.v);
    Ok(r.v)
}

fn values(all: &All) -> Result<BTreeMap<i64, f64>, Error> {
    let memo = Memo::default();
    all.keys().map(|&id| Ok((id, eval(all, id, &mut vec![], &memo)?))).collect()
}

fn check(all: &All, id: i64) -> Result<(), Error> {
    let s = &all[&id];
    if s.name.trim().is_empty() {
        return bad("a named value needs a name");
    }
    for (other, o) in all {
        if *other == id {
            continue;
        }
        if key(&o.name) == key(&s.name) {
            return bad(format!("there is already a value called '{}'", o.name));
        }
        if s.drives.iter().any(|d| o.drives.iter().any(|e| same_size(*d, *e))) {
            return bad(format!("that size already follows '{}': release it there first", o.name));
        }
    }
    if !s.drives.is_empty() && s.kind != NamedKind::Length {
        return bad("only a length can drive a size");
    }
    let v = eval(all, id, &mut vec![], &Memo::default())?;
    if !v.is_finite() {
        return bad("the value is not a number");
    }
    for d in &s.drives {
        let sill = matches!(d, Drives::Sill { .. });
        if v < 0.0 || (!sill && v <= EPS) {
            return bad(format!("'{}' drives a size and must be more than zero", s.name));
        }
    }
    Ok(())
}

impl Model {
    fn named_specs(&self) -> Result<All, Error> {
        let mut st = self
            .db
            .prepare_cached("SELECT key, value FROM meta WHERE key LIKE 'named_value:%'")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = All::new();
        for r in rows {
            let (k, v) = r?;
            // an entry of a newer build that does not read is left alone
            if let (Ok(id), Ok(s)) = (k[KEY.len()..].parse(), serde_json::from_str(&v)) {
                out.insert(id, s);
            }
        }
        Ok(out)
    }

    /// All named values, by name.
    pub fn named_values(&self) -> Result<Vec<Named>, Error> {
        let all = self.named_specs()?;
        let mut out: Vec<Named> = all
            .iter()
            .map(|(&id, s)| {
                let value = eval(&all, id, &mut vec![], &Memo::default()).unwrap_or(s.value);
                Named { id, spec: s.clone(), value }
            })
            .collect();
        out.sort_by(|a, b| a.spec.name.to_lowercase().cmp(&b.spec.name.to_lowercase()));
        Ok(out)
    }

    /// Names of the values whose formulas read `id`.
    pub fn named_value_users(&self, id: i64) -> Result<Vec<String>, Error> {
        let all = self.named_specs()?;
        let Some(me) = all.get(&id) else { return Ok(vec![]) };
        let lost = key(&me.name);
        let reads = |src: &str| pieces(src).iter().any(|p| matches!(p, Piece::Name(n) if key(n) == lost));
        Ok(all
            .iter()
            .filter(|(&other, o)| other != id && o.formula.as_deref().is_some_and(reads))
            .map(|(_, o)| o.name.clone())
            .collect())
    }

    /// The size the element has now; None: the element is gone or has no such size.
    pub fn driven_size(&self, d: Drives) -> Result<Option<f64>, Error> {
        let column = |name: &str, opening: i64| -> Result<Option<f64>, Error> {
            Ok(self
                .db
                .query_row(&format!("SELECT {name} FROM opening WHERE id=?1"), [opening], |r| r.get(0))
                .optional()?)
        };
        Ok(match d {
            Drives::Storey { level } => {
                let levels = self.level_list()?;
                let Some(z) = levels.iter().find(|l| l.0 == level).map(|l| l.2) else { return Ok(None) };
                let up = levels.iter().map(|l| l.2).filter(|e| *e > z + EPS).fold(f64::INFINITY, f64::min);
                up.is_finite().then(|| up - z)
            }
            Drives::Spacing { from, to } => self.spacing(from, to)?.map(|(d, _)| d.abs()),
            Drives::Width { opening } => column("width", opening)?,
            Drives::Height { opening } => column("height", opening)?,
            Drives::Sill { opening } => column("sill", opening)?,
        })
    }

    /// The grids a spacing of `v` moves, as they will lie, the leading one first.
    fn grids_moved(&self, from: i64, to: i64, at: f64, n: (f64, f64), v: f64) -> Result<Vec<(i64, GridSpec)>, Error> {
        let side = if at < -EPS { -1.0 } else { 1.0 };
        let delta = side * v - at;
        let grids = self.grids()?;
        let Some(a) = grids.iter().find(|g| g.id == from).map(|g| g.spec.clone()) else { return Ok(vec![]) };
        let mut moved: Vec<(f64, i64, GridSpec)> = grids
            .iter()
            .filter(|g| g.id != from && parallel(&g.spec, n))
            .map(|g| (offset(&a, &g.spec, n) * side, g.id, g.spec.clone()))
            .filter(|g| g.1 == to || g.0 >= at * side - EPS)
            .collect();
        // the leading grid goes first, so no two ever lie on each other on the way
        moved.sort_by(|x, y| x.0.total_cmp(&y.0));
        if delta * side > 0.0 {
            moved.reverse();
        }
        Ok(moved
            .into_iter()
            .map(|(_, id, mut s)| {
                s.a = (s.a.0 + n.0 * delta, s.a.1 + n.1 * delta);
                s.b = (s.b.0 + n.0 * delta, s.b.1 + n.1 * delta);
                (id, s)
            })
            .collect())
    }

    /// The elevations the levels above a driven storey would move to.
    pub fn named_levels(&self, preview: &[(Drives, f64, f64)]) -> Result<Vec<f64>, Error> {
        let levels = self.level_list()?;
        let mut out = vec![];
        for &(d, now, after) in preview {
            let Drives::Storey { level } = d else { continue };
            let Some(z) = levels.iter().find(|l| l.0 == level).map(|l| l.2) else { continue };
            if (now - after).abs() > EPS {
                out.extend(levels.iter().filter(|l| l.2 > z + EPS).map(|l| l.2 + (after - now)));
            }
        }
        Ok(out)
    }

    /// Where the plan lines of a preview will lie: moved grids and openings of a new width.
    /// Heights and sills do not show in plan.
    pub fn named_ghosts(&self, preview: &[(Drives, f64, f64)], level: i64) -> Result<Vec<[(f64, f64); 2]>, Error> {
        let mut out = vec![];
        for &(d, now, after) in preview {
            if (now - after).abs() <= EPS {
                continue;
            }
            match d {
                Drives::Spacing { from, to } => {
                    let Some((at, n)) = self.spacing(from, to)? else { continue };
                    out.extend(self.grids_moved(from, to, at, n, after)?.iter().map(|(_, s)| [s.a, s.b]));
                }
                Drives::Width { opening } => {
                    let row: Option<(f64, f64, f64, f64, f64, f64)> = self
                        .db
                        .query_row(
                            "SELECT w.ax,w.ay,w.bx,w.by,o.along,o.width FROM opening o JOIN wall w ON w.id=o.wall WHERE o.id=?1 AND w.level=?2",
                            [opening, level],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
                        )
                        .optional()?;
                    let Some((ax, ay, bx, by, along, width)) = row else { continue };
                    // a straight line would lie on the chord of an arc wall
                    let wall: i64 =
                        self.db.query_row("SELECT wall FROM opening WHERE id=?1", [opening], |r| r.get(0))?;
                    if self.wall_bulge(wall)?.abs() > EPS {
                        continue;
                    }
                    let len = (bx - ax).hypot(by - ay);
                    if len <= EPS {
                        continue;
                    }
                    let at = |s: f64| (ax + (bx - ax) * s / len, ay + (by - ay) * s / len);
                    let start = along + (width - after) / 2.0;
                    out.push([at(start), at(start + after)]);
                }
                _ => {}
            }
        }
        Ok(out)
    }

    /// Which elements hold the numbers of `d` now; None: one is gone. A link kept outside the
    /// model compares it, so it does not pass to the element that takes a freed number.
    pub fn drive_stamp(&self, d: Drives) -> Result<Option<[i64; 2]>, Error> {
        if !alive(&self.db, d)? {
            return Ok(None);
        }
        let (table, ids) = rows(d);
        Ok(Some([self.id_generation(table, ids[0])?, self.id_generation(table, ids[1])?]))
    }

    /// Signed distance between two parallel straight grids and the unit normal it is measured on.
    fn spacing(&self, from: i64, to: i64) -> Result<Option<(f64, (f64, f64))>, Error> {
        let grids = self.grids()?;
        let find = |id: i64| grids.iter().find(|g| g.id == id);
        let (Some(a), Some(b)) = (find(from), find(to)) else { return Ok(None) };
        let Some(n) = normal(&a.spec) else { return Ok(None) };
        if !parallel(&b.spec, n) {
            return Ok(None);
        }
        Ok(Some((offset(&a.spec, &b.spec, n), n)))
    }

    /// The values as `spec` would leave them and every size that gets one.
    fn named_plan(&self, id: Option<i64>, spec: &NamedSpec) -> Result<(i64, All, Vec<(Drives, f64)>), Error> {
        let mut all = self.named_specs()?;
        if id.is_some_and(|i| !all.contains_key(&i)) {
            return bad("no such named value");
        }
        let was = values(&all).unwrap_or_default();
        let id = match id {
            Some(i) => i,
            // counted over every key: an entry this build cannot read keeps its number
            None => self.db.query_row(
                "SELECT COALESCE(MAX(CAST(substr(key,13) AS INTEGER)),0)+1 FROM meta WHERE key LIKE 'named_value:%'",
                [],
                |r| r.get(0),
            )?,
        };
        let mut spec = spec.clone();
        spec.name = spec.name.trim().to_string();
        spec.formula = spec.formula.map(|f| f.trim().to_string()).filter(|f| !f.is_empty());
        let mut kept = vec![];
        for d in spec.drives {
            if alive(&self.db, d)? {
                kept.push(d);
            }
        }
        spec.drives = kept;
        all.insert(id, spec);
        check(&all, id)?;
        let now = values(&all)?;
        let mut sizes = vec![];
        for (&other, s) in &all {
            let v = now[&other];
            if other != id && was.get(&other).is_some_and(|w| (w - v).abs() <= EPS) {
                continue;
            }
            sizes.extend(s.drives.iter().map(|&d| (d, v)));
        }
        Ok((id, all, sizes))
    }

    /// What saving `spec` would resize, as (what, size now, size after); nothing is written.
    pub fn preview_named_value(&self, id: Option<i64>, spec: &NamedSpec) -> Result<Vec<(Drives, f64, f64)>, Error> {
        let (_, _, sizes) = self.named_plan(id, spec)?;
        let mut out = vec![];
        for (d, v) in sizes {
            if let Some(at) = self.driven_size(d)? {
                out.push((d, at, v));
            }
        }
        Ok(out)
    }

    /// Creates (`id` None) or changes a named value and gives its size, and that of every value
    /// computed from it, to what they drive. One undo step; nothing changes if any of it is refused.
    pub fn set_named_value(&mut self, id: Option<i64>, spec: &NamedSpec) -> Result<i64, Error> {
        let (id, all, sizes) = self.named_plan(id, spec)?;
        let text = serde_json::to_string(&all[&id])?;
        self.compound("wall_named_value", |m| {
            m.op("named_value_set", |db| {
                let k = format!("{KEY}{id}");
                let old: Option<rusqlite::types::Value> = db
                    .query_row("SELECT value FROM meta WHERE key=?1", [&k], |r| r.get(0))
                    .optional()?;
                let inv = Inv::default().meta(&k, old);
                db.execute(
                    "INSERT INTO meta(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                    params![k, text],
                )?;
                Ok(((), id, inv))
            })?;
            for (d, v) in sizes {
                m.drive(d, v)?;
            }
            Ok(())
        })?;
        Ok(id)
    }

    /// Removes a named value; the elements keep their sizes.
    pub fn delete_named_value(&mut self, id: i64) -> Result<(), Error> {
        let users = self.named_value_users(id)?;
        if !users.is_empty() {
            return bad(format!("used in the formula of {}: change it first", users.join(", ")));
        }
        self.op("named_value_delete", |db| {
            let k = format!("{KEY}{id}");
            let old: Option<rusqlite::types::Value> = db
                .query_row("SELECT value FROM meta WHERE key=?1", [&k], |r| r.get(0))
                .optional()?;
            if old.is_none() {
                return bad("no such named value");
            }
            let inv = Inv::default().meta(&k, old);
            db.execute("DELETE FROM meta WHERE key=?1", [&k])?;
            Ok(((), id, inv))
        })
    }

    /// Gives one element its size; an element that was deleted is passed over.
    fn drive(&mut self, d: Drives, v: f64) -> Result<(), Error> {
        match self.driven_size(d)? {
            Some(at) if (at - v).abs() <= EPS => return Ok(()),
            _ => {}
        }
        match d {
            Drives::Storey { level } => {
                let levels = self.level_list()?;
                let Some((z, name)) = levels.iter().find(|l| l.0 == level).map(|l| (l.2, l.1.clone())) else {
                    return Ok(());
                };
                let Some(h) = self.driven_size(d)? else {
                    return bad(format!("there is no level above '{name}': add one first"));
                };
                let moved: Vec<(i64, String, f64)> = levels
                    .into_iter()
                    .filter(|l| l.2 > z + EPS)
                    .map(|l| (l.0, l.1, l.2 + (v - h)))
                    .collect();
                self.update_levels(&moved)
            }
            Drives::Spacing { from, to } => {
                let Some((at, n)) = self.spacing(from, to)? else {
                    let both = self.grids()?.iter().filter(|g| g.id == from || g.id == to).count();
                    return if both < 2 { Ok(()) } else { bad("the two grids must be straight and parallel") };
                };
                for (id, mut s) in self.grids_moved(from, to, at, n, v)? {
                    s.name = None;
                    self.update_grid(id, &s)?;
                }
                Ok(())
            }
            Drives::Width { opening } | Drives::Height { opening } | Drives::Sill { opening } => {
                let old: Option<OpeningSpec> = self
                    .db
                    .query_row(
                        "SELECT along,width,sill,height,kind FROM opening WHERE id=?1",
                        [opening],
                        |r| {
                            Ok(OpeningSpec {
                                along: r.get(0)?,
                                width: r.get(1)?,
                                sill: r.get(2)?,
                                height: r.get(3)?,
                                kind: r.get(4)?,
                            })
                        },
                    )
                    .optional()?;
                let Some(mut o) = old else { return Ok(()) };
                match d {
                    Drives::Width { .. } => {
                        o.along += (o.width - v) / 2.0;
                        o.width = v;
                    }
                    Drives::Height { .. } => o.height = v,
                    _ => o.sill = v,
                }
                self.update_opening(opening, &o)
            }
        }
    }
}

/// The two directions of a spacing are one size.
fn same_size(a: Drives, b: Drives) -> bool {
    match (a, b) {
        (Drives::Spacing { from, to }, Drives::Spacing { from: f, to: t }) => (from, to) == (f, t) || (from, to) == (t, f),
        _ => a == b,
    }
}

fn rows(d: Drives) -> (&'static str, [i64; 2]) {
    match d {
        Drives::Storey { level } => ("level", [level, level]),
        Drives::Spacing { from, to } => ("grid", [from, to]),
        Drives::Width { opening } | Drives::Height { opening } | Drives::Sill { opening } => ("opening", [opening, opening]),
    }
}

fn alive(db: &Connection, d: Drives) -> Result<bool, Error> {
    let (table, ids) = rows(d);
    let mut st = db.prepare_cached(&format!("SELECT 1 FROM {table} WHERE id=?1"))?;
    Ok(st.exists([ids[0]])? && st.exists([ids[1]])?)
}

/// Forgets the sizes of deleted elements: the next element may get the same number.
pub(crate) fn prune_drives(db: &Connection) -> Result<Inv, Error> {
    let mut inv = Inv::default();
    let rows: Vec<(String, String)> = db
        .prepare_cached("SELECT key, value FROM meta WHERE key LIKE 'named_value:%'")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (k, text) in rows {
        let Ok(mut s) = serde_json::from_str::<NamedSpec>(&text) else { continue };
        let mut kept = vec![];
        for &d in &s.drives {
            if alive(db, d)? {
                kept.push(d);
            }
        }
        if kept.len() == s.drives.len() {
            continue;
        }
        s.drives = kept;
        inv = inv.meta(&k, Some(rusqlite::types::Value::Text(text)));
        db.execute("UPDATE meta SET value=?2 WHERE key=?1", params![k, serde_json::to_string(&s)?])?;
    }
    Ok(inv)
}

fn normal(g: &GridSpec) -> Option<(f64, f64)> {
    let (x, y) = (g.b.0 - g.a.0, g.b.1 - g.a.1);
    let len = x.hypot(y);
    (g.bulge == 0.0 && len > EPS).then(|| (-y / len, x / len))
}

fn parallel(g: &GridSpec, n: (f64, f64)) -> bool {
    normal(g).is_some_and(|m| (m.0 * n.1 - m.1 * n.0).abs() < 1e-6)
}

fn offset(a: &GridSpec, b: &GridSpec, n: (f64, f64)) -> f64 {
    (b.a.0 - a.a.0) * n.0 + (b.a.1 - a.a.1) * n.1
}
