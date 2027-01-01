// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Quantities of five shapes, each checked by hand.
use ddc_model::{FootingSpec, FootingStep, LayerSpec, MaterialRate, Model, OpeningSpec, SlabSpec, Swing, WallSpec};

use super::sheet::{compare, csv, group, name_openings, parse_price, price_key, price_text, read_prices, totals, Group, Prices};
use crate::elements_parquet::{collect, ElementRow, GeoMap};

fn base() -> (Model, i64, i64) {
    let mut m = Model::open(":memory:").unwrap();
    let lv = m.add_level("EG", 0.0).unwrap();
    let wt = m.add_wall_type("W200", &[LayerSpec { material: "Brick".into(), thickness: 0.2 }]).unwrap();
    (m, lv, wt)
}

fn wall(m: &mut Model, lv: i64, wt: i64, a: (f64, f64), b: (f64, f64)) -> i64 {
    m.add_wall(&WallSpec { a, b, level: lv, base_offset: 0.0, height: 3.0, wall_type: wt, offset0: None }).unwrap()
}

fn rows(m: &mut Model) -> Vec<ElementRow> {
    collect(m, &GeoMap::new()).unwrap().rows
}

fn sum(rows: &[ElementRow], kind: &str, unit: &str) -> f64 {
    group(rows, Group::Kind, &Prices::new()).iter().filter(|l| l.key == kind).map(|l| l.quantity(unit)).sum()
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} is not {b}");
}

#[test]
fn a_plain_wall() {
    let (mut m, lv, wt) = base();
    wall(&mut m, lv, wt, (0.0, 0.0), (8.0, 0.0));
    let r = rows(&mut m);
    near(sum(&r, "Wall", "m2"), 8.0 * 3.0);
    near(sum(&r, "Wall", "m3"), 8.0 * 3.0 * 0.2);
    near(sum(&r, "Wall", "m"), 8.0);
}

#[test]
fn a_wall_with_a_door_and_a_window_has_its_openings_deducted() {
    let (mut m, lv, wt) = base();
    let w = wall(&mut m, lv, wt, (0.0, 0.0), (8.0, 0.0));
    let door = OpeningSpec { along: 1.0, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() };
    let window = OpeningSpec { along: 4.0, width: 1.2, sill: 0.9, height: 1.4, kind: "window".into() };
    m.add_opening_typed(w, &door, Swing::default(), None).unwrap();
    m.add_opening_typed(w, &window, Swing::default(), None).unwrap();
    let r = rows(&mut m);
    let holes = 0.9 * 2.1 + 1.2 * 1.4;
    near(sum(&r, "Wall", "m2"), 24.0 - holes);
    near(sum(&r, "Wall", "m3"), (24.0 - holes) * 0.2);
    near(sum(&r, "Door", "pcs"), 1.0);
    near(sum(&r, "Window", "pcs"), 1.0);
}

#[test]
fn a_corner_is_not_counted_twice() {
    let (mut m, lv, wt) = base();
    wall(&mut m, lv, wt, (0.0, 0.0), (4.0, 0.0));
    wall(&mut m, lv, wt, (4.0, 0.0), (4.0, 3.0));
    let r = rows(&mut m);
    // centre lines 4 + 3, 3 m high, 0.2 thick
    near(sum(&r, "Wall", "m3"), 7.0 * 3.0 * 0.2);
}

#[test]
fn a_slab_with_a_hole() {
    let (mut m, lv, _) = base();
    let st = m.add_slab_type("S200", &[LayerSpec { material: "Concrete".into(), thickness: 0.2 }]).unwrap();
    m.add_slab(&SlabSpec {
        level: lv,
        slab_type: st,
        offset: 0.0,
        outer: vec![(0.0, 0.0), (4.0, 0.0), (4.0, 3.0), (0.0, 3.0)],
        holes: vec![vec![(1.0, 1.0), (2.0, 1.0), (2.0, 2.0), (1.0, 2.0)]],
    })
    .unwrap();
    let r = rows(&mut m);
    near(sum(&r, "Slab", "m2"), 11.0);
    near(sum(&r, "Slab", "m3"), 2.2);
}

#[test]
fn a_footing() {
    let (mut m, lv, _) = base();
    m.add_footing(&FootingSpec {
        level: lv,
        column: None,
        at: (2.0, 2.0),
        rotation: 0.0,
        round: false,
        steps: vec![FootingStep { w: 1.5, l: 1.5, h: 0.5 }],
        top_offset: 0.0,
        material: "Concrete".into(),
    })
    .unwrap();
    near(sum(&rows(&mut m), "Footing", "m3"), 1.125);
}

#[test]
fn money_follows_the_type_price_and_a_gap_is_said() {
    let (mut m, lv, wt) = base();
    let w = wall(&mut m, lv, wt, (0.0, 0.0), (8.0, 0.0));
    let door = OpeningSpec { along: 1.0, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() };
    m.add_opening_typed(w, &door, Swing::default(), None).unwrap();
    let r = rows(&mut m);
    let wall_key = group(&r, Group::Type, &Prices::new()).into_iter().find(|l| l.kind == "Wall").unwrap().key;
    let prices = Prices::from([(wall_key, MaterialRate { value: 10.0, unit: "m2".into() })]);
    let (cost, gaps) = totals(&group(&r, Group::Type, &prices));
    near(cost, (24.0 - 1.89) * 10.0);
    assert_eq!(gaps, 1, "the door has no price");
    for by in [Group::Kind, Group::Storey, Group::Trade] {
        near(totals(&group(&r, by, &prices)).0, cost);
    }
    m.set_type_prices(&prices).unwrap();
    assert_eq!(m.type_prices().unwrap(), prices);
    m.undo().unwrap();
    assert!(m.type_prices().unwrap().is_empty());
}

#[test]
fn a_longer_wall_shows_the_change_in_quantity_and_money() {
    let (mut m, lv, wt) = base();
    wall(&mut m, lv, wt, (0.0, 0.0), (8.0, 0.0));
    let old = rows(&mut m);
    wall(&mut m, lv, wt, (0.0, 5.0), (2.0, 5.0));
    let new = rows(&mut m);
    let key = group(&old, Group::Type, &Prices::new())[0].key.clone();
    let prices = Prices::from([(key, MaterialRate { value: 10.0, unit: "m2".into() })]);
    let d = compare(&old, &new, Group::Type, &prices);
    assert_eq!(d.len(), 1);
    near(d[0].before, 24.0);
    near(d[0].after, 30.0);
    near(d[0].cost_after - d[0].cost_before, 60.0);
    assert!(compare(&new, &new, Group::Type, &prices).is_empty());
}

#[test]
fn an_exported_table_loads_its_prices_again() {
    let (mut m, lv, wt) = base();
    wall(&mut m, lv, wt, (0.0, 0.0), (8.0, 0.0));
    let r = rows(&mut m);
    let key = group(&r, Group::Type, &Prices::new())[0].key.clone();
    let prices = Prices::from([(key, MaterialRate { value: 12.5, unit: "m2".into() })]);
    let dir = ddc_model::temp_dir().join(format!("ddc_qto_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let at = dir.join("q.csv");
    std::fs::write(&at, csv(&r, &prices)).unwrap();
    assert_eq!(read_prices(&at).unwrap(), prices);
    std::fs::write(&at, "key;unit;price\nwall/w200;m2;1.234,50\n").unwrap();
    assert_eq!(read_prices(&at).unwrap()["wall/w200"].value, 1234.5);
    std::fs::write(&at, "name;sum\nx;1\n").unwrap();
    assert!(read_prices(&at).is_err());
    assert_eq!(parse_price("-3"), None);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_price_with_thousands_marks_is_never_read_as_something_else() {
    for (text, value) in [
        ("1.234,50", 1234.5),
        ("1,234.50", 1234.5),
        ("1 234,50", 1234.5),
        ("1.234.567", 1_234_567.0),
        ("12,5", 12.5),
        ("0,125", 0.125),
        ("1234.567", 1234.567),
    ] {
        assert_eq!(parse_price(text), Some(value), "{text}");
    }
    for text in ["1.234", "1,234", "1.23,4", "12,34.5", "1e3", "-3", "abc"] {
        assert_eq!(parse_price(text), None, "{text}");
    }
    assert_eq!(parse_price(&price_text(1.234)), Some(1.234));
}

#[test]
fn types_that_differ_only_in_signs_or_component_keep_their_own_price() {
    let (mut m, lv, wt) = base();
    let w = wall(&mut m, lv, wt, (0.0, 0.0), (8.0, 0.0));
    let door = OpeningSpec { along: 1.0, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() };
    let (oid, _) = m.add_opening_typed(w, &door, Swing::default(), None).unwrap();
    let mut r = rows(&mut m);
    let at = r.iter().position(|r| r.element_type == "Door").unwrap();
    let key = r[at].key.clone();
    let bare = price_key(&r[at]);
    name_openings(&m, &mut r, &std::collections::HashMap::from([(key, oid)])).unwrap();
    assert_ne!(price_key(&r[at]), bare, "the component is part of the key: {}", r[at].name);
    let mut a = r.iter().find(|r| r.element_type == "Wall").unwrap().clone();
    let mut b = a.clone();
    a.name = "W 1/2".into();
    b.name = "W 1-2".into();
    assert_ne!(price_key(&a), price_key(&b));
    b.name = a.name.clone();
    b.material = Some("Stone".into());
    assert_ne!(price_key(&a), price_key(&b));
}

#[test]
fn a_csv_export_starts_with_the_byte_order_mark() {
    assert!(csv(&[], &Prices::new()).starts_with('\u{feff}'));
}
