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
fn a_reveal_the_wall_cannot_build_says_why_in_the_answer() {
    let mut fx = fixture();
    let m = &mut fx.ed.model;
    let level = m.add_level("Agent R", 80.0).unwrap();
    let layer = |t: f64| ddc_model::LayerSpec { material: "Brick".into(), thickness: t };
    let wall_type = m.add_wall_type("Agent clad", &[layer(0.1), layer(0.2)]).unwrap();
    let mut wall = |a, b| {
        m.add_wall(&ddc_model::WallSpec { a, b, level, base_offset: 0.0, height: 3.0, wall_type, offset0: None }).unwrap()
    };
    let w = wall((0.0, 0.0), (8.0, 0.0));
    wall((0.0, 0.0), (0.0, 5.0));
    let hole = |along: f64| ddc_model::OpeningSpec { along, width: 1.0, sill: 0.9, height: 1.5, kind: "window".into() };
    let (near, far) = (m.add_opening(w, &hole(0.17)).unwrap(), m.add_opening(w, &hole(4.0)).unwrap());
    let mut r = PureRun::of_editor(&fx.ed, "reveal");
    let mut set = |id: i64, v: &str| r.call("elem_set", &json!({"title": "t", "ref": format!("opening:{id}"), "name": "reveal", "value": v}));
    let o = set(far, "outer 0.1 0.03 0.03 0.03 0.03");
    assert!(!o.is_error && !o.text.contains("reveal_not_built"), "{}", o.text);
    let o = set(near, "outer 0.1 0.03 0.03 0.03 0.03");
    assert!(!o.is_error && o.text.contains("reveal_not_built"), "{}", o.text);
    // a text that is no reveal gets an example with the unit
    let o = set(far, "outer 0.1");
    assert!(o.is_error && o.text.contains("in m, as"), "{}", o.text);
    let o = r.call("elem_describe", &json!({"ref": format!("opening:{near}")}));
    assert!(o.text.contains("reveal_not_built"), "{}", o.text);
}
