// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Stairs: straight / L / U-shaped flights, the riser/tread rule (2R + T ∈ [0.60, 0.65] m),
//! landings, stringers; path-following railings with posts, balusters and a handrail.
//!
//! A flight is a profile in the (u along the flight, z) plane with a sawtooth of steps on top and an inclined slab
//! below (thickness along the normal), extruded by the width to the right of the direction. Volume = area × width.

use crate::brep::Solid;
use crate::math::{v2, v3, Tol, V2, V3};
use crate::mesh::Mesh;
use crate::poly;
use crate::profile::Profile;

pub mod run;

/// Bounds of the step rule, m.
pub const COMFORT: (f64, f64) = (0.60, 0.65);
/// Rule target when the tread is not given: T = 0.63 − 2R.
pub const COMFORT_TARGET: f64 = 0.63;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Straight,
    /// 90° turn on a square landing of the flight width.
    L {
        left: bool,
        first: Option<usize>,
    },
    /// 180° turn: landing of depth `landing`, gap between flights `gap`.
    U {
        left: bool,
        first: Option<usize>,
        gap: f64,
    },
    /// Spiral stair: sector treads around the core `core` out to `radius`, `turn` rad in total;
    /// `origin` is the core centre.
    Spiral {
        radius: f64,
        core: f64,
        turn: f64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct StairDef {
    /// Midpoint of the bottom line of the first riser.
    pub origin: V2,
    /// Ascent direction of the first flight, rad.
    pub angle: f64,
    pub base_z: f64,
    pub height: f64,
    pub width: f64,
    pub max_riser: f64,
    /// Tread; None means by the rule 2R + T = 0.63.
    pub tread: Option<f64>,
    /// Landing depth of a U-stair (an L-stair always uses the flight width).
    pub landing: f64,
    /// Thickness of the flight slab (along the normal) and of the landing.
    pub thickness: f64,
    /// Stringers (width, height along the normal) on both sides outside the flight.
    pub stringer: Option<(f64, f64)>,
    pub shape: Shape,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StairError {
    Input(&'static str),
    /// 2R + T outside [0.60, 0.65] m.
    Comfort {
        riser: f64,
        tread: f64,
        value: f64,
    },
    /// An L/U-stair flight shorter than two risers.
    Split {
        first: usize,
        total: usize,
    },
}

impl std::fmt::Display for StairError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            StairError::Input(why) => f.write_str(why),
            StairError::Comfort { riser, tread, value } => write!(
                f,
                "2 x riser + tread = {value:.3} m is outside the allowed {:.2}..{:.2} m (riser {riser:.3}, tread {tread:.3}); \
                 change the tread or the riser height",
                COMFORT.0, COMFORT.1
            ),
            StairError::Split { first, total } => write!(
                f,
                "each flight needs 2 risers or more: {first} of {total} risers are in the first flight; \
                 change the split, make the stair straight or lower the riser height"
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    /// Lower-left corner (on the first riser line).
    pub start: V2,
    pub dir: V2,
    pub width: f64,
    pub risers: usize,
    /// Elevation of the bottom of the first riser.
    pub z0: f64,
}

impl Flight {
    pub fn right(&self) -> V2 {
        v2(self.dir.y, -self.dir.x)
    }
    pub fn treads(&self) -> usize {
        self.risers - 1
    }
    /// Plan ring, counter-clockwise.
    pub fn ring(&self, tread: f64) -> Vec<V2> {
        let l = tread * self.treads() as f64;
        let (s, d, r) = (self.start, self.dir, self.right() * self.width);
        vec![s, s + r, s + r + d * l, s + d * l].pipe_ccw()
    }
}

trait Ccw {
    fn pipe_ccw(self) -> Vec<V2>;
}
impl Ccw for Vec<V2> {
    fn pipe_ccw(mut self) -> Vec<V2> {
        if poly::area(&self) < 0.0 {
            self.reverse();
        }
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Landing {
    pub ring: Vec<V2>,
    pub top: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stair {
    pub risers: usize,
    pub riser: f64,
    pub tread: f64,
    pub flights: Vec<Flight>,
    pub landings: Vec<Landing>,
    /// Spiral stair treads: sectors around the core, with the top elevation of each.
    pub winders: Vec<Landing>,
    pub thickness: f64,
    pub stringer: Option<(f64, f64)>,
    pub shape: Shape,
    /// Landing depth of a U-stair.
    pub landing_depth: f64,
    /// Bottom and top elevations.
    pub z: (f64, f64),
    /// A spiral stands on a post round its core (see [`Shape::takes_post`]); off unless asked for.
    pub post: bool,
}

/// Widest spiral core, m, that is still a post; a wider one is an open well.
pub const POST_CORE: f64 = 0.2;

impl Shape {
    /// A spiral whose core is narrow enough to be a post.
    pub fn takes_post(&self) -> bool {
        matches!(self, Shape::Spiral { core, .. } if *core <= POST_CORE + 1e-9)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StairQty {
    pub risers: usize,
    pub treads: usize,
    pub riser: f64,
    pub tread: f64,
    /// 2R + T.
    pub comfort: f64,
    pub run_length: f64,
    pub flight_volume: f64,
    pub landing_volume: f64,
    pub stringer_volume: f64,
    /// The whole stair: flights, landings and stringers.
    pub volume: f64,
    /// Plan area of treads and landings.
    pub walk_area: f64,
}

fn right(d: V2) -> V2 {
    v2(d.y, -d.x)
}

impl StairDef {
    pub fn layout(&self) -> Result<Stair, StairError> {
        let fin = [
            self.height,
            self.width,
            self.max_riser,
            self.thickness,
            self.base_z,
            self.angle,
            self.landing,
        ];
        if fin.iter().any(|v| !v.is_finite()) {
            return Err(StairError::Input("non-finite value"));
        }
        if self.height <= 0.0 || self.width <= 0.0 || self.max_riser <= 0.0 || self.thickness <= 0.0
        {
            return Err(StairError::Input(
                "height, width, max riser, thickness must be > 0",
            ));
        }
        let n = (self.height / self.max_riser - 1e-9).ceil().max(1.0) as usize;
        if n > MAX_RISERS {
            return Err(StairError::Input(TOO_MANY_RISERS));
        }
        let r = self.height / n as f64;
        if let Shape::Spiral { radius, core, turn } = self.shape {
            if !(core > 0.0
                && radius > core
                && turn > 0.0
                && radius.is_finite()
                && turn.is_finite())
            {
                return Err(StairError::Input("spiral: 0 < core < radius and turn > 0"));
            }
        }
        // a spiral's going is its arc on the walk line, half way across the treads
        let t = match self.shape {
            Shape::Spiral { radius, core, turn } => (core + radius) / 2.0 * turn / n as f64,
            _ => self.tread.unwrap_or(COMFORT_TARGET - 2.0 * r),
        };
        if !(t.is_finite() && t > 0.0) {
            return Err(StairError::Input("tread must be > 0"));
        }
        let c = 2.0 * r + t;
        if c < COMFORT.0 - 1e-9 || c > COMFORT.1 + 1e-9 {
            return Err(StairError::Comfort {
                riser: r,
                tread: t,
                value: c,
            });
        }
        let d = v2(self.angle.cos(), self.angle.sin());
        let rt = right(d);
        let w = self.width;
        let p0 = self.origin - rt * (w / 2.0);
        let z0 = self.base_z;
        let fl = |start, dir, risers, z0| Flight {
            start,
            dir,
            width: w,
            risers,
            z0,
        };
        let split = |first: Option<usize>| -> Result<(usize, usize), StairError> {
            let k1 = first.unwrap_or(n.div_ceil(2));
            if k1 < 2 || n < k1 + 2 {
                return Err(StairError::Split {
                    first: k1,
                    total: n,
                });
            }
            Ok((k1, n - k1))
        };
        let rect = |o: V2, u: (f64, f64), v: (f64, f64)| -> Vec<V2> {
            vec![
                o + d * u.0 + rt * v.0,
                o + d * u.1 + rt * v.0,
                o + d * u.1 + rt * v.1,
                o + d * u.0 + rt * v.1,
            ]
            .pipe_ccw()
        };
        let winders: Vec<Landing> = match self.shape {
            Shape::Spiral { radius, core, turn } => {
                let theta = turn / n as f64;
                let c = self.origin;
                let arc = |rad: f64, a: f64, b: f64| -> Vec<V2> {
                    (0..=4)
                        .map(|j| {
                            let x = a + (b - a) * j as f64 / 4.0;
                            c + v2(x.cos(), x.sin()) * rad
                        })
                        .collect()
                };
                (0..n)
                    .map(|i| {
                        let a0 = self.angle + theta * i as f64;
                        let a1 = a0 + theta;
                        let mut ring = arc(radius, a0, a1);
                        ring.extend(arc(core, a1, a0));
                        Landing {
                            ring: ring.pipe_ccw(),
                            top: z0 + r * (i + 1) as f64,
                        }
                    })
                    .collect()
            }
            _ => vec![],
        };
        let (flights, landings) = match self.shape {
            Shape::Spiral { .. } => (vec![], vec![]),
            Shape::Straight => {
                if n < 2 {
                    return Err(StairError::Split { first: n, total: n });
                }
                (vec![fl(p0, d, n, z0)], vec![])
            }
            Shape::L { left, first } => {
                let (k1, k2) = split(first)?;
                let l1 = t * (k1 - 1) as f64;
                let zl = z0 + r * k1 as f64;
                let f2 = if left {
                    fl(p0 + d * l1, v2(-d.y, d.x), k2, zl)
                } else {
                    fl(p0 + d * (l1 + w) + rt * w, rt, k2, zl)
                };
                let land = Landing {
                    ring: rect(p0, (l1, l1 + w), (0.0, w)),
                    top: zl,
                };
                (vec![fl(p0, d, k1, z0), f2], vec![land])
            }
            Shape::U { left, first, gap } => {
                if !(gap.is_finite() && gap >= 0.0 && self.landing > 0.0) {
                    return Err(StairError::Input("U stair: gap >= 0, landing > 0"));
                }
                let (k1, k2) = split(first)?;
                let l1 = t * (k1 - 1) as f64;
                let zl = z0 + r * k1 as f64;
                let (s2, across) = if left {
                    (p0 + d * l1 - rt * gap, (-(w + gap), w))
                } else {
                    (p0 + d * l1 + rt * (2.0 * w + gap), (0.0, 2.0 * w + gap))
                };
                let land = Landing {
                    ring: rect(p0, (l1, l1 + self.landing), across),
                    top: zl,
                };
                (vec![fl(p0, d, k1, z0), fl(s2, -d, k2, zl)], vec![land])
            }
        };
        if let Some((sw, sh)) = self.stringer {
            if !(sw > 0.0 && sh > 0.0) {
                return Err(StairError::Input("stringer size must be > 0"));
            }
        }
        Ok(Stair {
            risers: n,
            riser: r,
            tread: t,
            flights,
            landings,
            winders,
            thickness: self.thickness,
            stringer: self.stringer,
            shape: self.shape,
            landing_depth: self.landing,
            z: (z0, z0 + self.height),
            post: false,
        })
    }
}

/// Area by the shoelace (Gauss) formula for points (u, z).
fn shoelace(p: &[(f64, f64)]) -> f64 {
    let n = p.len();
    (0..n)
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % n]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum::<f64>()
        / 2.0
}

impl Stair {
    fn slope(&self) -> f64 {
        self.riser / self.tread
    }

    /// Vertical thickness of the inclined slab.
    fn waist(&self) -> f64 {
        self.thickness * (1.0 + self.slope().powi(2)).sqrt()
    }

    /// Whether the flight starts on a landing, and whether it ends at one.
    fn at_landings(&self, f: &Flight) -> (bool, bool) {
        let at = |z: f64| self.landings.iter().any(|l| (l.top - z).abs() < 1e-9);
        (at(f.z0), at(f.z0 + self.riser * f.risers as f64))
    }

    /// The part of the flight under the landing it ends at: (length, underside of the landing above
    /// the flight bottom). The last tread lies one riser below the landing, so without it the two
    /// touch only where the landing is thicker than a riser.
    fn under_landing(&self, f: &Flight) -> Option<(f64, f64)> {
        let top = self.riser * f.treads() as f64;
        let under = top + self.riser - self.thickness;
        if !self.at_landings(f).1 || under <= 1e-9 {
            return None;
        }
        let depth = match self.shape {
            Shape::U { .. } => self.landing_depth,
            _ => f.width,
        };
        let long = ((under - top + self.waist()) / self.slope()).min(depth);
        (long > 1e-9).then_some((long, under))
    }

    /// Plan ring of the whole flight, with its part under a landing; the walked part is [`Flight::ring`].
    pub fn flight_ring(&self, f: &Flight) -> Vec<V2> {
        let under = self.under_landing(f).map_or(0.0, |u| u.0);
        let l = self.tread * f.treads() as f64 + under;
        let (s, d, r) = (f.start, f.dir, f.right() * f.width);
        vec![s, s + r, s + r + d * l, s + d * l].pipe_ccw()
    }

    /// Flight profile (u, z measured from the flight bottom), counter-clockwise.
    pub fn flight_profile(&self, f: &Flight) -> Vec<(f64, f64)> {
        let (r, t) = (self.riser, self.tread);
        let m = f.treads();
        let (l, top) = (t * m as f64, r * m as f64);
        let mut p = self.flight_bottom(f);
        if let Some((long, under)) = self.under_landing(f) {
            p.extend([(l + long, under), (l, under)]);
        }
        p.push((l, top));
        for i in (1..m).rev() {
            p.push((t * i as f64, r * (i + 1) as f64));
            p.push((t * i as f64, r * i as f64));
        }
        p.push((0.0, r));
        p.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9);
        p
    }

    /// Flight top for sections: polyline (u, h) with vertical risers.
    pub fn flight_top(&self, f: &Flight) -> Vec<(f64, f64)> {
        let (r, t) = (self.riser, self.tread);
        let l = t * f.treads() as f64;
        let mut p = vec![(0.0, r)];
        for i in 1..f.treads() {
            p.push((t * i as f64, r * i as f64));
            p.push((t * i as f64, r * (i + 1) as f64));
        }
        p.push((l, r * f.treads() as f64));
        if let Some((long, under)) = self.under_landing(f) {
            p.extend([(l, under), (l + long, under)]);
        }
        p
    }

    /// Flight underside for sections: polyline (u, h). A flight from a landing starts at the
    /// underside of the landing, one from the floor on the floor.
    pub fn flight_bottom(&self, f: &Flight) -> Vec<(f64, f64)> {
        let end = self.tread * f.treads() as f64 + self.under_landing(f).map_or(0.0, |u| u.0);
        let floor = if self.at_landings(f).0 {
            -self.thickness
        } else {
            0.0
        };
        let (s, dv) = (self.slope(), self.waist());
        let u0 = (dv + floor) / s;
        if u0 < end && s * end - dv > floor {
            vec![(0.0, floor), (u0, floor), (end, s * end - dv)]
        } else {
            vec![(0.0, floor), (end, floor)]
        }
    }

    /// Stringer profiles (u, z measured from the flight bottom), counter-clockwise.
    fn stringer_profile(&self, f: &Flight, sh: f64) -> Vec<(f64, f64)> {
        let s = self.slope();
        let l = self.tread * f.treads() as f64;
        let hv = sh * (1.0 + s * s).sqrt();
        let (r, top_end) = (self.riser, self.riser + s * l);
        if r - hv >= 0.0 {
            vec![(0.0, r - hv), (l, top_end - hv), (l, top_end), (0.0, r)]
        } else {
            let ub = (hv - r) / s;
            if ub >= l {
                vec![(0.0, 0.0), (l, 0.0), (l, top_end), (0.0, r)]
            } else {
                vec![
                    (0.0, 0.0),
                    (ub, 0.0),
                    (l, top_end - hv),
                    (l, top_end),
                    (0.0, r),
                ]
            }
        }
    }

    pub fn quantities(&self) -> StairQty {
        let mut fv = 0.0;
        let mut sv = 0.0;
        let mut run = 0.0;
        let mut walk = 0.0;
        for f in &self.flights {
            fv += shoelace(&self.flight_profile(f)) * f.width;
            if let Some((sw, sh)) = self.stringer {
                sv += 2.0 * shoelace(&self.stringer_profile(f, sh)) * sw;
            }
            let l = self.tread * f.treads() as f64;
            run += l;
            walk += l * f.width;
        }
        run += self.tread * self.winders.len() as f64;
        let la: f64 = self
            .landings
            .iter()
            .chain(&self.winders)
            .map(|l| poly::area(&l.ring))
            .sum();
        let lv = la * self.thickness;
        // a spiral's newel carries its treads as stringers carry a flight
        if let Some((r, z0, z1)) = self.spiral_newel() {
            sv += poly::area(&r) * (z1 - z0);
        }
        StairQty {
            risers: self.risers,
            treads: self.flights.iter().map(|f| f.treads()).sum::<usize>() + self.winders.len(),
            riser: self.riser,
            tread: self.tread,
            comfort: 2.0 * self.riser + self.tread,
            run_length: run,
            flight_volume: fv,
            landing_volume: lv,
            stringer_volume: sv,
            volume: fv + lv + sv,
            walk_area: walk + la,
        }
    }

    /// Bodies: flights, landings, stringers, winders, one mesh each; a spiral's post is the last.
    pub fn meshes(&self) -> Vec<Mesh> {
        let tol = Tol::default();
        let mut out = vec![];
        // profile (u, z) → extrusion by the width to the right of the direction
        let sweep = |p: &[(f64, f64)], o: V2, d: V2, z0: f64, w: f64| -> Option<Mesh> {
            let pts: Vec<V2> = p.iter().map(|q| v2(q.0, q.1)).collect();
            let pr = Profile::new(pts, vec![], tol).ok()?;
            let m = Solid::extrude(&pr, w, tol).triangulate().ok()?;
            let r = right(d);
            let mut m = m;
            for q in &mut m.positions {
                let xy = o + d * q.x + r * q.z;
                *q = v3(xy.x, xy.y, z0 + q.y);
            }
            Some(m)
        };
        for f in &self.flights {
            out.extend(sweep(
                &self.flight_profile(f),
                f.start,
                f.dir,
                f.z0,
                f.width,
            ));
            if let Some((sw, sh)) = self.stringer {
                let sp = self.stringer_profile(f, sh);
                let r = f.right();
                out.extend(sweep(&sp, f.start - r * sw, f.dir, f.z0, sw));
                out.extend(sweep(&sp, f.start + r * f.width, f.dir, f.z0, sw));
            }
        }
        for l in self.landings.iter().chain(&self.winders) {
            if let Ok(p) = Profile::new(l.ring.clone(), vec![], tol) {
                if let Ok(m) = Solid::extrude(&p, self.thickness, tol)
                    .translated_z(l.top - self.thickness)
                    .triangulate()
                {
                    out.push(m);
                }
            }
        }
        if let Some((r, z0, z1)) = self.spiral_newel() {
            if let Ok(p) = Profile::new(r, vec![], tol) {
                if let Ok(m) = Solid::extrude(&p, z1 - z0, tol)
                    .translated_z(z0)
                    .triangulate()
                {
                    out.push(m);
                }
            }
        }
        out
    }

    /// The core centre of a spiral: a tread ring is its outer arc from the nosing on, then the
    /// core arc back (see layout), so its first and last points lie on one ray from the centre.
    fn spiral_center(&self) -> Option<V2> {
        let Shape::Spiral { radius, core, .. } = self.shape else {
            return None;
        };
        let l = self.winders.first()?;
        let (o, i) = (*l.ring.first()?, *l.ring.last()?);
        Some((o * core - i * radius) * (1.0 / (core - radius)))
    }

    /// Whether a post stands in the core.
    pub fn has_post(&self) -> bool {
        self.post && self.shape.takes_post()
    }

    /// The newel of a spiral: the column round its core, bottom to top (ring, z0, z1).
    fn spiral_newel(&self) -> Option<(Vec<V2>, f64, f64)> {
        let Shape::Spiral { core, .. } = self.shape else {
            return None;
        };
        if !self.has_post() {
            return None;
        }
        let c = self.spiral_center()?;
        let ring = (0..16)
            .map(|k| {
                let a = std::f64::consts::TAU * k as f64 / 16.0;
                c + v2(a.cos(), a.sin()) * core
            })
            .collect();
        Some((ring, self.z.0, self.z.1))
    }

    /// A spiral edge at `rad` from the core centre: the nosing of every tread, then the top tread's end.
    fn spiral_edge(&self, rad: f64) -> Vec<V3> {
        let Some(c) = self.spiral_center() else {
            return vec![];
        };
        let at = |p: V2, z: f64| {
            let d = p - c;
            let q = c + d * (rad / d.len().max(1e-12));
            v3(q.x, q.y, z)
        };
        let mut out: Vec<V3> = self
            .winders
            .iter()
            .filter_map(|l| Some(at(*l.ring.first()?, l.top)))
            .collect();
        // the top tread's outer arc ends half way round its ring
        if let Some(l) = self.winders.last() {
            if let Some(&end) = l.ring.get((l.ring.len() / 2).saturating_sub(1)) {
                out.push(at(end, l.top));
            }
        }
        out
    }

    /// Railing paths (left, right): the edge paths, and for a spiral its core and outer edges.
    pub fn rail_paths(&self) -> [Vec<V3>; 2] {
        match self.shape {
            // left of the ascent is the core side
            Shape::Spiral { radius, core, .. } => {
                [self.spiral_edge(core), self.spiral_edge(radius)]
            }
            _ => self.edge_paths(),
        }
    }

    /// Railing paths along the edges (left, right): points on the nosing line, landings along the edge.
    pub fn edge_paths(&self) -> [Vec<V3>; 2] {
        let (r, t) = (self.riser, self.tread);
        let edge = |f: &Flight, e: usize| -> (V3, V3) {
            let a = f.start + f.right() * (f.width * e as f64);
            let b = a + f.dir * (t * f.treads() as f64);
            (
                v3(a.x, a.y, f.z0 + r),
                v3(b.x, b.y, f.z0 + r * f.risers as f64),
            )
        };
        let mut out: [Vec<V3>; 2] = [vec![], vec![]];
        let Some(&f1) = self.flights.first() else {
            return out;
        };
        for (e, path) in out.iter_mut().enumerate() {
            let (a, b) = edge(&f1, e);
            path.extend([a, b]);
            let Some(f2) = self.flights.get(1) else {
                continue;
            };
            let zl = self.landings[0].top;
            let d = f1.dir;
            let rt = f1.right();
            let w = f1.width;
            let p0 = f1.start;
            let l1 = t * f1.treads() as f64;
            let corners: Vec<V2> = match self.shape {
                Shape::L { left: true, .. } if e == 1 => vec![p0 + d * (l1 + w) + rt * w],
                Shape::L { left: false, .. } if e == 0 => vec![p0 + d * (l1 + w)],
                Shape::U {
                    left: false, gap, ..
                } if e == 0 => {
                    let ld = self.landing_depth;
                    vec![
                        p0 + d * (l1 + ld),
                        p0 + d * (l1 + ld) + rt * (2.0 * w + gap),
                    ]
                }
                Shape::U {
                    left: true, gap, ..
                } if e == 1 => {
                    let ld = self.landing_depth;
                    vec![
                        p0 + d * (l1 + ld) + rt * w,
                        p0 + d * (l1 + ld) - rt * (gap + w),
                    ]
                }
                _ => vec![],
            };
            path.extend(corners.into_iter().map(|c| v3(c.x, c.y, zl)));
            let (a2, b2) = edge(f2, e);
            // the start of the second flight at the landing edge is at the landing elevation
            path.push(v3(a2.x, a2.y, zl));
            path.push(a2);
            path.push(b2);
            path.dedup_by(|x, y| (*x - *y).len() < 1e-9);
        }
        out
    }

    /// Plan view for cut elevation `cut_z`.
    pub fn plan(&self, cut_z: f64) -> StairPlan {
        let (r, t) = (self.riser, self.tread);
        let mut p = StairPlan::default();
        let mut walk: Vec<V2> = vec![];
        let mut cut_at: Option<V2> = None;
        for f in &self.flights {
            p.outline.push(f.ring(t));
            let rw = f.right() * f.width;
            let c0 = f.start + rw * 0.5;
            if walk.last().map_or(true, |q| (*q - c0).len() > 1e-9) {
                walk.push(c0);
            }
            for i in 0..f.risers {
                let a = f.start + f.dir * (t * i as f64);
                let z = f.z0 + r * (i + 1) as f64;
                let seg = (a, a + rw);
                if z <= cut_z + 1e-9 {
                    p.below.push(seg);
                } else {
                    if cut_at.is_none() {
                        // break line: a diagonal across half of the tread
                        let u = (t * i as f64 - t * 0.5).max(0.0);
                        let a = f.start + f.dir * u;
                        let b = a + rw + f.dir * t;
                        p.cut = Some([a, a + (b - a) * 0.45 + f.dir * (t * 0.3), b]);
                        cut_at = Some(f.start + rw * 0.5 + f.dir * (u + t * 0.5));
                    }
                    p.above.push(seg);
                }
            }
            walk.push(f.start + rw * 0.5 + f.dir * (t * f.treads() as f64));
        }
        for l in &self.landings {
            p.outline.push(l.ring.clone());
        }
        // ascent arrow: along the walking line up to the break (or to the end)
        if let Some(c) = cut_at {
            let mut path = vec![walk[0]];
            let mut done = false;
            for w in walk.windows(2) {
                let (a, b) = (w[0], w[1]);
                let ab = b - a;
                let l2 = ab.dot(ab);
                let s = if l2 > 0.0 { (c - a).dot(ab) / l2 } else { -1.0 };
                let off = if l2 > 0.0 {
                    (c - a).cross(ab).abs() / l2.sqrt()
                } else {
                    1.0
                };
                if (0.0..=1.0).contains(&s) && off < 1e-6 {
                    path.push(c);
                    done = true;
                    break;
                }
                path.push(b);
            }
            if done {
                walk = path;
            }
        }
        if walk.len() >= 2 {
            let (a, b) = (walk[walk.len() - 2], walk[walk.len() - 1]);
            let d = (b - a) * (1.0 / (b - a).len().max(1e-12));
            let n = v2(-d.y, d.x);
            let h = (t * 0.6).min(0.25);
            p.head = Some([b - d * h + n * (h * 0.4), b, b - d * h - n * (h * 0.4)]);
        }
        p.arrow = walk;
        p
    }
}

/// Stair plan: outlines, riser lines below/above the cut, break line, arrow.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StairPlan {
    pub outline: Vec<Vec<V2>>,
    pub below: Vec<(V2, V2)>,
    pub above: Vec<(V2, V2)>,
    pub cut: Option<[V2; 3]>,
    pub arrow: Vec<V2>,
    pub head: Option<[V2; 3]>,
}

/// Railing along a path (bottom points: step nosings, landing or floor edge).
#[derive(Clone, Debug, PartialEq)]
pub struct Railing {
    pub path: Vec<V3>,
    pub height: f64,
    pub post_spacing: f64,
    pub baluster_spacing: f64,
    /// Side of the square cross-section of posts and balusters.
    pub post: f64,
    pub baluster: f64,
    /// Handrail: width × height.
    pub rail: (f64, f64),
}

/// Posts and balusters of one railing: 5 km at the usual spacing.
const MAX_BALUSTERS: f64 = 50_000.0;
/// Risers of one stair: a flight up 300 m.
pub(crate) const MAX_RISERS: usize = 2_000;
pub(crate) const TOO_MANY_RISERS: &str =
    "a stair has 1 to 2000 risers: lower the height or raise max_riser";

#[derive(Clone, Debug, PartialEq)]
pub struct RailingLayout {
    pub posts: Vec<V3>,
    pub balusters: Vec<V3>,
    /// Handrail axis (top of the railing).
    pub rail: Vec<V3>,
    pub length: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RailingQty {
    pub length: f64,
    pub posts: usize,
    pub balusters: usize,
    pub post_volume: f64,
    pub baluster_volume: f64,
    pub rail_volume: f64,
}

impl Railing {
    pub fn check(&self) -> Result<(), &'static str> {
        let v = [
            self.height,
            self.post_spacing,
            self.baluster_spacing,
            self.post,
            self.baluster,
            self.rail.0,
            self.rail.1,
        ];
        if v.iter().any(|x| !(x.is_finite() && *x > 0.0)) {
            return Err("railing sizes and spacings must be > 0");
        }
        if self.rail.1 >= self.height {
            return Err("rail higher than railing");
        }
        if self.path.len() < 2
            || self
                .path
                .iter()
                .any(|p| !(p.x.is_finite() && p.y.is_finite() && p.z.is_finite()))
        {
            return Err("railing path needs two finite points");
        }
        let long: f64 = self.path.windows(2).map(|w| (w[1] - w[0]).len()).sum();
        if long / self.post_spacing + long / self.baluster_spacing > MAX_BALUSTERS {
            return Err("a railing has 1 to 50000 posts and balusters: widen post_spacing or baluster_spacing, or shorten the path");
        }
        Ok(())
    }

    /// Posts at vertices and at spacing no greater than the given one; balusters evenly between posts.
    /// A step straight up (a flight that starts at a landing) stands on the post it has, and a path
    /// that comes back to its start has one post there.
    pub fn layout(&self) -> RailingLayout {
        let mut posts: Vec<V3> = vec![];
        let mut bal = vec![];
        let mut len = 0.0;
        for w in self.path.windows(2) {
            let (a, b) = (w[0], w[1]);
            let l = (b - a).len();
            if l < 1e-12 {
                continue;
            }
            len += l;
            if posts.is_empty() {
                posts.push(a);
            }
            if upright(a, b) {
                continue;
            }
            let n = ((l / self.post_spacing - 1e-9).ceil() as usize).max(1);
            for i in 1..=n {
                let p = a + (b - a) * (i as f64 / n as f64);
                let q = a + (b - a) * ((i - 1) as f64 / n as f64);
                let span = l / n as f64;
                let m = ((span / self.baluster_spacing - 1e-9).ceil() as usize).max(1) - 1;
                for j in 1..=m {
                    bal.push(q + (p - q) * (j as f64 / (m + 1) as f64));
                }
                posts.push(p);
            }
        }
        if posts.len() > 2 && (posts[0] - posts[posts.len() - 1]).len() < 1e-6 {
            posts.pop();
        }
        let up = v3(0.0, 0.0, self.height - self.rail.1 / 2.0);
        RailingLayout {
            rail: self.path.iter().map(|p| *p + up).collect(),
            posts,
            balusters: bal,
            length: len,
        }
    }

    pub fn quantities(&self) -> RailingQty {
        let l = self.layout();
        let below = self.height - self.rail.1;
        RailingQty {
            length: l.length,
            posts: l.posts.len(),
            balusters: l.balusters.len(),
            post_volume: l.posts.len() as f64 * self.post * self.post * below,
            baluster_volume: l.balusters.len() as f64 * self.baluster * self.baluster * below,
            rail_volume: self.rail.0 * self.rail.1 * l.length,
        }
    }

    /// Meshes of posts, balusters and handrail links (vertical side faces).
    pub fn meshes(&self) -> Vec<Mesh> {
        let l = self.layout();
        let below = self.height - self.rail.1;
        let mut out = vec![];
        for (pts, s) in [(&l.posts, self.post), (&l.balusters, self.baluster)] {
            for p in pts {
                let h = s / 2.0;
                let ring = [v2(-h, -h), v2(h, -h), v2(h, h), v2(-h, h)].map(|q| v2(p.x, p.y) + q);
                out.push(box_mesh(&ring, &[p.z; 4], below));
            }
        }
        self.rail_links(&mut out);
        out
    }

    /// One body per link of the handrail, mitred with the next one in plan. The section stands
    /// square to the link, so a link is as big as section by length on any slope.
    fn rail_links(&self, out: &mut Vec<Mesh>) {
        let (hw, hh) = (self.rail.0 / 2.0, self.rail.1 / 2.0);
        let axis = self.height - hh;
        let links: Vec<(V3, V3)> = self
            .path
            .windows(2)
            .map(|w| (w[0], w[1]))
            .filter(|(a, b)| (*b - *a).len() > 1e-12)
            .collect();
        let flat = |k: usize| -> Option<(V2, f64)> {
            let (a, b) = links[k];
            let d = v2(b.x - a.x, b.y - a.y);
            (!upright(a, b)).then(|| (d * (1.0 / d.len()), d.len()))
        };
        let back = match (links.first(), links.last()) {
            (Some(a), Some(b)) => links.len() > 2 && (a.0 - b.1).len() < 1e-6,
            _ => false,
        };
        // how far the left face of link `k` runs on past its end (its right face stays as far behind)
        let mitre = |k: usize, next: usize| -> f64 {
            let (Some((d, l)), Some((e, m))) = (flat(k), flat(next)) else {
                return 0.0;
            };
            let run = -hw * d.cross(e) / (1.0 + d.dot(e)).max(1e-9);
            // a hairpin or a link shorter than its mitre ends square
            if d.dot(e) < -0.5 || run.abs() * 2.0 > l.min(m) {
                0.0
            } else {
                run
            }
        };
        let n = links.len();
        for (k, &(a, b)) in links.iter().enumerate() {
            let Some((d, l)) = flat(k) else {
                let side = (0..k)
                    .rev()
                    .chain(k + 1..n)
                    .find_map(flat)
                    .map_or(v2(1.0, 0.0), |f| f.0);
                let (u, v) = (side * hh, v2(-side.y, side.x) * hw);
                let c = v2(a.x, a.y);
                let z = a.z.min(b.z) + axis;
                out.push(box_mesh(
                    &[c - u - v, c + u - v, c + u + v, c - u + v],
                    &[z; 4],
                    (b.z - a.z).abs(),
                ));
                continue;
            };
            let end = if k + 1 < n {
                mitre(k, k + 1)
            } else if back {
                mitre(k, 0)
            } else {
                0.0
            };
            let start = if k > 0 {
                mitre(k - 1, k)
            } else if back {
                mitre(n - 1, 0)
            } else {
                0.0
            };
            let s = (b.z - a.z) / l;
            let tall = self.rail.1 * (1.0 + s * s).sqrt();
            let nl = v2(-d.y, d.x) * hw;
            let at = |u: f64, side: f64| {
                (
                    v2(a.x, a.y) + d * u + nl * side,
                    a.z + axis + s * u - tall / 2.0,
                )
            };
            let c = [
                at(start, -1.0),
                at(l - end, -1.0),
                at(l + end, 1.0),
                at(-start, 1.0),
            ];
            out.push(box_mesh(&c.map(|c| c.0), &c.map(|c| c.1), tall));
        }
    }
}

/// A step straight up or down.
fn upright(a: V3, b: V3) -> bool {
    v2(b.x - a.x, b.y - a.y).len() < 1e-9
}

/// Prism over a quadrilateral (counter-clockwise) with per-vertex bottom elevations and height h.
fn box_mesh(r: &[V2; 4], z0: &[f64; 4], h: f64) -> Mesh {
    let mut m = Mesh::default();
    for i in 0..4 {
        m.positions.push(v3(r[i].x, r[i].y, z0[i]));
    }
    for i in 0..4 {
        m.positions.push(v3(r[i].x, r[i].y, z0[i] + h));
    }
    let f: [[u32; 3]; 12] = [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ];
    m.triangles = f.to_vec();
    m.face_of = (0..12u32).map(|i| i / 2).collect();
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(shape: Shape) -> StairDef {
        StairDef {
            origin: v2(0.0, 0.0),
            angle: 0.0,
            base_z: 0.0,
            height: 3.0,
            width: 1.2,
            max_riser: 0.18,
            tread: None,
            landing: 1.2,
            thickness: 0.15,
            stringer: None,
            shape,
        }
    }

    #[test]
    fn straight_3000_gives_17_risers() {
        let s = def(Shape::Straight).layout().unwrap();
        assert_eq!(s.risers, 17);
        assert!((s.riser * 1000.0 - 176.470_588_235).abs() < 1e-6);
        assert_eq!(format!("{:.2}", s.riser * 1000.0), "176.47");
        let t = COMFORT_TARGET - 2.0 * 3.0 / 17.0;
        assert!((s.tread - t).abs() < 1e-15);
        let c = 2.0 * s.riser + s.tread;
        assert!((COMFORT.0..=COMFORT.1).contains(&c));
        let q = s.quantities();
        assert_eq!((q.risers, q.treads), (17, 16));
        assert!((q.run_length - 16.0 * t).abs() < 1e-12);
        // flight volume = profile area × width; matches the body
        let m = &s.meshes()[0];
        assert!(m.is_watertight());
        assert!((m.volume() - q.flight_volume).abs() < 1e-9 * q.flight_volume);
    }

    #[test]
    fn comfort_rule_rejects_bad_tread() {
        let mut d = def(Shape::Straight);
        d.tread = Some(0.20);
        assert!(matches!(d.layout(), Err(StairError::Comfort { .. })));
        d.tread = Some(0.28);
        assert!(d.layout().is_ok());
    }

    #[test]
    fn l_and_u_shapes() {
        for left in [true, false] {
            let s = def(Shape::L { left, first: None }).layout().unwrap();
            assert_eq!(s.flights.len(), 2);
            assert_eq!(s.flights[0].risers + s.flights[1].risers, 17);
            assert_eq!(s.landings.len(), 1);
            assert!((s.landings[0].top - 9.0 * s.riser).abs() < 1e-12);
            let q = s.quantities();
            assert!((q.landing_volume - 1.2 * 1.2 * 0.15).abs() < 1e-12);
            for m in s.meshes() {
                assert!(m.is_watertight());
                assert!(m.volume() > 0.0);
            }
            let p = s.edge_paths();
            // the outer edge goes around the landing corner, the inner one does not
            let (inner, outer) = if left { (0, 1) } else { (1, 0) };
            assert_eq!(p[inner].len(), 4);
            assert_eq!(p[outer].len(), 6);
            assert!((p[0].last().unwrap().z - 3.0).abs() < 1e-12);
            let u = def(Shape::U {
                left,
                first: None,
                gap: 0.1,
            })
            .layout()
            .unwrap();
            let q = u.quantities();
            assert!((q.landing_volume - 1.2 * 2.5 * 0.15).abs() < 1e-12);
            assert_eq!(u.edge_paths()[outer].len(), 7);
        }
    }

    #[test]
    fn spiral_winds_treads_round_the_core() {
        let mut d = def(Shape::Spiral {
            radius: 1.2,
            core: 0.3,
            turn: 4.2,
        });
        d.height = 2.8;
        d.max_riser = 0.2;
        d.base_z = 0.0;
        d.angle = 0.0;
        let s = d.layout().unwrap();
        assert_eq!(s.risers, 14);
        assert_eq!(s.winders.len(), 14);
        assert!(s.flights.is_empty() && s.landings.is_empty());
        assert!((s.winders.last().unwrap().top - 2.8).abs() < 1e-9);
        assert!(s.edge_paths().iter().all(|p| p.is_empty()));
        assert!(!s.meshes().is_empty());
        let q = s.quantities();
        assert!(q.walk_area > 0.0);
        assert!(
            COMFORT.0 <= q.comfort && q.comfort <= COMFORT.1,
            "{}",
            q.comfort
        );
    }

    #[test]
    fn spiral_treads_hang_on_a_newel_from_floor_to_top() {
        let mut d = def(Shape::Spiral {
            radius: 1.4,
            core: 0.2,
            turn: 4.2,
        });
        d.height = 2.8;
        d.max_riser = 0.2;
        d.base_z = 0.0;
        d.angle = 0.0;
        let mut s = d.layout().unwrap();
        let bare = s.quantities().volume;
        assert_eq!(
            s.meshes().len(),
            s.winders.len(),
            "no post unless asked for"
        );
        // a wide core is an open well even when a post is asked for
        let mut open = def(Shape::Spiral {
            radius: 2.2,
            core: 1.0,
            turn: 2.0,
        });
        (open.height, open.max_riser) = (2.8, 0.2);
        let mut open = open.layout().unwrap();
        let v = open.quantities().volume;
        open.post = true;
        assert_eq!(
            (open.meshes().len(), open.quantities().volume),
            (open.winders.len(), v)
        );
        s.post = true;
        assert!(s.quantities().volume > bare);
        let ms = s.meshes();
        let tall: Vec<&Mesh> = ms
            .iter()
            .filter(|m| {
                m.positions.iter().any(|p| p.z < 1e-9)
                    && m.positions.iter().any(|p| (p.z - 2.8).abs() < 1e-9)
            })
            .collect();
        assert_eq!(tall.len(), 1, "one column runs the whole rise");
        let n = tall[0];
        assert!(n.is_watertight());
        let (lo, hi) = n
            .positions
            .iter()
            .fold((f64::MAX, f64::MIN), |(lo, hi), p| {
                (lo.min(p.x), hi.max(p.x))
            });
        assert!(
            (hi - lo - 0.4).abs() < 0.02,
            "the column fills the core: {}",
            hi - lo
        );
        assert!(
            (s.quantities().stringer_volume - n.volume()).abs() < 1e-6,
            "its volume is counted"
        );
    }

    #[test]
    fn spiral_needs_a_core_inside_its_radius() {
        let mut d = def(Shape::Spiral {
            radius: 1.2,
            core: 0.0,
            turn: 4.2,
        });
        d.height = 2.8;
        d.max_riser = 0.2;
        assert!(matches!(d.layout(), Err(StairError::Input(_))));
    }

    #[test]
    fn plan_has_cut_and_arrow() {
        let s = def(Shape::Straight).layout().unwrap();
        let p = s.plan(1.2);
        // 1.2 / 0.17647 = 6.8 → 6 risers below the cut
        assert_eq!(p.below.len(), 6);
        assert_eq!(p.above.len(), 11);
        assert!(p.cut.is_some() && p.head.is_some());
        assert_eq!(p.arrow.len(), 2);
    }

    #[test]
    fn railing_posts_for_4_2_m_at_1_0() {
        let r = Railing {
            path: vec![v3(0.0, 0.0, 0.0), v3(4.2, 0.0, 0.0)],
            height: 0.9,
            post_spacing: 1.0,
            baluster_spacing: 0.12,
            post: 0.05,
            baluster: 0.02,
            rail: (0.05, 0.04),
        };
        let q = r.quantities();
        assert_eq!(q.posts, 6);
        // span 0.84 / 0.12 = 7 → 6 balusters in each of the 5 spans
        assert_eq!(q.balusters, 30);
        assert!((q.length - 4.2).abs() < 1e-12);
        assert!((q.rail_volume - 0.05 * 0.04 * 4.2).abs() < 1e-15);
        assert_eq!(r.meshes().len(), 6 + 30 + 1);
        assert!(r
            .meshes()
            .iter()
            .all(|m| m.is_watertight() && m.volume() > 0.0));
    }

    /// A landing thinner than a riser lies above the last tread: the flight runs on under it, and
    /// the next flight starts at its underside, so the stair is one piece.
    #[test]
    fn flights_and_landings_touch() {
        for shape in [
            Shape::L {
                left: true,
                first: None,
            },
            Shape::U {
                left: false,
                first: None,
                gap: 0.1,
            },
        ] {
            for thickness in [0.1, 0.15, 0.25] {
                let mut d = def(shape);
                d.thickness = thickness;
                let s = d.layout().unwrap();
                let under = s.landings[0].top - thickness;
                let f = &s.flights[0];
                let l = s.tread * f.treads() as f64;
                let on_edge = |p: &[(f64, f64)], z0: f64, u: f64| {
                    // height of the profile on the line u, met by the edge of the landing
                    let z: Vec<f64> = p
                        .iter()
                        .filter(|q| (q.0 - u).abs() < 1e-9)
                        .map(|q| z0 + q.1)
                        .collect();
                    (
                        z.iter().copied().fold(f64::MAX, f64::min),
                        z.iter().copied().fold(f64::MIN, f64::max),
                    )
                };
                let p = s.flight_profile(f);
                let lies_under = p
                    .iter()
                    .any(|q| q.0 > l + 0.02 && (f.z0 + q.1 - under).abs() < 1e-9);
                let beside = on_edge(&p, f.z0, l).1 > under + 0.02;
                assert!(
                    lies_under || beside,
                    "{shape:?} {thickness}: flight 1 does not touch the landing"
                );
                let g = &s.flights[1];
                let q = on_edge(&s.flight_profile(g), g.z0, 0.0);
                assert!(
                    (q.0 - under).abs() < 1e-9,
                    "{shape:?} {thickness}: flight 2 starts at {q:?}"
                );
                let q = s.quantities();
                let v: f64 = s.meshes().iter().map(|m| m.volume()).sum();
                assert!((v - q.volume).abs() < 1e-9 * q.volume);
                assert!(s.meshes().iter().all(|m| m.is_watertight()));
            }
        }
    }

    fn rails(path: Vec<V3>) -> Railing {
        Railing {
            path,
            height: 0.9,
            post_spacing: 1.0,
            baluster_spacing: 0.12,
            post: 0.05,
            baluster: 0.02,
            rail: (0.05, 0.04),
        }
    }

    #[test]
    fn a_closed_railing_has_one_post_where_it_closes() {
        let r = rails(vec![
            v3(0.0, 0.0, 0.0),
            v3(3.0, 0.0, 0.0),
            v3(3.0, 2.0, 0.0),
            v3(0.0, 2.0, 0.0),
            v3(0.0, 0.0, 0.0),
        ]);
        assert_eq!(r.quantities().posts, 10);
    }

    /// Slope 3:4 for 5 m, then a level link at a right angle: the bodies hold what the schedule says.
    #[test]
    fn a_handrail_on_a_slope_is_as_big_as_its_schedule() {
        let r = rails(vec![
            v3(0.0, 0.0, 0.0),
            v3(4.0, 0.0, 3.0),
            v3(4.0, 2.0, 3.0),
        ]);
        let q = r.quantities();
        let m = r.meshes();
        let v: f64 = m[q.posts + q.balusters..].iter().map(|m| m.volume()).sum();
        assert!((q.rail_volume - 0.05 * 0.04 * 7.0).abs() < 1e-12);
        assert!((v - q.rail_volume).abs() < 1e-9, "{v} of {}", q.rail_volume);
    }
}
