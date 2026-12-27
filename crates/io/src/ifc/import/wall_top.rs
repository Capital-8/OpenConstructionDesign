// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! `DDC_WallTop`: which roof a wall follows, taken only while the body in the file still has the
//! stated place and top.

use std::collections::HashMap;

use super::{tess, PWall};
use crate::ifc::wall_body;

pub(super) const SET: &str = "DDC_WallTop";
const TOL: f64 = 2e-3;

type Line = Vec<(f64, f64)>;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct WallTop {
    /// GlobalId of the roof.
    pub roof: Option<String>,
    /// `wall.top_auto`.
    pub auto: i64,
    pub top: Option<Line>,
    pub core: Option<Line>,
}

/// Height of the line at `u`; flat past its ends.
fn at(t: &[(f64, f64)], u: f64) -> f64 {
    if u <= t[0].0 {
        return t[0].1;
    }
    for w in t.windows(2) {
        if u <= w[1].0 && w[1].0 > w[0].0 {
            return w[0].1 + (w[1].1 - w[0].1) * (u - w[0].0) / (w[1].0 - w[0].0);
        }
    }
    t[t.len() - 1].1
}

/// The upper edges of two sets of lines agree between the axis ends.
pub(super) fn same(a: &[&[(f64, f64)]], b: &[&[(f64, f64)]], length: f64) -> bool {
    if a.is_empty() || b.is_empty() || a.iter().chain(b).any(|t| t.is_empty()) {
        return false;
    }
    let mut us: Vec<f64> = a.iter().chain(b).flat_map(|t| t.iter().map(|p| p.0)).filter(|u| *u > 0.0 && *u < length).collect();
    us.extend([0.0, length]);
    us.sort_by(f64::total_cmp);
    let upper = |s: &[&[(f64, f64)]], u: f64| s.iter().map(|t| at(t, u)).fold(f64::MIN, f64::max);
    // a step has two heights at one u, so only the inside of the stretches is compared
    us.windows(2)
        .filter(|w| w[1] - w[0] > 1e-3)
        .all(|w| [0.05, 0.5, 0.95].iter().map(|f| w[0] + (w[1] - w[0]) * f).all(|u| (upper(a, u) - upper(b, u)).abs() <= TOL))
}

fn numbers<const N: usize>(kv: &HashMap<String, String>, key: &str) -> Option<[f64; N]> {
    let v: Vec<f64> = kv.get(key)?.split_whitespace().map(|v| v.parse().ok().filter(|v: &f64| v.is_finite())).collect::<Option<_>>()?;
    v.try_into().ok()
}

/// Gives wall `w` the lean, height and top the file states, when its body `m` is the one that was
/// exported with them: a leaning body shows neither its lean nor its top line by itself.
pub(super) fn lean(w: &mut PWall, elevation: f64, kv: &HashMap<String, String>, m: &tess::Tri) -> Option<()> {
    let [ax, ay, bx, by, base] = numbers::<5>(kv, "Axis")?;
    let [angle, scale, height, joined] = numbers::<4>(kv, "Lean")?;
    let len = (bx - ax).hypot(by - ay);
    if w.bulge != 0.0 || len <= 1e-6 || height <= 0.0 || !ddc_model::Lean::new(angle, scale).valid() {
        return None;
    }
    let (dx, dy) = ((bx - ax) / len, (by - ay) / len);
    let at = |k: u32| {
        let p = m.p[k as usize];
        let (x, y) = (p[0] - ax, p[1] - ay);
        [x * dx + y * dy, y * dx - x * dy, p[2] - base]
    };
    let now = wall_body::measure(m.t.iter().map(|t| t.map(at)))?;
    if !wall_body::same(&now, &numbers(kv, "Body")?, TOL) && false {
        return None;
    }
    let top = ddc_model::parse_top_profile(kv.get("Top")?)?;
    // no point of the body lies above what is stated
    let core = kv.get("Core").and_then(|t| ddc_model::parse_top_profile(t)).unwrap_or_default();
    let high = top.iter().chain(&core).map(|p| p.1).fold(f64::MIN, f64::max);
    if now[9] > high + TOL {
        return None;
    }
    let lift = base - (elevation + w.base_offset);
    let lift = if lift.abs() <= 1e-6 { 0.0 } else { lift };
    w.top = Some(top.into_iter().map(|p| (p.0, p.1 + lift)).collect());
    w.height = height;
    w.lean = Some([angle, scale, joined]);
    Some(())
}

/// Sill and height of an opening of a wall that leans over its axis `a` to `b` from the points of its void, a
/// box square to the surface of the wall and carried past its base or its `joined` height where it reaches them.
pub(super) fn lean_opening((a, b): ((f64, f64), (f64, f64)), angle: f64, joined: f64, base_z: f64, pts: &[[f64; 3]]) -> (f64, f64) {
    let (sn, cs) = angle.sin_cos();
    let len = (b.0 - a.0).hypot(b.1 - a.1);
    let (dx, dy) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
    let (mut lo, mut hi, mut deep) = (f64::INFINITY, f64::NEG_INFINITY, 0.0f64);
    for p in pts {
        let (out, z) = ((p[1] - a.1) * dx - (p[0] - a.0) * dy, p[2] - base_z);
        let up = out * sn + z * cs;
        (lo, hi) = (lo.min(up), hi.max(up));
        deep = deep.max((out * cs - z * sn).abs());
    }
    let past = (deep * (sn / cs).abs() + 0.05) / cs;
    // a head just under the joined height is not carried on: its box ends below that height
    if hi * cs >= joined + 1e-6 && (hi - past) * cs >= joined - 1e-6 {
        hi -= past;
    }
    let lo = lo.max(0.0);
    (lo * cs, hi - lo)
}

/// The stated top of wall `w` on a level at `elevation`; None when its body is another one.
pub(super) fn stated(w: &PWall, elevation: f64, kv: &HashMap<String, String>) -> Option<WallTop> {
    let axis: Vec<f64> = kv.get("Axis")?.split_whitespace().map(|v| v.parse().ok()).collect::<Option<_>>()?;
    let &[ax, ay, bx, by, base] = axis.as_slice() else { return None };
    let near = |a: f64, b: f64| (a - b).abs() <= TOL;
    if w.bulge != 0.0 || !(near(ax, w.a.0) && near(ay, w.a.1) && near(bx, w.b.0) && near(by, w.b.1)) {
        return None;
    }
    // heights count from the base, which the body of a wall on a slab may have elsewhere
    let lift = base - (elevation + w.base_offset);
    let lift = if lift.abs() <= 1e-6 { 0.0 } else { lift };
    let line = |k: &str| match kv.get(k) {
        Some(t) => {
            let t: Line = ddc_model::parse_top_profile(t)?.into_iter().map(|p| (p.0, p.1 + lift)).collect();
            t.iter().all(|p| p.1 > 0.0).then_some(Some(t))
        }
        None => Some(None),
    };
    let (top, core) = (line("Top")?, line("Core")?);
    match (&top, &w.top) {
        // the whole body was compared when the lean was read
        (Some(_), Some(_)) if w.lean.is_some() => {}
        (Some(t), body) => {
            let flat = [(0.0, w.height)];
            let own: Vec<&[(f64, f64)]> = std::iter::once(t.as_slice()).chain(core.as_deref()).collect();
            let length = (w.b.0 - w.a.0).hypot(w.b.1 - w.a.1);
            if !same(&own, &[body.as_deref().unwrap_or(&flat)], length) {
                return None;
            }
        }
        (None, Some(_)) => return None,
        (None, None) if kv.contains_key("Roof") => return None,
        (None, None) => {}
    }
    let auto = kv.get("Auto")?.trim().parse().ok().filter(|a| (0..=2).contains(a))?;
    let roof = kv.get("Roof").cloned();
    // without its roof only a release by hand means anything
    (roof.is_some() || auto == 2 || w.lean.is_some()).then_some(WallTop { roof, auto, top, core })
}

#[cfg(test)]
mod tests {
    use ddc_geom::layered::{Layer, Opening, Strip};
    use ddc_geom::v2;

    /// Openings at the base, inside, above the own top of the wall and at the joined height come back as drawn.
    #[test]
    fn an_opening_of_a_leaning_wall_is_read_as_it_was_cut() {
        let (a, b) = ((1.0, 2.0), (5.0, 5.0));
        let st = Strip { a: v2(a.0, a.1), b: v2(b.0, b.1), layers: vec![Layer::new(0.3)], offset0: -0.1, base: 3.0, height: 7.0 };
        for deg in [-20.0f64, 10.0] {
            let lean = ddc_model::Lean::new(deg.to_radians(), 1.0);
            for (sill, height) in [(0.0, 2.0), (0.9, 1.4), (4.0, 1.5), (4.5, 3.5)] {
                let m = ddc_geom::wall_lean::opening_cutter(&st, 0.0, &lean, &Opening { along: 1.0, width: 1.2, sill, height });
                let pts: Vec<[f64; 3]> = m.positions.iter().map(|p| [p.x, p.y, p.z]).collect();
                let got = super::lean_opening((a, b), lean.angle, st.height, st.base, &pts);
                assert!((got.0 - sill).abs() < 1e-9 && (got.1 - height).abs() < 1e-9, "{deg} deg, {sill} + {height}: {got:?}");
            }
        }
    }
}
