// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The built-in library under the `.ddcf` v2 format: every family upgrades to the same
//! semantics, the canonical print is stable.

use crate::components::{library, library_source, library_sources};
use ddc_geom::component::ddcf::{self, Meta};
use ddc_geom::component::{Family, Lod};
use std::collections::HashSet;

#[test]
fn set_uid_errors_without_a_uid_line() {
    use crate::components::set_uid;
    let with = "ddcf 2\nfamily A\nuid aaaaaaaa\n";
    let out = set_uid(with, "bbbbbbbb").unwrap();
    assert!(out.contains("uid bbbbbbbb") && !out.contains("aaaaaaaa"), "{out}");
    assert!(set_uid("family A\n", "bbbbbbbb").is_err());
}

fn volume(f: &Family) -> Option<f64> {
    let r = f.resolve(&[], &[]).ok()?;
    f.build(&r, Lod::Medium).ok().map(|b| b.volume)
}

/// The library text without its format header and v3 fields: the v1 form of the same family.
fn without_header(s: &str) -> String {
    s.lines()
        .filter(|l| {
            ![
                "ddcf ", "version ", "uid ", "kind ", "license ", "author ", "provenance ", "recipe ", "work ",
                "resource ",
            ]
            .iter()
            .any(|h| l.starts_with(h))
        })
        .map(|l| format!("{l}
"))
        .collect()
}

#[test]
fn every_library_family_is_found_by_its_name() {
    for f in library().unwrap() {
        let src = library_source(&f.name).unwrap_or_else(|| panic!("{}: no source", f.name));
        assert_eq!(Family::parse(src).unwrap().name, f.name);
    }
    assert!(library_source("No Such Family").is_none());
}

#[test]
fn ddcf_library_upgrades_with_same_semantics() {
    let srcs = library_sources();
    assert!(srcs.len() > 50, "{}", srcs.len());
    let mut uids = HashSet::new();
    for s in srcs {
        let mut lib = Family::parse(s).unwrap();
        assert_eq!(lib.meta.format, 3, "{}", lib.name);
        assert_eq!(lib.meta.version.map(|v| v.to_string()).as_deref(), Some("1.0.0"));
        assert!(uids.insert(lib.meta.uid.clone().unwrap()), "uid clash: {}", lib.name);
        let v1t = without_header(s);
        let v1 = Family::parse(&v1t).unwrap();
        assert_eq!(v1.meta.format, 1, "{}", v1.name);
        let up = ddcf::upgrade(&v1t).unwrap_or_else(|e| panic!("{}: {e}", v1.name));
        let mut v2 = ddcf::check(&up).unwrap_or_else(|e| panic!("{}: {e}
{up}", v1.name));
        assert_eq!(v2.meta.format, 2);
        v2.meta = Meta::default();
        lib.meta = Meta::default();
        lib.recipes.clear();
        assert_eq!(v2, v1, "{}", v1.name);
        assert_eq!(lib, v1, "{}", v1.name);
        assert_eq!(volume(&v2).map(f64::to_bits), volume(&v1).map(f64::to_bits), "{}", v1.name);
        assert_eq!(ddcf::upgrade(&up).unwrap(), up, "{}", v1.name);
        assert_eq!(ddcf::fmt(&up).unwrap(), up, "{}", v1.name);
    }
}

/// Every library family carries the standard data (families_standard 4.1, 4.2): header
/// `version`, `uid`, `kind` and the type data Description, Manufacturer, CostUnit and the
/// DIN 276 and Uniclass codes; uid is stable, derived from the family name.
#[test]
fn library_meta_complete() {
    use crate::components::LIBRARY;
    use ddc_geom::component::{ddcf::FamilyKind, Value};
    let declared = LIBRARY.lines().filter(|l| l.starts_with("family ")).count();
    let srcs = library_sources();
    assert!(declared > 0 && srcs.len() == declared, "{} sources, {declared} families", srcs.len());
    let mut bad = Vec::new();
    for s in srcs {
        let f = Family::parse(s).unwrap();
        let text = |n: &str| -> Option<String> {
            f.params.iter().find(|p| p.name == n && !p.instance).and_then(|p| match &p.default {
                Value::Text(t) if !t.trim().is_empty() => Some(t.clone()),
                _ => None,
            })
        };
        let mut why = Vec::new();
        if f.meta.format < 2 || f.meta.version.is_none() {
            why.push("version");
        }
        if f.meta.uid.as_deref() != Some(&ddcf::uid_for(&format!("ocd-library/{}", f.name))) {
            why.push("uid");
        }
        if f.meta.kind != Some(FamilyKind::Generic) {
            why.push("kind");
        }
        let desc = text("Description");
        if desc.as_deref().is_none_or(|d| d.ends_with('.') || !d.starts_with(f.name.as_str())) {
            why.push("Description");
        }
        if text("Manufacturer").is_none() {
            why.push("Manufacturer");
        }
        if !text("CostUnit").is_some_and(|u| ["pcs", "m", "m2", "m3", "kg"].contains(&u.as_str())) {
            why.push("CostUnit");
        }
        let din = text("Classification.DIN276");
        if !din.is_some_and(|c| {
            c.len() == 3 && c.bytes().all(|b| b.is_ascii_digit()) && "3456".contains(&c[..1])
        }) {
            why.push("Classification.DIN276");
        }
        let uni = text("Classification.Uniclass");
        let uni_ok = uni.is_some_and(|c| {
            let b = c.as_bytes();
            c.len() >= 5
                && (c.starts_with("Pr_") || c.starts_with("Ss_"))
                && b[3..5].iter().all(u8::is_ascii_digit)
        });
        if !uni_ok {
            why.push("Classification.Uniclass");
        }
        if !why.is_empty() {
            bad.push(format!("{}: {why:?}", f.name));
        }
    }
    assert!(bad.is_empty(), "{} of {declared} incomplete:
{}", bad.len(), bad.join("
"));
}

#[test]
fn ddcf_library_fmt_is_stable() {
    for s in library_sources() {
        let c = ddcf::fmt(s).unwrap();
        assert_eq!(ddcf::fmt(&c).unwrap(), c);
        assert_eq!(Family::parse(&c).unwrap(), Family::parse(s).unwrap());
        assert!(c.lines().all(|l| !l.trim().is_empty() && l == l.trim()));
    }
}

/// R1: an instance row holds its type, its placement and host links, and its own values; a
/// type row holds its family and values. No definition text or geometry lives on either.
#[test]
fn instance_row_has_only_type_and_values() {
    let m = crate::Model::open(":memory:").unwrap();
    let cols = |t: &str| -> Vec<String> {
        let mut st = m
            .db
            .prepare("SELECT name FROM pragma_table_info(?1) ORDER BY cid")
            .unwrap();
        let v: Vec<String> = st.query_map([t], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        v
    };
    let comp = [
        "id", "level", "ctype", "x", "y", "z", "rotation", "mirror", "host_wall", "host_slab",
        "host_ceiling", "vals", "tilt",
    ];
    let have = cols("comp");
    assert!(have.iter().all(|c| comp.contains(&c.as_str())), "{have:?}");
    assert!(["ctype", "vals"].iter().all(|c| have.iter().any(|h| h == c)), "{have:?}");
    assert_eq!(cols("comp_type"), ["id", "family", "name", "vals"]);
}

/// A project keeps one family per uid: a copy saved under a new name gets a fresh uid, the
/// original keeps its own.
#[test]
fn ddcf_family_copy_gets_fresh_uid() {
    let mut m = crate::Model::open(":memory:").unwrap();
    let a = "ddcf 2\nfamily A\nversion 1.0.0\nuid 0123456789abcdef\ncategory furniture\n\
             param W length type 1m\nextrude Box rect(0, 0, W, W) z(0, 1m)\n";
    let ia = m.load_family_def(a, false).unwrap().family;
    let ib = m.load_family_def(&a.replace("family A", "family B"), false).unwrap().family;
    assert_ne!(ia, ib);
    let uid = |id: i64| Family::parse(&m.family_def(id).unwrap()).unwrap().meta.uid.unwrap();
    let (ua, ub) = (uid(ia), uid(ib));
    assert_eq!(ua, "0123456789abcdef");
    assert_ne!(ub, ua);
    assert!(ddcf::uid_ok(&ub), "{ub}");
}

/// F2: every built-in family names its licence and origin, its recipes (if any) use known ids
/// and units, and no price sits in the file.
#[test]
fn library_rights_and_recipes_are_valid() {
    use ddc_geom::component::recipe::{audit, Status};
    let (mut bad, mut with_recipes) = (Vec::new(), 0);
    for s in library_sources() {
        let f = Family::parse(s).unwrap();
        for why in audit(&f) {
            bad.push(format!("{}: {why}", f.name));
        }
        if !f.recipes.is_empty() {
            with_recipes += 1;
            assert!(f.recipes.iter().all(|r| r.status == Status::Draft), "{}: only drafts ship", f.name);
        }
    }
    assert!(bad.is_empty(), "{} problems:\n{}", bad.len(), bad.join("\n"));
    assert_eq!(with_recipes, 3);
    let text = library_sources().join("\n").to_lowercase();
    for w in ["price", "currency", "\u{20ac}", "$"] {
        assert!(!text.contains(w), "'{w}' in the library text");
    }
}

/// A family with the wrong licence or without provenance is refused by the same check.
#[test]
fn library_audit_catches_a_bare_family() {
    use ddc_geom::component::recipe::audit;
    let src = library_sources()[0];
    let no_lic = src.replace("license AGPL-3.0-only\n", "");
    assert!(audit(&Family::parse(&no_lic).unwrap()).join(";").contains("no license"));
    let no_prov: String = src.lines().filter(|l| !l.starts_with("provenance ")).map(|l| format!("{l}\n")).collect();
    assert!(audit(&Family::parse(&no_prov).unwrap()).join(";").contains("no provenance"));
}

/// Doors, windows, kitchen, lighting and steel profiles: each group is present, every type of
/// every family builds at each detail level with a plan symbol, and openings cut their wall.
#[test]
fn library_covers_openings_kitchen_lighting_and_steel() {
    use ddc_geom::component::{Category, Hosting};
    let lib = library().unwrap();
    let groups: [(&str, &[&str]); 5] = [
        ("door", &["Single Swing Door", "Double Swing Door", "Sliding Door", "Pocket Door", "Folding Door", "Glazed Entrance Door"]),
        ("window", &["Casement Window 1 Light", "Casement Window 2 Lights", "Casement Window 3 Lights", "Tilt-Turn Window", "Fixed Window", "Sliding Window", "Awning Window", "Roof Window"]),
        ("kitchen", &["Kitchen Base Cabinet", "Kitchen Wall Cabinet", "Kitchen Tall Cabinet", "Kitchen Sink Unit", "Kitchen Cooktop", "Kitchen Oven Column", "Kitchen Fridge", "Kitchen Dishwasher", "Kitchen Island"]),
        ("lighting", &["Ceiling Panel Light", "Pendant Light", "Recessed Downlight", "Linear Light", "Wall Light", "Emergency Light"]),
        ("structural", &["Steel Beam IPE", "Steel Beam HEA", "Steel Beam HEB", "Steel Channel UPN", "Steel Angle", "Steel Rectangular Hollow Section", "Steel Circular Hollow Section"]),
    ];
    for (group, names) in groups {
        for &n in names {
            let f = lib.iter().find(|f| f.name == n).unwrap_or_else(|| panic!("{group}: no {n}"));
            if let Some(c) = Category::parse(group) {
                assert_eq!(f.category, c, "{n}");
            }
            let ifc = f.ifc.0.as_str();
            let want: &[&str] = match group {
                "door" => &["IfcDoor"],
                "window" => &["IfcWindow"],
                "lighting" => &["IfcLightFixture"],
                "structural" => &["IfcBeam", "IfcColumn", "IfcMember"],
                _ => &["IfcFurniture", "IfcElectricAppliance", "IfcSanitaryTerminal"],
            };
            assert!(want.contains(&ifc), "{n}: {ifc}");
            assert!(f.types.len() >= 4, "{n}: {} types", f.types.len());
            for t in &f.types {
                let r = f.resolve(&t.values, &[]).unwrap_or_else(|e| panic!("{n} {}: {e}", t.name));
                for lod in [Lod::Coarse, Lod::Medium, Lod::Fine] {
                    let b = f.build(&r, lod).unwrap_or_else(|e| panic!("{n} {}: {e}", t.name));
                    assert!(b.volume > 0.0 && b.mesh.volume() > 0.0 && !b.plan.is_empty(), "{n} {}", t.name);
                }
                if f.hosting == Hosting::Wall && matches!(group, "door" | "window") {
                    assert!(!f.void_meshes(&r, Lod::Medium).unwrap().is_empty(), "{n} {}: no opening", t.name);
                }
            }
        }
    }
    // steel sections carry nominal sizes from the standard series
    let ipe = lib.iter().find(|f| f.name == "Steel Beam IPE").unwrap();
    assert!(["IPE 100", "IPE 300", "IPE 600"].iter().all(|t| ipe.family_type(t).is_some()));
}
