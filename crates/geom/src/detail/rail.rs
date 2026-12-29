// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Railing detail: rounded handrail mitred along the path, posts with foot plates, a bottom rail
//! and round balusters. Coarse keeps posts and the handrail only; balusters appear from medium.

use super::prim::{block, chamfered, ngon, prism, rod, sweep, tube, X, Y, Z};
use super::rules::DetailRules;
use super::{round_sides, Detail, Lod, Mat};
use crate::math::{v2, v3, V2, V3};
use crate::mesh::Mesh;
use crate::stair::{upright, Railing, BOTTOM_RAIL};

/// Plate size and thickness under a post.
const PLATE: f64 = 0.1;
const PLATE_T: f64 = 0.01;

/// Sizes of a new railing from the rules: `(height, post spacing, baluster spacing, post,
/// baluster, handrail diameter)`. A stair flight takes the handrail height, a free edge the
/// guard height.
pub fn sizes(r: &DetailRules, stair: bool) -> (f64, f64, f64, f64, f64, f64) {
    let baluster = 0.02;
    (
        if stair { r.handrail_height } else { r.guard_height },
        r.post_spacing,
        r.baluster_gap + baluster,
        0.05,
        baluster,
        r.handrail_d,
    )
}

/// The path in pieces that end square, as in the body of the railing: a step straight up is its own
/// piece, and a sharp turn back in plan is not mitred, the mitre would run far past the corner.
fn runs(path: &[V3]) -> Vec<Vec<V3>> {
    let mut out: Vec<Vec<V3>> = vec![];
    for w in path.windows(2).filter(|w| (w[1] - w[0]).len() > 1e-6) {
        if let Some(run) = out.last_mut() {
            let n = run.len();
            let (p, q) = (run[n - 1] - run[n - 2], w[1] - w[0]);
            let (d, e) = (v2(p.x, p.y), v2(q.x, q.y));
            let step = upright(run[n - 2], run[n - 1]) || upright(w[0], w[1]);
            if !step && d.dot(e) >= -0.5 * d.len() * e.len() {
                run.push(w[1]);
                continue;
            }
        }
        out.push(w.to_vec());
    }
    out
}

/// A rail along `path`, `ring` its section; a step straight up is a round post reaching over the
/// rails that end at it.
fn along(m: &mut Mesh, path: &[V3], ring: &[V2], (hw, hh): (f64, f64)) {
    for run in runs(path) {
        let (a, b) = (run[0], run[1]);
        if upright(a, b) {
            let over = Z * (hh * (b.z - a.z).signum());
            tube(m, &[a - over, b + over], hw, ring.len());
        } else {
            sweep(m, &run, ring, true);
        }
    }
}

pub fn build(rl: &Railing, lod: Lod) -> Detail {
    let mut d = Detail::default();
    if rl.check().is_err() {
        return d;
    }
    let l = rl.layout();
    // on the axis of the body and as wide and high as it, only rounded
    let (hw, hh) = (rl.rail.0 / 2.0, rl.rail.1 / 2.0);
    let under = rl.height - rl.rail.1;
    let up = |p: V3, z: f64| p + Z * z;
    let m = d.part(Mat::Metal);
    let ring: Vec<V2> = ngon(1.0, round_sides(lod, false)).iter().map(|q| v2(q.x * hw, q.y * hh)).collect();
    along(m, &l.rail, &ring, (hw, hh));
    let post = rl.post.max(0.02);
    for p in &l.posts {
        let sec = if lod == Lod::Coarse {
            chamfered(-post / 2.0, -post / 2.0, post / 2.0, post / 2.0, 0.0)
        } else {
            chamfered(-post / 2.0, -post / 2.0, post / 2.0, post / 2.0, post * 0.12)
        };
        prism(m, &sec, *p, X, Y, Z * under);
        if lod == Lod::Fine {
            let h = PLATE / 2.0;
            block(m, v3(p.x - h, p.y - h, p.z), v3(p.x + h, p.y + h, p.z + PLATE_T));
        }
    }
    if lod == Lod::Coarse {
        return d;
    }
    let mut foot = 0.0;
    if let Some(r) = rl.bottom_rail() {
        let br: Vec<V3> = rl.path.iter().map(|p| up(*p, BOTTOM_RAIL)).collect();
        along(m, &br, &ngon(r, round_sides(lod, true)), (r, r));
        foot = BOTTOM_RAIL;
    }
    let n = round_sides(lod, true);
    for b in &l.balusters {
        rod(m, up(*b, foot), up(*b, under), rl.baluster / 2.0, n);
    }
    d
}

/// Triangles per metre of path.
pub fn per_metre(d: &Detail, rl: &Railing) -> f64 {
    let len: f64 = rl.path.windows(2).map(|w| (w[1] - w[0]).len()).sum();
    d.triangles() as f64 / len.max(1e-9)
}
