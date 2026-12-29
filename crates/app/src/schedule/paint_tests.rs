// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Cell colours: which cells a rule fills, and that the view, sheets, the PDF and the book agree.

use super::*;
use crate::editor::Editor;
use crate::schedule::multi::{self, ColSpec, MultiDef};
use crate::schedule::{ui::View, views, Cat};
use ddc_io::sheets::Swatch;
use ddc_ui::i18n::Lang;

/// Four walls, 6 000 and 4 000 mm long twice.
fn room() -> Editor {
    let mut e = Editor::new_in_memory().unwrap();
    crate::schedule::test_room(&mut e);
    e
}

fn rule(key: &str, when: &str, tint: Tint, row: bool) -> Rule {
    Rule { key: key.into(), when: when.into(), tint, row, raw: None }
}

fn walls(columns: &[&str], format: Vec<Rule>) -> MultiDef {
    MultiDef {
        name: "Walls".into(),
        cats: vec![Cat::Walls],
        columns: columns.iter().map(|c| ColSpec::Param(c.to_string())).collect(),
        sort: Some(("len".into(), false)),
        totals: true,
        format,
        ..Default::default()
    }
}

#[test]
fn the_first_rule_that_fits_fills_the_cell_or_the_row() {
    let e = room();
    let mut tb = crate::schedule::build_in(&e, Cat::Walls, Lang::En);
    let at = |k: &str| tb.cols.iter().position(|c| c.key == k).unwrap();
    let cols = [at("id"), at("len")];
    let u = Units::Metric;
    let of = |f: &str| tb.rows.iter().position(|r| matches(&r.vals[cols[1]], tb.cols[cols[1]].kind, f, u)).unwrap();
    let (long, short) = (of(">5000"), of("<5000"));
    let got = |tb: &Table, i: usize| fills(tb, &tb.rows[i], &cols, u);
    assert!(got(&tb, long).is_empty(), "no rules, no colours");
    tb.format = vec![
        rule("len", ">5000", Tint::Red, false),
        rule("len", ">1000", Tint::Green, true),
        rule("len", " ", Tint::Blue, true),
        rule("p:999", "empty", Tint::Gray, true),
    ];
    assert_eq!(got(&tb, long), vec![(0, Tint::Green.rgb()), (1, Tint::Red.rgb())]);
    assert_eq!(got(&tb, short), vec![(0, Tint::Green.rgb()), (1, Tint::Green.rgb())]);
}

#[test]
fn stored_rules_come_back_the_same() {
    let r = vec![rule("len", ">5000", Tint::Red, false), rule("p:12", "empty", Tint::Yellow, true)];
    let stored = json!([
        { "col": "len", "when": ">5000", "color": "red" },
        { "col": "p:12", "when": "empty", "color": "yellow", "row": true },
    ]);
    assert_eq!(to_json(&r), stored);
    assert_eq!(from_json(&stored).unwrap(), r);
    let d = walls(&["len"], r);
    assert_eq!(MultiDef::from_json(&d.to_json()).unwrap(), d);
    // a view without rules is stored as before
    assert!(walls(&["len"], vec![]).to_json().get("format").is_none());
}

/// A rule of a later version, or a damaged one, goes back as it was read; what is no list of
/// rules leaves the whole schedule unread.
#[test]
fn a_rule_not_understood_is_stored_again_as_it_was() {
    let stored = json!([{ "col": "len", "when": ">1", "color": "pink" }, { "when": ">1" }, 7]);
    let r = from_json(&stored).unwrap();
    assert_eq!(to_json(&r), stored);
    assert_eq!((r[0].odd_tint(), r[0].tint, r[0].unread()), (Some("pink"), Tint::Gray, None));
    assert!(r[1].unread().is_some() && r[2].unread().is_some());
    let d = walls(&["len"], r);
    assert_eq!(MultiDef::from_json(&d.to_json()).unwrap(), d);
    let m = multi::build(&room(), &d, Lang::En);
    assert!(m.notes.is_empty(), "{:?}", m.notes);
    assert!(from_json(&json!({ "col": "len" })).is_err());
}

#[test]
fn the_table_keeps_the_rules_of_the_view_it_shows() {
    let mut e = room();
    let d = views::create(&mut e, walls(&["id", "len"], vec![rule("len", ">5000", Tint::Red, false)])).unwrap();
    let mut v = View::default();
    v.lang = Lang::En;
    v.apply_preset(&e, &views::preset_of_def(&d).unwrap());
    v.sync(&e);
    assert_eq!(v.tab_def(&d.name).unwrap().format, d.format, "saving the view again loses no rule");
}

#[test]
fn a_sheet_colours_the_same_cells_also_by_a_column_it_does_not_show() {
    let mut e = room();
    let d = views::create(&mut e, walls(&["id", "type"], vec![rule("len", ">5000", Tint::Orange, true)])).unwrap();
    let t = views::sheet_table(&e, &views::key(&d), Lang::En).unwrap();
    assert_eq!((t.header.len(), t.rows.len(), t.swatches.len()), (2, 5, 5));
    let full = Swatch::Cells(vec![(0, Tint::Orange.rgb()), (1, Tint::Orange.rgb())]);
    let none = Swatch::Cells(vec![]);
    assert_eq!(t.swatches, vec![full.clone(), full, none.clone(), none.clone(), none], "the total line has none");
    let m = multi::build(&e, &walls(&["id"], vec![rule("nope", ">1", Tint::Red, false)]), Lang::En);
    assert!(m.notes.iter().any(|n| n.contains("nope")), "{:?}", m.notes);
}

#[test]
fn the_book_and_the_pdf_carry_the_colours_and_the_book_reads_back_unchanged() {
    let e = room();
    let u = Units::Metric;
    let plain = multi::build(&e, &walls(&["type", "len"], vec![]), Lang::En);
    let m = multi::build(&e, &walls(&["type", "len"], vec![rule("len", ">5000", Tint::Red, false)]), Lang::En);
    let laid = multi::lay(&m, u);
    let p = std::env::temp_dir().join(format!("ddc_paint_{}.xlsx", std::process::id()));
    let styles = |m: &multi::Multi| {
        use std::io::Read;
        multi::export_xlsx(&e.model, m, &multi::lay(m, u), u, &p).unwrap();
        let mut z = zip::ZipArchive::new(std::fs::File::open(&p).unwrap()).unwrap();
        let mut s = String::new();
        z.by_name("xl/styles.xml").unwrap().read_to_string(&mut s).unwrap();
        s
    };
    assert!(!styles(&plain).contains("F8C8C4"));
    assert!(styles(&m).contains("F8C8C4"));
    let back = multi::import_file(&e, &m, u, &p).unwrap();
    assert_eq!((back.rows, back.preview.changes.len()), (4, 0));
    let _ = std::fs::remove_file(&p);
    let pdf = |m: &multi::Multi| crate::schedule::pdf_bytes(&m.table, &laid.ord, &laid.cols, u, &[], "Walls", Lang::En).unwrap().0;
    assert_ne!(pdf(&plain), pdf(&m));
}
