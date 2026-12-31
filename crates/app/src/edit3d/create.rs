// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Creation directly in 3D on the work plane: wall (as a chain), slab (outline; Enter or a
//! click on the first point closes it), column (a point), beam (two ends; on a vertical
//! plane it is sloped). Walls, slabs and columns work only on a horizontal plane:
//! its height becomes the offset from the active level. Each element is one undo step
//! (together with a type created if needed).

use ddc_model::{BeamJoin, BeamSpec, ColumnSpec, Error, Just, Model, SlabSpec, WallSpec};
use ddc_render::glam::Vec3;

use super::plane::WorkPlane;
use crate::editor::Editor;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Wall,
    Floor,
    Column,
    Beam,
    /// Footprint roof: sketched by the plan roof tool on the level plane (`plan_route`).
    Roof,
}

/// New element: the slab/profile type is resolved at write time.
#[derive(Clone, Debug, PartialEq)]
pub enum New {
    Wall(WallSpec),
    Slab(SlabSpec),
    Column(ColumnSpec),
    Beam(BeamSpec),
}

/// Points collected by the creation tool.
#[derive(Clone, Debug, PartialEq)]
pub struct Create {
    pub kind: Kind,
    pub pts: Vec<Vec3>,
    /// What the direction aids hold between two moves.
    pub aim: crate::angle_aid::Aim,
    /// Half sizes of the column section and its height under the cursor, for the preview.
    pub post: Option<(f32, f32, f32)>,
}

/// What to do after a click.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Point accepted, waiting for the next one.
    More,
    /// The element is ready.
    Done(New),
}

pub struct Ctx {
    pub level: i64,
    pub wall_type: i64,
    pub height: f64,
    /// Slab outline closing tolerance, m (screen-based: `m_per_px × 8`).
    pub close_tol: f32,
    /// Levels: (id, elevation from the active level), ascending.
    pub levels: Vec<(i64, f64)>,
}

impl Ctx {
    pub fn of(ed: &Editor) -> Ctx {
        let mut levels: Vec<(i64, f64)> = ed
            .levels()
            .into_iter()
            .map(|l| (l.0, l.2 - ed.elevation))
            .collect();
        levels.sort_by(|a, b| a.1.total_cmp(&b.1));
        Ctx {
            level: ed.level,
            wall_type: ed.current_type().map_or(0, |t| t.id),
            height: ed.height,
            close_tol: CLOSE_TOL,
            levels,
        }
    }

    /// The level below scene elevation `z` and the elevation above it: an element on the face of an
    /// upper slab sits on its own level, not on the active one with a large offset.
    pub fn on(&self, z: f64) -> (i64, f64) {
        match self.levels.iter().rev().find(|l| l.1 <= z + ON_LEVEL) {
            Some(&(id, e)) if self.levels.iter().any(|l| l.0 == self.level) => {
                (id, if (z - e).abs() < ON_LEVEL { 0.0 } else { z - e })
            }
            _ => (self.level, z),
        }
    }
}

fn bad(s: &str) -> Error {
    Error::Invalid(s.into())
}

/// A height this close (m) to a level is the level: the scene is f32, its heights carry its noise.
const ON_LEVEL: f64 = 1e-4;

/// The model value of a scene coordinate: without the noise of f32 (1.3 is not 1.2999999523).
fn exact(v: f32) -> f64 {
    (f64::from(v) * 1e5).round() / 1e5
}

fn flat(wp: &WorkPlane) -> Result<f64, Error> {
    if wp.is_horizontal() {
        Ok(exact(wp.z()))
    } else {
        Err(bad("e3d.err.horizontal"))
    }
}

/// Why the plane `wp` takes no element of this kind, said before the click. A beam goes on any.
pub fn refused(kind: Kind, wp: &WorkPlane) -> Option<Error> {
    match kind {
        Kind::Beam => None,
        Kind::Roof => Some(bad("e3d.err.roof_level")),
        Kind::Wall | Kind::Floor | Kind::Column => flat(wp).err(),
    }
}

fn xy(p: Vec3) -> (f64, f64) {
    (exact(p.x), exact(p.y))
}

/// Outline closing: a click closer than `tol` to the first point.
pub const CLOSE_TOL: f32 = 0.05;

impl Create {
    pub fn new(kind: Kind) -> Create {
        Create {
            kind,
            pts: vec![],
            aim: Default::default(),
            post: None,
        }
    }

    /// The cursor `cur` under the direction aids of the plan tool (the same module: the lock, the
    /// step pull, the axes of the walls the segment starts on), for the kinds that draw straight
    /// segments on a horizontal work plane. An object snap (`on_object`) and the closing point of
    /// an outline keep their place. `r` is the capture radius in metres.
    pub fn aim(&mut self, ed: &Editor, wp: &WorkPlane, cur: Vec3, r: f64, on_object: bool) -> Vec3 {
        use ddc_geom::{v2, V2};
        let t = &ed.tool;
        let straight =
            matches!(self.kind, Kind::Wall | Kind::Beam | Kind::Floor) && wp.is_horizontal();
        let Some(&last) = self
            .pts
            .last()
            .filter(|_| straight && !on_object && !t.no_snap && !t.ortho_flip)
        else {
            self.aim = Default::default();
            return cur;
        };
        let xy2 = |v: Vec3| v2(v.x as f64, v.y as f64);
        let pts: Vec<V2> = self.pts.iter().map(|&v| xy2(v)).collect();
        if self.kind == Kind::Floor && pts.len() >= 3 {
            let tol =
                crate::snap_refine::closing_radius(pts[0], pts[1..].iter().copied(), r.max(1e-4));
            if (xy2(cur) - pts[0]).len() <= tol {
                return cur;
            }
        }
        let from = xy2(last);
        let near = crate::angle_aid::joined(from, ed.walls.iter().map(|w| (w.a, w.b)));
        let bases = crate::angle_aid::frames(from, &pts, &near);
        let pulled = crate::angle_aid::pull(
            from,
            xy2(cur),
            &bases,
            None,
            self.aim.axis,
            self.aim.step,
            t.ortho,
            crate::angle_aid::step_deg(),
            r,
        );
        match pulled {
            Some((p, axis, step)) => {
                self.aim = crate::angle_aid::Aim { axis, step };
                Vec3::new(p.x as f32, p.y as f32, cur.z)
            }
            None => cur,
        }
    }

    /// Click at point `p` (already on the work plane).
    pub fn click(&mut self, c: &Ctx, wp: &WorkPlane, p: Vec3) -> Result<Step, Error> {
        match self.kind {
            // reaches here only off the level plane: the footprint sketch is the plan tool's
            Kind::Roof => Err(bad("e3d.err.roof_level")),
            Kind::Column => {
                let (level, z) = c.on(flat(wp)?);
                Ok(Step::Done(New::Column(ColumnSpec {
                    level,
                    top_level: None,
                    member_type: 0,
                    structural: false,
                    at: xy(p),
                    base_offset: z,
                    top_offset: z + c.height,
                    rotation: 0.0,
                    top_at: None,
                })))
            }
            Kind::Wall => {
                let (level, z) = c.on(flat(wp)?);
                let Some(&a) = self.pts.last() else {
                    self.pts.push(p);
                    return Ok(Step::More);
                };
                if (p - a).truncate().length() < 0.01 {
                    return Err(bad("e3d.err.wall_length"));
                }
                // chain: the end becomes the start of the next wall
                self.pts = vec![p];
                Ok(Step::Done(New::Wall(WallSpec {
                    a: xy(a),
                    b: xy(p),
                    level,
                    base_offset: z,
                    height: c.height,
                    wall_type: c.wall_type,
                    offset0: None,
                })))
            }
            Kind::Beam => {
                let Some(&a) = self.pts.last() else {
                    self.pts.push(p);
                    return Ok(Step::More);
                };
                if (p - a).length() < 0.01 {
                    return Err(bad("e3d.err.beam_length"));
                }
                self.pts.clear();
                // beam ends are measured from the elevation of the level below the lower end
                let low = exact(a.z.min(p.z));
                let (level, za) = c.on(low);
                let e = low - za;
                Ok(Step::Done(New::Beam(BeamSpec {
                    top_level: None,
                    level,
                    member_type: 0,
                    a: (exact(a.x), exact(a.y), exact(a.z) - e),
                    b: (exact(p.x), exact(p.y), exact(p.z) - e),
                    bulge: 0.0,
                    yjust: Just::Center,
                    zjust: Just::Center,
                    rotation: 0.0,
                    start_ext: 0.0,
                    end_ext: 0.0,
                    join_start: BeamJoin::default(),
                    join_end: BeamJoin::default(),
                })))
            }
            Kind::Floor => {
                flat(wp)?;
                let xy2 = |v: Vec3| ddc_geom::v2(v.x as f64, v.y as f64);
                let tol = crate::snap_refine::closing_radius(
                    xy2(self.pts.first().copied().unwrap_or(p)),
                    self.pts.iter().skip(1).map(|&v| xy2(v)),
                    f64::from(c.close_tol.max(1e-4)),
                );
                if self.pts.len() >= 3 && f64::from((p - self.pts[0]).length()) < tol {
                    return self.finish(c, wp);
                }
                if self.pts.last().is_some_and(|q| (*q - p).length() < 1e-4) {
                    return Ok(Step::More);
                }
                self.pts.push(p);
                Ok(Step::More)
            }
        }
    }

    /// Enter: close the slab outline.
    pub fn finish(&mut self, c: &Ctx, wp: &WorkPlane) -> Result<Step, Error> {
        if self.kind == Kind::Roof {
            return Err(bad("e3d.err.roof_level"));
        }
        if self.kind != Kind::Floor {
            self.pts.clear();
            return Ok(Step::More);
        }
        let (level, z) = c.on(flat(wp)?);
        if self.pts.len() < 3 {
            return Err(bad("e3d.err.floor_points"));
        }
        let outer: Vec<(f64, f64)> = self.pts.iter().map(|&p| xy(p)).collect();
        self.pts.clear();
        Ok(Step::Done(New::Slab(SlabSpec {
            level,
            slab_type: 0,
            offset: z,
            outer,
            holes: vec![],
        })))
    }

    /// Preview: a polyline from the collected points to the cursor; for a column the outline of
    /// its section at the foot and the top, joined by one edge.
    pub fn preview(&self, cur: Vec3) -> Vec<Vec3> {
        if self.kind == Kind::Column {
            let Some((x, y, h)) = self.post else { return vec![] };
            let ring = [(-x, -y), (x, -y), (x, y), (-x, y), (-x, -y)].map(|(dx, dy)| cur + Vec3::new(dx, dy, 0.0));
            return ring.into_iter().chain(ring.into_iter().map(|p| p + Vec3::Z * h)).collect();
        }
        let mut v = self.pts.clone();
        v.push(cur);
        if self.kind == Kind::Floor && self.pts.len() >= 2 {
            v.push(self.pts[0]);
        }
        v
    }
}

/// Beam/column profile: the first in the project or a standard one (then +1 operation).
pub fn member_type(m: &mut Model) -> Result<(i64, usize), Error> {
    m.default_member_type().map(|(id, made)| (id, usize::from(made)))
}

/// Slab type: the first in the project or a standard one.
pub fn slab_type(m: &mut Model) -> Result<(i64, usize), Error> {
    m.default_slab_type().map(|(id, made)| (id, usize::from(made)))
}

/// The body of the wall a click at `cur` would make, in model coordinates.
pub fn wall_body(ed: &Editor, c: &Create, cur: Vec3) -> Option<crate::interact::Prim> {
    let a = c.pts.last().filter(|_| c.kind == Kind::Wall)?;
    let at = |p: Vec3| ddc_geom::v2(exact(p.x), exact(p.y));
    ed.wall_band(at(*a), at(cur), ed.elevation + exact(cur.z))
}

/// Section half sizes and height of the column a click at scene height `z` would make.
pub fn column_post(ed: &Editor, z: f64) -> (f32, f32, f32) {
    use crate::tools::{Active, Kind as Plan};
    let (x, y) = crate::tools::column::extent(&crate::tools::column::section(&Active::new(Plan::Column, ed, crate::ui_lang())));
    let (level, off) = Ctx::of(ed).on(z);
    let h = level_above(ed, level)
        .map(|(_, up, base)| up - base - off)
        .filter(|h| *h > 1e-3)
        .unwrap_or(ed.height);
    (x as f32 / 2.0, y as f32 / 2.0, h as f32)
}

/// Type name the plan tool of this element starts with, so a raised plane builds the same
/// element as the level plane; `None` for a wall, whose type is already in the spec.
fn tool_type(ed: &Editor, n: &New) -> Option<String> {
    use crate::tools::{Active, Kind as Plan};
    let kind = match n {
        New::Wall(_) => return None,
        New::Slab(_) => Plan::Floor,
        New::Column(_) => Plan::Column,
        New::Beam(_) => Plan::Beam,
    };
    Some(Active::new(kind, ed, crate::ui_lang()).type_name().to_string()).filter(|n| !n.is_empty())
}

/// Write to the model; Ok(n) is the number of operations. `ty` names the type of a floor, column
/// or beam (made if missing); without it the first of the project is taken.
pub fn write(m: &mut Model, n: &New, ty: Option<&str>) -> Result<usize, Error> {
    // a failed add takes back the type made for it: rollback to the journal mark, not by count
    let mark = m.op_top()?;
    let undo = |m: &mut Model, _k: usize| {
        let _ = m.rollback_to(mark);
    };
    match n {
        New::Wall(s) => m.add_walls_bound(std::slice::from_ref(s), &[]).map(|_| 1),
        New::Slab(s) => {
            let (st, k) = match ty {
                Some(t) => crate::tools::ensure_slab_type(m, t)?,
                None => slab_type(m)?,
            };
            let mut s = s.clone();
            s.slab_type = st;
            m.add_drawn_slab(&s).map(|_| k + 1).inspect_err(|_| undo(m, k))
        }
        New::Column(s) => {
            let (mt, k) = match ty {
                Some(t) => crate::tools::column::ensure_member(m, t)?,
                None => member_type(m)?,
            };
            let mut s = s.clone();
            s.member_type = mt;
            m.add_room_columns(&[s]).map(|_| k + 1).inspect_err(|_| undo(m, k))
        }
        New::Beam(s) => {
            let (mt, k) = match ty {
                Some(t) => crate::tools::column::ensure_member(m, t)?,
                None => member_type(m)?,
            };
            let mut s = s.clone();
            s.member_type = mt;
            m.add_beam(&s).map(|_| k + 1).inspect_err(|_| undo(m, k))
        }
    }
}

/// The level above `level` and its elevation: where the column tool attaches a column's top.
fn level_above(ed: &Editor, level: i64) -> Option<(i64, f64, f64)> {
    let ls = ed.levels();
    let base = ls.iter().find(|l| l.0 == level)?.2;
    let up = ls.iter().filter(|l| l.2 > base + 1e-6).min_by(|a, b| a.2.total_cmp(&b.2))?;
    Some((up.0, up.2, base))
}

/// What the plan tool gives the same element and a click does not say: a wall's location line,
/// a column's top on the level above, a beam's top face on its axis and its automatic joins.
fn as_tool(ed: &Editor, n: New) -> New {
    match n {
        New::Wall(mut w) => {
            w.offset0 = ed.current_type().and_then(|t| ed.wall_line.offset0(t.thickness(), ed.wall_offset));
            New::Wall(w)
        }
        New::Column(mut c) => {
            if let Some((up, ..)) = level_above(ed, c.level).filter(|&(_, z, base)| z > base + c.base_offset + 1e-3) {
                (c.top_level, c.top_offset) = (Some(up), 0.0);
            }
            New::Column(c)
        }
        New::Beam(mut b) => {
            b.zjust = Just::Pos;
            (b.join_start, b.join_end) = (BeamJoin::Auto, BeamJoin::Auto);
            New::Beam(b)
        }
        n => n,
    }
}

/// Element into the model as one editor undo step.
pub fn commit(ed: &mut Editor, n: New) -> Result<(), Error> {
    let n = as_tool(ed, n);
    let ty = tool_type(ed, &n);
    ed.apply_ext(crate::tools::Rec::new("edit3d_create", move |m| {
        write(m, &n, ty.as_deref())
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Ctx {
        Ctx {
            level: 1,
            wall_type: 7,
            height: 3.0,
            close_tol: CLOSE_TOL,
            levels: vec![],
        }
    }

    #[test]
    fn element_goes_to_the_level_under_it_and_floor_tol_scales() {
        let mut c = ctx();
        c.levels = vec![(1, 0.0), (2, 3.0)];
        assert_eq!(c.on(1.0), (1, 1.0));
        assert_eq!(c.on(3.2), (2, 3.2 - 3.0));
        assert_eq!(c.on(-0.5), (1, -0.5), "below every level: the active one");
        let wp = WorkPlane::level(1, 3.0);
        let mut w = Create::new(Kind::Wall);
        w.click(&c, &wp, Vec3::new(0.0, 0.0, 3.0)).unwrap();
        let Step::Done(New::Wall(s)) = w.click(&c, &wp, Vec3::new(4.0, 0.0, 3.0)).unwrap() else {
            panic!()
        };
        assert_eq!(
            (s.level, s.base_offset),
            (2, 0.0),
            "on the upper slab face: level 2"
        );
        // closing is screen-based: the tolerance grows when zoomed out
        let wp = WorkPlane::level(1, 0.0);
        let mut f = Create::new(Kind::Floor);
        for p in [Vec3::ZERO, Vec3::X * 30.0, Vec3::new(30.0, 20.0, 0.0)] {
            f.click(&c, &wp, p).unwrap();
        }
        c.close_tol = 0.5;
        assert!(matches!(
            f.click(&c, &wp, Vec3::new(0.3, 0.2, 0.0)).unwrap(),
            Step::Done(New::Slab(_))
        ));
    }

    /// The scene is f32: the noise of its numbers makes no other level and no crooked value.
    #[test]
    fn an_element_on_a_high_level_is_exactly_on_it() {
        let mut c = ctx();
        c.levels = vec![(1, 0.0), (2, 32.35)];
        let z = 32.35_f32;
        let wp = WorkPlane::level(1, z);
        let Step::Done(New::Column(s)) = Create::new(Kind::Column).click(&c, &wp, Vec3::new(1.3, 2.7, z)).unwrap() else {
            panic!()
        };
        assert_eq!((s.level, s.base_offset, s.at), (2, 0.0, (1.3, 2.7)));
        let mut b = Create::new(Kind::Beam);
        b.click(&c, &wp, Vec3::new(0.1, 0.0, z)).unwrap();
        let Step::Done(New::Beam(s)) = b.click(&c, &wp, Vec3::new(4.1, 0.0, z)).unwrap() else { panic!() };
        assert_eq!((s.level, s.a, s.b), (2, (0.1, 0.0, 0.0), (4.1, 0.0, 0.0)));
    }

    #[test]
    fn wall_chain_on_raised_plane() {
        let wp = WorkPlane::level(1, 1.5);
        let mut c = Create::new(Kind::Wall);
        assert_eq!(
            c.click(&ctx(), &wp, Vec3::new(0.0, 0.0, 1.5)).unwrap(),
            Step::More
        );
        let Step::Done(New::Wall(w)) = c.click(&ctx(), &wp, Vec3::new(4.0, 0.0, 1.5)).unwrap()
        else {
            panic!()
        };
        assert_eq!(
            (w.a, w.b, w.base_offset, w.wall_type),
            ((0.0, 0.0), (4.0, 0.0), 1.5, 7)
        );
        assert_eq!(c.pts, vec![Vec3::new(4.0, 0.0, 1.5)], "chain continues");
        assert!(c.click(&ctx(), &wp, Vec3::new(4.0, 0.0, 1.5)).is_err());
        // a wall cannot be built on a vertical plane
        let v = WorkPlane::vertical(1, (0.0, 0.0), (1.0, 0.0)).unwrap();
        assert!(Create::new(Kind::Wall)
            .click(&ctx(), &v, Vec3::ZERO)
            .is_err());
    }

    #[test]
    fn floor_closes_on_first_point_or_enter() {
        let wp = WorkPlane::level(1, 0.0);
        let mut c = Create::new(Kind::Floor);
        for p in [Vec3::ZERO, Vec3::X * 3.0, Vec3::new(3.0, 2.0, 0.0)] {
            assert_eq!(c.click(&ctx(), &wp, p).unwrap(), Step::More);
        }
        assert_eq!(c.preview(Vec3::Y).len(), 5);
        let Step::Done(New::Slab(s)) = c.click(&ctx(), &wp, Vec3::new(0.01, 0.0, 0.0)).unwrap()
        else {
            panic!()
        };
        assert_eq!(s.outer.len(), 3);
        assert!(c.pts.is_empty());
        let mut c = Create::new(Kind::Floor);
        c.click(&ctx(), &wp, Vec3::ZERO).unwrap();
        c.click(&ctx(), &wp, Vec3::X).unwrap();
        assert!(c.finish(&ctx(), &wp).is_err(), "two points");
    }

    #[test]
    fn floor_of_four_points_keeps_all_four() {
        let wp = WorkPlane::level(1, 0.0);
        for tol in [CLOSE_TOL, 1.5] {
            let mut c = Create::new(Kind::Floor);
            let mut cx = ctx();
            cx.close_tol = tol;
            for p in [Vec3::ZERO, Vec3::X, Vec3::new(1.0, 1.0, 0.0), Vec3::new(0.0, 1.0, 0.0)] {
                assert_eq!(c.click(&cx, &wp, p).unwrap(), Step::More, "tol {tol}");
            }
            let Step::Done(New::Slab(s)) = c.finish(&cx, &wp).unwrap() else { panic!() };
            assert_eq!(s.outer.len(), 4, "tol {tol}");
        }
    }

    #[test]
    fn sloped_beam_on_vertical_plane_and_column() {
        let v = WorkPlane::vertical(1, (0.0, 0.0), (1.0, 0.0)).unwrap();
        let mut c = Create::new(Kind::Beam);
        c.click(&ctx(), &v, Vec3::new(0.0, 0.0, 2.0)).unwrap();
        let Step::Done(New::Beam(b)) = c.click(&ctx(), &v, Vec3::new(4.0, 0.0, 3.0)).unwrap()
        else {
            panic!()
        };
        assert_eq!((b.a.2, b.b.2), (2.0, 3.0));
        let wp = WorkPlane::level(1, 0.5);
        let Step::Done(New::Column(col)) = Create::new(Kind::Column)
            .click(&ctx(), &wp, Vec3::new(1.0, 2.0, 0.5))
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(
            (col.at, col.base_offset, col.top_offset),
            ((1.0, 2.0), 0.5, 3.5)
        );
    }

    #[test]
    fn commit_is_one_undo_step_with_new_type() {
        let mut ed = Editor::new_in_memory().unwrap();
        let wp = WorkPlane::level(ed.level, 0.0);
        let cx = Ctx::of(&ed);
        let had = ed.model.member_types().unwrap().len();
        let Step::Done(n) = Create::new(Kind::Column)
            .click(&cx, &wp, Vec3::new(1.0, 1.0, 0.0))
            .unwrap()
        else {
            panic!()
        };
        commit(&mut ed, n).unwrap();
        let cols = |ed: &Editor| -> i64 {
            ed.model
                .sql()
                .query_row("SELECT COUNT(*) FROM col", [], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(cols(&ed), 1);
        ed.undo();
        assert_eq!(cols(&ed), 0);
        assert_eq!(
            ed.model.member_types().unwrap().len(),
            had,
            "type creation undone too"
        );
        ed.redo();
        assert_eq!(cols(&ed), 1);
    }
}
