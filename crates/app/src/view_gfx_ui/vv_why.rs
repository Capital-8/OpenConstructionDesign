// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Head of the visibility window: what the view hides and why the selected element looks as it
//! does, each hiding reason with the button that lifts it.

use ddc_model::{HideCause, LookCause, ViewFilterSpec, ViewKey};
use ddc_ui::widgets::Button;

use super::{category_label, run, t};
use crate::editor::Editor;

/// Model state, view and first selected element the lists were read for.
type Key = ((u64, u64), ViewKey, Option<(&'static str, i64)>);

/// Read again only when the model, the view or the selection changes: the window is drawn every frame.
#[derive(Default)]
pub(super) struct Why {
    key: Option<Key>,
    /// Model state and view `hides` was read for: a new selection does not read it again.
    hides_key: Option<((u64, u64), ViewKey)>,
    /// Cause, elements covered, held by the view template.
    hides: Vec<(HideCause, usize, bool)>,
    selected: Vec<(HideCause, usize, bool)>,
    looks: Vec<LookCause>,
    /// A filter for elements like the selected one.
    pub(super) picked: Option<ViewFilterSpec>,
}

impl Why {
    pub(super) fn sync(&mut self, ed: &Editor, v: ViewKey) {
        let sel = ed.selection.iter().copied().find_map(crate::phase_ui::sel_ref);
        let key = Some((ed.cache_key(), v, sel));
        if self.key == key {
            return;
        }
        self.key = key;
        let m = &ed.model;
        let held = |(c, n): (HideCause, usize)| {
            let locked = m.hide_cause_locked(v, &c).unwrap_or(false);
            (c, n, locked)
        };
        let hides_key = Some((ed.cache_key(), v));
        if self.hides_key != hides_key {
            self.hides_key = hides_key;
            self.hides = m.view_hides(v).unwrap_or_default().into_iter().map(held).collect();
        }
        (self.selected, self.looks, self.picked) = match sel {
            Some((table, id)) => (
                m.why_hidden(v, table, id).unwrap_or_default().into_iter().map(|c| held((c, 1))).collect(),
                m.why_looks(v, table, id).unwrap_or_default(),
                m.filter_from_element(table, id).unwrap_or_default(),
            ),
            None => Default::default(),
        };
    }

    pub(super) fn ui(&self, ui: &mut egui::Ui, ed: &mut Editor, v: ViewKey) {
        let sel = self.key.and_then(|k| k.2);
        if self.hides.is_empty() && sel.is_none() {
            return;
        }
        let (mut show, mut show_one) = (None, None);
        egui::ScrollArea::vertical().id_salt("f5.vv.why").max_height(ui.spacing().interact_size.y * 6.0).show(ui, |ui| {
            if !self.hides.is_empty() {
                ui.strong(t("view_why.title"));
                rows(ui, &self.hides, &mut show);
            }
            if sel.is_some() {
                ui.strong(t("view_why.selected"));
                rows(ui, &self.selected, &mut show_one);
                for l in &self.looks {
                    ui.label(look_text(l));
                }
                if self.selected.is_empty() && self.looks.is_empty() {
                    ui.weak(t("view_why.none"));
                }
            }
        });
        if let Some(c) = show {
            run(ed, move |m| m.view_show(v, &c));
        }
        if let (Some(c), Some((table, id))) = (show_one, sel) {
            run(ed, move |m| m.view_show_element(v, table, id, &c));
        }
    }
}

fn rows(ui: &mut egui::Ui, causes: &[(HideCause, usize, bool)], show: &mut Option<HideCause>) {
    let th = ddc_ui::theme::of(ui.ctx());
    for (c, n, locked) in causes {
        ui.horizontal(|ui| {
            if !matches!(c, HideCause::OtherPhase(None) | HideCause::HostWall(_)) {
                crate::off_why::gate(ui, !*locked, "locked", |ui| {
                    if Button::secondary(&t("clash.show")).show(ui, &th).clicked() {
                        *show = Some(c.clone());
                    }
                });
            }
            ui.label(hide_text(c, *n));
        });
    }
}

fn hide_text(c: &HideCause, n: usize) -> String {
    let n = n.to_string();
    match c {
        HideCause::ByHand => crate::tr("view_why.by_hand", &[("n", &n)]),
        HideCause::Category(cat) => crate::tr("view_why.category", &[("name", &category_label(cat)), ("n", &n)]),
        HideCause::Filter(_, name) => crate::tr("view_why.filter", &[("name", name), ("n", &n)]),
        HideCause::PhaseFilter => crate::tr("view_why.phase", &[("n", &n)]),
        HideCause::OtherPhase(_) => crate::tr("view_why.other_phase", &[("n", &n)]),
        HideCause::HostWall(_) => t("view_why.wall"),
    }
}

fn look_text(l: &LookCause) -> String {
    match l {
        LookCause::Filter(_, name) => crate::tr("view_why.look_filter", &[("name", name)]),
        LookCause::Category(cat) => crate::tr("view_why.look_category", &[("name", &category_label(cat))]),
        LookCause::Phase => t("view_why.look_phase"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_lists_what_the_view_hides_after_a_change() {
        let mut ed = Editor::new_in_memory().unwrap();
        let level = ed.level;
        let mut why = Why::default();
        why.sync(&ed, ViewKey::Plan(level));
        assert!(why.hides.is_empty());
        ed.model.hide_in_view(ViewKey::Plan(level), &[("wall".to_string(), 1)]).unwrap();
        why.sync(&ed, ViewKey::Plan(level));
        assert_eq!(why.hides, [(HideCause::ByHand, 1, false)]);
    }
}
