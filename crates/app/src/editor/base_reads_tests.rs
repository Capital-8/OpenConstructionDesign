// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The wall bottoms of a level are read in a number of statements that does not grow with its
//! flat walls, and are what every wall says alone.

use ddc_geom::sketch::ElevationProfile;
use ddc_model::{sql_count, LayerSpec, Model, SlabSpec, WallSide, WallSpec};

/// Walls on a slab and with a raised bottom, `n` flat ones and one on an arc.
fn level(n: usize) -> (Model, Vec<i64>) {
    let mut m = Model::open(":memory:").unwrap();
    let level = m.add_level("L", 0.0).unwrap();
    let layer = [LayerSpec { material: "concrete".into(), thickness: 0.2 }];
    let wall_type = m.add_wall_type("w", &layer).unwrap();
    let slab_type = m.add_slab_type("s", &layer).unwrap();
    let spec = |i: usize| {
        let y = i as f64;
        WallSpec { a: (0.0, y), b: (4.0, y), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None }
    };
    let mut ids = m.add_walls(&(0..n + 2).map(spec).collect::<Vec<_>>()).unwrap();
    ids.extend(m.add_arc_walls(&[spec(n + 4)], &[0.3]).unwrap());
    let outer = vec![(-1.0, -1.0), (5.0, -1.0), (5.0, 0.5), (-1.0, 0.5)];
    let slab = m.add_slab(&SlabSpec { level, slab_type, offset: 0.3, outer, holes: vec![] }).unwrap();
    m.attach_wall_to_slab(ids[0], WallSide::Base, slab).unwrap();
    let raised = vec![(0.0, 0.0), (2.0, 0.5), (4.0, 0.0), (4.0, 3.0), (0.0, 3.0)];
    m.set_wall_profile(ids[1], Some(&ElevationProfile { outer: raised, holes: vec![] })).unwrap();
    (m, ids)
}

#[test]
fn wall_bottoms_of_a_level_are_those_of_every_wall_alone() {
    for n in [3, 60] {
        let (m, mut ids) = level(n);
        ids.push(9_999_999); // no such wall
        let alone: Vec<_> = ids.iter().map(|&w| m.wall_base_profile(w).unwrap()).collect();
        assert_eq!(alone.iter().flatten().count(), 2, "one wall on a slab, one with a profile");
        assert_eq!(m.wall_base_profiles(&ids).unwrap(), alone, "{n} flat walls");
    }
}

#[test]
fn wall_bottoms_take_the_same_statements_on_a_large_level() {
    let took = |n: usize| {
        let (mut m, ids) = level(n);
        m.count_sql().unwrap();
        sql_count::take();
        m.wall_base_profiles(&ids).unwrap();
        sql_count::take().statements
    };
    let (small, large) = (took(20), took(120));
    assert!(small > 0);
    assert_eq!(small, large, "statements for 20 and for 120 flat walls");
}
