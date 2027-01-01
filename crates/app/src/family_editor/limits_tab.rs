// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! "Try the limits": the family at the smallest and largest value of every parameter, and where
//! it breaks.

use std::sync::atomic::Ordering::Relaxed;

use ddc_geom::component::limits::{self, Row, What};
use ddc_geom::component::{flex, Family, Value};
use ddc_ui::widgets::{self, Button, Cell, RowState, Table};
use ddc_ui::{Catalog, Theme};
use egui::{self, RichText};

use super::ahead::Job;
use super::tabs::{base_values, hint_text, picked_row, text_col, value_text};
use super::{words, Session};

#[derive(Default)]
pub struct Limits {
    /// The text the rows are about.
    text: String,
    job: Option<Job<Vec<Row>>>,
    total: usize,
    /// Types tried only with their own values.
    left: usize,
    pub rows: Vec<Row>,
    sel: Option<usize>,
}

impl Limits {
    fn start(&mut self, f: &Family, text: &str) {
        let (plan, left) = limits::plan(f);
        let f = f.clone();
        *self = Self { text: text.to_string(), total: plan.len(), left, ..Self::default() };
        self.job = Job::start("family-limits", move |done| limits::run(&f, &plan, |n| done.store(n, Relaxed)));
    }

    /// Takes the finished rows; rows of another text go.
    fn poll(&mut self, text: &str) {
        if self.text != text {
            *self = Self::default();
        }
        let Some(job) = &self.job else { return };
        match job.take() {
            Ok(None) => {}
            Ok(Some(rows)) => (self.rows, self.job) = (rows, None),
            Err(()) => *self = Self::default(),
        }
    }
}

fn tried(f: &Family, r: &Row) -> String {
    match &r.trial.what {
        What::AsIs => crate::tr("fe.limits.as_is", &[]),
        What::All { least: true } => crate::tr("fe.limits.least", &[]),
        What::All { least: false } => crate::tr("fe.limits.most", &[]),
        What::One { param, at } => {
            let kind = f.param(param).map(|p| p.kind);
            let v = match (at, kind) {
                (Value::Num(x), Some(k)) => words::value(k, *x),
                (v, k) => value_text(k.unwrap_or(ddc_geom::component::Kind::Text), v),
            };
            format!("{} = {v}", f.label(param))
        }
    }
}

pub(super) fn show(ui: &mut egui::Ui, th: &Theme, cat: &Catalog, s: &mut Session, f: &Family) {
    s.limits.poll(s.doc.text());
    if let Some(job) = &s.limits.job {
        let (n, all) = (job.done.load(Relaxed), s.limits.total.max(1));
        widgets::progress(ui, th, Some(n as f32 / all as f32), &format!("{n} / {all}"));
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        if Button::quiet(&cat.t("fe.name.cancel")).show(ui, th).clicked() {
            s.limits = Limits::default();
        }
        return;
    }
    let tip = cat.t("fe.limits.tip");
    if Button::primary(&cat.t("fe.limits.run")).show(ui, th).on_hover_text(tip).clicked() {
        s.limits.start(f, s.doc.text());
        ui.ctx().request_repaint();
        return;
    }
    if s.limits.rows.is_empty() {
        return;
    }
    let bad: Vec<&Row> = s.limits.rows.iter().filter(|r| r.failure.is_some()).collect();
    let (n, m) = (bad.len().to_string(), s.limits.rows.len().to_string());
    let (text, color) = match bad.is_empty() {
        true => (cat.tf("fe.limits.ok", &[("n", &m)]), "success"),
        false => (cat.tf("fe.limits.bad", &[("n", &n), ("m", &m)]), "error"),
    };
    ui.label(RichText::new(text).color(th.c(color)));
    if s.limits.left > 0 {
        hint_text(ui, th, &cat.tf("fe.limits.left", &[("n", &s.limits.left.to_string())]));
    }
    if bad.is_empty() {
        return;
    }
    let titles = ["fe.col.type", "fe.col.trial", "fe.limits.works", "fe.col.result"].map(|k| cat.t(k));
    let cols = [text_col(&titles[0]).fixed(110.0), text_col(&titles[1]), text_col(&titles[2]).fixed(96.0), text_col(&titles[3])];
    let sel = s.limits.sel;
    let mut sort = None;
    let out = Table::new("g11.fe.limits", &cols, bad.len()).max_height(240.0).show(
        ui,
        th,
        &mut sort,
        |r| if sel == Some(r) { RowState::Selected } else { RowState::Normal },
        |r, c| {
            let row = bad[r];
            match c {
                0 => Cell::text(row.trial.ty.clone().unwrap_or_else(|| "\u{2014}".into())),
                1 => Cell::text(tried(f, row)),
                2 => match (&row.trial.what, row.works) {
                    (What::One { param, .. }, Some(v)) => Cell::text(f.param(param).map_or(String::new(), |p| words::value(p.kind, v))),
                    _ => Cell::muted("\u{2014}"),
                },
                _ => {
                    let why = row.failure.as_ref().map(|e| words::failure(f, e)).unwrap_or_default();
                    Cell::text(why.clone()).with_tip(why)
                }
            }
        },
    );
    let Some(i) = picked_row(&out, sel, bad.len()) else { return };
    let trial = bad[i].trial.clone();
    s.limits.sel = Some(i);
    // the picture and the values of the row; another type is shown from the next frame on
    if trial.ty.is_some() && trial.ty != s.ty {
        s.ty = trial.ty.clone();
        s.refresh();
    }
    s.flex.last = Some(flex::try_values(f, &base_values(s, f), &trial.values));
    s.flex.show = true;
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddc_geom::component::doc::FamDoc;

    #[test]
    fn the_limits_are_tried_in_the_background_and_belong_to_one_text() {
        let text = "family T\nparam W length type 1m\nparam G length type 50mm\nextrude B rect(G, 0, W, 1m) z(0, 1m)\n";
        let mut s = Session::new(FamDoc::new(text), None);
        s.refresh();
        let f = s.eval.family.clone().unwrap();
        s.limits.start(&f, text);
        let start = web_time::Instant::now();
        while s.limits.job.is_some() && start.elapsed().as_secs() < 60 {
            s.limits.poll(text);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(s.limits.rows.len(), s.limits.total);
        assert!(s.limits.rows.iter().all(|r| r.failure.is_none()), "half and double of each keep the gap");
        crate::with_test_locale(ddc_ui::i18n::Lang::En, || {
            let seen: Vec<String> = s.limits.rows.iter().map(|r| tried(&f, r)).collect();
            assert!(seen.contains(&"W = 500 mm".to_string()) && seen.contains(&"G = 100 mm".to_string()), "{seen:?}");
        });
        s.limits.poll("family Other\n");
        assert!(s.limits.rows.is_empty(), "another text was not tried");
    }
}
