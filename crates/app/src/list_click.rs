// SPDX-License-Identifier: AGPL-3.0-only
//! A press that only closes an open list must not also act on the drawing under it.

use egui::{Event, Order, PointerButton, Rect};

fn view_id() -> egui::Id {
    egui::Id::new("ddc.list_click.view")
}

fn held_id() -> egui::Id {
    egui::Id::new("ddc.list_click.held")
}

/// Where the views are drawn (the drawing, not its tabs or the panels round it).
pub fn note_view(ctx: &egui::Context, r: Rect) {
    ctx.data_mut(|d| d.insert_temp(view_id(), r));
}

/// Raw-input hook, before egui reads the frame: with a list open, a press on a bare view closes
/// the list and neither it nor its release is seen by anything else.
pub fn guard(ctx: &egui::Context, raw: &mut egui::RawInput) {
    let Some(view) = ctx.data(|d| d.get_temp::<Rect>(view_id())) else { return };
    let mut held = ctx.data(|d| d.get_temp::<bool>(held_id())).unwrap_or(false);
    let open = egui::Popup::is_any_open(ctx);
    let mut close = false;
    raw.events.retain(|e| {
        let Event::PointerButton { pos, button: PointerButton::Primary, pressed, .. } = e else {
            return true;
        };
        if *pressed {
            // floating bars, windows and the list itself lie on higher layers and keep the press
            let bare = ctx.layer_id_at(*pos).map_or(true, |l| l.order == Order::Background);
            held = open && bare && view.contains(*pos);
            close |= held;
            !held
        } else {
            !std::mem::take(&mut held)
        }
    });
    if close {
        egui::Popup::close_all(ctx);
    }
    ctx.data_mut(|d| d.insert_temp(held_id(), held));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(ctx: &egui::Context, at: egui::Pos2, pressed: bool) -> usize {
        let e = Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        let mut raw = egui::RawInput { events: vec![e], ..Default::default() };
        guard(ctx, &mut raw);
        raw.events.len()
    }

    #[test]
    fn a_click_that_closes_a_list_does_not_reach_the_drawing() {
        let ctx = egui::Context::default();
        note_view(&ctx, Rect::from_min_size(egui::pos2(0.0, 100.0), egui::vec2(800.0, 500.0)));
        let (on_view, outside) = (egui::pos2(50.0, 300.0), egui::pos2(50.0, 40.0));
        egui::Popup::open_id(&ctx, egui::Id::new("a list"));
        assert_eq!(run(&ctx, on_view, true), 0);
        assert!(!egui::Popup::is_any_open(&ctx), "the list closes");
        assert_eq!(run(&ctx, on_view, false), 0, "its release goes with it");
        assert_eq!(run(&ctx, on_view, true), 1, "the next click draws");
        assert_eq!(run(&ctx, on_view, false), 1);
        egui::Popup::open_id(&ctx, egui::Id::new("a list"));
        assert_eq!(run(&ctx, outside, true), 1, "a button beside the views still works");
    }
}
