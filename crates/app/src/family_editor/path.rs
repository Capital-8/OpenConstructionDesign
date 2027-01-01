// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The path of making a family, above the drawing: each step, what it holds, what is wrong.

use ddc_geom::component::rig::Verdict;
use ddc_ui::widgets::Button;
use ddc_ui::{Catalog, Theme};
use egui::{self, RichText};

use super::{Session, Tab};

/// Title key, the tab it opens and how many things it holds.
fn steps(s: &Session) -> [(&'static str, Tab, Option<usize>); 5] {
    let f = s.eval.family.as_ref();
    [
        ("fe.path.shape", Tab::Solids, f.map(|f| f.solids.len())),
        ("fe.path.sizes", Tab::Params, f.map(|f| f.params.len())),
        ("fe.path.types", Tab::Types, f.map(|f| f.types.len())),
        ("fe.path.connections", Tab::Connections, f.map(|f| f.connectors.len())),
        ("fe.path.check", Tab::Flex, None),
    ]
}

/// Why the family cannot be placed as it stands.
fn problems(cat: &Catalog, s: &Session) -> Vec<String> {
    let mut out = vec![];
    if let Some(e) = &s.eval.error {
        out.push(e.clone());
    }
    if s.eval.rig.as_ref().is_some_and(|g| g.verdict == Verdict::Conflict) {
        out.push(cat.t("fe.path.conflict"));
    }
    if s.eval.built.as_ref().is_some_and(|b| b.parts.is_empty()) {
        out.push(cat.t("fe.canvas.empty"));
    }
    out.extend(s.rules.broken.iter().map(|b| b.message().to_string()));
    out
}

pub(super) fn show(ui: &mut egui::Ui, th: &Theme, cat: &Catalog, s: &mut Session) {
    let wrong = problems(cat, s);
    ui.horizontal_wrapped(|ui| {
        for (n, (key, tab, count)) in steps(s).into_iter().enumerate() {
            let mut text = format!("{}. {}", n + 1, cat.t(key));
            if let Some(c) = count.filter(|c| *c > 0) {
                text = format!("{text} ({c})");
            }
            let check = count.is_none();
            if check && !wrong.is_empty() {
                text = format!("{text}: {}", wrong.len());
            }
            let on = s.view.body.is_none() && s.view.dim.is_none() && s.tab == tab;
            let button = if on { Button::secondary(&text) } else { Button::quiet(&text) };
            if button.show(ui, th).clicked() {
                s.tab = tab;
                s.view.body = None;
                s.view.dim = None;
            }
        }
    });
    // the reason stands where the problem is reported, not behind a hover
    if let Some(first) = wrong.first() {
        ui.label(RichText::new(first).color(th.c("error")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::start::{new_doc, Form as Start, Shape};
    use ddc_geom::component::doc::FamDoc;

    #[test]
    fn the_path_says_what_is_missing_and_counts_what_is_there() {
        let cat = Catalog::new(ddc_ui::Lang::En);
        let mut s = Session::new(new_doc(&Start::default(), "T", Shape::Empty), None);
        s.refresh();
        assert_eq!(problems(&cat, &s), [cat.t("fe.canvas.empty")]);
        let mut s = Session::new(new_doc(&Start::default(), "T", Shape::Box), None);
        s.refresh();
        assert!(problems(&cat, &s).is_empty(), "{:?}", problems(&cat, &s));
        assert_eq!(steps(&s)[0].2, Some(1));
        assert_eq!(steps(&s)[1].2, Some(3));
    }
}
