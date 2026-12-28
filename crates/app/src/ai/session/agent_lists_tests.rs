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
fn one_run_is_sized_by_its_flow_and_the_answer_names_both_sizes() {
    use ddc_geom::mep::{Domain, Section, Shape};
    let mut fx = fixture();
    let (level, m) = (fx.ed.level, &mut fx.ed.model);
    let sys = m.add_mep_system("SA 9", ddc_model::SystemKind::SupplyAir).unwrap();
    let mut duct = |d: f64, y: f64| {
        let s = Section::new(Domain::Duct, Shape::Round { d });
        m.add_mep_run(&ddc_model::RunSpec::new(sys, level, s, vec![(40.0, y, 3.0), (48.0, y, 3.0)])).unwrap()
    };
    let run = duct(0.2, 40.0);
    for (i, d) in [0.25, 0.315, 0.4].into_iter().enumerate() {
        duct(d, 50.0 + 10.0 * i as f64);
    }
    let target = format!("mep_run:{run}");
    let shape = |m: &ddc_model::Model| m.mep_run(run).unwrap().section.shape;
    let call = |ed: &Editor, value: &str| PureRun::of_editor(ed, "run_size").call("elem_set", &json!({"title": "t", "ref": target, "name": "size_by_flow", "value": value}));
    // 1000 m3/h: D200 at 8.84 m/s; D250 at 5.66 m/s; D315 at 0.51 Pa/m
    let o = call(&fx.ed, r#"{"flow": 1000, "speed": 6}"#);
    assert!(!o.is_error, "{}", o.text);
    let v: J = serde_json::from_str(&o.text).unwrap();
    assert_eq!((v["sized"]["from"]["size"].as_str(), v["sized"]["to"]["size"].as_str()), (Some("Ø200"), Some("Ø250")), "{v}");
    let speed = |k: &str| v["sized"][k]["speed_m_s"].as_f64().unwrap();
    assert!((speed("from") - 8.842).abs() < 0.01 && (speed("to") - 5.659).abs() < 0.01, "{v}");
    assert_eq!((v["sized"]["flow_unit"].as_str(), v["sized"]["flow_from"].as_str()), (Some("m3/h"), Some("the call")), "{v}");
    let after = set_undo(&mut fx.ed, &target, "size_by_flow", r#"{"flow": 1000, "loss": 1}"#, shape).1;
    assert_eq!(after, Shape::Round { d: 0.315 });

    // nothing is written, and the reason is given, when there is no other size to take
    for (value, why) in [
        (r#"{"flow": 1000, "speed": 1}"#, "no size drawn in the project"),
        (r#"{"flow": 1000, "speed": 9}"#, "already"),
        (r#"{"flow": 1000}"#, "one limit"),
        (r#"{"flow": 1000, "speed": 6, "loss": 1}"#, "one limit"),
        (r#"{"speed": 6}"#, "give flow"),
        (r#"{"size": "Ø315"}"#, "only read"),
    ] {
        let o = call(&fx.ed, value);
        assert!(o.is_error && o.text.contains(why) && !o.text.contains("mep.err."), "{value}: {}", o.text);
    }
    let head = fx.ed.model.change_head();
    crate::elem::api::set(&mut fx.ed.model, "mep_run", run, "size_by_flow", r#"{"size": "Ø200"}"#, &ddc_model::TypeScope::All).unwrap();
    assert_eq!(fx.ed.model.change_head(), head, "the own text is no change");
}

#[test]
fn a_run_given_another_system_says_which_runs_went_with_it() {
    use ddc_geom::mep::{Domain, Section, Shape};
    let mut fx = fixture();
    let (level, m) = (fx.ed.level, &mut fx.ed.model);
    let one = m.add_mep_system("SA 7", ddc_model::SystemKind::SupplyAir).unwrap();
    let two = m.add_mep_system("SA 8", ddc_model::SystemKind::SupplyAir).unwrap();
    let mut duct = |pts: &[(f64, f64, f64)]| {
        let s = Section::new(Domain::Duct, Shape::Round { d: 0.2 });
        m.add_mep_run(&ddc_model::RunSpec::new(one, level, s, pts.to_vec())).unwrap()
    };
    let a = duct(&[(40.0, 40.0, 3.0), (46.0, 40.0, 3.0)]);
    let b = duct(&[(46.0, 40.0, 3.0), (46.0, 45.0, 3.0)]);
    let target = format!("mep_run:{a}");
    let mut r = PureRun::of_editor(&fx.ed, "run_system");
    let o = r.call("elem_describe", &json!({"ref": target}));
    let v: J = serde_json::from_str(&o.text).unwrap();
    let to = |at: &str| v["network"]["joints"].as_array().unwrap().iter().find(|j| j["at"] == at).cloned().unwrap();
    assert_eq!((&to("start")["state"], &to("end")["to"]), (&json!("open"), &json!([format!("mep:{b}")])), "{v}");
    let name = |k: &str| v["params"].as_array().unwrap().iter().any(|p| p["name"] == k);
    assert!(name("end_elevation"), "{v}");
    let o = r.call("elem_set", &json!({"title": "t", "ref": target, "name": "system", "value": two.to_string()}));
    assert!(!o.is_error && o.text.contains(&format!("1 connected runs changed too: mep:{b}")), "{}", o.text);
    let read = |m: &ddc_model::Model| (m.mep_run(a).unwrap().system, m.mep_run(b).unwrap().system);
    assert_eq!(set_undo(&mut fx.ed, &target, "system", &two.to_string(), read).1, (two, two));
    // the other end goes to a height and the joined run comes along; too steep is refused in words
    let mm = |z: f64| (z * 1000.0).round() as i64;
    let ends = |m: &ddc_model::Model| (mm(m.mep_run(a).unwrap().points[1].2), mm(m.mep_run(b).unwrap().points[0].2));
    assert_eq!(set_undo(&mut fx.ed, &target, "end_elevation", "2.9", ends).1, (2900, 2900));
    let o = PureRun::of_editor(&fx.ed, "run_steep").call("elem_set", &json!({"title": "t", "ref": target, "name": "end_elevation", "value": "-20"}));
    assert!(o.is_error && !o.text.contains("mep.err."), "{}", o.text);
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
