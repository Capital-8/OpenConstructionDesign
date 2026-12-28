// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The outlines of a level come from its join; none is made a second time, and they are those a
//! wall gets from the pieces of the join.

use super::{footprints_joined, wall_footprint};
use ddc_geom::layered::{Layer, Strip};
use ddc_geom::{v2, Tol, V2};

thread_local! {
    /// Outlines made wall by wall on this thread.
    pub(super) static MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn wall(a: V2, b: V2, layers: &[f64]) -> Strip {
    let layers = layers.iter().map(|&thickness| Layer { thickness, priority: 0 }).collect();
    Strip { a, b, layers, offset0: 0.0, base: 0.0, height: 3.0 }
}

/// Rooms with corners, T joints and a free end; `twice` adds a wall over another one.
fn level(twice: bool) -> Vec<Strip> {
    let three = [0.02, 0.15, 0.03];
    let mut out = vec![
        wall(v2(0.0, 0.0), v2(8.0, 0.0), &three),
        wall(v2(8.0, 0.0), v2(8.0, 5.0), &three),
        wall(v2(8.0, 5.0), v2(0.0, 5.0), &[0.2]),
        wall(v2(0.0, 5.0), v2(0.0, 0.0), &three),
        wall(v2(4.0, 0.0), v2(4.0, 5.0), &[0.1]),
        wall(v2(4.0, 2.0), v2(6.5, 2.0), &[0.1]),
    ];
    if twice {
        out.push(wall(v2(20.0, 0.0), v2(24.0, 0.0), &[0.2]));
        out.push(wall(v2(20.0, 0.0), v2(24.0, 0.0), &[0.2]));
    }
    out
}

#[test]
fn outlines_of_a_level_are_made_once_by_its_join() {
    for twice in [false, true] {
        let s = level(twice);
        let (bulges, prefs) = (vec![0.0; s.len()], vec![[None, None]; s.len()]);
        MADE.with(|c| c.set(0));
        let (rings, whole) = footprints_joined(&s, &bulges, &prefs, s.len());
        assert_eq!(MADE.with(|c| c.get()), 0, "outlines made again, twice: {twice}");
        assert_eq!(whole, !twice);
        let t = ddc_geom::join_tolerant::join_tolerant(&s, &prefs, Tol::default()).unwrap();
        assert_eq!(t.left_out.is_empty(), !twice);
        for (i, w) in s.iter().enumerate() {
            assert_eq!(rings[i], wall_footprint(w, Some(&t.joined), i), "wall {i}, twice: {twice}");
            assert!(!rings[i].is_empty(), "wall {i}");
        }
        assert_eq!(footprints_joined(&s, &bulges, &prefs, 2).0, rings[..2]);
    }
}
