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
