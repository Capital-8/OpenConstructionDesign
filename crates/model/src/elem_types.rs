// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Types of stairs, railings and curtain walls: a named type shared by many elements, as wall and
//! slab types are (their layered tables stay as they are). One table `elem_type(kind, name)`,
//! one nullable column `etype` on each typed element table; a type belongs to one kind.
//! The IFC type objects (IfcStairType, IfcRailingType, IfcCurtainWallType) are made from it.

use rusqlite::{params, Connection, OptionalExtension};

use crate::ops::Inv;
use crate::{Error, Model};

/// Element tables that carry a type; the table name is the kind.
pub const KINDS: [&str; 7] = ["stair", "railing", "curtain_wall", "ramp", "iso_footing", "strip_footing", "raft"];

/// A type with the number of elements of it.
#[derive(Clone, Debug, PartialEq)]
pub struct ElemType {
    pub id: i64,
    pub kind: String,
    pub name: String,
    pub count: usize,
}

fn kind_ok(kind: &str) -> Result<&'static str, Error> {
    KINDS
        .iter()
        .copied()
        .find(|k| *k == kind)
        .ok_or_else(|| Error::Invalid(format!("no types for {kind}; kinds: {}", KINDS.join(", "))))
}

pub(crate) fn migrate(db: &Connection) -> Result<(), Error> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS elem_type(id INTEGER PRIMARY KEY, kind TEXT NOT NULL,
            name TEXT NOT NULL, UNIQUE(kind, name));",
    )?;
    for t in KINDS {
        let n: i64 = db.query_row(
            "SELECT count(*) FROM pragma_table_info(?1) WHERE name='etype'",
            [t],
            |r| r.get(0),
        )?;
        if n == 0 {
            db.execute_batch(&format!("ALTER TABLE {t} ADD COLUMN etype INTEGER"))?;
        }
    }
    Ok(())
}

/// Type `name` of `kind`, made when new. Used by importers that hold a bare connection.
pub fn put_elem_type(db: &Connection, kind: &str, name: &str) -> Result<i64, Error> {
    let kind = kind_ok(kind)?;
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Invalid("a type needs a name".into()));
    }
    db.prepare_cached("INSERT OR IGNORE INTO elem_type(kind, name) VALUES (?1, ?2)")?
        .execute(params![kind, name])?;
    Ok(db
        .prepare_cached("SELECT id FROM elem_type WHERE kind=?1 AND name=?2")?
        .query_row(params![kind, name], |r| r.get(0))?)
}

/// Gives element `id` of `kind` the type `ty` (`None`: no type).
pub fn put_elem_type_of(db: &Connection, kind: &str, id: i64, ty: Option<i64>) -> Result<(), Error> {
    let kind = kind_ok(kind)?;
    if let Some(t) = ty {
        let k: Option<String> = db
            .prepare_cached("SELECT kind FROM elem_type WHERE id=?1")?
            .query_row([t], |r| r.get(0))
            .optional()?;
        match k {
            None => return Err(Error::Invalid(format!("no such type {t}"))),
            Some(k) if k != kind => {
                return Err(Error::Invalid(format!("type {t} is a {k} type, not a {kind} type")))
            }
            _ => {}
        }
    }
    if db.prepare_cached(&format!("UPDATE {kind} SET etype=?1 WHERE id=?2"))?.execute(params![ty, id])? == 0 {
        return Err(Error::Invalid(format!("no such {kind} {id}")));
    }
    Ok(())
}

impl Model {
    /// Type `name` of `kind` (stair, railing, curtain_wall, ramp, iso_footing, strip_footing, raft); the existing one when the name is taken.
    pub fn elem_type_add(&mut self, kind: &str, name: &str) -> Result<i64, Error> {
        kind_ok(kind)?;
        self.op("elem_type_add", |db| {
            let before: i64 = db.query_row("SELECT count(*) FROM elem_type", [], |r| r.get(0))?;
            let id = put_elem_type(db, kind, name)?;
            let inv = if db.query_row("SELECT count(*) FROM elem_type", [], |r| r.get::<_, i64>(0))? > before {
                Inv::default().delete("elem_type", "id", id)
            } else {
                Inv::default()
            };
            Ok((id, id, inv))
        })
    }

    /// Renames a type; the new name must be free within its kind.
    pub fn elem_type_rename(&mut self, ty: i64, name: &str) -> Result<(), Error> {
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err(Error::Invalid("a type needs a name".into()));
        }
        self.op("elem_type_rename", |db| {
            let inv = Inv::default().restore(db, "elem_type", "id", ty)?;
            let kind: String = db
                .query_row("SELECT kind FROM elem_type WHERE id=?1", [ty], |r| r.get(0))
                .optional()?
                .ok_or_else(|| Error::Invalid(format!("no such type {ty}")))?;
            let taken: Option<i64> = db
                .query_row(
                    "SELECT id FROM elem_type WHERE kind=?1 AND name=?2 AND id<>?3",
                    params![kind, name, ty],
                    |r| r.get(0),
                )
                .optional()?;
            if taken.is_some() {
                return Err(Error::Invalid(format!("a {kind} type named {name} exists")));
            }
            db.execute("UPDATE elem_type SET name=?2 WHERE id=?1", params![ty, name])?;
            Ok(((), ty, inv))
        })
    }

    /// What winders of a new stair of type `ty` start with: the walking line from the inner side
    /// and the least going there, m.
    pub fn stair_type_wind(&self, ty: i64) -> Result<(Option<f64>, Option<f64>), Error> {
        let q = "SELECT wind_walk, wind_inner FROM elem_type WHERE id=?1 AND kind='stair'";
        let v = self.db.query_row(q, [ty], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        v.ok_or_else(|| Error::Invalid(format!("no such stair type {ty}")))
    }

    /// Sets what [`Self::stair_type_wind`] gives; stairs already drawn keep their own.
    pub fn set_stair_type_wind(&mut self, ty: i64, walk: Option<f64>, inner: Option<f64>) -> Result<(), Error> {
        let fits = |v: Option<f64>| v.is_none_or(|v| v.is_finite() && v > 0.0);
        if !fits(walk) || !fits(inner) {
            return Err(Error::Invalid("the sizes of winders are above 0".into()));
        }
        self.stair_type_wind(ty)?;
        self.op("elem_type_wind", |db| {
            let inv = Inv::default().restore(db, "elem_type", "id", ty)?;
            db.execute("UPDATE elem_type SET wind_walk=?2, wind_inner=?3 WHERE id=?1", params![ty, walk, inner])?;
            Ok(((), ty, inv))
        })
    }

    /// Sets (or with `None` clears) the type of one element.
    pub fn set_elem_type(&mut self, kind: &str, id: i64, ty: Option<i64>) -> Result<(), Error> {
        let kind = kind_ok(kind)?;
        self.op("elem_type_set", |db| {
            let inv = Inv::default().restore(db, kind, "id", id)?;
            put_elem_type_of(db, kind, id, ty)?;
            Ok(((), id, inv))
        })
    }

    /// Types of `kind` with their element counts, by name.
    pub fn elem_types(&self, kind: &str) -> Result<Vec<ElemType>, Error> {
        let kind = kind_ok(kind)?;
        let mut q = self.db.prepare(&format!(
            "SELECT t.id, t.name, (SELECT count(*) FROM {kind} e WHERE e.etype=t.id) \
             FROM elem_type t WHERE t.kind=?1 ORDER BY t.name, t.id"
        ))?;
        let rows = q.query_map([kind], |r| {
            Ok(ElemType {
                id: r.get(0)?,
                kind: kind.to_string(),
                name: r.get(1)?,
                count: r.get::<_, i64>(2)? as usize,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Type of one element.
    pub fn elem_type_of(&self, kind: &str, id: i64) -> Result<Option<ElemType>, Error> {
        let kind = kind_ok(kind)?;
        let ty: Option<i64> = self
            .db
            .query_row(&format!("SELECT etype FROM {kind} WHERE id=?1"), [id], |r| r.get(0))
            .optional()?
            .flatten();
        Ok(match ty {
            Some(t) => self.elem_types(kind)?.into_iter().find(|x| x.id == t),
            None => None,
        })
    }

    /// Elements (ids) of a type.
    pub fn elem_type_members(&self, ty: i64) -> Result<Vec<i64>, Error> {
        let kind: Option<String> = self
            .db
            .query_row("SELECT kind FROM elem_type WHERE id=?1", [ty], |r| r.get(0))
            .optional()?;
        let Some(kind) = kind else { return Ok(vec![]) };
        let kind = kind_ok(&kind)?;
        let mut q = self.db.prepare(&format!("SELECT id FROM {kind} WHERE etype=?1 ORDER BY id"))?;
        let v = q.query_map([ty], |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()?;
        Ok(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_are_per_kind_named_and_counted() {
        let mut m = Model::open(":memory:").unwrap();
        let a = m.elem_type_add("stair", "Egress").unwrap();
        assert_eq!(m.elem_type_add("stair", " Egress ").unwrap(), a, "same name, same type");
        let b = m.elem_type_add("railing", "Egress").unwrap();
        assert_ne!(a, b, "a name is free in every kind");
        assert!(m.elem_type_add("wall", "x").is_err());
        assert!(m.elem_type_add("stair", " ").is_err());
        let lv = m.add_level("L1", 0.0).unwrap();
        let l2 = m.add_level("L2", 3.0).unwrap();
        let st = m.add_stair(&crate::StairSpec::straight(lv, l2, (0.0, 0.0), 0.0)).unwrap();
        assert!(m.set_elem_type("stair", st, Some(b)).is_err(), "a railing type on a stair");
        assert!(m.set_elem_type("stair", 99, Some(a)).is_err(), "no such stair");
        m.set_elem_type("stair", st, Some(a)).unwrap();
        assert_eq!(m.elem_type_members(a).unwrap(), vec![st]);
        assert_eq!(m.elem_type_of("stair", st).unwrap().unwrap().name, "Egress");
        m.undo().unwrap();
        assert!(m.elem_type_of("stair", st).unwrap().is_none());
        m.set_elem_type("stair", st, Some(a)).unwrap();
        m.elem_type_rename(a, "Main").unwrap();
        assert_eq!(m.elem_types("stair").unwrap()[0].name, "Main");
        assert_eq!(m.elem_types("stair").unwrap()[0].count, 1);
        m.undo().unwrap();
        assert_eq!(m.elem_types("stair").unwrap()[0].name, "Egress");
    }

    #[test]
    fn a_stair_type_holds_the_start_of_its_winders() {
        let mut m = Model::open(":memory:").unwrap();
        let t = m.elem_type_add("stair", "A").unwrap();
        let rail = m.elem_type_add("railing", "A").unwrap();
        assert_eq!(m.stair_type_wind(t).unwrap(), (None, None));
        m.set_stair_type_wind(t, Some(0.5), Some(0.1)).unwrap();
        assert!(m.set_stair_type_wind(t, Some(0.0), None).is_err());
        assert!(m.set_stair_type_wind(t, None, Some(f64::NAN)).is_err());
        assert!(m.set_stair_type_wind(rail, Some(0.5), None).is_err(), "a railing has no winders");
        m.elem_type_rename(t, "B").unwrap();
        let copy = m.duplicate_type_ref(crate::TypeRef::new(crate::TypeKind::Stair, t), "C").unwrap().id;
        for id in [t, copy] {
            assert_eq!(m.stair_type_wind(id).unwrap(), (Some(0.5), Some(0.1)));
        }
        m.undo().unwrap();
        m.undo().unwrap();
        m.undo().unwrap();
        assert_eq!(m.stair_type_wind(t).unwrap(), (None, None));
        m.set_stair_type_wind(t, Some(0.5), Some(0.1)).unwrap();
        assert_eq!(m.stair_type_wind(t).unwrap(), (Some(0.5), Some(0.1)));
    }

    #[test]
    fn an_edited_element_keeps_its_type() {
        let mut m = Model::open(":memory:").unwrap();
        let lv = m.add_level("L1", 0.0).unwrap();
        let l2 = m.add_level("L2", 3.0).unwrap();
        let mid = m.add_level("Mid", 0.5).unwrap();
        let mut stair = crate::StairSpec::straight(lv, l2, (0.0, 0.0), 0.0);
        let mut ramp = crate::RampSpec::new(lv, Some(mid), vec![(0.0, 9.0), (6.0, 9.0)]);
        let mut pad = crate::FootingSpec {
            level: lv,
            column: None,
            at: (20.0, 0.0),
            rotation: 0.0,
            round: false,
            steps: vec![crate::FootingStep { w: 1.8, l: 1.8, h: 0.3 }],
            top_offset: 0.0,
            material: "concrete".into(),
        };
        let mut strip = crate::StripFootingSpec {
            level: lv,
            wall: None,
            a: (30.0, 0.0),
            b: (36.0, 0.0),
            bulge: 0.0,
            width: 0.6,
            depth: 0.4,
            ecc: 0.0,
            top_offset: 0.0,
            material: "concrete".into(),
        };
        let mut raft = crate::RaftSpec {
            level: lv,
            ring: vec![(40.0, 0.0), (46.0, 0.0), (46.0, 5.0), (40.0, 5.0)],
            thickness: 0.3,
            edge_width: 0.0,
            edge_depth: 0.0,
            top_offset: 0.0,
            material: "concrete".into(),
        };
        let path = crate::RailingHost::Path(vec![(0.0, 17.0, 0.0), (4.0, 17.0, 0.0)]);
        let mut rail = crate::RailingSpec::new(lv, path);
        let ids = [
            ("stair", m.add_stair(&stair).unwrap()),
            ("ramp", m.add_ramp(&ramp).unwrap()),
            ("iso_footing", m.add_footing(&pad).unwrap()),
            ("strip_footing", m.add_strip_footings(std::slice::from_ref(&strip)).unwrap()[0]),
            ("raft", m.add_raft(&raft).unwrap()),
            ("railing", m.add_railing(&rail).unwrap()),
        ];
        for (k, id) in ids {
            let ty = m.elem_type_add(k, "A").unwrap();
            m.set_elem_type(k, id, Some(ty)).unwrap();
        }
        stair.width += 0.1;
        m.update_stair(ids[0].1, &stair).unwrap();
        ramp.width += 0.1;
        m.update_ramp(ids[1].1, &ramp).unwrap();
        pad.top_offset -= 0.1;
        m.update_footing(ids[2].1, &pad).unwrap();
        strip.width += 0.1;
        m.update_strip_footing(ids[3].1, &strip).unwrap();
        raft.thickness += 0.1;
        m.update_raft(ids[4].1, &raft).unwrap();
        // the way an import writes a railing again
        rail.height += 0.1;
        crate::put_railing(&m.db, &rail, Some(ids[5].1)).unwrap();
        for (k, id) in ids {
            let t = m.elem_type_of(k, id).unwrap();
            assert_eq!(t.map(|t| t.name).as_deref(), Some("A"), "{k}");
        }
    }
}
