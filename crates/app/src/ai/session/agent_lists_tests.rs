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
fn a_dimension_style_is_added_changed_and_deleted_on_the_project() {
    let mut fx = fixture();
    let read = |m: &ddc_model::Model| m.dim_styles().unwrap().into_iter().map(|s| (s.name, s.height_mm, s.ends.code(), s.color)).collect::<Vec<_>>();
    let new = r##"[{"name": "Agent dims", "height_mm": 3.5, "ends": "arrow", "color": "#c80000"}]"##;
    let made = set_undo(&mut fx.ed, "project:0", "dim_styles", new, read).1;
    assert!(made.contains(&("Agent dims".to_string(), 3.5, "arrow", Some([200, 0, 0]))), "{made:?}");

    let set = |m: &mut ddc_model::Model, n: &str, v: &str| crate::elem::api::set(m, "project", 0, n, v, &ddc_model::TypeScope::All);
    set(&mut fx.ed.model, "dim_styles", new).unwrap();
    let id = fx.ed.model.dim_styles().unwrap().into_iter().find(|s| s.name == "Agent dims").unwrap().id;
    let one = |v: J| json!([v]).to_string();
    let wider = set_undo(&mut fx.ed, "project:0", "dim_styles", &one(json!({"id": id, "height_mm": 5})), read).1;
    assert!(wider.contains(&("Agent dims".to_string(), 5.0, "arrow", Some([200, 0, 0]))), "what the row leaves out stays: {wider:?}");
    // the style new dimensions take is read and set by name
    let now = |m: &ddc_model::Model| m.dim_style_now().unwrap();
    assert_eq!(set_undo(&mut fx.ed, "project:0", "new_dim_style", "none", now), (Some(id), None));
    // a wrong word names the ones there are; a count is only read
    for (v, says) in [(json!({"id": id, "ends": "star"}), "tick, arrow, dot"), (json!({"id": id, "used_by": 9}), "only read"), (json!({"name": "agent DIMS"}), "exists already")] {
        let e = set(&mut fx.ed.model, "dim_styles", &one(v)).unwrap_err().to_string();
        assert!(e.contains(says) && e.contains("row 1"), "{e}");
    }
    let gone = set_undo(&mut fx.ed, "project:0", "dim_styles", &one(json!({"id": id, "delete": true})), read).1;
    assert!(gone.iter().all(|s| s.0 != "Agent dims"), "{gone:?}");
}

#[test]
fn a_text_style_changes_by_its_id_and_the_notes_follow() {
    let mut fx = fixture();
    let id = fx.ed.model.add_text_style(&ddc_model::TextStyle { name: "Agent note".into(), ..Default::default() }).unwrap();
    let v = json!([{"id": id, "height_mm": 4}]).to_string();
    let read = |m: &ddc_model::Model| m.text_styles().unwrap().into_iter().find(|s| s.id == id).map(|s| (s.name, s.height_mm));
    assert_eq!(set_undo(&mut fx.ed, "project:0", "text_styles", &v, read).1, Some(("Agent note".into(), 4.0)));
}
