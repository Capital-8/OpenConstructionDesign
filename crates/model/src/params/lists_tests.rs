// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors

use super::{PVal, ParamExt, ParamSet, ParamSpec, ParamType};
use crate::{LayerSpec, Model, WallSpec};

fn text_param(m: &mut Model, name: &str) -> i64 {
    let spec = ParamSpec {
        name: name.into(),
        ptype: ParamType::Text,
        per_type: false,
        unit: String::new(),
        group: String::new(),
        guid: None,
        categories: vec!["wall".into()],
    };
    m.save_param(None, &spec, &ParamExt::default()).unwrap()
}

fn two_walls() -> (Model, i64, i64) {
    let mut m = Model::open(":memory:").unwrap();
    let level = m.add_level("L1", 0.0).unwrap();
    let wall_type = m.add_wall_type("W", &[LayerSpec { material: "Concrete".into(), thickness: 0.2 }]).unwrap();
    let mut wall = |y: f64| {
        let spec = WallSpec { a: (0.0, y), b: (4.0, y), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None };
        m.add_wall(&spec).unwrap()
    };
    let (a, b) = (wall(0.0), wall(3.0));
    (m, a, b)
}

fn put(param: i64, id: i64, text: &str) -> ParamSet {
    ParamSet { param, kind: "wall".into(), id, value: Some(PVal::Text(text.into())) }
}

#[test]
fn a_value_list_refuses_new_other_texts_and_goes_with_its_parameter() {
    let (mut m, a, b) = two_walls();
    let p = text_param(&mut m, "Zone");
    m.set_param_values(&[put(p, a, "old")]).unwrap();
    m.set_param_list(p, &["north".into(), " north ".into(), "south".into()]).unwrap();
    assert_eq!(m.param_list(p).unwrap(), ["north", "south"]);
    assert!(m.set_param_values(&[put(p, b, "east")]).is_err());
    m.set_param_values(&[put(p, a, "old"), put(p, b, "south")]).unwrap();
    m.delete_param(p).unwrap();
    assert!(m.param_list(p).unwrap().is_empty());
    m.undo().unwrap();
    assert_eq!(m.param_list(p).unwrap().len(), 2);
}

#[test]
fn table_keys_find_elements_by_number_or_by_a_parameter() {
    let (mut m, a, b) = two_walls();
    let mark = text_param(&mut m, "Mark");
    let note = text_param(&mut m, "Note");
    m.set_param_values(&[put(mark, a, "W1"), put(mark, b, "W1")]).unwrap();
    let by_mark = m.param_rows(note, Some(mark), &["W1", "W9"]).unwrap();
    assert_eq!(by_mark[0].len(), 2);
    assert!(by_mark[1].is_empty());
    let number = format!("#{b}");
    let by_number = m.param_rows(note, None, &[&number]).unwrap();
    assert_eq!(by_number[0], [("wall".to_string(), b)]);
}

#[test]
fn a_number_list_compares_values_and_not_their_writing() {
    let (mut m, a, _) = two_walls();
    let spec = ParamSpec {
        name: "Grade".into(),
        ptype: ParamType::Number,
        per_type: false,
        unit: String::new(),
        group: String::new(),
        guid: None,
        categories: vec!["wall".into()],
    };
    let p = m.save_param(None, &spec, &ParamExt::default()).unwrap();
    m.set_param_list(p, &["10".into(), "12.5".into(), "10.0".into()]).unwrap();
    assert_eq!(m.param_list(p).unwrap(), ["10", "12.5"]);
    let set = |v: f64| ParamSet { param: p, kind: "wall".into(), id: a, value: Some(PVal::Num(v)) };
    assert!(m.set_param_values(&[set(11.0)]).is_err());
    m.set_param_values(&[set(12.5)]).unwrap();
    assert!(m.set_param_list(p, &["many".into()]).is_err());
}

#[test]
fn a_change_of_type_drops_the_list_and_undo_brings_it_back() {
    let (mut m, a, _) = two_walls();
    let p = text_param(&mut m, "Side");
    m.set_param_list(p, &["north".into(), "south".into()]).unwrap();
    let mut spec = m.param_by_name("Side").unwrap().unwrap().spec;
    spec.ptype = ParamType::Number;
    m.save_param(Some(p), &spec, &ParamExt::default()).unwrap();
    assert!(m.param_list(p).unwrap().is_empty());
    m.set_param_values(&[ParamSet { param: p, kind: "wall".into(), id: a, value: Some(PVal::Num(3.0)) }]).unwrap();
    m.undo().unwrap();
    m.undo().unwrap();
    assert_eq!(m.param_list(p).unwrap(), ["north", "south"]);
}
