// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The piece of wall a room lacks to be enclosed.
use ddc_model::{room_gaps, LayerSpec, Model, WallSpec};

type P = (f64, f64);

fn walls(runs: &[(P, P)]) -> (Model, i64) {
    let mut m = Model::open(":memory:").unwrap();
    let l = m.add_level("L0", 0.0).unwrap();
    let t = m.add_wall_type("W200", &[LayerSpec { material: "Concrete".into(), thickness: 0.2 }]).unwrap();
    for &(a, b) in runs {
        m.add_wall(&WallSpec { a, b, level: l, base_offset: 0.0, height: 3.0, wall_type: t, offset0: None }).unwrap();
    }
    (m, l)
}

#[test]
fn a_door_wide_gap_is_found_where_it_is() {
    let (m, l) = walls(&[
        ((0.0, 0.0), (6.0, 0.0)),
        ((6.0, 0.0), (6.0, 4.0)),
        ((6.0, 4.0), (0.0, 4.0)),
        ((0.0, 4.0), (0.0, 2.5)),
        ((0.0, 1.5), (0.0, 0.0)),
    ]);
    let found = room_gaps(m.sql(), l, &[(3.0, 2.0), (20.0, 2.0)]).unwrap();
    let (a, b) = found[0].expect("the gap");
    assert!(a.0.abs() < 0.11 && b.0.abs() < 0.11, "{a:?} {b:?}");
    assert!(((a.1 - b.1).abs() - 1.0).abs() < 1e-6, "{a:?} {b:?}");
    assert_eq!(found[1], None, "a point outside the walls has no one gap");
}

#[test]
fn an_enclosed_room_has_no_gap() {
    let (m, l) = walls(&[
        ((0.0, 0.0), (6.0, 0.0)),
        ((6.0, 0.0), (6.0, 4.0)),
        ((6.0, 4.0), (0.0, 4.0)),
        ((0.0, 4.0), (0.0, 0.0)),
    ]);
    assert_eq!(room_gaps(m.sql(), l, &[(3.0, 2.0)]).unwrap(), vec![None]);
}

#[test]
fn small_distances_elsewhere_do_not_use_up_the_search() {
    let mut runs = vec![
        ((0.0, 0.0), (6.0, 0.0)),
        ((6.0, 0.0), (6.0, 4.0)),
        ((6.0, 4.0), (0.0, 4.0)),
        ((0.0, 4.0), (0.0, 2.5)),
        ((0.0, 1.5), (0.0, 0.0)),
    ];
    // 300 pairs of walls 10 cm apart, far from the room
    for k in 0..300 {
        let (x, y) = (100.0 + (k % 20) as f64 * 4.0, (k / 20) as f64 * 3.0);
        runs.push(((x, y), (x + 2.0, y)));
        runs.push(((x, y + 0.3), (x + 2.0, y + 0.3)));
    }
    let (m, l) = walls(&runs);
    let start = std::time::Instant::now();
    let found = room_gaps(m.sql(), l, &[(3.0, 2.0)]).unwrap();
    println!("room_gaps over {} walls: {:?}", runs.len(), start.elapsed());
    let (a, b) = found[0].expect("the gap");
    assert!(((a.1 - b.1).abs() - 1.0).abs() < 1e-6, "{a:?} {b:?}");
}
