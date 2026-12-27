// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Gap rules between two placed elements: the free distance of their bodies is at least, at most
//! or exactly a number the person gave. A rule moves nothing: it is judged while a part is dragged
//! and by the check `gap_rule`. The table appears with the first rule; a rule goes with either of
//! its elements in the same journal entry.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;

use ddc_geom::csg::Body;
use ddc_geom::math::{v3, V3};
use ddc_geom::mesh::Mesh;
use ddc_geom::mesh_dist::{mesh_distance, Closest};
use rusqlite::types::Value;
use rusqlite::{params, Connection};

use crate::clip::ClipRows;
use crate::mesh_edit::has_table;
use crate::ops::{Inv, Snapshots};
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

/// The body of one element as gaps are measured from it. What a measure needs besides the mesh is
/// made once and kept, so a drag does not build it again for every picture.
#[derive(Debug)]
pub struct GapBody {
    mesh: Mesh,
    lo: V3,
    hi: V3,
    shells: Vec<V3>,
    solid: OnceLock<Body>,
}

impl GapBody {
    pub fn new(mesh: Mesh) -> GapBody {
        let mut hi = v3(f64::MIN, f64::MIN, f64::MIN);
        let mut lo = v3(f64::MAX, f64::MAX, f64::MAX);
        for p in &mesh.positions {
            lo = v3(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
            hi = v3(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
        }
        GapBody { shells: shell_points(&mesh), mesh, lo, hi, solid: OnceLock::new() }
    }

    /// The work of one measure: pairs of triangles, and triangles looked at for a shell inside.
    pub fn cost(&self, other: &GapBody) -> usize {
        let (a, b) = (self.mesh.triangles.len(), other.mesh.triangles.len());
        a.saturating_mul(b).saturating_add(a.saturating_mul(other.shells.len())).saturating_add(b.saturating_mul(self.shells.len()))
    }

    /// The first of `pts` that lies in this body.
    fn holds(&self, pts: impl Iterator<Item = V3>) -> Option<V3> {
        let (lo, hi) = (self.lo, self.hi);
        let inside = |p: &V3| p.x > lo.x && p.y > lo.y && p.z > lo.z && p.x < hi.x && p.y < hi.y && p.z < hi.z;
        pts.filter(inside).find(|p| self.solid.get_or_init(|| Body::from_mesh(&self.mesh, 0)).contains(*p))
    }

    /// The free distance to `other` and its two points; 0 when they touch, cross or one lies in the
    /// other. `None`: a body is empty or both are too fine to measure.
    pub fn gap(&self, other: &GapBody) -> Option<Closest> {
        self.gap_from(&self.mesh, other, |p| p, |p| p)
    }

    /// [`GapBody::gap`] with this body moved by `to`; `back` undoes it.
    pub fn gap_moved(&self, other: &GapBody, to: impl Fn(V3) -> V3, back: impl Fn(V3) -> V3) -> Option<Closest> {
        let there = Mesh {
            positions: self.mesh.positions.iter().map(|p| to(*p)).collect(),
            triangles: self.mesh.triangles.clone(),
            face_of: vec![],
        };
        self.gap_from(&there, other, to, back)
    }

    fn gap_from(&self, mesh: &Mesh, other: &GapBody, to: impl Fn(V3) -> V3, back: impl Fn(V3) -> V3) -> Option<Closest> {
        let c = mesh_distance(mesh, &other.mesh)?;
        if c.dist > 0.0 {
            // the moved body is asked where it was built: the points of the other go back instead
            let own = || self.holds(other.shells.iter().map(|p| { let _ = &back; *p })).map(&to);
            if let Some(p) = other.holds(self.shells.iter().map(|p| to(*p))).or_else(own) {
                return Some(Closest { dist: 0.0, a: p, b: p });
            }
        }
        Some(c)
    }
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

/// What a copy did with the gap rules of the elements it copied.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GapCopy {
    /// (original, copy) of every element copied while the project has rules.
    pub pairs: Vec<(ElKey, ElKey)>,
    /// Rules not carried over: only one of their two elements was copied.
    pub left: BTreeSet<i64>,
}

impl GapCopy {
    pub(crate) fn is_empty(&self) -> bool {
        self.pairs.is_empty() && self.left.is_empty()
    }
}

/// The highest ids before elements are copied one by one ([`Model::gap_mark`]).
#[derive(Clone, Debug)]
pub struct GapMark(HashMap<String, i64>);

type Copied<'a> = (&'a str, i64, i64);

fn carry(db: &Connection, s: &mut Snapshots, rules: &[GapRule], pairs: &[Copied]) -> Result<(), Error> {
    let to: HashMap<(&str, i64), i64> = pairs.iter().map(|p| ((p.0, p.1), p.2)).collect();
    let mut marked = false;
    for r in rules {
        let at = |k: &ElKey| to.get(&(k.0.as_str(), k.1)).map(|n| (k.0.clone(), *n));
        let (a, b) = match (at(&r.a), at(&r.b)) {
            (Some(a), Some(b)) if check_key(db, &a).is_ok() && check_key(db, &b).is_ok() => (a, b),
            (None, None) => continue,
            _ => {
                s.5.left.insert(r.id);
                continue;
            }
        };
        if !marked {
            db.execute_batch(DDL)?;
            s.watermark(db, "gap_rule")?;
            marked = true;
        }
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        db.execute(
            "INSERT OR IGNORE INTO gap_rule(ta, a, tb, b, kind, value) VALUES (?1,?2,?3,?4,?5,?6)",
            params![a.0, a.1, b.0, b.1, r.kind.code(), r.value],
        )?;
    }
    Ok(())
}

/// The copies `(table, original, copy)` get the rules between their originals.
pub(crate) fn copied(db: &Connection, s: &mut Snapshots, pairs: &[Copied]) -> Result<(), Error> {
    let rules = read(db, "1", &[])?;
    if rules.is_empty() {
        return Ok(());
    }
    carry(db, s, &rules, pairs)?;
    s.5.pairs.extend(pairs.iter().map(|(t, o, n)| ((t.to_string(), *o), (t.to_string(), *n))));
    Ok(())
}

/// The rules of the elements in a clipboard, one side is enough.
pub(crate) fn of_clip(db: &Connection, tables: &[(String, ClipRows)]) -> Result<Vec<GapRule>, Error> {
    let rules = read(db, "1", &[])?;
    if rules.is_empty() {
        return Ok(rules);
    }
    let mut taken: HashSet<(&str, i64)> = HashSet::new();
    for (t, r) in tables.iter().filter(|t| TABLES.contains(&t.0.as_str())) {
        let Some(c) = r.cols.iter().position(|c| c == "id") else { continue };
        taken.extend(r.rows.iter().filter_map(|row| match row.get(c) {
            Some(Value::Integer(id)) => Some((t.as_str(), *id)),
            _ => None,
        }));
    }
    let has = |k: &ElKey| taken.contains(&(k.0.as_str(), k.1));
    Ok(rules.iter().filter(|r| has(&r.a) || has(&r.b)).cloned().collect())
}

/// The rules of a clipboard on what was pasted; one that lost a side counts as left behind.
pub(crate) fn pasted(db: &Connection, s: &mut Snapshots, rules: &[GapRule], pairs: &[Copied]) -> Result<(), Error> {
    carry(db, s, rules, pairs)
}

pub(crate) fn to_json(rules: &[GapRule]) -> serde_json::Value {
    rules.iter().map(|r| serde_json::json!([r.id, r.a.0, r.a.1, r.b.0, r.b.1, r.kind.code(), r.value])).collect()
}

/// Rules from clipboard text; one that cannot be read or asks for the impossible is dropped.
pub(crate) fn from_json(v: &serde_json::Value) -> Vec<GapRule> {
    let one = |x: &serde_json::Value| {
        let key = |i: usize| Some((x.get(i)?.as_str()?.to_string(), x.get(i + 1)?.as_i64()?));
        let r = GapRule {
            id: x.get(0)?.as_i64()?,
            a: key(1)?,
            b: key(3)?,
            kind: GapKind::parse(x.get(5)?.as_str()?)?,
            value: x.get(6)?.as_f64()?,
        };
        let known = |k: &ElKey| TABLES.contains(&k.0.as_str());
        (known(&r.a) && known(&r.b) && check_value(r.value).is_ok()).then_some(r)
    };
    v.as_array().map(|l| l.iter().filter_map(one).collect()).unwrap_or_default()
}

/// Rules set or changed in the colleague's file (attached as `their`) since `base`: a merge
/// keeps this side's rules, so these are not carried over.
pub(crate) fn left_by_merge(db: &Connection) -> Result<usize, Error> {
    let has = |schema: &str| -> Result<bool, Error> {
        let sql = format!("SELECT EXISTS(SELECT 1 FROM {schema}.sqlite_master WHERE type='table' AND name='gap_rule')");
        Ok(db.query_row(&sql, [], |r| r.get(0))?)
    };
    if !has("their")? {
        return Ok(0);
    }
    let mut sql = "SELECT count(*) FROM their.gap_rule t WHERE 1".to_string();
    for schema in ["base", "main"] {
        if has(schema)? {
            sql.push_str(&format!(
                " AND NOT EXISTS(SELECT 1 FROM {schema}.gap_rule o WHERE o.ta=t.ta AND o.a=t.a AND o.tb=t.tb AND o.b=t.b
                    AND o.kind=t.kind AND o.value=t.value)"
            ));
        }
    }
    Ok(db.query_row(&sql, [], |r| r.get::<_, i64>(0))? as usize)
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

    /// What the last copy did with gap rules; asked once.
    pub fn take_gap_copy(&mut self) -> GapCopy {
        std::mem::take(&mut self.gap_copy)
    }

    /// Before `keys` are copied by several operations; `None`: the project has no rules.
    pub fn gap_mark(&mut self, keys: &[ElKey]) -> Result<Option<GapMark>, Error> {
        self.gap_copy = GapCopy::default();
        if self.gap_rules()?.is_empty() {
            return Ok(None);
        }
        let mut top = HashMap::new();
        for (t, _) in keys.iter().filter(|k| TABLES.contains(&k.0.as_str())) {
            if !top.contains_key(t) {
                let sql = format!("SELECT COALESCE(MAX(id),0) FROM {t}");
                top.insert(t.clone(), self.db.query_row(&sql, [], |r| r.get(0))?);
            }
        }
        Ok(Some(GapMark(top)))
    }

    /// After it: the elements added one by one are paired with their originals in the order of
    /// `keys`, and the rules between two copied elements follow. `known` pairs were made in another
    /// order or came along unasked, as the footings of a column. True: that took an operation.
    pub fn copy_gap_rules(&mut self, keys: &[ElKey], mark: &GapMark, known: &[(ElKey, ElKey)]) -> Result<bool, Error> {
        let mut done = self.take_gap_copy();
        done.pairs.extend_from_slice(known);
        // each table is asked once, so what this loop adds is never looked for
        let olds: HashSet<ElKey> = done.pairs.iter().map(|p| p.0.clone()).collect();
        let news: HashSet<ElKey> = done.pairs.iter().map(|p| p.1.clone()).collect();
        for (t, top) in &mark.0 {
            let old: Vec<i64> =
                keys.iter().filter(|k| k.0 == *t && !olds.contains(k)).map(|k| k.1).collect();
            let new: Vec<i64> = {
                let mut st = self.db.prepare(&format!("SELECT id FROM {t} WHERE id>?1 ORDER BY id"))?;
                let all: Vec<i64> = st.query_map([top], |r| r.get(0))?.collect::<Result<_, _>>()?;
                all.into_iter().filter(|n| !news.contains(&(t.clone(), *n))).collect()
            };
            // another number of new rows: nobody knows which is a copy of which
            if old.len() == new.len() {
                done.pairs.extend(old.iter().zip(&new).map(|(o, n)| ((t.clone(), *o), (t.clone(), *n))));
            }
        }
        let to: HashMap<ElKey, ElKey> = done.pairs.iter().cloned().collect();
        let mut missing = false;
        done.left.clear();
        let asked: HashSet<&ElKey> = keys.iter().collect();
        let met = |k: &ElKey| asked.contains(k) || to.contains_key(k);
        let rules: Vec<GapRule> = self.gap_rules()?.into_iter().filter(|r| met(&r.a) || met(&r.b)).collect();
        for r in &rules {
            match (to.get(&r.a), to.get(&r.b)) {
                (Some(a), Some(b)) => missing |= self.gap_rule_between(a, b)?.is_none(),
                _ => _ = done.left.insert(r.id),
            }
        }
        if missing {
            let pairs: Vec<Copied> = done.pairs.iter().map(|(o, n)| (o.0.as_str(), o.1, n.1)).collect();
            self.batch_in("gap_rule_add", &["gap_rule"], |db, s| carry(db, s, &rules, &pairs))?;
        }
        self.gap_copy = done;
        Ok(missing)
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
                merged(self.mep_run_meshes(k.1)?)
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
        let mut meshes: HashMap<ElKey, Option<GapBody>> = HashMap::new();
        for k in rules.iter().flat_map(|r| [&r.a, &r.b]) {
            if !meshes.contains_key(k) {
                meshes.insert(k.clone(), self.gap_mesh(k).ok().flatten().map(GapBody::new));
            }
        }
        let of = |k: &ElKey| meshes.get(k).and_then(Option::as_ref);
        rules.iter().map(|r| of(&r.a)?.gap(of(&r.b)?)).collect()
    }
}
