// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Named values drive levels, grids and openings.

use crate::{Drives, GridSpec, LayerSpec, Model, NamedKind, NamedSpec, OpeningSpec, WallSpec};

fn length(name: &str, value: f64, drives: &[Drives]) -> NamedSpec {
    NamedSpec {
        name: name.into(),
        kind: NamedKind::Length,
        value,
        formula: None,
        drives: drives.to_vec(),
    }
}

fn model() -> (Model, [i64; 3], i64) {
    let mut m = Model::open(":memory:").unwrap();
    let levels = [
        m.add_level("L1", 0.0).unwrap(),
        m.add_level("L2", 3.0).unwrap(),
        m.add_level("L3", 7.0).unwrap(),
    ];
    let t = m
        .add_wall_type("w", &[LayerSpec { material: "brick".into(), thickness: 0.2 }])
        .unwrap();
    let wall = m
        .add_wall(&WallSpec {
            a: (0.0, 0.0),
            b: (6.0, 0.0),
            level: levels[0],
            base_offset: 0.0,
            height: 3.0,
            wall_type: t,
            offset0: None,
        })
        .unwrap();
    let window = m
        .add_opening(wall, &OpeningSpec { along: 2.0, width: 1.0, sill: 0.9, height: 1.2, kind: "window".into() })
        .unwrap();
    (m, levels, window)
}

fn heights(m: &Model) -> Vec<f64> {
    let mut z: Vec<f64> = m.level_list().unwrap().iter().map(|l| l.2).collect();
    z.sort_by(f64::total_cmp);
    z
}

#[test]
fn a_storey_height_moves_the_levels_above_and_undoes_in_one_step() {
    let (mut m, [l1, ..], _) = model();
    let id = m.set_named_value(None, &length("Storey", 3.0, &[Drives::Storey { level: l1 }])).unwrap();
    assert_eq!(heights(&m), [0.0, 3.0, 7.0]);
    let taller = length("Storey", 3.5, &[Drives::Storey { level: l1 }]);
    let shown = m.preview_named_value(Some(id), &taller).unwrap();
    assert_eq!(shown, [(Drives::Storey { level: l1 }, 3.0, 3.5)]);
    assert_eq!(heights(&m), [0.0, 3.0, 7.0], "a preview writes nothing");
    m.set_named_value(Some(id), &taller).unwrap();
    assert_eq!(heights(&m), [0.0, 3.5, 7.5]);
    m.undo().unwrap();
    assert_eq!(heights(&m), [0.0, 3.0, 7.0]);
    assert_eq!(m.named_values().unwrap()[0].value, 3.0);
}

#[test]
fn a_formula_follows_and_drives_the_window_about_its_middle() {
    let (mut m, _, window) = model();
    let base = m.set_named_value(None, &length("Module", 0.6, &[])).unwrap();
    let mut w = length("Window width", 0.0, &[Drives::Width { opening: window }]);
    w.formula = Some("Module * 2".into());
    m.set_named_value(None, &w).unwrap();
    assert_eq!(m.driven_size(Drives::Width { opening: window }).unwrap(), Some(1.2));
    m.set_named_value(Some(base), &length("Module", 0.7, &[])).unwrap();
    let along: f64 = m
        .sql()
        .query_row("SELECT along FROM opening WHERE id=?1", [window], |r| r.get(0))
        .unwrap();
    assert!((m.driven_size(Drives::Width { opening: window }).unwrap().unwrap() - 1.4).abs() < 1e-9);
    assert!((along + 0.7 - 2.5).abs() < 1e-6, "the middle stays at 2.5, starts at {along}");
    assert_eq!(m.named_value_users(base).unwrap(), ["Window width"]);
    assert!(m.delete_named_value(base).is_err());
}

#[test]
fn a_refused_size_changes_nothing() {
    let (mut m, _, window) = model();
    let d = [Drives::Width { opening: window }];
    let id = m.set_named_value(None, &length("W", 1.0, &d)).unwrap();
    assert!(m.set_named_value(Some(id), &length("W", 20.0, &d)).is_err());
    assert_eq!(m.named_values().unwrap()[0].value, 1.0);
    assert_eq!(m.driven_size(d[0]).unwrap(), Some(1.0));
    let mut circle = length("W", 1.0, &d);
    circle.formula = Some("W + 1m".into());
    assert!(m.set_named_value(Some(id), &circle).is_err());
    assert!(m.set_named_value(None, &length("Other", 2.0, &d)).is_err(), "driven twice");
}

#[test]
fn a_grid_spacing_takes_the_grids_beyond_with_it() {
    let (mut m, ..) = model();
    let mut add = |n: &str, x: f64| {
        m.add_grid_row(n, (x, 0.0), (x, 10.0), (0.0, 0.0), 1).unwrap()[0]
    };
    let (a, b, c) = (add("A", 0.0), add("B", 6.0), add("C", 10.0));
    let x = |m: &Model, id: i64| {
        let g: GridSpec = m.grid(id).unwrap().spec;
        g.a.0
    };
    m.set_named_value(None, &length("Bay", 7.2, &[Drives::Spacing { from: a, to: b }])).unwrap();
    assert!((x(&m, a)).abs() < 1e-9);
    assert!((x(&m, b) - 7.2).abs() < 1e-9);
    assert!((x(&m, c) - 11.2).abs() < 1e-9);
    assert_eq!(m.grid(b).unwrap().name, "B");
}

#[test]
fn a_new_element_with_the_number_of_a_deleted_one_is_not_driven() {
    let (mut m, _, window) = model();
    let d = [Drives::Width { opening: window }];
    let id = m.set_named_value(None, &length("W", 1.0, &d)).unwrap();
    let wall: i64 = m.sql().query_row("SELECT wall FROM opening WHERE id=?1", [window], |r| r.get(0)).unwrap();
    m.delete_opening(window).unwrap();
    assert!(m.named_values().unwrap()[0].spec.drives.is_empty());
    let door = OpeningSpec { along: 2.0, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() };
    let next = m.add_opening(wall, &door).unwrap();
    assert_eq!(next, window, "the number is used again");
    let now = m.named_values().unwrap()[0].spec.drives.clone();
    m.set_named_value(Some(id), &length("W", 1.4, &now)).unwrap();
    assert_eq!(m.driven_size(Drives::Width { opening: next }).unwrap(), Some(0.9));
}

#[test]
fn an_entry_of_a_newer_build_keeps_its_number() {
    let (mut m, ..) = model();
    m.sql().execute("INSERT INTO meta(key,value) VALUES ('named_value:1','{\"later\":1}')", []).unwrap();
    assert_eq!(m.set_named_value(None, &length("A", 1.0, &[])).unwrap(), 2);
}

#[test]
fn the_plan_shows_where_a_new_size_will_lie_before_it_is_written() {
    let (mut m, _, window) = model();
    let a = m.add_grid_row("A", (0.0, 0.0), (0.0, 10.0), (0.0, 0.0), 1).unwrap()[0];
    let b = m.add_grid_row("B", (6.0, 0.0), (6.0, 10.0), (0.0, 0.0), 1).unwrap()[0];
    let level = m.level_list().unwrap()[0].0;
    let ghosts = m
        .named_ghosts(&[(Drives::Spacing { from: a, to: b }, 6.0, 7.0), (Drives::Width { opening: window }, 1.0, 2.0)], level)
        .unwrap();
    assert_eq!(ghosts.len(), 2);
    assert!((ghosts[0][0].0 - 7.0).abs() < 1e-9);
    assert!((ghosts[1][0].0 - 1.5).abs() < 1e-9 && (ghosts[1][1].0 - 3.5).abs() < 1e-9);
    assert_eq!(m.driven_size(Drives::Width { opening: window }).unwrap(), Some(1.0));
    assert!((m.grid(b).unwrap().spec.a.0 - 6.0).abs() < 1e-9);
}

#[test]
fn levels_above_a_driven_storey_are_shown_where_they_will_be() {
    let (m, levels, _) = model();
    let shown = m.named_levels(&[(Drives::Storey { level: levels[0] }, 3.0, 3.5)]).unwrap();
    assert_eq!(shown, [3.5, 7.5]);
    assert!(m.named_levels(&[(Drives::Storey { level: levels[0] }, 3.0, 3.0)]).unwrap().is_empty());
}
