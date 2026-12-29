// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! On-canvas navigation help of the mouse schemes: buttons for touchpads and mice without a
//! middle button, and the card shown at the first start or once after the change.

use super::overlay::frame;
use crate::nav_scheme::{self, Hand, Scheme};
use crate::viewport::Viewport;
use ddc_ui::widgets::Button;
use egui::{Align2, Rect};

/// Buttons at the right edge (at the left one in a right-to-left language): the left button orbits,
/// pans (sticky until pressed again or Esc), the view zooms, also while the button is held, or
/// fits at once. Not drawn in the classic scheme (the left drag orbits there).
pub(super) fn controls(ctx: &egui::Context, id: egui::Id, v: &mut Viewport, rect: Rect) -> Option<Rect> {
    if nav_scheme::current() == Scheme::Classic || v.nav.walk.is_some() {
        v.nav.hand = None;
        return None;
    }
    if v.nav.hand.is_some() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        v.nav.hand = None;
    }
    let t = |k: &str| v.nav.t(k).to_owned();
    let rows = [
        (Some(Hand::Orbit), t("v3d.nav.orbit"), t("v3d.nav.orbit_tip")),
        (Some(Hand::Pan), t("v3d.nav.pan"), t("v3d.nav.pan_tip")),
        (None, t("v3d.nav.fit"), t("v3d.nav.fit_tip")),
    ];
    let zoom = [("+", t("cmd.view.zoom_in"), 1.0), ("\u{2212}", t("cmd.view.zoom_out"), -1.0)];
    let rtl = v.nav.labels_lang.is_some_and(|l| l.is_rtl());
    let nav_id = id.with("v3d_nav");
    let size = ddc_ui::z::on_view_rect(ctx, nav_id).map_or(egui::Vec2::ZERO, |r| r.size());
    let cube = super::cube::taken(rect, ddc_ui::theme::of(ctx).d().control);
    // a pane too low for the column under the cube has the buttons in a row along its bottom
    let column = ctx.data(|d| d.get_temp::<egui::Vec2>(nav_id.with("column")));
    let row = column.is_some_and(|c| !fits(rect, cube, c, rtl));
    let at = if row { in_row(rect, cube, size, rtl) } else { place(rect, cube, size, rtl) };
    let (mut asked, mut held, mut down) = (0.0, v.nav.zoom_btn_held, false);
    let mut fit = false;
    let mut hand = v.nav.hand;
    let dark = v.dark;
    let r = ddc_ui::z::on_view(ctx, nav_id, Align2::LEFT_TOP, at, rect, |ui| {
        frame(dark).show(ui, |ui| {
            let body = |ui: &mut egui::Ui| {
                let th = ddc_ui::theme::of(ui.ctx());
                for (h, name, tip) in &rows {
                    match h {
                        Some(h) => {
                            let on = hand == Some(*h);
                            let b = if on { Button::primary(name) } else { Button::secondary(name) };
                            if b.small().tooltip(tip, "").show(ui, &th).clicked() {
                                hand = if on { None } else { Some(*h) };
                            }
                        }
                        None => {
                            ui.horizontal(|ui| {
                                for (sign, tip, dir) in &zoom {
                                    let r = Button::secondary(sign).small().tooltip(tip, "").show(ui, &th);
                                    if r.is_pointer_button_down_on() {
                                        down = true;
                                        asked += dir * held_zoom(ui, &mut held);
                                    } else if r.clicked() && !held {
                                        asked += dir * crate::nav_keys::BUTTON_NOTCHES;
                                    }
                                }
                            });
                            if Button::secondary(name).small().tooltip(tip, "").show(ui, &th).clicked() {
                                fit = true;
                            }
                        }
                    }
                }
            };
            if row {
                ui.horizontal(body);
            } else {
                crate::ui_kit::column(ui, body);
            }
        });
    });
    // placed by the size of the last frame: a new form needs one more
    let turned = ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new("layout.v3d_nav"), (rect, r));
        if !row {
            d.insert_temp(nav_id.with("column"), r.size());
        }
        let was = d.get_temp::<bool>(nav_id.with("row"));
        d.insert_temp(nav_id.with("row"), row);
        was != Some(row)
    });
    v.nav.hand = hand;
    v.nav.zoom_btn += asked;
    v.nav.zoom_btn_held = held && down;
    if asked != 0.0 || turned {
        ctx.request_repaint();
    }
    if fit {
        v.fit_asked();
    }
    Some(r)
}

/// Space between the buttons and the edge of the view, and what stands beside them.
const GAP: f32 = 8.0;

/// The buttons, one under the other, have room at the edge of the view beside or under the cube.
fn fits(rect: Rect, cube: Rect, size: egui::Vec2, rtl: bool) -> bool {
    let r = Rect::from_min_size(place(rect, cube, size, rtl), size);
    rect.contains_rect(r) && (r.right() >= rect.right() - 2.0 * GAP || r.left() <= rect.left() + 2.0 * GAP)
}

/// Upper left corner of the buttons in a row: the bottom corner on their side, clear of the cube.
fn in_row(rect: Rect, cube: Rect, size: egui::Vec2, rtl: bool) -> egui::Pos2 {
    let x = if rtl { rect.left() + GAP } else { (rect.right() - GAP - size.x).max(rect.left()) };
    let at = egui::pos2(x, rect.bottom() - GAP - size.y);
    if Rect::from_min_size(at, size).intersects(cube) {
        return egui::pos2((cube.left() - GAP - size.x).max(rect.left()), at.y);
    }
    at
}

/// Upper left corner of the buttons (`size`) in the view: at the middle of its edge, in a lower
/// view under the view cube, and beside the cube where there is no room under it.
fn place(rect: Rect, cube: Rect, size: egui::Vec2, rtl: bool) -> egui::Pos2 {
    let x = if rtl { rect.left() + GAP } else { rect.right() - GAP - size.x };
    let middle = Rect::from_min_size(egui::pos2(x, rect.center().y - size.y / 2.0), size);
    let cube = cube.expand(GAP);
    if !middle.intersects(cube) {
        middle.min
    } else if cube.bottom() + size.y + GAP <= rect.bottom() {
        egui::pos2(x, cube.bottom())
    } else {
        egui::pos2((cube.left() - size.x).max(rect.left()), middle.top())
    }
}

/// Notches of this frame for a zoom button that is down; `held` once it is no short press.
fn held_zoom(ui: &egui::Ui, held: &mut bool) -> f32 {
    let (since, dt) = ui.input(|i| (i.pointer.press_start_time().map(|t| i.time - t), i.stable_dt.clamp(0.0, 0.1)));
    *held |= since.is_some_and(|s| s >= crate::nav_keys::HOLD_S);
    ui.ctx().request_repaint();
    if *held { crate::nav_keys::HOLD_NOTCHES_S * dt } else { 0.0 }
}

/// First-start card, or the note for people who used the program before: what the buttons do
/// now, and the way to another scheme. It stays until closed (a note) or until the first action
/// in the view (the first-start card).
pub(super) fn card(ctx: &egui::Context, id: egui::Id, v: &mut Viewport, rect: Rect, acted: bool) -> Option<Rect> {
    if nav_scheme::seen() {
        return None;
    }
    let changed = nav_scheme::existing_user();
    if !changed && nav_scheme::first_card_off() {
        return None;
    }
    let card_id = id.with("v3d_nav_card");
    let over = ddc_ui::z::on_view_rect(ctx, card_id)
        .is_some_and(|r| ctx.pointer_hover_pos().is_some_and(|p| r.contains(p)));
    if acted && !changed && !over {
        nav_scheme::dismiss();
        return None;
    }
    let t = |k: &str| v.nav.t(k).to_owned();
    let (title, body) = if changed {
        (t("v3d.nav.card_changed"), t("v3d.nav.card_changed_body"))
    } else {
        (t("v3d.nav.card_new"), t(nav_scheme::hint_key()))
    };
    let (ok, other_a, other_b) = (t("v3d.nav.card_ok"), t("v3d.nav.card_game"), t("v3d.nav.card_classic"));
    let back = t("v3d.nav.card_back");
    let mut act: Option<Option<Scheme>> = None;
    let at = rect.center_top() + egui::vec2(0.0, 56.0);
    let dark = v.dark;
    let r = ddc_ui::z::on_view(ctx, card_id, Align2::CENTER_TOP, at, rect, |ui| {
        frame(dark).show(ui, |ui| {
            ui.set_max_width(420.0);
            ui.strong(title);
            ui.label(body);
            let th = ddc_ui::theme::of(ui.ctx());
            ui.horizontal_wrapped(|ui| {
                if Button::primary(&ok).show(ui, &th).clicked() {
                    act = Some(None);
                }
                if changed {
                    if Button::secondary(&back).show(ui, &th).clicked() {
                        act = Some(Some(Scheme::Classic));
                    }
                } else {
                    if Button::quiet(&other_a).show(ui, &th).clicked() {
                        act = Some(Some(Scheme::Game));
                    }
                    if Button::quiet(&other_b).show(ui, &th).clicked() {
                        act = Some(Some(Scheme::Classic));
                    }
                }
            });
        });
    });
    match act {
        Some(Some(s)) => nav_scheme::choose(s),
        Some(None) => nav_scheme::dismiss(),
        None => {}
    }
    Some(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One of four panes: the column has no room under the cube, so the buttons lie in a row at the
    /// bottom and not before the middle of the model; a full view keeps the column.
    #[test]
    fn a_low_pane_has_the_buttons_in_a_row_at_its_bottom() {
        let (column, row) = (egui::vec2(140.0, 104.0), egui::vec2(260.0, 32.0));
        let pane = Rect::from_min_size(egui::pos2(500.0, 520.0), egui::vec2(490.0, 260.0));
        let cube = super::super::cube::taken(pane, 28.0);
        assert!(!fits(pane, cube, column, false), "cube {cube:?}");
        for rtl in [false, true] {
            let r = Rect::from_min_size(in_row(pane, cube, row, rtl), row);
            assert!(pane.contains_rect(r) && !r.intersects(cube), "{r:?} and the cube {cube:?}");
            assert!(r.top() > pane.center().y + 40.0, "{r:?} is before the model");
        }
        let full = Rect::from_min_size(egui::pos2(40.0, 200.0), egui::vec2(1000.0, 620.0));
        assert!(fits(full, super::super::cube::taken(full, 28.0), column, false));
    }
}
