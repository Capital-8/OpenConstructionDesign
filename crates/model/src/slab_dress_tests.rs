// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! What stands on a roof or slab besides its own row goes with it: profiles along the edges,
//! the eaves soffit, tapered insulation with its drains.

use crate::{Edit, LayerSpec, Model, OpeningHost, RoofKind, RoofSpec, SlabSpec, SweepHost, SweepSpec, Target};
use ddc_geom::sketch::{Sketch, SketchCurve};
use ddc_geom::sweep::SweepKind;
use ddc_geom::v2;

fn setup() -> (Model, i64, i64) {
    let mut m = Model::open(":memory:").unwrap();
    let l = m.add_level("L1", 0.0).unwrap();
    let t = m.add_slab_type("S", &[LayerSpec { material: "C".into(), thickness: 0.2 }]).unwrap();
    (m, l, t)
}

fn count(m: &Model, sql: &str) -> i64 {
    m.sql().query_row(sql, [], |r| r.get(0)).unwrap()
}

fn sweep(kind: SweepKind, profile: &str, host: SweepHost) -> SweepSpec {
    SweepSpec { kind, profile: profile.into(), host, side: -1, z: 0.0, dx: 0.0, dy: 0.0, material: None }
}

/// A 6 x 4 m flat slab at `level + 3` with 2 % insulation toward one drain.
fn wedged(m: &mut Model, l: i64, t: i64) -> (i64, i64) {
    let outer = vec![(0.0, 0.0), (6.0, 0.0), (6.0, 4.0), (0.0, 4.0)];
    let slab = m.add_slab(&SlabSpec { level: l, slab_type: t, offset: 3.0, outer, holes: vec![] }).unwrap();
    let w = m.add_taper_on_slab(slab, 0.02, 0.03).unwrap();
    m.add_drain(w, (1.0, 2.0)).unwrap();
    (slab, w)
}

#[test]
fn a_copied_roof_takes_its_gutter_fascia_and_soffit() {
    let (mut m, l, t) = setup();
    let ring = vec![(0.0, 0.0), (6.0, 0.0), (6.0, 4.0), (0.0, 4.0)];
    let kind = RoofKind::Footprint { ring, slopes: vec![Some(30.0), None, Some(30.0), None], mansard: None };
    let roof = m.add_roof(&RoofSpec { level: l, slab_type: t, offset: 3.0, overhang: 0.4, fascia: 0.0, kind }).unwrap();
    let host = SweepHost::Roof { roof, rakes: false };
    let g = m.add_sweep(&sweep(SweepKind::Gutter, "gutter_half_round_150", host.clone())).unwrap();
    m.add_sweep(&sweep(SweepKind::Fascia, "fascia_200", host)).unwrap();
    m.add_soffit(roof, 0.1, 0.02, None).unwrap();
    let length = m.sweep_quantities(g).unwrap().length;

    let new = m.copy_elements(&[Target::Roof(roof)], &[(20.0, 0.0)]).unwrap();
    let Target::Roof(n) = new[0] else { panic!("{new:?}") };
    assert_eq!(m.soffits(n).unwrap().len(), 1, "the copy has its soffit");
    let on_copy: Vec<i64> = m
        .sweeps(None)
        .unwrap()
        .into_iter()
        .filter(|&s| matches!(m.sweep(s).unwrap().host, SweepHost::Roof { roof, .. } if roof == n))
        .collect();
    assert_eq!(on_copy.len(), 2, "gutter and fascia on the copy");
    let copied = on_copy.iter().find(|&&s| m.sweep(s).unwrap().kind == SweepKind::Gutter).unwrap();
    assert!((m.sweep_quantities(*copied).unwrap().length - length).abs() < 1e-6);
    m.undo().unwrap();
    assert_eq!(count(&m, "SELECT count(*) FROM sweep"), 2);
    assert_eq!(count(&m, "SELECT count(*) FROM soffit"), 1);
}

#[test]
fn a_copied_slab_takes_its_edge_and_insulation() {
    let (mut m, l, t) = setup();
    let (slab, w) = wedged(&mut m, l, t);
    m.add_sweep(&sweep(SweepKind::SlabEdge, "slab_edge_200x450", SweepHost::Slab(slab))).unwrap();
    let volume = m.taper_quantities(w).unwrap().volume;

    let new = m.copy_elements(&[Target::Slab(slab)], &[(20.0, 0.0)]).unwrap();
    let Target::Slab(n) = new[0] else { panic!("{new:?}") };
    let c = m.tapers(l).unwrap().into_iter().find(|&k| m.taper(k).unwrap().0.slab == Some(n)).expect("insulation");
    let (spec, drains) = m.taper(c).unwrap();
    assert!(spec.ring.iter().all(|p| p.0 >= 20.0 - 1e-9), "{:?}", spec.ring);
    assert_eq!(drains.iter().map(|d| d.1).collect::<Vec<_>>(), vec![(21.0, 2.0)]);
    assert!((m.taper_quantities(c).unwrap().volume - volume).abs() < 1e-9);
    assert_eq!(count(&m, "SELECT count(*) FROM sweep"), 2);
    m.undo().unwrap();
    assert_eq!(m.tapers(l).unwrap(), vec![w]);
    assert_eq!(count(&m, "SELECT count(*) FROM sweep"), 1);
    assert_eq!(count(&m, "SELECT count(*) FROM roof_drain"), 1);
}

#[test]
fn insulation_and_drains_follow_a_moved_and_turned_slab() {
    let (mut m, l, t) = setup();
    let (slab, w) = wedged(&mut m, l, t);
    let before = m.taper(w).unwrap();
    let volume = m.taper_quantities(w).unwrap().volume;
    m.move_elements(&[Target::Slab(slab)], (10.0, 5.0)).unwrap();
    let (spec, drains) = m.taper(w).unwrap();
    assert_eq!(drains[0].1, (11.0, 7.0));
    assert!(spec.ring.contains(&(16.0, 9.0)), "{:?}", spec.ring);
    m.rotate_elements(&[Target::Slab(slab)], (10.0, 5.0), std::f64::consts::FRAC_PI_2, false).unwrap();
    let d = m.taper(w).unwrap().1[0].1;
    assert!((d.0 - 8.0).abs() < 1e-9 && (d.1 - 6.0).abs() < 1e-9, "{d:?}");
    assert!((m.taper_quantities(w).unwrap().volume - volume).abs() < 1e-9);
    m.undo().unwrap();
    m.undo().unwrap();
    assert_eq!(m.taper(w).unwrap(), before);
}

#[test]
fn insulation_follows_the_height_and_outline_of_its_slab() {
    let (mut m, l, t) = setup();
    let (slab, w) = wedged(&mut m, l, t);
    let low = |m: &Model| m.taper_mesh(w).unwrap().positions.iter().fold(f64::MAX, |z, p| z.min(p.z));
    assert!((low(&m) - 3.0).abs() < 1e-9);
    m.apply_edits(&[Edit::Slab { id: slab, level: l, slab_type: t, offset: 4.5 }]).unwrap();
    assert!((low(&m) - 4.5).abs() < 1e-9, "{}", low(&m));
    m.set_slab_boundary(slab, &[(0.0, 0.0), (8.0, 0.0), (8.0, 4.0), (0.0, 4.0)], &[]).unwrap();
    assert!((m.taper_quantities(w).unwrap().area - 32.0).abs() < 1e-6);
    // a drain left outside a smaller outline is kept, not counted
    m.set_slab_boundary(slab, &[(3.0, 0.0), (8.0, 0.0), (8.0, 4.0), (3.0, 4.0)], &[]).unwrap();
    assert!((m.taper_quantities(w).unwrap().area - 20.0).abs() < 1e-6);
    assert_eq!(m.taper(w).unwrap().1.len(), 1);
    m.undo().unwrap();
    m.undo().unwrap();
    assert!((m.taper_quantities(w).unwrap().area - 24.0).abs() < 1e-6);
    m.undo().unwrap();
    assert!((low(&m) - 3.0).abs() < 1e-9);
}

#[test]
fn insulation_stops_at_openings_cut_into_the_slab() {
    let (mut m, l, t) = setup();
    let (slab, w) = wedged(&mut m, l, t);
    let square = |x: f64, y: f64| {
        let p = [(x, y), (x + 1.0, y), (x + 1.0, y + 1.0), (x, y + 1.0)].map(|p| v2(p.0, p.1));
        Sketch { curves: (0..4).map(|i| SketchCurve::Line { a: p[i], b: p[(i + 1) % 4] }).collect() }
    };
    m.add_host_opening(OpeningHost::Slab(slab), &square(3.0, 1.0), false).unwrap();
    assert!((m.taper_quantities(w).unwrap().area - 23.0).abs() < 1e-6);
    // over the drain: the drain stays stored and the insulation still builds
    m.add_host_opening(OpeningHost::Slab(slab), &square(0.5, 1.5), false).unwrap();
    assert!((m.taper_quantities(w).unwrap().area - 22.0).abs() < 1e-6);
    assert_eq!(m.taper(w).unwrap().1.len(), 1);
}

#[test]
fn a_split_slab_gives_no_insulation_where_there_was_none() {
    let (mut m, l, t) = setup();
    let (slab, w) = wedged(&mut m, l, t);
    let mut part = m.taper(w).unwrap().0;
    m.delete_taper(w).unwrap();
    part.ring = vec![(3.0, 0.0), (6.0, 0.0), (6.0, 4.0), (3.0, 4.0)];
    let k = m.add_taper(&part).unwrap();
    m.split_slab(slab, (2.0, -1.0), (2.0, 5.0)).unwrap();
    assert_eq!(m.tapers(l).unwrap(), vec![k]);
    assert!((m.taper_quantities(k).unwrap().area - 12.0).abs() < 1e-6);
}

#[test]
fn both_parts_of_a_split_slab_keep_their_own_insulation() {
    let (mut m, l, t) = setup();
    let (slab, _) = wedged(&mut m, l, t);
    let n = m.split_slab(slab, (2.0, -1.0), (2.0, 5.0)).unwrap();
    let mut areas: Vec<f64> = m.tapers(l).unwrap().into_iter().map(|k| m.taper_quantities(k).unwrap().area).collect();
    areas.sort_by(f64::total_cmp);
    assert_eq!(areas.len(), 2, "part {n} has its insulation");
    assert!((areas[0] - 8.0).abs() < 1e-6 && (areas[1] - 16.0).abs() < 1e-6, "{areas:?}");
}
