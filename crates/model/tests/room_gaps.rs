// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The piece of wall a room lacks to be enclosed.
use ddc_model::{room_gaps, GapSearch, LayerSpec, Model, WallSpec};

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
    GapSearch::new(m.sql(), l, &[(3.0, 2.0)]).unwrap();
    println!("GapSearch::new over {} walls: {:?}", runs.len(), start.elapsed());
    let start = std::time::Instant::now();
    let found = room_gaps(m.sql(), l, &[(3.0, 2.0)]).unwrap();
    println!("room_gaps over {} walls: {:?}", runs.len(), start.elapsed());
    let (a, b) = found[0].expect("the gap");
    assert!(((a.1 - b.1).abs() - 1.0).abs() < 1e-6, "{a:?} {b:?}");
}

/// The dear case: no single piece closes the room, so every try is made.
#[test]
fn rooms_nothing_closes_are_searched_in_short_steps() {
    let mut runs = vec![];
    let mut points = vec![];
    for k in 0..6 {
        let x = k as f64 * 60.0;
        // two gaps, one on the left and one at the top
        runs.extend([((x, 0.0), (x + 6.0, 0.0)), ((x + 6.0, 0.0), (x + 6.0, 4.0))]);
        runs.extend([((x + 6.0, 4.0), (x + 3.5, 4.0)), ((x + 2.5, 4.0), (x, 4.0))]);
        runs.extend([((x, 4.0), (x, 2.5)), ((x, 1.5), (x, 0.0))]);
        // short walls around
        for i in 0..64 {
            let (sx, sy) = (x - 4.0 + (i % 8) as f64 * 1.7, 5.0 + (i / 8) as f64 * 0.6);
            runs.push(((sx, sy), (sx + 1.0, sy)));
        }
        points.push((x + 3.0, 2.0));
    }
    let (m, l) = walls(&runs);
    let mut search = GapSearch::new(m.sql(), l, &points).unwrap();
    let (mut steps, mut longest) = (0, std::time::Duration::ZERO);
    loop {
        let start = std::time::Instant::now();
        let done = search.step(20);
        longest = longest.max(start.elapsed());
        steps += 1;
        assert!(steps < 20_000, "the search ends");
        if done {
            break;
        }
    }
    println!("worst case: {steps} steps of 20 tries, longest {longest:?}");
    assert!(steps > 6, "the work is spread over steps");
    assert!(search.found().iter().all(Option::is_none), "{:?}", search.found());
}
