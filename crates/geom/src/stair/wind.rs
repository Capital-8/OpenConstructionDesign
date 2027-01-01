// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Winders: wedge steps that carry an L or U stair round its turn in place of the landing.
//!
//! The walking line runs `walk` from the inner side of the flights and round each inner corner on
//! an arc of that radius. Along it the winders have the tread of the flights; along the inner side
//! they share its length equally. With `k` winders, tread `t` and a turn of `q` radians the tread at
//! the inner side is `t - q * walk / k`. What the wedges need beyond the corner they take from the
//! two flights, the same length from each. A front goes from the inner side through its point on
//! the walking line to the outer side.

use std::f64::consts::{FRAC_PI_2, PI};

use super::{arrow_head, right, Ccw, Landing, Stair, StairError, StairPlan};
use crate::math::{v3, V2, V3};
use crate::mesh::Mesh;

/// Tread at the inner side below which a winder is a sliver, not a body.
const SLIVER: f64 = 1e-3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wind {
    /// Wedge steps in the whole turn.
    pub steps: usize,
    /// Walking line, m from the inner side; None: the middle of the flight.
    pub walk: Option<f64>,
    /// Least tread at the inner side, m; None: no limit of the user's own.
    pub inner: Option<f64>,
}

impl Wind {
    /// Fewest winders that carry flights of this width and tread round; `gap` of a U, None for an L.
    /// None: no number of them does, the least tread at the inner side is too large.
    pub fn need(&self, width: f64, tread: f64, gap: Option<f64>) -> Option<usize> {
        let (angle, gap) = gap.map_or((FRAC_PI_2, 0.0), |g| (PI, g));
        let arcs = angle * self.walk.unwrap_or(width / 2.0);
        let room = tread - self.inner.unwrap_or(0.0).max(SLIVER);
        let need = (arcs / room).max((arcs + gap) / tread);
        (room > 0.0 && need.is_finite()).then(|| (need - 1e-9).ceil() as usize)
    }
}

/// Front of a step from edge to edge through its point on the walking line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Front {
    pub left: V2,
    pub walk: V2,
    pub right: V2,
}

/// Points along one edge of a step, each with its part (0..1) of the step.
type Side = Vec<(V2, f64)>;

#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub left: bool,
    /// Walking line, m from the inner side.
    pub walk: f64,
    /// Tread at the inner side, m.
    pub inner: f64,
    /// Length of each flight side the winders take before and after the corner.
    pub reach: f64,
    /// One more than the winders: the last is the first riser of the next flight.
    pub fronts: Vec<Front>,
    /// Walking line round the turn, each point with its distance from the first front.
    pub line: Vec<(V2, f64)>,
    /// Left and right edge of every winder.
    sides: Vec<[Side; 2]>,
}

/// A closed body over a plan ring (counter-clockwise): bottom and top level of every point, and
/// the triangles of the plan.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Body {
    ring: Vec<(V2, f64, f64)>,
    tris: Vec<[usize; 3]>,
}

impl Body {
    /// Between two edges that go the same way, `l` left of `r`; None where they cross.
    fn between(l: &[(V2, f64, f64, f64)], r: &[(V2, f64, f64, f64)]) -> Option<Body> {
        let cut = |p: &(V2, f64, f64, f64)| (p.0, p.2, p.3);
        let ring = r.iter().map(cut).chain(l.iter().rev().map(cut)).collect();
        let at = |i: usize| r.len() + l.len() - 1 - i;
        let area = |a: V2, b: V2, c: V2| (b - a).cross(c - a) / 2.0;
        let (mut i, mut j, mut tris) = (0, 0, vec![]);
        while i + 1 < l.len() || j + 1 < r.len() {
            let on_l = l.get(i + 1).filter(|q| area(l[i].0, r[j].0, q.0) > 1e-12);
            let on_r = r.get(j + 1).filter(|q| area(l[i].0, r[j].0, q.0) > 1e-12);
            let step_l = match (on_l, on_r) {
                (Some(a), Some(b)) => a.1 <= b.1 + 1e-9,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => return None,
            };
            if step_l {
                tris.push([at(i), j, at(i + 1)]);
                i += 1;
            } else {
                tris.push([at(i), j, j + 1]);
                j += 1;
            }
        }
        Some(Body { ring, tris })
    }

    pub(super) fn volume(&self) -> f64 {
        let part = |t: &[usize; 3]| {
            let [a, b, c] = t.map(|i| self.ring[i]);
            let deep = [a, b, c].iter().map(|p| p.2 - p.1).sum::<f64>() / 3.0;
            (b.0 - a.0).cross(c.0 - a.0) / 2.0 * deep
        };
        self.tris.iter().map(part).sum()
    }

    pub(super) fn mesh(&self) -> Mesh {
        let n = self.ring.len() as u32;
        let mut m = Mesh::default();
        m.positions.extend(self.ring.iter().map(|p| v3(p.0.x, p.0.y, p.1)));
        m.positions.extend(self.ring.iter().map(|p| v3(p.0.x, p.0.y, p.2)));
        let mut face = 0;
        let mut add = |t: [u32; 3], f: u32| {
            m.triangles.push(t);
            m.face_of.push(f);
        };
        let level = self.ring.iter().all(|p| (p.2 - self.ring[0].2).abs() < 1e-12);
        for t in &self.tris {
            let [a, b, c] = t.map(|i| i as u32);
            add([a + n, b + n, c + n], face);
            // a sloped top or underside is not flat: a face for each triangle
            face += !level as u32;
        }
        face += level as u32;
        for t in &self.tris {
            let [a, b, c] = t.map(|i| i as u32);
            add([a, c, b], face);
            face += 1;
        }
        for i in 0..n {
            let j = (i + 1) % n;
            add([i, j, j + n], face);
            add([i, j + n, i + n], face);
            face += 1;
        }
        m
    }
}

/// A chain of straight pieces and the distance of each point from its start.
struct Path(Vec<(V2, f64)>);

impl Path {
    fn new(pts: &[V2]) -> Path {
        let mut out: Vec<(V2, f64)> = vec![];
        for &p in pts {
            let s = out.last().map_or(0.0, |q| q.1 + (p - q.0).len());
            if out.last().map_or(true, |q| s > q.1 + 1e-9) {
                out.push((p, s));
            }
        }
        Path(out)
    }

    fn len(&self) -> f64 {
        self.0.last().map_or(0.0, |p| p.1)
    }

    fn at(&self, s: f64) -> V2 {
        let k = self.0.windows(2).position(|w| s <= w[1].1).unwrap_or(self.0.len().saturating_sub(2));
        let (a, b) = (self.0[k], self.0[k + 1]);
        a.0 + (b.0 - a.0) * ((s - a.1) / (b.1 - a.1)).clamp(0.0, 1.0)
    }

    /// Where the ray from `o` through `via` leaves over the path.
    fn hit(&self, o: V2, via: V2) -> Option<f64> {
        let u = via - o;
        let mut best: Option<(f64, f64)> = None;
        for w in self.0.windows(2) {
            let (a, d) = (w[0].0 - o, w[1].0 - w[0].0);
            let den = u.cross(d);
            if den.abs() < 1e-12 {
                continue;
            }
            let (far, part) = (a.cross(d) / den, a.cross(u) / den);
            if far > 1.0 - 1e-9 && (-1e-9..=1.0 + 1e-9).contains(&part) && best.map_or(true, |b| far < b.0) {
                best = Some((far, w[0].1 + part * (w[1].1 - w[0].1)));
            }
        }
        best.map(|b| b.1)
    }

    /// The points from `a` to `b` with their part of the way.
    fn between(&self, a: f64, b: f64) -> Side {
        let mut out = vec![(self.at(a), 0.0)];
        let mid = self.0.iter().filter(|p| p.1 > a + 1e-7 && p.1 < b - 1e-7);
        out.extend(mid.map(|p| (p.0, (p.1 - a) / (b - a))));
        out.push((self.at(b), 1.0));
        out
    }
}

/// Flights the turn stands between: the left edge `o` of the end of the first one, its direction,
/// their width and tread; `gap` between the two of a U, None for an L.
pub(super) struct Between {
    pub o: V2,
    pub dir: V2,
    pub width: f64,
    pub tread: f64,
    pub left: bool,
    pub gap: Option<f64>,
}

impl Between {
    /// The turn, and where the next flight starts (its lower-left corner) and goes.
    pub(super) fn turn(&self, wind: Wind) -> Result<(Turn, V2, V2), StairError> {
        let (w, t, d) = (self.width, self.tread, self.dir);
        let a = wind.walk.unwrap_or(w / 2.0);
        let least = wind.inner.unwrap_or(0.0);
        if !(a.is_finite() && a > 0.0 && a <= w) {
            return Err(StairError::Input("winders: the walking line must lie on the flight"));
        }
        if !(least.is_finite() && least >= 0.0 && least.max(SLIVER) < t) {
            return Err(StairError::Input("winders: the least tread at the inner side must be smaller than the tread"));
        }
        let (angle, gap) = self.gap.map_or((FRAC_PI_2, 0.0), |g| (PI, g));
        let arcs = angle * a;
        if let Some(need) = wind.need(w, t, self.gap).filter(|need| wind.steps < *need) {
            return Err(StairError::Winders { steps: wind.steps, need });
        }
        let k = wind.steps;
        let run = t * k as f64;
        let e = ((run - arcs - gap) / 2.0).max(0.0);
        let inner = (run - arcs) / k as f64;

        // x along the first flight from its end, y from the inner side to the outer one
        let rt = right(d);
        let (io, out) = if self.left { (self.o, rt) } else { (self.o + rt * w, rt * -1.0) };
        let at = |x: f64, y: f64| io + d * x + out * y;
        let quarter = FRAC_PI_2 * a;
        let walk = |s: f64| -> V2 {
            let s1 = s - e;
            if s1 <= 0.0 {
                return at(s, a);
            }
            if s1 <= quarter {
                return at(e + a * (s1 / a).sin(), a * (s1 / a).cos());
            }
            let s2 = s1 - quarter;
            if self.gap.is_none() || s2 <= gap {
                return at(e + a, -s2);
            }
            let s3 = s2 - gap;
            if s3 <= quarter {
                return at(e + a * (s3 / a).cos(), -gap - a * (s3 / a).sin());
            }
            at(e - (s3 - quarter), -gap - a)
        };
        let (inside, outside) = if self.gap.is_some() {
            (
                Path::new(&[at(0.0, 0.0), at(e, 0.0), at(e, -gap), at(0.0, -gap)]),
                Path::new(&[at(0.0, w), at(e + w, w), at(e + w, -gap - w), at(0.0, -gap - w)]),
            )
        } else {
            (
                Path::new(&[at(0.0, 0.0), at(e, 0.0), at(e, -e)]),
                Path::new(&[at(0.0, w), at(e + w, w), at(e + w, -e)]),
            )
        };

        let cross = StairError::Input("winders: the fronts cross; move the walking line outwards or take more winders");
        let mut far = vec![0.0];
        for i in 1..k {
            let s = outside.hit(inside.at(inner * i as f64), walk(t * i as f64)).ok_or(cross.clone())?;
            if s <= far[i - 1] + SLIVER {
                return Err(cross);
            }
            far.push(s);
        }
        if outside.len() <= far[k - 1] + SLIVER {
            return Err(cross);
        }
        far.push(outside.len());

        let pair = |i: V2, o: V2| if self.left { (i, o) } else { (o, i) };
        let fronts = (0..=k)
            .map(|i| {
                let (left, right) = pair(inside.at(inner * i as f64), outside.at(far[i]));
                Front { left, walk: walk(t * i as f64), right }
            })
            .collect();
        let sides = (0..k)
            .map(|i| {
                let near = inside.between(inner * i as f64, inner * (i + 1) as f64);
                let far = outside.between(far[i], far[i + 1]);
                if self.left { [near, far] } else { [far, near] }
            })
            .collect();
        // the arcs in chords of 7.5 degrees, the straight parts by their ends
        let arc = |from: f64| (0..=12).map(move |i| from + quarter * f64::from(i) / 12.0);
        let mut stops: Vec<f64> = std::iter::once(0.0).chain(arc(e)).collect();
        if self.gap.is_some() {
            stops.extend(arc(e + quarter + gap));
        }
        stops.push(run);
        stops.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        let line = stops.into_iter().map(|s| (walk(s), s)).collect();

        let (dir, end) = if self.gap.is_some() { (d * -1.0, at(0.0, -gap)) } else { (out * -1.0, at(e, -e)) };
        let start = if self.left { end } else { outside.at(outside.len()) };
        Ok((Turn { left: self.left, walk: a, inner, reach: e, fronts, line, sides }, start, dir))
    }
}

impl Turn {
    pub fn steps(&self) -> usize {
        self.sides.len()
    }

    /// The winders with their tops; `first` is the top of the first one.
    pub(super) fn treads(&self, first: f64, riser: f64) -> Vec<Landing> {
        let ring = |s: &[Side; 2]| s[1].iter().chain(s[0].iter().rev()).map(|p| p.0).collect::<Vec<_>>().pipe_ccw();
        self.sides.iter().enumerate().map(|(i, s)| Landing { ring: ring(s), top: first + riser * i as f64 }).collect()
    }

    /// An edge (0 left, 1 right) from the first front to the last: points with the steps climbed.
    fn edge(&self, side: usize) -> Vec<(V2, f64)> {
        let mut out: Vec<(V2, f64)> = vec![];
        for (i, s) in self.sides.iter().enumerate() {
            out.extend(s[side].iter().skip((i > 0) as usize).map(|p| (p.0, i as f64 + p.1)));
        }
        out
    }
}

impl Stair {
    /// Body of a winder: flat on top, below on the slope that joins the undersides of the flights.
    fn winder(&self, turn: &Turn, i: usize) -> Option<Body> {
        let top = self.winders.get(i)?.top;
        let under = |p: &(V2, f64)| {
            let z = top - self.riser + self.riser * p.1 - self.waist();
            (p.0, p.1, z.max(self.z.0), top)
        };
        let [l, r] = turn.sides.get(i)?.each_ref().map(|s| s.iter().map(under).collect::<Vec<_>>());
        Body::between(&l, &r)
    }

    /// Bodies of the winders, bottom to top; none for a stair without them.
    pub(super) fn wedges(&self) -> Vec<Body> {
        let Some(t) = &self.turn else { return vec![] };
        (0..t.steps()).filter_map(|i| self.winder(t, i)).collect()
    }

    /// Whether every winder is a body, asked before the stair is accepted.
    pub(super) fn turns(&self) -> bool {
        self.turn.as_ref().map_or(true, |t| self.wedges().len() == t.steps())
    }

    /// Stringers along the turn: the outer one goes round the corner, the inner ones run along the
    /// pieces of the inner side. They continue those of the flights.
    pub(super) fn turn_bands(&self) -> Vec<Body> {
        let (Some((sw, sh)), Some(t)) = (self.stringer, &self.turn) else {
            return vec![];
        };
        let deep = sh * (1.0 + self.slope().powi(2)).sqrt();
        let first = self.winders.first().map_or(self.z.0, |l| l.top);
        let level = |p: &(V2, f64)| (p.0, first + self.riser * p.1);
        let outer: Vec<(V2, f64)> = t.edge(t.left as usize).iter().map(level).collect();
        let inner: Vec<(V2, f64)> = t.edge(!t.left as usize).iter().map(level).collect();
        let mut out = vec![self.band(&outer, sw, t.left, deep)];

        let w = match self.shape {
            super::Shape::U { gap, .. } => sw.min(gap / 2.0),
            _ => sw,
        };
        if w >= 1e-3 {
            let legs = legs(&inner);
            let n = legs.len();
            for (i, leg) in legs.iter().enumerate() {
                let (from, to) = match (self.shape, n, i) {
                    // the lower one stops against the upper one, as those of the flights do
                    (super::Shape::L { .. }, 2, 0) => (0.0, w),
                    (super::Shape::U { .. }, 1, 0) | (super::Shape::U { .. }, 3, 1) => (w, w),
                    _ => (0.0, 0.0),
                };
                if let Some(leg) = shorter(leg, from, to) {
                    out.push(self.band(&leg, w, !t.left, deep));
                }
            }
        }
        out.into_iter().flatten().collect()
    }

    /// A stringer of width `w` right or left of the edge, its top on the edge's levels.
    fn band(&self, edge: &[(V2, f64)], w: f64, to_right: bool, deep: f64) -> Option<Body> {
        let n = edge.len();
        let normal = |i: usize| {
            let d = edge[i + 1].0 - edge[i].0;
            right(d * (1.0 / d.len().max(1e-12))) * if to_right { 1.0 } else { -1.0 }
        };
        let side = |off: f64| -> Vec<(V2, f64, f64, f64)> {
            (0..n)
                .map(|i| {
                    let (a, b) = (normal(i.saturating_sub(1).min(n - 2)), normal(i.min(n - 2)));
                    let (p, z) = edge[i];
                    let part = i as f64 / (n - 1) as f64;
                    (p + (a + b) * (off / (1.0 + a.dot(b))), part, (z - deep).max(self.z.0), z)
                })
                .collect()
        };
        let (on, off) = (side(0.0), side(w));
        if to_right { Body::between(&on, &off) } else { Body::between(&off, &on) }
    }

    /// Edges for railings (left, right) of a stair with winders: the points stand on the nosings.
    pub(super) fn turn_edges(&self, t: &Turn) -> [Vec<V3>; 2] {
        let first = self.winders.first().map_or(self.z.0, |l| l.top);
        [0, 1].map(|e| {
            let mut out = vec![];
            if let Some(f) = self.flights.first() {
                let a = f.start + f.right() * (f.width * e as f64);
                out.push(v3(a.x, a.y, f.z0 + self.riser));
            }
            out.extend(t.edge(e).iter().map(|p| v3(p.0.x, p.0.y, first + self.riser * p.1)));
            if let Some(f) = self.flights.last() {
                let b = f.start + f.right() * (f.width * e as f64) + f.dir * (self.tread * f.treads() as f64);
                out.push(v3(b.x, b.y, f.z0 + self.riser * f.risers as f64));
            }
            out.dedup_by(|x, y| (*x - *y).len() < 1e-9);
            out
        })
    }

    /// Plan of a stair with winders: a line for every front, the arrow on the walking line.
    pub(super) fn turn_plan(&self, t: &Turn, cut_z: f64) -> StairPlan {
        let mut p = StairPlan::default();
        let [f1, f2] = self.flights[..] else { return p };
        let step = self.tread;
        let front = |f: &super::Flight, i: usize| {
            let left = f.start + f.dir * (step * i as f64);
            let from_left = if t.left { t.walk } else { f.width - t.walk };
            Front { left, walk: left + f.right() * from_left, right: left + f.right() * f.width }
        };
        let mut fronts: Vec<Front> = (0..f1.treads()).map(|i| front(&f1, i)).collect();
        fronts.extend(&t.fronts);
        fronts.extend((1..f2.risers).map(|i| front(&f2, i)));

        p.outline = vec![f1.ring(step), f2.ring(step)];
        let ring = t.edge(1).into_iter().chain(t.edge(0).into_iter().rev()).map(|q| q.0);
        p.outline.push(ring.collect::<Vec<_>>().pipe_ccw());
        let above = |i: usize| self.z.0 + self.riser * (i + 1) as f64 > cut_z + 1e-9;
        for (i, f) in fronts.iter().enumerate() {
            let side = if above(i) { &mut p.above } else { &mut p.below };
            side.push((f.left, f.right));
        }

        let cut = (0..fronts.len()).find(|&i| above(i));
        let end = cut.unwrap_or(fronts.len() - 1);
        let mut walk = vec![fronts[0].walk];
        if end >= f1.treads() {
            let gone = step * (end - f1.treads()).min(t.steps()) as f64;
            walk.extend(t.line.iter().filter(|q| q.1 < gone - 1e-9).map(|q| q.0));
        }
        if end > f1.treads() + t.steps() {
            walk.extend(t.line.last().map(|q| q.0));
        }
        walk.push(if end == 0 { fronts[0].walk + f1.dir * (step / 2.0) } else { fronts[end].walk });
        walk.dedup_by(|a, b| (*a - *b).len() < 1e-9);
        if let Some(i) = cut {
            let ahead = if i == 0 { f1.dir } else { fronts[i].walk - fronts[i - 1].walk };
            let ahead = ahead * (1.0 / ahead.len().max(1e-12));
            let a = if i == 0 { fronts[0].left } else { (fronts[i - 1].left + fronts[i].left) * 0.5 };
            let b = match fronts.get(i + 1) {
                Some(n) => (fronts[i].right + n.right) * 0.5,
                None => fronts[i].right + ahead * (step / 2.0),
            };
            p.cut = Some([a, a + (b - a) * 0.45 + ahead * (step * 0.3), b]);
        }
        p.head = arrow_head(&walk, step);
        p.arrow = walk;
        p
    }
}

/// The straight pieces of an edge.
fn legs(edge: &[(V2, f64)]) -> Vec<Vec<(V2, f64)>> {
    let mut out: Vec<Vec<(V2, f64)>> = vec![];
    for w in edge.windows(2) {
        let d = w[1].0 - w[0].0;
        match out.last_mut() {
            Some(l) if (l[1].0 - l[0].0).cross(d).abs() < 1e-9 => l.push(w[1]),
            _ => out.push(w.to_vec()),
        }
    }
    out
}

/// A straight piece without its first `from` and last `to` metres; None when nothing is left.
fn shorter(leg: &[(V2, f64)], from: f64, to: f64) -> Option<Vec<(V2, f64)>> {
    let (a, b) = (leg.first()?.0, leg.last()?.0);
    let long = (b - a).len();
    if long - from - to < SLIVER {
        return None;
    }
    let at = |s: f64| -> (V2, f64) {
        let gone = |q: &(V2, f64)| (q.0 - a).len();
        let w = leg.windows(2).find(|w| s <= gone(&w[1])).unwrap_or(&leg[leg.len() - 2..]);
        let k = ((s - gone(&w[0])) / (gone(&w[1]) - gone(&w[0]))).clamp(0.0, 1.0);
        (w[0].0 + (w[1].0 - w[0].0) * k, w[0].1 + (w[1].1 - w[0].1) * k)
    };
    let mut out = vec![at(from)];
    let inside = |q: &&(V2, f64)| (from + 1e-7..long - to - 1e-7).contains(&(q.0 - a).len());
    out.extend(leg.iter().filter(inside).copied());
    out.push(at(long - to));
    Some(out)
}

#[cfg(test)]
#[path = "wind_tests.rs"]
mod tests;
