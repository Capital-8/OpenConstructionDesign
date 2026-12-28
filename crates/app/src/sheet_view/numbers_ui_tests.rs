// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Sheet numbers and DWG layers from their windows: refusals in words, one undo step each.
use super::*;

fn numbers(ed: &Editor) -> Vec<String> {
    ed.model.sheets().unwrap().into_iter().map(|s| s.1.number).collect()
}

#[test]
fn ticked_sheets_get_the_pattern_in_one_undo_step() {
    let mut ed = Editor::new_in_memory().unwrap();
    let ids: Vec<i64> = ["1", "2", "B-002"].iter().map(|n| ed.model.add_sheet(&SheetDef::new(n, "Plan")).unwrap()).collect();
    let mut w = NumbersWin::new(&ed, ids[..2].to_vec());
    w.text = "B".into();
    assert!(w.plan(&ed, false).unwrap_err().contains("A-###"));
    (w.text, w.first) = ("B-###".into(), 1.0);
    assert!(w.plan(&ed, false).unwrap_err().contains("B-002"), "another sheet has it");
    assert!(numbers_ui::apply(&mut ed, false, &w).is_err());
    assert_eq!(numbers(&ed), ["1", "2", "B-002"]);
    w.first = 10.0;
    numbers_ui::apply(&mut ed, false, &w).unwrap();
    assert_eq!(numbers(&ed), ["B-010", "B-011", "B-002"]);
    let words = numbers_ui::issue_words(&ed, false);
    assert!(words.len() == 1 && words[0].contains("B-002") && words[0].contains('7'), "{words:?}");
    ed.undo();
    assert_eq!(numbers(&ed), ["1", "2", "B-002"]);
    assert_eq!(ed.model.sheet_number_pattern().unwrap(), None);
}

#[test]
fn a_layer_table_is_saved_in_one_undo_step() {
    let mut ed = Editor::new_in_memory().unwrap();
    let mut w = LayersWin::new(&ed);
    w.table.rows[2].name = "Walls".into();
    layers_ui::save(&mut ed, false, &w.table).unwrap();
    assert_eq!(LayersWin::new(&ed).table, w.table);
    w.table.rows[2].name = "a/b".into();
    assert!(!layers_ui::issue_text(false, &w.table.issues()[0]).starts_with("dwg_layers."));
    assert!(layers_ui::save(&mut ed, false, &w.table).is_err());
    ed.undo();
    assert_eq!(io::dwg_layers(&ed.model).unwrap(), None);
}
