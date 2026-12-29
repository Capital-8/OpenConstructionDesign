// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Enter in a window goes through the kit (`primary_action`, `enter_left`, `enter_out`,
//! `enter_runs`), so that it waits for a refused number. A handler of its own stands here.

use std::path::{Path, PathBuf};

/// (file, reads of Enter, why it is not the kit's)
const OWN: &[(&str, usize, &str)] = &[
    ("ai/ui/chat.rs", 2, "sends the message"),
    ("ai/ui/consent.rs", 1, "a question without fields"),
    ("ai/ui/modes_view.rs", 1, "Ctrl+Enter, waits for the numbers itself"),
    ("ai/ui/plan_card.rs", 1, "a question without fields"),
    ("annot_text.rs", 1, "the text on the sheet"),
    ("comp_host_ui.rs", 1, "a pick bar on the canvas"),
    ("drafting_view.rs", 1, "opens the row of a list"),
    ("drawing/edit/grips.rs", 1, "the canvas"),
    ("grip.rs", 1, "the canvas"),
    ("imported_props.rs", 1, "ends the edit of its own row"),
    ("markup_tool.rs", 2, "the canvas"),
    ("modify_tools.rs", 1, "the tag field on the canvas"),
    ("params_multi.rs", 1, "ends the edit of its own row"),
    ("quick/mod.rs", 1, "the command search"),
    ("rebar_host_ui.rs", 2, "a pick bar on the canvas"),
    ("rebar_ui.rs", 1, "a pick bar on the canvas"),
    ("schedule/ui.rs", 1, "a table cell"),
    ("schedule/ui/cursor.rs", 2, "a table cell"),
    ("sheet_view/redline.rs", 1, "the canvas"),
    ("sheet_view/rev_cloud.rs", 1, "the canvas"),
    ("shell/browser.rs", 1, "opens the row of the tree"),
    ("shell/recover_win.rs", 1, "a question without fields"),
    ("shell/xlsx_win.rs", 1, "a table cell"),
    ("source_ui.rs", 1, "ends the edit of its own row"),
    ("tools/measure.rs", 1, "the canvas"),
    ("view_cmds.rs", 1, "opens the row of a list"),
    ("view_gfx_ui/mat_values_ui.rs", 1, "ends the edit of its own field"),
    ("wall_edit.rs", 1, "the size field on the canvas"),
];

const READS: [&str; 5] = ["key_pressed(", "consume_key(", "take_key(", "fresh_key(", " key("];

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// The source up to its test module.
fn code(s: &str) -> &str {
    let end = s.match_indices("#[cfg(test)]").find(|(at, _)| {
        let next = s[*at..].lines().nth(1).unwrap_or("");
        next.contains("mod ") && next.trim_end().ends_with('{')
    });
    end.map_or(s, |(at, _)| &s[..at])
}

fn reads(s: &str) -> usize {
    code(s).lines().filter(|l| l.contains("Key::Enter") && READS.iter().any(|r| l.contains(r))).count()
}

#[test]
fn enter_goes_through_the_kit() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![];
    walk(&src, &mut files);
    let mut bad = vec![];
    for f in files {
        let name = f.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        let kit = name.starts_with("ui_kit") || name == "enter_scan.rs";
        if kit || name.contains("test") || name.contains("shot") || name.starts_with("layout_") {
            continue;
        }
        let n = reads(&std::fs::read_to_string(&f).unwrap());
        let own = OWN.iter().find(|o| o.0 == name).map_or(0, |o| o.1);
        if n > own {
            bad.push(format!("{name}: {n} reads of Enter, {own} known"));
        }
    }
    assert!(bad.is_empty(), "use ui_kit::enter_left, enter_out or enter_runs:\n{}", bad.join("\n"));
    assert_eq!(reads("if ui.input(|i| i.key_pressed(egui::Key::Enter)) {}\n"), 1);
}
