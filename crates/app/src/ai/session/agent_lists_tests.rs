// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! What `elem_set` answers, and the lists of the project on `project:0`.
use super::doc_edit_tests::set_undo;
use super::*;
use crate::geom_props::tests::fixture;
use serde_json::{json, Value as J};

#[test]
fn elem_set_names_the_value_before_and_after_with_its_unit() {
    let fx = fixture();
    let col = fx.ids["col"];
    let mut r = PureRun::of_editor(&fx.ed, "set_answer");
    let o = r.call("elem_set", &json!({"title": "t", "ref": format!("col:{col}"), "name": "base_offset", "value": "0.25"}));
    assert!(!o.is_error, "{}", o.text);
    let v: J = serde_json::from_str(&o.text).unwrap();
    assert_eq!((v["set"]["name"].as_str(), v["set"]["unit"].as_str()), (Some("base_offset"), Some("m")), "{v}");
    assert_eq!(v["set"]["now"], "0.25", "{v}");
    assert!(v["set"]["was"].is_string() && v["set"]["was"] != v["set"]["now"], "{v}");
}

#[test]
fn a_text_style_is_added_on_the_project_in_one_undo_step() {
    let mut fx = fixture();
    let two = r#"[{"name": "Agent small", "height_mm": 1.8}, {"name": "Agent frame", "frame": true}]"#;
    let names = |m: &ddc_model::Model| m.text_styles().unwrap().into_iter().map(|s| (s.name, s.height_mm, s.frame)).collect::<Vec<_>>();
    let after = set_undo(&mut fx.ed, "project:0", "text_styles", two, names).1;
    assert!(after.contains(&("Agent small".into(), 1.8, false)) && after.contains(&("Agent frame".into(), 2.5, true)), "{after:?}");

    let mut r = PureRun::of_editor(&fx.ed, "lists");
    let o = r.call("elem_describe", &json!({"ref": "project:0"}));
    assert!(!o.is_error && o.text.contains("text_styles") && o.text.contains("height_mm"), "{}", o.text);
    // a misspelt key and a bad row are refused with the row named, and nothing of the list stays
    for bad in [r#"[{"name": "A1"}, {"name": "A2", "hight_mm": 3}]"#, r#"[{"name": "A1"}, {"height_mm": 3}]"#, r#"{"name": "A1"}"#] {
        let o = r.call("elem_set", &json!({"title": "t", "ref": "project:0", "name": "text_styles", "value": bad}));
        assert!(o.is_error, "{bad}: {}", o.text);
        assert_eq!(names(&r.core.ed.model), names(&fx.ed.model), "{bad}");
    }
}

#[test]
fn a_door_moved_to_another_wall_names_the_dimension_it_leaves_behind() {
    use ddc_model::{DimKind, DimRef, DimSpec, LayerSpec, OpeningSpec, WallSpec};
    let mut fx = fixture();
    let level = fx.ed.level;
    let m = &mut fx.ed.model;
    let wall_type = m.add_wall_type("Agent W200", &[LayerSpec { material: "Brick".into(), thickness: 0.2 }]).unwrap();
    let wall = |y| WallSpec { a: (0.0, y), b: (8.0, y), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None };
    let walls = m.add_walls_bound(&[wall(120.0), wall(130.0)], &[0.2, 0.0]).unwrap();
    let hole = OpeningSpec { along: 3.0, width: 1.0, sill: 0.0, height: 2.1, kind: "door".into() };
    let door = m.add_opening(walls[0], &hole).unwrap();
    let refs = vec![
        DimRef::WallEnd { wall: walls[0], face: 0, end: 0 },
        DimRef::OpeningEdge { opening: door, edge: 0, face: 0 },
    ];
    let dim = DimSpec { level, kind: DimKind::ArcLength, refs, dir: (0.0, 0.0), side: 1.0, offset: 0.5, tier: -1, auto: false };
    let d = m.add_dims(&[dim]).unwrap()[0];
    fx.ed.reload().unwrap();
    let mut r = PureRun::of_editor(&fx.ed, "host");
    let mut set = |name: &str, value: String| -> J {
        let o = r.call("elem_set", &json!({"title": "t", "ref": format!("opening:{door}"), "name": name, "value": value}));
        assert!(!o.is_error, "{}", o.text);
        serde_json::from_str(&o.text).unwrap()
    };
    // a change that detaches nothing does not speak of dimensions
    assert!(set("mark", "D91".into())["detached_dimensions"].is_null());
    let v = set("wall", walls[1].to_string());
    assert_eq!(v["detached_dimensions"]["refs"], json!([format!("dim:{d}")]), "{v}");
    assert!(v["detached_dimensions"]["note"].as_str().unwrap().contains("undo"), "{v}");
}
