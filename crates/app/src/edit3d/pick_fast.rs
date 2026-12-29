// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Hover and click picking on big bodies: the nearest triangle of a body through the shared
//! triangle BVH of its mesh (`ddc_render::pick::closest_tri`), and the key under which a frame's
//! ray hits are reused while nothing that decides them has changed.

use ddc_render::glam::Vec3;
use ddc_render::pick::{closest_tri, ray_triangle, tris_where};
use ddc_render::{Ray, Scene};
use egui::Pos2;

use super::math::Cam;
use crate::spatial::beside_box;
use super::pick::{Body, Bodies, Hit3, Key, Query, Src};

/// Face normal turned towards the ray.
fn facing(a: Vec3, b: Vec3, c: Vec3, dir: Vec3) -> Vec3 {
    let n = (b - a).cross(c - a).normalize_or(Vec3::Z);
    if n.dot(dir) > 0.0 {
        -n
    } else {
        n
    }
}

impl Body {
    /// Nearest triangle hit by `r` whose distance passes `keep`, with its facing normal. Same
    /// answer as scanning `for_tris` (lowest triangle on equal distance, meshes in order); scene
    /// meshes and placements go through the cached BVH, bodies of their own geometry are scanned.
    pub fn nearest(&self, scene: &Scene, r: &Ray, keep: &dyn Fn(f32) -> bool) -> Option<(f32, Vec3)> {
        match &self.src {
            Src::Scene(ms) => {
                let mut best: Option<(f32, Vec3)> = None;
                for &mi in ms {
                    let Some(m) = scene.meshes.get(mi) else {
                        continue;
                    };
                    let limit = best.map_or(f32::INFINITY, |b| b.0);
                    let Some((ti, t)) = closest_tri(m, r, limit, keep) else {
                        continue;
                    };
                    if best.is_none_or(|b| t < b.0) {
                        let p = |i: u32| Vec3::from(m.positions[i as usize]);
                        let tri = m.triangles[ti];
                        best = Some((t, facing(p(tri[0]), p(tri[1]), p(tri[2]), r.dir)));
                    }
                }
                best
            }
            Src::Inst { g, k } => {
                let grp = scene.instanced.get(*g)?;
                let inst = grp.inst.get(*k)?;
                // the ray goes into mesh coordinates; its direction stays unnormalised, so t is the same
                let inv = inst.m.inverse();
                let lr = Ray {
                    origin: inv.transform_point3(r.origin),
                    dir: inv.transform_vector3(r.dir),
                };
                let (ti, t) = closest_tri(&grp.proto, &lr, f32::INFINITY, keep)?;
                let m = &grp.proto;
                let p = |i: u32| inst.m.transform_point3(Vec3::from(m.positions[i as usize]));
                let tri = m.triangles[ti];
                Some((t, facing(p(tri[0]), p(tri[1]), p(tri[2]), r.dir)))
            }
            Src::Own { .. } => {
                let mut best: Option<(f32, Vec3)> = None;
                self.for_tris(scene, |[a, b, c]| {
                    if let Some(t) = ray_triangle(r, a, b, c) {
                        if best.is_none_or(|x| t < x.0) && keep(t) {
                            best = Some((t, facing(a, b, c, r.dir)));
                        }
                    }
                });
                best
            }
        }
    }
}

/// Everything the ray hits of a frame depend on: the body set, the scene build, the camera, the
/// view rectangle, the cursor, the section box, the hidden bodies and the scene index. Equal keys
/// give equal hits.
#[derive(Clone, Debug, PartialEq)]
pub struct HitKey {
    bodies: Option<Key>,
    count: usize,
    unseen: Vec<bool>,
    scene: u64,
    vp: [u32; 16],
    rect: [u32; 4],
    pos: [u32; 2],
    clip: ddc_render::Clip,
    index: usize,
    full: bool,
}

impl HitKey {
    pub fn new(bodies: &Bodies, scene: &Scene, cam: &Cam, pos: Pos2, q: &Query) -> HitKey {
        let mut vp = [0u32; 16];
        for (d, s) in vp.iter_mut().zip(cam.vp.to_cols_array()) {
            *d = s.to_bits();
        }
        let r = cam.rect;
        HitKey {
            bodies: bodies.key,
            count: bodies.list.len(),
            unseen: bodies.unseen_marks().to_vec(),
            scene: scene.serial(),
            vp,
            rect: [r.min.x, r.min.y, r.max.x, r.max.y].map(f32::to_bits),
            pos: [pos.x, pos.y].map(f32::to_bits),
            clip: q.clip,
            index: q.index.map_or(0, |i| i as *const _ as usize),
            full: q.full,
        }
    }
}

/// How far beside a thin element a click still takes it, px.
pub const THIN_PX: f32 = 5.0;
/// An element that goes on for this many px behind its edge is not thin: it is hit or missed.
const THIN_BODY_PX: f32 = 8.0;
/// Where a body is asked for behind its edge, px: uneven, so that no row of bars keeps step.
const BODY_PROBES: [f32; 8] = [1.1, 2.3, 3.9, 5.2, 6.8, 8.1, 9.7, 11.2];
/// Where the faces behind an edge are asked for, px.
const FACE_PROBES: [f32; 5] = [1.0, 3.0, 6.0, 9.0, 12.0];
/// Boxes, triangles and rays spent on one pointer position, from near to far.
const THIN_BOXES: usize = 4_000;
const THIN_TRIS: usize = 20_000;
const THIN_RAYS: usize = 160;
/// Thin elements offered beside one pointer position.
const THIN_MANY: usize = 4;

/// Work of one [`Bodies::thin_px`]; tests bound it.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Debug, Default)]
pub struct ThinCost {
    pub boxes: usize,
    pub tris: usize,
    pub rays: usize,
}

impl Body {
    /// Triangles that come closer to the ray than `base + k * depth`, until `f` returns false.
    fn tris_beside(&self, scene: &Scene, r: &Ray, base: f32, k: f32, f: &mut dyn FnMut([Vec3; 3]) -> bool) {
        match &self.src {
            Src::Scene(ms) => {
                for m in ms.iter().filter_map(|&i| scene.meshes.get(i)) {
                    let mut on = true;
                    tris_where(m, &|b| beside_box(r, b, base, k).is_some(), &mut |t| {
                        on = f(t);
                        on
                    });
                    if !on {
                        return;
                    }
                }
            }
            Src::Inst { g, k: n } => {
                let Some((grp, i)) = scene.instanced.get(*g).and_then(|g| Some((g, g.inst.get(*n)?))) else { return };
                let inv = i.m.inverse();
                let lr = Ray { origin: inv.transform_point3(r.origin), dir: inv.transform_vector3(r.dir) };
                // no direction of the placement is longer in the mesh than this
                let s = [inv.x_axis, inv.y_axis, inv.z_axis].iter().map(|c| c.truncate().length_squared()).sum::<f32>().sqrt();
                tris_where(&grp.proto, &|b| beside_box(&lr, b, base * s, k * s).is_some(), &mut |t| f(t.map(|p| i.m.transform_point3(p))));
            }
            Src::Own { pos, tris } => {
                for t in tris {
                    let p = |i: u32| pos.get(i as usize).copied();
                    if let (Some(a), Some(b), Some(c)) = (p(t[0]), p(t[1]), p(t[2])) {
                        if !f([a, b, c]) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

impl Bodies {
    /// What the pointer offers, the first is taken: the exact hits, and thin elements within
    /// `THIN_PX`. A thin one before the surface hit wins over it, unless that one is thin too.
    pub fn pointed(&self, scene: &Scene, cam: &Cam, pos: Pos2, q: &Query) -> Vec<Hit3> {
        let hits = self.hits_px(scene, cam, pos, q, super::pick::GRID_PX);
        let thin = self.thin_px(scene, cam, pos, q, &hits).0;
        self.with_thin(scene, cam, pos, hits, &thin)
    }

    pub fn with_thin(&self, scene: &Scene, cam: &Cam, pos: Pos2, mut hits: Vec<Hit3>, thin: &[Hit3]) -> Vec<Hit3> {
        if !thin.is_empty() {
            let first = hits.first().is_some_and(|h| self.slim(scene, cam, pos, h));
            let at = usize::from(first);
            // the far side of an element already offered
            hits.retain(|h| thin.iter().all(|t| t.target != h.target));
            hits.splice(at..at, thin.iter().copied());
        }
        hits
    }

    /// `h`, taken by its edge at `at`, on the face that shows most behind the edge: that is the
    /// face a part dropped there stands on. A face cut away is none.
    fn with_face(&self, scene: &Scene, cam: &Cam, q: &Query, at: Pos2, inward: egui::Vec2, mut h: Hit3) -> Hit3 {
        let mut faces: Vec<(f32, Vec3, Vec3)> = vec![];
        for d in FACE_PROBES {
            let r = cam.ray(at + inward * d);
            let Some((t, n)) = self.list[h.body].nearest(scene, &r, &|t| q.keeps(r.at(t))) else { continue };
            match faces.iter_mut().find(|f| f.1.dot(n) > 0.99) {
                Some(f) => f.0 += d,
                None => faces.push((d, n, r.at(t))),
            }
        }
        if let Some((_, n, p)) = faces.into_iter().max_by(|a, b| a.0.total_cmp(&b.0)) {
            h.normal = n;
            // the far edge of the top is no point of the front
            if (h.point - p).dot(n).abs() > 1e-3 {
                let on = cam.ray(at);
                (h.point, h.t) = (p, (p - on.origin).dot(on.dir));
            }
        }
        h
    }

    /// The element's own width in the picture, across its longest direction, is that of a thin one.
    fn slender(&self, scene: &Scene, cam: &Cam, i: usize) -> bool {
        let mut pts: Vec<Pos2> = vec![];
        let b = &self.list[i];
        if self.tri_count(scene, i) <= 2_000 {
            let mut all = true;
            b.for_tris(scene, |t| t.iter().for_each(|p| cam.to_screen(*p).map_or_else(|| all = false, |q| pts.push(q))));
            if !all {
                return false;
            }
        } else {
            for c in 0..8 {
                let pick = |k: usize| if c >> k & 1 == 0 { b.aabb.min[k] } else { b.aabb.max[k] };
                let Some(q) = cam.to_screen(Vec3::new(pick(0), pick(1), pick(2))) else { return false };
                pts.push(q);
            }
        }
        let n = pts.len().max(1) as f32;
        let mid = pts.iter().fold(egui::Vec2::ZERO, |s, p| s + p.to_vec2()) / n;
        let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
        for d in pts.iter().map(|p| p.to_vec2() - mid) {
            (xx, xy, yy) = (xx + d.x * d.x, xy + d.x * d.y, yy + d.y * d.y);
        }
        let along = egui::Vec2::angled(0.5 * f32::atan2(2.0 * xy, xx - yy));
        let (lo, hi) = pts.iter().map(|p| (p.to_vec2() - mid).dot(along.rot90())).fold((f32::MAX, f32::MIN), |(l, h), w| (l.min(w), h.max(w)));
        hi - lo < 2.0 * THIN_BODY_PX
    }

    /// The element hit at `pos` is thin: it ends on both sides and goes on across (a pipe, bent or
    /// not), or is slender as a whole (an end, a small part). The corner of a wall is neither.
    fn slim(&self, scene: &Scene, cam: &Cam, pos: Pos2, h: &Hit3) -> bool {
        let b = &self.list[h.body];
        b.rank == 0
            && !super::pick::is_grid(h.target)
            && {
                // hit on both sides along each of four lines, 45 degrees apart: line k + 2 runs across line k
                let at = |k: usize, d: f32| b.nearest(scene, &cam.ray(pos + egui::Vec2::angled(k as f32 * std::f32::consts::FRAC_PI_4) * d), &|_| true).is_some();
                let on: [[bool; 2]; 4] = std::array::from_fn(|k| [at(k, THIN_BODY_PX), at(k, -THIN_BODY_PX)]);
                (0..4).any(|k| on[k] == [false; 2] && on[(k + 2) % 4] == [true; 2]) || on.contains(&[false; 2]) && self.slender(scene, cam, h.body)
            }
    }

    /// Thin elements within `THIN_PX` of the pointer, the nearest on the screen first: none of
    /// `exact`, none behind the surface hit, cut away or behind another element.
    pub fn thin_px(&self, scene: &Scene, cam: &Cam, pos: Pos2, q: &Query, exact: &[Hit3]) -> (Vec<Hit3>, ThinCost) {
        let ray = cam.ray(pos);
        // the ray `THIN_PX` aside gives how the tolerance grows with the depth
        let side = cam.ray(pos + egui::vec2(THIN_PX, 0.0));
        let (base, k) = ((side.origin - ray.origin).length() * 1.5, (side.dir - ray.dir).length() * 1.5);
        let real = |h: &&Hit3| self.list[h.body].rank == 0 && !super::pick::is_grid(h.target);
        let front = exact.iter().filter(real).map(|h| h.t).fold(f32::INFINITY, f32::min);
        // the surface seen at an angle is some way deeper beside the pointer
        let max_t = front + 4.0 * (base + k * front);
        let (ids, boxes) = self.beside(scene, &ray, q, base, k, max_t, THIN_BOXES);
        let mut cost = ThinCost { boxes, ..Default::default() };
        let mut found: Vec<(f32, Hit3)> = vec![];
        for i in ids {
            let b = &self.list[i];
            let Some(target) = b.target.filter(|t| b.rank == 0 && !super::pick::is_grid(*t)) else { continue };
            if !q.clip.may_show(&b.aabb) || exact.iter().any(|h| h.target == target && h.t <= front) {
                continue;
            }
            let mut best: Option<(f32, f32, Vec3, Vec3)> = None;
            let left = THIN_TRIS - cost.tris;
            let mut n = 0;
            b.tris_beside(scene, &ray, base, k, &mut |[u, v, w]| {
                n += 1;
                let face = facing(u, v, w, ray.dir);
                for (s, e) in [(u, v), (v, w), (w, u)] {
                    let p = super::math::ray_segment(&ray, s, e);
                    let (px, t) = (cam.px_dist(p, pos), (p - ray.origin).dot(ray.dir));
                    // two faces share the edge: the one turned to the eye gives the normal
                    let nearer = |x: (f32, f32, Vec3, Vec3)| match (px - x.0, t - x.1) {
                        (a, b) if a.abs() < 0.01 && b.abs() < 1e-3 => face.dot(ray.dir) < x.3.dot(ray.dir),
                        _ => (px, t) < (x.0, x.1),
                    };
                    if px <= THIN_PX && t > 0.0 && t < max_t && best.is_none_or(nearer) && q.keeps(p) {
                        best = Some((px, t, p, face));
                    }
                }
                n < left
            });
            cost.tris += n;
            if let Some((px, t, point, normal)) = best {
                let hit = Hit3 { body: i, target, t, point, normal };
                match found.iter_mut().find(|f| f.1.target == target) {
                    Some(f) if f.0 <= px => {}
                    Some(f) => *f = (px, hit),
                    None => found.push((px, hit)),
                }
            }
            if cost.tris >= THIN_TRIS {
                break;
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.t.total_cmp(&b.1.t)));
        let mut out = vec![];
        for (_, h) in found {
            if out.len() == THIN_MANY || cost.rays + 3 * BODY_PROBES.len() + FACE_PROBES.len() + 1 > THIN_RAYS {
                break;
            }
            let Some(at) = cam.to_screen(h.point) else { continue };
            cost.rays += 1;
            let inward = (at - pos).normalized();
            // a body goes on without a gap: the bars of a railing do not, near or far. Three
            // directions: beside a corner of a wall the straight one runs along its edge
            let mut cast = 0;
            let mut goes_on = |a: f32| {
                let dir = egui::emath::Rot2::from_angle(a) * inward;
                BODY_PROBES.into_iter().all(|d| {
                    cast += 1;
                    self.list[h.body].nearest(scene, &cam.ray(at + dir * d), &|_| true).is_some()
                })
            };
            let thick = [0.0, 0.5, -0.5].into_iter().any(&mut goes_on) && !self.slender(scene, cam, h.body);
            cost.rays += cast;
            if thick {
                continue;
            }
            let on = cam.ray(at);
            if !self.covered(scene, &on, q, h.body, (h.point - on.origin).dot(on.dir) - 0.05) {
                cost.rays += FACE_PROBES.len();
                out.push(self.with_face(scene, cam, q, at, inward, h));
            }
        }
        (out, cost)
    }
}

/// Last frame's ray hits under their key.
pub type HitMemo = Option<(HitKey, Vec<super::pick::Hit3>)>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit3d::pick::{Cat, Target};
    use ddc_render::chunks::{Inst, Instanced};
    use ddc_render::glam::{Mat4, Quat};
    use ddc_render::SceneMesh;
    use std::sync::Arc;

    /// xorshift64*: reproducible random input.
    struct Rng(u64);
    impl Rng {
        fn f(&mut self) -> f32 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40) as f32 / (1u64 << 24) as f32
        }
        fn v(&mut self, s: f32) -> Vec3 {
            Vec3::new(self.f(), self.f(), self.f()) * s
        }
    }

    fn soup(rng: &mut Rng, n: usize, extent: f32) -> SceneMesh {
        let mut positions: Vec<[f32; 3]> = vec![];
        let mut triangles: Vec<[u32; 3]> = vec![];
        for i in 0..n {
            if i % 9 == 8 && !triangles.is_empty() {
                triangles.push(triangles[triangles.len() - 1]);
                continue;
            }
            let o = rng.v(extent);
            let base = positions.len() as u32;
            for _ in 0..3 {
                positions.push((o + rng.v(3.0) - Vec3::splat(1.5)).to_array());
            }
            triangles.push([base, base + 1, base + 2]);
        }
        SceneMesh {
            element: 1,
            tag: 0,
            positions,
            triangles,
        }
    }

    fn body(src: Src) -> Body {
        let mut b = Body::own(Target::new(Cat::Mesh, 1), vec![], vec![], 0);
        b.src = src;
        b
    }

    /// The scan this module replaced: every triangle of the body through `for_tris`.
    fn scan(b: &Body, scene: &Scene, r: &Ray, keep: &dyn Fn(f32) -> bool) -> Option<(f32, Vec3)> {
        let mut best: Option<(f32, Vec3)> = None;
        b.for_tris(scene, |[a, bb, c]| {
            if let Some(t) = ray_triangle(r, a, bb, c) {
                if best.is_none_or(|x| t < x.0) && keep(t) {
                    best = Some((t, facing(a, bb, c, r.dir)));
                }
            }
        });
        best
    }

    fn ray(rng: &mut Rng, extent: f32) -> Ray {
        Ray {
            origin: rng.v(extent * 1.4) - Vec3::splat(extent * 0.2),
            dir: (rng.v(2.0) - Vec3::ONE).normalize_or(Vec3::Y),
        }
    }

    #[test]
    fn nearest_equals_the_scan_on_random_rays() {
        let mut rng = Rng(0x1234_5678_9ABC_DEF1);
        let meshes: Vec<SceneMesh> = (0..3).map(|_| soup(&mut rng, 2500, 20.0)).collect();
        let proto = Arc::new(soup(&mut rng, 400, 2.0));
        let inst: Vec<Inst> = (0..20)
            .map(|k| Inst {
                m: Mat4::from_scale_rotation_translation(
                    Vec3::splat(1.0 + rng.f()),
                    Quat::from_rotation_z(rng.f() * 6.0),
                    rng.v(20.0),
                ),
                element: k,
            })
            .collect();
        let scene = Scene::new(meshes).with_instanced(vec![Instanced::new(1, proto, inst)]);
        let own = {
            let m = soup(&mut rng, 300, 20.0);
            Body::own(
                Target::new(Cat::Mesh, 2),
                m.positions.iter().map(|p| Vec3::from(*p)).collect(),
                m.triangles.clone(),
                0,
            )
        };
        let mut bodies = vec![body(Src::Scene(vec![0, 2])), body(Src::Scene(vec![1])), own];
        bodies.extend((0..20).map(|k| body(Src::Inst { g: 0, k })));
        let keep_all = |_: f32| true;
        let keep_far = |t: f32| t > 6.0;
        let mut hits = 0;
        for k in 0..800 {
            let r = ray(&mut rng, 20.0);
            for b in &bodies {
                let keep: &dyn Fn(f32) -> bool = if k % 2 == 0 { &keep_all } else { &keep_far };
                let (a, e) = (b.nearest(&scene, &r, keep), scan(b, &scene, &r, keep));
                match (a, e) {
                    (None, None) => {}
                    (Some((ta, na)), Some((te, ne))) => {
                        hits += 1;
                        // placements run in mesh coordinates, so t agrees to rounding only
                        assert!((ta - te).abs() <= 1e-3 * (1.0 + te), "t {ta} vs {te}");
                        assert!((na - ne).length() < 1e-3, "normal {na} vs {ne}");
                    }
                    (a, e) => panic!("ray#{k}: bvh {a:?} vs scan {e:?}"),
                }
            }
        }
        assert!(hits > 200, "too few hits ({hits}) to compare");
    }

    #[test]
    fn the_editor_and_a_viewer_hit_the_same_distance() {
        let mut rng = Rng(0x0BAD_5EED_1234_5678);
        let meshes: Vec<Arc<SceneMesh>> = (0..3).map(|_| Arc::new(soup(&mut rng, 2500, 20.0))).collect();
        let proto = Arc::new(soup(&mut rng, 400, 2.0));
        let inst: Vec<Inst> = (0..20)
            .map(|k| Inst {
                m: Mat4::from_translation(rng.v(20.0)),
                element: k,
            })
            .collect();
        let mut view = ddc_view::Viewer::from_parts(vec![ddc_view::Part {
            meshes,
            instanced: vec![Instanced::new(1, proto, inst)],
            ..Default::default()
        }]);
        view.fit(1.0);
        let mut bodies = vec![body(Src::Scene(vec![0, 1, 2]))];
        bodies.extend((0..20).map(|k| body(Src::Inst { g: 0, k })));
        let mut hits = 0;
        for x in 0..20 {
            for y in 0..20 {
                let (px, py) = (x as f32 * 30.0 + 15.0, y as f32 * 30.0 + 15.0);
                let r = view.camera.ray(px / 300.0 - 1.0, 1.0 - py / 300.0, 1.0);
                let editor = bodies
                    .iter()
                    .filter_map(|b| b.nearest(view.scene(), &r, &|_| true))
                    .map(|h| h.0)
                    .min_by(f32::total_cmp);
                let viewer = view.pick(px, py, (600, 600)).map(|h| h.t);
                match (editor, viewer) {
                    (None, None) => {}
                    (Some(a), Some(b)) => {
                        hits += 1;
                        assert!((a - b).abs() <= 1e-3 * (1.0 + a), "{a} vs {b}");
                    }
                    (a, b) => panic!("pixel {px} {py}: editor {a:?}, viewer {b:?}"),
                }
            }
        }
        assert!(hits > 50, "too few hits ({hits}) to compare");
    }

    #[test]
    fn hit_key_changes_with_pointer_camera_and_section() {
        use crate::edit3d::math::Cam;
        use ddc_render::Aabb;
        let rect = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0));
        let cam = Cam::from_matrix(Mat4::IDENTITY, Vec3::ZERO, rect);
        let scene = Scene::default();
        let bodies = Bodies::default();
        let q = Query::default();
        let p = Pos2::new(10.0, 20.0);
        let k = HitKey::new(&bodies, &scene, &cam, p, &q);
        assert_eq!(k, HitKey::new(&bodies, &scene, &cam, p, &q), "nothing moved: same key");
        assert_ne!(k, HitKey::new(&bodies, &scene, &cam, Pos2::new(11.0, 20.0), &q));
        let cam2 = Cam::from_matrix(Mat4::from_translation(Vec3::X), Vec3::ZERO, rect);
        assert_ne!(k, HitKey::new(&bodies, &scene, &cam2, p, &q));
        let clip = Query {
            clip: Some(Aabb {
                min: Vec3::ZERO,
                max: Vec3::ONE,
            })
            .into(),
            ..q
        };
        assert_ne!(k, HitKey::new(&bodies, &scene, &cam, p, &clip));
        let mut turned = clip;
        turned.clip.turn = 0.5;
        assert_ne!(HitKey::new(&bodies, &scene, &cam, p, &turned), HitKey::new(&bodies, &scene, &cam, p, &clip));
        let mut plane = q;
        plane.clip.plane = ddc_render::clip::HalfSpace::through(Vec3::ZERO, Vec3::X);
        assert_ne!(k, HitKey::new(&bodies, &scene, &cam, p, &plane));
        assert_ne!(k, HitKey::new(&bodies, &Scene::default().with_cats(vec![]), &cam, p, &q));
        let mut hidden = Bodies::default();
        hidden.mark_unseen(vec![true]);
        assert_ne!(k, HitKey::new(&hidden, &scene, &cam, p, &q), "a category hidden under a still pointer");
    }
}
