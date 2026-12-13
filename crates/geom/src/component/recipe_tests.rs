// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use super::ddcf::{self, fmt, upgrade};
use super::recipe::{audit, ResKind, Status};
use super::Family;

const V3: &str = "ddcf 3
family Panel
version 1.0.0
uid 00c0ffee
license CC-BY-4.0
author \"Test Author\"
provenance \"own work\"
param Width length type 1m
param Height length type 2m
extrude Body rect(0, 0, Width, 0.1m) z(0, Height)
recipe \"Standard\" draft m2 Width * Height
work \"Standard\" src:W1 m2 1
resource \"Standard\" src:labour labour h 0.5
resource \"Standard\" src:M1 material pcs 2
recipe \"Second\" checked pcs 1
work \"Second\" src:W2 pcs 1
";

fn err(t: &str) -> String {
    Family::parse(t).unwrap_err().to_string()
}

#[test]
fn recipes_parse_and_print_canonical() {
    let f = Family::parse(V3).unwrap();
    assert_eq!(f.meta.format, 3);
    assert_eq!(f.meta.license.as_deref(), Some("CC-BY-4.0"));
    assert_eq!(f.meta.author.as_deref(), Some("Test Author"));
    assert_eq!(f.meta.provenance.as_deref(), Some("own work"));
    assert_eq!(f.recipes.len(), 2);
    let r = &f.recipes[0];
    assert_eq!((r.variant.as_str(), r.status, r.qty_unit.as_str()), ("Standard", Status::Draft, "m2"));
    assert_eq!(r.qty_base, "Width * Height");
    assert_eq!(r.works.len(), 1);
    assert_eq!(r.resources[0].kind, ResKind::Labour);
    assert_eq!(r.resources[1].qty_per_unit, 2.0);
    assert_eq!(f.recipes[1].status, Status::Checked);
    let c = fmt(V3).unwrap();
    assert_eq!(fmt(&c).unwrap(), c);
    assert_eq!(Family::parse(&c).unwrap(), f);
    // shuffled header order and spacing print the same text
    let loose = V3.replace("license CC-BY-4.0\nauthor \"Test Author\"\n", "author   \"Test Author\"\nlicense   CC-BY-4.0\n");
    assert_eq!(Family::parse(&loose).unwrap(), f);
    assert!(fmt(&loose).unwrap().contains("author \"Test Author\"
license CC-BY-4.0
"));
}

#[test]
fn v2_loads_unchanged_and_v3_without_fields_is_written_as_v2() {
    let v2 = "ddcf 2\nfamily A\nversion 1.0.0\nuid 00c0ffee\nparam W length type 1m\n";
    let f = Family::parse(v2).unwrap();
    assert_eq!(f.meta.format, 2);
    assert!(f.recipes.is_empty() && !f.uses_v3());
    assert_eq!(fmt(v2).unwrap(), v2);
    assert_eq!(upgrade(v2).unwrap(), v2);
    let v3 = v2.replace("ddcf 2", "ddcf 3");
    assert_eq!(Family::parse(&v3).unwrap().meta.format, 3);
    assert_eq!(fmt(&v3).unwrap(), v2);
    // a v1 text still upgrades to 2
    assert!(upgrade("family A\n").unwrap().starts_with("ddcf 2\n"));
    // with a v3 field the format stays 3
    let with = format!("{v3}license CC0-1.0\n");
    assert!(fmt(&with).unwrap().starts_with("ddcf 3\n"));
}

#[test]
fn v3_fields_need_the_v3_header() {
    for line in ["license CC0-1.0", "author \"A\"", "provenance \"P\""] {
        let m = err(&format!("ddcf 2\nfamily A\n{line}\n"));
        assert!(m.contains("'ddcf 3'"), "{m}");
    }
    let m = err("ddcf 2\nfamily A\nparam W length type 1m\nrecipe \"R\" draft pcs 1\n");
    assert!(m.contains("'ddcf 3'"), "{m}");
    let m = err("family A\nrecipe \"R\" draft pcs 1\n");
    assert!(m.contains("'ddcf 3'"), "{m}");
}

#[test]
fn recipe_errors_point_at_the_problem() {
    let head = "ddcf 3\nfamily A\nparam W length type 1m\n";
    let bad = |tail: &str| err(&format!("{head}{tail}"));
    assert!(bad("recipe R draft pcs 1\n").contains("quoted"));
    assert!(bad("recipe \"R\" final pcs 1\n").contains("draft or checked"));
    assert!(bad("recipe \"R\" draft bags 1\n").contains("unknown unit"));
    assert!(bad("recipe \"R\" draft pcs\n").contains("recipe"));
    assert!(bad("recipe \"R\" draft pcs Nope\n").contains("unknown name 'Nope'"));
    assert!(bad("recipe \"R\" draft pcs 1\nrecipe \"R\" draft pcs 1\n").contains("duplicate recipe"));
    assert!(bad("work \"R\" a:b pcs 1\n").contains("unknown recipe"));
    let r = "recipe \"R\" draft pcs 1\n";
    assert!(bad(&format!("{r}work \"R\" a:b pcs 0\n")).contains("above 0"));
    assert!(bad(&format!("{r}work \"R\" a:b pcs -1\n")).contains("above 0"));
    assert!(bad(&format!("{r}work \"R\" a:b pcs NaN\n")).contains("above 0"));
    assert!(bad(&format!("{r}work \"R\" a b pcs 1\n")).contains("work"));
    assert!(bad(&format!("{r}work \"R\" a:b pcs 1\nwork \"R\" a:b pcs 2\n")).contains("duplicate work"));
    assert!(bad(&format!("{r}resource \"R\" a:b tool h 1\n")).contains("labour, material or machine"));
    assert!(bad(&format!("{r}resource \"R\" a:b labour hours 1\n")).contains("unknown unit"));
    assert!(bad(&format!("{r}resource \"R\" a:b labour h 1\nresource \"R\" a:b labour h 1\n")).contains("duplicate resource"));
    assert!(err("ddcf 3\nfamily A\nlicense not ok\n").contains("license"));
    assert!(err("ddcf 3\nfamily A\nlicense CC0-1.0\nlicense CC0-1.0\n").contains("duplicate"));
    // the error carries line and column
    let e = ddcf::check(&format!("{head}{r}work \"R\" a:b pcs 0\n")).unwrap_err();
    assert_eq!(e.line, 5, "{e}");
}

#[test]
fn audit_names_what_is_missing() {
    let f = Family::parse(V3).unwrap();
    assert!(audit(&f).is_empty(), "{:?}", audit(&f));
    let bare = Family::parse("ddcf 3\nfamily A\n").unwrap();
    let a = audit(&bare).join(";");
    assert!(a.contains("no license") && a.contains("no provenance"), "{a}");
    let other = Family::parse(&V3.replace("CC-BY-4.0", "Proprietary")).unwrap();
    assert!(audit(&other).join(";").contains("Proprietary"));
    let price = Family::parse(&V3.replace("param Height", "param UnitPrice number type 5\nparam Height")).unwrap();
    assert!(audit(&price).join(";").contains("UnitPrice"));
    let empty = Family::parse(&V3.replace("work \"Second\" src:W2 pcs 1\n", "")).unwrap();
    assert!(audit(&empty).join(";").contains("has no work"));
    let mut money = f.clone();
    money.recipes[0].resources[1].id = "src:M1\u{20ac}".into();
    assert!(audit(&money).join(";").contains("price"));
    // CostUnit is a unit, not a price
    let unit = Family::parse(&V3.replace("param Height", "param CostUnit text type \"pcs\"\nparam Height")).unwrap();
    assert!(audit(&unit).is_empty(), "{:?}", audit(&unit));
}

#[test]
fn recipe_statements_are_named_for_patches() {
    let s = super::doc::stmts(V3);
    let name = |h: &str, n: usize| s.iter().filter(|x| x.head == h).nth(n).map(|x| x.name.clone()).unwrap();
    assert_eq!(name("recipe", 0), "Standard");
    assert_eq!(name("work", 0), "Standard/src:W1");
    assert_eq!(name("resource", 1), "Standard/src:M1");
}
