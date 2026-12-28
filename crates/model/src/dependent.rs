// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Dependent views of a plan: a name and a crop region of their own. Everything else (scale,
//! range, graphics, dimensions, tags and notes) is the plan's, so an edit in one shows in all.

use rusqlite::{params, Connection, OptionalExtension};

use crate::drawq::MIN_CROP;
use crate::ops::Inv;
use crate::sheets::ViewportDef;
use crate::{Error, Model, ViewRef};

#[derive(Clone, Debug, PartialEq)]
pub struct DependentView {
    pub id: i64,
    pub level: i64,
    pub name: String,
    /// [x0, y0, x1, y1] in the plan, m.
    pub crop: [f64; 4],
}

fn read(db: &Connection, id: i64) -> Result<DependentView, Error> {
    db.query_row("SELECT level,name,x0,y0,x1,y1 FROM dependent_view WHERE id=?1", [id], |r| {
        Ok(DependentView {
            id,
            level: r.get(0)?,
            name: r.get(1)?,
            crop: [r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?],
        })
    })
    .optional()?
    .ok_or_else(|| Error::Invalid(format!("no such dependent view {id}")))
}

fn checked_crop(c: [f64; 4]) -> Result<[f64; 4], Error> {
    let b = [c[0].min(c[2]), c[1].min(c[3]), c[0].max(c[2]), c[1].max(c[3])];
    if !c.iter().all(|x| x.is_finite()) || b[2] - b[0] < MIN_CROP || b[3] - b[1] < MIN_CROP {
        return Err(Error::Invalid("a crop region is a box at least 0.1 m a side".into()));
    }
    Ok(b)
}

/// The name as stored; refused when empty or taken by another dependent view of the plan.
fn checked_name(db: &Connection, level: i64, name: &str, id: Option<i64>) -> Result<String, Error> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Invalid("a view needs a name".into()));
    }
    let taken: i64 = db.query_row(
        "SELECT count(*) FROM dependent_view WHERE level=?1 AND name=?2 AND id<>?3",
        params![level, name, id.unwrap_or(-1)],
        |r| r.get(0),
    )?;
    if taken > 0 {
        return Err(Error::Invalid(format!("the plan already has a dependent view '{name}'")));
    }
    Ok(name.to_string())
}

impl Model {
    /// The dependent views of a plan, or of every plan, in the order they were made.
    pub fn dependent_views(&self, level: Option<i64>) -> Result<Vec<DependentView>, Error> {
        let mut st = self
            .db
            .prepare_cached("SELECT id FROM dependent_view WHERE ?1 IS NULL OR level=?1 ORDER BY level, id")?;
        let ids = st.query_map([level], |r| r.get::<_, i64>(0))?.collect::<Result<Vec<_>, _>>()?;
        ids.into_iter().map(|id| read(&self.db, id)).collect()
    }

    pub fn dependent_view(&self, id: i64) -> Result<DependentView, Error> {
        read(&self.db, id)
    }

    pub fn add_dependent_view(&mut self, level: i64, name: &str, crop: [f64; 4]) -> Result<i64, Error> {
        self.op("dependent_view_add", |db| {
            let n: i64 = db.query_row("SELECT count(*) FROM level WHERE id=?1", [level], |r| r.get(0))?;
            if n == 0 {
                return Err(Error::Invalid(format!("no such level {level}")));
            }
            let (name, c) = (checked_name(db, level, name, None)?, checked_crop(crop)?);
            db.execute(
                "INSERT INTO dependent_view(level,name,x0,y0,x1,y1) VALUES (?1,?2,?3,?4,?5,?6)",
                params![level, name, c[0], c[1], c[2], c[3]],
            )?;
            let id = db.last_insert_rowid();
            Ok((id, id, Inv::default().delete("dependent_view", "id", id)))
        })
    }

    /// Name and crop region of a dependent view. Its viewports on sheets take the new region,
    /// and the new name where they carried the old one, in the same undo step.
    pub fn edit_dependent_view(&mut self, id: i64, name: &str, crop: [f64; 4]) -> Result<(), Error> {
        self.op("dependent_view_edit", |db| {
            let old = read(db, id)?;
            let (name, c) = (checked_name(db, old.level, name, Some(id))?, checked_crop(crop)?);
            let inv = Inv::default()
                .restore(db, "dependent_view", "id", id)?
                .restore(db, "viewport", "dependent", id)?;
            db.execute(
                "UPDATE dependent_view SET name=?2,x0=?3,y0=?4,x1=?5,y1=?6 WHERE id=?1",
                params![id, name, c[0], c[1], c[2], c[3]],
            )?;
            if c != old.crop {
                db.execute(
                    "UPDATE viewport SET cx0=?2,cy0=?3,cx1=?4,cy1=?5 WHERE dependent=?1",
                    params![id, c[0], c[1], c[2], c[3]],
                )?;
            }
            db.execute(
                "UPDATE viewport SET title=?2 WHERE dependent=?1 AND title=?3",
                params![id, name, old.name],
            )?;
            Ok(((), id, inv))
        })
    }

    /// Removes a dependent view and its viewports on sheets, one undo step; the plan stays.
    pub fn delete_dependent_view(&mut self, id: i64) -> Result<(), Error> {
        self.op("dependent_view_delete", |db| {
            read(db, id)?;
            let inv = Inv::default().restore(db, "dependent_view", "id", id)?;
            let inv = inv.then(crate::sheets::drop_viewports(db, "dependent", id)?);
            db.execute("DELETE FROM dependent_view WHERE id=?1", [id])?;
            Ok(((), id, inv))
        })
    }

    /// Puts dependent view `id` on a sheet: `v` gives the sheet, place, scale and title, the
    /// view and its region come from the dependent view.
    pub fn add_dependent_viewport(&mut self, id: i64, v: &ViewportDef) -> Result<i64, Error> {
        self.op("dependent_view_place", |db| {
            let d = read(db, id)?;
            let cut = match v.view {
                ViewRef::Plan { cut, .. } => cut,
                _ => crate::DEFAULT_CUT,
            };
            let v = ViewportDef { view: ViewRef::Plan { level: d.level, cut }, crop: Some(d.crop), ..v.clone() };
            let vp = crate::sheets::insert_viewport(db, &v)?;
            db.execute("UPDATE viewport SET dependent=?2 WHERE id=?1", [vp, id])?;
            Ok((vp, vp, Inv::default().delete("viewport", "id", vp)))
        })
    }

    /// The dependent view a viewport shows, if it was placed from one.
    pub fn viewport_dependent(&self, viewport: i64) -> Result<Option<i64>, Error> {
        let row: Option<Option<i64>> = self.db.query_row("SELECT dependent FROM viewport WHERE id=?1", [viewport], |r| r.get(0)).optional()?;
        Ok(row.flatten())
    }

    /// The sheets a dependent view stands on: (viewport, sheet).
    pub fn dependent_placements(&self, id: i64) -> Result<Vec<(i64, i64)>, Error> {
        let mut st = self.db.prepare_cached("SELECT id, sheet FROM viewport WHERE dependent=?1 ORDER BY id")?;
        let v = st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        Ok(v)
    }

    /// Sheet `sheet` has the plan of `level` cropped to `crop` from a dependent view: the plan's
    /// own crop region does not limit it. For callers that have the definition and not the row.
    pub fn is_dependent_crop(&self, sheet: i64, level: i64, crop: [f64; 4]) -> Result<bool, Error> {
        Ok(self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM viewport WHERE dependent IS NOT NULL AND sheet=?1 AND level=?2
                AND cx0=?3 AND cy0=?4 AND cx1=?5 AND cy1=?6)",
            params![sheet, level, crop[0], crop[1], crop[2], crop[3]],
            |r| r.get(0),
        )?)
    }
}

#[cfg(test)]
mod tests {
    use crate::sheets::{SheetDef, ViewportDef};
    use crate::{Model, ViewRef, DEFAULT_CUT};

    fn setup() -> (Model, i64, i64, ViewportDef) {
        let mut m = Model::open(":memory:").unwrap();
        let l = m.add_level("L1", 0.0).unwrap();
        let s = m.add_sheet(&SheetDef::new("A-101", "Plan")).unwrap();
        let view = ViewRef::Plan { level: l, cut: DEFAULT_CUT };
        let v = ViewportDef { sheet: s, view, scale: 50.0, center: (100.0, 100.0), crop: None, title: "West".into() };
        (m, l, s, v)
    }

    #[test]
    fn a_dependent_view_keeps_its_region_on_the_sheet_in_step() {
        let (mut m, l, s, v) = setup();
        let west = m.add_dependent_view(l, " West ", [5.0, 6.0, 0.0, 0.0]).unwrap();
        assert_eq!(m.dependent_view(west).unwrap().crop, [0.0, 0.0, 5.0, 6.0], "corners in any order");
        let vp = m.add_dependent_viewport(west, &v).unwrap();
        assert_eq!(m.viewport(vp).unwrap().crop, Some([0.0, 0.0, 5.0, 6.0]));
        assert_eq!(m.dependent_placements(west).unwrap(), vec![(vp, s)]);
        assert_eq!(m.viewport_dependent(vp).unwrap(), Some(west));

        m.edit_dependent_view(west, "Wing A", [0.0, 0.0, 7.0, 6.0]).unwrap();
        let now = m.viewport(vp).unwrap();
        assert_eq!((now.crop, now.title.as_str()), (Some([0.0, 0.0, 7.0, 6.0]), "Wing A"));
        m.undo().unwrap();
        let back = m.viewport(vp).unwrap();
        assert_eq!((back.crop, back.title.as_str()), (Some([0.0, 0.0, 5.0, 6.0]), "West"), "one undo step");
        assert_eq!(m.dependent_view(west).unwrap().name, "West");
    }

    #[test]
    fn deleting_a_dependent_view_or_its_level_takes_its_viewports_and_undo_brings_them_back() {
        let (mut m, l, _, v) = setup();
        let west = m.add_dependent_view(l, "West", [0.0, 0.0, 5.0, 6.0]).unwrap();
        let vp = m.add_dependent_viewport(west, &v).unwrap();
        m.delete_dependent_view(west).unwrap();
        assert!(m.viewport(vp).is_err() && m.dependent_views(None).unwrap().is_empty());
        m.undo().unwrap();
        assert_eq!(m.dependent_placements(west).unwrap().len(), 1);

        m.delete_level(l).unwrap();
        assert!(m.dependent_views(None).unwrap().is_empty());
        m.undo().unwrap();
        assert_eq!(m.dependent_views(Some(l)).unwrap().len(), 1);
        assert_eq!(m.dependent_placements(west).unwrap().len(), 1);
    }

    #[test]
    fn a_taken_name_and_a_region_without_size_are_refused() {
        let (mut m, l, _, _) = setup();
        let c = [0.0, 0.0, 5.0, 6.0];
        m.add_dependent_view(l, "West", c).unwrap();
        assert!(m.add_dependent_view(l, "West", c).is_err());
        assert!(m.add_dependent_view(l, "", c).is_err());
        assert!(m.add_dependent_view(l, "East", [0.0, 0.0, 0.05, 6.0]).is_err());
        assert!(m.add_dependent_view(l + 100, "East", c).is_err());
        assert_eq!(m.dependent_views(Some(l)).unwrap().len(), 1);
    }

    #[test]
    fn a_copied_sheet_keeps_the_link() {
        let (mut m, l, s, v) = setup();
        let west = m.add_dependent_view(l, "West", [0.0, 0.0, 5.0, 6.0]).unwrap();
        m.add_dependent_viewport(west, &v).unwrap();
        m.duplicate_sheet(s, true, "copy").unwrap();
        assert_eq!(m.dependent_placements(west).unwrap().len(), 2);
    }
}
