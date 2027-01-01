// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The side of a body under the pointer, read from the mesh alone, so a cut or joined body
//! answers as any other: a flat side whole, a round or turned one as one face with its radius.

use super::Built;
use crate::math::V3;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Where the rays of the flat views start, m.
const FAR: f64 = 1e4;
/// A side seen at less than this (sine) is seen edge-on.
const EDGE_ON: f64 = 1e-6;
/// Facets of a round side turn by at most this (cosine of 31 degrees): a circle has 12 or more.
const SMOOTH: f64 = 0.857;
/// Fewer facets in a row are flat sides with a bevel between them, not a round one.
const ROUND_FROM: usize = 4;

type Key = [i64; 3];

/// The line of sight through the pointer, in family coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub from: V3,
    /// Unit length.
    pub dir: V3,
}

impl Ray {
    /// `None` without a direction.
    pub fn new(from: V3, dir: V3) -> Option<Ray> {
        let l = dir.len();
        (l.is_finite() && l > 1e-12).then(|| Ray { from, dir: dir * (1.0 / l) })
    }

    /// Plan: seen from above.
    pub fn plan(x: f64, y: f64) -> Ray {
        Ray { from: V3 { x, y, z: FAR }, dir: V3 { x: 0.0, y: 0.0, z: -1.0 } }
    }

    /// Front elevation: seen along +y.
    pub fn front(x: f64, z: f64) -> Ray {
        Ray { from: V3 { x, y: -FAR, z }, dir: V3 { x: 0.0, y: 1.0, z: 0.0 } }
    }

    /// Side elevation: seen along -x, +y to the right.
    pub fn side(y: f64, z: f64) -> Ray {
        Ray { from: V3 { x: FAR, y, z }, dir: V3 { x: -1.0, y: 0.0, z: 0.0 } }
    }

    pub(super) fn at(&self, t: f64) -> V3 {
        self.from + self.dir * t
    }

    /// The point of the segment nearest to the ray: its distance from the ray, how far along the
    /// ray it lies, its place on the segment from 0 to 1, and the point.
    pub(super) fn near(&self, a: V3, b: V3) -> Option<(f64, f64, f64, V3)> {
        let v = b - a;
        let len = v.len();
        let u = if len > 1e-12 { v * (1.0 / len) } else { V3::default() };
        let (k, w) = (u.dot(self.dir), a - self.from);
        let d = 1.0 - k * k;
        let s = if d > 1e-9 { ((k * self.dir.dot(w) - u.dot(w)) / d).clamp(0.0, len) } else { 0.0 };
        let p = a + u * s;
        let t = (p - self.from).dot(self.dir);
        (t >= 0.0).then(|| ((p - self.at(t)).len(), t, if len > 1e-12 { s / len } else { 0.0 }, p))
    }
}

/// How far from the ray still counts, m: `near` everywhere, and `per_metre` more for each metre
/// of distance, as a perspective view needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    pub near: f64,
    pub per_metre: f64,
}

impl Reach {
    pub fn flat(near: f64) -> Reach {
        Reach { near, per_metre: 0.0 }
    }

    pub(super) fn at(&self, t: f64) -> f64 {
        self.near + self.per_metre * t.max(0.0)
    }
}

/// What a round side turns about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Round {
    /// The point of the axis level with the point under the pointer.
    pub centre: V3,
    pub axis: V3,
    /// At the point under the pointer; the diameter is twice this.
    pub radius: f64,
    /// A bore: the side looks at its axis.
    pub hollow: bool,
    /// The normal along the axis: 0 for a cylinder.
    lean: f64,
}

impl Round {
    fn normal(&self, p: V3) -> Option<V3> {
        let w = p - self.centre;
        let r = w - self.axis * w.dot(self.axis);
        let l = r.len();
        let out = (1.0 - self.lean * self.lean).max(0.0).sqrt() * if self.hollow { -1.0 } else { 1.0 };
        (l > 1e-9).then(|| r * (out / l) + self.axis * self.lean)
    }
}

/// A side of a body.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    /// Index in [`Built::parts`].
    pub part: usize,
    pub name: String,
    /// The point of the side under the pointer.
    pub at: V3,
    /// At that point.
    pub normal: V3,
    /// Triangles of [`Built::mesh`] that make up the side, to mark it.
    pub triangles: Vec<usize>,
    /// Set for a round or turned side.
    pub round: Option<Round>,
    /// The triangles level with the pointer: all of a flat side, one band of a turned one.
    pub(super) band: Vec<usize>,
}

impl Face {
    pub(super) fn normal_at(&self, p: V3) -> V3 {
        self.round.and_then(|r| r.normal(p)).unwrap_or(self.normal)
    }
}

pub(super) fn corners(b: &Built, t: usize) -> [V3; 3] {
    b.mesh.triangles[t].map(|i| b.mesh.positions[i as usize])
}

pub(super) fn normal(c: [V3; 3]) -> Option<V3> {
    let n = (c[1] - c[0]).cross(c[2] - c[0]);
    let l = n.len();
    (l > 1e-14).then(|| n * (1.0 / l))
}

/// Distance along the ray at which it goes through the triangle.
pub(super) fn through(c: [V3; 3], ray: &Ray) -> Option<f64> {
    let (e1, e2) = (c[1] - c[0], c[2] - c[0]);
    let p = ray.dir.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-14 {
        return None;
    }
    let s = ray.from - c[0];
    let u = s.dot(p) / det;
    let q = s.cross(e1);
    let v = ray.dir.dot(q) / det;
    let t = e2.dot(q) / det;
    (u >= -1e-9 && v >= -1e-9 && u + v <= 1.0 + 1e-9 && t >= 0.0).then_some(t)
}

/// A triangle seen edge-on: its distance from the ray, where it starts along the ray, and its
/// point nearest to the ray there.
fn beside(c: [V3; 3], n: V3, ray: &Ray) -> Option<(f64, f64, V3)> {
    let side = n.cross(ray.dir);
    let (mut lo, mut hi, mut near) = (f64::MAX, f64::MIN, f64::MAX);
    for v in c {
        let w = v - ray.from;
        lo = lo.min(w.dot(side));
        hi = hi.max(w.dot(side));
        near = near.min(w.dot(ray.dir));
    }
    let (off, gap) = ((c[0] - ray.from).dot(n), lo.max(-hi).max(0.0));
    let gap = if lo > 0.0 { gap } else { -gap };
    (near >= 0.0).then(|| (off.hypot(gap), near, ray.at(near) + n * off + side * gap))
}

fn key(p: V3) -> Key {
    [p.x, p.y, p.z].map(|v| (v * 1e6).round() as i64)
}

/// Coplanar triangles that hang together.
#[derive(Clone)]
struct Facet {
    tris: Vec<usize>,
    n: V3,
    /// Of its plane, along `n`.
    d: f64,
}

/// A row of facets round one axis, each leaning to it alike and as far from it.
struct Band {
    axis: V3,
    centre: V3,
    lean: f64,
    facets: Vec<Facet>,
}

/// The mesh of one body with its triangles by corner.
pub(super) struct Skin<'a> {
    b: &'a Built,
    at: HashMap<Key, Vec<usize>>,
}

impl<'a> Skin<'a> {
    pub fn of(b: &'a Built, part: usize) -> Skin<'a> {
        let mut at: HashMap<Key, Vec<usize>> = HashMap::new();
        for t in (0..b.mesh.triangles.len()).filter(|&t| b.mesh.face_of[t] as usize == part) {
            for p in corners(b, t) {
                at.entry(key(p)).or_default().push(t);
            }
        }
        Skin { b, at }
    }

    fn keys(&self, tris: &[usize]) -> HashSet<Key> {
        tris.iter().flat_map(|&t| corners(self.b, t).map(key)).collect()
    }

    /// The triangles in the plane of `t` that hang together with it.
    fn facet(&self, t: usize, n: V3) -> Facet {
        let d = corners(self.b, t)[0].dot(n);
        let (mut tris, mut seen, mut k) = (vec![t], HashSet::from([t]), 0);
        while k < tris.len() {
            for p in corners(self.b, tris[k]) {
                for &o in self.at.get(&key(p)).into_iter().flatten() {
                    if !seen.contains(&o) && corners(self.b, o).iter().all(|p| (p.dot(n) - d).abs() < 1e-6) {
                        seen.insert(o);
                        tris.push(o);
                    }
                }
            }
            k += 1;
        }
        Facet { tris, n, d }
    }

    /// The facets that share an edge with `f` at a small angle.
    fn beside(&self, f: &Facet) -> Vec<Facet> {
        let own: HashSet<usize> = f.tris.iter().copied().collect();
        let keys = self.keys(&f.tris);
        let touching: BTreeSet<usize> = keys.iter().flat_map(|k| self.at.get(k).into_iter().flatten().copied()).filter(|t| !own.contains(t)).collect();
        let (mut out, mut seen): (Vec<Facet>, HashSet<usize>) = (vec![], HashSet::new());
        for t in touching {
            let Some(n) = normal(corners(self.b, t)).filter(|_| !seen.contains(&t)) else { continue };
            if n.dot(f.n) < SMOOTH || (n - f.n).len() < 1e-4 {
                continue;
            }
            let g = self.facet(t, n);
            seen.extend(g.tris.iter().copied());
            if self.keys(&g.tris).intersection(&keys).count() > 1 {
                out.push(g);
            }
        }
        out
    }

    /// The row through three facets: the axis their planes stand round, and all that go on with it
    /// in the same steps. The step tells a round side from a flat one that runs out into it.
    fn band(&self, f: &Facet, a: &Facet, b: &Facet) -> Option<Band> {
        let (e1, e2) = (a.n - f.n, b.n - f.n);
        let x = e1.cross(e2);
        if x.len() < 1e-9 {
            return None;
        }
        let axis = x * (1.0 / x.len());
        let (g11, g12, g22) = (e1.dot(e1), e1.dot(e2), e2.dot(e2));
        let (r1, r2, det) = (a.d - f.d, b.d - f.d, g11 * g22 - g12 * g12);
        if det.abs() < 1e-18 {
            return None;
        }
        let centre = e1 * ((r1 * g22 - r2 * g12) / det) + e2 * ((r2 * g11 - r1 * g12) / det);
        let (lean, k, step) = (f.n.dot(axis), f.d - f.n.dot(centre), e1.len());
        let mut facets = vec![f.clone()];
        let mut seen: HashSet<usize> = f.tris.iter().copied().collect();
        let mut i = 0;
        while i < facets.len() {
            for g in self.beside(&facets[i]) {
                let fits = (g.n.dot(axis) - lean).abs() < 1e-4
                    && (g.d - g.n.dot(centre) - k).abs() < 1e-3 * k.abs() + 1e-6
                    && ((g.n - facets[i].n).len() - step).abs() < 0.05 * step;
                if fits && !seen.contains(&g.tris[0]) {
                    seen.extend(g.tris.iter().copied());
                    facets.push(g);
                }
            }
            i += 1;
        }
        Some(Band { axis, centre, lean, facets })
    }

    /// Extent of a facet about its middle meridian and along it.
    fn extent(&self, band: &Band, g: &Facet) -> Option<([f64; 2], f64)> {
        let t = band.axis.cross(g.n);
        let t = (t.len() > 1e-6).then(|| t * (1.0 / t.len()))?;
        let m = g.n.cross(t);
        let (mut a, mut b) = ([f64::MAX, f64::MIN], [f64::MAX, f64::MIN]);
        for p in g.tris.iter().flat_map(|&t| corners(self.b, t)) {
            let w = p - band.centre;
            a = [a[0].min(w.dot(t)), a[1].max(w.dot(t))];
            b = [b[0].min(w.dot(m)), b[1].max(w.dot(m))];
        }
        Some((a, b[1] - b[0]))
    }

    /// The row with the rows above and below it, as far as the surface turns about the axis in
    /// steps of a like size: a ball is one face, and a straight shaft ends where its rounding starts.
    fn turned(&self, band: &Band) -> Vec<usize> {
        let mut all: Vec<(Facet, f64)> = vec![];
        let mut seen: HashSet<usize> = HashSet::new();
        for f in &band.facets {
            seen.extend(f.tris.iter().copied());
            all.push((f.clone(), self.extent(band, f).map_or(0.0, |e| e.1)));
        }
        let mut i = 0;
        while i < all.len() {
            let (f, long) = all[i].clone();
            for g in self.beside(&f) {
                if seen.contains(&g.tris[0]) || (g.n.dot(band.axis) - f.n.dot(band.axis)).abs() < 1e-4 {
                    continue;
                }
                let Some(([lo, hi], l)) = self.extent(band, &g) else { continue };
                if (lo + hi).abs() < 0.5 * (hi - lo) && l < 3.0 * long && long < 3.0 * l {
                    seen.extend(g.tris.iter().copied());
                    all.push((g, l));
                }
            }
            i += 1;
        }
        all.into_iter().flat_map(|f| f.0.tris).collect()
    }

    fn round(&self, f: &Facet, at: V3) -> Option<(Band, Round)> {
        let first = self.beside(f);
        let mut best: Option<Band> = None;
        let mut take = |b: Option<Band>| {
            if let Some(b) = b.filter(|b| best.as_ref().is_none_or(|o| b.facets.len() > o.facets.len())) {
                best = Some(b);
            }
        };
        for (i, a) in first.iter().enumerate() {
            for b in &first[i + 1..] {
                take(self.band(f, a, b));
            }
            for b in self.beside(a).iter().filter(|b| !f.tris.contains(&b.tris[0])) {
                take(self.band(f, a, b));
            }
        }
        let mut b = best.filter(|b| b.facets.len() >= ROUND_FROM)?;
        if b.axis.x + b.axis.y * 1e-3 + b.axis.z * 1e-6 < 0.0 {
            (b.axis, b.lean) = (b.axis * -1.0, -b.lean);
        }
        // the true radius is that of the corners; a cut leaves others on the chords
        let (mut lo, mut hi) = ((f64::MAX, 0.0), (f64::MIN, 0.0));
        for p in b.facets.iter().flat_map(|g| &g.tris).flat_map(|&t| corners(self.b, t)) {
            let w = p - b.centre;
            let h = w.dot(b.axis);
            let r = (w - b.axis * h).len();
            if h < lo.0 - 1e-6 || (h < lo.0 + 1e-6 && r > lo.1) {
                lo = (h, r);
            }
            if h > hi.0 + 1e-6 || (h > hi.0 - 1e-6 && r > hi.1) {
                hi = (h, r);
            }
        }
        let h = (at - b.centre).dot(b.axis);
        let s = if hi.0 - lo.0 > 1e-6 { ((h - lo.0) / (hi.0 - lo.0)).clamp(0.0, 1.0) } else { 0.0 };
        let centre = b.centre + b.axis * h;
        let w = at - centre;
        let round = Round { centre, axis: b.axis, radius: lo.1 + (hi.1 - lo.1) * s, hollow: f.n.dot(w - b.axis * w.dot(b.axis)) < 0.0, lean: b.lean };
        (round.radius > 1e-6).then_some((b, round))
    }

    pub fn face(&self, t: usize, n: V3, at: V3) -> Face {
        let part = self.b.mesh.face_of[t] as usize;
        let name = self.b.parts.get(part).map(|p| p.name.clone()).unwrap_or_default();
        let f = self.facet(t, n);
        match self.round(&f, at) {
            Some((b, r)) => {
                let band = b.facets.iter().flat_map(|g| g.tris.iter().copied()).collect();
                Face { part, name, at, normal: r.normal(at).unwrap_or(n), triangles: self.turned(&b), round: Some(r), band }
            }
            None => Face { part, name, at, normal: n, band: f.tris.clone(), triangles: f.tris, round: None },
        }
    }
}

/// The sides under the pointer, one for each body that has one at that very place. One seen
/// edge-on is a line, taken within `reach` and before the side behind the pointer: in plan the
/// lines of a box are its walls, not its top. Beside a shape, its outline counts within `reach`.
pub fn faces_at(b: &Built, ray: &Ray, reach: Reach) -> Vec<Face> {
    let mut hits: BTreeMap<u32, (f64, usize, V3)> = BTreeMap::new();
    let mut lines: Vec<(f64, f64, usize, V3, V3)> = vec![];
    for t in 0..b.mesh.triangles.len() {
        let c = corners(b, t);
        let Some(n) = normal(c) else { continue };
        if n.dot(ray.dir).abs() < EDGE_ON {
            lines.extend(beside(c, n, ray).filter(|l| l.0 <= reach.at(l.1)).map(|(off, near, at)| (off, near, t, n, at)));
        } else if let Some(d) = through(c, ray) {
            let h = hits.entry(b.mesh.face_of[t]).or_insert((d, t, n));
            if d < h.0 - 1e-9 {
                *h = (d, t, n);
            }
        }
    }
    let front = hits.values().map(|h| h.0).fold(f64::MAX, f64::min);
    // a line behind what is seen does not show
    lines.retain(|l| l.1 <= front + 1e-6);
    lines.sort_by(|a, b| ((a.0 * 1e7).round().total_cmp(&(b.0 * 1e7).round())).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
    let nearest = lines.first().map_or(0.0, |l| l.0);
    let mut of = HashSet::new();
    let mut found: Vec<(usize, V3, V3)> = lines.iter().filter(|l| l.0 <= nearest + 1e-6 && of.insert(b.mesh.face_of[l.2])).map(|l| (l.2, l.3, l.4)).collect();
    if found.is_empty() {
        found = hits.values().filter(|h| h.0 <= front + 1e-6).map(|h| (h.1, h.2, ray.at(h.0))).collect();
    }
    if found.is_empty() {
        let mut rim: Option<(f64, usize, V3, V3)> = None;
        for t in 0..b.mesh.triangles.len() {
            let c = corners(b, t);
            let Some(n) = normal(c).filter(|n| n.dot(ray.dir) < -EDGE_ON) else { continue };
            for k in 0..3 {
                let Some((off, far, _, p)) = ray.near(c[k], c[(k + 1) % 3]) else { continue };
                if off <= reach.at(far) && rim.is_none_or(|r| off < r.0 - 1e-9) {
                    rim = Some((off, t, n, p));
                }
            }
        }
        found.extend(rim.map(|r| (r.1, r.2, r.3)));
    }
    let mut skins: HashMap<usize, Skin> = HashMap::new();
    found
        .into_iter()
        .map(|(t, n, at)| {
            let part = b.mesh.face_of[t] as usize;
            skins.entry(part).or_insert_with(|| Skin::of(b, part)).face(t, n, at)
        })
        .collect()
}

/// The first of [`faces_at`].
pub fn face_at(b: &Built, ray: &Ray, reach: Reach) -> Option<Face> {
    faces_at(b, ray, reach).into_iter().next()
}
