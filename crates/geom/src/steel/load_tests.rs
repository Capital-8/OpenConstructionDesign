// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Hand calculations of bolt groups and welds, and the balance of every covered joint.

use super::super::tests::{bar, col, heb200, ipe300, sound};
use super::super::{Conn, Params};
use super::*;

fn near(a: f64, b: f64) {
    assert!((a - b).abs() <= 1e-6 * b.abs().max(1.0), "{a} is not {b}");
}

/// Four points 100 mm apart in x and 200 mm in y.
fn four() -> Vec<(V3, f64)> {
    [(-0.05, -0.1), (0.05, -0.1), (0.05, 0.1), (-0.05, 0.1)].map(|(x, y)| (v3(x, y, 0.0), 1.0)).to_vec()
}

#[test]
fn eccentric_shear_of_four_bolts_as_by_hand() {
    // 100 kN down, 200 mm off: M = 20 kN m, sum r^2 = 4 (0.05^2 + 0.1^2) = 0.05 m^2;
    // far bolts take 100/4 + 20*0.05/0.05 = 45 kN down and 20*0.1/0.05 = 40 kN across
    let (q, ok) = elastic(&four(), v3(0.2, 0.0, 0.0), v3(0.0, -100e3, 0.0), V3::default());
    assert!(ok);
    near(q.iter().map(|q| q.len()).fold(0.0, f64::max), 45e3f64.hypot(40e3));
    near(q.iter().map(|q| q.y).sum(), -100e3);
}

#[test]
fn moment_across_the_plate_pulls_one_row() {
    // M = 20 kN m about x: 20*0.1/(4*0.1^2) = 50 kN in each of the two bolts of a row
    let (q, ok) = elastic(&four(), V3::default(), V3::default(), v3(20e3, 0.0, 0.0));
    assert!(ok);
    let mut z: Vec<f64> = q.iter().map(|q| q.z).collect();
    z.sort_by(f64::total_cmp);
    [-50e3, -50e3, 50e3, 50e3].iter().zip(&z).for_each(|(a, b)| near(*b, *a));
}

#[test]
fn a_row_of_bolts_cannot_take_a_moment_about_itself() {
    let row: Vec<(V3, f64)> = [-0.07, 0.0, 0.07].map(|z| (v3(0.0, 0.0, z), 1.0)).to_vec();
    assert!(elastic(&row, V3::default(), v3(0.0, 0.0, -50e3), v3(0.0, 5e3, 0.0)).1);
    assert!(!elastic(&row, V3::default(), v3(0.0, 0.0, -50e3), v3(0.0, 0.0, 5e3)).1);
}

fn beam_on_column(kind: ConnKind, p: &Params) -> Conn {
    // the beam runs from the column axis along y
    let ms = [col(0.0, 0.0, 0.0, 6.0, heb200()), bar(v3(0.0, 0.0, 3.0), v3(0.0, 5.0, 3.0), ipe300(), false)];
    sound(kind, &ms, p)
}

fn act(member: usize, at: V3, out: V3, f: V3, m: V3) -> Action {
    Action { member, at, out, f, m }
}

const S: Strengths = Strengths { shear: Some(200e6), tension: Some(400e6), bearing: Some(500e6), weld: Some(200e6) };

#[test]
fn fin_plate_carries_the_shear_at_its_distance() {
    let c = beam_on_column(ConnKind::Pinned, &Params::default());
    let v = 60e3;
    let node = v3(0.0, 0.0, 3.0);
    let a = act(1, node, v3(0.0, 1.0, 0.0), v3(0.0, 0.0, -v), V3::default());
    let r = check_loaded(&c, &[a], &S);
    assert_eq!(r.len(), 1);
    let (u, n) = (&r[0], c.bolts.len());
    assert!(!u.unmet && u.bolts.len() == 1 && u.bolts[0].count == n, "{u:?}");
    let b = &u.bolts[0];
    // one vertical row: V/n down with V e along the beam at the end bolt
    let mid: Vec<V3> = c.bolts.iter().map(|b| b.1.o).collect();
    let e = mid[0].y;
    let zc = mid.iter().map(|p| p.z).sum::<f64>() / n as f64;
    let sum: f64 = mid.iter().map(|p| (p.z - zc).powi(2)).sum();
    let far = mid.iter().map(|p| (p.z - zc).abs()).fold(0.0, f64::max);
    near(b.shear, (v / n as f64).hypot(v * e * far / sum));
    assert!(e > 0.1, "past the column face: {e}");
    let size = &c.bolts[0].1.size;
    near(b.ratio.unwrap(), b.shear / (size.area * 200e6) + b.tension / (size.area * 400e6));
    // the web of the beam is thinner than the plate
    near(b.bearing.unwrap(), b.shear / (size.d * 0.0071 * 500e6));
}

#[test]
fn fin_plate_welds_are_two_runs_and_take_shear_and_moment() {
    let c = beam_on_column(ConnKind::Pinned, &Params::default());
    assert_eq!(member_welds(&c).len(), 2);
    let v = 60e3;
    let face = v3(0.0, 0.1, 3.0);
    let a = act(1, face, v3(0.0, 1.0, 0.0), v3(0.0, 0.0, -v), V3::default());
    let w = check_loaded(&c, &[a], &S)[0].weld.clone().unwrap();
    // at the face the welds see the shear alone, but for the lap of the plate on the web
    let pure = v / (w.length * w.leg / 2f64.sqrt());
    assert!(w.stress >= pure * 0.999 && w.stress < pure * 1.6, "{} against {pure}", w.stress);
    near(w.ratio.unwrap(), w.stress / 200e6);
}

#[test]
fn end_plate_tension_balances_the_moment_and_ignores_compression() {
    let c = beam_on_column(ConnKind::RigidEndPlate, &Params::default());
    let zs: Vec<f64> = c.bolts.iter().map(|b| b.1.o.z).collect();
    let zc = zs.iter().sum::<f64>() / zs.len() as f64;
    let sum: f64 = zs.iter().map(|z| (z - zc).powi(2)).sum();
    let reach = |s: f64| zs.iter().map(|z| s * (z - zc)).fold(f64::MIN, f64::max);
    let (top, low) = (reach(1.0), reach(-1.0));
    assert!((top - low).abs() > 1e-3, "the bolt pattern tells top from bottom");
    let use_of = |n: f64, m: f64| {
        let a = act(1, v3(0.0, 0.1, zc), v3(0.0, 1.0, 0.0), v3(0.0, n, 0.0), v3(m, 0.0, 0.0));
        check_loaded(&c, &[a], &S)[0].bolts[0].clone()
    };
    // about -x the moment pulls the top of the beam off the column, about x the bottom
    let b = use_of(0.0, -30e3);
    assert_eq!(b.count, c.bolts.len());
    near(b.tension, 30e3 * top / sum);
    near(use_of(0.0, 30e3).tension, 30e3 * low / sum);
    near(use_of(-200e3, -30e3).tension, b.tension);
    near(use_of(200e3, -30e3).tension, b.tension + 200e3 / b.count as f64);
}

#[test]
fn stiffener_welds_are_not_counted_for_the_member() {
    let c = beam_on_column(ConnKind::RigidEndPlate, &Params::default());
    let all = c.parts.iter().filter(|p| p.role == Role::Weld).count();
    let own = member_welds(&c).len();
    assert!(own > 0 && own <= 12 && all > own, "{own} of {all}");
}

#[test]
fn foot_plate_anchors_and_ring_weld() {
    let tube = super::super::tests::pipe(0.1683, 0.008);
    let c = sound(ConnKind::FootPlate, &[col(0.0, 0.0, 0.0, 3.0, tube)], &Params::default());
    let up = v3(0.0, 0.0, 1.0);
    let n = c.bolts.len() as f64;
    let down = check_loaded(&c, &[act(0, V3::default(), up, v3(0.0, 0.0, -300e3), V3::default())], &S);
    let b = &down[0].bolts[0];
    assert!(b.anchor && b.tension.abs() < 1.0 && b.shear < 1.0, "a compression is carried by the plate: {b:?}");
    let lift = check_loaded(&c, &[act(0, V3::default(), up, v3(0.0, 0.0, 80e3), V3::default())], &S);
    near(lift[0].bolts[0].tension, 80e3 / n);
    let w = lift[0].weld.clone().unwrap();
    near(w.stress, 80e3 / (std::f64::consts::PI * 0.1683 * w.leg / 2f64.sqrt()));
}

#[test]
fn no_strength_no_ratio_and_other_joints_stay_unchecked() {
    let c = beam_on_column(ConnKind::Pinned, &Params::default());
    let a = act(1, v3(0.0, 0.0, 3.0), v3(0.0, 1.0, 0.0), v3(0.0, 0.0, -1e4), V3::default());
    let u = &check_loaded(&c, &[a], &Strengths::default())[0];
    assert!(u.bolts[0].shear > 0.0 && u.bolts[0].ratio.is_none() && u.bolts[0].bearing.is_none());
    assert!(u.weld.as_ref().unwrap().ratio.is_none());
    let mut other = c.clone();
    other.kind = ConnKind::BeamSplice;
    assert!(check_loaded(&other, &[a], &S).is_empty());
    let mut wood = c;
    wood.mats = vec![Mat::Steel, Mat::Timber];
    assert!(check_loaded(&wood, &[a], &S).is_empty());
}
