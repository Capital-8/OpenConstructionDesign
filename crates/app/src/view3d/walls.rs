// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! "Stop at walls" of a walk: an upright body 30 cm wide that slides along what stands in its way.
//! Doors never stop it. Who stands inside an element or has no way out is let through.

use super::Under;
use crate::spatial::{Index, Item};
use ddc_render::glam::{Vec2, Vec3};
use ddc_render::{Aabb, Hit, Scene, SceneMesh};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

/// Half the width of the body, m.
pub const HALF: f32 = 0.15;
/// The longest way between two looks for walls: shorter than `HALF`, so no thin wall is jumped.
pub const PACE: f32 = 0.1;
/// The body goes this far over the eye.
const CROWN: f32 = 0.1;
/// Overlap that still counts as standing beside, m.
const SLACK: f32 = 0.01;
/// Triangles are collected in cells of this size in the plan and in height, m.
const CELL: (f32, f32) = (4.0, 3.0);

pub const INSIDE: &str = "v3d.walk.inside";
pub const NO_WAY: &str = "v3d.walk.no_way";
pub const WAITS: &str = "v3d.walk.waits";

type Tris = Rc<Vec<(usize, u32, [Vec3; 3])>>;

/// What stands in the way in one frame.
pub struct Walls<'a> {
    index: Option<&'a Index>,
    scene: &'a Scene,
    solid: &'a dyn Fn(&Hit) -> bool,
    cells: RefCell<HashMap<(i32, i32, i32), Tris>>,
}

/// The heights a body takes: what is lower is stepped on.
#[derive(Clone, Copy, Debug)]
pub struct Body {
    lo: f32,
    hi: f32,
}

impl Body {
    /// Feet at `feet`, the eye `tall` over them.
    pub fn new(feet: f32, tall: f32) -> Self {
        let lo = feet + super::STEP_UP + 0.02;
        Self { lo, hi: (feet + tall.min(ddc_render::nav::EYE_HEIGHT) + CROWN).max(lo + 0.1) }
    }
}

fn add(out: &mut Vec<(usize, u32, [Vec3; 3])>, m: &Arc<SceneMesh>, key: (usize, u32), b: &Aabb, near: &Aabb, to: &dyn Fn(Vec3) -> Vec3) {
    let meets = |x: &Aabb, y: &Aabb| x.min.cmple(y.max).all() && x.max.cmpge(y.min).all();
    ddc_render::pick::tris_where(m, &|x| meets(x, near), &mut |t| {
        let t = t.map(to);
        let mut x = Aabb::EMPTY;
        t.iter().for_each(|p| x.grow(*p));
        if meets(&x, b) {
            out.push((key.0, key.1, t));
        }
        true
    });
}

impl<'a> Walls<'a> {
    /// None while a large model has no index yet: then nothing stops, as no floor is known either.
    pub fn new(index: Option<&'a Index>, scene: &'a Scene, solid: &'a dyn Fn(&Hit) -> bool) -> Option<Self> {
        let index = index.filter(|ix| ix.matches(scene));
        (index.is_some() || !crate::spatial::is_big(scene))
            .then(|| Self { index, scene, solid, cells: RefCell::default() })
    }

    fn collect(&self, b: &Aabb) -> Tris {
        // doors are passed, and bodies that stand for a space are no bodies to a walker
        let open = [super::scene::cat_index("door"), super::focus::CAT_VOLUME];
        let s = self.scene;
        let mut out = vec![];
        let mut mesh = |i: usize| {
            let m = &s.meshes[i];
            if !open.contains(&s.cat(i)) && !ddc_render::scene::is_datum(m.tag) {
                add(&mut out, m, (i, m.element), b, b, &|p| p);
            }
        };
        let mut placed = vec![];
        match self.index {
            Some(ix) => {
                for k in ix.in_box(b) {
                    match ix.item(k).0 {
                        Item::Mesh(i) => mesh(i as usize),
                        Item::Inst(g, i) => placed.push((g as usize, i as usize)),
                    }
                }
            }
            None => {
                (0..s.meshes.len()).for_each(&mut mesh);
                placed.extend(s.instanced.iter().enumerate().flat_map(|(g, x)| (0..x.inst.len()).map(move |i| (g, i))));
            }
        }
        for (g, i) in placed {
            let (grp, at) = (&s.instanced[g], s.meshes.len() + g);
            if open.contains(&s.cat(at)) || ddc_render::scene::is_datum(grp.proto.tag) {
                continue;
            }
            let (inst, mut near) = (&grp.inst[i], Aabb::EMPTY);
            let back = inst.m.inverse();
            for c in 0..8 {
                let pick = |bit: usize, k: usize| if c >> bit & 1 == 0 { b.min[k] } else { b.max[k] };
                near.grow(back.transform_point3(Vec3::new(pick(0, 0), pick(1, 1), pick(2, 2))));
            }
            add(&mut out, &grp.proto, (at, inst.element), b, &near, &|p| inst.m.transform_point3(p));
        }
        Rc::new(out)
    }

    fn around(&self, at: Vec2, body: Body) -> Tris {
        let key = ((at.x / CELL.0).floor() as i32, (at.y / CELL.0).floor() as i32, (body.lo / CELL.1).floor() as i32);
        if let Some(t) = self.cells.borrow().get(&key) {
            return t.clone();
        }
        let min = Vec3::new(key.0 as f32 * CELL.0, key.1 as f32 * CELL.0, key.2 as f32 * CELL.1);
        let edge = Vec3::new(HALF, HALF, 0.0);
        let max = min + Vec3::new(CELL.0, CELL.0, CELL.1 + 2.0);
        let t = self.collect(&Aabb { min: min - edge, max: max + edge });
        self.cells.borrow_mut().insert(key, t.clone());
        t
    }

    /// The deepest overlap of a body at `at`: how deep, and the direction out of it (zero: unknown).
    fn touch(&self, at: Vec2, body: Body) -> Option<(f32, Vec2)> {
        let mut worst: Option<(f32, Vec2)> = None;
        for (mesh, element, t) in self.around(at, body).iter() {
            let Some(p) = nearest(t, at, body) else { continue };
            let off = at - p.truncate();
            let deep = HALF - off.length();
            if deep <= worst.map_or(0.0, |w| w.0) {
                continue;
            }
            if (self.solid)(&Hit { mesh: *mesh, triangle: 0, element: *element, t: 0.0, point: p }) {
                worst = Some((deep, off.try_normalize().unwrap_or(Vec2::ZERO)));
            }
        }
        worst
    }

    fn free(&self, at: Vec2, body: Body) -> bool {
        self.touch(at, body).is_none_or(|t| t.0 <= SLACK)
    }

    /// The place beside everything nearest to `at`; None: no such place at hand.
    fn beside(&self, mut at: Vec2, body: Body) -> Option<Vec2> {
        for _ in 0..4 {
            match self.touch(at, body) {
                Some((deep, out)) if deep > 1e-3 => at += out * (deep + 1e-4),
                _ => return Some(at),
            }
        }
        self.free(at, body).then_some(at)
    }
}

/// The point of a triangle between the heights of the body that is nearest to `at` in the plan.
fn nearest(t: &[Vec3; 3], at: Vec2, body: Body) -> Option<Vec3> {
    let (lo, hi) = (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
    if lo.z > body.hi || hi.z < body.lo || lo.x > at.x + HALF || hi.x < at.x - HALF || lo.y > at.y + HALF || hi.y < at.y - HALF {
        return None;
    }
    let mut part = t.to_vec();
    for (z, up) in [(body.lo, 1.0), (body.hi, -1.0)] {
        let over = |p: &Vec3| (p.z - z) * up;
        let mut kept = vec![];
        for (k, a) in part.iter().enumerate() {
            let b = &part[(k + 1) % part.len()];
            let (da, db) = (over(a), over(b));
            if da >= 0.0 {
                kept.push(*a);
            }
            if (da > 0.0 && db < 0.0) || (da < 0.0 && db > 0.0) {
                kept.push(a.lerp(*b, da / (da - db)));
            }
        }
        part = kept;
    }
    let mut best: Option<(f32, Vec3)> = None;
    let (mut left, mut right, mut area) = (true, true, 0.0);
    for (k, a) in part.iter().enumerate() {
        let b = part[(k + 1) % part.len()];
        let (d, q) = ((b - *a).truncate(), at - a.truncate());
        let s = if d.length_squared() > 1e-12 { (q.dot(d) / d.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
        let p = a.lerp(b, s);
        let far = p.truncate().distance(at);
        if best.is_none_or(|x| far < x.0) {
            best = Some((far, p));
        }
        let turn = d.perp_dot(q);
        (left, right) = (left && turn >= 0.0, right && turn <= 0.0);
        area += (a.truncate() - part[0].truncate()).perp_dot(b.truncate() - part[0].truncate());
    }
    let (_, p) = best?;
    // the body stands in the middle of a lying or sloping face
    Some(if (left || right) && area.abs() > 1e-6 { at.extend(p.z) } else { p })
}

/// Why walls do not stop the walker now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Pass {
    #[default]
    No,
    Inside,
    /// No way out; `true`: already in the wall.
    Out(bool),
}

/// How a walker gets on with the walls.
#[derive(Clone, Debug, Default)]
pub struct Bump {
    pass: Pass,
    /// Metres walked against something without getting on.
    pushed: f32,
    search: Option<Search>,
    /// What to tell, and for how many seconds more.
    pub note: Option<(&'static str, f32)>,
}

impl Bump {
    const TOLD: f32 = 5.0;

    /// The line of the walk bar about walls: with the switch on, a large model whose index is
    /// still being built says that they do not stop anybody yet.
    pub fn told(&self, on: bool, index: Option<&Index>, scene: &Scene) -> Option<&'static str> {
        if on && crate::spatial::index_pending(index, scene) {
            return Some(WAITS);
        }
        self.note.map(|n| n.0)
    }

    /// Where a step from `from` to `to` ends.
    pub fn step(&mut self, w: &Walls, from: Vec2, to: Vec2, body: Body) -> Vec2 {
        if self.pass == Pass::No {
            if let Some(start) = w.beside(from, body) {
                return w.beside(start + (to - from), body).unwrap_or(start);
            }
            self.pass = Pass::Inside;
        }
        let inside = !w.free(to, body);
        self.pass = match self.pass {
            Pass::Out(false) if !inside => Pass::Out(false),
            Pass::Out(_) if inside => Pass::Out(true),
            Pass::Inside if inside => Pass::Inside,
            _ => Pass::No,
        };
        match self.pass {
            Pass::Inside => self.note = Some((INSIDE, Self::TOLD)),
            Pass::Out(_) => self.note = Some((NO_WAY, Self::TOLD)),
            Pass::No => {}
        }
        to
    }

    /// After `asked` metres of walking that led from `start` to `end`: who only pushes against
    /// something is asked for a way out, a part of the search with every step.
    pub fn after(&mut self, w: &Walls, start: Vec2, end: Vec3, asked: f32, tall: f32, under: Under) {
        if self.pass != Pass::No || start.distance(end.truncate()) > 0.2 * asked {
            (self.pushed, self.search) = (0.0, None);
            return;
        }
        self.pushed += asked;
        if self.pushed < 0.6 {
            return;
        }
        let search = self.search.get_or_insert_with(|| Search::new(end));
        if search.go(w, tall, under, (asked * 4000.0).clamp(50.0, 2500.0) as usize) == Some(false) {
            (self.pass, self.search) = (Pass::Out(false), None);
            self.note = Some((NO_WAY, Self::TOLD));
        }
    }
}

/// The places a walker can reach from `from`, its feet, on a grid.
#[derive(Clone, Debug)]
struct Search {
    from: Vec3,
    open: VecDeque<(i32, i32, f32)>,
    seen: HashSet<(i32, i32, i32)>,
    way: bool,
}

impl Search {
    const GRID: f32 = 0.25;
    /// Who gets so far, or to so many places, is not shut in.
    const FAR: f32 = 15.0;
    const MOST: usize = 6000;

    fn new(from: Vec3) -> Self {
        Self { from, open: [(0, 0, from.z)].into(), seen: HashSet::new(), way: false }
    }

    /// Looks at `most` more places. `Some(true)`: there is a way, `Some(false)`: there is none.
    fn go(&mut self, w: &Walls, tall: f32, under: Under, most: usize) -> Option<bool> {
        for _ in 0..most {
            if self.way {
                return Some(true);
            }
            let Some((i, j, feet)) = self.open.pop_front() else {
                return Some(false);
            };
            for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (i, j) = (i + di, j + dj);
                let way = Vec2::new(i as f32, j as f32) * Self::GRID;
                let at = self.from.truncate() + way;
                if !self.seen.insert((i, j, (feet / 1.5).round() as i32)) || !w.free(at, Body::new(feet, tall)) {
                    continue;
                }
                let floor = super::floor_near(under, at, feet).unwrap_or(feet);
                self.way |= way.length() > Self::FAR || self.seen.len() > Self::MOST;
                self.open.push_back((i, j, floor));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box as twelve triangles.
    fn block(element: u32, a: [f32; 3], b: [f32; 3]) -> SceneMesh {
        let positions = (0..8).map(|c| [0, 1, 2].map(|k| if c >> k & 1 == 0 { a[k] } else { b[k] })).collect();
        let quads = [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]];
        let triangles = quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect();
        SceneMesh { element, tag: 0, positions, triangles }
    }

    /// Goes `n` paces of 5 cm along `dir` and returns the place and the notes told.
    fn go(scene: &Scene, bump: &mut Bump, mut at: Vec2, dir: Vec2, n: usize) -> (Vec2, Vec<&'static str>) {
        let solid = |_: &Hit| true;
        let w = Walls::new(None, scene, &solid).unwrap();
        let under = |p: Vec3| (p.z >= 0.0).then_some(0.0);
        let mut told = vec![];
        for _ in 0..n {
            let from = at;
            at = bump.step(&w, at, at + dir * 0.05, Body::new(0.0, 1.65));
            bump.after(&w, from, at.extend(0.0), 0.05, 1.65, &under);
            told.extend(bump.note.take().map(|n| n.0));
        }
        told.dedup();
        (at, told)
    }

    #[test]
    fn a_body_stops_at_a_wall_and_slides_along_it() {
        let s = Scene::new(vec![block(1, [-20.0, 1.0, 0.0], [20.0, 1.02, 3.0])]);
        let (at, told) = go(&s, &mut Bump::default(), Vec2::ZERO, Vec2::Y, 60);
        assert!((at.y - (1.0 - HALF)).abs() < 5e-3 && at.x.abs() < 1e-3 && told.is_empty(), "{at} {told:?}");
        let (at, _) = go(&s, &mut Bump::default(), Vec2::ZERO, Vec2::new(0.6, 0.8), 60);
        assert!((at.y - (1.0 - HALF)).abs() < 5e-3 && (at.x - 1.8).abs() < 0.05, "{at}");
    }

    /// A shaft or a room shown as a volume stands for a space: it is walked through.
    #[test]
    fn a_space_shown_as_a_volume_stops_nobody() {
        let solid = crate::view3d::scene::cat_index("wall");
        for (cat, stops) in [(solid, true), (crate::view3d::focus::CAT_VOLUME, false)] {
            let b = || block(1, [-20.0, 1.0, 0.0], [20.0, 1.5, 3.0]);
            let inst = ddc_render::Inst { m: ddc_render::glam::Mat4::IDENTITY, element: 1 };
            let placed = ddc_render::Instanced::new(1, Arc::new(b()), vec![inst]);
            for s in [Scene::new(vec![b()]), Scene::shared(vec![]).with_instanced(vec![placed])] {
                let (at, _) = go(&s.with_cats(vec![cat]), &mut Bump::default(), Vec2::ZERO, Vec2::Y, 60);
                assert_eq!(at.y < 1.0, stops, "category {cat}: {at}");
            }
        }
    }

    /// 30 cm is a step, a table 74 cm high and a beam at the head are not, one at 2 m is.
    #[test]
    fn low_things_are_stepped_on_and_high_ones_walked_under() {
        for (z, stops) in [((0.0, 0.3), false), ((0.0, 0.74), true), ((0.7, 0.74), true), ((1.6, 1.8), true), ((2.0, 2.4), false)] {
            let s = Scene::new(vec![block(1, [-2.0, 1.0, z.0], [2.0, 1.5, z.1])]);
            let (at, _) = go(&s, &mut Bump::default(), Vec2::ZERO, Vec2::Y, 40);
            assert_eq!(at.y < 1.0, stops, "{z:?}: {at}");
        }
    }

    #[test]
    fn a_large_model_without_its_index_says_that_walls_do_not_stop_yet() {
        let proto = Arc::new(block(1, [0.0; 3], [0.4, 0.4, 0.4]));
        let inst = |k: usize| ddc_render::Inst {
            m: ddc_render::glam::Mat4::from_translation(Vec3::new((k % 400) as f32, (k / 400) as f32, 0.0)),
            element: k as u32 + 1,
        };
        let inst = (0..crate::spatial::BIG_SCENE).map(inst).collect();
        let big = Scene::shared(vec![]).with_instanced(vec![ddc_render::Instanced::new(1, proto, inst)]);
        let solid = |_: &Hit| true;
        let bump = Bump { note: Some((INSIDE, 1.0)), ..Default::default() };
        assert!(Walls::new(None, &big, &solid).is_none());
        assert_eq!(bump.told(true, None, &big), Some(WAITS));
        assert_eq!(bump.told(false, None, &big), Some(INSIDE));
        let ix = Index::build(&big);
        assert!(Walls::new(Some(&ix), &big, &solid).is_some());
        assert_eq!(Bump::default().told(true, Some(&ix), &big), None);
    }

    #[test]
    fn who_stands_in_an_element_or_has_no_way_out_is_let_through() {
        let s = Scene::new(vec![block(1, [-5.0, 0.0, 0.0], [5.0, 0.24, 3.0])]);
        let (at, told) = go(&s, &mut Bump::default(), Vec2::new(0.0, 0.12), Vec2::Y, 20);
        assert!((at.y - 1.12).abs() < 0.05 && told == [INSIDE], "{at} {told:?}");

        let room = |gap: bool| {
            let mut m = vec![
                block(1, [-2.0, 2.0, 0.0], [2.0, 2.2, 3.0]),
                block(2, [-2.2, -2.2, 0.0], [-2.0, 2.2, 3.0]),
                block(3, [2.0, -2.2, 0.0], [2.2, 2.2, 3.0]),
                block(4, [-2.0, -2.2, 0.0], [0.0, -2.0, 3.0]),
            ];
            m.push(block(5, [if gap { 1.0 } else { 0.0 }, -2.2, 0.0], [2.0, -2.0, 3.0]));
            Scene::new(m)
        };
        let (at, told) = go(&room(false), &mut Bump::default(), Vec2::ZERO, Vec2::Y, 200);
        assert!(at.y > 2.2 && told == [NO_WAY], "{at} {told:?}");
        let (at, told) = go(&room(true), &mut Bump::default(), Vec2::ZERO, Vec2::Y, 400);
        assert!((at.y - (2.0 - HALF)).abs() < 5e-3 && told.is_empty(), "{at} {told:?}");
    }
}
