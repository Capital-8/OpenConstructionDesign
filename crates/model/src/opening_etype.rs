// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The type of a door or window on its opening row (schema 61, additive): `opening.etype` refers
//! to an `elem_type` row of kind door or window, as stairs and ramps refer to theirs; the type row
//! also keeps the material and the prefix of its marks (`D`, `W`). NULL is an untyped opening,
//! which every file made before the column holds. A component fill keeps its own type as well.

use rusqlite::types::Value;
use rusqlite::{params, Connection, OptionalExtension};

use crate::ops::Inv;
use crate::{Error, Model};

pub(crate) fn migrate(db: &Connection) -> Result<(), Error> {
    for (t, c, ty) in [("opening", "etype", "INTEGER"), ("elem_type", "material", "TEXT"), ("elem_type", "mark", "TEXT")] {
        let n: i64 = db.query_row(
            "SELECT count(*) FROM pragma_table_info(?1) WHERE name=?2",
            [t, c],
            |r| r.get(0),
        )?;
        if n == 0 {
            db.execute_batch(&format!("ALTER TABLE {t} ADD COLUMN {c} {ty}"))?;
        }
    }
    Ok(())
}

/// A door or window type as an opening carries it.
#[derive(Clone, Debug, PartialEq)]
pub struct DoorWindowType {
    pub id: i64,
    /// "door" or "window".
    pub kind: String,
    pub name: String,
    pub material: Option<String>,
    /// Prefix of the marks of its openings: the type's own, else D for doors and W for windows.
    pub prefix: String,
}

/// What a door or window type is made from: the library entry or a model type.
#[derive(Clone, Debug, PartialEq)]
pub struct DoorWindowTypeSpec {
    pub kind: String,
    pub name: String,
    pub material: Option<String>,
    pub prefix: Option<String>,
}

/// Mark prefix of an opening kind without a type of its own.
pub fn default_mark_prefix(kind: &str) -> &'static str {
    if kind == "door" {
        "D"
    } else {
        "W"
    }
}

fn kind_ok(kind: &str) -> Result<&'static str, Error> {
    match kind {
        "door" => Ok("door"),
        "window" => Ok("window"),
        _ => Err(Error::Invalid(format!("a {kind} opening has no door or window type"))),
    }
}

/// Type `s` (made when new; an existing type of that name keeps its values). Returns the id and
/// whether the row is new.
pub fn put_door_window_type(db: &Connection, s: &DoorWindowTypeSpec) -> Result<(i64, bool), Error> {
    let kind = kind_ok(&s.kind)?;
    let name = s.name.trim();
    if name.is_empty() {
        return Err(Error::Invalid("a type needs a name".into()));
    }
    let clean = |v: &Option<String>| v.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
    let n = db
        .prepare_cached("INSERT OR IGNORE INTO elem_type(kind, name, material, mark) VALUES (?1, ?2, ?3, ?4)")?
        .execute(params![kind, name, clean(&s.material), clean(&s.prefix)])?;
    let id = db
        .prepare_cached("SELECT id FROM elem_type WHERE kind=?1 AND name=?2")?
        .query_row(params![kind, name], |r| r.get(0))?;
    Ok((id, n > 0))
}

/// Gives opening `id` the type `ty` (`None`: untyped); the type must be of the opening's kind.
pub fn put_door_window_type_of(db: &Connection, id: i64, ty: Option<i64>) -> Result<(), Error> {
    let kind: String = db
        .prepare_cached("SELECT kind FROM opening WHERE id=?1")?
        .query_row([id], |r| r.get(0))
        .optional()?
        .ok_or_else(|| Error::Invalid(format!("no opening {id}")))?;
    if let Some(t) = ty {
        let k: String = db
            .prepare_cached("SELECT kind FROM elem_type WHERE id=?1")?
            .query_row([t], |r| r.get(0))
            .optional()?
            .ok_or_else(|| Error::Invalid(format!("no such type {t}")))?;
        if k != kind {
            return Err(Error::Invalid(format!("type {t} is a {k} type, not a {kind} type")));
        }
    }
    db.prepare_cached("UPDATE opening SET etype=?2 WHERE id=?1")?.execute(params![id, ty])?;
    Ok(())
}

/// Inside an operation: opening `id` takes the type `s` (made when new). Returns the inverse
/// that drops a new type row; the caller restores the opening row itself.
pub(crate) fn link(db: &Connection, id: i64, s: &DoorWindowTypeSpec) -> Result<Inv, Error> {
    let (ty, new) = put_door_window_type(db, s)?;
    put_door_window_type_of(db, id, Some(ty))?;
    Ok(if new { Inv::default().delete("elem_type", "id", ty) } else { Inv::default() })
}

/// Inside an operation: opening `id` takes the type named as its component type `ctype`.
pub(crate) fn link_comp_type(db: &Connection, id: i64, ctype: i64) -> Result<Inv, Error> {
    let kind: String = db.query_row("SELECT kind FROM opening WHERE id=?1", [id], |r| r.get(0))?;
    let name: Option<String> =
        db.query_row("SELECT name FROM comp_type WHERE id=?1", [ctype], |r| r.get(0)).optional()?;
    match (kind_ok(&kind), name) {
        (Ok(k), Some(name)) => link(db, id, &DoorWindowTypeSpec { kind: k.into(), name, material: None, prefix: None }),
        _ => Ok(Inv::default()),
    }
}

/// The next free mark `prefix`N over the marks of all openings.
fn next_mark(db: &Connection, prefix: &str) -> Result<String, Error> {
    let mut st = db.prepare("SELECT value FROM prop WHERE kind='opening' AND key='mark'")?;
    let marks: Vec<Value> = st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let top = marks
        .iter()
        .filter_map(|v| match v {
            Value::Text(t) => t.strip_prefix(prefix)?.parse::<u32>().ok(),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    Ok(format!("{prefix}{}", top + 1))
}

impl Model {
    /// The door or window type opening `id` carries, if any.
    pub fn door_window_type(&self, id: i64) -> Result<Option<DoorWindowType>, Error> {
        Ok(self
            .db
            .query_row(
                "SELECT t.id, t.kind, t.name, t.material, t.mark FROM opening o \
                 JOIN elem_type t ON t.id=o.etype WHERE o.id=?1",
                [id],
                |r| {
                    let kind: String = r.get(1)?;
                    let prefix: Option<String> = r.get(4)?;
                    Ok(DoorWindowType {
                        id: r.get(0)?,
                        prefix: prefix.unwrap_or_else(|| default_mark_prefix(&kind).to_string()),
                        kind,
                        name: r.get(2)?,
                        material: r.get(3)?,
                    })
                },
            )
            .optional()?)
    }

    /// Mark prefix of opening `id`: its type's, else that of its kind.
    pub fn opening_mark_prefix(&self, id: i64) -> Result<String, Error> {
        if let Some(t) = self.door_window_type(id)? {
            return Ok(t.prefix);
        }
        let kind: String = self.db.query_row("SELECT kind FROM opening WHERE id=?1", [id], |r| r.get(0))?;
        Ok(default_mark_prefix(&kind).to_string())
    }

    /// Gives each opening its type (made when new) in one operation; an opening without a mark
    /// gets the next free mark of the type's prefix (D1, W1, ...).
    pub fn type_openings(&mut self, items: &[(i64, DoorWindowTypeSpec)]) -> Result<(), Error> {
        if items.is_empty() {
            return Ok(());
        }
        self.op("opening_type_set", |db| {
            let mut inv = Inv::default();
            for (id, s) in items {
                let mark = Inv::default()
                    .sql(
                        "DELETE FROM prop WHERE kind='opening' AND ref=?1 AND key='mark'",
                        vec![Value::Integer(*id)],
                    )
                    .restore_where(db, "prop", "kind='opening' AND ref=?1 AND key='mark'", &[Value::Integer(*id)])?;
                let row = Inv::default().restore(db, "opening", "id", *id)?;
                let made = link(db, *id, s)?;
                let has: i64 = db.query_row(
                    "SELECT count(*) FROM prop WHERE kind='opening' AND ref=?1 AND key='mark'",
                    [id],
                    |r| r.get(0),
                )?;
                if has == 0 {
                    let prefix = s
                        .prefix
                        .as_deref()
                        .map(str::trim)
                        .filter(|p| !p.is_empty())
                        .unwrap_or(default_mark_prefix(&s.kind))
                        .to_string();
                    db.execute(
                        "INSERT INTO prop(kind,ref,key,value,unit) VALUES ('opening',?1,'mark',?2,'')",
                        params![id, next_mark(db, &prefix)?],
                    )?;
                }
                // undone last to first: this opening's rows go back before an earlier type row is dropped
                inv = mark.then(row).then(made).then(inv);
            }
            let first = items[0].0;
            Ok(((), first, inv))
        })
    }
}

#[cfg(test)]
#[path = "opening_etype_tests.rs"]
mod tests;
