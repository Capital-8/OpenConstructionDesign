// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! No path changes the shape or place of one group member alone: every command ends in `Model::op`
//! or `Model::compound`, and both compare the members before and after.

use crate::groups::{has_table, table_cols, PIN_TABLES, PIN_VERTICES};
use crate::{Error, Model};
use rusqlite::{types::Value, Connection};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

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
}

/// Shape and type columns beside the ones a pin holds.
const SHAPE: &[(&str, &[&str])] = &[
    ("wall", &["height", "wtype", "offset0"]),
    ("opening", &["width", "height", "sill", "kind", "swing_side", "swing_hinge"]),
    ("col", &["mtype", "top_level", "top_offset"]),
    ("beam", &["mtype"]),
    ("comp", &["ctype", "z"]),
    ("slab", &["stype"]),
    ("ceiling", &["stype"]),
];

/// Writes that are not a person changing one element: they reach every element of a level or a type.
fn exempt(kind: &str) -> bool {
    kind.starts_with("wall_group")
        || kind.contains("import")
        || kind.contains("merge")
        || kind.ends_with("_type_edit")
        || matches!(kind, "level_edit" | "wall_type_layers_set" | "material_replace" | "purge_unused" | "comp_family_edit" | "member_type_set")
}

type Key = (String, i64);

pub(crate) struct Before(Vec<(i64, Key, bool, Vec<Vec<Value>>)>);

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
        _ => false,
    })
}

fn statements(db: &Connection, kinds: &HashSet<&str>) -> Result<HashMap<String, Vec<String>>, Error> {
    kinds.iter().map(|k| Ok((k.to_string(), queries(db, k)?))).collect()
}

impl Guard {
    pub(crate) fn before(&self, db: &Connection, kind: &str) -> Result<Option<Before>, Error> {
        let on = self.on || EVERY_MODEL.load(Ordering::Relaxed);
        if !on || self.depth > 0 || exempt(kind) || !has_table(db, "group_member")? {
            return Ok(None);
        }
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
        Ok(Some(Before(out)))
    }
}

/// Refuses when some member of an instance changed while another that would move with it did not.
pub(crate) fn check(db: &Connection, before: Option<Before>) -> Result<(), Error> {
    let Some(Before(members)) = before else {
        return Ok(());
    };
    let sql = statements(db, &members.iter().map(|m| (m.1).0.as_str()).collect())?;
    // an instance of hosted elements only has no one else to tell by
    let anchored: HashSet<i64> = members.iter().filter(|m| !m.2).map(|m| m.0).collect();
    let (mut changed, mut stayed) = (HashSet::new(), HashSet::new());
    for (inst, key, rides, row) in &members {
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
