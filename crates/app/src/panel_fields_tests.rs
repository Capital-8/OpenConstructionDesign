// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Number rows of the Properties panel on the whole window, by click and key: the row shows the
//! stored value after undo, a wrong value is refused with a reason and the old one returns.
use crate::editor::{Editor, Sel};
use crate::geom_props::tests::fixture;
use crate::shell::EditorApp;
use ddc_ui::i18n::Lang;
use egui::{Event, Key, Modifiers, PointerButton, Pos2};

struct Rig {
    a: EditorApp,
    ctx: egui::Context,
    t: f64,
    out: egui::FullOutput,
}

impl Rig {
    fn new(ed: Editor, sel: Vec<Sel>) -> Rig {
        crate::layout_contract::own_folder();
        crate::file_pick::script_picks(vec![]);
        let mut a = crate::layout_contract::app_in(Lang::En);
        a.chrome.start.open = false;
        a.ed = ed;
        a.ed.reload().unwrap();
        a.ed.selection = sel;
        let ctx = egui::Context::default();
        ddc_ui::theme::install_fonts(&ctx);
        let mut r = Rig { a, ctx, t: 1.0, out: Default::default() };
        r.settle(8);
        r
    }

    fn frame(&mut self, events: Vec<Event>, modifiers: Modifiers) {
        self.t += 0.05;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1600.0, 1000.0))),
            time: Some(self.t),
            modifiers,
            events,
            ..Default::default()
        };
        let a = &mut self.a;
        self.out = self.ctx.run(input, |c| a.ui(c, None));
    }

    fn settle(&mut self, n: usize) {
        for _ in 0..n {
            self.frame(vec![], Modifiers::NONE);
        }
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            let ev = Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers };
            self.frame(vec![ev], modifiers);
        }
    }

    fn row(&self, label: &str) -> egui::Rect {
        crate::ui_kit::probed(&self.ctx, label).unwrap_or_else(|| panic!("no row {label:?}"))
    }

    /// Clicks into the row, types over its text and presses `end`.
    fn enter(&mut self, label: &str, text: &str, end: Key) {
        // clear of the stepper at the far end of the field
        let r = self.row(label);
        let pos = Pos2::new(r.left() + r.width() * 0.4, r.center().y);
        self.frame(vec![Event::PointerMoved(pos)], Modifiers::NONE);
        for pressed in [true, false] {
            let ev = Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.frame(vec![ev], Modifiers::NONE);
        }
        if !text.is_empty() {
            self.key(Key::A, Modifiers::COMMAND);
            self.frame(vec![Event::Text(text.into())], Modifiers::NONE);
        }
        self.key(end, Modifiers::NONE);
        self.settle(3);
    }

    /// The text drawn in the row's field, without group marks.
    fn shown(&self, label: &str) -> String {
        let r = self.row(label).expand(1.0);
        let mut s = String::new();
        for c in &self.out.shapes {
            if let egui::Shape::Text(t) = &c.shape {
                if r.contains(t.visual_bounding_rect().center()) {
                    s.push_str(t.galley.text());
                }
            }
        }
        s.replace([',', ' ', '\u{a0}', '\u{202f}'], "")
    }

    fn said(&self) -> String {
        self.a.ed.status.clone().unwrap_or_default()
    }

    fn height(&self, id: i64) -> f64 {
        self.a.ed.walls.iter().find(|w| w.id == id).unwrap().height
    }
}

fn two_walls() -> (Editor, i64, i64) {
    let mut ed = Editor::new_in_memory_in(Lang::En).unwrap();
    crate::modify_tools::tests::walls(&mut ed, &[((-3.0, -2.0), (3.0, -2.0)), ((-3.0, 2.0), (3.0, 2.0))]);
    let (a, b) = (ed.walls[0].id, ed.walls[1].id);
    (ed, a, b)
}

#[test]
fn a_height_row_shows_the_stored_value_after_undo() {
    for many in [false, true] {
        let (ed, a, b) = two_walls();
        let sel = if many { vec![Sel::Wall(a), Sel::Wall(b)] } else { vec![Sel::Wall(a)] };
        let mut r = Rig::new(ed, sel);
        assert_eq!(r.shown("Height"), "3000", "many {many}");
        r.enter("Height", "3500", Key::Tab);
        assert_eq!(r.height(a), 3.5, "many {many}: {}", r.said());
        assert_eq!(r.shown("Height"), "3500", "many {many}");
        r.a.ed.undo();
        r.settle(3);
        assert_eq!(r.height(a), 3.0, "one undo, many {many}");
        assert_eq!(r.shown("Height"), "3000", "many {many}");
    }
}

#[test]
fn a_wrong_height_is_refused_with_a_reason_and_the_old_one_returns() {
    for many in [false, true] {
        for bad in ["abc", "0", "-5", "99999999"] {
            let (ed, a, b) = two_walls();
            let sel = if many { vec![Sel::Wall(a), Sel::Wall(b)] } else { vec![Sel::Wall(a)] };
            let mut r = Rig::new(ed, sel);
            r.a.ed.status = None;
            r.enter("Height", bad, Key::Tab);
            assert_eq!(r.height(a), 3.0, "{bad}, many {many}");
            assert_eq!(r.shown("Height"), "3000", "{bad}, many {many}");
            assert!(r.said().contains("Height"), "{bad}, many {many}: {:?}", r.said());
        }
    }
}

#[test]
fn escape_restores_a_height_and_writes_nothing() {
    let (ed, a, b) = two_walls();
    let mut r = Rig::new(ed, vec![Sel::Wall(a), Sel::Wall(b)]);
    let head = r.a.ed.model.change_head();
    r.enter("Height", "4200", Key::Escape);
    assert_eq!(r.a.ed.model.change_head(), head);
    assert_eq!(r.a.ed.selection.len(), 2, "Esc in a field leaves the selection");
    assert_eq!(r.shown("Height"), "3000");
}

#[test]
fn a_sill_can_be_set_to_zero() {
    let fx = fixture();
    let id = fx.ids["opening"];
    let mut r = Rig::new(fx.ed, vec![Sel::Opening(id)]);
    let label = r.a.sh.cat.t("props.sill");
    r.enter(&label, "0", Key::Tab);
    assert_eq!(r.a.ed.opening(id).unwrap().sill, 0.0, "{}", r.said());
}

#[test]
fn a_pipe_can_start_below_its_level() {
    let fx = fixture();
    let id = fx.ids["mep_run"];
    let mut r = Rig::new(fx.ed, vec![Sel::Mep(id)]);
    let label = r.a.sh.cat.t("geom.z_start");
    r.enter(&label, "-600", Key::Tab);
    let spec = r.a.ed.model.mep_run(id).unwrap();
    let level = r.a.ed.model.level_list().unwrap().into_iter().find(|l| l.0 == spec.level).unwrap().2;
    assert!((ddc_model::start_z(&spec) - level + 0.6).abs() < 1e-6, "{}", r.said());
}

/// Two beams turned by 12.345 degrees; the row shows two decimals.
fn turned_beams() -> (Rig, i64, i64) {
    let mut fx = fixture();
    let a = fx.ids["beam"];
    let mut s = fx.ed.model.beam(a).unwrap();
    s.a.1 += 5.0;
    s.b.1 += 5.0;
    let b = fx.ed.model.add_beam(&s).unwrap();
    let row = crate::geom_props::rows().into_iter().find(|r| r.kind == "beam" && r.key == "geom.rotation").unwrap();
    for id in [a, b] {
        (row.set)(&mut fx.ed.model, id, 12.345f64.to_radians()).unwrap();
    }
    let sel = [a, b].map(|id| crate::clip_tools::sel_of("beam", id).unwrap()).to_vec();
    (Rig::new(fx.ed, sel), a, b)
}

fn turn(r: &Rig, id: i64) -> f64 {
    let row = crate::geom_props::rows().into_iter().find(|r| r.kind == "beam" && r.key == "geom.rotation").unwrap();
    (row.get)(&r.a.ed.model, id).unwrap().to_degrees()
}

#[test]
fn enter_on_an_untouched_angle_of_many_writes_nothing() {
    let (mut r, a, b) = turned_beams();
    let label = crate::tr("geom.rotation", &[]);
    let head = r.a.ed.model.change_head();
    r.enter(&label, "", Key::Enter);
    assert_eq!(r.a.ed.model.change_head(), head);
    assert!((turn(&r, a) - 12.345).abs() < 1e-9 && (turn(&r, b) - 12.345).abs() < 1e-9);
}

#[test]
fn an_angle_of_many_is_set_by_tab_and_refused_with_a_reason() {
    let (mut r, a, b) = turned_beams();
    let label = crate::tr("geom.rotation", &[]);
    r.enter(&label, "30", Key::Tab);
    assert!((turn(&r, a) - 30.0).abs() < 1e-9 && (turn(&r, b) - 30.0).abs() < 1e-9, "{}", r.said());
    for bad in ["abc", "99999"] {
        r.a.ed.status = None;
        r.enter(&label, bad, Key::Tab);
        assert!((turn(&r, a) - 30.0).abs() < 1e-9, "{bad}");
        assert_eq!(r.shown(&label), "30", "{bad}");
        assert!(r.said().contains(&label), "{bad}: {:?}", r.said());
    }
}

/// What a drag number holds after a click into it, `text` typed over it and Enter.
fn typed_into_a_drag(text: &str, make: fn(&mut f64) -> egui::DragValue<'_>) -> f64 {
    let ctx = ddc_ui::theme::headless_ctx();
    let (mut v, mut at) = (7.0, Pos2::ZERO);
    let key = |key, modifiers| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
    let press = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let mut frame = |events: Vec<Event>| {
        let screen = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 300.0));
        let _ = ctx.run(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |c| {
            egui::CentralPanel::default().show(c, |ui| at = ui.add(make(&mut v)).rect.center());
        });
        at
    };
    frame(vec![]);
    let pos = frame(vec![]);
    frame(vec![Event::PointerMoved(pos)]);
    frame(vec![press(pos, true)]);
    frame(vec![press(pos, false)]);
    frame(vec![]);
    frame(vec![key(Key::A, Modifiers::COMMAND)]);
    frame(vec![Event::Text(text.into())]);
    frame(vec![key(Key::Enter, Modifiers::NONE)]);
    frame(vec![]);
    v
}

#[test]
fn a_drag_number_reads_a_decimal_comma_and_a_length_a_minus() {
    use crate::units::{set_ui_decimal_mark, ui_decimal_mark, DecimalMark, Units};
    let back = ui_decimal_mark();
    set_ui_decimal_mark(DecimalMark::Comma);
    let comma = typed_into_a_drag("1,5", |v| crate::ui_kit::local_drag(egui::DragValue::new(v)));
    set_ui_decimal_mark(back);
    assert_eq!(comma, 1.5);
    let minus = typed_into_a_drag("-600", |v| crate::ui_kit::length_drag(v, Units::Metric, 50.0).range(-50.0..=50.0));
    assert!((minus + 0.6).abs() < 1e-9, "{minus}");
    let zero = typed_into_a_drag("0", |v| crate::ui_kit::length_drag(v, Units::Metric, 50.0));
    assert_eq!(zero, 0.0);
}

#[test]
fn escape_drops_a_typed_grid_name_and_undo_shows_the_old_one() {
    let fx = fixture();
    let id = fx.ids["grid"];
    let was = fx.ed.model.grid(id).unwrap().name;
    let mut r = Rig::new(fx.ed, vec![crate::clip_tools::sel_of("grid", id).unwrap()]);
    let label = r.a.sh.cat.t("core_name.name");
    r.enter(&label, "Q7", Key::Escape);
    assert_eq!(r.a.ed.model.grid(id).unwrap().name, was);
    assert_eq!(r.shown(&label), was);
    r.enter(&label, "Q7", Key::Tab);
    assert_eq!(r.a.ed.model.grid(id).unwrap().name, "Q7", "{}", r.said());
    r.a.ed.undo();
    r.settle(3);
    assert_eq!(r.shown(&label), was);
}
