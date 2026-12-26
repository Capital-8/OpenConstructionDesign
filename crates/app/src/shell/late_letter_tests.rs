// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! W, A typed on a slow page: the text of the last letter comes a frame after its key press.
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
        self.a.ed.wall_draft().arc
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

#[test]
fn a_letter_typed_after_the_command_reaches_the_tool() {
    // the text came with its key: nothing is late
    let mut w = Win::new();
    w.frame(vec![key(Key::W), text("w")]);
    w.frame(vec![key(Key::A), text("a")]);
    assert!(!w.arc());
    w.frame(vec![text("a")]);
    assert!(w.arc());
    // the text never came: the next press is a letter of its own
    let mut w = Win::new();
    w.frame(vec![key(Key::W), text("w")]);
    w.frame(vec![key(Key::A)]);
    w.frame(vec![key(Key::A), text("a")]);
    assert!(w.arc());
}
