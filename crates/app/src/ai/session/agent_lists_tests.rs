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
fn a_wall_type_gets_its_ratings_and_says_its_u_value() {
    let mut fx = fixture();
    let m = &mut fx.ed.model;
    m.add_material(&ddc_model::MaterialSpec { conductivity: Some(0.04), ..ddc_model::material_defaults("Agent wool") }).unwrap();
    let layer = ddc_model::LayerSpec { material: "Agent wool".into(), thickness: 0.2 };
    let id = m.add_wall_type("Agent insulated", &[layer]).unwrap();
    let row = |m: &ddc_model::Model| -> J {
        let f = crate::elem::fields::of("project").find(|f| f.name == "wall_type_ratings").unwrap();
        let v: J = serde_json::from_str(&(f.get)(m, 0).unwrap()).unwrap();
        v.as_array().unwrap().iter().find(|t| t["id"] == id).cloned().unwrap()
    };
    let one = |v: J| json!([v]).to_string();
    let half = set_undo(&mut fx.ed, "project:0", "wall_type_ratings", &one(json!({"id": id, "rsi": 0.13})), row).1;
    assert_eq!(half["u_needs"], "rse", "{half}");
    // 1 / (0.13 + 0.2 / 0.04 + 0.04) = 0.1934
    let v = one(json!({"id": id, "fire": "R 60", "rsi": 0.13, "rse": 0.04}));
    let full = set_undo(&mut fx.ed, "project:0", "wall_type_ratings", &v, row).1;
    assert_eq!((&full["u"], &full["fire"]), (&json!(0.193), &json!("R 60")), "{full}");
    // a calculated value and a value below zero are refused
    let mut r = PureRun::of_editor(&fx.ed, "ratings");
    for bad in [json!({"id": id, "u": 0.1}), json!({"id": id, "rsi": -1}), json!({"id": id + 999, "fire": "x"})] {
        let o = r.call("elem_set", &json!({"title": "t", "ref": "project:0", "name": "wall_type_ratings", "value": one(bad.clone())}));
        assert!(o.is_error, "{bad}: {}", o.text);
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
