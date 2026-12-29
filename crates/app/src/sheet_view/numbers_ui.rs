// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Numbers of the ticked sheets by the project's pattern, opened from the sheet sets window:
//! what is wrong with the numbers now, the pattern, and old beside new before anything changes.

use super::*;
use crate::ui_kit::GridExt as _;
use ddc_model::{number_issues, number_key, NumberIssue, NumberPattern, NUMBER_MAX};
use ddc_ui::widgets;

const FIELD_W: f32 = 96.0;
const LIST_MAX_H: f32 = 200.0;

pub struct NumbersWin {
    ids: Vec<i64>,
    pub text: String,
    pub first: f64,
    pub step: f64,
    err: String,
}

impl NumbersWin {
    /// `ids`: the sheets to number, in order.
    pub fn new(ed: &Editor, ids: Vec<i64>) -> Self {
        let p = ed.model.sheet_number_pattern().ok().flatten().unwrap_or_default();
        Self { ids, text: p.text, first: f64::from(p.first), step: f64::from(p.step), err: String::new() }
    }

    /// The button pressed again: other sheets, the typed pattern stays.
    pub fn retake(&mut self, ids: Vec<i64>) {
        self.ids = ids;
        self.err.clear();
    }

    /// The pattern as typed, or the reason it is none.
    pub fn pattern(&self, ru: bool) -> Result<NumberPattern, String> {
        let whole = |v: f64| (v.fract() == 0.0 && (0.0..=f64::from(NUMBER_MAX)).contains(&v)).then_some(v as u32);
        let range = || msg(ru, "sheet_num.err.range", &[("max", &NUMBER_MAX.to_string())]);
        let (first, step) = whole(self.first).zip(whole(self.step)).ok_or_else(range)?;
        let p = NumberPattern { text: self.text.trim().to_string(), first, step };
        if !p.text_ok() {
            return Err(msg(ru, "sheet_num.err.pattern", &[("example", "A-###")]));
        }
        if p.range_ok() { Ok(p) } else { Err(range()) }
    }

    /// Old and new number of every sheet, or why they cannot be given.
    pub fn plan(&self, ed: &Editor, ru: bool) -> Result<Vec<(String, String)>, String> {
        let p = self.pattern(ru)?;
        let all = ed.model.sheets().map_err(|e| err_text(ru, &e))?;
        let mut out = vec![];
        for (i, id) in self.ids.iter().enumerate() {
            let (Some((_, s)), Some(new)) = (all.iter().find(|x| x.0 == *id), p.number(i)) else { continue };
            if let Some((_, o)) = all.iter().find(|x| !self.ids.contains(&x.0) && number_key(&x.1.number) == number_key(&new)) {
                return Err(msg(ru, "sheets.err.number_taken", &[("number", &o.number), ("name", &o.name)]));
            }
            out.push((s.number.clone(), new));
        }
        if out.is_empty() { Err(msg(ru, "sheet_num.none", &[])) } else { Ok(out) }
    }
}

/// The words of what is wrong with the project's sheet numbers.
pub fn issue_words(ed: &Editor, ru: bool) -> Vec<String> {
    let p = ed.model.sheet_number_pattern().ok().flatten();
    let all = ed.model.sheets().unwrap_or_default();
    let words = |i: NumberIssue| match i {
        NumberIssue::Twice { number, a, b } => msg(ru, "sheet_num.twice", &[("number", &number), ("a", &a), ("b", &b)]),
        NumberIssue::Gap { from, to, missing } => {
            msg(ru, "sheet_num.gap", &[("from", &from), ("to", &to), ("n", &missing.to_string())])
        }
        NumberIssue::Off { number } => {
            msg(ru, "sheet_num.off", &[("number", &number), ("pattern", p.as_ref().map_or("", |p| p.text.as_str()))])
        }
    };
    number_issues(&all, p.as_ref()).into_iter().map(words).collect()
}

/// Gives the sheets their numbers and keeps the pattern: one undo step.
pub fn apply(ed: &mut Editor, ru: bool, w: &NumbersWin) -> Result<(), String> {
    w.plan(ed, ru)?;
    let (ids, p) = (w.ids.clone(), w.pattern(ru)?);
    op_in(ed, ru, move |m| m.number_sheets_by(&ids, &p))
}

/// False when it closes.
pub(super) fn window(ctx: &egui::Context, ed: &mut Editor, ru: bool, w: &mut NumbersWin) -> bool {
    let (mut keep, mut open, mut go) = (true, true, false);
    let title = msg(ru, "sheet_num.title", &[]);
    kit::Dialog::new("sheet_numbers", title, kit::DialogSize::Form).open(&mut open).show(ctx, |ui| {
        let th = ddc_ui::theme::of(ui.ctx());
        let found = issue_words(ed, ru);
        if found.is_empty() {
            ui.label(RichText::new(msg(ru, "sheet_num.fine", &[])).color(th.sem().text_secondary));
        }
        egui::ScrollArea::vertical().id_salt("sheet_num.issues").max_height(LIST_MAX_H / 2.0).show(ui, |ui| {
            for t in &found {
                kit::warn_note(ui, t.as_str());
            }
        });
        ui.add_space(space::SM);
        let fmt = widgets::NumberFormat::for_lang(crate::flag_lang(ru));
        let name = msg(ru, "sheet_num.pattern", &[]);
        let mut changed = false;
        widgets::form::field_row(ui, &th, &name, kit::ROW_LABEL_W, |ui, lid| {
            let r = widgets::TextField::new(&mut w.text).id_salt("sheet_num.pattern").labelled_by(lid, &name).show(ui, &th).response;
            changed |= r.changed();
            r.on_hover_text(msg(ru, "sheet_num.err.pattern", &[("example", "A-###")]));
        });
        for (key, v) in [("sheet_num.first", &mut w.first), ("sheet_num.step", &mut w.step)] {
            let name = msg(ru, key, &[]);
            let was = *v;
            widgets::form::field_row(ui, &th, &name, kit::ROW_LABEL_W, |ui, lid| {
                widgets::NumberField::new(key, &mut *v, fmt).labelled_by(lid, &name).width(FIELD_W).show(ui, &th);
            });
            changed |= *v != was;
        }
        if changed {
            w.err.clear();
        }
        ui.add_space(space::SM);
        let plan = w.plan(ed, ru);
        match &plan {
            Ok(rows) => {
                egui::ScrollArea::vertical().id_salt("sheet_num.list").max_height(LIST_MAX_H).show(ui, |ui| {
                    egui::Grid::new("sheet_num.grid").striped(true).spacing([space::LG, space::XS]).show_sided(ui, "sheet_num.grid", |ui| {
                        ui.strong(msg(ru, "sheet_num.now", &[]));
                        ui.strong(msg(ru, "sheet_num.new", &[]));
                        ui.end_row();
                        for (a, b) in rows {
                            ui.label(a);
                            ui.label(b);
                            ui.end_row();
                        }
                    });
                });
            }
            Err(e) => kit::error_note(ui, e),
        }
        if !w.err.is_empty() {
            kit::error_note(ui, &w.err);
        }
        kit::dialog_footer(ui, |ui| {
            let why = plan.as_ref().err().map(String::as_str);
            go = kit::primary_action(ui, msg(ru, "sheet_num.apply", &[]), why);
            if kit::cancel_button(ui, tr(ru, "shv.close")).clicked() {
                keep = false;
            }
        });
    });
    if go {
        match apply(ed, ru, w) {
            Ok(()) => keep = false,
            Err(e) => w.err = e,
        }
    }
    keep && open
}
