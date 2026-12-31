// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Type values changed in the properties, by the real fields and buttons.
use super::*;
use crate::layout_contract::{driven_ctx, pass_on, Probe};
use egui::{Event, Key, Modifiers, PointerButton};

const DEF: &str = "family Board\ncategory furniture\nparam Width length type 800mm\n\
    ref Left x = 0mm\nref Right x = Width\n\
    extrude Plate rect(Left, 0, Right, 20mm) z(0, 20mm)\ntype \"800 x 20\" Width=800mm\n";

struct Hand {
    ed: Editor,
    ctx: egui::Context,
    th: ddc_ui::Theme,
    ids: Vec<i64>,
}

impl Hand {
    /// Three boards of one type, the first selected.
    fn new() -> Hand {
        crate::layout_contract::own_folder();
        let mut ed = Editor::new_in_memory().unwrap();
        let level = ed.level;
        let fid = ed.model.load_family(DEF).unwrap();
        let t = ed.model.comp_type_id(fid, "800 x 20").unwrap().unwrap();
        let ids: Vec<i64> = (0..3)
            .map(|i| ed.model.add_component(&ddc_model::CompSpec::at(level, t, i as f64 * 2.0, 0.0)).unwrap())
            .collect();
        ed.selection = vec![Sel::Comp(ids[0])];
        let (ctx, th) = driven_ctx();
        Hand { ed, ctx, th, ids }
    }

    fn frame(&mut self, events: Vec<Event>) -> Probe {
        let ed = &mut self.ed;
        pass_on(&self.ctx, &mut self.th, egui::Id::new("fam_params_hand"), (600.0, 1000.0), events, &mut |c: &egui::Context| {
            egui::CentralPanel::default().show(c, |ui| props(ui, ed, false));
        })
    }

    fn click(&mut self, label: &str) {
        for _ in 0..4 {
            self.frame(vec![]);
        }
        let p = self.frame(vec![]);
        let pos = p
            .controls
            .iter()
            .find(|c| c.label == label && !c.clipped_out)
            .unwrap_or_else(|| panic!("no {label:?}: {:?}", p.text))
            .rect
            .center();
        let btn = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![btn(true)]);
        self.frame(vec![btn(false)]);
    }

    fn enter(&mut self, field: &str, text: &str) {
        self.click(field);
        let key = |key, modifiers| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        self.frame(vec![key(Key::A, Modifiers::COMMAND)]);
        self.frame(vec![Event::Text(text.into())]);
        self.frame(vec![key(Key::Enter, Modifiers::NONE)]);
        self.frame(vec![]);
    }

    fn width(&self, i: usize) -> f64 {
        let c = self.ed.model.component(self.ids[i]).unwrap();
        let fid = family_of(&self.ed.model, self.ids[i]).unwrap();
        value_of(&self.ed.model, c.ctype, &self.ed.model.family(fid).unwrap(), "Width").unwrap()
    }

    fn type_name(&self, i: usize) -> String {
        let fid = family_of(&self.ed.model, self.ids[i]).unwrap();
        read(&self.ed.model, self.ids[i]).filter(|v| v.fid == fid).and_then(|v| v.type_name).unwrap()
    }
}

#[test]
fn a_type_value_changes_all_says_so_and_offers_the_name() {
    let mut h = Hand::new();
    h.enter("Width", "900mm");
    assert!((0..3).all(|i| (h.width(i) - 0.9).abs() < 1e-9));
    assert!(h.ed.status.as_deref().is_some_and(|s| s.contains('3')), "{:?}", h.ed.status);
    assert!(h.ed.undo_offer.is_some());
    h.click("Rename to 900 x 20");
    assert_eq!(h.type_name(2), "900 x 20");
    h.ed.undo();
    assert_eq!(h.type_name(2), "800 x 20", "one step holds the size and the name");
    assert!((h.width(2) - 0.8).abs() < 1e-9);
}

#[test]
fn only_this_one_moves_to_a_copy_of_the_type() {
    let mut h = Hand::new();
    h.click("Only this one");
    h.enter("Width", "+200");
    assert!((h.width(0) - 1.0).abs() < 1e-9, "{}", h.width(0));
    assert!((h.width(1) - 0.8).abs() < 1e-9 && (h.width(2) - 0.8).abs() < 1e-9);
    assert_eq!(h.type_name(0), "1000 x 20");
    h.ed.undo();
    assert_eq!(h.type_name(0), "800 x 20");
}

#[test]
fn a_refused_value_is_said_under_the_field() {
    let mut h = Hand::new();
    h.enter("Width", "-5mm");
    assert!((h.width(0) - 0.8).abs() < 1e-9);
    let p = h.frame(vec![]);
    assert!(p.text.iter().any(|t| t.starts_with("Width: ")), "{:?}", p.text);
}

#[test]
fn a_name_follows_only_the_size_it_states() {
    assert_eq!(renamed("900 x 900", "Height", 0.9, 1.0).as_deref(), Some("900 x 1000"));
    assert_eq!(renamed("W900", "Width", 0.9, 1.0).as_deref(), Some("W1000"));
    assert_eq!(renamed("D90", "Width", 0.9, 1.0), None);
}

#[test]
fn pinned_elements_are_asked_about() {
    let mut h = Hand::new();
    h.ed.model.pin(&[("comp", h.ids[2])]).unwrap();
    h.enter("Width", "900mm");
    assert!((h.width(0) - 0.8).abs() < 1e-9, "nothing before the answer");
    h.click("Without pinned");
    assert!((h.width(0) - 0.9).abs() < 1e-9 && (h.width(1) - 0.9).abs() < 1e-9);
    assert!((h.width(2) - 0.8).abs() < 1e-9);
}

#[test]
fn cancel_puts_the_field_back() {
    let mut h = Hand::new();
    h.ed.model.pin(&[("comp", h.ids[2])]).unwrap();
    h.enter("Width", "900mm");
    h.click("Cancel");
    let p = h.frame(vec![]);
    assert!(p.text.iter().any(|t| t == "800mm") && !p.text.iter().any(|t| t == "900mm"), "{:?}", p.text);
    assert!((h.width(0) - 0.8).abs() < 1e-9);
}

#[test]
fn a_group_member_is_named_as_one() {
    let mut h = Hand::new();
    h.ed.model.group_create("Bay", &[("comp", h.ids[0])]).unwrap();
    let p = h.frame(vec![]);
    let p = if p.text.iter().any(|t| t.contains("Bay")) { p } else { h.frame(vec![]) };
    assert!(p.text.iter().any(|t| t.contains("Bay")), "{:?}", p.text);
}

#[test]
fn a_formula_offers_no_way_around_the_pinned() {
    let mut h = Hand::new();
    h.ed.model.pin(&[("comp", h.ids[2])]).unwrap();
    h.enter("Width", "=900mm");
    let p = h.frame(vec![]);
    let offered = |label: &str| p.controls.iter().any(|c| c.label == label);
    assert!(offered("Change them too") && offered("Cancel"), "{:?}", p.text);
    assert!(!offered("Without pinned"), "{:?}", p.text);
}
