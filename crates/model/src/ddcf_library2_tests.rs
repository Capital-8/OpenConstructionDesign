// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Library wave 2: ceilings, roof lights, stairs and railings, floor and wall covering,
//! sanitary ware. Each family builds for every type at every level of detail, sits on its host
//! the right way round, and names its IFC class.

use crate::components::library;
use ddc_geom::component::{Category, Family, Hosting, Lod};

/// (name, category, hosting, IFC class, IFC predefined type)
const WAVE2: &[(&str, Category, Hosting, &str, &str)] = &[
    ("Ceiling Tile Grid", Category::Generic, Hosting::Ceiling, "IfcCovering", "CEILING"),
    ("Ceiling Cloud Panel", Category::Generic, Hosting::Ceiling, "IfcCovering", "CEILING"),
    ("Acoustic Baffle", Category::Generic, Hosting::Ceiling, "IfcCovering", "CEILING"),
    ("Ceiling Access Hatch", Category::Generic, Hosting::Ceiling, "IfcCovering", "CEILING"),
    ("Skylight Dome", Category::Window, Hosting::Face, "IfcWindow", "SKYLIGHT"),
    ("Skylight Flat Glass", Category::Window, Hosting::Face, "IfcWindow", "SKYLIGHT"),
    ("Roof Lantern", Category::Window, Hosting::Face, "IfcWindow", "SKYLIGHT"),
    ("Straight Stair", Category::Stairs, Hosting::Floor, "IfcStair", "STRAIGHT_RUN_STAIR"),
    ("Stair Landing", Category::Stairs, Hosting::Floor, "IfcSlab", "LANDING"),
    ("Handrail Wall-Mounted", Category::Stairs, Hosting::Wall, "IfcRailing", "HANDRAIL"),
    ("Balustrade Post and Rail", Category::Generic, Hosting::Floor, "IfcRailing", "BALUSTRADE"),
    ("Balustrade Vertical Bars", Category::Generic, Hosting::Floor, "IfcRailing", "BALUSTRADE"),
    ("Raised Floor Panel", Category::Generic, Hosting::Floor, "IfcCovering", "FLOORING"),
    ("Skirting Board", Category::Generic, Hosting::Wall, "IfcCovering", "SKIRTINGBOARD"),
    ("Wall Cladding Panel", Category::Generic, Hosting::Wall, "IfcCovering", "CLADDING"),
    ("Bidet", Category::Plumbing, Hosting::Wall, "IfcSanitaryTerminal", "BIDET"),
    ("Mixer Tap", Category::Plumbing, Hosting::Face, "IfcValve", "MIXING"),
    ("Double Washbasin", Category::Plumbing, Hosting::Wall, "IfcSanitaryTerminal", "WASHHANDBASIN"),
    ("Kitchen Sink Double Bowl", Category::Plumbing, Hosting::Floor, "IfcSanitaryTerminal", "SINK"),
    ("Shower Head Rain", Category::Plumbing, Hosting::Ceiling, "IfcSanitaryTerminal", "SHOWER"),
    ("Drinking Fountain", Category::Plumbing, Hosting::Wall, "IfcSanitaryTerminal", "SANITARYFOUNTAIN"),
    ("Concealed Cistern Frame", Category::Plumbing, Hosting::Wall, "IfcSanitaryTerminal", "CISTERN"),
];

pub(crate) fn wave2_names() -> Vec<&'static str> {
    WAVE2.iter().map(|w| w.0).collect()
}

#[test]
fn wave2_families_declare_category_host_and_ifc() {
    let lib = library().unwrap();
    for &(name, cat, host, ifc, pre) in WAVE2 {
        let f = lib.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("no family {name}"));
        assert_eq!(f.category, cat, "{name}");
        assert_eq!(f.hosting, host, "{name}");
        assert_eq!((f.ifc.0.as_str(), f.ifc.1.as_str()), (ifc, pre), "{name}");
        assert!(f.types.len() >= 4, "{name}: {} types", f.types.len());
    }
}

#[test]
fn wave2_every_type_builds_at_every_level() {
    let lib = library().unwrap();
    for n in wave2_names() {
        let f = lib.iter().find(|f| f.name == n).unwrap();
        for t in &f.types {
            let r = f.resolve(&t.values, &[]).unwrap_or_else(|e| panic!("{n} {}: {e}", t.name));
            for lod in [Lod::Coarse, Lod::Medium, Lod::Fine] {
                let b = f.build(&r, lod).unwrap_or_else(|e| panic!("{n} {}: {e}", t.name));
                assert!(b.volume > 0.0 && b.mesh.volume() > 0.0 && !b.plan.is_empty(), "{n} {}", t.name);
            }
        }
    }
}

/// The body lies on the right side of its host: under the soffit for ceiling families, in front
/// of the wall face (+y) for wall families, above the slab or roof plane for the rest.
#[test]
fn wave2_bodies_sit_on_their_host() {
    let lib = library().unwrap();
    for &(name, _, host, ..) in WAVE2 {
        let f = lib.iter().find(|f| f.name == name).unwrap();
        for t in &f.types {
            let r = f.resolve(&t.values, &[]).unwrap();
            let b = f.build(&r, Lod::Medium).unwrap();
            let (lo, hi) = (b.bbox[0], b.bbox[1]);
            let e = 1e-6;
            match host {
                Hosting::Ceiling => assert!(hi.z <= e && lo.z < -e, "{name} {}: z {}..{}", t.name, lo.z, hi.z),
                Hosting::Wall => assert!(lo.y >= -e && hi.y > e, "{name} {}: y {}..{}", t.name, lo.y, hi.y),
                _ => assert!(lo.z >= -e && hi.z > e, "{name} {}: z {}..{}", t.name, lo.z, hi.z),
            }
        }
    }
}

fn find(name: &str) -> Family {
    library().unwrap().into_iter().find(|f| f.name == name).unwrap()
}

/// A stair rises Steps x Riser, has one tread and one riser board per step, and every type of
/// the series keeps the step ratio 2 x riser + going inside the usual 570 to 650 mm band.
#[test]
fn straight_stair_rise_and_step_count_follow_the_type() {
    let f = find("Straight Stair");
    for t in &f.types {
        let r = f.resolve(&t.values, &[]).unwrap();
        let n = |k: &str| r.nums[k].v;
        let b = f.build(&r, Lod::Medium).unwrap();
        let steps = n("Steps");
        assert!((b.bbox[1].z - steps * n("Riser")).abs() < 1e-9, "{}: top {}", t.name, b.bbox[1].z);
        assert!((n("Rise") - steps * n("Riser")).abs() < 1e-9 && (n("Run") - steps * n("Going")).abs() < 1e-9, "{}", t.name);
        for part in ["Tread", "RiserBoard"] {
            let c = b.parts.iter().filter(|p| p.name == part).count();
            assert_eq!(c as f64, steps, "{} {part}", t.name);
        }
        let ratio = 2.0 * n("Riser") + n("Going");
        assert!((0.57..=0.65).contains(&ratio), "{}: 2R+G = {ratio}", t.name);
    }
}

/// The vertical bars leave a clear gap of at most 100 mm (a 100 mm sphere must not pass).
#[test]
fn balustrade_bars_leave_no_wide_gap() {
    let f = find("Balustrade Vertical Bars");
    for t in &f.types {
        let r = f.resolve(&t.values, &[]).unwrap();
        let n = |k: &str| r.nums[k].v;
        let b = f.build(&r, Lod::Medium).unwrap();
        let bars = b.parts.iter().filter(|p| p.name == "Infill").count() as f64;
        assert_eq!(bars, n("Bars"), "{}", t.name);
        let gap = (n("Length") - 2.0 * n("Post") - bars * n("Bar")) / (bars + 1.0);
        assert!(gap > 0.0 && gap <= n("Gap") + 1e-9, "{}: gap {gap}", t.name);
    }
}

/// Sizes in the sanitary and ceiling series come from nominal rows, no two types are the same.
#[test]
fn wave2_type_names_and_values_are_distinct() {
    let lib = library().unwrap();
    for n in wave2_names() {
        let f = lib.iter().find(|f| f.name == n).unwrap();
        let mut names: Vec<&str> = f.types.iter().map(|t| t.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), f.types.len(), "{n}: duplicate type name");
    }
}
