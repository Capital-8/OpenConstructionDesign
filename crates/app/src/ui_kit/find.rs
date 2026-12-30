// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! "Find property" over the Properties: found names are marked where they stand, the current one
//! is scrolled into sight, Enter goes to the next. The rows stay editable in their own places.

use ddc_ui::theme::{icon_size, space};
use ddc_ui::widgets::field::TextField;
use ddc_ui::Catalog;
use egui::{self, Rect};

/// Passes a jump lasts: opened sections and a new grid take one to find their places.
const JUMP: u8 = 3;

#[derive(Clone, Default)]
struct Find {
    query: String,
    /// The current one of the found rows.
    at: usize,
    /// Rows found in the last frame.
    total: usize,
    jump: u8,
}

/// The search while the rows of one frame are drawn.
struct Pass {
    words: Vec<String>,
    at: usize,
    seen: usize,
    jump: bool,
}

thread_local! {
    static PASS: std::cell::RefCell<Option<Pass>> = const { std::cell::RefCell::new(None) };
}

fn state_id() -> egui::Id {
    egui::Id::new("ddc.props.find")
}

pub fn find_id() -> egui::Id {
    egui::Id::new("ddc.props.find.field")
}

/// Whether the panel being drawn shows the search, and where its head left room for it.
#[derive(Clone, Copy, Default)]
enum Slot {
    #[default]
    Off,
    Wanted,
    At(Rect),
}

fn slot_id() -> egui::Id {
    egui::Id::new("ddc.props.find.slot")
}

/// The panel drawn next has a search: its head leaves room for the field with [`slot`].
pub fn want_slot(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(slot_id(), Slot::Wanted));
}

/// Leaves room for the field below the head of the panel, when the search is wanted.
pub fn slot(ui: &mut egui::Ui) {
    if !matches!(ui.data(|d| d.get_temp(slot_id())), Some(Slot::Wanted)) {
        return;
    }
    let st: Find = ui.data(|d| d.get_temp(state_id())).unwrap_or_default();
    let mut h = ddc_ui::theme::of(ui.ctx()).d().control + 2.0 * space::XS;
    if !st.query.trim().is_empty() {
        h += ui.text_style_height(&egui::TextStyle::Small) + ui.spacing().item_spacing.y;
    }
    let (_, rect) = ui.allocate_space(egui::vec2(ui.available_width(), h));
    ui.data_mut(|d| d.insert_temp(slot_id(), Slot::At(rect)));
}

/// The field in the room of [`slot`]; it stays at the top while the rows scroll. Drawn after
/// the rows, so it lies over them.
pub fn bar_in_slot(ui: &mut egui::Ui, cat: &Catalog) {
    let slot = ui.data(|d| d.get_temp(slot_id())).unwrap_or_default();
    ui.data_mut(|d| d.insert_temp(slot_id(), Slot::Off));
    let Slot::At(rect) = slot else { return };
    let down = (ui.clip_rect().top() - rect.top()).max(0.0);
    let rect = rect.translate(egui::vec2(0.0, down));
    if down > 0.0 {
        ui.painter().rect_filled(rect, 0.0, ui.visuals().panel_fill);
        // a click beside the field must not reach a row under it
        ui.interact(rect, slot_id().with("under"), egui::Sense::click());
    }
    let layout = *ui.layout();
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("ddc.props.find").layout(layout));
    child.add_space(space::XS);
    find_bar(&mut child, cat);
}

/// The search field above the rows, with the number of the current row and of all found ones.
pub fn find_bar(ui: &mut egui::Ui, cat: &Catalog) {
    let th = ddc_ui::theme::of(ui.ctx());
    let mut st: Find = ui.data(|d| d.get_temp(state_id())).unwrap_or_default();
    let was = st.query.clone();
    let hint = cat.t("props.find");
    let tip = cat.t("library.search_clear");
    let w = ui.available_width();
    let r = TextField::new(&mut st.query)
        .id(find_id())
        .hint(&hint)
        .labelled_by(find_id().with("lbl"), &hint)
        .width(w)
        .search("find", space::SM, space::SM + icon_size::SM + space::SM, &tip)
        .show(ui, &th)
        .response;
    let (enter, back) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.modifiers.shift));
    if st.query != was {
        (st.at, st.jump) = (0, JUMP);
    } else if enter && (r.has_focus() || r.lost_focus()) && st.total > 0 {
        st.at = (st.at + if back { st.total - 1 } else { 1 }) % st.total;
        st.jump = JUMP;
        r.request_focus();
    }
    if !st.query.trim().is_empty() {
        let text = match st.total {
            0 => cat.t("empty.browser_search.title"),
            n => crate::tr(
                "imported_props.filter.count",
                &[("shown", &(st.at.min(n - 1) + 1).to_string()), ("total", &n.to_string())],
            ),
        };
        let c = super::weak(ui);
        ui.label(egui::RichText::new(text).text_style(egui::TextStyle::Small).color(c));
    }
    ui.add_space(space::XS);
    ui.data_mut(|d| d.insert_temp(state_id(), st));
}

/// Draws the rows with the search of [`find_bar`] on them.
pub fn finding<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let st: Find = ui.data(|d| d.get_temp(state_id())).unwrap_or_default();
    let words: Vec<String> = st.query.to_lowercase().split_whitespace().map(str::to_owned).collect();
    if words.is_empty() {
        return add(ui);
    }
    let pass = Pass { words, at: st.at, seen: 0, jump: st.jump > 0 };
    let outer = PASS.with(|p| p.borrow_mut().replace(pass));
    let out = add(ui);
    let done = PASS.with(|p| std::mem::replace(&mut *p.borrow_mut(), outer));
    let total = done.map_or(0, |p| p.seen);
    let next = Find { at: st.at.min(total.saturating_sub(1)), total, jump: st.jump.saturating_sub(1), ..st };
    if st.jump > 0 || total != st.total {
        ui.ctx().request_repaint();
    }
    ui.data_mut(|d| d.insert_temp(state_id(), next));
    out
}

/// Rows are being searched: every section shows its rows.
pub(super) fn active() -> bool {
    PASS.with(|p| p.borrow().is_some())
}

/// Marks the row `name` at `rect` when it is one of the found; call before its text is painted.
pub(super) fn mark(ui: &egui::Ui, name: &str, rect: Rect) {
    let hit = PASS.with(|p| {
        let mut p = p.borrow_mut();
        let p = p.as_mut()?;
        let name = name.to_lowercase();
        if name.is_empty() || !p.words.iter().all(|w| name.contains(w)) {
            return None;
        }
        let current = p.seen == p.at;
        p.seen += 1;
        Some((current, current && p.jump))
    });
    let Some((current, jump)) = hit else { return };
    let sel = ui.visuals().selection;
    let rect = rect.expand2(egui::vec2(2.0, 0.0));
    ui.painter().rect_filled(rect, 3.0, sel.bg_fill.gamma_multiply(if current { 0.6 } else { 0.25 }));
    if current {
        ui.painter().rect_stroke(rect, 3.0, sel.stroke, egui::StrokeKind::Inside);
    }
    if jump {
        ui.scroll_to_rect(rect, Some(egui::Align::Center));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(ctx: &egui::Context, events: Vec<egui::Event>) -> f32 {
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 300.0));
        let mut offset = 0.0;
        let cat = Catalog::new(ddc_ui::i18n::Lang::En);
        let _ = ctx.run(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                offset = egui::ScrollArea::vertical()
                    .show(ui, |ui| {
                        want_slot(ui.ctx());
                        finding(ui, |ui| {
                            slot(ui);
                            crate::ui_kit::props(ui, "find_rows", |ui| {
                                for i in 0..60 {
                                    crate::ui_kit::kv(ui, &format!("Row {i}"), "1");
                                }
                                crate::ui_kit::kv(ui, "Sill height", "900 mm");
                            });
                            if crate::ui_kit::heading_keyed(ui, "find_closed", "Closed", None) {
                                crate::ui_kit::props(ui, "find_more", |ui| crate::ui_kit::kv(ui, "Head height", "2100 mm"));
                            }
                        });
                        bar_in_slot(ui, &cat);
                    })
                    .state
                    .offset
                    .y;
            });
        });
        offset
    }

    fn state(ctx: &egui::Context) -> (usize, usize) {
        let st: Find = ctx.data(|d| d.get_temp(state_id())).unwrap();
        (st.at, st.total)
    }

    #[test]
    fn typing_finds_rows_in_closed_sections_and_enter_goes_on() {
        let ctx = egui::Context::default();
        ddc_ui::theme::install_fonts(&ctx);
        ctx.data_mut(|d| d.insert_persisted(crate::ui_kit::section_id("find_closed"), false));
        frame(&ctx, vec![]);
        ctx.memory_mut(|m| m.request_focus(find_id()));
        frame(&ctx, vec![]);
        frame(&ctx, vec![egui::Event::Text("height".into())]);
        let mut at = 0.0;
        for _ in 0..60 {
            at = frame(&ctx, vec![]);
        }
        assert_eq!(state(&ctx), (0, 2), "the closed section is searched too");
        assert!(at > 100.0, "the found row is scrolled into sight: {at}");
        let field = ctx.read_response(find_id()).expect("the field stays drawn").rect;
        assert!(field.top() >= 0.0 && field.bottom() < 80.0, "it stays at the top: {field:?}");
        let enter = |pressed| egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
        for want in [1, 0] {
            frame(&ctx, vec![enter(true)]);
            frame(&ctx, vec![enter(false)]);
            assert_eq!(state(&ctx), (want, 2));
        }
        let open: Option<bool> = ctx.data_mut(|d| d.get_persisted(crate::ui_kit::section_id("find_closed")));
        assert_eq!(open, Some(false), "the section stays closed for later");
    }
}
