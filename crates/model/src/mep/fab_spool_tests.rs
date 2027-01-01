// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use super::*;
use crate::fab::{Rule, Side};
use ddc_geom::math::v3;
use crate::{Model, PipeMaterial, RunSpec, SystemKind};
use crate::fab::cut_list;

/// 14 m of straight pipe, an elbow and 1 m across.
fn lines() -> Vec<Line> {
    let mut m = Model::open(":memory:").unwrap();
    let l = m.add_level("L1", 0.0).unwrap();
    let s = m.add_mep_system("HW", SystemKind::Heating).unwrap();
    let mut r = RunSpec::pipe(s, l, PipeMaterial::Steel, 50, vec![(0.0, 0.0, 1.0), (14.0, 0.0, 1.0), (14.0, 1.0, 1.0)]).unwrap();
    r.bend = Some(0.1);
    m.add_mep_run(&r).unwrap();
    m.fab_lines(None).unwrap()
}

#[test]
fn pieces_are_joined_to_one_spool_when_nothing_limits_it() {
    let c = cut_list(&lines(), &Rules::default());
    assert_eq!(c.spools.len(), 1, "{:?}", c.spools);
    assert_eq!(c.spools[0].pieces.len(), c.pieces.len());
    assert!(!c.spools[0].too_big && c.welds.iter().all(|w| !w.site));
}

#[test]
fn the_vehicle_and_the_door_split_at_joints() {
    let rules = Rules { vehicle: Some([7.0, 2.4, 2.4]), door: Some([1.4, 2.0]), ..Rules::default() };
    let c = cut_list(&lines(), &rules);
    // the two whole bars go alone, the rest of the first straight stays on the elbow
    assert_eq!(c.spools.len(), 1, "{:?}", c.spools);
    assert_eq!(c.spools[0].pieces, [2, 3]);
    for s in c.spools.iter().filter(|s| !s.too_big) {
        assert!(s.extent[0] <= 7.0 + 1e-6 && s.extent[1] <= 2.0 && s.extent[2] <= 1.4, "{s:?}");
    }
    assert_eq!(c.welds.iter().filter(|w| w.site).count(), 2, "{:?}", c.welds);
    // nothing is lost or doubled by splitting
    let mut all: Vec<usize> = c.spools.iter().flat_map(|s| s.pieces.clone()).collect();
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), c.spools.iter().map(|s| s.pieces.len()).sum::<usize>());
}

/// A straight of run `run` along x from `from`, with what stands at its two ends.
fn straight(run: i64, from: f64, len: f64, ends: (End, End), other: bool) -> Line {
    let side = |at: f64, end: End, other: bool| Side { at, end, takeoff: 0.0, other, drawn: false };
    Line {
        run,
        duct: false,
        material: None,
        dn: None,
        size: "DN50".into(),
        axis: len,
        round: None,
        across: 0.06,
        pts: vec![v3(from, 0.0, 0.0), v3(from + len, 0.0, 0.0)],
        straights: vec![(side(0.0, ends.0, other), side(len, ends.1, false))],
    }
}

fn counts(c: &CutList) -> (u32, u32) {
    let of = |site: bool| c.welds.iter().filter(|w| w.site == site).map(|w| w.count).sum();
    (of(true), of(false))
}

fn short(joint: Joint) -> Rules {
    Rules { vehicle: Some([7.0, 2.4, 2.4]), rules: vec![Rule { joint, ..Rule::default() }], ..Rules::default() }
}

#[test]
fn an_open_joint_of_two_runs_is_welded_on_site() {
    let a = straight(1, 0.0, 6.0, (End::Open, End::Run), false);
    let b = straight(2, 6.0, 6.0, (End::Run, End::Open), true);
    let c = cut_list(&[a, b], &short(Joint::Weld));
    assert_eq!(counts(&c), (1, 0), "{:?}", c.welds);
}

#[test]
fn flanges_stay_in_the_shop_and_a_socket_has_one_weld_of_two_on_site() {
    let long = [straight(1, 0.0, 14.0, (End::Open, End::Open), false)];
    assert_eq!(counts(&cut_list(&long, &short(Joint::Flange))), (0, 4));
    assert_eq!(counts(&cut_list(&long, &short(Joint::Socket))), (2, 2));
}

#[test]
fn a_straight_whose_fitting_went_to_the_neighbour_is_no_spool() {
    let mut a = straight(1, 0.0, 6.0, (End::Open, End::Elbow), false);
    let mut b = straight(2, 6.0, 6.0, (End::Elbow, End::Open), false);
    (a.straights[0].1.takeoff, b.straights[0].0.takeoff) = (0.1, 0.1);
    let c = cut_list(&[a, b], &short(Joint::Weld));
    assert_eq!(c.spools.len(), 1, "{:?}", c.spools);
    assert_eq!(counts(&c), (1, 1));
}

#[test]
fn a_split_at_an_elbow_keeps_one_weld_in_the_shop_though_the_straight_carries_on() {
    // 6 m, an elbow, 6 m that carry on into a second run
    let mut a = straight(1, 0.0, 6.0, (End::Open, End::Elbow), false);
    let mut b = straight(1, 0.0, 12.0, (End::Elbow, End::Run), false);
    a.straights[0].1.takeoff = 0.1;
    b.straights[0].0 = Side { at: 6.0, takeoff: 0.1, ..b.straights[0].0 };
    a.axis = 12.0;
    a.pts = b.pts.clone();
    a.straights.push(b.straights.remove(0));
    let c = cut_list(&[a, straight(2, 12.0, 1.0, (End::Run, End::Open), true)], &short(Joint::Weld));
    let at_elbow: Vec<bool> = c.welds.iter().filter(|w| w.run == 1 && (w.s - 6.0).abs() < 0.2).map(|w| w.site).collect();
    assert_eq!(at_elbow, [false, true], "{:?}", c.welds);
}
