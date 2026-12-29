// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! In a window read right to left every block starts its lines on the right.

use std::path::Path;

/// These two place their lines by hand, mirrored or not.
const BY_HAND: [&str; 2] = ["ui/src/widgets/table.rs", "ui/src/widgets/ribbon.rs"];

fn scan(dir: &Path, bad: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).expect("a source folder") {
        let p = e.expect("an entry").path();
        if p.is_dir() {
            scan(&p, bad);
            continue;
        }
        let name = p.to_string_lossy().replace('\\', "/");
        // the layout checks draw egui's own blocks on purpose and name them
        if !name.ends_with(".rs") || name.contains("/layout_contract") || BY_HAND.iter().any(|f| name.ends_with(f)) {
            continue;
        }
        let text = std::fs::read_to_string(&p).expect("a source file");
        for (n, line) in text.lines().enumerate() {
            // egui's folding header lays itself in a `vertical`: `widgets::Collapsing` mirrors it
            let own = name.ends_with("widgets/collapsing.rs");
            let egui_fold = line.contains("CollapsingHeader::new(") || line.contains("ui.collapsing(");
            if (line.contains(".vertical(|") || egui_fold && !own) && !line.trim_start().starts_with("//") {
                bad.push(format!("{name}:{}", n + 1));
            }
        }
    }
}

#[test]
fn no_block_drops_the_side_its_window_starts_from() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut bad = vec![];
    for dir in ["app/src", "ui/src"] {
        scan(&crates.join(dir), &mut bad);
    }
    assert!(bad.is_empty(), "starts on the left in any window, use `widgets::column` or `widgets::Collapsing`: {bad:#?}");
}

#[test]
fn a_column_starts_on_the_side_its_window_starts_from() {
    for side in [egui::Align::Min, egui::Align::Max] {
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.with_layout(egui::Layout::top_down(side), |ui| {
                    let room = ui.max_rect();
                    let r = ddc_ui::widgets::column(ui, |ui| ui.label("x").rect).inner;
                    let gap = match side {
                        egui::Align::Max => room.right() - r.right(),
                        _ => r.left() - room.left(),
                    };
                    assert!(gap.abs() < 1.0, "{side:?}: {r:?} in {room:?}");
                });
            });
        });
    }
}

/// One frame of a folding section in a window that starts its lines on `side`.
fn fold(ctx: &egui::Context, side: egui::Align, events: Vec<egui::Event>) -> (egui::Rect, egui::Rect, Option<egui::Rect>) {
    let mut got = None;
    let input = egui::RawInput { events, ..Default::default() };
    let _ = ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.with_layout(egui::Layout::top_down(side), |ui| {
                let room = ui.max_rect();
                let r = ddc_ui::widgets::Collapsing::new("Details").show(ui, |ui| ui.label("x").rect);
                got = Some((room, r.header_response.rect, r.body_returned));
            });
        });
    });
    got.expect("a frame")
}

#[test]
fn a_folding_section_opens_on_the_side_its_window_starts_from() {
    for side in [egui::Align::Min, egui::Align::Max] {
        let ctx = egui::Context::default();
        ctx.style_mut(|s| s.animation_time = 0.0);
        let (room, head, body) = fold(&ctx, side, vec![]);
        assert!(body.is_none(), "{side:?}: closed at first");
        let gap = |r: egui::Rect| match side {
            egui::Align::Max => room.right() - r.right(),
            _ => r.left() - room.left(),
        };
        assert!(gap(head).abs() < 2.0, "{side:?}: {head:?} in {room:?}");
        assert!(head.top() - room.top() < 4.0, "{side:?}: the header leaves the top: {head:?} in {room:?}");
        let click = |pressed| egui::Event::PointerButton {
            pos: head.center(),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        fold(&ctx, side, vec![egui::Event::PointerMoved(head.center())]);
        fold(&ctx, side, vec![click(true)]);
        fold(&ctx, side, vec![click(false)]);
        let (_, _, body) = fold(&ctx, side, vec![]);
        let body = body.expect("a click opens it");
        assert!((0.0..40.0).contains(&gap(body)), "{side:?}: {body:?} in {room:?}");
    }
}
