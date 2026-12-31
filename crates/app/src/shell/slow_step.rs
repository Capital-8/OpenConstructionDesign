// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Undo, redo, delete, cut, paste in place and the last click of an edit tool write the model, which lives on the window thread. On a large model
//! the card with the step's name is painted first, then the step runs whole; the status line
//! says how long it took. No Cancel: a step is never left half done.

use std::cell::{Cell, RefCell};
use web_time::Instant;

use crate::editor::{Editor, Sel};
use crate::shell::EditorApp;

/// Elements on the level from which a step announces itself. A guess until it is measured.
const LARGE: usize = 3000;

pub(crate) struct Slow {
    id: String,
    /// Frames the card still waits to be on screen.
    frames: u8,
    revision: u64,
    selection: Vec<Sel>,
    /// The Delete key of the plan, which has its own rules of what goes.
    key: bool,
    /// The click or Enter that finishes a running edit tool.
    input: Option<crate::interact::Input>,
}

thread_local! {
    /// The key is read where only the editor is at hand: it waits here for the next frame.
    static KEY: RefCell<Option<Slow>> = const { RefCell::new(None) };
    static WAS_SLOW: Cell<bool> = const { Cell::new(false) };
}

/// True when the plan's Delete key is put off until its card is on screen.
pub(crate) fn hold_delete_key(ed: &Editor) -> bool {
    if !ed.bg || ed.selection.is_empty() || !(WAS_SLOW.get() || large(ed)) {
        return false;
    }
    KEY.with_borrow_mut(|k| {
        k.get_or_insert_with(|| Slow {
            id: "mod.delete".into(),
            frames: 2,
            revision: ed.revision,
            selection: ed.selection.clone(),
            key: true,
            input: None,
        });
    });
    true
}

/// True when the input that makes `t` write its elements is put off until its card is on screen.
pub(crate) fn hold_tool_step(ed: &Editor, t: &crate::modify_tools::ModTool, i: crate::interact::Input) -> bool {
    if !ed.bg || !(WAS_SLOW.get() || t.targets.len() >= LARGE) {
        return false;
    }
    KEY.with_borrow_mut(|k| {
        *k = Some(Slow {
            id: t.op.command().into(),
            frames: 2,
            revision: ed.revision,
            selection: ed.selection.clone(),
            key: false,
            input: Some(i),
        });
    });
    true
}

#[derive(Default)]
pub(crate) struct SlowSteps {
    pending: Option<Slow>,
}

fn large(ed: &Editor) -> bool {
    ed.selection.len() >= LARGE || crate::selection::all(ed).len() >= LARGE
}

impl EditorApp {
    /// True when `id` was put off until its card is on screen.
    pub(crate) fn defer_step(&mut self, id: &str) -> bool {
        let id = self.sh.reg.resolve(id).to_string();
        if !self.ed.bg || !matches!(id.as_str(), "edit.undo" | "edit.redo" | "mod.delete" | "edit.cut" | "edit.paste_aligned") {
            return false;
        }
        // a second press while the first waits would act on a model not yet changed
        if self.slow.pending.is_some() {
            return true;
        }
        // a step that took a second or more, whatever the size said, announces the next one
        if !(WAS_SLOW.get() || large(&self.ed)) {
            return false;
        }
        self.slow.pending = Some(Slow {
            id,
            frames: 2,
            revision: self.ed.revision,
            selection: self.ed.selection.clone(),
            key: false,
            input: None,
        });
        true
    }
}

pub(super) fn frame(a: &mut EditorApp, ctx: &egui::Context) {
    if let Some(k) = KEY.take() {
        if a.slow.pending.is_none() {
            a.slow.pending = Some(k);
        } else if k.input.is_some() {
            crate::interact::sessions::modify::release(&mut a.ed, None);
        }
    }
    let Some(s) = a.slow.pending.as_mut() else { return };
    ctx.request_repaint();
    let text = match a.sh.reg.get(&s.id) {
        Some(c) => a.sh.cat.t(&c.label_key()),
        None => s.id.clone(),
    };
    egui::Area::new(egui::Id::new("ddc.slow_step"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| ui.label(format!("{text}…")));
        });
    if s.frames > 0 {
        s.frames -= 1;
        return;
    }
    run(a);
}

/// Runs the step that waited, unless what it was asked for has changed.
fn run(a: &mut EditorApp) {
    let Some(s) = a.slow.pending.take() else { return };
    if a.ed.revision != s.revision || a.ed.selection != s.selection {
        crate::interact::sessions::modify::release(&mut a.ed, None);
        return;
    }
    let t = Instant::now();
    if s.input.is_some() {
        crate::interact::sessions::modify::release(&mut a.ed, s.input);
    } else if s.key {
        crate::view_gfx_ui::delete_key(&mut a.ed);
    } else {
        a.run_as(&s.id, |a| a.run_cmd(&s.id));
    }
    let secs = t.elapsed().as_secs_f64();
    WAS_SLOW.set(secs >= 1.0);
    if let (true, Some(status)) = (secs >= 1.0, a.ed.status.as_mut()) {
        status.push_str(&format!(" ({})", crate::jobs::clock(secs)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_on_a_slow_model_waits_for_its_card_and_runs_once() {
        let mut a = crate::layout_contract::app_in(ddc_ui::Lang::En);
        a.ed.commit_walls(vec![(ddc_geom::v2(0.0, 0.0), ddc_geom::v2(6.0, 0.0))]);
        a.ed.bg = true;
        WAS_SLOW.set(true);
        a.run("edit.undo");
        a.run("edit.undo");
        assert_eq!(a.ed.walls.len(), 1, "nothing changes before the card is on screen");
        run(&mut a);
        assert!(a.ed.walls.is_empty());
        assert!(a.slow.pending.is_none());
    }

    #[test]
    fn cutting_on_a_slow_model_waits_for_its_card() {
        let mut a = crate::layout_contract::app_in(ddc_ui::Lang::En);
        a.ed.commit_walls(vec![(ddc_geom::v2(0.0, 0.0), ddc_geom::v2(6.0, 0.0))]);
        a.ed.bg = true;
        WAS_SLOW.set(true);
        a.ed.selection = vec![Sel::Wall(a.ed.walls[0].id)];
        a.run("edit.cut");
        assert_eq!(a.ed.walls.len(), 1, "nothing changes before the card is on screen");
        run(&mut a);
        assert!(a.ed.walls.is_empty());
    }

    #[test]
    fn the_delete_key_of_the_plan_waits_like_the_command() {
        let mut a = crate::layout_contract::app_in(ddc_ui::Lang::En);
        a.ed.commit_walls(vec![(ddc_geom::v2(0.0, 0.0), ddc_geom::v2(6.0, 0.0))]);
        a.ed.bg = true;
        WAS_SLOW.set(true);
        a.ed.selection = vec![Sel::Wall(a.ed.walls[0].id)];
        assert!(hold_delete_key(&a.ed));
        assert_eq!(a.ed.walls.len(), 1);
        a.slow.pending = KEY.take();
        run(&mut a);
        assert!(a.ed.walls.is_empty());
    }

    /// One slow wall, picked.
    fn slow_wall() -> EditorApp {
        let mut a = crate::layout_contract::app_in(ddc_ui::Lang::En);
        a.ed.commit_walls(vec![(ddc_geom::v2(0.0, 0.0), ddc_geom::v2(6.0, 0.0))]);
        a.ed.bg = true;
        WAS_SLOW.set(true);
        a.ed.selection = vec![Sel::Wall(a.ed.walls[0].id)];
        a
    }

    fn feed(a: &mut EditorApp, event: egui::Event, modifiers: egui::Modifiers, act: fn(&mut EditorApp, &egui::Context)) {
        let ctx = ddc_ui::theme::headless_ctx();
        ctx.set_fonts(ddc_ui::theme::font_definitions());
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0))),
            modifiers,
            events: vec![event],
            ..Default::default()
        };
        let _ = ctx.run(input, |c| act(a, c));
    }

    #[test]
    fn ctrl_x_waits_for_the_card_like_the_command() {
        let mut a = slow_wall();
        feed(&mut a, egui::Event::Cut, egui::Modifiers::COMMAND, crate::clip_tools::frame);
        assert_eq!(a.ed.walls.len(), 1, "nothing changes before the card is on screen");
        run(&mut a);
        assert!(a.ed.walls.is_empty());
    }

    #[test]
    fn ctrl_shift_v_waits_for_the_card_like_the_command() {
        let mut a = slow_wall();
        a.run("edit.copy");
        a.ed.delete_selection();
        let keys = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
        feed(&mut a, egui::Event::Paste("x".into()), keys, crate::clip_tools::frame);
        assert!(a.ed.walls.is_empty(), "nothing changes before the card is on screen");
        run(&mut a);
        assert_eq!(a.ed.walls.len(), 1);
    }

    #[test]
    fn the_delete_key_in_3d_waits_like_the_command() {
        let mut a = slow_wall();
        a.view3d = true;
        let key = egui::Event::Key {
            key: egui::Key::Delete,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        feed(&mut a, key, egui::Modifiers::NONE, crate::edit3d::pre_input);
        assert_eq!(a.ed.walls.len(), 1, "nothing changes before the card is on screen");
        run(&mut a);
        assert!(a.ed.walls.is_empty());
    }

    /// The click that ends a tool waits, what is clicked meanwhile is not taken, and the edit is
    /// the one asked for.
    #[test]
    fn the_last_click_of_an_edit_tool_waits_for_the_card() {
        use crate::interact::sessions::modify;
        use crate::wall_tool::Event;
        for typed in [false, true] {
            let mut a = slow_wall();
            assert!(a.run("mod.move"));
            a.ed.handle(Event::Click(ddc_geom::v2(1.0, 1.0)));
            assert!(KEY.with_borrow(|k| k.is_none()), "the base point is only a beginning");
            a.ed.handle(Event::Move(ddc_geom::v2(1.0, 3.0)));
            if typed {
                "2000".chars().for_each(|c| a.ed.handle(Event::Char(c)));
                a.ed.handle(Event::Key(crate::wall_tool::Key::Enter));
            } else {
                a.ed.handle(Event::Click(ddc_geom::v2(1.0, 3.0)));
            }
            assert!(a.ed.walls[0].a.y.abs() < 1e-9, "nothing changes before the card is on screen");
            a.ed.handle(Event::Move(ddc_geom::v2(9.0, 9.0)));
            a.ed.handle(Event::Click(ddc_geom::v2(9.0, 9.0)));
            a.slow.pending = KEY.take();
            assert_eq!(a.slow.pending.as_ref().map(|s| s.id.as_str()), Some("mod.move"));
            run(&mut a);
            assert!((a.ed.walls[0].a.y - 2.0).abs() < 1e-6, "typed {typed}: {:?}", a.ed.walls[0].a);
            assert!(!modify::running(&a.ed), "typed {typed}");
        }
    }

    #[test]
    fn a_step_is_dropped_when_the_selection_changed_under_it() {
        let mut a = crate::layout_contract::app_in(ddc_ui::Lang::En);
        a.ed.commit_walls(vec![(ddc_geom::v2(0.0, 0.0), ddc_geom::v2(6.0, 0.0))]);
        a.ed.bg = true;
        WAS_SLOW.set(true);
        a.ed.selection = vec![Sel::Wall(a.ed.walls[0].id)];
        a.run("mod.delete");
        a.ed.selection.clear();
        run(&mut a);
        assert_eq!(a.ed.walls.len(), 1);
    }
}
