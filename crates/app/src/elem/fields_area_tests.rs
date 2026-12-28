// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors

use super::super::api;
use super::area::{sums, LEVEL};
use super::*;
use crate::geom_props::tests::fixture;
use ddc_model::TypeScope;

fn get(m: &Model, table: &str, id: i64, name: &str) -> String {
    (find(m, table, id, name).unwrap_or_else(|| panic!("{table}.{name}")).get)(m, id).unwrap()
}

fn set(m: &mut Model, table: &str, id: i64, name: &str, v: &str) -> Result<(), Error> {
    api::set(m, table, id, name, v, &TypeScope::Auto)
}

#[test]
fn a_ceiling_grid_is_laid_changed_in_parts_and_removed_one_undo_step_each() {
    let mut fx = fixture();
    let (id, m) = (fx.ids["ceiling"], &mut fx.ed.model);
    assert_eq!(get(m, "ceiling", id, "grid"), "none");
    // 6 x 6 m, tiles of 1 m from the middle: 36 whole
    set(m, "ceiling", id, "grid", r#"{"module": [1, 1]}"#).unwrap();
    let t = m.ceiling_tiles(id).unwrap().unwrap();
    assert_eq!((t.full, t.cut), (36, 0));
    // a joint crossing half a tile off: 5 x 5 whole, 24 cut at the edge with 36 - 25 = 11 m2
    set(m, "ceiling", id, "grid", r#"{"start": [20.5, 10.5]}"#).unwrap();
    let t = m.ceiling_tiles(id).unwrap().unwrap();
    assert_eq!((t.full, t.cut), (25, 24));
    assert!((t.cut_area - 11.0).abs() < 1e-6, "{}", t.cut_area);
    assert_eq!(m.ceiling_grid(id).unwrap().unwrap().module, (1.0, 1.0), "what is not named stays");
    let (text, top) = (get(m, "ceiling", id, "grid"), m.op_top().unwrap());
    set(m, "ceiling", id, "grid", &text).unwrap();
    assert_eq!(m.op_top().unwrap(), top, "its own text changes nothing");
    set(m, "ceiling", id, "grid", r#"{"angle": 45, "start": "corner"}"#).unwrap();
    assert_eq!(m.ceiling_grid(id).unwrap().unwrap().angle, 45.0);
    m.undo().unwrap();
    assert_eq!(get(m, "ceiling", id, "grid"), text);
    set(m, "ceiling", id, "grid", "none").unwrap();
    assert!(m.ceiling_grid(id).unwrap().is_none());
    m.undo().unwrap();
    assert_eq!(get(m, "ceiling", id, "grid"), text);
    for wrong in ["6", r#"{"modul": [1, 1]}"#, r#"{"module": [0, 1]}"#, r#"{"start": "left"}"#] {
        assert!(set(m, "ceiling", id, "grid", wrong).is_err(), "{wrong}");
    }
    assert_eq!(get(m, "ceiling", id, "grid"), text);
}

#[test]
fn area_schemes_of_a_storey_are_made_changed_and_shown_one_undo_step_each() {
    let mut fx = fixture();
    let (lv, m) = (fx.ed.level, &mut fx.ed.model);
    assert_eq!(get(m, "level", lv, "area_schemes"), "[]");
    // 5 x 4 less a 1 x 1 column = 19 m2 whole, 5 x 2 = 10 m2 at a quarter
    let new = r#"[{"scheme": "Rent", "areas": [
        {"name": "Shop", "rings": [[[0,0],[5,0],[5,4],[0,4]], [[1,1],[2,1],[2,2],[1,2]]]},
        {"name": "Balcony", "share": 25, "rings": [[[0,4],[5,4],[5,6],[0,6]]]}]}]"#;
    set(m, "level", lv, "area_schemes", new).unwrap();
    let near = |m: &Model, drawn: f64, counted: f64| {
        let s = &sums(m, lv).unwrap()[0];
        assert!((s.2 - drawn).abs() < 1e-9 && (s.3 - counted).abs() < 1e-9, "{s:?}");
    };
    near(m, 29.0, 21.5);
    m.undo().unwrap();
    assert_eq!(get(m, "level", lv, "area_schemes"), "[]", "the scheme and its areas are one step");
    set(m, "level", lv, "area_schemes", new).unwrap();
    let (text, top) = (get(m, "level", lv, "area_schemes"), m.op_top().unwrap());
    set(m, "level", lv, "area_schemes", &text).unwrap();
    assert_eq!(m.op_top().unwrap(), top, "its own text changes nothing");
    // one area by its id: the other stays
    set(m, "level", lv, "area_schemes", r#"[{"scheme": "rent", "areas": [{"id": 2, "share": 50}]}]"#).unwrap();
    near(m, 29.0, 24.0);
    // 5 x 3 = 15 m2 at half
    let wider = r#"[{"scheme": "Rent", "areas": [{"id": 2, "rings": [[[0,4],[5,4],[5,7],[0,7]]]}]}]"#;
    set(m, "level", lv, "area_schemes", wider).unwrap();
    near(m, 34.0, 26.5);
    let kept = get(m, "level", lv, "area_schemes");
    for wrong in [
        r#"[{"scheme": "Rent", "areas": [{"id": 9, "share": 50}]}]"#,
        r#"[{"scheme": "Rent", "areas": [{"id": 2, "area": 50}]}]"#,
        r#"[{"scheme": "Rent", "areas": [{"id": 2, "rings": [[[0,3],[5,3],[5,7],[0,7]]]}]}]"#,
        r#"[{"scheme": "New", "areas": [{"name": "No outline"}]}]"#,
        r#"[{"scheme": "Lost", "delete": true}]"#,
    ] {
        assert!(set(m, "level", lv, "area_schemes", wrong).is_err(), "{wrong}");
        assert_eq!(get(m, "level", lv, "area_schemes"), kept, "a refusal leaves nothing behind: {wrong}");
    }
    set(m, "level", lv, "area_plan", "scheme:Rent").unwrap();
    set(m, "level", lv, "area_schemes", r#"[{"scheme": "Rent", "rename": "Lease", "areas": [{"id": 1, "delete": true}]}]"#).unwrap();
    assert_eq!(get(m, "level", lv, "area_plan"), "scheme:Lease");
    near(m, 15.0, 7.5);
    set(m, "level", lv, "area_plan", "din277").unwrap();
    assert!(m.is_area_plan(lv).unwrap());
    set(m, "level", lv, "area_plan", "none").unwrap();
    assert!(set(m, "level", lv, "area_plan", "scheme:Rent").unwrap_err().to_string().contains("Lease"));
    set(m, "level", lv, "area_schemes", r#"[{"scheme": "Lease", "delete": true}]"#).unwrap();
    assert!(m.area_schemes().unwrap().is_empty());
    assert_eq!(LEVEL.len(), 2);
}
