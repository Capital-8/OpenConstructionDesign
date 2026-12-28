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
    // the parameter of the system does not lose a code with its category or its type
    fx.ed.model.set_category_code("Agent S", "wall", Some("21.10")).unwrap();
    let d = fx.ed.model.param_by_name(&format!("{}Agent S", ddc_model::CLASSIFICATION_PREFIX)).unwrap().unwrap();
    for v in [json!([{"id": d.id, "categories": ["door"]}]), json!([{"id": d.id, "type": "number"}])] {
        let e = crate::elem::api::set(&mut fx.ed.model, "project", 0, "params", &v.to_string(), &ddc_model::TypeScope::All).unwrap_err().to_string();
        assert!(e.contains("wall") && e.contains("category_codes"), "{e}");
        assert_eq!(read(&fx.ed.model).as_deref(), Some("21.10"));
    }
    let v = json!([{"id": d.id, "name": "Plain"}]).to_string();
    let e = crate::elem::api::set(&mut fx.ed.model, "project", 0, "params", &v, &ddc_model::TypeScope::All).unwrap_err().to_string();
    assert!(e.contains("holds category codes"), "{e}");
    // nor under a name category_codes would not find, and not in two steps
    let prefix = ddc_model::CLASSIFICATION_PREFIX;
    for name in [format!("{prefix} Agent S"), format!("{prefix} "), format!(" {prefix}  ")] {
        let v = json!([{"id": d.id, "name": name}]).to_string();
        let e = crate::elem::api::set(&mut fx.ed.model, "project", 0, "params", &v, &ddc_model::TypeScope::All).unwrap_err().to_string();
        assert!(e.contains("holds category codes"), "{name}: {e}");
        assert_eq!(read(&fx.ed.model).as_deref(), Some("21.10"));
    }
    // a person gave it a plain or a spaced name: the codes are still not lost in silence
    for name in ["Agent plain".to_string(), format!("{prefix} Agent S")] {
        fx.ed.model.edit_param(d.id, &ddc_model::ParamSpec { name, ..d.spec.clone() }).unwrap();
        for v in [json!([{"id": d.id, "categories": ["door"]}]), json!([{"id": d.id, "type": "number"}])] {
            let e = crate::elem::api::set(&mut fx.ed.model, "project", 0, "params", &v.to_string(), &ddc_model::TypeScope::All).unwrap_err().to_string();
            assert!(e.contains("codes of wall") && e.contains("project parameters window"), "{e}");
        }
        fx.ed.model.edit_param(d.id, &d.spec).unwrap();
        assert_eq!(read(&fx.ed.model).as_deref(), Some("21.10"), "the code is still there");
    }
    // a property set goes back to the usual one
    let set_name = |m: &ddc_model::Model| {
        let d = m.param_by_name("Classification.Agent S").unwrap().unwrap();
        m.param_set_name(&d).unwrap()
    };
    let usual = set_name(&fx.ed.model);
    let own = json!([{"id": d.id, "ifc_set": "Agent_Set"}]).to_string();
    crate::elem::api::set(&mut fx.ed.model, "project", 0, "params", &own, &ddc_model::TypeScope::All).unwrap();
    let null = json!([{"id": d.id, "ifc_set": null}]).to_string();
    assert_eq!(set_undo(&mut fx.ed, "project:0", "params", &null, set_name), ("Agent_Set".to_string(), usual));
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

#[test]
fn a_long_list_is_read_whole_by_name_and_goes_back_unchanged() {
    let mut fx = fixture();
    for i in 0..90 {
        let s = ddc_model::TextStyle { name: format!("Agent style {i:02}"), height_mm: 2.5, ..Default::default() };
        fx.ed.model.add_text_style(&s).unwrap();
    }
    let all: Vec<i64> = fx.ed.model.text_styles().unwrap().into_iter().map(|s| s.id).collect();
    let mut r = PureRun::of_editor(&fx.ed, "whole");
    let o = r.call("elem_describe", &json!({"ref": "project:0"}));
    assert!(!o.is_error && o.text.contains("elem_describe with name"), "{}", o.text);

    let (mut rows, mut calls) = (vec![], 0);
    while rows.len() < all.len() {
        let o = r.call("elem_describe", &json!({"ref": "project:0", "name": "text_styles", "offset": rows.len()}));
        let v: J = serde_json::from_str(&o.text).unwrap_or_else(|e| panic!("{e}: {}", o.text));
        assert_eq!((o.is_error, v["total"].as_u64()), (false, Some(all.len() as u64)), "{v}");
        assert!(v["unit"].as_str().unwrap().ends_with("stay") && !o.text.contains("chars cut"), "{v}");
        let page = v["rows"].as_array().unwrap();
        assert!(!page.is_empty());
        rows.extend(page.iter().cloned());
        calls += 1;
    }
    assert!(calls > 1, "the list needs more than one answer");
    assert_eq!(rows.iter().map(|x| x["id"].as_i64().unwrap()).collect::<Vec<_>>(), all);
    let head = fx.ed.model.change_head();
    let back = J::Array(rows).to_string();
    crate::elem::api::set(&mut fx.ed.model, "project", 0, "text_styles", &back, &ddc_model::TypeScope::All).unwrap();
    assert_eq!(fx.ed.model.change_head(), head, "the own rows are no change");

    let o = r.call("elem_describe", &json!({"ref": "project:0", "name": "nothing"}));
    assert!(o.is_error && o.text.contains("text_styles"), "{}", o.text);
}

/// The rows of one list as an agent reads them, as the text it sends back.
fn rows_text(r: &mut PureRun, target: &str, name: &str) -> String {
    let o = r.call("elem_describe", &json!({"ref": target, "name": name}));
    let v: J = serde_json::from_str(&o.text).unwrap_or_else(|e| panic!("{e}: {}", o.text));
    v["rows"].to_string()
}

#[test]
fn the_own_text_styles_read_by_name_are_no_change() {
    let mut fx = fixture();
    let s = ddc_model::TextStyle { name: "Agent own".into(), ..Default::default() };
    fx.ed.model.add_text_style(&s).unwrap();
    let own = rows_text(&mut PureRun::of_editor(&fx.ed, "own"), "project:0", "text_styles");
    assert!(own.contains("Agent own"), "{own}");
    let head = fx.ed.model.change_head();
    crate::elem::api::set(&mut fx.ed.model, "project", 0, "text_styles", &own, &ddc_model::TypeScope::All).unwrap();
    assert_eq!(fx.ed.model.change_head(), head);
}
