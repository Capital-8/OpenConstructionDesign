// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! What lies under a point of a family's picture, in plan, in elevation and in 3D, and what
//! pulling it changes: a side of a body with the parameters that move it, or a dimension.
//! Every view asks with a [`Ray`], so one answer serves them all.

use super::doc::{deg, mm, FamDoc};
use super::drag::{self, Handle, Stop};
use super::expr::{self, Expr, ANGLE, LENGTH};
use super::ext::{AngleSrc, Cons};
use super::side::{corners, normal, through, Skin};
pub use super::side::{face_at, faces_at, Face, Ray, Reach, Round};
use super::{Axis, Built, Family, FamilyError, Kind, Lod, Resolved, Value};
use crate::math::V3;

/// Parameters looked at for one family.
const MAX_PROBED: usize = 48;
/// Triangles asked about one side or body whose mesh became another.
const SAMPLED: usize = 24;
/// Sine squared of 10 degrees: nearer to the line of sight a pull would leap, so it is refused.
const SLANT: f64 = 0.03;
/// Turn of one piece of a drawn arc.
const ARC_STEP: f64 = 0.1;
/// The round step of an angle.
const ANGLE_STEP: f64 = 5.0 * std::f64::consts::PI / 180.0;

/// What a pull changes.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Param(String),
    /// The dimension that states a plain number: its place among dim, eq, align and angle.
    Dim(usize),
}

/// A turn about a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    pub centre: V3,
    /// Unit length; counter-clockwise about it is positive.
    pub axis: V3,
    /// Radians turned for one radian of the value.
    pub rate: f64,
}

/// Something held by the pointer and the value it drives.
#[derive(Clone, Debug, PartialEq)]
pub struct Pull {
    pub what: What,
    /// The value before the pull, m or rad.
    pub value: f64,
    pub from: V3,
    /// Unit direction in which the held thing moves.
    pub along: V3,
    /// Metres the held thing moves for one metre or radian of the value.
    pub speed: f64,
    /// Set when the value is an angle: the held thing goes round and `along` is its way at first.
    pub turn: Option<Turn>,
    /// The body changes its size; otherwise it is only moved.
    pub resizes: bool,
}

impl Pull {
    fn travel(&self, ray: &Ray) -> Option<f64> {
        let (b, w) = (self.along.dot(ray.dir), self.from - ray.from);
        let d = 1.0 - b * b;
        (d > SLANT).then(|| (b * ray.dir.dot(w) - self.along.dot(w)) / d)
    }

    /// The point under the pointer in the plane the held thing turns in.
    fn swung(&self, t: &Turn, ray: &Ray) -> Option<V3> {
        let d = ray.dir.dot(t.axis);
        (d * d > SLANT).then(|| ray.at((self.from - ray.from).dot(t.axis) / d))
    }

    /// The same pull taken where the pointer is, so that the value does not jump at the start.
    pub fn held_by(mut self, ray: &Ray) -> Pull {
        if let Some(t) = self.turn {
            let arm = |p: V3| t.axis.cross(p - t.centre);
            if let Some(p) = self.swung(&t, ray).filter(|p| arm(*p).len() > 1e-3) {
                let a = arm(p);
                self.along = a * (1.0 / a.len());
                self.speed = a.len() * t.rate;
                self.from = p;
            }
        } else if let Some(s) = self.travel(ray) {
            self.from = self.from + self.along * s;
        }
        self
    }

    /// The value with the held thing under the pointer; an angle up to half a turn either way.
    /// `None`: it moves along the line of sight or nearly so, and this view cannot pull it.
    pub fn value_at(&self, ray: &Ray) -> Option<f64> {
        (self.speed.abs() > 1e-9).then_some(())?;
        let Some(t) = self.turn else { return Some(self.value + self.travel(ray)? / self.speed) };
        let flat = |p: V3| (p - t.centre) - t.axis * (p - t.centre).dot(t.axis);
        let (a, b) = (flat(self.from), flat(self.swung(&t, ray)?));
        (b.len() > 1e-6).then(|| self.value + t.axis.dot(a.cross(b)).atan2(a.dot(b)) / t.rate)
    }

    /// The round step of the value: that of a length in these units, or 5 degrees.
    pub fn step(&self, imperial: bool) -> f64 {
        if self.turn.is_some() {
            ANGLE_STEP
        } else {
            drag::step_of(imperial)
        }
    }

    /// [`Self::value_at`] in round steps and inside the limits; `step` 0: as it comes.
    pub fn aim(&self, f: &Family, ray: &Ray, step: f64) -> Option<(f64, Option<Stop>)> {
        let v = drag::snap(self.value_at(ray)?, step);
        Some(match &self.what {
            What::Param(p) => drag::settle(f, p, v),
            // the two planes keep their order
            What::Dim(_) if self.value < 0.0 => (v.min(-0.001), None),
            What::Dim(_) => (v.max(0.001), None),
        })
    }
}

fn comp(v: V3, k: usize) -> f64 {
    [v.x, v.y, v.z][k]
}

/// How one parameter changes the shape, for a small step `d` of it.
#[derive(Clone, Debug)]
enum How {
    /// The mesh keeps its triangles: metres each of its points moves for one unit of the value.
    Points(Vec<V3>),
    /// The mesh is another one: a side is found again by its body and its place.
    Shape(Box<Built>, f64),
}

#[derive(Clone, Debug)]
struct Move {
    name: String,
    value: f64,
    angle: bool,
    how: How,
}

/// How every point of a shape moves with each free length and angle: found once for a shape,
/// then every question about a point is answered without a rebuild.
#[derive(Clone, Debug)]
pub struct Moves {
    pub base: Built,
    by: Vec<Move>,
}

/// A point of a side, the normal there and how fast the side moves along it.
type Sample = (V3, V3, f64);

/// The body of `b` that is the `part`-th of `was`, counted among those of its name.
fn same_part(was: &Built, part: usize, b: &Built) -> Option<usize> {
    let name = &was.parts.get(part)?.name;
    let nth = was.parts[..part].iter().filter(|p| p.name == *name).count();
    b.parts.iter().enumerate().filter(|(_, p)| p.name == *name).nth(nth).map(|x| x.0)
}

/// Lowest and highest of some speeds.
fn spread(v: impl Iterator<Item = f64>) -> (f64, f64) {
    v.fold((f64::MAX, f64::MIN), |(a, b), s| (a.min(s), b.max(s)))
}

/// The turn of a rigid thing whose corners `c` move with the speeds `u`.
fn rigid(c: [V3; 3], u: [V3; 3]) -> Option<Turn> {
    let (e1, u1) = (c[1] - c[0], u[1] - u[0]);
    let l = e1.len();
    if l < 1e-9 {
        return None;
    }
    let (e1, u1) = (e1 * (1.0 / l), u1 * (1.0 / l));
    let (v, w) = (c[2] - c[0], u[2] - u[0]);
    let k = v.dot(e1);
    let (e2, u2) = (v - e1 * k, w - u1 * k);
    let l = e2.len();
    if l < 1e-9 {
        return None;
    }
    let (e2, u2) = (e2 * (1.0 / l), u2 * (1.0 / l));
    let (e3, u3) = (e1.cross(e2), u1.cross(e2) + e1.cross(u2));
    let w = (e1.cross(u1) + e2.cross(u2) + e3.cross(u3)) * 0.5;
    let rate = w.len();
    (rate > 0.01).then(|| Turn { centre: c[0] + w.cross(u[0]) * (1.0 / (rate * rate)), axis: w * (1.0 / rate), rate })
}

/// The turn of a plane from how fast it moves along its normal at some of its points: about the
/// line of it that stays.
fn tilted(at: &[Sample]) -> Option<Turn> {
    let n = at.first()?.1;
    let mean = 1.0 / at.len() as f64;
    let mid = at.iter().fold(V3::default(), |a, s| a + s.0) * mean;
    let w0 = at.iter().map(|s| s.2).sum::<f64>() * mean;
    let e1 = if n.x.abs() < 0.9 { V3 { x: 1.0, y: 0.0, z: 0.0 } } else { V3 { x: 0.0, y: 1.0, z: 0.0 } };
    let e1 = (e1 - n * e1.dot(n)).normalized();
    let e2 = n.cross(e1);
    let (mut a, mut b, mut c, mut r1, mut r2) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (p, _, w) in at {
        let (x, y, w) = ((*p - mid).dot(e1), (*p - mid).dot(e2), w - w0);
        a += x * x;
        b += x * y;
        c += y * y;
        r1 += x * w;
        r2 += y * w;
    }
    let det = a * c - b * b;
    if det <= 1e-12 * (a + c) * (a + c) {
        return None;
    }
    let g = e1 * ((r1 * c - r2 * b) / det) + e2 * ((r2 * a - r1 * b) / det);
    let most = at.iter().map(|s| s.2.abs()).fold(0.0, f64::max);
    let flat = at.iter().all(|(p, _, w)| (w0 + g.dot(*p - mid) - w).abs() < 0.02 * most + 1e-6);
    let rate = g.len();
    (flat && rate > 0.01).then(|| Turn { centre: mid - g * (w0 / (rate * rate)), axis: g.cross(n) * (1.0 / rate), rate })
}

impl Moves {
    /// Builds the shape anew for every free length and angle, so off the UI thread. `None`: it
    /// does not build, or the work was cancelled.
    pub fn find(f: &Family, types: &[(String, Value)], inst: &[(String, Value)], lod: Lod) -> Option<Moves> {
        let base = drag::shape(f, types, inst, lod).ok()?;
        let r = f.resolve(types, inst).ok()?;
        let mut by = vec![];
        for p in f.params.iter().filter(|p| matches!(p.kind, Kind::Length | Kind::Angle) && p.formula.is_none()).take(MAX_PROBED) {
            if crate::cancel::requested() {
                return None;
            }
            let Some(v) = r.num(&p.name) else { continue };
            let angle = p.kind == Kind::Angle;
            let (far, close) = if angle { (1e-3, 1e-4) } else { ((v.abs() * 0.02).max(0.002), (v.abs() * 1e-4).max(5e-5)) };
            let (mut how, mut still) = (None, 0);
            // down when up is past a limit, stands still or makes another mesh; then so little
            // that a count along the length stays
            for d in [far, -far, close, -close] {
                let (t, i) = drag::changed(f, types, inst, &p.name, v + d);
                let Ok(now) = drag::shape(f, &t, &i, lod) else { continue };
                if now.mesh.triangles != base.mesh.triangles || now.mesh.positions.len() != base.mesh.positions.len() {
                    if d.abs() <= close && how.is_none() {
                        how = Some(How::Shape(Box::new(now), d));
                    }
                    continue;
                }
                let m: Vec<V3> = now.mesh.positions.iter().zip(&base.mesh.positions).map(|(a, b)| (*a - *b) * (1.0 / d)).collect();
                if m.iter().any(|s| s.len() > 1e-6) {
                    how = Some(How::Points(m));
                    break;
                }
                still += 1;
                if still == 2 {
                    break;
                }
            }
            by.extend(how.map(|how| Move { name: p.name.clone(), value: v, angle, how }));
        }
        (!crate::cancel::requested()).then_some(Moves { base, by })
    }

    /// How fast the side moves along its normal, at points all over it. `None`: it is gone.
    fn samples(&self, face: &Face, how: &How) -> Option<Vec<Sample>> {
        let m = &self.base.mesh;
        match how {
            How::Points(u) => Some(
                face.band
                    .iter()
                    .flat_map(|&t| m.triangles[t])
                    .map(|i| {
                        let p = m.positions[i as usize];
                        let n = face.normal_at(p);
                        (p, n, u[i as usize].dot(n))
                    })
                    .collect(),
            ),
            How::Shape(now, d) => {
                let part = same_part(&self.base, face.part, now)?;
                if let Some(was) = face.round {
                    // another count of facets lays them elsewhere on the same round
                    let (s, t) = Again::of(now, part, 20.0 * d.abs() + 0.05 * was.radius).along(face.at, face.normal)?;
                    let r = Skin::of(now, part).face(t, normal(corners(now, t))?, face.at + face.normal * s).round?;
                    let off = r.centre - was.centre;
                    let off = off - was.axis * off.dot(was.axis);
                    let out = (face.at - was.centre).normalized().dot(face.normal);
                    let same = off.len() < 1e-6 && r.axis.dot(was.axis) > 1.0 - 1e-6 && r.hollow == was.hollow;
                    return same.then(|| vec![(face.at, face.normal, (r.radius - was.radius) * out / d)]);
                }
                let again = Again::of(now, part, 20.0 * d.abs());
                let mut out = vec![];
                for &t in face.band.iter().step_by((face.band.len() / SAMPLED).max(1)) {
                    let c = corners(&self.base, t);
                    for k in 0..3 {
                        let p = c[k] * 0.8 + (c[(k + 1) % 3] + c[(k + 2) % 3]) * 0.1;
                        out.extend(again.along(p, face.normal).map(|(s, _)| (p, face.normal, s / d)));
                    }
                }
                (!out.is_empty()).then_some(out)
            }
        }
    }

    /// The body keeps its size when the side moves by `speed` along `n`.
    fn carried(&self, face: &Face, how: &How, n: V3, speed: f64) -> bool {
        let m = &self.base.mesh;
        let mut body = m.triangles.iter().enumerate().filter(|(t, _)| m.face_of[*t] as usize == face.part);
        match how {
            How::Points(u) => body.all(|(_, t)| t.iter().all(|&i| (u[i as usize].dot(n) - speed).abs() <= 1e-3)),
            How::Shape(now, d) => {
                let Some(part) = same_part(&self.base, face.part, now) else { return false };
                let again = Again::of(now, part, 20.0 * d.abs());
                let all: Vec<usize> = body.map(|x| x.0).collect();
                all.iter().step_by((all.len() / SAMPLED).max(1)).all(|&t| {
                    let c = corners(&self.base, t);
                    let Some(k) = normal(c) else { return true };
                    let p = (c[0] + c[1] + c[2]) * (1.0 / 3.0);
                    again.along(p, k).is_some_and(|(s, _)| (s / d - speed * k.dot(n)).abs() < 0.01)
                })
            }
        }
    }

    fn pull(&self, face: &Face, by: &Move) -> Option<Pull> {
        let at = self.samples(face, &by.how)?;
        let pull = |along: V3, speed: f64, turn: Option<Turn>, resizes: bool| {
            Some(Pull { what: What::Param(by.name.clone()), value: by.value, from: face.at, along, speed, turn, resizes })
        };
        if by.angle {
            return self.turn(face, by, &at).and_then(|(t, resizes)| {
                let along = t.axis.cross(face.at - t.centre);
                let arm = along.len();
                (arm > 1e-3).then(|| pull(along * (1.0 / arm), arm * t.rate, Some(t), resizes))?
            });
        }
        let (lo, hi) = spread(at.iter().map(|s| s.2));
        let speed = (lo + hi) / 2.0;
        // the corners a cut leaves on a round side lie a little inside it
        if hi - lo <= if face.round.is_some() { 0.05 } else { 1e-3 } && speed.abs() >= 0.01 {
            let resizes = face.round.is_some() || !self.carried(face, &by.how, face.normal, speed);
            return pull(face.normal, speed, None, resizes);
        }
        // a round side has no one way to go, so one that is only carried goes the way of its body
        let How::Points(u) = &by.how else { return None };
        let first = u[self.base.mesh.triangles[*face.band.first()?][0] as usize];
        let speed = first.len();
        let whole = face.band.iter().flat_map(|&t| self.base.mesh.triangles[t]).all(|i| (u[i as usize] - first).len() < 1e-3);
        if face.round.is_none() || !whole || speed < 0.01 {
            return None;
        }
        let along = first * (1.0 / speed);
        pull(along, speed, None, !self.carried(face, &by.how, along, speed))
    }

    /// What the side turns about, and whether the rest of its body does not turn with it.
    fn turn(&self, face: &Face, by: &Move, at: &[Sample]) -> Option<(Turn, bool)> {
        let m = &self.base.mesh;
        if let How::Points(u) = &by.how {
            let t = face.band.iter().find_map(|&t| rigid(corners(&self.base, t), m.triangles[t].map(|i| u[i as usize])));
            let goes = |t: &Turn, i: u32| {
                let w = t.axis * t.rate;
                let want = w.cross(m.positions[i as usize] - t.centre);
                (u[i as usize] - want).len() < 0.01 * want.len() + 1e-3
            };
            if let Some(t) = t.filter(|t| face.band.iter().flat_map(|&k| m.triangles[k]).all(|i| goes(t, i))) {
                let body = m.triangles.iter().zip(&m.face_of).filter(|x| *x.1 as usize == face.part).flat_map(|x| *x.0);
                return Some((t, !body.into_iter().all(|i| goes(&t, i))));
            }
        }
        face.round.is_none().then(|| tilted(at))?.map(|t| (t, true))
    }

    /// The parameters that move this side as a whole: first those that change the size of its
    /// body, then those that only carry it along, the faster first.
    pub fn pulls(&self, face: &Face) -> Vec<Pull> {
        let mut out: Vec<Pull> = self.by.iter().filter_map(|m| self.pull(face, m)).collect();
        out.sort_by(|a, b| b.resizes.cmp(&a.resizes).then(b.speed.abs().total_cmp(&a.speed.abs())));
        out
    }

    /// Every side at the place under the pointer and what pulling it can change: that of the
    /// body `selected` first, then those that can be pulled. Another click on the same place
    /// takes the next.
    pub fn all_under(&self, ray: &Ray, reach: Reach, selected: Option<&str>) -> Vec<(Face, Vec<Pull>)> {
        let mut out: Vec<_> = faces_at(&self.base, ray, reach).into_iter().map(|f| { let p = self.pulls(&f); (f, p) }).collect();
        out.sort_by_key(|(f, p)| (selected != Some(f.name.as_str()), p.is_empty()));
        out
    }

    /// The first of [`Self::all_under`].
    pub fn under(&self, ray: &Ray, reach: Reach) -> Option<(Face, Vec<Pull>)> {
        self.all_under(ray, reach, None).into_iter().next()
    }
}

/// Finds a side again in a body built anew with a value a little off.
struct Again<'a> {
    b: &'a Built,
    tris: Vec<(usize, V3)>,
    far: f64,
}

impl<'a> Again<'a> {
    fn of(b: &'a Built, part: usize, far: f64) -> Again<'a> {
        let own = (0..b.mesh.triangles.len()).filter(|&t| b.mesh.face_of[t] as usize == part);
        Again { b, tris: own.filter_map(|t| Some((t, normal(corners(b, t))?))).collect(), far }
    }

    /// How far along `n` the side through `p` stands now, and its triangle there.
    fn along(&self, p: V3, n: V3) -> Option<(f64, usize)> {
        let ray = Ray { from: p - n * self.far, dir: n };
        let like = self.tris.iter().filter(|(_, k)| k.dot(n) > 0.8);
        let at = like.filter_map(|(t, _)| Some((through(corners(self.b, *t), &ray)? - self.far, *t)));
        at.filter(|x| x.0 <= self.far).min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
    }
}

/// The view dimensions are laid out for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Plan,
    Front,
    Side,
    Space,
}

/// A dimension as it is drawn: a line beside the shape, in family coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    /// What its number is; `None`: a formula, which is not pulled.
    pub what: Option<What>,
    /// The constraint it comes from: its place among dim, eq, align and angle.
    pub cons: Option<usize>,
    pub value: f64,
    /// 0 x, 1 y, 2 z.
    pub axis: usize,
    pub ends: [V3; 2],
    /// Metres each end moves along the axis for one metre of the value; of an angle, radians
    /// each end turns for one radian.
    pub speeds: [f64; 2],
    /// The corner of an angle: its line is the arc about it, counter-clockwise from end 0 to end 1.
    pub centre: Option<V3>,
}

impl Mark {
    /// Pulls end 0 or 1; `None` when that end stays.
    pub fn pull(&self, end: usize) -> Option<Pull> {
        let speed = *self.speeds.get(end)?;
        let along = [V3 { x: 1.0, y: 0.0, z: 0.0 }, V3 { x: 0.0, y: 1.0, z: 0.0 }, V3 { x: 0.0, y: 0.0, z: 1.0 }][self.axis];
        let what = self.what.clone().filter(|_| speed.abs() > 0.05)?;
        let (value, from) = (self.value, self.ends[end]);
        let Some(centre) = self.centre else { return Some(Pull { what, value, from, along, speed, turn: None, resizes: true }) };
        let turn = Turn { centre, axis: along, rate: speed };
        let way = along.cross(from - centre);
        let arm = way.len();
        (arm > 1e-9).then(|| Pull { what, value, from, along: way * (1.0 / arm), speed: arm * speed, turn: Some(turn), resizes: true })
    }

    /// The line to draw: two points, or those of the arc.
    pub fn line(&self) -> Vec<V3> {
        let Some(c) = self.centre else { return self.ends.to_vec() };
        let r = self.ends[0] - c;
        let n = ((self.value.abs() / ARC_STEP).ceil() as usize).clamp(1, 180);
        let at = |k: usize| {
            let (s, k) = (self.value * k as f64 / n as f64).sin_cos();
            c + V3 { x: r.x * k - r.y * s, y: r.x * s + r.y * k, z: r.z }
        };
        (0..=n).map(at).collect()
    }
}

fn plane(f: &Family, r: &Resolved, name: &str) -> Option<(usize, f64)> {
    let fixed = f.refs.iter().find(|p| p.name == name).map(|p| (p.axis, r.num(name)));
    let (axis, at) = fixed.or_else(|| f.ext.free_refs.iter().find(|p| p.name == name).map(|p| (p.axis, r.num(name).or(Some(p.guess)))))?;
    let axis = match axis {
        Axis::X => 0,
        Axis::Y => 1,
        Axis::Z => 2,
    };
    Some((axis, at?))
}

/// A point and the direction (rad) of a plane or a reference line seen in plan, as an angle
/// measures it: an x plane runs along +y, a y plane along +x.
fn line_of(f: &Family, r: &Resolved, name: &str) -> Option<([f64; 2], f64)> {
    if let Some(l) = f.ext.lines.iter().find(|l| l.name == name) {
        let num = |e: &Expr| e.eval(&|s| r.nums.get(s).copied()).ok().map(|q| q.v);
        let way = r.num(name).or_else(|| match &l.angle {
            AngleSrc::Expr(e) => num(e),
            AngleSrc::Free(g) => Some(*g),
        })?;
        return Some(([num(&l.at[0])?, num(&l.at[1])?], way));
    }
    match plane(f, r, name)? {
        (0, v) => Some(([v, 0.0], std::f64::consts::FRAC_PI_2)),
        (1, v) => Some(([0.0, v], 0.0)),
        _ => None,
    }
}

/// An angle between two lines, its corner where they meet and its ends at `radius`.
fn angle_mark(f: &Family, r: &Resolved, [a, b]: [&str; 2], value: f64, [radius, z]: [f64; 2]) -> Option<Mark> {
    let ((p, ta), (q, tb)) = (line_of(f, r, a)?, line_of(f, r, b)?);
    let det = ta.cos() * tb.sin() - ta.sin() * tb.cos();
    if det.abs() < 1e-6 {
        return None;
    }
    let s = ((q[0] - p[0]) * tb.sin() - (q[1] - p[1]) * tb.cos()) / det;
    let c = V3 { x: p[0] + s * ta.cos(), y: p[1] + s * ta.sin(), z };
    let end = |t: f64| c + V3 { x: radius * t.cos(), y: radius * t.sin(), z: 0.0 };
    Some(Mark { what: None, cons: None, value, axis: 2, ends: [end(ta), end(ta + value)], speeds: [0.0; 2], centre: Some(c) })
}

/// The dimensions of a shape: those of the text between its planes, then the lengths that
/// `handles` found without one, laid out outside the shape for `view`, `gap` apart (m), and its
/// angles about their corners.
pub fn marks(f: &Family, types: &[(String, Value)], inst: &[(String, Value)], bbox: [V3; 2], handles: &[Handle], view: View, gap: f64) -> Vec<Mark> {
    let Ok(r) = f.resolve(types, inst) else { return vec![] };
    let (mut out, mut arcs): (Vec<Mark>, Vec<Mark>) = (vec![], vec![]);
    for (k, c) in f.ext.cons.iter().enumerate() {
        let (value, a, b, kind) = match c {
            Cons::Dim { value, a, b } => (value, a, b, Kind::Length),
            // angles are measured in plan
            Cons::Angle { value, a, b } if matches!(view, View::Plan | View::Space) => (value, a, b, Kind::Angle),
            _ => continue,
        };
        let Ok(q) = value.eval(&|s| r.nums.get(s).copied()) else { continue };
        let what = match value {
            Expr::Var(n) if f.param(n).is_some_and(|p| p.formula.is_none() && p.kind == kind) => Some(What::Param(n.clone())),
            Expr::Num(_) => Some(What::Dim(k)),
            _ => None,
        };
        let d = if kind == Kind::Angle { 1e-3 } else { (q.v.abs() * 0.02).max(0.002) };
        let moved = |d: f64| match &what {
            Some(What::Param(n)) => {
                let (t, i) = drag::changed(f, types, inst, n, q.v + d);
                f.resolve(&t, &i).ok().map(|r| (f.clone(), r))
            }
            Some(What::Dim(k)) => {
                let mut g = f.clone();
                if let Some(Cons::Dim { value, .. } | Cons::Angle { value, .. }) = g.ext.cons.get_mut(*k) {
                    *value = Expr::Num(expr::q(q.v + d, if kind == Kind::Angle { ANGLE } else { LENGTH }));
                }
                let r = g.resolve(types, inst).ok()?;
                Some((g, r))
            }
            None => None,
        };
        if kind == Kind::Angle {
            let across = V3 { z: 0.0, ..bbox[1] - bbox[0] }.len();
            let Some(mut m) = angle_mark(f, &r, [a, b], q.v, [(across / 4.0).max(2.0 * gap), bbox[0].z]) else { continue };
            let way = |g: &Family, r: &Resolved, n: &str| line_of(g, r, n).map(|l| l.1);
            let speeds = [d, -d].into_iter().find_map(|d| {
                let (g, now) = moved(d)?;
                let of = |n: &str| Some((way(&g, &now, n)? - way(f, &r, n)?) / d);
                Some([of(a)?, of(b)?])
            });
            (m.what, m.cons, m.speeds) = (what, Some(k), speeds.unwrap_or_default());
            arcs.push(m);
            continue;
        }
        let (Some((axis, from)), Some((_, to))) = (plane(f, &r, a), plane(f, &r, b)) else { continue };
        let speeds = [d, -d].into_iter().find_map(|d| {
            let (g, r) = moved(d)?;
            Some([(plane(&g, &r, a)?.1 - from) / d, (plane(&g, &r, b)?.1 - to) / d])
        });
        let at = |v: f64| V3 { x: v, y: v, z: v };
        out.push(Mark { what, cons: Some(k), value: q.v, axis, ends: [at(from), at(to)], speeds: speeds.unwrap_or_default(), centre: None });
    }
    for h in handles {
        let what = Some(What::Param(h.param.clone()));
        if !out.iter().any(|m| m.what == what) {
            out.push(Mark { what, cons: None, value: h.value, axis: h.axis, ends: [h.fixed, h.moving], speeds: [0.0, h.speed], centre: None });
        }
    }
    lay_out(&mut out, bbox, view, gap);
    out.extend(arcs);
    out
}

/// Puts the lines beside the box, the short ones nearer, in rows without overlaps.
fn lay_out(marks: &mut Vec<Mark>, [lo, hi]: [V3; 2], view: View, gap: f64) {
    let unseen = match view {
        View::Plan => Some(2),
        View::Front => Some(1),
        View::Side => Some(0),
        View::Space => None,
    };
    marks.retain(|m| Some(m.axis) != unseen);
    let span = |m: &Mark| {
        let (a, b) = (comp(m.ends[0], m.axis), comp(m.ends[1], m.axis));
        (a.min(b), a.max(b))
    };
    let mut order: Vec<usize> = (0..marks.len()).collect();
    order.sort_by(|&a, &b| {
        let long = |k: usize| span(&marks[k]).1 - span(&marks[k]).0;
        long(a).total_cmp(&long(b))
    });
    let mut rows: [Vec<Vec<(f64, f64)>>; 3] = Default::default();
    for k in order {
        let (s, axis) = (span(&marks[k]), marks[k].axis);
        let free = |r: &Vec<(f64, f64)>| r.iter().all(|o| s.1 <= o.0 + 1e-9 || o.1 <= s.0 + 1e-9);
        let row = rows[axis].iter().position(free).unwrap_or(rows[axis].len());
        if row == rows[axis].len() {
            rows[axis].push(vec![]);
        }
        rows[axis][row].push(s);
        let off = gap * (row + 1) as f64;
        let place = |v: f64| match (view, axis) {
            (View::Plan | View::Space, 0) => V3 { x: v, y: lo.y - off, z: lo.z },
            (View::Plan | View::Space, 1) => V3 { x: lo.x - off, y: v, z: lo.z },
            (View::Front, 0) => V3 { x: v, y: lo.y, z: lo.z - off },
            (View::Side, 1) => V3 { x: hi.x, y: v, z: lo.z - off },
            (View::Side, _) => V3 { x: hi.x, y: lo.y - off, z: v },
            _ => V3 { x: lo.x - off, y: lo.y, z: v },
        };
        let ends = marks[k].ends;
        marks[k].ends = [place(comp(ends[0], axis)), place(comp(ends[1], axis))];
    }
}

/// The dimension under the pointer and the end nearer to it.
pub fn mark_at(marks: &[Mark], ray: &Ray, reach: Reach) -> Option<(usize, usize)> {
    let mut best: Option<(f64, usize, usize)> = None;
    for (k, m) in marks.iter().enumerate() {
        let line = m.line();
        for (i, w) in line.windows(2).enumerate() {
            let Some((off, t, s, _)) = ray.near(w[0], w[1]) else { continue };
            if off <= reach.at(t) && best.is_none_or(|x| off < x.0) {
                best = Some((off, k, usize::from((i as f64 + s) * 2.0 >= (line.len() - 1) as f64)));
            }
        }
    }
    best.map(|(_, k, end)| (k, end))
}

impl FamDoc {
    /// Writes the value a pull ended at, one undo step: a parameter into type `ty` (else the
    /// first) when that holds it, else as its default; a plain dimension into its line.
    pub fn set_pulled(&mut self, ty: Option<&str>, what: &What, v: f64) -> Result<(), FamilyError> {
        let none = |name: &str| FamilyError::Param { name: name.into(), msg: "no such dimension".into() };
        match what {
            What::Param(n) => {
                let f = self.family()?;
                let p = f.param(n).ok_or_else(|| none(n))?;
                let ty = ty.and_then(|t| f.types.iter().find(|x| x.name == t)).or(f.types.first());
                let tail = if p.kind == Kind::Angle { deg(v) } else { mm(v) };
                match ty.filter(|t| t.values.iter().any(|x| x.0 == *n)) {
                    Some(t) => self.set_type_value(&t.name, n, Some(&Value::Num(v))),
                    None => self.set_param(n, p.kind, p.instance, &tail),
                }
            }
            What::Dim(k) => {
                let heads = ["dim", "eq", "align", "angle"];
                let s = self.stmts().into_iter().filter(|s| heads.contains(&s.head.as_str())).nth(*k);
                let s = s.filter(|s| s.head == "dim" || s.head == "angle").ok_or_else(|| none("dim"))?;
                let w: Vec<&str> = s.text.split_whitespace().collect();
                let [_, .., a, b] = w[..] else { return Err(none("dim")) };
                self.replace_stmt(&s, &format!("{} {} {a} {b}", s.head, if s.head == "angle" { deg(v) } else { mm(v) }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "family Desk\nparam W length type 1m\nparam D length type 600mm\nparam H length type 750mm\nparam T length type 50mm\n\
        limit W 500mm 1150mm\nextrude Slab rect(-W/2, 0, W/2, D) z(H - T, H)\nextrude Post rect(-W/2, 0, -W/2 + 80mm, 80mm) z(0, H - T)\n\
        type \"A\" W=1m\n";
    const RIG: &str = "family Rig\nparam W length type 1m\nref L x ~ -500mm\nref R x ~ 500mm\nref C x = 0\nref F y = 0\nref K y ~ 600mm\n\
        eq L C R\ndim W L R\ndim 600mm F K\nextrude B rect(L, F, R, K) z(0, 1m)\n";

    fn moves() -> (Family, Moves) {
        let f = Family::parse(TABLE).unwrap();
        let m = Moves::find(&f, &f.types[0].values, &[], Lod::Medium).unwrap();
        (f, m)
    }

    fn names(p: &[Pull]) -> Vec<&str> {
        p.iter().map(|p| if let What::Param(n) = &p.what { n.as_str() } else { "" }).collect()
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn the_same_side_is_found_in_plan_in_elevation_and_in_space() {
        let (f, m) = moves();
        let reach = Reach::flat(0.01);
        let space = |to: V3| Ray::new(V3 { x: 3.0, y: -2.0, z: 2.0 }, to - V3 { x: 3.0, y: -2.0, z: 2.0 }).unwrap();
        for (start, end) in [
            (Ray::plan(0.495, 0.3), Ray::plan(0.545, 0.3)),
            (Ray::front(0.495, 0.72), Ray::front(0.545, 0.72)),
            (space(V3 { x: 0.5, y: 0.3, z: 0.72 }), space(V3 { x: 0.55, y: 0.3, z: 0.72 })),
        ] {
            let (face, pulls) = m.under(&start, reach).unwrap();
            assert!(face.name == "Slab" && near(face.normal.x.abs(), 1.0) && near(face.at.x, 0.5), "{face:?}");
            assert_eq!(face.triangles.len(), 2);
            assert_eq!(names(&pulls), ["W"]);
            assert!(pulls[0].resizes && near(pulls[0].speed.abs(), 0.5), "{pulls:?}");
            // the held side moves half as fast as the width grows
            let p = pulls[0].clone().held_by(&start);
            assert!(near(p.value_at(&start).unwrap(), 1.0));
            assert!(near(p.aim(&f, &end, 0.01).unwrap().0, 1.1), "{:?}", p.aim(&f, &end, 0.01));
        }
    }

    #[test]
    fn a_side_seen_head_on_is_named_but_not_pulled() {
        let (f, m) = moves();
        let ray = Ray::plan(0.0, 0.3);
        let (face, pulls) = m.under(&ray, Reach::flat(0.01)).unwrap();
        assert!(face.name == "Slab" && near(face.at.z, 0.75) && names(&pulls) == ["H"], "{face:?} {pulls:?}");
        assert_eq!(pulls[0].aim(&f, &ray, 0.01), None);
        assert!(!pulls[0].resizes, "the slab is lifted");
        assert!(m.under(&Ray::plan(2.0, 2.0), Reach::flat(0.01)).is_none());
    }

    #[test]
    fn what_resizes_the_body_comes_before_what_carries_it() {
        let (_, m) = moves();
        let up = Ray::new(V3 { x: 0.2, y: 0.3, z: -1.0 }, V3 { x: 0.0, y: 0.0, z: 1.0 }).unwrap();
        let (face, pulls) = m.under(&up, Reach::flat(0.001)).unwrap();
        assert!(near(face.at.z, 0.7) && names(&pulls) == ["T", "H"], "{pulls:?}");
        assert!(pulls[0].resizes && !pulls[1].resizes);
    }

    #[test]
    fn a_pull_stops_at_the_limit_and_is_written_as_one_step() {
        let (f, m) = moves();
        let (_, pulls) = m.under(&Ray::plan(0.5, 0.3), Reach::flat(0.01)).unwrap();
        let (v, stop) = pulls[0].aim(&f, &Ray::plan(0.9, 0.3), 0.01).unwrap();
        assert_eq!((v, stop), (1.15, Some(Stop { bound: 1.15, upper: true })));
        let mut d = FamDoc::new(TABLE);
        d.set_pulled(Some("A"), &pulls[0].what, v).unwrap();
        d.set_pulled(Some("A"), &What::Param("D".into()), 0.7).unwrap();
        let g = d.family().unwrap();
        assert_eq!(g.type_values("A").unwrap(), [("W".to_string(), Value::Num(1.15))], "the type holds the width");
        let depth = &g.param("D").unwrap().default;
        assert!(matches!(depth, Value::Num(v) if near(*v, 0.7)), "and not the depth: {depth:?}");
        d.undo();
        d.undo();
        assert_eq!(d.text(), TABLE);
    }

    #[test]
    fn a_dimension_is_found_by_its_line_and_pulled_by_its_end() {
        let f = Family::parse(RIG).unwrap();
        let b = drag::shape(&f, &[], &[], Lod::Coarse).unwrap();
        let h = drag::handles(&f, &[], &[]);
        let all = marks(&f, &[], &[], b.bbox, &h, View::Plan, 0.1);
        let what: Vec<_> = all.iter().map(|m| (m.what.clone().unwrap(), m.cons, m.axis)).collect();
        assert_eq!(what, [(What::Param("W".into()), Some(1), 0), (What::Dim(2), Some(2), 1)], "once each");
        assert!(near(all[0].speeds[0], -0.5) && near(all[0].speeds[1], 0.5) && near(all[1].speeds[1], 1.0), "{all:?}");
        let reach = Reach::flat(0.02);
        let drag_to = |from: Ray, to: Ray| {
            let (k, end) = mark_at(&all, &from, reach).unwrap();
            let p = all[k].pull(end).unwrap().held_by(&from);
            let v = p.aim(&f, &to, 0.01).unwrap().0;
            (p.what, v)
        };
        let (w, v) = drag_to(Ray::plan(0.45, -0.11), Ray::plan(0.55, -0.11));
        assert!(w == What::Param("W".into()) && near(v, 1.2), "{v}");
        let (w, v) = drag_to(Ray::plan(-0.45, -0.1), Ray::plan(-0.55, -0.1));
        assert!(w == What::Param("W".into()) && near(v, 1.2), "the other end too: {v}");
        let (w, v) = drag_to(Ray::plan(-0.6, 0.55), Ray::plan(-0.6, 0.75));
        assert!(w == What::Dim(2) && near(v, 0.8), "{v}");
        let mut d = FamDoc::new(RIG);
        d.set_pulled(None, &w, v).unwrap();
        assert!(d.text().contains("dim 800mm F K\n"), "{}", d.text());
        assert!(all[1].pull(0).is_none(), "the fixed plane stays");
        assert_eq!(mark_at(&all, &Ray::plan(0.0, 0.3), reach), None);
    }

    #[test]
    fn dimensions_stand_beside_the_shape_in_every_view() {
        let f = Family::parse(TABLE).unwrap();
        let (types, b) = (&f.types[0].values, moves().1.base);
        let h = drag::handles(&f, types, &[]);
        for (view, axes) in [(View::Plan, [0, 1]), (View::Front, [0, 2]), (View::Side, [1, 2])] {
            let all = marks(&f, types, &[], b.bbox, &h, view, 0.1);
            assert!(!all.is_empty() && all.iter().all(|m| axes.contains(&m.axis)), "{view:?} {all:?}");
            for (k, m) in all.iter().enumerate() {
                let mid = (m.ends[0] + m.ends[1]) * 0.5;
                let ray = match view {
                    View::Plan => Ray::plan(mid.x, mid.y),
                    View::Front => Ray::front(mid.x, mid.z),
                    _ => Ray::side(mid.y, mid.z),
                };
                assert_eq!(mark_at(&all, &ray, Reach::flat(0.01)).map(|x| x.0), Some(k), "{view:?}");
                assert!(face_at(&b, &ray, Reach::flat(0.01)).is_none(), "outside the shape");
            }
        }
        assert_eq!(marks(&f, types, &[], b.bbox, &h, View::Space, 0.1).len(), h.len());
    }

    fn rod(x: f64) -> String {
        format!("{x:.6}mm")
    }

    /// A round top of radius R, a foot of diameter D at X, and a ball of radius B above.
    fn round_table() -> (Family, Moves) {
        let ball: Vec<String> = (0..=12)
            .map(|k| {
                let a = (k as f64 * 15.0 - 90.0).to_radians();
                format!("B * {:.9}, 1.2m {} B * {:.9}", a.cos().max(0.0), if a < 0.0 { "-" } else { "+" }, a.sin().abs())
            })
            .collect();
        let t = format!(
            "family Round\nparam R length type 600mm\nparam D length type 80mm\nparam X length type 200mm\nparam B length type 100mm\nparam H length type 750mm\n\
             extrude Top circle(0, 0, R) z(H - 30mm, H)\nextrude Foot circle(X, 0, D / 2) z(0, H - 30mm)\nrevolve Ball poly({})\n",
            ball.join(", ")
        );
        let f = Family::parse(&t).unwrap();
        let m = Moves::find(&f, &[], &[], Lod::Medium).unwrap();
        (f, m)
    }

    #[test]
    fn a_round_side_is_one_face_with_its_radius() {
        let (f, m) = round_table();
        let start = Ray::plan(0.42, 0.42);
        let (face, pulls) = m.under(&start, Reach::flat(0.02)).unwrap();
        let r = face.round.unwrap();
        assert!(face.name == "Top" && near(r.radius, 0.6) && near(r.centre.x, 0.0) && near(r.centre.y, 0.0) && !r.hollow, "{r:?}");
        let b = &m.base;
        let wall = |t: &usize| b.parts[b.mesh.face_of[*t] as usize].name == "Top" && normal(corners(b, *t)).is_some_and(|n| n.z.abs() < 0.5);
        assert_eq!(face.triangles.len(), (0..b.mesh.triangles.len()).filter(wall).count(), "all of it");
        assert_eq!(names(&pulls), ["R"]);
        assert!(pulls[0].resizes && near(pulls[0].speed, 1.0), "{pulls:?}");
        let k = 1.0 + 0.05 / 0.42f64.hypot(0.42);
        let v = pulls[0].clone().held_by(&start).aim(&f, &Ray::plan(0.42 * k, 0.42 * k), 0.01).unwrap().0;
        assert!(near(v, 0.65), "{v}");
    }

    #[test]
    fn a_round_foot_is_resized_by_its_diameter_and_carried_by_its_place() {
        let (f, m) = round_table();
        // in elevation, on the foot and a little beside its outline
        for x in [0.22, 0.244] {
            let start = Ray::front(x, 0.3);
            let (face, pulls) = m.under(&start, Reach::flat(0.01)).unwrap();
            assert!(face.name == "Foot" && near(face.round.unwrap().radius, 0.04), "{face:?}");
            assert_eq!(names(&pulls), ["D", "X"]);
            assert!(pulls[0].resizes && near(pulls[0].speed, 0.5) && !pulls[1].resizes && near(pulls[1].speed, 1.0), "{pulls:?}");
            let v = pulls[1].clone().held_by(&start).aim(&f, &Ray::front(x + 0.1, 0.3), 0.01).unwrap().0;
            assert!(near(v, 0.3), "{v}");
        }
    }

    #[test]
    fn a_ball_is_one_face_and_a_bevelled_side_stays_flat() {
        let (_, m) = round_table();
        let (face, pulls) = m.under(&Ray::side(0.03, 1.22), Reach::flat(0.001)).unwrap();
        let b = &m.base;
        let own = |t: &usize| b.parts[b.mesh.face_of[*t] as usize].name == "Ball" && normal(corners(b, *t)).is_some();
        assert_eq!(face.triangles.len(), (0..b.mesh.triangles.len()).filter(own).count());
        assert!(face.name == "Ball" && names(&pulls) == ["B"] && (pulls[0].speed - 1.0).abs() < 0.02, "{pulls:?}");
        // a plate with rounded corners: its long side runs out into them
        let c: Vec<String> = [(0.45f64, 0.25f64, 0.0f64), (-0.45, 0.25, 90.0), (-0.45, -0.25, 180.0), (0.45, -0.25, 270.0)]
            .iter()
            .flat_map(|(x, y, a)| (0..=8).map(move |k| (a + k as f64 * 11.25f64).to_radians()).map(move |t| (x + 0.05 * t.cos(), y + 0.05 * t.sin())))
            .map(|(x, y)| format!("{}, {}", rod(x * 1e3), rod(y * 1e3)))
            .collect();
        let f = Family::parse(&format!("family Plate\nextrude P poly({}) z(0, 20mm)\n", c.join(", "))).unwrap();
        let b = drag::shape(&f, &[], &[], Lod::Medium).unwrap();
        let side = face_at(&b, &Ray::plan(0.1, 0.299), Reach::flat(0.01)).unwrap();
        assert!(side.round.is_none() && side.triangles.len() == 2 && near(side.normal.y, 1.0), "{side:?}");
        let a = 39.375f64.to_radians();
        let corner = face_at(&b, &Ray::plan(0.45 + 0.049 * a.cos(), 0.25 + 0.049 * a.sin()), Reach::flat(0.01)).unwrap();
        assert!((corner.round.unwrap().radius - 0.05).abs() < 1e-5 && corner.triangles.len() == 16, "{corner:?}");
    }

    #[test]
    fn a_hidden_wall_does_not_take_the_place_of_the_seen_one() {
        let t = "family Desk\nextrude Slab rect(0, 0, 1m, 1m) z(0.7m, 0.75m)\nextrude Box rect(5mm, 0, 0.5m, 1m) z(0, 0.7m)\n";
        let b = drag::shape(&Family::parse(t).unwrap(), &[], &[], Lod::Medium).unwrap();
        let face = face_at(&b, &Ray::plan(0.004, 0.5), Reach::flat(0.01)).unwrap();
        assert!(face.name == "Slab" && near(face.normal.x, -1.0) && near(face.at.x, 0.0), "{face:?}");
    }

    #[test]
    fn sides_of_two_bodies_at_one_place_are_offered_in_turn() {
        let t = "family Pair\nparam H length type 1m\nextrude Fixed rect(0, 0, 1m, 1m) z(0, 1m)\nextrude Tall rect(0.5m, 0, 2m, 1m) z(0, H)\n";
        let m = Moves::find(&Family::parse(t).unwrap(), &[], &[], Lod::Medium).unwrap();
        let order = |selected| m.all_under(&Ray::plan(0.75, 0.5), Reach::flat(0.01), selected).into_iter().map(|x| x.0.name).collect::<Vec<_>>();
        assert_eq!(order(None), ["Tall", "Fixed"], "the one that can be pulled");
        assert_eq!(order(Some("Fixed")), ["Fixed", "Tall"]);
    }

    #[test]
    fn a_side_seen_almost_head_on_does_not_leap() {
        let (f, m) = moves();
        let at = V3 { x: 0.1, y: 0.3, z: 0.75 };
        let seen = |degrees: f64, dx: f64| {
            let (s, c) = f64::to_radians(degrees).sin_cos();
            Ray::new(at + V3 { x: dx + 5.0 * s, y: 0.0, z: 5.0 * c }, V3 { x: -s, y: 0.0, z: -c }).unwrap()
        };
        let pull = |d: f64| m.under(&seen(d, 0.0), Reach::flat(0.001)).unwrap().1.remove(0).held_by(&seen(d, 0.0));
        assert_eq!(pull(5.0).aim(&f, &seen(5.0, 0.01), 0.0), None, "5 degrees off: 10 mm would be 110");
        let v = pull(45.0).aim(&f, &seen(45.0, -0.01), 0.0).unwrap().0;
        assert!(near(v, 0.76) || near(v, 0.74), "{v}");
    }

    #[test]
    fn a_side_is_found_again_in_another_mesh() {
        // the count of slats changes with any change of the width, up or down
        let t = "family Deck\nparam W length type 1m\nextrude Slab rect(0, 0, W, 1m) z(20mm, 50mm)\nextrude Disc circle(0, 3m, W / 2) z(20mm, 50mm)\n\
                 extrude Slat rect(0, 0, 4mm, 1m) z(0, 10mm) each(i, floor(W / 10mm) + ceil(W / 10mm)) move(i * 5mm, 0, 0)\n";
        let f = Family::parse(t).unwrap();
        let m = Moves::find(&f, &[], &[], Lod::Medium).unwrap();
        assert!(matches!(m.by[0].how, How::Shape(..)), "the case under test");
        let start = Ray::plan(0.999, 0.5);
        let (face, pulls) = m.under(&start, Reach::flat(0.005)).unwrap();
        assert!(face.name == "Slab" && names(&pulls) == ["W"] && pulls[0].resizes && (pulls[0].speed - 1.0).abs() < 1e-4, "{face:?} {pulls:?}");
        let v = pulls[0].clone().held_by(&start).aim(&f, &Ray::plan(1.249, 0.5), 0.01).unwrap().0;
        assert!(near(v, 1.25), "{v}");
        let (face, pulls) = m.under(&Ray::plan(0.35, 3.35), Reach::flat(0.02)).unwrap();
        assert!(face.name == "Disc" && names(&pulls) == ["W"] && (pulls[0].speed - 0.5).abs() < 1e-3, "{pulls:?}");
        assert!(m.under(&Ray::plan(0.5, 0.5), Reach::flat(0.005)).unwrap().1.is_empty(), "the top stays");
    }

    #[test]
    fn a_length_that_only_moves_downwards_is_found() {
        let t = "family Box\nparam W length type 1m\nextrude B rect(0, 0, min(W, 1m), 1m) z(0, 1m)\n";
        let m = Moves::find(&Family::parse(t).unwrap(), &[], &[], Lod::Medium).unwrap();
        assert_eq!(names(&m.under(&Ray::plan(0.999, 0.5), Reach::flat(0.005)).unwrap().1), ["W"]);
    }

    #[test]
    fn a_leaf_is_turned_and_a_slope_tilted_by_pulling() {
        let door = "family Door\nparam Open angle type 30deg\nextrude Leaf rect(0, 0, 1m, 40mm) z(0, 2m) turn(Open, 0, 0)\n";
        let f = Family::parse(door).unwrap();
        let m = Moves::find(&f, &[], &[], Lod::Medium).unwrap();
        let at = |a: f64| {
            let (s, c) = f64::to_radians(a).sin_cos();
            Ray::plan(0.6 * c - 0.02 * s, 0.6 * s + 0.02 * c)
        };
        let (face, pulls) = m.under(&at(30.0), Reach::flat(0.005)).unwrap();
        assert!(near(face.normal.z, 1.0) && names(&pulls) == ["Open"] && !pulls[0].resizes, "{pulls:?}");
        let p = pulls[0].clone().held_by(&at(30.0));
        let (v, _) = p.aim(&f, &at(61.0), p.step(false)).unwrap();
        assert!(near(v, 60f64.to_radians()), "{v}");
        let mut d = FamDoc::new(door);
        d.set_pulled(None, &p.what, v).unwrap();
        assert!(d.text().contains("param Open angle type 60deg\n"), "{}", d.text());

        let ramp = "family Ramp\nparam A angle type 30deg\nextrude R poly(0, 0, 1m, 0, 1m, 1m * sin(A) / cos(A)) dir(y) z(0, 1m)\n";
        let f = Family::parse(ramp).unwrap();
        let m = Moves::find(&f, &[], &[], Lod::Medium).unwrap();
        let at = |a: f64| Ray::front(0.5, 0.5 * a.to_radians().tan());
        let (_, pulls) = m.under(&at(30.0), Reach::flat(0.002)).unwrap();
        assert!(names(&pulls) == ["A"] && pulls[0].resizes, "{pulls:?}");
        let (v, _) = pulls[0].aim(&f, &at(40.4), ANGLE_STEP).unwrap();
        assert!(near(v, 40f64.to_radians()), "{v}");
    }

    #[test]
    fn an_angle_between_lines_is_drawn_as_an_arc_and_pulled() {
        let wedge = |v: &str| {
            format!(
                "family Wedge\nparam Tilt angle type 30deg\nref Base y = 0\nrefline Slope at(0, 0) angle(~10deg)\nangle {v} Base Slope\n\
                 extrude B poly(0, 0, 1m, 0, cos(Slope) * 1m, sin(Slope) * 1m) z(0, 100mm)\n"
            )
        };
        for (text, what, want) in [
            (wedge("Tilt"), What::Param("Tilt".into()), "param Tilt angle type 45deg\n"),
            (wedge("30deg"), What::Dim(0), "angle 45deg Base Slope\n"),
        ] {
            let f = Family::parse(&text).unwrap();
            let b = drag::shape(&f, &[], &[], Lod::Medium).unwrap();
            let all = marks(&f, &[], &[], b.bbox, &[], View::Plan, 0.05);
            assert_eq!((all.len(), all[0].what.as_ref(), all[0].cons), (1, Some(&what), Some(0)));
            assert!(all[0].speeds[0].abs() < 1e-3 && (all[0].speeds[1] - 1.0).abs() < 1e-3, "{all:?}");
            let r = all[0].ends[1].x.hypot(all[0].ends[1].y);
            let at = |a: f64| Ray::plan(r * a.to_radians().cos(), r * a.to_radians().sin());
            assert_eq!(mark_at(&all, &at(7.0), Reach::flat(0.01)), Some((0, 0)));
            assert_eq!(mark_at(&all, &at(28.0), Reach::flat(0.01)), Some((0, 1)));
            assert!(all[0].pull(0).is_none(), "the fixed line stays");
            let p = all[0].pull(1).unwrap();
            let (v, _) = p.aim(&f, &at(44.0), p.step(false)).unwrap();
            let mut d = FamDoc::new(text);
            d.set_pulled(None, &what, v).unwrap();
            assert!(d.text().contains(want), "{}", d.text());
            assert!(marks(&f, &[], &[], b.bbox, &[], View::Front, 0.05).is_empty(), "angles are seen in plan");
        }
    }
}
