// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The "Boards" side of the Circuits window: every board with its load, phases and spare places,
//! which board feeds it, and its single-line diagram on a sheet.

use std::sync::Arc;

use ddc_model::{BoardRow, Boards, Model, SheetDef};
use ddc_ui::widgets::{self, Button, NumberField};
use egui::{self, RichText};

use super::{op, Act, CircuitEdit, Cx};
use crate::shell::drawing_kit::number_format;
use crate::ui_kit::GridExt as _;

/// Widths of the places field and of the two dropdowns, in rows.
const PLACES_W: f32 = 3.0;
const FEED_W: f32 = 8.0;
const SHEET_W: f32 = 10.0;

/// The sums of one revision and the sheets a diagram can go on.
pub(super) struct Sums {
    pub boards: Boards,
    pub sheets: Vec<(i64, SheetDef)>,
}

pub(super) fn sums(m: &Model) -> Result<Sums, ddc_model::Error> {
    Ok(Sums { boards: m.boards()?, sheets: m.sheets()? })
}

/// Loads the sums when the model changed, and only while this side is shown.
pub(super) fn refresh(w: &mut CircuitEdit, m: &Model, rev: u64) {
    if w.sums.as_ref().is_some_and(|c| c.0 == rev) {
        return;
    }
    match sums(m) {
        Ok(s) => w.sums = Some((rev, Arc::new(s))),
        Err(e) => w.msg = Some(crate::said(&e)),
    }
}

/// Top-left corner for a diagram on a sheet, mm from the sheet's lower left.
pub(crate) fn corner(s: &SheetDef) -> (f64, f64) {
    let (_, height) = ddc_io::sheets::paper_size(&s.paper, s.landscape).unwrap_or((420.0, 297.0));
    (30.0, height - 20.0)
}

fn board_name(b: &BoardRow) -> String {
    format!("{} #{}", b.name, b.id)
}

pub(super) fn show(ui: &mut egui::Ui, cx: &Cx, w: &mut CircuitEdit, acts: &mut Vec<Act>) {
    let (cat, th) = (cx.cat, cx.th);
    let Some((_, held)) = w.sums.clone() else { return };
    let muted = |t: String| RichText::new(t).color(th.sem().text_secondary);
    let rows = &held.boards.rows;
    if rows.is_empty() {
        crate::ui_kit::empty_note(ui, cat.t("ce.pick.no_board"), None);
        return;
    }
    ui.label(muted(cat.t("ce.board.hint")));
    if held.sheets.is_empty() {
        ui.label(muted(cat.t("ce.board.no_sheet")));
    } else {
        w.sheet = w.sheet.min(held.sheets.len() - 1);
        ui.horizontal(|ui| {
            let lbl = cat.t("ce.board.sheet");
            ui.label(muted(lbl.clone()));
            let names: Vec<String> = held.sheets.iter().map(|s| format!("{} {}", s.1.number, s.1.name)).collect();
            let items: Vec<&str> = names.iter().map(String::as_str).collect();
            let width = Some(th.d().row * SHEET_W);
            ddc_ui::widgets::field::in_row_named(&lbl, || widgets::dropdown(ui, th, "cb_sheet", &mut w.sheet, &items, width));
        });
    }
    if let Some(done) = &w.done {
        ui.label(done.as_str());
    }
    egui::ScrollArea::both().id_salt("cb_scroll").show(ui, |ui| {
        egui::Grid::new("cb_grid").striped(true).show_sided(ui, "cb_grid", |ui| {
            for key in ["ce.pick.board", "ce.board.circuits", "ce.board.places", "ce.board.spare", "ce.board.load"] {
                ui.label(muted(cat.t(key)));
            }
            for phase in ["L1, A", "L2, A", "L3, A"] {
                ui.label(muted(phase.into()));
            }
            ui.label(muted(cat.t("ce.board.fed")));
            ui.end_row();
            for b in rows {
                board_row(ui, cx, w, &held, b, acts);
                ui.end_row();
            }
            ui.strong(cat.t("ce.board.total"));
            for _ in 0..3 {
                ui.label("");
            }
            ui.strong(format!("{:.0}", held.boards.total));
            ui.end_row();
        });
    });
}

fn board_row(ui: &mut egui::Ui, cx: &Cx, w: &mut CircuitEdit, held: &Sums, b: &BoardRow, acts: &mut Vec<Act>) {
    let (cat, th) = (cx.cat, cx.th);
    let id = b.id;
    ui.label(board_name(b));
    ui.label(b.circuits.to_string());
    let stored = f64::from(b.places.unwrap_or(0));
    let mut places = stored;
    let lbl = cat.t("ce.board.places");
    ddc_ui::widgets::field::in_row_named(&lbl, || {
        NumberField::new(("cb_places", id), &mut places, number_format(cx.ru))
            .range(0.0, 1000.0)
            .width(th.d().row * PLACES_W)
            .show(ui, th)
    });
    if places != stored {
        let typed = (places >= 1.0).then_some(places.round() as u32);
        acts.push(op(move |m| m.set_board_places(id, typed)));
    }
    match b.spare() {
        Some(n) if n < 0 => ui.colored_label(th.sem().error, n.to_string()),
        Some(n) => ui.label(n.to_string()),
        None => ui.label("\u{2013}"),
    };
    ui.label(format!("{:.0}", b.load));
    for a in b.phases {
        ui.label(format!("{a:.1}"));
    }

    let others: Vec<&BoardRow> = held.boards.rows.iter().filter(|o| o.id != id).collect();
    let mut names = vec!["\u{2013}".to_string()];
    names.extend(others.iter().map(|o| board_name(o)));
    let items: Vec<&str> = names.iter().map(String::as_str).collect();
    let was = b.fed_by.and_then(|f| others.iter().position(|o| o.id == f.0)).map_or(0, |i| i + 1);
    let mut now = was;
    let lbl = format!("{} {}", cat.t("ce.board.fed"), board_name(b));
    let width = Some(th.d().row * FEED_W);
    ddc_ui::widgets::field::in_row_named(&lbl, || widgets::dropdown(ui, th, ("cb_fed", id), &mut now, &items, width));
    if now != was {
        let parent = now.checked_sub(1).map(|i| others[i].id);
        acts.push(op(move |m| m.feed_board(id, parent)));
    }

    if let Some((sheet, def)) = held.sheets.get(w.sheet) {
        if Button::secondary(&cat.t("ce.board.diagram")).show(ui, th).clicked() {
            let (sheet, at, title) = (*sheet, corner(def), cat.t("ce.board.sld_title"));
            let said = cat.t("ce.board.placed").replace("{board}", &board_name(b)).replace("{sheet}", &def.number);
            acts.push(Act::Place(op_fn(move |m| m.place_single_line(id, sheet, at, &title).map(|_| ())), said));
        }
    }
}

fn op_fn(f: impl Fn(&mut Model) -> Result<(), ddc_model::Error> + Send + Sync + 'static) -> crate::editor::OpFn {
    crate::editor::OpFn(Arc::new(f))
}
