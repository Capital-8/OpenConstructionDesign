// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The rooms of a level are read in a number of statements that does not grow with them, and are
//! what every room says alone.

use super::levels::load_rooms;
use ddc_geom::v2;
use ddc_model::{sql_count, LayerSpec, Model, RoomSpec, WallSpec};

/// `n` closed boxes with a room in each and one room in the open.
fn level(n: usize) -> (Model, i64) {
    let mut m = Model::open(":memory:").unwrap();
    let level = m.add_level("L", 0.0).unwrap();
    let layer = [LayerSpec { material: "concrete".into(), thickness: 0.2 }];
    let wall_type = m.add_wall_type("w", &layer).unwrap();
    let mut walls = vec![];
    for i in 0..n {
        let x = i as f64 * 6.0;
        let c = [(x, 0.0), (x + 4.0, 0.0), (x + 4.0, 3.0), (x, 3.0)];
        walls.extend((0..4).map(|k| WallSpec {
            a: c[k],
            b: c[(k + 1) % 4],
            level,
            base_offset: 0.0,
            height: 3.0,
            wall_type,
            offset0: None,
        }));
    }
    m.add_walls(&walls).unwrap();
    for i in 0..=n {
        let x = i as f64 * 6.0 + 2.0;
        let y = if i == n { 100.0 } else { 1.5 };
        m.add_room(&RoomSpec { level, name: format!("R{i}"), number: i.to_string(), point: (x, y), height: 3.0 })
            .unwrap();
    }
    (m, level)
}

#[test]
fn rooms_of_a_level_are_those_of_every_room_alone() {
    let (m, lv) = level(5);
    let got = load_rooms(&m, lv);
    let ids: Vec<i64> = m
        .sql()
        .prepare("SELECT id FROM room ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let alone: Vec<_> = ids.iter().filter_map(|&id| Some((id, m.room_quantities(id).unwrap()?))).collect();
    assert!(alone.len() >= 5);
    assert_eq!(got.len(), alone.len());
    for (r, (id, q)) in got.iter().zip(alone) {
        assert_eq!(r.id, id);
        let rings: Vec<Vec<_>> = q.rings.iter().map(|r| r.iter().map(|&(x, y)| v2(x, y)).collect()).collect();
        assert_eq!(r.rings, rings);
    }
}

#[test]
fn rooms_take_the_same_statements_on_a_large_level() {
    let took = |n: usize| {
        let (mut m, lv) = level(n);
        m.count_sql().unwrap();
        sql_count::take();
        assert!(load_rooms(&m, lv).len() >= n);
        sql_count::take().statements
    };
    let (small, large) = (took(3), took(30));
    assert!(small > 0);
    assert_eq!(small, large, "statements for 3 and for 30 rooms");
}
