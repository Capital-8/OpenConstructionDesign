// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Spools: pieces and their fittings joined in the workshop, as large as the user's vehicle and
//! door let through. The box is taken along the model's axes, so it errs on the safe side.

use std::collections::{BTreeMap, BTreeSet};

use ddc_geom::math::V3;

use super::fab::{CutList, End, Joint, Line, Rules, Weld};

#[derive(Clone, Debug, PartialEq)]
pub struct Spool {
    /// Indices into the piece list, ascending.
    pub pieces: Vec<usize>,
    /// Extents, longest first, m.
    pub extent: [f64; 3],
    /// Does not go through even so: one straight with its fitting is too large.
    pub too_big: bool,
    /// None when the weight of a piece is not known.
    pub kg: Option<f64>,
}

#[derive(Clone, Copy)]
struct Bounds {
    lo: [f64; 3],
    hi: [f64; 3],
}

impl Bounds {
    const NONE: Bounds = Bounds { lo: [f64::MAX; 3], hi: [f64::MIN; 3] };

    fn add(mut self, p: V3, r: f64) -> Bounds {
        for (k, v) in [p.x, p.y, p.z].into_iter().enumerate() {
            self.lo[k] = self.lo[k].min(v - r);
            self.hi[k] = self.hi[k].max(v + r);
        }
        self
    }

    fn with(mut self, o: Bounds) -> Bounds {
        for k in 0..3 {
            self.lo[k] = self.lo[k].min(o.lo[k]);
            self.hi[k] = self.hi[k].max(o.hi[k]);
        }
        self
    }

    fn extent(&self) -> [f64; 3] {
        let mut e = [0, 1, 2].map(|k| (self.hi[k] - self.lo[k]).max(0.0));
        e.sort_by(|a, b| b.total_cmp(a));
        e
    }

    fn passes(&self, rules: &Rules) -> bool {
        let e = self.extent();
        let longest_first = |mut v: Vec<f64>| {
            v.sort_by(|a, b| b.total_cmp(a));
            v
        };
        let loads = rules.vehicle.map_or(true, |v| longest_first(v.to_vec()).iter().zip(e).all(|(m, x)| x <= *m + 1e-6));
        // through a door the longest side goes first
        let enters = rules.door.map_or(true, |d| longest_first(d.to_vec()).iter().zip(&e[1..]).all(|(m, x)| *x <= *m + 1e-6));
        loads && enters
    }
}

pub(super) fn point(pts: &[V3], s: f64) -> V3 {
    let mut left = s.max(0.0);
    for w in pts.windows(2) {
        let d = w[1] - w[0];
        let len = d.len();
        if left <= len && len > 0.0 {
            return w[0] + d * (left / len);
        }
        left -= len;
    }
    pts.last().copied().unwrap_or(w0())
}

fn w0() -> V3 {
    ddc_geom::math::v3(0.0, 0.0, 0.0)
}

fn fitting(e: End) -> bool {
    matches!(e, End::Elbow | End::Tee | End::Cross | End::Transition | End::Cap)
}

fn root(of: &mut [usize], mut i: usize) -> usize {
    while of[i] != i {
        of[i] = of[of[i]];
        i = of[i];
    }
    i
}

/// The welds of a joint left open. Flanges are welded on in the workshop and bolted on site; of
/// the two welds of a socket one is made in the workshop.
fn on_site(welds: &mut Vec<Weld>, joint: Joint, faces: &[(i64, f64)], reach: f64) {
    if joint == Joint::Flange {
        return;
    }
    let mut shop = vec![];
    for w in welds.iter_mut() {
        if faces.iter().any(|f| f.0 == w.run && (f.1 - w.s).abs() <= reach) {
            if w.count > 1 {
                shop.push(Weld { count: w.count - 1, site: false, ..*w });
                w.count = 1;
            }
            w.site = true;
        }
    }
    welds.extend(shop);
}

/// Groups the pieces of `list` and marks the welds of the joints left open as made on site.
pub fn group(lines: &[Line], list: &mut CutList, rules: &Rules) {
    let line: BTreeMap<i64, &Line> = lines.iter().map(|l| (l.run, l)).collect();
    let mut bounds = vec![];
    // joints a piece can be joined at: where the fitting or the next piece is
    let mut nodes: BTreeMap<[i64; 3], Vec<(usize, f64, End)>> = BTreeMap::new();
    let mut joints: Vec<(usize, usize, End, Vec<(i64, f64)>)> = vec![];
    for (i, p) in list.pieces.iter().enumerate() {
        let l = line[&p.run];
        let r = l.across / 2.0;
        let mut b = Bounds::NONE.add(point(&l.pts, p.s0), r).add(point(&l.pts, p.s1), r);
        for (end, at, face) in [(p.ends.0, p.at.0, p.s0), (p.ends.1, p.at.1, p.s1)] {
            if matches!(end, End::Open | End::Port | End::Cut) {
                continue;
            }
            let x = point(&l.pts, at);
            b = b.add(x, r);
            let key = [x.x, x.y, x.z].map(|v| (v * 1000.0).round() as i64);
            nodes.entry(key).or_default().push((i, face, end));
        }
        bounds.push(b);
        if let Some(q) = list.pieces.get(i + 1) {
            if p.run == q.run && p.ends.1 == End::Cut && q.ends.0 == End::Cut {
                joints.push((i, i + 1, End::Cut, vec![(p.run, (p.s1 + q.s0) / 2.0)]));
            }
        }
    }
    // the fitting stays with the first piece at its node
    let mut owns = BTreeSet::new();
    for at in nodes.values() {
        let (first, f0, end) = at[0];
        if fitting(end) {
            owns.insert(first);
        }
        for &(i, face, _) in &at[1..] {
            joints.push((first, i, end, vec![(list.pieces[i].run, face), (list.pieces[first].run, f0)]));
        }
    }
    joints.sort_by_key(|j| (j.0.min(j.1), j.0.max(j.1)));
    let mut of: Vec<usize> = (0..list.pieces.len()).collect();
    let mut box_of = bounds.clone();
    for (a, b, end, welds) in &joints {
        let (ra, rb) = (root(&mut of, *a), root(&mut of, *b));
        if ra == rb {
            continue;
        }
        let both = box_of[ra].with(box_of[rb]);
        if both.passes(rules) {
            of[rb] = ra;
            box_of[ra] = both;
        } else {
            let p = &list.pieces[*b];
            // two runs or two straights carrying on have one butt weld, stored at either face
            let shared = welds.len() > 1 && p.joint == Joint::Weld && *end == End::Run;
            let reach = rules.rule(p.material.as_deref(), line[&p.run].dn).gap + 1e-3;
            let faces = if shared { &welds[..] } else { &welds[..1.min(welds.len())] };
            on_site(&mut list.welds, p.joint, faces, reach);
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..list.pieces.len() {
        groups.entry(root(&mut of, i)).or_default().push(i);
    }
    let mut spools: Vec<Spool> = groups
        .into_iter()
        // a lone straight without a fitting is no spool
        .filter(|(_, m)| m.len() > 1 || m.iter().any(|i| owns.contains(i)))
        .map(|(r, pieces)| Spool {
            extent: box_of[r].extent(),
            too_big: !box_of[r].passes(rules),
            kg: pieces.iter().map(|&i| list.pieces[i].kg).sum(),
            pieces,
        })
        .collect();
    spools.sort_by_key(|s| s.pieces[0]);
    list.spools = spools;
}

#[cfg(test)]
#[path = "fab_spool_tests.rs"]
mod tests;
