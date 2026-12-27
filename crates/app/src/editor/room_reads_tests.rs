// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The rooms of a level are found in a number of statements that does not grow with its walls.

use ddc_model::{sql_count, LayerSpec, Model, WallSpec};

/// `n` by `n` rooms, every side of every room its own wall.
fn rooms(n: usize) -> (Model, i64) {
    let mut m = Model::open(":memory:").unwrap();
    let level = m.add_level("L", 0.0).unwrap();
    let wall_type = m.add_wall_type("w", &[LayerSpec { material: "concrete".into(), thickness: 0.2 }]).unwrap();
    let mut walls = vec![];
    for i in 0..=n {
        for j in 0..n {
            let (at, from, to) = (i as f64 * 3.0, j as f64 * 3.0, (j + 1) as f64 * 3.0);
            for (a, b) in [((from, at), (to, at)), ((at, from), (at, to))] {
                walls.push(WallSpec { a, b, level, base_offset: 0.0, height: 3.0, wall_type, offset0: None });
            }
        }
    }
    m.add_walls(&walls).unwrap();
    (m, level)
}

#[test]
fn rooms_of_a_level_take_the_same_statements_however_many() {
    let took = |n: usize| {
        let (mut m, level) = rooms(n);
        m.count_sql().unwrap();
        sql_count::take();
        assert_eq!(m.room_regions(level).unwrap().len(), n * n);
        sql_count::take().statements
    };
    let (small, large) = (took(3), took(9));
    assert!(small > 0);
    assert_eq!(small, large, "statements for 9 and for 81 rooms");
}
