// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Dependent views of a plan: a name and a crop region of their own. Everything else (scale,
//! range, graphics, dimensions, tags and notes) is the plan's, so an edit in one shows in all.

use rusqlite::{params, types::Value, Connection, OptionalExtension};

use crate::drawq::MIN_CROP;
use crate::ops::Inv;
use crate::sheets::ViewportDef;
use crate::{Error, Model, Snapshots, Target, ViewRef};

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

fn taken(db: &Connection, level: i64, name: &str, but: Option<i64>) -> Result<bool, Error> {
    let sql = "SELECT EXISTS(SELECT 1 FROM dependent_view WHERE level=?1 AND name=?2 AND id<>?3)";
    Ok(db.query_row(sql, params![level, name, but.unwrap_or(-1)], |r| r.get(0))?)
}

/// The name as stored; refused when empty or taken by another dependent view of the plan.
fn checked_name(db: &Connection, level: i64, name: &str, id: Option<i64>) -> Result<String, Error> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Invalid("a view needs a name".into()));
    }
    if taken(db, level, name, id)? {
        return Err(Error::Invalid(format!("the plan already has a dependent view '{name}'")));
    }
    Ok(name.to_string())
}

/// The crop regions of a storey that moves whole with `ts` go along: the plan's own, those of its
/// dependent views and of its viewports on sheets; `p`: the image of a point. A region stays
/// upright: turned, it is the box around its old corners.
pub(crate) fn follow(
    db: &Connection,
    s: &mut Snapshots,
    ts: &[Target],
    p: impl Fn((f64, f64)) -> (f64, f64),
) -> Result<(), Error> {
    let boxed = |[x0, y0, x1, y1]: [f64; 4]| {
        let mut c = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for q in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(&p) {
            c = [c[0].min(q.0), c[1].min(q.1), c[2].max(q.0), c[3].max(q.1)];
        }
        c
    };
    let levels: Vec<i64> = db
        .prepare_cached("SELECT id FROM level ORDER BY id")?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for level in levels {
        let own = crate::drawq::plan_crop(db, level);
        let more: bool = db
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM dependent_view WHERE level=?1) \
                 OR EXISTS(SELECT 1 FROM viewport WHERE level=?1 AND cx0 IS NOT NULL)",
            )?
            .query_row([level], |r| r.get(0))?;
        if !(more || own.is_some()) || !crate::whole_level::moves(db, ts, level)? {
            continue;
        }
        if let Some(c) = own {
            // a second move in the batch is undone before the first
            s.push_first(crate::drawq::put_plan_crop(db, level, boxed(c))?);
        }
        let ids: Vec<i64> = db
            .prepare_cached("SELECT id FROM dependent_view WHERE level=?1 ORDER BY id")?
            .query_map([level], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for id in ids {
            let c = boxed(read(db, id)?.crop);
            s.save(db, "dependent_view", "id", id)?;
            db.execute(
                "UPDATE dependent_view SET x0=?2,y0=?3,x1=?4,y1=?5 WHERE id=?1",
                params![id, c[0], c[1], c[2], c[3]],
            )?;
        }
        // a viewport cropped by hand on its sheet keeps that crop, one without a crop has none
        let placed: Vec<(i64, [f64; 4])> = db
            .prepare_cached("SELECT id,cx0,cy0,cx1,cy1 FROM viewport WHERE level=?1 AND cx0 IS NOT NULL ORDER BY id")?
            .query_map([level], |r| Ok((r.get(0)?, [r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?])))?
            .collect::<Result<_, _>>()?;
        for (vp, crop) in placed {
            let c = boxed(crop);
            s.save(db, "viewport", "id", vp)?;
            db.execute(
                "UPDATE viewport SET cx0=?2,cy0=?3,cx1=?4,cy1=?5 WHERE id=?1",
                params![vp, c[0], c[1], c[2], c[3]],
            )?;
        }
    }
    Ok(())
}

/// The plan of `level`, whose contents go to the level `to`, leaves its dependent views, its notes
/// and its viewports on sheets to the plan of that level. A name taken there gets a number.
pub(crate) fn move_plan(db: &Connection, mut inv: Inv, level: i64, to: i64) -> Result<Inv, Error> {
    let notes = "view_kind='plan' AND view_id=?1";
    inv = inv
        .restore(db, "dependent_view", "level", level)?
        .restore(db, "viewport", "level", level)?
        .restore_where(db, "anno", notes, &[Value::Integer(level)])?;
    let ids: Vec<i64> = db
        .prepare("SELECT id FROM dependent_view WHERE level=?1 ORDER BY id")?
        .query_map([level], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for id in ids {
        let old = read(db, id)?.name;
        let (mut name, mut k) = (old.clone(), 2);
        while taken(db, to, &name, None)? {
            name = format!("{old} {k}");
            k += 1;
        }
        db.execute("UPDATE dependent_view SET level=?2,name=?3 WHERE id=?1", params![id, to, name])?;
        db.execute("UPDATE viewport SET title=?2 WHERE dependent=?1 AND title=?3", params![id, name, old])?;
    }
    if let Some(c) = crate::drawq::plan_crop(db, level) {
        // a viewport without a crop of its own is cropped as its plan was
        db.execute(
            "UPDATE viewport SET cx0=?2,cy0=?3,cx1=?4,cy1=?5 WHERE level=?1 AND dependent IS NULL AND cx0 IS NULL",
            params![level, c[0], c[1], c[2], c[3]],
        )?;
    }
    db.execute("UPDATE viewport SET level=?2 WHERE level=?1", [level, to])?;
    db.execute(&format!("UPDATE anno SET view_id=?2 WHERE {notes}"), [level, to])?;
    Ok(inv)
}

impl Model {
    /// The dependent views of a plan, or of every plan, in the order they were made.
    pub fn dependent_views(&self, level: Option<i64>) -> Result<Vec<DependentView>, Error> {
        // the project browser asks on every frame
        self.read_cached("dependent_views", i64::from(level.is_some()), level.unwrap_or(0), || {
            let mut st = self.db.prepare_cached(
                "SELECT id,level,name,x0,y0,x1,y1 FROM dependent_view WHERE ?1 IS NULL OR level=?1 ORDER BY level, id",
            )?;
            let v = st.query_map([level], |r| {
                Ok(DependentView {
                    id: r.get(0)?,
                    level: r.get(1)?,
                    name: r.get(2)?,
                    crop: [r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?],
                })
            })?;
            Ok(v.collect::<Result<_, _>>()?)
        })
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
}

#[cfg(test)]
mod tests {
    use crate::phases::ViewKey;
    use crate::sheets::{SheetDef, ViewportDef};
    use crate::{LayerSpec, Model, Target, ViewRef, WallSpec, DEFAULT_CUT};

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

    fn storey(m: &mut Model, level: i64) -> Vec<Target> {
        let wall_type = m.add_wall_type("W", &[LayerSpec { material: "Brick".into(), thickness: 0.2 }]).unwrap();
        let c = [(0.0, 0.0), (9.0, 0.0), (9.0, 6.0), (0.0, 6.0)];
        (0..4)
            .map(|i| {
                let (a, b) = (c[i], c[(i + 1) % 4]);
                let s = WallSpec { a, b, level, base_offset: 0.0, height: 3.0, wall_type, offset0: None };
                Target::Wall(m.add_wall(&s).unwrap())
            })
            .collect()
    }

    fn near(got: Option<[f64; 4]>, want: [f64; 4]) {
        assert!(got.is_some_and(|g| g.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9)), "{got:?} is not {want:?}");
    }

    #[test]
    fn the_plans_own_crop_and_plain_viewports_follow_a_storey_that_moves_whole() {
        let (mut m, l, _, v) = setup();
        let l2 = m.add_level("L2", 3.0).unwrap();
        let (a, b) = ([0.0, 0.0, 5.0, 6.0], [1.0, 1.0, 3.0, 2.0]);
        for level in [l, l2] {
            m.set_view_crop(ViewKey::Plan(level), Some(a)).unwrap();
        }
        let hand = m.add_viewport(&ViewportDef { crop: Some(b), ..v.clone() }).unwrap();
        let open = m.add_viewport(&v).unwrap();
        let walls = storey(&mut m, l);
        m.move_elements(&walls, (10.0, 20.0)).unwrap();
        near(m.view_crop(ViewKey::Plan(l)).unwrap(), [10.0, 20.0, 15.0, 26.0]);
        near(m.view_crop(ViewKey::Plan(l2)).unwrap(), a);
        near(m.viewport(hand).unwrap().crop, [11.0, 21.0, 13.0, 22.0]);
        assert_eq!(m.viewport(open).unwrap().crop, None);
        m.undo().unwrap();
        near(m.view_crop(ViewKey::Plan(l)).unwrap(), a);
        near(m.viewport(hand).unwrap().crop, b);
        // a quarter turn takes (x, y) to (-y, x)
        m.rotate_elements(&walls, (0.0, 0.0), std::f64::consts::FRAC_PI_2, false).unwrap();
        near(m.view_crop(ViewKey::Plan(l)).unwrap(), [-6.0, 0.0, 0.0, 5.0]);
        near(m.viewport(hand).unwrap().crop, [-2.0, 1.0, -1.0, 3.0]);
        m.undo().unwrap();
        m.mirror_elements(&walls, (0.0, 0.0), (0.0, 1.0), false).unwrap();
        near(m.view_crop(ViewKey::Plan(l)).unwrap(), [-5.0, 0.0, 0.0, 6.0]);
        m.undo().unwrap();
        m.move_elements(&walls[..2], (0.0, -1.0)).unwrap();
        near(m.view_crop(ViewKey::Plan(l)).unwrap(), a);
        near(m.viewport(hand).unwrap().crop, b);
    }

    #[test]
    fn a_plan_follows_the_form_its_walls_hang_on() {
        let (mut m, l, _, _) = setup();
        m.set_view_crop(ViewKey::Plan(l), Some([0.0, 0.0, 5.0, 6.0])).unwrap();
        let wt = m.add_wall_type("W", &[LayerSpec { material: "Brick".into(), thickness: 0.2 }]).unwrap();
        let ring = vec![(0.0, 0.0), (9.0, 0.0), (9.0, 6.0), (0.0, 6.0)];
        let form = crate::Form::Extrude { ring, z0: 0.0, h: 3.0, ids: vec![] };
        let spec = crate::MassSpec { level: l, name: "Block".into(), void: false, inplace: false, form };
        let id = m.add_mass(&spec).unwrap();
        for k in 2..6 {
            m.wall_by_face(id, ddc_geom::csg::ftag(1, k), wt).unwrap();
        }
        m.move_mass(id, (10.0, 20.0, 0.0)).unwrap();
        near(m.view_crop(ViewKey::Plan(l)).unwrap(), [10.0, 20.0, 15.0, 26.0]);
        m.undo().unwrap();
        near(m.view_crop(ViewKey::Plan(l)).unwrap(), [0.0, 0.0, 5.0, 6.0]);
    }

    #[test]
    fn a_level_merged_into_another_leaves_it_its_views() {
        let (mut m, l, _, v) = setup();
        let up = m.add_level("L2", 3.0).unwrap();
        let c = [0.0, 0.0, 5.0, 6.0];
        let on_up = ViewportDef { view: ViewRef::Plan { level: up, cut: DEFAULT_CUT }, title: "Upper".into(), ..v.clone() };
        m.add_dependent_view(l, "West", c).unwrap();
        m.add_dependent_view(l, "West 2", c).unwrap();
        let west = m.add_dependent_view(up, "West", [1.0, 1.0, 4.0, 4.0]).unwrap();
        let east = m.add_dependent_view(up, "East", c).unwrap();
        let vp = m.add_dependent_viewport(west, &ViewportDef { title: "West".into(), ..on_up.clone() }).unwrap();
        m.set_view_crop(ViewKey::Plan(up), Some([0.0, 0.0, 7.0, 7.0])).unwrap();
        let whole = m.add_viewport(&on_up).unwrap();
        let line = crate::AnnoShape::Line { pts: vec![(0.0, 0.0), (1.0, 0.0)], closed: false };
        let note = m.add_anno(crate::AnnoView::Plan(up), &line, None, None).unwrap();
        m.delete_level_into(up, l).unwrap();
        assert_eq!(m.annos(crate::AnnoView::Plan(l)).unwrap()[0].id, note);
        let now = m.dependent_view(west).unwrap();
        assert_eq!((now.level, now.name.as_str(), now.crop), (l, "West 3", [1.0, 1.0, 4.0, 4.0]));
        assert_eq!(m.dependent_view(east).unwrap().name, "East");
        let (a, b) = (m.viewport(vp).unwrap(), m.viewport(whole).unwrap());
        assert_eq!((a.view, a.title.as_str()), (v.view, "West 3"));
        assert_eq!((b.view, b.title.as_str(), b.crop), (v.view, "Upper", Some([0.0, 0.0, 7.0, 7.0])));
        m.assert_integrity();
        m.undo().unwrap();
        let back = m.dependent_view(west).unwrap();
        assert_eq!((back.level, back.name.as_str()), (up, "West"));
        assert_eq!(m.viewport(whole).unwrap(), on_up);
        assert_eq!(m.viewport(vp).unwrap().title, "West");
    }

    #[test]
    fn the_region_follows_a_storey_that_moves_whole() {
        let (mut m, l, _, v) = setup();
        let west = m.add_dependent_view(l, "West", [0.0, 0.0, 5.0, 6.0]).unwrap();
        let vp = m.add_dependent_viewport(west, &v).unwrap();
        let wall_type = m.add_wall_type("W", &[LayerSpec { material: "Brick".into(), thickness: 0.2 }]).unwrap();
        let c = [(0.0, 0.0), (9.0, 0.0), (9.0, 6.0), (0.0, 6.0)];
        let walls: Vec<Target> = (0..4)
            .map(|i| {
                let (a, b) = (c[i], c[(i + 1) % 4]);
                let s = WallSpec { a, b, level: l, base_offset: 0.0, height: 3.0, wall_type, offset0: None };
                Target::Wall(m.add_wall(&s).unwrap())
            })
            .collect();
        let near = |m: &Model, want: [f64; 4]| {
            for got in [m.dependent_view(west).unwrap().crop, m.viewport(vp).unwrap().crop.unwrap()] {
                assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9), "{got:?} is not {want:?}");
            }
        };
        m.move_elements(&walls, (10.0, 20.0)).unwrap();
        near(&m, [10.0, 20.0, 15.0, 26.0]);
        m.undo().unwrap();
        near(&m, [0.0, 0.0, 5.0, 6.0]);
        // a quarter turn takes (x, y) to (-y, x)
        m.rotate_elements(&walls, (0.0, 0.0), std::f64::consts::FRAC_PI_2, false).unwrap();
        near(&m, [-6.0, 0.0, 0.0, 5.0]);
        m.undo().unwrap();
        m.mirror_elements(&walls, (0.0, 0.0), (0.0, 1.0), false).unwrap();
        near(&m, [-5.0, 0.0, 0.0, 6.0]);
        m.undo().unwrap();
        // a part of the storey, or a copy of it, leaves the region
        m.move_elements(&walls[..1], (0.0, -1.0)).unwrap();
        near(&m, [0.0, 0.0, 5.0, 6.0]);
        m.copy_elements(&walls, &[(30.0, 0.0)]).unwrap();
        near(&m, [0.0, 0.0, 5.0, 6.0]);
        m.undo().unwrap();
        m.undo().unwrap();
        // a viewport cropped by hand moves with its own crop, one without a crop gets none
        let mut hand = m.viewport(vp).unwrap();
        hand.crop = Some([1.0, 1.0, 3.0, 2.0]);
        m.update_viewport(vp, &hand).unwrap();
        m.move_elements(&walls, (10.0, 20.0)).unwrap();
        assert_eq!(m.viewport(vp).unwrap().crop, Some([11.0, 21.0, 13.0, 22.0]));
        m.undo().unwrap();
        hand.crop = None;
        m.update_viewport(vp, &hand).unwrap();
        m.move_elements(&walls, (10.0, 20.0)).unwrap();
        assert_eq!(m.viewport(vp).unwrap().crop, None);
    }

    #[test]
    fn a_new_level_takes_no_annotation_crop_of_a_deleted_one() {
        let mut m = Model::open(":memory:").unwrap();
        m.add_level("L1", 0.0).unwrap();
        let l2 = m.add_level("L2", 3.0).unwrap();
        m.set_annotation_crop(ViewKey::Plan(l2), Some(12.0)).unwrap();
        m.delete_level(l2).unwrap();
        let again = m.add_level("L2 again", 3.0).unwrap();
        assert_eq!(m.annotation_crop(ViewKey::Plan(again)).unwrap(), None);
        m.undo().unwrap();
        m.undo().unwrap();
        assert_eq!(m.annotation_crop(ViewKey::Plan(l2)).unwrap(), Some(12.0));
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
