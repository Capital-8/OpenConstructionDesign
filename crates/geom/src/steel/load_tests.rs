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

// Control examples: every number follows from the sizes in the comment, for a check on paper.
// M20: stress area 245 mm2. Strengths: bolt shear 400 MPa, bolt tension 600 MPa, bearing 500 MPa,
// weld 200 MPa; round numbers, not values of a standard.

const PAPER: Strengths = Strengths { shear: Some(400e6), tension: Some(600e6), bearing: Some(500e6), weld: Some(200e6) };

/// A joint laid out by hand: bolt axes `dir` through the mid-grip points `at`, one plate `t` thick
/// in a grip `grip`, vertical welds `leg` from the points `welds` upwards over `len`.
fn by_hand(kind: ConnKind, at: &[V3], dir: V3, (t, grip): (f64, f64), welds: &[V3], (leg, len): (f64, f64)) -> Conn {
    let mut c = beam_on_column(ConnKind::Pinned, &Params::default());
    let bolt = c.bolts[0].1.clone();
    let mut plate = c.parts.iter().find(|p| p.role == Role::Plate).unwrap().clone();
    let PartQty::Plate { t: thick, .. } = &mut plate.qty else { panic!("{:?}", plate.qty) };
    *thick = t;
    let weld = member_welds(&c)[0].clone();
    c.kind = kind;
    c.parts = vec![plate];
    c.parts.extend(welds.iter().map(|o| {
        let mut w = weld.clone();
        w.frame = crate::gsolid::Frame { o: *o, x: v3(1.0, 0.0, 0.0), y: v3(0.0, 1.0, 0.0), z: v3(0.0, 0.0, 1.0) };
        w.qty = PartQty::Weld { leg, length: len };
        w
    }));
    c.bolts = at
        .iter()
        .map(|p| {
            let mut b = bolt.clone();
            (b.dir, b.grip, b.plies) = (dir, grip, vec![0]);
            b.o = *p - dir * (grip / 2.0);
            (b.size.d, b.size.area) = (0.02, 245e-6);
            (0, b)
        })
        .collect();
    c
}

#[test]
fn control_example_fin_plate() {
    // 3 M20 in a vertical row, pitch 70 mm, 160 mm from the column axis; plate 10 mm on a web of
    // 7.1 mm; two welds 6 x 200 mm at 100 mm from the axis. V = 60 kN down at the axis.
    let row = [-0.07, 0.0, 0.07].map(|z| v3(0.0, 0.16, 3.0 + z));
    let runs = [-0.005, 0.005].map(|x| v3(x, 0.1, 2.9));
    let c = by_hand(ConnKind::Pinned, &row, v3(1.0, 0.0, 0.0), (0.01, 0.0171), &runs, (0.006, 0.2));
    let a = act(1, v3(0.0, 0.0, 3.0), v3(0.0, 1.0, 0.0), v3(0.0, 0.0, -60e3), V3::default());
    let r = &check_loaded(&c, &[a], &PAPER)[0];
    assert!(!r.unmet && r.bolts.len() == 1);
    let b = &r.bolts[0];
    // M = 60 * 0.160 = 9.6 kN m; sum z^2 = 2 * 0.07^2 = 0.0098 m2
    // end bolt: across 9.6 * 0.07 / 0.0098 = 68.571 kN, down 60 / 3 = 20 kN
    // shear = sqrt(68.571^2 + 20^2) = 71.429 kN, no tension
    near(b.shear, 71_428.571_428_6);
    assert!(b.tension.abs() < 1e-6);
    // 71.429 / (245 mm2 * 400 MPa = 98 kN) = 0.7289
    near(b.ratio.unwrap(), 0.728_862_973_8);
    // bearing on the web: 71.429 / (20 * 7.1 mm * 500 MPa = 71 kN) = 1.0060: it fails
    near(b.bearing.unwrap(), 1.006_036_217_3);
    let w = r.weld.as_ref().unwrap();
    // M = 60 * 0.100 = 6 kN m; I = 2 * 200^3 / 12 = 1.3333e6 mm3 for a unit throat
    // ends: 6e6 * 100 / 1.3333e6 = 450 N/mm across, 60e3 / 400 = 150 N/mm down: 474.342 N/mm
    // throat 6 / sqrt(2) = 4.2426 mm: 474.342 / 4.2426 = 111.803 MPa; / 200 = 0.5590
    near(w.length, 0.4);
    near(w.stress, 111.803_398_875e6);
    near(w.ratio.unwrap(), 0.559_016_994_4);
}

#[test]
fn control_example_end_plate() {
    // 4 M20, rows 100 mm above and below the beam axis, columns 50 mm to each side, plate 15 mm on a
    // flange of 15 mm. At the bolts: V = 80 kN down, N = 40 kN pull, M = 30 kN m pulling the top.
    let at: Vec<V3> = four().iter().map(|p| v3(p.0.x, 0.1, 3.0 + p.0.y)).collect();
    let c = by_hand(ConnKind::RigidEndPlate, &at, v3(0.0, 1.0, 0.0), (0.015, 0.03), &[], (0.0, 0.0));
    let a = |n: f64| act(1, v3(0.0, 0.1, 3.0), v3(0.0, 1.0, 0.0), v3(0.0, n, -80e3), v3(-30e3, 0.0, 0.0));
    let r = &check_loaded(&c, &[a(40e3)], &PAPER)[0];
    assert!(!r.unmet && r.bolts.len() == 1 && r.weld.is_none());
    let b = &r.bolts[0];
    // shear 80 / 4 = 20 kN; tension 30 * 0.1 / (4 * 0.1^2) + 40 / 4 = 75 + 10 = 85 kN
    near(b.shear, 20e3);
    near(b.tension, 85e3);
    // 20 / 98 + 85 / (245 mm2 * 600 MPa = 147 kN) = 0.2041 + 0.5782 = 0.7823
    near(b.ratio.unwrap(), 0.782_312_925_2);
    // 20 / (20 * 15 mm * 500 MPa = 150 kN) = 0.1333
    near(b.bearing.unwrap(), 0.133_333_333_3);
    // with N = 40 kN push the 75 kN stay: the relief of 10 kN is not counted
    near(check_loaded(&c, &[a(-40e3)], &PAPER)[0].bolts[0].tension, 75e3);
}

#[test]
fn control_example_foot_plate() {
    // 4 anchors M20 at the corners of a square of 300 mm. At the anchors: lift 60 kN, H = 20 kN
    // along x, M = 12 kN m about y.
    let at = [(-0.15, -0.15), (0.15, -0.15), (0.15, 0.15), (-0.15, 0.15)].map(|(x, y)| v3(x, y, 0.0));
    let c = by_hand(ConnKind::FootPlate, &at, v3(0.0, 0.0, 1.0), (0.02, 0.05), &[], (0.0, 0.0));
    let a = act(0, V3::default(), v3(0.0, 0.0, 1.0), v3(20e3, 0.0, 60e3), v3(0.0, 12e3, 0.0));
    let r = &check_loaded(&c, &[a], &PAPER)[0];
    let b = &r.bolts[0];
    assert!(!r.unmet && b.count == 4);
    // shear 20 / 4 = 5 kN; tension 60 / 4 + 12 * 0.15 / (4 * 0.15^2) = 15 + 20 = 35 kN
    near(b.shear, 5e3);
    near(b.tension, 35e3);
    // 5 / 98 + 35 / 147 = 0.0510 + 0.2381 = 0.2891
    near(b.ratio.unwrap(), 0.289_115_646_3);
}
