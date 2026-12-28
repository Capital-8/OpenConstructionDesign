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
fn a_project_parameter_with_a_formula_is_made_and_says_why_it_has_no_value() {
    let mut fx = fixture();
    let wall = fx.ids["wall"];
    let read = |m: &ddc_model::Model| {
        let one = |n: &str| m.param_by_name(n).unwrap().map(|d| m.param_ext(d.id).unwrap());
        (one("Agent layers").map(|x| x.default), one("Agent cost").map(|x| x.formula))
    };
    let two = json!([{"name": "Agent layers", "type": "number", "categories": ["wall"]},
        {"name": "Agent cost", "type": "number", "categories": ["wall"], "formula": "[Agent layers] * 3"}]);
    let made = set_undo(&mut fx.ed, "project:0", "params", &two.to_string(), read).1;
    assert_eq!(made, (Some(None), Some(Some("[Agent layers] * 3".to_string()))));

    let set = |m: &mut ddc_model::Model, v: &J| crate::elem::api::set(m, "project", 0, "params", &v.to_string(), &ddc_model::TypeScope::All);
    set(&mut fx.ed.model, &two).unwrap();
    let id = fx.ed.model.param_by_name("Agent layers").unwrap().unwrap().id;
    let target = format!("wall:{wall}");
    let cost = |ed: &crate::editor::Editor| -> J {
        let o = PureRun::of_editor(ed, "cost").call("elem_describe", &json!({"ref": target}));
        let v: J = serde_json::from_str(&o.text).unwrap();
        v["params"].as_array().unwrap().iter().find(|p| p["name"] == "Agent cost").cloned().unwrap()
    };
    let c = cost(&fx.ed);
    assert!(c["value"].is_null() && c["why"].as_str().unwrap().contains("Agent layers"), "{c}");
    // the default of what it reads gives it a value
    let v = json!([{"id": id, "default": 2}]);
    assert_eq!(set_undo(&mut fx.ed, "project:0", "params", &v.to_string(), read).1 .0, Some(Some(ddc_model::PVal::Num(2.0))));
    set(&mut fx.ed.model, &v).unwrap();
    assert_eq!(cost(&fx.ed)["value"], "6");
    let o = PureRun::of_editor(&fx.ed, "cost2").call("elem_set", &json!({"title": "t", "ref": target, "name": "Agent cost", "value": "9"}));
    assert!(o.is_error && o.text.contains("[Agent layers] * 3"), "{}", o.text);
    // a circle and the loss of stored values are refused with the reason
    let e = set(&mut fx.ed.model, &json!([{"id": id, "formula": "[Agent cost] + 1"}])).unwrap_err().to_string();
    assert!(e.contains("circle"), "{e}");
    let own = ddc_model::ParamSet { param: id, kind: "wall".into(), id: wall, value: Some(ddc_model::PVal::Num(4.0)) };
    fx.ed.model.set_param_values(&[own]).unwrap();
    let e = set(&mut fx.ed.model, &json!([{"id": id, "categories": ["door"]}])).unwrap_err().to_string();
    assert!(e.contains("1 on wall"), "{e}");
}

#[test]
fn a_category_gets_its_code_and_its_ifc_class_on_the_project() {
    let mut fx = fixture();
    let code = json!([{"system": "Agent S", "category": "wall", "code": "21.10"}]).to_string();
    let read = |m: &ddc_model::Model| m.category_codes("Agent S").unwrap().get("wall").cloned();
    assert_eq!(set_undo(&mut fx.ed, "project:0", "category_codes", &code, read), (None, Some("21.10".to_string())));
    let class = |m: &ddc_model::Model| m.ifc_class_table().unwrap().get("furniture").cloned();
    let v = json!([{"category": "furniture", "class": "IfcLamp"}]).to_string();
    assert_eq!(set_undo(&mut fx.ed, "project:0", "ifc_classes", &v, class), (None, Some("IfcLamp".to_string())));
    let mut r = PureRun::of_editor(&fx.ed, "classes");
    for (cat, class, says) in [("furniture", "IfcWall", "IfcLamp"), ("door", "IfcLamp", "furniture")] {
        let v = json!([{"category": cat, "class": class}]).to_string();
        let o = r.call("elem_set", &json!({"title": "t", "ref": "project:0", "name": "ifc_classes", "value": v}));
        assert!(o.is_error && o.text.contains(says), "{}", o.text);
    }
}
