// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use super::*;
use crate::MaterialSpec;

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-12, "{a} != {b}");
}

fn spec(m: &str, t: f64) -> LayerSpec {
    LayerSpec { material: m.into(), thickness: t }
}

fn with_lambda(m: &mut Model, name: &str, k: f64) {
    let s = MaterialSpec {
        name: name.into(),
        color: None,
        hatch: "none".into(),
        density: None,
        conductivity: Some(k),
        specific_heat: None,
        note: String::new(),
    };
    m.set_material(name, &s).unwrap();
}

/// 0.24/0.8 = 0.3, 0.1/0.04 = 2.5, 0.02/0.5 = 0.04: together 2.84; with 0.1 and 0.06 it is 3.
#[test]
fn transmittance_is_one_over_the_sum_of_resistances() {
    let l = [(0.24, Some(0.8)), (0.1, Some(0.04)), (0.02, Some(0.5))];
    let t = transmittance(&l, Some(0.1), Some(0.06));
    near(t.resistance, 2.84);
    near(t.u.unwrap(), 1.0 / 3.0);
    near(transmittance(&l, None, None).u.unwrap(), 1.0 / 2.84);
}

#[test]
fn a_layer_without_a_conductivity_is_named_and_gives_no_number() {
    let l = [(0.24, None), (0.1, Some(0.04)), (0.02, Some(0.0))];
    let t = transmittance(&l, Some(0.1), Some(0.06));
    assert_eq!((t.missing, t.u), (vec![0, 2], None));
    near(t.resistance, 2.5);
    assert_eq!(transmittance(&[], None, None).u, None);
}

#[test]
fn ratings_need_entered_conductivities_and_both_surface_resistances() {
    let mut m = Model::open(":memory:").unwrap();
    // "concrete" has a typical value for its class: it must not be taken
    let id = m.add_slab_type("Roof", &[spec("concrete", 0.2), spec("wool x", 0.1)]).unwrap();
    assert!(m.type_ratings(Layered::Slab).unwrap().is_empty());
    let mut f = TypeFacts { fire: " A 1 ".into(), rsi: Some(0.1), ..Default::default() };
    m.set_type_facts(Layered::Slab, id, &f).unwrap();
    with_lambda(&mut m, "wool x", 0.04);
    let get = |m: &Model| m.type_ratings(Layered::Slab).unwrap()[&id].clone();
    assert_eq!(get(&m), TypeRatings { fire: "A 1".into(), ..Default::default() });
    f.rse = Some(0.3);
    m.set_type_facts(Layered::Slab, id, &f).unwrap();
    assert_eq!(get(&m).u, None, "concrete has no conductivity of its own");
    with_lambda(&mut m, "concrete", 2.0);
    // 0.1 + 0.2/2 + 0.1/0.04 + 0.3 = 3
    near(get(&m).u.unwrap(), 1.0 / 3.0);
    assert!(m.type_ratings(Layered::Wall).unwrap().is_empty());
}

/// 0.1 + 0.35/1.75 + 0.1/0.05 + 0.2 = 2.5: concrete has the class value 1.75, the wool does not
/// have its 0.04.
#[test]
fn a_typical_conductivity_in_the_result_is_named() {
    let mut m = Model::open(":memory:").unwrap();
    let l = [spec("concrete", 0.2), spec("insulation", 0.1), spec("concrete", 0.15)];
    let id = m.add_slab_type("Roof", &l).unwrap();
    let f = TypeFacts { rsi: Some(0.1), rse: Some(0.2), ..Default::default() };
    m.set_type_facts(Layered::Slab, id, &f).unwrap();
    with_lambda(&mut m, "concrete", 1.75);
    assert!(m.type_ratings(Layered::Slab).unwrap().is_empty(), "no result, nothing to note");
    with_lambda(&mut m, "insulation", 0.05);
    let get = |m: &Model| m.type_ratings(Layered::Slab).unwrap()[&id].clone();
    near(get(&m).u.unwrap(), 0.4);
    assert_eq!(get(&m).typical, ["concrete"], "once, though two layers have it");
    with_lambda(&mut m, "insulation", 0.04);
    assert_eq!(get(&m).typical, ["concrete", "insulation"]);
    with_lambda(&mut m, "concrete", 1.8);
    with_lambda(&mut m, "insulation", 0.05);
    assert!(get(&m).typical.is_empty());
    assert!(!is_typical_conductivity("zz unknown", 1.0), "no class, no typical value");
}

#[test]
fn a_function_stated_for_one_layer_leaves_the_other_a_guess() {
    let mut m = Model::open(":memory:").unwrap();
    let id = m.add_slab_type("Floor", &[spec("tile", 0.01), spec("concrete", 0.2)]).unwrap();
    let mut l = m.slab_type_layers_full(id).unwrap();
    (l[0].function, l[0].guessed) = (LayerFn::Finish2, false);
    m.edit_slab_type(id, "Floor", &l).unwrap();
    let is = |m: &Model| -> Vec<(LayerFn, bool)> {
        m.slab_type_layers_full(id).unwrap().iter().map(|l| (l.function, l.guessed)).collect()
    };
    assert_eq!(is(&m), [(LayerFn::Finish2, false), (LayerFn::Structure, true)]);
    let head = m.change_head();
    m.edit_slab_type(id, "Floor", &l).unwrap();
    assert_eq!(m.change_head(), head, "nothing changed, nothing written");
}

#[test]
fn facts_are_stored_once_and_undone() {
    let mut m = Model::open(":memory:").unwrap();
    let id = m.add_slab_type("Floor", &[spec("concrete", 0.2)]).unwrap();
    let head = m.change_head();
    m.set_type_facts(Layered::Slab, id, &TypeFacts::default()).unwrap();
    assert_eq!(m.change_head(), head, "nothing entered, nothing written");
    let f = TypeFacts { fire: "F".into(), sound: "S".into(), rsi: Some(0.0), rse: Some(0.5) };
    m.set_type_facts(Layered::Slab, id, &f).unwrap();
    assert_eq!(m.type_facts(Layered::Slab, id).unwrap(), f);
    m.undo().unwrap();
    assert_eq!(m.type_facts(Layered::Slab, id).unwrap(), TypeFacts::default());
    let bad = TypeFacts { rsi: Some(-1.0), ..Default::default() };
    assert!(m.set_type_facts(Layered::Slab, id, &bad).is_err());
}

#[test]
fn functions_of_floor_layers_hold_while_the_materials_do() {
    let mut m = Model::open(":memory:").unwrap();
    let id = m.add_slab_type("Floor", &[spec("tile", 0.01), spec("concrete", 0.2)]).unwrap();
    let mut l = m.slab_type_layers_full(id).unwrap();
    assert!(l.iter().all(|l| l.guessed));
    assert_eq!(l[1].function, LayerFn::Structure);
    l[0].function = LayerFn::Finish2;
    l.iter_mut().for_each(|l| l.guessed = false);
    m.edit_slab_type(id, "Floor", &l).unwrap();
    let now = m.slab_type_layers_full(id).unwrap();
    assert!(now.iter().all(|l| !l.guessed));
    assert_eq!(now[0].function, LayerFn::Finish2);
    // a thickness changed elsewhere keeps them, another material does not
    m.set_slab_type(id, "Floor", &[spec("tile", 0.02), spec("concrete", 0.2)]).unwrap();
    assert_eq!(m.slab_type_layers_full(id).unwrap()[0].function, LayerFn::Finish2);
    m.set_slab_type(id, "Floor", &[spec("wood", 0.02), spec("concrete", 0.2)]).unwrap();
    assert!(m.slab_type_layers_full(id).unwrap().iter().all(|l| l.guessed));
}
