// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use super::*;
use ddc_geom::math::v3;
use crate::{PipeMaterial, RunSpec, SystemKind};

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

fn side(at: f64, end: End, takeoff: f64) -> Side {
    Side { at, end, takeoff, other: false, drawn: false }
}

fn line(axis: f64, straights: Vec<(Side, Side)>) -> Line {
    Line { run: 1, duct: false, material: Some("steel".into()), dn: Some(50), size: "DN50".into(), axis, round: Some((0.06, 0.004)), across: 0.06, pts: vec![v3(0.0, 0.0, 0.0), v3(axis, 0.0, 0.0)], straights }
}

fn welded(gap: f64) -> Rules {
    Rules { rules: vec![Rule { gap, ..Rule::default() }], ..Rules::default() }
}

#[test]
fn the_balance_of_an_elbow_closes() {
    // 3 m and 2 m to a corner, the elbow 76 mm centre to face, 3 mm root gap
    let l = line(
        5.0,
        vec![
            (side(0.0, End::Open, 0.0), side(3.0, End::Elbow, 0.076)),
            (side(3.0, End::Elbow, 0.076), side(5.0, End::Port, 0.0)),
        ],
    );
    let c = cut_list(&[l], &welded(0.003));
    let cuts: Vec<f64> = c.pieces.iter().map(|p| p.cut).collect();
    assert!(near(cuts[0], 3.0 - 0.076 - 0.003) && near(cuts[1], 2.0 - 0.076 - 0.006), "{cuts:?}");
    let b = c.balance[0].1;
    assert!(near(b.takeoff, 0.152) && near(b.gap, 0.009) && near(b.insertion, 0.0) && near(b.fittings, 0.0), "{b:?}");
    assert!(b.remainder().abs() < 1e-9, "{b:?}");
}

#[test]
fn a_long_straight_is_cut_to_bars_and_still_closes() {
    let l = line(14.0, vec![(side(0.0, End::Open, 0.0), side(14.0, End::Open, 0.0))]);
    let c = cut_list(&[l.clone()], &welded(0.003));
    let cuts: Vec<f64> = c.pieces.iter().map(|p| p.cut).collect();
    assert_eq!(cuts.len(), 3);
    assert!(near(cuts[0], 6.0) && near(cuts[1], 6.0) && near(cuts[2], 14.0 - 12.0 - 0.006), "{cuts:?}");
    assert_eq!(c.pieces[1].ends, (End::Cut, End::Cut));
    assert!(c.balance[0].1.remainder().abs() < 1e-9);
    // press: the pipe goes 20 mm into each coupling
    let press = Rules { rules: vec![Rule { joint: Joint::Press, insertion: 0.02, ..Rule::default() }], ..Rules::default() };
    let c = cut_list(&[l], &press);
    let sawn: f64 = c.pieces.iter().map(|p| p.cut).sum();
    assert!(near(sawn, 14.08), "{sawn}");
    assert!(c.balance[0].1.remainder().abs() < 1e-9);
}

#[test]
fn no_piece_of_a_split_is_too_short_and_a_straight_without_room_is_said() {
    let l = line(
        6.03,
        vec![(side(0.0, End::Open, 0.0), side(6.03, End::Open, 0.0))],
    );
    let c = cut_list(&[l], &Rules::default());
    let cuts: Vec<f64> = c.pieces.iter().map(|p| p.cut).collect();
    assert!(near(cuts[0], 5.93) && near(cuts[1], 0.1), "{cuts:?}");
    let short = line(0.1, vec![(side(0.0, End::Elbow, 0.076), side(0.1, End::Elbow, 0.076))]);
    let c = cut_list(&[short], &Rules::default());
    assert!(c.pieces.is_empty() && c.no_room.len() == 1);
    assert!(c.balance[0].1.remainder().abs() < 1e-9);
}

#[test]
fn a_takeoff_of_the_user_is_for_a_square_elbow_of_one_size() {
    let mut m = Model::open(":memory:").unwrap();
    let l = m.add_level("L1", 0.0).unwrap();
    let s = m.add_mep_system("HW", SystemKind::Heating).unwrap();
    // a 90 degree corner, then a 45 degree one
    let pts = vec![(0.0, 0.0, 1.0), (3.0, 0.0, 1.0), (3.0, 3.0, 1.0), (5.0, 5.0, 1.0)];
    let mut r = RunSpec::pipe(s, l, PipeMaterial::Steel, 50, pts).unwrap();
    r.bend = Some(0.1);
    m.add_mep_run(&r).unwrap();
    let rules = Rules { rules: vec![Rule { takeoff: vec![(End::Elbow, 0.076)], ..Rule::default() }], ..Rules::default() };
    let c = cut_list(&m.fab_lines(None).unwrap(), &rules);
    let p = &c.pieces;
    assert_eq!(p.len(), 3, "{p:?}");
    let slant = 0.1 * (std::f64::consts::PI / 8.0).tan();
    let last = 8f64.sqrt() - slant;
    assert!(near(p[0].cut, 3.0 - 0.076) && near(p[1].cut, 3.0 - 0.076 - slant) && near(p[2].cut, last), "{p:?}");
    assert!(c.balance[0].1.remainder().abs() < 1e-9);
}

#[test]
fn small_settings_do_not_make_impossible_pieces() {
    let run = |len: f64| line(len, vec![(side(0.0, End::Open, 0.0), side(len, End::Open, 0.0))]);
    let rules = Rules { min_piece: 0.0, ..welded(0.003) };
    let c = cut_list(&[run(6.001)], &rules);
    assert!(c.pieces.len() == 2 && c.pieces.iter().all(|p| p.cut > 0.0), "{:?}", c.pieces);
    let deep = Rules { rules: vec![Rule { insertion: 3.5, ..Rule::default() }], ..Rules::default() };
    let c = cut_list(&[run(14.0)], &deep);
    assert!(c.pieces.is_empty() && c.no_room.len() == 1);
    let bare = Line { round: Some((0.06, 0.0)), ..run(2.0) };
    let c = cut_list(&[bare], &Rules { density: vec![("steel".into(), 7850.0)], ..Rules::default() });
    assert_eq!(c.pieces[0].kg, None);
}

#[test]
fn a_thread_goes_into_a_valve_as_into_a_coupling() {
    let l = line(2.0, vec![(side(0.0, End::Port, 0.0), side(2.0, End::Port, 0.0))]);
    let rules = Rules { rules: vec![Rule { joint: Joint::Thread, insertion: 0.015, ..Rule::default() }], ..Rules::default() };
    let c = cut_list(&[l], &rules);
    assert!(near(c.pieces[0].cut, 2.03), "{:?}", c.pieces);
    assert!(c.balance[0].1.remainder().abs() < 1e-9);
}

#[test]
fn welds_follow_the_joint_type() {
    let elbow = line(
        5.0,
        vec![
            (side(0.0, End::Open, 0.0), side(3.0, End::Elbow, 0.076)),
            (side(3.0, End::Elbow, 0.076), side(5.0, End::Port, 0.0)),
        ],
    );
    let long = line(14.0, vec![(side(0.0, End::Open, 0.0), side(14.0, End::Open, 0.0))]);
    let of = |l: &Line, joint| {
        let rules = Rules { rules: vec![Rule { joint, ..Rule::default() }], ..Rules::default() };
        cut_list(std::slice::from_ref(l), &rules).welds
    };
    let sum = |w: &[Weld]| w.iter().map(|w| w.count).sum::<u32>();
    let w = of(&elbow, Joint::Weld);
    assert_eq!(sum(&w), 3, "{w:?}");
    assert!(near(w[0].s, 3.0 - 0.076) && near(w[1].s, 3.0 + 0.076) && near(w[2].s, 5.0), "{w:?}");
    assert_eq!((sum(&of(&long, Joint::Weld)), sum(&of(&long, Joint::Flange)), sum(&of(&long, Joint::Press))), (2, 4, 0));
    // two runs that carry on: one weld between them, counted by one of the two
    let mut a = line(2.0, vec![(side(0.0, End::Open, 0.0), side(2.0, End::Run, 0.0))]);
    let mut b = a.clone();
    (a.run, b.run) = (1, 2);
    b.straights = vec![(Side { other: true, ..side(0.0, End::Run, 0.0) }, side(2.0, End::Open, 0.0))];
    assert_eq!(sum(&cut_list(&[a, b], &Rules::default()).welds), 1);
}

#[test]
fn pieces_are_nested_longest_first_with_the_saw_cut_and_the_weight() {
    let straight = |len: f64| line(len, vec![(side(0.0, End::Open, 0.0), side(len, End::Open, 0.0))]);
    let rules = Rules { kerf: 0.005, density: vec![("steel".into(), 7850.0)], ..Rules::default() };
    let c = cut_list(&[straight(2.0), straight(3.5), straight(2.495), straight(1.0)], &rules);
    let bars: Vec<Vec<f64>> = c.bars.iter().map(|b| b.pieces.iter().map(|&i| c.pieces[i].cut).collect()).collect();
    // 3.5 + 2.495 fill a bar to the millimetre: the last cut needs no saw after it
    assert_eq!(bars, [vec![3.5, 2.495], vec![2.0, 1.0]]);
    assert!(near(c.waste(&rules), 12.0 - 8.995));
    assert!(c.bars[0].remnant.is_none() && c.bars[1].remnant.is_some_and(|r| near(r, 6.0 - 3.01)));
    let kg_m = std::f64::consts::FRAC_PI_4 * (0.06f64.powi(2) - 0.052f64.powi(2)) * 7850.0;
    assert!(near(c.pieces[0].kg.unwrap(), 2.0 * kg_m));
}

#[test]
fn a_run_with_a_corner_and_a_branch_is_measured_from_the_model() {
    let mut m = Model::open(":memory:").unwrap();
    let l = m.add_level("L1", 0.0).unwrap();
    let s = m.add_mep_system("HW", SystemKind::Heating).unwrap();
    let pipe = |pts: Vec<(f64, f64, f64)>| {
        let mut r = RunSpec::pipe(s, l, PipeMaterial::Steel, 50, pts).unwrap();
        r.bend = Some(0.1);
        r
    };
    let main = m.add_mep_run(&pipe(vec![(0.0, 0.0, 1.0), (4.0, 0.0, 1.0), (4.0, 2.0, 1.0)])).unwrap();
    let branch = m.add_mep_run(&pipe(vec![(2.0, 0.0, 1.0), (2.0, -1.5, 1.0)])).unwrap();
    let lines = m.fab_lines(None).unwrap();
    let c = cut_list(&lines, &Rules::default());
    for (run, b) in &c.balance {
        assert!(b.remainder().abs() < 1e-9, "run {run}: {b:?}");
        assert!(near(b.fittings, 0.0), "run {run}: {b:?}");
    }
    let of = |run: i64| c.pieces.iter().filter(|p| p.run == run).collect::<Vec<_>>();
    let (a, b) = (of(main), of(branch));
    assert_eq!(a.len(), 3);
    assert_eq!((a[0].ends.0, a[0].ends.1, a[1].ends.1, a[2].ends.0), (End::Open, End::Tee, End::Elbow, End::Elbow));
    // the elbow of radius 0.1 takes 0.1 from each side of the corner
    assert!(near(a[1].s1, 3.9) && near(a[2].cut, 1.9), "{a:?}");
    assert!(near(b[0].cut + b[0].s0, 1.5) && b[0].ends.0 == End::Tee, "{b:?}");
    // the same centre line as the model states for the runs
    assert!(near(c.balance.iter().map(|x| x.1.axis).sum(), 7.5));
}
