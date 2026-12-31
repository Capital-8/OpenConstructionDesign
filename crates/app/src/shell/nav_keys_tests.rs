// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The zoom keys in the whole window with real events: plan, 3D, section and sheet; held keys;
//! signs typed into a length or a field stay typing.
use super::EditorApp;
use crate::editor::Editor;
use crate::nav_keys::{BUTTON_NOTCHES, IN_CMD, OUT_CMD};
use crate::nav_scheme::{pro::WHEEL_STEP, set, set_touchpad, Scheme};
use crate::wall_tool::Mode;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect};

struct Win {
    a: EditorApp,
    ctx: egui::Context,
    t: f64,
    mods: Modifiers,
}

/// Over the middle of the view area, clear of the panels.
const OVER: Pos2 = Pos2::new(620.0, 430.0);
const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };

impl Win {
    fn new() -> Self {
        set(Scheme::Pro);
        set_touchpad(false);
        let mut ed = Editor::new_in_memory().unwrap();
        crate::modify_tools::tests::walls(&mut ed, &[((0.0, 0.0), (4.0, 0.0)), ((0.0, 2.0), (4.0, 2.0))]);
        ed.set_mode(Mode::Select);
        let mut a = EditorApp::new(ed, None, "test".into());
        a.sh.cat = ddc_ui::i18n::Catalog::new(ddc_ui::Lang::En);
        a.chrome.start.open = false;
        a.chrome.onboard.quiet = true;
        let mut w = Win { a, ctx: egui::Context::default(), t: 0.0, mods: Modifiers::NONE };
        w.frame(vec![Event::PointerMoved(OVER)]);
        w.idle();
        w
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.t += 0.1;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0))),
            time: Some(self.t),
            modifiers: self.mods,
            events,
            ..Default::default()
        };
        let a = &mut self.a;
        let _ = self.ctx.run(input, |c| a.ui(c, None));
    }

    fn idle(&mut self) {
        for _ in 0..6 {
            self.frame(vec![]);
        }
    }

    fn press(&mut self, key: Key, physical: Key, sign: &str, modifiers: Modifiers) {
        self.mods = modifiers;
        let mut ev = vec![Event::Key { key, physical_key: Some(physical), pressed: true, repeat: false, modifiers }];
        if !modifiers.command {
            ev.push(Event::Text(sign.into()));
        }
        self.frame(ev);
    }

    fn release(&mut self, key: Key, physical: Key) {
        self.mods = Modifiers::NONE;
        self.frame(vec![Event::Key { key, physical_key: Some(physical), pressed: false, repeat: false, modifiers: Modifiers::NONE }]);
    }

    fn tap(&mut self, key: Key, sign: &str, m: Modifiers) {
        self.press(key, key, sign, m);
        self.release(key, key);
    }

    /// The point of the plan under `p`.
    fn under(&self, p: Pos2) -> (f64, f64) {
        let o = self.a.plan.screen_of(ddc_geom::v2(0.0, 0.0)).expect("the plan is on screen");
        (f64::from(p.x - o.x) / self.a.plan.scale, f64::from(o.y - p.y) / self.a.plan.scale)
    }

    fn click(&mut self, p: Pos2) {
        self.frame(vec![Event::PointerMoved(p)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        }
        self.frame(vec![]);
    }
}

fn step(n: f64) -> f64 {
    f64::from(WHEEL_STEP).powf(n)
}

fn close(a: f64, b: f64) -> bool {
    (a / b - 1.0).abs() < 1e-3
}

#[test]
fn plus_and_minus_zoom_the_plan_by_one_notch_about_the_pointer() {
    for (key, sign, m, n) in [
        (Key::Plus, "+", Modifiers::NONE, 1.0),
        (Key::Plus, "+", Modifiers::SHIFT, 1.0),
        (Key::Equals, "=", Modifiers::NONE, 1.0),
        (Key::Minus, "-", Modifiers::NONE, -1.0),
    ] {
        for s in Scheme::ALL {
            let mut w = Win::new();
            set(s);
            let (k0, at) = (w.a.plan.scale, w.under(OVER));
            w.tap(key, sign, m);
            assert!(close(w.a.plan.scale, k0 * step(n)), "{s:?} {key:?} {m:?}: {k0} to {}", w.a.plan.scale);
            let now = w.under(OVER);
            assert!((now.0 - at.0).hypot(now.1 - at.1) < 2e-3, "{s:?} {key:?}: the point left the pointer");
            w.idle();
            assert!(close(w.a.plan.scale, k0 * step(n)), "{s:?} {key:?}: the zoom went on");
        }
    }
    set(Scheme::Pro);
}

#[test]
fn without_the_pointer_over_the_plan_the_middle_of_it_stays() {
    let mut w = Win::new();
    w.frame(vec![Event::PointerMoved(Pos2::new(4.0, 797.0))]);
    let (k0, c0) = (w.a.plan.scale, w.a.plan.center);
    w.tap(Key::Plus, "+", Modifiers::NONE);
    assert!(close(w.a.plan.scale, k0 * step(1.0)));
    assert!((w.a.plan.center - c0).len() < 1e-6);
}

#[test]
fn a_held_key_zooms_on_and_stops_with_its_release() {
    let mut w = Win::new();
    let k0 = w.a.plan.scale;
    w.press(Key::Plus, Key::Equals, "+", Modifiers::SHIFT);
    w.frame(vec![]);
    assert!(close(w.a.plan.scale, k0 * step(1.0)), "a short press is one step");
    // the system repeats the key: no steps of its own
    let again = Event::Key { key: Key::Plus, physical_key: Some(Key::Equals), pressed: true, repeat: true, modifiers: Modifiers::SHIFT };
    w.frame(vec![again.clone()]);
    assert!(close(w.a.plan.scale, k0 * step(1.0)), "a repeat before the hold time is no step");
    // the next frame ends on the hold time itself, where rounding decides
    w.frame(vec![again.clone()]);
    let mut last = w.a.plan.scale;
    for _ in 0..8 {
        w.frame(vec![again.clone()]);
        let now = w.a.plan.scale;
        assert!(now > last && now < last * step(2.0), "{last} to {now}");
        last = now;
    }
    // Shift is let go first: the same key now reads "="
    w.release(Key::Equals, Key::Equals);
    let k1 = w.a.plan.scale;
    w.idle();
    assert_eq!(w.a.plan.scale, k1, "the key is up");
    w.press(Key::Plus, Key::Equals, "+", Modifiers::SHIFT);
    w.release(Key::Plus, Key::Equals);
    assert!(close(w.a.plan.scale, k1 * step(1.0)), "the next press counts");
}

#[test]
fn a_held_key_stops_when_the_window_loses_the_keyboard() {
    let mut w = Win::new();
    w.press(Key::Minus, Key::Minus, "-", Modifiers::NONE);
    w.frame(vec![Event::WindowFocused(false)]);
    let k = w.a.plan.scale;
    w.idle();
    assert_eq!(w.a.plan.scale, k);
}

/// "-" in a length being drawn is a sign of it; Alt with the same key zooms and types nothing.
#[test]
fn signs_typed_into_a_length_do_not_zoom() {
    let mut w = Win::new();
    w.a.run("arch.wall");
    w.idle();
    w.click(OVER);
    w.frame(vec![Event::PointerMoved(OVER + egui::vec2(60.0, 0.0))]);
    w.frame(vec![Event::Text("3".into())]);
    let k0 = w.a.plan.scale;
    let typed = |w: &Win| w.a.ed.wall_draft().input.clone();
    assert_eq!(typed(&w), "3", "the length is being typed");
    for (key, sign) in [(Key::Minus, "-"), (Key::Plus, "+"), (Key::Equals, "=")] {
        w.tap(key, sign, Modifiers::NONE);
        w.idle();
        assert_eq!(w.a.plan.scale, k0, "{sign} zoomed while a length was typed");
    }
    let before = typed(&w);
    w.tap(Key::Plus, "+", Modifiers::ALT);
    assert!(close(w.a.plan.scale, k0 * step(1.0)), "Alt with the key zooms while drawing");
    assert_eq!(typed(&w), before, "and types nothing");
    assert!(w.a.ed.is_busy(), "the wall goes on");
}

/// One key pressed, its text and the release, all in one frame.
fn stroke(key: Key, sign: &str) -> Vec<Event> {
    let k = |pressed| Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: Modifiers::NONE };
    vec![k(true), Event::Text(sign.into()), k(false)]
}

const SIGNS: [(Key, &str); 3] = [(Key::Minus, "-"), (Key::Plus, "+"), (Key::Equals, "=")];

#[test]
fn a_sign_in_the_frame_of_a_command_is_for_its_tool() {
    for (key, sign) in SIGNS {
        for split in [false, true] {
            let mut w = Win::new();
            let k0 = w.a.plan.scale;
            let mut ev = stroke(Key::W, "w");
            if split {
                w.frame(std::mem::take(&mut ev));
            }
            ev.extend(stroke(Key::A, "a"));
            ev.extend(stroke(key, sign));
            w.frame(ev);
            w.idle();
            assert_eq!(w.a.ed.wall_draft().input, sign, "split {split}");
            assert!(close(w.a.plan.scale, k0), "{sign} split {split}: the view zoomed");
        }
    }
}

#[test]
fn a_sign_after_half_a_command_does_not_zoom_and_later_does() {
    for (key, sign) in SIGNS {
        let mut w = Win::new();
        let k0 = w.a.plan.scale;
        w.frame(stroke(Key::W, "w"));
        w.tap(key, sign, Modifiers::NONE);
        assert!(close(w.a.plan.scale, k0), "{sign}: W waits for its second letter");
        (0..12).for_each(|_| w.frame(vec![]));
        w.tap(key, sign, Modifiers::NONE);
        assert!(!close(w.a.plan.scale, k0), "{sign}: the wait is over");
    }
}

#[test]
fn a_sign_before_a_letter_still_zooms() {
    for (key, sign) in SIGNS {
        let mut w = Win::new();
        let k0 = w.a.plan.scale;
        let mut ev = stroke(key, sign);
        ev.extend(stroke(Key::W, "w"));
        w.frame(ev);
        let n = if sign == "-" { -1.0 } else { 1.0 };
        assert!(close(w.a.plan.scale, k0 * step(n)), "{sign}");
    }
}

#[test]
fn a_field_the_palette_and_the_interface_zoom_keep_their_keys() {
    let mut w = Win::new();
    let k0 = w.a.plan.scale;
    w.ctx.memory_mut(|m| m.request_focus(egui::Id::new("some field")));
    w.press(Key::Minus, Key::Minus, "-", Modifiers::NONE);
    assert_eq!(w.a.plan.scale, k0, "a field has the keyboard");
    w.release(Key::Minus, Key::Minus);
    w.idle();
    w.a.sh.palette.open = true;
    w.idle();
    w.tap(Key::Minus, "-", Modifiers::NONE);
    assert_eq!(w.a.plan.scale, k0, "the palette is open");
    w.a.sh.palette.open = false;
    w.idle();
    for key in [Key::Plus, Key::Equals, Key::Minus] {
        w.tap(key, "", CTRL);
        w.idle();
        assert!(close(w.a.plan.scale, k0), "Ctrl with {key:?} is the interface zoom");
    }
}

#[test]
fn the_commands_zoom_about_the_middle_of_the_view() {
    let mut w = Win::new();
    let (k0, c0) = (w.a.plan.scale, w.a.plan.center);
    for (id, n) in [(IN_CMD, 1.0), (OUT_CMD, 0.0)] {
        assert!(w.a.run(id));
        w.frame(vec![]);
        w.frame(vec![]);
        assert!(close(w.a.plan.scale, k0 * step(n * f64::from(BUTTON_NOTCHES))), "{id}: {}", w.a.plan.scale);
        assert!((w.a.plan.center - c0).len() < 1e-6, "{id}: the middle moved");
    }
}

#[test]
fn a_new_key_of_the_command_zooms_and_the_old_ones_no_more() {
    let mut w = Win::new();
    w.a.quick.keys.set_chord(IN_CMD, Some("Ctrl+Alt+I"));
    w.a.quick.bind = ddc_ui::keymap::Bindings::build(&w.a.sh.reg, &w.a.quick.keys);
    w.a.quick.built = true;
    let k0 = w.a.plan.scale;
    w.tap(Key::Plus, "+", Modifiers::NONE);
    assert_eq!(w.a.plan.scale, k0);
    w.tap(Key::I, "", Modifiers { alt: true, ..CTRL });
    assert!(close(w.a.plan.scale, k0 * step(1.0)));
}

#[test]
fn the_keys_zoom_the_3d_view_and_not_while_a_tool_types_there() {
    let mut w = Win::new();
    w.a.view3d = true;
    w.idle();
    w.idle();
    let d0 = f64::from(w.a.view.camera.distance);
    w.tap(Key::Plus, "+", Modifiers::NONE);
    assert!(close(f64::from(w.a.view.camera.distance), d0 / step(1.0)));
    w.tap(Key::Minus, "-", Modifiers::NONE);
    assert!(close(f64::from(w.a.view.camera.distance), d0));
    w.a.run("arch.wall");
    w.idle();
    let d1 = w.a.view.camera.distance;
    w.tap(Key::Minus, "-", Modifiers::NONE);
    w.idle();
    assert_eq!(w.a.view.camera.distance, d1, "the wall tool reads lengths");
    w.tap(Key::Minus, "-", Modifiers::ALT);
    assert!(close(f64::from(w.a.view.camera.distance), f64::from(d1) * step(1.0)));
}

fn open_section(w: &mut Win) {
    let spec = ddc_model::SectionSpec {
        kind: ddc_model::ViewKind::Section,
        name: "S".into(),
        a: (-2.0, 1.0),
        b: (6.0, 1.0),
        depth: 6.0,
        far_clip: true,
        steps: vec![],
    };
    let id = w.a.ed.model.add_view_def(&spec).unwrap();
    w.a.ed.reload().unwrap();
    w.a.section = Some(id);
    w.idle();
    w.idle();
}

/// The elevation of a new level typed key by key in the whole window: spaces, units and sums reach
/// it, no palette and no command opens; a click places the level at the typed elevation too.
#[test]
fn a_level_elevation_is_typed_in_a_section() {
    let mut w = Win::new();
    open_section(&mut w);
    w.a.run("arch.level");
    w.frame(vec![Event::PointerMoved(OVER)]);
    let put = |w: &mut Win, s: &str| {
        for c in s.chars() {
            let key = match c {
                ' ' => Key::Space,
                '+' => Key::Plus,
                c => Key::from_name(&c.to_uppercase().to_string()).unwrap(),
            };
            w.tap(key, &c.to_string(), Modifiers::NONE);
        }
        assert_eq!(w.a.sview.level_text, s);
        assert!(!w.a.sh.palette.open && w.a.sview.level_tool, "{s}");
    };
    let has = |w: &Win, z: f64| w.a.ed.levels().iter().any(|l| (l.2 - z).abs() < 1e-9);
    let enter = |w: &mut Win| {
        w.frame(vec![Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        w.release(Key::Enter, Key::Enter);
    };
    for (s, z) in [("3137", 3.137), ("6 mm+6300", 6.306)] {
        put(&mut w, s);
        enter(&mut w);
        assert!(has(&w, z), "{s}: {:?}", w.a.ed.status);
    }
    let n = w.a.ed.levels().len();
    put(&mut w, "7x");
    enter(&mut w);
    assert_eq!((w.a.ed.levels().len(), w.a.sview.level_text.as_str()), (n, "7x"));
    w.frame(vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    w.release(Key::Escape, Key::Escape);
    assert!(w.a.sview.level_tool && w.a.sview.level_text.is_empty(), "the first Esc takes the text");
    put(&mut w, "9m");
    enter(&mut w);
    assert!(has(&w, 9.0), "{:?}", w.a.ed.status);
    put(&mut w, "11111");
    w.click(OVER);
    assert!(has(&w, 11.111), "{:?}", w.a.ed.status);
    assert_eq!(w.a.ed.levels().len(), n + 2, "one level for the click");
}

#[test]
fn the_keys_zoom_a_section_and_a_sheet() {
    let mut w = Win::new();
    open_section(&mut w);
    let k0 = w.a.sview.scale;
    assert!(k0 > 0.0, "the section is drawn");
    w.tap(Key::Plus, "+", Modifiers::NONE);
    assert!(close(w.a.sview.scale, k0 * step(1.0)), "section: {k0} to {}", w.a.sview.scale);

    w.a.section = None;
    let sheet = w.a.ed.model.add_sheet(&ddc_model::SheetDef::new("A-101", "a")).unwrap();
    crate::sheet_view::open(sheet);
    w.idle();
    let k0 = f64::from(crate::sheet_view::zoom_now().expect("the sheet is drawn"));
    w.tap(Key::Minus, "-", Modifiers::NONE);
    let k1 = f64::from(crate::sheet_view::zoom_now().unwrap());
    assert!(close(k1, k0 / step(1.0)), "sheet: {k0} to {k1}");
    w.a.run("view.zoom_fit");
    w.idle();
    assert!(close(f64::from(crate::sheet_view::zoom_now().unwrap()), k0), "fit shows the whole sheet");
    crate::sheet_view::deactivate();
}

#[test]
fn a_walk_key_let_go_while_a_field_has_focus_does_not_stay_held() {
    let mut w = Win::new();
    let key = |k: Key, pressed| Event::Key { key: k, physical_key: Some(k), pressed, repeat: false, modifiers: Modifiers::NONE };
    let _ = w.ctx.run(egui::RawInput { events: vec![key(Key::W, true)], ..Default::default() }, |c| {
        assert!(crate::nav_keys::placed_down(c).contains(&Key::W));
    });
    // nothing walks now: only the frame call sees the release
    let (a, mut text) = (&mut w.a, String::new());
    let _ = w.ctx.run(egui::RawInput { events: vec![key(Key::W, false)], ..Default::default() }, |c| {
        egui::CentralPanel::default().show(c, |ui| ui.text_edit_singleline(&mut text).request_focus());
        crate::nav_keys::frame(a, c);
    });
    let _ = w.ctx.run(egui::RawInput { events: vec![key(Key::A, true)], ..Default::default() }, |c| {
        assert!(!crate::nav_keys::placed_down(c).contains(&Key::W), "W is still held");
    });
}

/// Corners and text typed so far stay when the armed button brings the plan back.
#[test]
fn the_button_of_an_armed_tool_keeps_what_is_drawn() {
    use crate::wall_tool::Event as Plan;
    for id in ["arch.wall", "arch.floor"] {
        let mut w = Win::new();
        open_section(&mut w);
        let section = w.a.section.take();
        w.idle();
        assert!(w.a.run(id), "{id}");
        w.idle();
        for e in [Plan::Move(ddc_geom::v2(1.0, 5.0)), Plan::Click(ddc_geom::v2(1.0, 5.0)), Plan::Char('3'), Plan::Char('5')] {
            w.a.ed.handle(e);
        }
        let drawn = w.a.ed.chain();
        assert_eq!(drawn.len(), 1, "{id}");
        assert_eq!(w.a.ed.typed_text().map(|t| t.0), Some("35"), "{id}");
        w.a.section = section;
        assert!(w.a.run(id), "{id}");
        assert_eq!((w.a.active_command(), w.a.section), (Some(id), None), "{id}: the plan is in front");
        assert_eq!(w.a.ed.chain(), drawn, "{id}");
        assert_eq!(w.a.ed.typed_text().map(|t| t.0), Some("35"), "{id}");
    }
}

/// A tool of the plan with a section opened over it: a click there says where the tool draws and
/// selects nothing; its button pressed again brings the plan.
#[test]
fn a_drawing_tool_says_that_it_does_not_draw_in_a_section() {
    for id in ["arch.wall", "arch.floor", "arch.grid"] {
        let mut w = Win::new();
        open_section(&mut w);
        let section = w.a.section.take();
        w.idle();
        assert!(w.a.run(id), "{id}");
        w.idle();
        w.a.section = section;
        w.idle();
        let walls = w.a.ed.walls.len();
        w.click(OVER);
        let plan = crate::tr("view_cmds.goto.kind.plan", &[]);
        let said = w.a.ed.status.clone().unwrap_or_default();
        assert!(said.contains(&crate::tr(&format!("cmd.{id}"), &[])) && said.contains(&plan), "{id}: {said}");
        assert!(w.a.ed.selection.is_empty() && w.a.ed.walls.len() == walls, "{id}");
        assert_eq!((w.a.active_command(), w.a.section), (Some(id), section), "{id}: the tool stays armed");
        assert!(w.a.run(id), "{id}");
        w.idle();
        assert_eq!((w.a.active_command(), w.a.section), (Some(id), None), "{id}: the plan is in front");
    }
}
