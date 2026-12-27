// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Gap rules between two placed elements: the free distance of their bodies is at least, at most
//! or exactly a number the person gave. A rule moves nothing: it is judged while a part is dragged
//! and by the check `gap_rule`. The table appears with the first rule; a rule goes with either of
//! its elements in the same journal entry.

use std::collections::HashMap;

use ddc_geom::csg::Body;
use ddc_geom::math::{v3, V3};
use ddc_geom::mesh::Mesh;
use ddc_geom::mesh_dist::{mesh_distance, Closest};
use rusqlite::types::Value;
use rusqlite::{params, Connection};

use crate::mesh_edit::has_table;
use crate::ops::Inv;
use crate::{ElKey, Error, Model};

const DDL: &str = "CREATE TABLE IF NOT EXISTS gap_rule(id INTEGER PRIMARY KEY, ta TEXT NOT NULL, a INTEGER NOT NULL,
    tb TEXT NOT NULL, b INTEGER NOT NULL, kind TEXT NOT NULL, value REAL NOT NULL, UNIQUE(ta, a, tb, b));";

/// Element tables whose body can be measured.
const TABLES: [&str; 16] = [
    "wall", "curtain_wall", "slab", "roof", "col", "beam", "mass", "solid", "comp", "brace", "iso_footing",
    "strip_footing", "raft", "stair", "railing", "mep_run",
];

/// A difference smaller than this is not a broken rule, m.
pub const GAP_TOL: f64 = 0.001;
/// The largest gap a rule may ask for, m.
pub const GAP_MAX: f64 = 1000.0;
/// Separate shells of one body that are looked at for lying inside the other.
const SHELLS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GapKind {
    Min,
    Max,
    Exact,
}

impl GapKind {
    pub const ALL: [GapKind; 3] = [GapKind::Min, GapKind::Exact, GapKind::Max];

    pub fn code(self) -> &'static str {
        match self {
            GapKind::Min => "min",
            GapKind::Max => "max",
            GapKind::Exact => "exact",
        }
    }

    pub fn parse(s: &str) -> Option<GapKind> {
        GapKind::ALL.into_iter().find(|k| k.code() == s)
    }

    pub fn holds(self, gap: f64, value: f64) -> bool {
        match self {
            GapKind::Min => gap >= value - GAP_TOL,
            GapKind::Max => gap <= value + GAP_TOL,
            GapKind::Exact => (gap - value).abs() <= GAP_TOL,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GapRule {
    pub id: i64,
    /// Table and id; `a` sorts before `b`.
    pub a: ElKey,
    pub b: ElKey,
    pub kind: GapKind,
    /// m
    pub value: f64,
}

impl GapRule {
    pub fn other(&self, k: &ElKey) -> Option<&ElKey> {
        match (self.a == *k, self.b == *k) {
            (true, _) => Some(&self.b),
            (_, true) => Some(&self.a),
            _ => None,
        }
    }
}

/// One vertex of every separate shell, the first [`SHELLS`] of them.
fn shell_points(m: &Mesh) -> Vec<V3> {
    fn root(up: &mut [u32], mut i: u32) -> u32 {
        while up[i as usize] != i {
            up[i as usize] = up[up[i as usize] as usize];
            i = up[i as usize];
        }
        i
    }
    let n = m.positions.len();
    let mut up: Vec<u32> = (0..n as u32).collect();
    let mut used = vec![false; n];
    for t in m.triangles.iter().filter(|t| t.iter().all(|i| (*i as usize) < n)) {
        for i in t {
            used[*i as usize] = true;
        }
        let r = root(&mut up, t[0]);
        for i in &t[1..] {
            let q = root(&mut up, *i);
            up[q as usize] = r;
        }
    }
    (0..n as u32).filter(|i| used[*i as usize] && up[*i as usize] == *i).take(SHELLS).map(|i| m.positions[i as usize]).collect()
}

fn holds_part(outer: &Mesh, inner: &Mesh) -> Option<V3> {
    let mut hi = v3(f64::MIN, f64::MIN, f64::MIN);
    let mut lo = v3(f64::MAX, f64::MAX, f64::MAX);
    for p in &outer.positions {
        lo = v3(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
        hi = v3(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
    }
    let inside = |p: &V3| p.x > lo.x && p.y > lo.y && p.z > lo.z && p.x < hi.x && p.y < hi.y && p.z < hi.z;
    let pts: Vec<V3> = shell_points(inner).into_iter().filter(inside).collect();
    if pts.is_empty() {
        return None;
    }
    let body = Body::from_mesh(outer, 0);
    pts.into_iter().find(|p| body.contains(*p))
}

/// The free distance of two bodies and its two points; 0 when they touch, cross or one lies in the
/// other. `None`: a body is empty or both are too fine to measure.
pub fn free_gap(a: &Mesh, b: &Mesh) -> Option<Closest> {
    let c = mesh_distance(a, b)?;
    if c.dist > 0.0 {
        if let Some(p) = holds_part(a, b).or_else(|| holds_part(b, a)) {
            return Some(Closest { dist: 0.0, a: p, b: p });
        }
    }
    Some(c)
}

fn invalid<T>(s: impl Into<String>) -> Result<T, Error> {
    Err(Error::Invalid(s.into()))
}

fn check_value(value: f64) -> Result<(), Error> {
    if !value.is_finite() || value < GAP_TOL || value > GAP_MAX {
        return invalid(format!("a gap is from {GAP_TOL} to {GAP_MAX} m"));
    }
    Ok(())
}

fn check_key(db: &Connection, k: &ElKey) -> Result<(), Error> {
    if !TABLES.contains(&k.0.as_str()) {
        return invalid(format!("the gap of a {} cannot be measured", k.0));
    }
    let there = has_table(db, &k.0)?
        && db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {} WHERE id=?1)", k.0), [k.1], |r| r.get(0))?;
    if there {
        return Ok(());
    }
    invalid(format!("no such {} {}", k.0, k.1))
}

fn read(db: &Connection, cond: &str, args: &[Value]) -> Result<Vec<GapRule>, Error> {
    if !has_table(db, "gap_rule")? {
        return Ok(vec![]);
    }
    let mut st = db.prepare_cached(&format!("SELECT id, ta, a, tb, b, kind, value FROM gap_rule WHERE {cond} ORDER BY id"))?;
    let rows = st.query_map(rusqlite::params_from_iter(args), |r| {
        Ok((
            r.get::<_, i64>(0)?,
            (r.get::<_, String>(1)?, r.get::<_, i64>(2)?),
            (r.get::<_, String>(3)?, r.get::<_, i64>(4)?),
            r.get::<_, String>(5)?,
            r.get::<_, f64>(6)?,
        ))
    })?;
    let mut out = vec![];
    for x in rows {
        let (id, a, b, kind, value) = x?;
        // a kind of a newer version is left alone, not judged as another one
        if let Some(kind) = GapKind::parse(&kind) {
            out.push(GapRule { id, a, b, kind, value });
        }
    }
    Ok(out)
}

/// Rules of deleted elements go with them.
pub(crate) fn prune(db: &Connection) -> Result<Inv, Error> {
    let mut inv = Inv::default();
    if !has_table(db, "gap_rule")? {
        return Ok(inv);
    }
    for (t, i) in [("ta", "a"), ("tb", "b")] {
        for table in TABLES {
            if !has_table(db, table)? {
                continue;
            }
            let cond = format!("{t}='{table}' AND {i} NOT IN (SELECT id FROM {table})");
            inv = inv.restore_where(db, "gap_rule", &cond, &[])?;
            db.execute(&format!("DELETE FROM gap_rule WHERE {cond}"), [])?;
        }
    }
    Ok(inv)
}

impl Model {
    pub fn gap_rules(&self) -> Result<Vec<GapRule>, Error> {
        read(&self.db, "1", &[])
    }

    /// The rules one element takes part in.
    pub fn gap_rules_of(&self, k: &ElKey) -> Result<Vec<GapRule>, Error> {
        let args = [Value::Text(k.0.clone()), Value::Integer(k.1)];
        read(&self.db, "(ta=?1 AND a=?2) OR (tb=?1 AND b=?2)", &args)
    }

    /// The rule of a pair, in either order.
    pub fn gap_rule_between(&self, a: &ElKey, b: &ElKey) -> Result<Option<GapRule>, Error> {
        Ok(self.gap_rules_of(a)?.into_iter().find(|r| r.other(a) == Some(b)))
    }

    /// Whether a rule can be set on the element.
    pub fn gap_can(&self, k: &ElKey) -> bool {
        check_key(&self.db, k).is_ok()
    }

    /// Sets the rule of a pair; a pair has one rule, so a second one takes its place.
    pub fn set_gap_rule(&mut self, a: &ElKey, b: &ElKey, kind: GapKind, value: f64) -> Result<i64, Error> {
        check_value(value)?;
        check_key(&self.db, a)?;
        check_key(&self.db, b)?;
        if a == b {
            return invalid("a gap rule needs two elements");
        }
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        if let Some(r) = self.gap_rule_between(a, b)? {
            if r.kind == kind && r.value == value {
                return Ok(r.id);
            }
            return self.op("gap_rule_edit", |db| {
                let inv = Inv::default().delete("gap_rule", "id", r.id).restore(db, "gap_rule", "id", r.id)?;
                db.execute("UPDATE gap_rule SET kind=?2, value=?3 WHERE id=?1", params![r.id, kind.code(), value])?;
                Ok((r.id, r.id, inv))
            });
        }
        self.op("gap_rule_add", |db| {
            db.execute_batch(DDL)?;
            // the row of a kind this version does not know is replaced as well
            let key = [Value::Text(a.0.clone()), Value::Integer(a.1), Value::Text(b.0.clone()), Value::Integer(b.1)];
            let cond = "ta=?1 AND a=?2 AND tb=?3 AND b=?4";
            let inv = Inv::default()
                .sql(&format!("DELETE FROM gap_rule WHERE {cond}"), key.to_vec())
                .restore_where(db, "gap_rule", cond, &key)?;
            db.execute(
                "INSERT OR REPLACE INTO gap_rule(ta, a, tb, b, kind, value) VALUES (?1,?2,?3,?4,?5,?6)",
                params![a.0, a.1, b.0, b.1, kind.code(), value],
            )?;
            let id = db.last_insert_rowid();
            Ok((id, id, inv))
        })
    }

    pub fn delete_gap_rule(&mut self, id: i64) -> Result<(), Error> {
        if read(&self.db, "id=?1", &[Value::Integer(id)])?.is_empty() {
            return invalid(format!("no such gap rule {id}"));
        }
        self.op("gap_rule_delete", |db| {
            let inv = Inv::default().restore(db, "gap_rule", "id", id)?;
            db.execute("DELETE FROM gap_rule WHERE id=?1", [id])?;
            Ok(((), id, inv))
        })
    }

    /// The body a gap is measured from, in project metres; `None`: the element has none.
    pub fn gap_mesh(&self, k: &ElKey) -> Result<Option<Mesh>, Error> {
        let merged = |v: Vec<Mesh>| ddc_geom::mep::merge(&v);
        let m = match k.0.as_str() {
            "solid" => self.solid_mesh(k.1)?,
            "col" => self.member_mesh("column", k.1)?,
            "beam" => self.member_mesh("beam", k.1)?,
            "wall" | "curtain_wall" | "slab" | "mass" => {
                merged(self.joined_parts(&k.0, k.1)?.iter().map(|(_, b)| b.to_mesh()).collect())
            }
            "roof" => self.roof_mesh_open(k.1)?,
            "mep_run" => {
                let sys: i64 = self.db.query_row("SELECT system FROM mep_run WHERE id=?1", [k.1], |r| r.get(0))?;
                merged(self.mep_meshes(Some(sys))?.into_iter().filter(|x| x.0 == k.1).map(|x| x.2).collect())
            }
            t => {
                let cat = if t == "iso_footing" { "footing" } else { t };
                let Some(b) = self.clash_surface(&(cat.to_string(), k.1))? else { return Ok(None) };
                Mesh {
                    positions: b.pos.iter().map(|p| v3(p[0], p[1], p[2])).collect(),
                    triangles: b.tri,
                    face_of: vec![],
                }
            }
        };
        Ok((!m.triangles.is_empty()).then_some(m))
    }

    /// The gap of every given rule now; `None` where it cannot be measured.
    pub fn gaps_now(&self, rules: &[GapRule]) -> Vec<Option<Closest>> {
        let mut meshes: HashMap<ElKey, Option<Mesh>> = HashMap::new();
        for k in rules.iter().flat_map(|r| [&r.a, &r.b]) {
            if !meshes.contains_key(k) {
                meshes.insert(k.clone(), self.gap_mesh(k).ok().flatten());
            }
        }
        let of = |k: &ElKey| meshes.get(k).and_then(Option::as_ref);
        rules.iter().map(|r| free_gap(of(&r.a)?, of(&r.b)?)).collect()
    }
}
