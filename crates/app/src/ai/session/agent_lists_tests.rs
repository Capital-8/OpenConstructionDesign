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
fn an_annotation_crop_is_read_and_set_on_a_plan_and_a_section() {
    let mut fx = fixture();
    let level = fx.ed.level;
    let v = ddc_model::ViewKey::Plan(level);
    let plan = format!("plan_view:{level}");
    let read = |m: &ddc_model::Model| m.annotation_crop(v).unwrap();
    assert_eq!(set_undo(&mut fx.ed, &plan, "annotation_crop", "12.5", read), (None, Some(12.5)));
    let mut r = PureRun::of_editor(&fx.ed, "acrop");
    // more than the 200 mm of the window is refused with the range and the unit
    let o = r.call("elem_set", &json!({"title": "t", "ref": plan, "name": "annotation_crop", "value": "300"}));
    assert!(o.is_error && o.text.contains("200 mm"), "{}", o.text);

    let cut = ddc_model::SectionSpec {
        kind: ddc_model::ViewKind::Section,
        name: "Agent S".into(),
        a: (0.0, -1.0),
        b: (10.0, -1.0),
        depth: 5.0,
        far_clip: false,
        steps: vec![],
    };
    let s = fx.ed.model.add_view_def(&cut).unwrap();
    let read = |m: &ddc_model::Model| m.annotation_crop(ddc_model::ViewKey::Section(s)).unwrap();
    assert_eq!(set_undo(&mut fx.ed, &format!("section_view:{s}"), "annotation_crop", "8", read), (None, Some(8.0)));
}

#[test]
fn a_dependent_view_is_made_placed_changed_and_deleted_through_elem_set() {
    let mut fx = fixture();
    let level = fx.ed.level;
    let sheet = fx.ed.model.add_sheet(&ddc_model::SheetDef::new("A-77", "Parts")).unwrap();
    let plan = format!("plan_view:{level}");
    let read = |m: &ddc_model::Model| {
        let all = m.dependent_views(Some(level)).unwrap();
        all.into_iter().map(|d| (d.name, d.crop, m.dependent_placements(d.id).unwrap().len())).collect::<Vec<_>>()
    };
    let make = json!([{"name": "West", "crop": [0, 0, 5, 6], "place": {"sheet": sheet, "center": [200, 150], "scale": 50}}]).to_string();
    let made = set_undo(&mut fx.ed, &plan, "dependent_views", &make, read).1;
    assert_eq!(made, vec![("West".to_string(), [0.0, 0.0, 5.0, 6.0], 1)]);
    let set = |ed: &mut crate::editor::Editor, v: &str| {
        crate::elem::api::set(&mut ed.model, "plan_view", level, "dependent_views", v, &ddc_model::TypeScope::All)
    };
    set(&mut fx.ed, &make).unwrap();
    let id = fx.ed.model.dependent_views(Some(level)).unwrap()[0].id;
    // the region changes and the viewport on the sheet with it
    let wider = json!([{"id": id, "crop": [0, 0, 7, 6]}]).to_string();
    let vp = fx.ed.model.dependent_placements(id).unwrap()[0].0;
    let crop = set_undo(&mut fx.ed, &plan, "dependent_views", &wider, |m| m.viewport(vp).unwrap().crop).1;
    assert_eq!(crop, Some([0.0, 0.0, 7.0, 6.0]));
    // its own text back is no change
    let mut r = PureRun::of_editor(&fx.ed, "dep");
    let own = rows_text(&mut r, &plan, "dependent_views");
    assert!(own.contains("West") && own.contains(&format!("\"sheet\":{sheet}")), "{own}");
    let head = fx.ed.model.change_head();
    set(&mut fx.ed, &own).unwrap();
    assert_eq!(fx.ed.model.change_head(), head);
    // a view of another plan is not this plan's, and a new one needs a region
    assert!(set(&mut fx.ed, &json!([{"id": id + 1000, "name": "X"}]).to_string()).is_err());
    assert!(set(&mut fx.ed, r#"[{"name": "East"}]"#).is_err());
    // a deletion without the id does not add a view
    let e = set(&mut fx.ed, r#"[{"name": "East", "crop": [0, 0, 5, 6], "delete": true}]"#).unwrap_err().to_string();
    assert!(e.contains("delete needs the id"), "{e}");
    let gone = json!([{"id": id, "delete": true}]).to_string();
    assert_eq!(set_undo(&mut fx.ed, &plan, "dependent_views", &gone, read).1, vec![]);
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
