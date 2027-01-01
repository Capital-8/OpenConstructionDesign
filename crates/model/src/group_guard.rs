// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! No path changes the shape or place of one group member alone: every command ends in `Model::op`
//! or `Model::compound`, and both compare the members before and after.

use crate::groups::{has_table, table_cols, PIN_TABLES, PIN_VERTICES};
use crate::{Error, Model};
use rusqlite::{types::Value, Connection, OptionalExtension};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub const GROUP_MEMBER_MSG: &str =
    "one element of a group cannot be changed alone: edit the group, or change the whole group";

static EVERY_MODEL: AtomicBool = AtomicBool::new(false);

/// For a program a person or an agent drives: every model it opens refuses lone member changes.
pub fn guard_all_groups() {
    EVERY_MODEL.store(true, Ordering::Relaxed);
}

#[derive(Default)]
pub(crate) struct Guard {
    on: bool,
    /// The instance being edited: its members are free.
    open: Option<i64>,
    /// By instance: the anchor its row held when an edit of it began, and the one its members showed.
    pub(crate) shown: HashMap<i64, ((f64, f64), (f64, f64))>,
    /// Inside a compound: only its end is compared.
    pub(crate) depth: u32,
    /// A part of the compound under way reached every instance alike: see [`exempt`].
    alike: Arc<AtomicBool>,
}

/// Shape columns beside the ones a pin holds and the type columns of `types::type_columns`.
const SHAPE: &[(&str, &[&str])] = &[
    ("wall", &["height", "offset0"]),
    ("opening", &["width", "height", "sill", "kind", "swing_side", "swing_hinge"]),
    ("col", &["top_level", "top_offset"]),
    ("comp", &["z"]),
    (
        "stair",
        &[
            "kind", "turn", "width", "max_riser", "tread", "first", "gap", "landing", "thickness", "top_level", "top_offset",
            "spiral_r", "spiral_core", "spiral_turn",
        ],
    ),
    ("ramp", &["width", "slope", "landing", "max_run", "thickness", "top_level", "top_offset"]),
    ("railing", &["height"]),
    // a run has its system for a type
    ("mep_run", &["system"]),
];

/// Writes that are not a person changing one element: they reach every element of a level or a type.
fn exempt(kind: &str) -> bool {
    kind.starts_with("wall_group")
        || kind.contains("import")
        || kind.contains("merge")
        || kind.ends_with("_type_edit")
        || matches!(kind, "level_edit" | "level_delete" | "wall_type_layers_set" | "material_replace" | "purge_unused" | "comp_family_edit" | "member_type_set")
}

type Key = (String, i64);

pub(crate) struct Before {
    members: Vec<(i64, Key, bool, Vec<Vec<Value>>)>,
    /// Of what a riding railing may stand on.
    forms: Vec<(i64, Key, Form)>,
    alike: Arc<AtomicBool>,
}

/// What the instances share of a host of railings, wherever each of them stands.
struct Form {
    size: Vec<Vec<Value>>,
    at: Vec<(f64, f64)>,
    level: i64,
    top: Option<i64>,
    /// From the base to the top, as far as the offsets say it.
    rise: f64,
    angle: f64,
    turn: i64,
    /// The turn and the mirror the instance knows of.
    inst: (f64, bool),
}

impl Form {
    /// `None`: no kind a railing stands on, or the element or the instance is gone.
    fn of(db: &Connection, inst: i64, kind: &str, id: i64) -> Result<Option<Form>, Error> {
        let sql = match kind {
            "stair" => {
                "SELECT kind,width,max_riser,tread,first,gap,landing,thickness,spiral_r,spiral_core,spiral_turn FROM stair WHERE id=?1"
            }
            "ramp" => "SELECT width,slope,landing,max_run,thickness FROM ramp WHERE id=?1",
            "slab" => "SELECT stype FROM slab WHERE id=?1",
            _ => return Ok(None),
        };
        let size = read(db, sql, id)?;
        if size.is_empty() {
            return Ok(None);
        }
        let at = match kind {
            "ramp" => {
                let path: String = db.query_row("SELECT path FROM ramp WHERE id=?1", [id], |r| r.get(0))?;
                crate::ramps::parse_path(&path)
            }
            "slab" => crate::slabs::rings(db, id)?.concat(),
            _ => vec![],
        };
        let place = match kind {
            "stair" => "SELECT level,top_level,top_offset-base_offset,angle,turn FROM stair WHERE id=?1",
            // with no top level the top counts from the base
            "ramp" => {
                "SELECT level,top_level,CASE WHEN top_level IS NULL THEN top_offset ELSE top_offset-base_offset END,0.0,0 \
                 FROM ramp WHERE id=?1"
            }
            _ => "SELECT level,NULL,0.0,0.0,0 FROM slab WHERE id=?1",
        };
        let (level, top, rise, angle, turn) =
            db.query_row(place, [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?;
        let turned = "SELECT rot,mirror<>0 FROM group_inst WHERE id=?1";
        let Some(inst) = db.query_row(turned, [inst], |r| Ok((r.get(0)?, r.get(1)?))).optional()? else {
            return Ok(None);
        };
        Ok(Some(Form { size, at, level, top, rise, angle, turn, inst }))
    }

    fn same(&self, other: &Form) -> bool {
        // between all pairs, sorted: a mirror may turn the order of the points round
        let spans = |ps: &[(f64, f64)]| {
            let mut d: Vec<f64> =
                ps.iter().enumerate().flat_map(|(i, a)| ps[..i].iter().map(move |b| (a.0 - b.0).hypot(a.1 - b.1))).collect();
            d.sort_by(f64::total_cmp);
            d
        };
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        let along = |a: f64, b: f64| {
            let d = (a - b).rem_euclid(std::f64::consts::TAU);
            d.min(std::f64::consts::TAU - d) < 1e-6
        };
        // on another storey the top is at another level or offset too, unless it counts from the base
        let same_top = self.top == other.top && near(self.rise, other.rise);
        let height = same_top == (self.level == other.level) || (same_top && self.top.is_none());
        let stands = if self.inst.1 == other.inst.1 && along(self.inst.0, other.inst.0) {
            let by = self.at.first().zip(other.at.first()).map_or((0.0, 0.0), |(a, b)| (b.0 - a.0, b.1 - a.1));
            self.turn == other.turn
                && along(self.angle, other.angle)
                && self.at.iter().zip(&other.at).all(|(a, b)| near(a.0 + by.0, b.0) && near(a.1 + by.1, b.1))
        } else {
            spans(&self.at).iter().zip(spans(&other.at)).all(|(a, b)| near(*a, b))
        };
        self.size == other.size && self.at.len() == other.at.len() && height && stands
    }
}

fn read(db: &Connection, sql: &str, id: i64) -> Result<Vec<Vec<Value>>, Error> {
    let mut st = db.prepare_cached(sql)?;
    let n = st.column_count();
    let rows = st
        .query_map([id], |r| (0..n).map(|i| r.get::<_, Value>(i)).collect::<Result<Vec<_>, _>>())?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn shape(db: &Connection, kind: &str, id: i64, sql: &HashMap<String, Vec<String>>) -> Result<Vec<Vec<Value>>, Error> {
    let mut out = vec![];
    for q in sql.get(kind).into_iter().flatten() {
        out.extend(read(db, q, id)?);
    }
    Ok(out)
}

fn queries(db: &Connection, kind: &str) -> Result<Vec<String>, Error> {
    if !has_table(db, kind)? {
        return Ok(vec![]);
    }
    let have = table_cols(db, kind)?;
    let mut cols = vec!["id"];
    cols.extend(crate::types::type_columns(kind).filter(|c| have.iter().any(|h| h == c)));
    for (t, more) in PIN_TABLES.iter().chain(crate::clip::reg::LANE_PINS).chain(SHAPE) {
        if *t == kind {
            cols.extend(more.iter().copied().filter(|c| have.iter().any(|h| h == c)));
        }
    }
    let mut out = vec![format!("SELECT {} FROM {kind} WHERE id=?1", cols.join(","))];
    for (v, owner, parent) in PIN_VERTICES {
        if *parent == kind && has_table(db, v)? {
            out.push(format!("SELECT * FROM {v} WHERE {owner}=?1 ORDER BY rowid"));
        }
    }
    Ok(out)
}

/// A hosted element keeps its row when the whole group moves: it cannot tell that the rest stayed.
fn rides(db: &Connection, kind: &str, id: i64) -> Result<bool, Error> {
    Ok(match kind {
        "opening" => true,
        "comp" => db
            .prepare_cached("SELECT count(*) FROM comp WHERE id=?1 AND host_wall IS NOT NULL")?
            .query_row([id], |r| r.get::<_, i64>(0))?
            > 0,
        "railing" => match crate::edge_host::host_of(db, id)? {
            Some((host, h)) => db
                .prepare_cached(
                    "SELECT EXISTS(SELECT 1 FROM group_member r JOIN group_member h ON h.inst=r.inst \
                     WHERE r.kind='railing' AND r.ref=?1 AND h.kind=?2 AND h.ref=?3)",
                )?
                .query_row(rusqlite::params![id, host, h], |r| r.get(0))?,
            None => false,
        },
        _ => false,
    })
}

fn statements(db: &Connection, kinds: &HashSet<&str>) -> Result<HashMap<String, Vec<String>>, Error> {
    kinds.iter().map(|k| Ok((k.to_string(), queries(db, k)?))).collect()
}

impl Guard {
    pub(crate) fn before(&self, db: &Connection, kind: &str) -> Result<Option<Before>, Error> {
        let on = self.on || EVERY_MODEL.load(Ordering::Relaxed);
        if on && self.depth > 0 && exempt(kind) {
            self.all_alike();
        }
        if !on || self.depth > 0 || exempt(kind) || !has_table(db, "group_member")? {
            return Ok(None);
        }
        self.alike.store(false, Ordering::Relaxed);
        let members: Vec<(i64, String, i64)> = db
            .prepare_cached("SELECT inst,kind,ref FROM group_member WHERE inst IS NOT ?1")?
            .query_map([self.open], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;
        if members.is_empty() {
            return Ok(None);
        }
        let sql = statements(db, &members.iter().map(|m| m.1.as_str()).collect())?;
        let mut out = Vec::with_capacity(members.len());
        for (inst, k, id) in &members {
            let row = shape(db, k, *id, &sql)?;
            out.push((*inst, (k.clone(), *id), rides(db, k, *id)?, row));
        }
        let railed: HashSet<i64> = out.iter().filter(|m| m.2 && (m.1).0 == "railing").map(|m| m.0).collect();
        let mut forms = vec![];
        for (inst, k, id) in members.iter().filter(|m| railed.contains(&m.0)) {
            if let Some(f) = Form::of(db, *inst, k, *id)? {
                forms.push((*inst, (k.clone(), *id), f));
            }
        }
        Ok(Some(Before { members: out, forms, alike: self.alike.clone() }))
    }

    /// The refusal of [`check`] before anything is written: `walls` would change, and an instance
    /// that holds one of them has another member that would not.
    pub(crate) fn may_change(&self, db: &Connection, walls: &[i64]) -> Result<(), Error> {
        let on = self.on || EVERY_MODEL.load(Ordering::Relaxed);
        if !on || walls.is_empty() || !has_table(db, "group_member")? {
            return Ok(());
        }
        let insts: HashSet<i64> = {
            let mut st = db.prepare_cached("SELECT inst FROM group_member WHERE kind='wall' AND ref=?1 AND inst IS NOT ?2")?;
            let mut out = HashSet::new();
            for w in walls {
                for i in st.query_map(rusqlite::params![w, self.open], |r| r.get(0))? {
                    out.insert(i?);
                }
            }
            out
        };
        let mut st = db.prepare_cached("SELECT kind,ref FROM group_member WHERE inst=?1")?;
        for i in insts {
            let rest: Vec<(String, i64)> = st.query_map([i], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
            for (kind, id) in rest {
                if !(kind == "wall" && walls.contains(&id)) && !rides(db, &kind, id)? {
                    return Err(Error::Invalid(GROUP_MEMBER_MSG.into()));
                }
            }
        }
        Ok(())
    }

    /// The compound under way changes every instance alike: its end is not compared.
    pub(crate) fn all_alike(&self) {
        self.alike.store(true, Ordering::Relaxed);
    }
}

/// Refuses when some member of an instance changed while another that would move with it did not.
pub(crate) fn check(db: &Connection, before: Option<Before>) -> Result<(), Error> {
    let Some(Before { members, forms, alike }) = before else {
        return Ok(());
    };
    if alike.load(Ordering::Relaxed) {
        return Ok(());
    }
    let sql = statements(db, &members.iter().map(|m| (m.1).0.as_str()).collect())?;
    // an instance of hosted elements only has no one else to tell by
    let anchored: HashSet<i64> = members.iter().filter(|m| !m.2).map(|m| m.0).collect();
    let mut reformed = HashSet::new();
    for (inst, key, was) in &forms {
        if Form::of(db, *inst, &key.0, key.1)?.is_some_and(|now| !now.same(was)) {
            reformed.insert(*inst);
        }
    }
    let (mut changed, mut stayed) = (HashSet::new(), HashSet::new());
    for (inst, key, rides, row) in &members {
        // inside a larger step it has already followed its host
        if *rides && key.0 == "railing" && reformed.contains(inst) {
            stayed.insert(*inst);
        }
        if shape(db, &key.0, key.1, &sql)? != *row {
            changed.insert(*inst);
        } else if !*rides || !anchored.contains(inst) {
            stayed.insert(*inst);
        }
    }
    if changed.intersection(&stayed).next().is_some() {
        return Err(Error::Invalid(GROUP_MEMBER_MSG.into()));
    }
    Ok(())
}

impl Model {
    /// Lone changes of group members are refused from here on.
    pub fn guard_groups(&mut self, on: bool) {
        self.group_guard.on = on;
    }

    /// Group editing of `inst` begins (`None`: it ended).
    pub fn edit_group(&mut self, inst: Option<i64>) {
        self.group_guard.open = inst;
        if let Some(i) = inst {
            // a member resized in the edit no longer shows where a stale row should be
            if let Ok(Some(s)) = crate::groups::shown_anchor(&self.db, i) {
                self.group_guard.shown.insert(i, s);
            }
        }
    }

    pub fn edited_group(&self) -> Option<i64> {
        self.group_guard.open
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_type_of_every_element_kind_is_compared() {
        let m = Model::open(":memory:").unwrap();
        let mut seen = 0;
        for kind in crate::TypeKind::ALL {
            for (table, col) in kind.user_tables() {
                let q = queries(&m.db, table).unwrap();
                let first = q.first().unwrap_or_else(|| panic!("no table {table}"));
                assert!(first.contains(&format!(",{col}")), "{table}.{col}: {first}");
                seen += 1;
            }
        }
        assert!(seen > 15, "{seen}");
        assert!(queries(&m.db, "mep_run").unwrap()[0].contains(",system"));
    }
}
