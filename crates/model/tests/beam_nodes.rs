// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Beams that meet in one point: volumes worked out by hand, no room twice, no gap, any drawing order.

use ddc_geom::csg::Body;
use ddc_geom::{v3, V3};
use ddc_model::{BeamJoin, BeamSpec, ColumnSpec, Just, MemberShape, Model};

const H: f64 = 0.3;

fn polar(l: f64, deg: f64) -> (f64, f64) {
    let (s, c) = deg.to_radians().sin_cos();
    (l * c, l * s)
}

/// Beams from the origin (width, direction), drawn in `order`, every `back` one from its far end;
/// with a square column of side `col`. Bodies in the order of `of`.
fn node(of: &[(f64, f64)], order: &[usize], back: bool, col: Option<f64>) -> Vec<Body> {
    let mut m = Model::open(":memory:").unwrap();
    let level = m.add_level("L0", 0.0).unwrap();
    let mut ty = |b: f64, h: f64| m.add_member_type(&format!("R{b}x{h}"), &MemberShape::Rect { b, h }, "Concrete").unwrap();
    let types: Vec<i64> = of.iter().enumerate().map(|(i, o)| ty(o.0, H + i as f64 * 1e-12)).collect();
    if let Some(c) = col {
        let member_type = ty(c, c);
        m.add_column(&ColumnSpec { level, top_level: None, member_type, structural: true, at: (0.0, 0.0), base_offset: 0.0, top_offset: 3.0, rotation: 0.0, top_at: None }).unwrap();
    }
    let mut ids = vec![0; of.len()];
    for &i in order {
        let far = polar(3.0, of[i].1);
        let (mut a, mut b) = ((0.0, 0.0, 3.0), (far.0, far.1, 3.0));
        if back {
            std::mem::swap(&mut a, &mut b);
        }
        ids[i] = m
            .add_beam(&BeamSpec {
                level, member_type: types[i], a, b, bulge: 0.0, yjust: Just::Center, zjust: Just::Pos, rotation: 0.0,
                start_ext: 0.0, end_ext: 0.0, join_start: BeamJoin::Auto, join_end: BeamJoin::Auto, top_level: None,
            })
            .unwrap();
    }
    ids.iter()
        .map(|&id| {
            let mesh = m.member_mesh("beam", id).unwrap();
            assert!(mesh.is_watertight(), "beam {id} is not closed");
            let b = Body::from_mesh(&mesh, 0);
            let q = m.beam_quantities(id).unwrap().volume;
            assert!((q - b.volume()).abs() < 1e-9, "schedule {q}, body {}", b.volume());
            b
        })
        .collect()
}

/// No point round the node is in two beams, and every point closer to it than `full` is in one.
fn once(all: &[Body], full: f64) {
    for i in 0..14_400usize {
        let at = |k: usize| ((k % 120) as f64 + 0.4137) / 120.0 - 0.5;
        let q = v3(at(i) * 0.8, at(i / 120) * 0.8, 2.85);
        let n = all.iter().filter(|b| b.contains(q)).count();
        assert!(n < 2, "{n} beams at {q:?}");
        assert!(n == 1 || v3(q.x, q.y, 0.0).len() >= full, "gap at {q:?}");
    }
}

/// A beam of width `w` with its neighbours `l` and `r` degrees away, mitred with both, by hand.
fn mitred(w: f64, l: f64, r: f64) -> f64 {
    let cot = |d: f64| 1.0 / (d / 2.0).to_radians().tan();
    H * (3.0 * w - w * w / 8.0 * (cot(l) + cot(r)))
}

#[test]
fn three_beams_in_a_point_are_mitred_with_both_neighbours() {
    // equal gaps, all within half a turn, and unequal widths
    for (of, hand) in [
        (vec![(0.2, 0.0), (0.2, 120.0), (0.2, 240.0)], vec![mitred(0.2, 120.0, 120.0); 3]),
        (vec![(0.2, 0.0), (0.2, 40.0), (0.2, 80.0)], vec![mitred(0.2, 40.0, 280.0), mitred(0.2, 40.0, 40.0), mitred(0.2, 280.0, 40.0)]),
        (vec![(0.1, 10.0), (0.25, 100.0), (0.2, 220.0)], vec![mitred(0.1, 90.0, 150.0), mitred(0.25, 120.0, 90.0), mitred(0.2, 150.0, 120.0)]),
    ] {
        for (order, back) in [([0, 1, 2], false), ([2, 0, 1], false), ([1, 2, 0], true)] {
            let all = node(&of, &order, back, None);
            for (b, hand) in all.iter().zip(&hand) {
                assert!((b.volume() - hand).abs() < 1e-9, "{of:?} {order:?}: {} by hand {hand}", b.volume());
            }
            once(&all, if of[1].1 == 40.0 { 0.0 } else { of.iter().fold(1.0, |f: f64, o| f.min(o.0 / 2.0)) });
        }
    }
}

#[test]
fn beams_beside_a_thin_column_are_mitred_there() {
    let (c, t) = (0.075_f64, 20f64.to_radians().tan());
    let (s40, c40) = 40f64.to_radians().sin_cos();
    // both cuts, the column face and the mitre, cross `c * t` off the axis
    let a = H * ((3.0 - c) * 0.1 - (0.05 - c * t).powi(2) / (2.0 * t));
    let b = H * ((3.0 - c / c40) * 0.25 - (0.125 - c * t).powi(2) / 2.0 * (s40 / c40 + 1.0 / t));
    let of = [(0.1, 0.0), (0.25, 40.0)];
    for (order, back) in [([0, 1], false), ([1, 0], false), ([0, 1], true)] {
        let all = node(&of, &order, back, Some(2.0 * c));
        for (got, hand) in all.iter().zip([a, b]) {
            assert!((got.volume() - hand).abs() < 1e-9, "{order:?}: {} by hand {hand}", got.volume());
        }
        once(&all, 0.0);
        // beside the column the mitre leaves nothing out: the node side of the 20 degree line
        let q: V3 = v3(0.12, 0.12 * t - 0.004, 2.85);
        assert_eq!(all.iter().filter(|b| b.contains(q)).count(), 1, "gap at {q:?}");
    }
}

/// A column that covers the corner between two beams leaves their ends as they were.
#[test]
fn a_wide_column_keeps_the_ends_on_its_faces() {
    let all = node(&[(0.2, 0.0), (0.2, 90.0)], &[0, 1], false, Some(0.4));
    for b in all {
        assert!((b.volume() - H * 0.2 * 2.8).abs() < 1e-9, "{}", b.volume());
    }
}
