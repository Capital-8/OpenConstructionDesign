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

/// On a desktop a press and its text share a frame, however fast the typing: nothing is dropped.
#[test]
fn quick_typing_with_key_and_text_together_loses_no_letter() {
    let press = |s: &str| -> Vec<Event> {
        s.chars()
            .flat_map(|c| [key(Key::from_name(&c.to_ascii_uppercase().to_string()).unwrap()), text(&c.to_string())])
            .collect()
    };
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
