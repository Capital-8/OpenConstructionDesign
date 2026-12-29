// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Components on a sloped roof go through IFC: place, tilt, host and the hole they cut.

use ddc_io::ifc::{export_ifc, import_ifc};
use ddc_model::{CompHost, CompSpec, LayerSpec, Model, RoofKind, RoofSpec};

struct Built {
    m: Model,
    level: i64,
    roof: i64,
    ctype: i64,
}

/// A roof of 30 degrees rising along +y and a hatch family that cuts it.
fn built() -> Built {
    let mut m = Model::open(":memory:").unwrap();
    let level = m.add_level("Roof", 6.0).unwrap();
    let slab_type = m.add_slab_type("Boards", &[LayerSpec { material: "Wood".into(), thickness: 0.2 }]).unwrap();
    let kind = RoofKind::Footprint {
        ring: vec![(0.0, 0.0), (10.0, 0.0), (10.0, 8.0), (0.0, 8.0)],
        slopes: vec![Some(30.0), None, None, None],
        mansard: None,
    };
    let roof = m.add_roof(&RoofSpec { level, slab_type, offset: 0.0, overhang: 0.0, fascia: 0.0, kind }).unwrap();
    let def = r#"{"name":"Hatch","category":"generic","host":"floor","unit":"mm","params":[],"types":[{"name":"Std","values":{}}],
        "forms":[{"name":"Hole","extrude":{"rect":[-500,-400,500,400]},"z":[-150,50],"void":true,"cuts":["host"]},
        {"name":"Body","extrude":{"rect":[-500,-400,500,400]},"z":[0,300],"material":"Steel"}]}"#;
    let p = ddc_model::family_compose::prepare_text(def);
    assert!(p.ok(), "{}", p.problems_text());
    let family = m.define_family_json(&p.def.to_string()).unwrap().unwrap().0;
    let ctype = m.comp_types(family).unwrap()[0].0;
    Built { m, level, roof, ctype }
}

fn matrices(m: &Model) -> Vec<[f64; 12]> {
    m.components(None).unwrap().iter().map(|c| m.component_quantities(*c).unwrap().placement.matrix()).collect()
}

fn same(a: &[[f64; 12]], b: &[[f64; 12]]) {
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().flatten().zip(b.iter().flatten()) {
        assert!((x - y).abs() < 1e-5, "{a:?}\n{b:?}");
    }
}

#[test]
fn a_roof_and_what_stands_on_it_come_back_the_same() {
    let mut b = built();
    for (x, plumb) in [(3.0, None), (7.0, Some(true))] {
        let mut s = CompSpec::at(b.level, b.ctype, x, 4.0);
        s.host = CompHost::Roof { id: b.roof, plumb };
        b.m.add_component(&s).unwrap();
    }
    let text = export_ifc(&b.m).unwrap();
    assert_eq!(text.matches("=IFCOPENINGELEMENT(").count(), 2);
    assert_eq!(text.matches("=IFCRELVOIDSELEMENT(").count(), 2);
    // the lying one: its axis is the normal of the slope (0, -sin 30, cos 30)
    let axis = text.lines().filter(|l| l.contains("IFCDIRECTION")).any(|l| {
        let v: Vec<f64> = l.rsplit("((").next().unwrap().split(")").next().unwrap().split(',').filter_map(|x| x.trim().parse().ok()).collect();
        v.len() == 3 && v[0].abs() < 1e-6 && (v[1] + 0.5).abs() < 1e-6 && (v[2] - 0.75f64.sqrt()).abs() < 1e-6
    });
    assert!(axis, "no direction square to the slope");

    let mut back = Model::open(":memory:").unwrap();
    import_ifc(&mut back, text.as_bytes()).unwrap();
    same(&matrices(&back), &matrices(&b.m));
    let roof: i64 = back.sql().query_row("SELECT id FROM roof", [], |r| r.get(0)).unwrap();
    let hosts: Vec<CompHost> = back.components(None).unwrap().iter().map(|c| back.component(*c).unwrap().host).collect();
    assert_eq!(hosts, [CompHost::Roof { id: roof, plumb: None }, CompHost::Roof { id: roof, plumb: Some(true) }]);
    let volume = |m: &Model, r: i64| m.roof_mesh_open(r).unwrap().volume().abs();
    assert!((volume(&back, roof) - volume(&b.m, b.roof)).abs() < 1e-4);
    // written again, read again: nothing doubles
    import_ifc(&mut back, text.as_bytes()).unwrap();
    assert_eq!(back.components(None).unwrap().len(), 2);
    assert!(back.check_integrity().unwrap().is_empty());
}

/// A component the file now states on a roof that stays as edited here keeps that roof as its host.
#[test]
fn a_component_on_a_roof_kept_as_edited_keeps_its_host() {
    let mut b = built();
    let mut back = Model::open(":memory:").unwrap();
    import_ifc(&mut back, export_ifc(&b.m).unwrap().as_bytes()).unwrap();
    let roof: i64 = back.sql().query_row("SELECT id FROM roof", [], |r| r.get(0)).unwrap();
    let key = ddc_model::CONVERTED_FROM;
    let mark = format!("INSERT INTO prop(kind, ref, key, value, unit) VALUES ('roof', {roof}, '{key}', '1', '')");
    back.sql().execute(&mark, []).unwrap();
    let kept = back.roof(roof).unwrap();
    let mut s = CompSpec::at(b.level, b.ctype, 3.0, 4.0);
    s.host = CompHost::Roof { id: b.roof, plumb: None };
    b.m.add_component(&s).unwrap();
    import_ifc(&mut back, export_ifc(&b.m).unwrap().as_bytes()).unwrap();
    let hosts: Vec<CompHost> = back.components(None).unwrap().iter().map(|c| back.component(*c).unwrap().host).collect();
    assert_eq!(hosts, [CompHost::Roof { id: roof, plumb: None }]);
    assert_eq!(back.roof(roof).unwrap(), kept);
}

#[test]
fn a_file_without_roof_hosts_says_nothing_new() {
    let mut b = built();
    b.m.add_component(&CompSpec::at(b.level, b.ctype, 3.0, 4.0)).unwrap();
    let text = export_ifc(&b.m).unwrap();
    for word in ["'Tilt'", "'WorldTilt'", "'Plumb'"] {
        assert!(!text.contains(word), "{word}");
    }
}
