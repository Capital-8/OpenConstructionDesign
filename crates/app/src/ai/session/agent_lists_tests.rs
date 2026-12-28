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
    assert_eq!((v["sized"]["from"]["size"].as_str(), v["sized"]["to"]["size"].as_str()), (Some("Ã˜200"), Some("Ã˜250")), "{v}");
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
        (r#"{"size": "Ã˜315"}"#, "only read"),
    ] {
        let o = call(&fx.ed, value);
        assert!(o.is_error && o.text.contains(why) && !o.text.contains("mep.err."), "{value}: {}", o.text);
    }
    let head = fx.ed.model.change_head();
    crate::elem::api::set(&mut fx.ed.model, "mep_run", run, "size_by_flow", r#"{"size": "Ã˜200"}"#, &ddc_model::TypeScope::All).unwrap();
    assert_eq!(fx.ed.model.change_head(), head, "the own text is no change");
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
        let o = r.call("elem_describe", &json!({"ref": plan, "name": "tags"}));
        let v: J = serde_json::from_str(&o.text).unwrap();
        serde_json::from_str(v["value"].as_str().unwrap_or_else(|| panic!("{}", o.text))).unwrap()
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

    // many tags: the counts are whole, the first tags are named
    let wall_type = fx.ed.model.sql().query_row("SELECT wall_type FROM wall LIMIT 1", [], |r| r.get(0)).unwrap();
    let wall = |i: u32| {
        let y = 200.0 + 3.0 * f64::from(i);
        ddc_model::WallSpec { a: (0.0, y), b: (8.0, y), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None }
    };
    let walls: Vec<_> = (0..120).map(wall).collect();
    fx.ed.model.add_walls_bound(&walls, &[0.0; 120]).unwrap();
    fx.ed.model.tag_all(level, &[ddc_model::TagCat::Wall], false).unwrap();
    fx.ed.reload().unwrap();
    let many = tags(&mut PureRun::of_editor(&fx.ed, "many"));
    assert!(many["tag_count"].as_u64().unwrap() >= 120 && many["untagged"]["door"] == 1, "{many}");
    assert_eq!(many["tags"].as_array().unwrap().len(), 40);
}

#[test]
fn a_section_and_an_elevation_count_what_has_no_tag_when_tags_is_read() {
    use ddc_model::{SectionSpec, TagCat, ViewKey, ViewKind};
    for (kind, a, b) in [(ViewKind::Section, (2.2, -2.0), (2.2, 2.0)), (ViewKind::Elevation, (-1.0, -1.0), (7.0, -1.0))] {
        let mut fx = fixture();
        door_plan(&mut fx);
        let view = SectionSpec { kind, name: "Agent view".into(), a, b, depth: 10.0, far_clip: false, steps: vec![] };
        let id = fx.ed.model.add_view_def(&view).unwrap();
        let target = format!("section_view:{id}");
        let counted = |m: &ddc_model::Model| {
            let all = m.untagged_counts(ViewKey::Section(id), &TagCat::ALL).unwrap();
            all.into_iter().map(|(c, n)| (c.key().to_string(), json!(n))).collect::<serde_json::Map<_, _>>()
        };
        let mut r = PureRun::of_editor(&fx.ed, "section_tags");
        let tags = |r: &mut PureRun| -> String {
            let o = r.call("elem_describe", &json!({"ref": target, "name": "tags"}));
            let v: J = serde_json::from_str(&o.text).unwrap();
            v["value"].as_str().unwrap_or_else(|| panic!("{}", o.text)).to_string()
        };
        let before = tags(&mut r);
        let v: J = serde_json::from_str(&before).unwrap();
        assert!(v["untagged"]["wall"].as_u64() > Some(0), "{v}");
        assert_eq!(v["untagged"], J::Object(counted(&fx.ed.model)), "{v}");
        // what was read goes back as no change
        let head = fx.ed.model.change_head();
        crate::elem::api::set(&mut fx.ed.model, "section_view", id, "tags", &before, &ddc_model::TypeScope::All).unwrap();
        assert_eq!(fx.ed.model.change_head(), head);

        let o = r.call("elem_set", &json!({"title": "t", "ref": target, "name": "tags", "value": r#"{"tag_all": ["wall"]}"#}));
        assert!(!o.is_error, "{}", o.text);
        let after: J = serde_json::from_str(&tags(&mut r)).unwrap();
        assert!(after["untagged"].is_object() && after["untagged"]["wall"].is_null(), "{after}");
        assert_eq!(after["tag_count"], v["untagged"]["wall"], "{after}");
        // the list of all parameters draws no section and claims no count
        let o = r.call("elem_describe", &json!({"ref": target}));
        let v: J = serde_json::from_str(&o.text).unwrap();
        let row = v["params"].as_array().unwrap().iter().find(|p| p["name"] == "tags").unwrap();
        assert!(!row["value"].to_string().contains("untagged"), "{row}");
    }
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
    // a name another style has is refused in words
    let s = ddc_model::TextStyle { name: "Agent taken".into(), ..Default::default() };
    fx.ed.model.add_text_style(&s).unwrap();
    let v = json!([{"id": id, "name": "Agent taken"}]).to_string();
    let e = crate::elem::api::set(&mut fx.ed.model, "project", 0, "text_styles", &v, &ddc_model::TypeScope::All).unwrap_err().to_string();
    assert!(e.contains("exists already"), "{e}");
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

#[test]
fn edit_level_names_the_levels_that_moved_with_it() {
    let mut fx = fixture();
    let (a, b) = (fx.ed.model.add_level("Agent A", 40.0).unwrap(), fx.ed.model.add_level("Agent B", 43.0).unwrap());
    let gap = ddc_model::ConstraintSpec { kind: ddc_model::ConstraintKind::LevelGap, walls: vec![a, b], value: None };
    fx.ed.model.add_constraint(&gap).unwrap();
    let mut r = PureRun::of_editor(&fx.ed, "levels");
    let o = r.call("edit_level", &json!({"title": "t", "level": a, "elevation": 40.5}));
    assert!(!o.is_error, "{}", o.text);
    let v: J = serde_json::from_str(&o.text).unwrap();
    assert_eq!(v["moved_levels"], json!(["Agent A: 40.00 -> 40.50 m", "Agent B: 43.00 -> 43.50 m"]), "{v}");
    // a new name alone moves nothing
    let o = r.call("edit_level", &json!({"title": "t", "level": a, "name": "Agent A2"}));
    assert!(!o.is_error && !o.text.contains("moved_levels"), "{}", o.text);
}

#[test]
fn edit_level_names_the_runs_that_moved_with_the_level() {
    use ddc_geom::mep::{Domain, Section, Shape};
    let mut fx = fixture();
    let level = fx.ed.model.add_level("Agent S", 60.0).unwrap();
    let sys = fx.ed.model.add_mep_system("SA 7", ddc_model::SystemKind::SupplyAir).unwrap();
    let duct = Section::new(Domain::Duct, Shape::Round { d: 0.2 });
    let run = ddc_model::RunSpec::new(sys, level, duct, vec![(40.0, 0.0, 62.5), (45.0, 0.0, 62.5)]);
    let id = fx.ed.model.add_mep_run(&run).unwrap();
    let mut r = PureRun::of_editor(&fx.ed, "level_runs");
    let o = r.call("edit_level", &json!({"title": "t", "level": level, "elevation": 60.4}));
    assert!(!o.is_error && o.text.contains(&format!("mep:{id}")) && o.text.contains("1 runs and cables"), "{}", o.text);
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
