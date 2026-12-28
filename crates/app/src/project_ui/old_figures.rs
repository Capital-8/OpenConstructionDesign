// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The line under a project whose figures another version computed or a later one saved, and the
//! list of what the recompute that replaced old figures changed.

use std::sync::Arc;

use ddc_model::{Model, QtyChange, QtyMeasure, Refigured};
use ddc_ui::Catalog;

use super::{message, primary, right_to_left};
use crate::editor::OpFn;
use crate::shell::EditorApp;
use crate::units::DecimalMark;

/// The list on screen; closed until asked for.
pub(super) struct Said {
    done: Refigured,
    listed: bool,
}

thread_local! {
    static RECALC: OpFn = OpFn(Arc::new(|m: &mut Model| m.recalculate()));
}

/// Whether a history step is the recalculation: it has a title of its own.
pub(crate) fn is_recalc(f: &OpFn) -> bool {
    RECALC.with(|r| std::ptr::addr_eq(Arc::as_ptr(&r.0), Arc::as_ptr(&f.0)))
}

fn recalculate(a: &mut EditorApp) {
    let op = RECALC.with(OpFn::clone);
    crate::ai::apply_job::start_op(
        &mut a.ed,
        "job.stage.requant",
        op,
        Box::new(|ed, r| {
            if let Err(e) = r {
                ed.status = Some(e.to_string());
            }
        }),
    );
}

/// Layout probe seam: the list of changed figures, opened on `first`; whether it is still shown.
#[cfg(test)]
pub(crate) fn layout_figures(a: &mut EditorApp, ctx: &egui::Context, first: bool, listed: bool) -> bool {
    if first {
        let change = |kind: &str, id, measure, old, new| QtyChange { kind: kind.into(), id, measure, old, new };
        let changes = vec![
            change("wall", 1204, QtyMeasure::Area, 12.4, 12.9),
            change("wall", 1204, QtyMeasure::Volume, 3.72, 3.87),
            change("room", 87, QtyMeasure::Perimeter, 18.25, 18.4),
        ];
        let done = Refigured { changes, moved: vec![("stair".into(), 9)] };
        a.project_ui.figures = Some(Said { done, listed });
    }
    if let Some(said) = a.project_ui.figures.take() {
        window(a, ctx, said);
    }
    a.project_ui.figures.is_some()
}

pub(super) fn frame(a: &mut EditorApp, ctx: &egui::Context) {
    let old = a.ed.model.old_figures();
    crate::file_pick::set_old_figures(old);
    if let Some(done) = a.ed.model.take_refigured().filter(|d| !d.changes.is_empty() || !d.moved.is_empty()) {
        a.project_ui.figures = Some(Said { done, listed: false });
    }
    if let Some(said) = a.project_ui.figures.take() {
        window(a, ctx, said);
    }
    let newer = a.ed.model.newer_file();
    // nothing is said while the check of a model just opened may still find the figures right
    if (!old || a.ed.model.derived_awaits()) && !newer {
        return;
    }
    if line(ctx, &a.sh.cat, newer) {
        recalculate(a);
    }
}

/// The bar itself; true when the recalculation was asked for.
fn line(ctx: &egui::Context, c: &Catalog, newer: bool) -> bool {
    let text = c.t(if newer { "requant.newer" } else { "requant.old.warn" });
    let mut go = false;
    egui::Area::new(egui::Id::new("f1.figures_line"))
        .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -40.0])
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                // the button has a line of its own: beside a long sentence it was cut
                ui.set_max_width((ctx.screen_rect().width() - 32.0).min(560.0));
                ui.vertical_centered(|ui| {
                    ui.label(text);
                    go = !newer && crate::ui_kit::secondary_button(ui, c.t("requant.recalc")).clicked();
                });
            });
        });
    go
}

/// Element kinds that have a name in the history.
const NAMED: [&str; 12] =
    ["wall", "room", "slab", "roof", "ceiling", "col", "beam", "stair", "railing", "comp", "mass", "member"];

fn kind_name(c: &Catalog, kind: &str) -> String {
    let kind = if NAMED.contains(&kind) { kind } else { "other" };
    c.t(&format!("history.kind.{kind}"))
}

fn row_text(c: &Catalog, q: &QtyChange) -> String {
    let u = crate::units::active_units();
    let value = |v: f64| match q.measure {
        QtyMeasure::Area | QtyMeasure::Surface => crate::units::fmt_area_in(v, u),
        QtyMeasure::Volume => crate::units::fmt_volume_in(v, u),
        QtyMeasure::Length | QtyMeasure::Perimeter => crate::ui_kit::len_text(v, u, DecimalMark::for_lang(c.lang)),
        QtyMeasure::Count => format!("{v:.0}"),
    };
    let measure = c.t(match q.measure {
        QtyMeasure::Area => "requant.area",
        QtyMeasure::Volume => "requant.volume",
        QtyMeasure::Length => "requant.length",
        QtyMeasure::Surface => "requant.surface",
        QtyMeasure::Perimeter => "requant.perimeter",
        QtyMeasure::Count => "requant.count",
    });
    format!("{} {}, {measure}: {} \u{2192} {}", kind_name(c, &q.kind), q.id, value(q.old), value(q.new))
}

fn window(a: &mut EditorApp, ctx: &egui::Context, mut r: Said) {
    let c = &a.sh.cat;
    let th = &a.sh.theme;
    let mut keep = true;
    let mut show = None;
    let enter = ctx.input(|i| i.key_pressed(egui::Key::Enter));
    let resp = crate::ui_kit::dialog::modal_dialog("f1.requant", ctx, |ui| {
        let (n, moved) = (r.done.changes.len(), r.done.moved.len());
        let mut line = if n > 0 { c.plural("requant.line", n as u64) } else { String::new() };
        if moved > 0 {
            line = format!("{line} {}", c.tf("requant.moved", &[("n", &moved.to_string())]));
        }
        message(ui, th, &c.t("requant.title"), line.trim());
        if r.listed {
            let h = ui.spacing().interact_size.y;
            egui::ScrollArea::vertical().max_height(320.0).show_rows(ui, h, moved + n, |ui, rows| {
                for i in rows {
                    let (text, el) = match r.done.moved.get(i) {
                        Some((t, id)) => (format!("{} {id}", kind_name(c, t)), (t.clone(), *id)),
                        None => {
                            let q = &r.done.changes[i - moved];
                            (row_text(c, q), (q.kind.clone(), q.id))
                        }
                    };
                    if ui.add(egui::Button::selectable(false, text).truncate()).clicked() {
                        show = Some(el);
                    }
                }
            });
        }
        right_to_left(ui, |ui| {
            if primary(ui, th, c.t("project.btn.ok")).clicked() || enter {
                keep = false;
            }
            if !r.listed && crate::ui_kit::secondary_button(ui, c.t("requant.show")).clicked() {
                r.listed = true;
            }
        });
    });
    if let Some(el) = show {
        crate::erp_panel::show_elements(a, &[el]);
    } else if keep && !resp.should_close() {
        a.project_ui.figures = Some(r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddc_ui::Lang;

    fn texts(shape: &egui::Shape, out: &mut Vec<(String, bool, egui::Rect)>) {
        match shape {
            egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
            egui::Shape::Text(t) => out.push((t.galley.job.text.clone(), t.galley.elided, t.visual_bounding_rect())),
            _ => {}
        }
    }

    #[test]
    fn the_recalculate_button_is_whole_in_every_language() {
        for &lang in Lang::ALL {
            let c = Catalog::new(lang);
            let label = c.t("requant.recalc");
            for (w, h) in [(800.0, 520.0), (1366.0, 768.0), (1440.0, 900.0)] {
                let (ctx, mut th) = crate::layout_contract::driven_ctx();
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
                let mut seen = vec![];
                for _ in 0..4 {
                    let raw = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                    let out = ctx.run(raw, |ctx| {
                        let _ = th.apply(ctx);
                        line(ctx, &c, false);
                    });
                    seen.clear();
                    // what the frame and the screen leave visible of each text
                    for s in &out.shapes {
                        let from = seen.len();
                        texts(&s.shape, &mut seen);
                        let shown = s.clip_rect.intersect(screen);
                        seen[from..].iter_mut().for_each(|t| t.1 |= !shown.expand(0.5).contains_rect(t.2));
                    }
                }
                // right-to-left text reaches the galley already shaped and reordered
                let drawn = if ddc_ui::rtl::contains_rtl(&label) {
                    ddc_ui::rtl::reorder_line(&ddc_ui::rtl::shape_arabic(&label), true)
                } else {
                    label.to_string()
                };
                // Hebrew lines also carry an invisible mark at each end
                let found = seen.iter().find(|t| t.0 == label || t.0.trim_matches('\u{2063}') == drawn);
                assert!(
                    found.is_some_and(|t| !t.1),
                    "{lang:?} {w}x{h}: {label:?} cut or missing: {seen:?}"
                );
            }
        }
    }
}
