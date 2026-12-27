// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Two-letter commands typed with real events: their letters are not for the tool they arm,
//! whether the text comes with its key press (desktop) or a frame later (a slow page).
use super::EditorApp;
use crate::editor::Editor;
use egui::{Event, Key, Modifiers, Pos2, Rect};

struct Win {
    a: EditorApp,
    ctx: egui::Context,
    t: f64,
}

impl Win {
    fn new() -> Self {
        let mut a = EditorApp::new(Editor::new_in_memory().unwrap(), None, "test".into());
        a.chrome.start.open = false;
        a.chrome.onboard.quiet = true;
        let mut w = Win { a, ctx: egui::Context::default(), t: 0.0 };
        (0..6).for_each(|_| w.frame(vec![]));
        w
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.t += 0.1;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0))),
            time: Some(self.t),
            events,
            ..Default::default()
        };
        let a = &mut self.a;
        let _ = self.ctx.run(input, |c| a.ui(c, None));
    }

    fn arc(&self) -> bool {
        assert!(self.a.ed.tool_armed(), "WA arms the wall tool");
        self.a.ed.tool.arc
    }
}

fn key(key: Key) -> Event {
    Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

fn text(s: &str) -> Event {
    Event::Text(s.into())
}

#[test]
fn text_a_frame_after_its_key_does_not_reach_the_tool_it_armed() {
    let mut w = Win::new();
    w.frame(vec![key(Key::W), text("w")]);
    w.frame(vec![key(Key::A)]);
    w.frame(vec![]);
    w.frame(vec![text("a")]);
    w.frame(vec![]);
    assert!(!w.arc(), "the late text of WA bent the wall");
    w.frame(vec![key(Key::A), text("a")]);
    assert!(w.arc(), "A typed after it is the tool's own key");
}

fn release(key: Key) -> Event {
    Event::Key { key, physical_key: Some(key), pressed: false, repeat: false, modifiers: Modifiers::NONE }
}

/// Each letter pressed, its text, and let go: a key still down counts as held, not as typed again.
fn press(s: &str) -> Vec<Event> {
    let of = |c: char| Key::from_name(&c.to_ascii_uppercase().to_string()).unwrap();
    s.chars().flat_map(|c| [key(of(c)), text(&c.to_string()), release(of(c))]).collect()
}

#[test]
fn wa_arms_the_straight_wall_every_time() {
    let mut w = Win::new();
    for n in 0..3 {
        w.frame(press("w"));
        w.frame(press("a"));
        w.frame(vec![]);
        assert!(!w.arc(), "try {n}");
        assert_eq!(w.a.ed.wall_draft().input, "", "try {n}");
        for _ in 0..3 {
            w.frame(vec![key(Key::Escape), release(Key::Escape)]);
        }
        assert!(!w.a.ed.tool_armed(), "try {n}");
    }
    w.frame(press("wa"));
    w.frame(vec![]);
    assert!(!w.arc(), "both letters in one frame");
    assert_eq!(w.a.ed.wall_draft().input, "");
}

#[test]
fn an_a_typed_on_purpose_switches_the_arc() {
    for frames in [&["w", "a", "a"][..], &["w", "aa"], &["waa"]] {
        let mut w = Win::new();
        frames.iter().for_each(|f| w.frame(press(f)));
        w.frame(vec![]);
        assert!(w.arc(), "{frames:?}");
    }
    // the text of the command never came: the next press is a letter of its own
    let mut w = Win::new();
    w.frame(press("w"));
    w.frame(vec![key(Key::A), release(Key::A)]);
    w.frame(press("a"));
    assert!(w.arc());
}

/// Every two-letter command of the Architecture tab leaves its tool as a click on the button does.
#[test]
fn no_letter_of_a_command_reaches_its_tool() {
    let state = |w: &Win| {
        let t = &w.a.ed.tool;
        (w.a.ed.tool_armed(), t.arc, t.spline, w.a.ed.wall_draft().input.clone())
    };
    let keys = Win::new().a.keys2.clone();
    let (mut seen, mut wrong) = (0, vec![]);
    for (a, b) in ('A'..='Z').flat_map(|a| ('A'..='Z').map(move |b| (a, b))) {
        let seq = format!("{a}{b}");
        let Some(id) = keys.command(&seq).filter(|id| id.starts_with("arch.")) else { continue };
        seen += 1;
        let mut button = Win::new();
        button.a.run(id);
        (0..2).for_each(|_| button.frame(vec![]));
        let (a, b) = (seq[..1].to_lowercase(), seq[1..].to_lowercase());
        for late in [false, true] {
            let mut w = Win::new();
            w.frame(press(&a));
            let mut second = press(&b);
            let after = if late { second.split_off(1) } else { vec![] };
            w.frame(second);
            w.frame(after);
            if state(&w) != state(&button) {
                wrong.push(format!("{seq} {id} late {late}: {:?}, by button {:?}", state(&w), state(&button)));
            }
        }
    }
    assert!(seen > 5, "{seen}");
    assert!(wrong.is_empty(), "{} of {seen} commands:\n{}", wrong.len(), wrong.join("\n"));
}

/// Numbers for the tool and letters for a text field are whole, however fast the typing.
#[test]
fn quick_typing_with_key_and_text_together_loses_no_letter() {
    let mut w = Win::new();
    w.frame(press("wa"));
    assert!(!w.arc(), "both letters in one frame");
    w.a.ed.handle(crate::wall_tool::Event::Click(ddc_geom::v2(0.0, 0.0)));
    w.frame(press("50"));
    w.frame(press("00"));
    assert_eq!(w.a.ed.wall_draft().input, "5000");
    // a text field right after a command
    let mut w = Win::new();
    w.frame(press("w"));
    w.frame(press("a"));
    w.a.sh.palette.open = true;
    (0..3).for_each(|_| w.frame(vec![]));
    w.frame(press("wa"));
    w.frame(press("ll"));
    assert_eq!(w.a.sh.palette.query, "wall");
}
