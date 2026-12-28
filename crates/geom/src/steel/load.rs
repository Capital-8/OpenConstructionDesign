// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Preliminary check of a bolted joint for given member forces: elastic distribution over the
//! bolts and the fillet welds, against design stresses the user gives. No strength and no
//! coefficient of a standard is built in. Every simplification is on the safe side: the tension of
//! a moment is the greater of two, about the centroid of the bolts and about the compression in the
//! section of the member; a compression helps no bolt, each bolt has one shear plane, shear and
//! tension ratios add up. Plate bending, prying and block tearing are not covered.

use super::{Conn, ConnKind, Mat, Part, PartQty, Role};
use crate::math::{v3, V3};

/// What one member brings to its joint, world axes: force and moment ON the joint, acting at `at`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Action {
    /// Index in the joined members.
    pub member: usize,
    pub at: V3,
    /// Unit direction from the joint into the member.
    pub out: V3,
    /// N and N m.
    pub f: V3,
    pub m: V3,
    /// Force and moment at `at` of all that ends at a foot plate, when that is more than the member.
    pub whole: Option<(V3, V3)>,
}

/// Design stresses in Pa as the user gives them; a missing one leaves its ratio out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Strengths {
    /// Bolt shear and tension, on the stress area.
    pub shear: Option<f64>,
    pub tension: Option<f64>,
    /// Bearing of a bolt on the plate, on diameter times thickness.
    pub bearing: Option<f64>,
    /// Fillet weld, on throat times length.
    pub weld: Option<f64>,
}

/// The worst bolt of a group and the group's highest ratios.
#[derive(Clone, Debug, PartialEq)]
pub struct BoltUse {
    pub count: usize,
    /// `M20`.
    pub size: String,
    pub anchor: bool,
    /// Highest force of one bolt, N.
    pub shear: f64,
    pub tension: f64,
    /// Shear and tension together; with one strength missing only a share above 1, else none.
    pub ratio: Option<f64>,
    pub bearing: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WeldUse {
    pub leg: f64,
    pub length: f64,
    /// Highest stress on the throat, Pa.
    pub stress: f64,
    pub ratio: Option<f64>,
}

/// The joint of one member under one set of forces.
#[derive(Clone, Debug, PartialEq)]
pub struct MemberUse {
    pub member: usize,
    pub bolts: Vec<BoltUse>,
    pub weld: Option<WeldUse>,
    /// A moment the bolts or the welds cannot carry in their arrangement.
    pub unmet: bool,
}

/// (bolts, welds) this module checks for a kind of joint.
pub fn covered(kind: ConnKind) -> (bool, bool) {
    match kind {
        ConnKind::FootPlate | ConnKind::Pinned | ConnKind::StairStringer | ConnKind::RigidEndPlate => (true, true),
        // the gusset's own welds take several members at once
        ConnKind::TrussGusset | ConnKind::BracingGusset => (true, false),
        _ => (false, false),
    }
}

/// Lap of a plate on a web, half a plate and half a web: this offset is not counted as a moment.
const LAP: f64 = 0.02;

/// Force per unit weight at each point (`pos`, weight) for `f` and `m` acting at `at`: a rigid
/// piece on equal springs. The flag is false when a moment about a line of points is left over.
fn elastic(pts: &[(V3, f64)], at: V3, f: V3, m: V3) -> (Vec<V3>, bool) {
    let w: f64 = pts.iter().map(|p| p.1).sum();
    if w <= 0.0 {
        return (vec![], false);
    }
    let c = pts.iter().fold(V3::default(), |s, p| s + p.0 * p.1) * (1.0 / w);
    let m = m + (at - c).cross(f);
    let mut j = [[0.0; 3]; 3];
    for (p, k) in pts {
        let r = *p - c;
        let a = [r.x, r.y, r.z];
        for (i, row) in j.iter_mut().enumerate() {
            for (n, x) in row.iter_mut().enumerate() {
                *x += k * (if i == n { r.dot(r) } else { 0.0 } - a[i] * a[n]);
            }
        }
    }
    let trace = j[0][0] + j[1][1] + j[2][2];
    let turn = if trace > 1e-12 { solve3(j, 1e-9 * trace, m) } else { V3::default() };
    let row = |i: usize| j[i][0] * turn.x + j[i][1] * turn.y + j[i][2] * turn.z;
    let left = m - v3(row(0), row(1), row(2));
    let q = pts.iter().map(|p| f * (1.0 / w) + turn.cross(p.0 - c)).collect();
    (q, left.len() <= LAP * f.len() + 1e-6 * m.len() + 1e-6)
}

/// (`j` + `eps` I) x = `m`: `j` is symmetric and not negative, so the shifted one has an inverse.
fn solve3(mut j: [[f64; 3]; 3], eps: f64, m: V3) -> V3 {
    for (i, row) in j.iter_mut().enumerate() {
        row[i] += eps;
    }
    let col = |k: usize| v3(j[0][k], j[1][k], j[2][k]);
    let (a, b, c) = (col(0), col(1), col(2));
    let det = a.dot(b.cross(c));
    if det.abs() < f64::MIN_POSITIVE {
        return V3::default();
    }
    v3(m.dot(b.cross(c)), a.dot(m.cross(c)), a.dot(b.cross(m))) * (1.0 / det)
}

/// Distance of `p` from the axis of a member leaving the joint.
fn off_axis(a: &Action, p: V3) -> f64 {
    let d = p - a.at;
    (d - a.out * d.dot(a.out).max(0.0)).len()
}

/// The welds that fix the member (or its plate): the run of weld parts right after the bolts.
/// Stiffeners come later, each after its own plate.
fn member_welds(c: &Conn) -> Vec<&Part> {
    let last = c.bolts.iter().map(|b| b.0).max().unwrap_or(0);
    c.parts
        .iter()
        .skip(last)
        .skip_while(|p| p.role != Role::Weld)
        .take_while(|p| p.role == Role::Weld)
        .collect()
}

/// Points of a weld root with their share of its length (Simpson along a run; a ring by steps).
fn weld_points(p: &Part) -> Option<(f64, Vec<(V3, f64)>)> {
    let PartQty::Weld { leg, length } = p.qty else { return None };
    let f = &p.frame;
    let tau = 2.0 * std::f64::consts::PI;
    Some((
        leg,
        match p.form {
            crate::gsolid::Form::Revolve { .. } => {
                // `Kit::weld_section`: the ring turns about the frame y, its length is taken a third of the leg out
                let r = length / tau - leg / 3.0;
                (0..24)
                    .map(|i| {
                        let a = tau * f64::from(i) / 24.0;
                        (f.o + f.x * (r * a.cos()) + f.z * (r * a.sin()), tau * r / 24.0)
                    })
                    .collect()
            }
            _ => [(0.0, 1.0), (0.5, 4.0), (1.0, 1.0)].map(|(t, w)| (f.o + f.z * (length * t), w * length / 6.0)).to_vec(),
        },
    ))
}

/// The line of the welds around the section of the member, in short steps.
fn outline(c: &Conn) -> Vec<(V3, f64)> {
    const N: u32 = 12;
    member_welds(c)
        .into_iter()
        .flat_map(|p| match (&p.qty, &p.form) {
            (_, crate::gsolid::Form::Revolve { .. }) => weld_points(p).map(|w| w.1).unwrap_or_default(),
            (PartQty::Weld { length, .. }, _) => {
                let step = *length / f64::from(N);
                (0..N).map(|i| (p.frame.o + p.frame.z * (step * (f64::from(i) + 0.5)), step)).collect()
            }
            _ => vec![],
        })
        .collect()
}

/// Tension per bolt when the moment `m` turns the plate about the compression of the member: the
/// resultant of a linear stress over `edge`, its middle when there is no outline. Each way of the
/// plate on its own.
fn about_compression(pts: &[(V3, f64)], edge: &[(V3, f64)], pull: V3, m: V3) -> Vec<f64> {
    let mut out = vec![0.0; pts.len()];
    let of = if edge.is_empty() { pts } else { edge };
    let w: f64 = of.iter().map(|p| p.1).sum();
    let mid = of.iter().fold(V3::default(), |s, p| s + p.0 * p.1) * (1.0 / w.max(f64::MIN_POSITIVE));
    // the ways of the plate are those of its bolts: along the first side of their pattern
    let flat = |v: V3| v - pull * v.dot(pull);
    let side = pts.iter().map(|p| flat(p.0 - pts[0].0)).filter(|v| v.len() > 1e-6);
    let Some(e) = side.min_by(|a, b| a.len().total_cmp(&b.len())).map(|v| v.normalized()) else { return out };
    for e in [e, pull.cross(e)] {
        let k = pull.cross(m).dot(e);
        let u = if k < 0.0 { -e } else { e };
        let (a, b) = edge
            .iter()
            .map(|p| (-(p.0 - mid).dot(u), p.1))
            .filter(|s| s.0 > 0.0)
            .fold((0.0, 0.0), |t, (s, w)| (t.0 + w * s * s, t.1 + w * s));
        let depth = if b > 0.0 { a / b } else { 0.0 };
        let arm = |p: &V3| ((*p - mid).dot(u) + depth).max(0.0);
        let sum: f64 = pts.iter().map(|p| arm(&p.0).powi(2)).sum();
        if sum > 1e-9 {
            out.iter_mut().zip(pts).for_each(|(t, p)| *t += k.abs() * arm(&p.0) / sum);
        }
    }
    out
}

fn plate_t(p: &Part) -> Option<f64> {
    match p.qty {
        PartQty::Plate { t, .. } => Some(t),
        _ => None,
    }
}

fn group(c: &Conn, ids: &[usize], a: &Action, s: &Strengths) -> (BoltUse, bool) {
    let bolts: Vec<_> = ids.iter().map(|i| &c.bolts[*i].1).collect();
    let dir = bolts[0].dir.normalized();
    // toward the member: a force along it pulls the bolts
    let along = dir.dot(a.out);
    let pull = if along >= 0.0 { dir } else { -dir };
    let end_plate = along.abs() > 0.7;
    let pts: Vec<(V3, f64)> = bolts.iter().map(|b| (b.o + b.dir * (b.grip / 2.0), 1.0)).collect();
    let (q, ok) = elastic(&pts, a.at, a.f, a.m);
    // the plate carries a compression by contact; its relief of the bolts is not counted
    let even = a.f.dot(pull) / pts.len() as f64;
    let lever = if end_plate {
        let mid = pts.iter().fold(V3::default(), |s, p| s + p.0) * (1.0 / pts.len() as f64);
        about_compression(&pts, &outline(c), pull, a.m + (a.at - mid).cross(a.f))
    } else {
        vec![0.0; pts.len()]
    };
    let mut u = BoltUse {
        count: bolts.len(),
        size: bolts[0].size.name(),
        anchor: bolts[0].anchor,
        shear: 0.0,
        tension: 0.0,
        ratio: None,
        bearing: None,
    };
    let top = |old: Option<f64>, new: Option<f64>| new.map_or(old, |n| Some(old.map_or(n, |o| o.max(n))));
    for ((b, q), lever) in bolts.iter().zip(&q).zip(lever) {
        let axial = q.dot(pull);
        let shear = (*q - pull * axial).len();
        // a row on the compressed side has no lever and keeps what the centroid gives it
        let turn = if lever > 0.0 { lever.max(axial - even) } else { axial - even };
        let tension = if end_plate { (even.max(0.0) + turn).max(0.0) } else { axial.abs() };
        u.shear = u.shear.max(shear);
        u.tension = u.tension.max(tension);
        let part = |n: f64, f: Option<f64>| f.filter(|f| *f > 0.0).map(|f| n / (b.size.area * f));
        let used = match (part(shear, s.shear), part(tension, s.tension)) {
            (Some(x), Some(y)) => Some(x + y),
            (x, y) => x.or(y).filter(|x| *x > 1.0),
        };
        u.ratio = top(u.ratio, used);
        let plies: Vec<f64> = b.plies.iter().filter_map(|i| c.parts.get(*i)).filter_map(plate_t).collect();
        // what the grip holds besides the plates is the wall of the member
        let rest = b.grip - plies.iter().sum::<f64>();
        let wall = b.wall.or((rest > 1e-6).then_some(rest));
        let t = plies.iter().copied().chain(wall).fold(f64::MAX, f64::min);
        u.bearing = top(u.bearing, s.bearing.filter(|f| *f > 0.0 && t < f64::MAX).map(|f| shear / (b.size.d * t * f)));
    }
    (u, ok)
}

/// The bolts and welds of `c` under `acts`, one entry per member with something to check.
/// Nothing for a kind of joint outside [`covered`] and for members that are not steel.
pub fn check_loaded(c: &Conn, acts: &[Action], s: &Strengths) -> Vec<MemberUse> {
    let (bolts, welds) = covered(c.kind);
    if !bolts || c.mats.iter().any(|m| *m != Mat::Steel) {
        return vec![];
    }
    let mut out = vec![];
    for a in acts {
        let nearest = |p: V3| {
            acts.iter().min_by(|x, y| off_axis(x, p).total_cmp(&off_axis(y, p))).is_some_and(|x| x.member == a.member)
        };
        // each direction of bolts is one lap or one face: the whole force passes every one
        let mut groups: Vec<Vec<usize>> = vec![];
        for (i, (_, b)) in c.bolts.iter().enumerate() {
            if !nearest(b.o + b.dir * (b.grip / 2.0)) {
                continue;
            }
            match groups.iter_mut().find(|g| c.bolts[g[0]].1.dir.dot(b.dir).abs() > 0.99) {
                Some(g) => g.push(i),
                None => groups.push(vec![i]),
            }
        }
        let mut u = MemberUse { member: a.member, bolts: vec![], weld: None, unmet: false };
        let all = a.whole.map(|(f, m)| Action { f, m, ..*a });
        for g in &groups {
            let anchors = c.bolts[g[0]].1.anchor;
            let (b, ok) = group(c, g, all.as_ref().filter(|_| anchors).unwrap_or(a), s);
            u.unmet |= !ok;
            u.bolts.push(b);
        }
        let runs: Vec<_> = if welds { member_welds(c).into_iter().filter_map(weld_points).collect() } else { vec![] };
        if let Some(leg) = runs.iter().map(|r| r.0).reduce(f64::min) {
            let pts: Vec<_> = runs.into_iter().flat_map(|r| r.1).collect();
            let throat = leg / 2f64.sqrt();
            // what else ends at the foot may be fixed to the member: its welds take the worse
            let mut stress = 0.0f64;
            for a in [Some(*a), all].into_iter().flatten() {
                let (q, ok) = elastic(&pts, a.at, a.f, a.m);
                u.unmet |= !ok;
                stress = q.iter().map(|q| q.len() / throat).fold(stress, f64::max);
            }
            let ratio = s.weld.filter(|f| *f > 0.0).map(|f| stress / f);
            u.weld = Some(WeldUse { leg, length: pts.iter().map(|p| p.1).sum(), stress, ratio });
        }
        if !u.bolts.is_empty() || u.weld.is_some() {
            out.push(u);
        }
    }
    out
}

#[cfg(test)]
#[path = "load_tests.rs"]
mod tests;
