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

/// A plan with one wall and its door, and nothing tagged.
fn door_plan(fx: &mut crate::geom_props::tests::Fx) -> (i64, i64) {
    let m = &mut fx.ed.model;
    let level = m.add_level("Tag L", 21.0).unwrap();
    let layer = ddc_model::LayerSpec { material: "Brick".into(), thickness: 0.2 };
    let wall_type = m.add_wall_type("Tag wall", &[layer]).unwrap();
    let wall = m
        .add_wall(&ddc_model::WallSpec { a: (0.0, 0.0), b: (6.0, 0.0), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None })
        .unwrap();
    let hole = ddc_model::OpeningSpec { along: 2.0, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() };
    (level, m.add_opening(wall, &hole).unwrap())
}

#[test]
fn a_plan_says_what_has_no_tag_and_tags_it_in_one_step() {
    let mut fx = fixture();
    let (level, door) = door_plan(&mut fx);
    let plan = format!("plan_view:{level}");
    let mut r = PureRun::of_editor(&fx.ed, "tags");
    let tags = |r: &mut PureRun| -> J {
        let v: J = serde_json::from_str(&r.call("elem_describe", &json!({"ref": plan})).text).unwrap();
        let p = v["params"].as_array().unwrap().iter().find(|p| p["name"] == "tags").unwrap()["value"].clone();
        serde_json::from_str(p.as_str().unwrap()).unwrap()
    };
    let before = tags(&mut r);
    assert_eq!((&before["untagged"]["door"], &before["untagged"]["wall"], &before["tags"]), (&json!(1), &json!(1), &json!([])), "{before}");
    let o = r.call("elem_set", &json!({"title": "t", "ref": plan, "name": "tags", "value": r#"{"tag_all": ["door"]}"#}));
    assert!(!o.is_error, "{}", o.text);
    let after = tags(&mut r);
    assert_eq!((&after["untagged"]["door"], &after["tags"][0]["of"]), (&J::Null, &json!(format!("opening:{door}"))), "{after}");
    let all = r#"{"tag_all": ["door", "wall"], "leader": true}"#;
    let n = |m: &ddc_model::Model| m.tags(level).unwrap().len();
    assert_eq!(set_undo(&mut fx.ed, &plan, "tags", all, n), (0, 2));
    // nothing left to tag is said, not passed over
    let o = r.call("elem_set", &json!({"title": "t", "ref": plan, "name": "tags", "value": r#"{"tag_all": ["door"]}"#}));
    assert!(o.is_error && o.text.contains("already"), "{}", o.text);
}

#[test]
fn a_tag_type_is_made_given_to_tags_and_deleted_on_the_project() {
    let mut fx = fixture();
    let (level, _) = door_plan(&mut fx);
    fx.ed.model.tag_all(level, &[ddc_model::TagCat::Door], false).unwrap();
    let new = json!([{"name": "Agent door", "cat": "door", "give_to": "all",
        "rows": [["mark"], [{"src": "width", "unit": "cm", "symbol": false}, {"src": "height", "prefix": "x ", "unit": "cm", "decimals": 0}]]}]);
    let read = |m: &ddc_model::Model| {
        let all = m.tag_types().unwrap().into_iter().filter(|t| t.name == "Agent door");
        all.map(|t| (t.rows.len(), t.rows[1][1].prefix.clone(), m.tag_type_usage(t.id).unwrap() > 0)).collect::<Vec<_>>()
    };
    assert_eq!(set_undo(&mut fx.ed, "project:0", "tag_types", &new.to_string(), read).1, vec![(2, "x ".to_string(), true)]);

    let set = |m: &mut ddc_model::Model, v: J| {
        crate::elem::api::set(m, "project", 0, "tag_types", &v.to_string(), &ddc_model::TypeScope::All)
    };
    set(&mut fx.ed.model, new).unwrap();
    let t = fx.ed.model.tag_types().unwrap().into_iter().find(|t| t.name == "Agent door").unwrap();
    let renamed = |m: &ddc_model::Model| m.tag_types().unwrap().into_iter().find(|x| x.id == t.id).map(|x| (x.name, x.rows));
    let v = json!([{"id": t.id, "name": "Agent door 2"}]).to_string();
    let after = set_undo(&mut fx.ed, "project:0", "tag_types", &v, renamed).1;
    assert_eq!(after, Some(("Agent door 2".to_string(), t.rows.clone())), "what the row leaves out stays");
    // a source the category lacks is refused with the ones it has
    let e = set(&mut fx.ed.model, json!([{"id": t.id, "rows": [["area"]]}])).unwrap_err().to_string();
    assert!(e.contains("sill") && e.contains("param:"), "{e}");
    let gone = json!([{"id": t.id, "delete": true}]).to_string();
    assert_eq!(set_undo(&mut fx.ed, "project:0", "tag_types", &gone, renamed).1, None);
}
