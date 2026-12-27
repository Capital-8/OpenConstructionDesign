// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The floor opening over a stair ends at the upper riser of the flight that arrives: a box round
//! the whole stair reaches past it wherever that flight is the shorter one, and leaves a gap in
//! front of the top step.

use ddc_geom::stair::Flight;
use ddc_geom::{poly, v2, V2};

use crate::GStair;

/// Gives the floor back beyond the top riser of `st` to the opening that stands over it.
pub(crate) fn open_to_arrival(holes: &mut [Vec<(f64, f64)>], st: &GStair) {
    if !holes.is_empty() {
        return;
    }
    let Ok(lay) = st.def().layout() else { return };
    // a spiral has no last flight: its opening stays round
    let Some(last) = lay.flights.iter().max_by(|a, b| a.z0.total_cmp(&b.z0)) else { return };
    let top = lay.tread * last.treads() as f64;
    let at = |u: f64, w: f64| last.start + last.dir * u + last.right() * w;
    let under = at(top - lay.tread / 2.0, last.width / 2.0);
    for hole in holes.iter_mut() {
        let ring: Vec<V2> = hole.iter().map(|p| v2(p.0, p.1)).collect();
        if ring.len() < 3 || ddc_geom::predicates::point_in_ring(under, &ring) <= 0 {
            continue;
        }
        let far = ring.iter().map(|&p| (p - last.start).len()).fold(0.0, f64::max) + 1.0;
        let (lo, hi) = sides(&lay.flights, last, top, lay.tread, far);
        let mut strip = vec![at(top, lo), at(top, hi), at(far, hi), at(far, lo)];
        if poly::area(&strip) < 0.0 {
            strip.reverse();
        }
        let Some(pieces) = poly::subtract(&[ring], &[strip]) else { continue };
        if let [(outer, inner)] = pieces.as_slice() {
            if inner.is_empty() {
                *hole = outer.iter().map(|p| (p.x, p.y)).collect();
            }
        }
    }
}

/// Width of the strip past the top riser, across the arriving flight: unbounded, except half way
/// to a flight that runs beside it, whose head still needs the opening.
fn sides(flights: &[Flight], last: &Flight, top: f64, tread: f64, far: f64) -> (f64, f64) {
    let (mut lo, mut hi) = (-far, far);
    for f in flights {
        let ring = f.ring(tread);
        if ring.iter().all(|&p| (p - last.start).dot(last.dir) <= top + 1e-6) {
            continue;
        }
        let across = ring.iter().map(|&p| (p - last.start).dot(last.right()));
        let (min, max) = across.fold((f64::MAX, f64::MIN), |a, w| (a.0.min(w), a.1.max(w)));
        if min >= last.width - 1e-6 {
            hi = hi.min((last.width + min) / 2.0);
        } else if max <= 1e-6 {
            lo = lo.max(max / 2.0);
        }
    }
    (lo, hi)
}

#[cfg(test)]
mod tests {
    use ddc_geom::stair::Shape;

    use super::*;

    const GAP: f64 = 0.05;
    const SLAB: f64 = 0.2;
    const CLEAR: f64 = 2.0;

    fn stair(shape: Shape, height: f64) -> GStair {
        GStair {
            origin: (3.0, 4.0),
            angle: std::f64::consts::FRAC_PI_2,
            shape,
            width: 1.2,
            max_riser: 0.18,
            landing: 1.2,
            height,
        }
    }

    fn inside(p: V2, ring: &[(f64, f64)]) -> bool {
        let ring: Vec<V2> = ring.iter().map(|q| v2(q.0, q.1)).collect();
        ddc_geom::predicates::point_in_ring(p, &ring) > 0
    }

    #[test]
    fn the_opening_ends_at_the_upper_riser_and_keeps_the_headroom() {
        let shapes = [
            Shape::Straight,
            Shape::L { left: true, first: None },
            Shape::L { left: false, first: None },
            Shape::U { left: true, first: None, gap: 0.1 },
            Shape::U { left: false, first: None, gap: 0.1 },
        ];
        // 17 and 16 risers
        for (shape, height) in shapes.into_iter().flat_map(|s| [(s, 3.0), (s, 2.8)]) {
            let st = stair(shape, height);
            let lay = st.def().layout().unwrap();
            let points = lay.flights.iter().map(|f| f.ring(lay.tread)).chain(lay.landings.iter().map(|l| l.ring.clone()));
            let (mut lo, mut hi) = (v2(f64::MAX, f64::MAX), v2(f64::MIN, f64::MIN));
            for p in points.flatten() {
                (lo, hi) = (v2(lo.x.min(p.x), lo.y.min(p.y)), v2(hi.x.max(p.x), hi.y.max(p.y)));
            }
            let (lo, hi) = (v2(lo.x - GAP, lo.y - GAP), v2(hi.x + GAP, hi.y + GAP));
            let mut holes = vec![vec![(lo.x, lo.y), (hi.x, lo.y), (hi.x, hi.y), (lo.x, hi.y)]];
            let before = holes[0].clone();
            open_to_arrival(&mut holes, &st);
            let last = lay.flights.iter().max_by(|a, b| a.z0.total_cmp(&b.z0)).unwrap();
            let top = lay.tread * last.treads() as f64;
            let mid = last.right() * (last.width / 2.0);
            let step_off = last.start + last.dir * (top + 0.05) + mid;
            assert!(!inside(step_off, &holes[0]), "{shape:?} {height}: no floor past the top riser");
            assert!(inside(last.start + last.dir * (top - 0.01) + mid, &holes[0]), "{shape:?} {height}");
            for f in &lay.flights {
                for i in 0..f.treads() {
                    let z = f.z0 + (i + 1) as f64 * lay.riser;
                    if height - SLAB - z >= CLEAR || z >= height - 1e-6 {
                        continue;
                    }
                    for w in [0.01, f.width / 2.0, f.width - 0.01] {
                        let p = f.start + f.dir * ((i as f64 + 0.5) * lay.tread) + f.right() * w;
                        assert!(!inside(p, &before) || inside(p, &holes[0]), "{shape:?} {height}: head hits over tread {i}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_built_project_has_floor_past_every_stair() {
        let spec = serde_json::json!({"typology": "hospital_wing", "floors": 4, "basements": 1});
        let p = crate::project::build_project(&crate::project::parse_spec(&spec).unwrap()).unwrap();
        let mut all: Vec<_> = p.basements.iter().chain(&p.storeys).collect();
        all.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
        let mut seen = 0;
        for k in 1..all.len() {
            for st in &all[k - 1].layout.stairs {
                let lay = st.def().layout().unwrap();
                let last = lay.flights.iter().max_by(|a, b| a.z0.total_cmp(&b.z0)).unwrap();
                let run = lay.tread * last.treads() as f64 + 0.05;
                let p = last.start + last.dir * run + last.right() * (last.width / 2.0);
                let open = all[k].layout.slab_holes.iter().any(|h| inside(p, h));
                assert!(!open, "{}: no floor where the stair from below arrives", all[k].name);
                seen += 1;
            }
        }
        assert!(seen > 0);
    }
}
