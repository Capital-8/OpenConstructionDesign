// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Library wave 2 (ceilings, roof lights, stairs, railings, coverings, sanitary ware): every
//! family places on a host that suits it and exports an IFC type object and occurrences of
//! the class and predefined type its family names.

use super::{predefined_and_tail, type_class};
use ddc_model::{CompHost, CompSpec, Hosting, LayerSpec, Model, WallSpec};

const FAMILIES: &[&str] = &[
    "Ceiling Tile Grid", "Ceiling Cloud Panel", "Acoustic Baffle", "Ceiling Access Hatch",
    "Skylight Dome", "Skylight Flat Glass", "Roof Lantern",
    "Straight Stair", "Stair Landing", "Handrail Wall-Mounted",
    "Balustrade Post and Rail", "Balustrade Vertical Bars",
    "Raised Floor Panel", "Skirting Board", "Wall Cladding Panel",
    "Bidet", "Mixer Tap", "Double Washbasin", "Kitchen Sink Double Bowl", "Shower Head Rain",
    "Drinking Fountain", "Concealed Cistern Frame",
];

#[test]
fn library_wave2_families_place_and_export_as_ifc() {
    let mut m = Model::open(":memory:").unwrap();
    let l = m.add_level("L1", 0.0).unwrap();
    let lib = ddc_model::library().unwrap();
    let fams: Vec<_> = FAMILIES
        .iter()
        .map(|n| lib.iter().find(|f| f.name == *n).unwrap_or_else(|| panic!("no family {n}")))
        .collect();
    let wt = m.add_wall_type("w", &[LayerSpec { material: "brick".into(), thickness: 0.2 }]).unwrap();
    let wall = m
        .add_wall(&WallSpec {
            a: (0.0, 0.0),
            b: (4.0 * fams.len() as f64 + 4.0, 0.0),
            level: l,
            base_offset: 0.0,
            height: 3.0,
            wall_type: wt,
            offset0: None,
        })
        .unwrap();
    for (i, f) in fams.iter().enumerate() {
        let id = m.load_library_family(&f.name).unwrap();
        for (k, (ct, _)) in m.comp_types(id).unwrap().into_iter().enumerate() {
            let on_wall = f.hosting == Hosting::Wall;
            let mut spec = CompSpec::at(l, ct, 4.0 * i as f64 + 2.0, if on_wall { 0.0 } else { k as f64 });
            if on_wall {
                spec.host = CompHost::Wall(wall);
            }
            m.add_component(&spec).unwrap_or_else(|e| panic!("{} type {k}: {e}", f.name));
        }
    }
    let t = crate::ifc::export_ifc(&m).unwrap();
    for f in &fams {
        let (ty, _) = type_class(&f.ifc.0).unwrap_or_else(|| panic!("{}: no type class for {}", f.name, f.ifc.0));
        let line = t
            .lines()
            .find(|x| x.contains(&format!("={ty}(")) && x.contains(&format!("'{}", f.name)))
            .unwrap_or_else(|| panic!("{}: no {ty}", f.name));
        let pre = predefined_and_tail(ty, &f.ifc.1).0;
        assert!(line.contains(&pre), "{}: {line}", f.name);
        let occ = f.ifc.0.to_ascii_uppercase();
        assert!(t.lines().any(|x| x.contains(&format!("={occ}("))), "{}: no {occ} occurrence", f.name);
    }
}
