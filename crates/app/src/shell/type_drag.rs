// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A family or type dragged into a view from the project browser or the library: over the plan its
//! tool draws the preview, the release places it. A wall, floor or beam gets its first point there.

use super::type_dialog::Fam;
use crate::editor::Editor;
use crate::tools::component::{self, HostHint, Pick};
use crate::tools::{arm_typed, Kind};
use crate::wall_tool::{Event, Mode};
use ddc_geom::V2;
use ddc_model::Model;
use egui::DragAndDrop;

/// What the drag of a wall, floor or member type carries.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TypeDrag {
    pub fam: Fam,
    pub id: i64,
}

/// Beam when only beams have this section, else column.
pub(crate) fn member_kind(m: &Model, id: i64) -> Kind {
    let n = |table: &str| -> i64 {
        let q = format!("SELECT count(*) FROM {table} WHERE mtype=?1");
        m.sql().query_row(&q, [id], |r| r.get(0)).unwrap_or(0)
    };
    if n("beam") > 0 && n("col") == 0 {
        Kind::Beam
    } else {
        Kind::StructColumn
    }
}

/// Starts the tool that builds `d`.
pub(crate) fn arm(ed: &mut Editor, d: TypeDrag, lang: ddc_ui::Lang) {
    match d.fam {
        Fam::Wall => {
            ed.set_mode(Mode::Polyline);
            if let Some(i) = ed.types.iter().position(|t| t.id == d.id) {
                ed.current_type = i;
            }
        }
        Fam::Slab => arm_typed(ed, Kind::Floor, d.id, lang),
        Fam::Member => {
            let kind = member_kind(&ed.model, d.id);
            arm_typed(ed, kind, d.id, lang);
        }
        Fam::Mep => {}
    }
}

/// `d`, with its tool running, released at `p`: a column stands there, the others start there.
fn put(ed: &mut Editor, d: TypeDrag, p: V2) {
    let column = ed.model_tool().is_some_and(|a| a.kind == Kind::StructColumn);
    ed.handle(Event::Move(p));
    ed.handle(Event::Click(p));
    if d.fam == Fam::Member && column {
        ed.set_mode(Mode::Select);
    }
}

/// One frame of the plan under a drag; `on`: the tool of the dragged thing runs for its preview.
pub(crate) fn over_plan(ed: &mut Editor, resp: &egui::Response, on: &mut bool, to_w: impl Fn(egui::Pos2) -> V2) {
    let (pick, ty) = (resp.dnd_hover_payload::<Pick>(), resp.dnd_hover_payload::<TypeDrag>());
    let at = resp.ctx.pointer_latest_pos().map(to_w);
    let (Some(p), true) = (at, pick.is_some() || ty.is_some()) else {
        if std::mem::take(on) {
            ed.set_mode(Mode::Select);
        }
        return;
    };
    resp.ctx.set_cursor_icon(egui::CursorIcon::Copy);
    if !std::mem::replace(on, true) {
        match (&pick, &ty) {
            (Some(k), _) => component::arm_with(ed, k, crate::ui_lang()),
            (_, Some(t)) => arm(ed, **t, crate::ui_lang()),
            _ => {}
        }
    }
    ed.handle(Event::Move(p));
    resp.ctx.request_repaint();
    if !resp.ctx.input(|i| i.pointer.any_released()) {
        return;
    }
    *on = false;
    DragAndDrop::clear_payload(&resp.ctx);
    if let Some(k) = pick {
        ed.set_mode(Mode::Select);
        if let Err(e) = component::place(ed, &k, p, HostHint::Auto) {
            ed.status = Some(e);
        }
    } else if let Some(t) = ty {
        put(ed, *t, p);
    }
}

/// A type released over the 3D view at `p` of the level: a column stands there, for the others
/// the tool starts. True when the release was one of these.
pub(crate) fn over_3d(ed: &mut Editor, ctx: &egui::Context, p: Option<V2>) -> bool {
    if !DragAndDrop::has_payload_of_type::<TypeDrag>(ctx) {
        return false;
    }
    ctx.set_cursor_icon(egui::CursorIcon::Copy);
    if !ctx.input(|i| i.pointer.any_released()) {
        return true;
    }
    if let Some(d) = DragAndDrop::take_payload::<TypeDrag>(ctx) {
        arm(ed, *d, crate::ui_lang());
        let column = ed.model_tool().is_some_and(|a| a.kind == Kind::StructColumn);
        if let (Some(p), true) = (p, column) {
            put(ed, *d, p);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event as Ev, Pos2};

    /// Drags `load` from a strip at the left onto the middle of the plan, as a mouse does.
    fn drag<T: Clone + Send + Sync + 'static>(ed: &mut Editor, load: T, release: bool) {
        let mut th = ddc_ui::Theme::new(ddc_ui::Mode::Light, ddc_ui::Density::Comfortable);
        let tok = crate::ui_kit::from_theme(&th);
        let ctx = ddc_ui::theme::headless_ctx();
        let mut view = crate::plan_view::PlanView::default();
        let area = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, 640.0));
        let mut frame = |ed: &mut Editor, events: Vec<Ev>| {
            let raw = egui::RawInput { screen_rect: Some(area), events, ..Default::default() };
            let _ = ctx.run(raw, |ctx| {
                let _ = th.apply(ctx);
                egui::SidePanel::left("tree").exact_width(100.0).show(ctx, |ui| {
                    let r = ui.allocate_response(egui::vec2(80.0, 200.0), egui::Sense::click_and_drag());
                    r.dnd_set_drag_payload(load.clone());
                });
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| view.show(ui, ed, &tok));
            });
        };
        let btn = |pos, pressed| Ev::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let (from, to) = (Pos2::new(40.0, 80.0), Pos2::new(560.0, 330.0));
        for events in [
            vec![],
            vec![],
            vec![Ev::PointerMoved(from)],
            vec![btn(from, true)],
            vec![Ev::PointerMoved(Pos2::new(70.0, 90.0))],
            vec![Ev::PointerMoved(to)],
            vec![],
        ] {
            frame(ed, events);
        }
        if release {
            frame(ed, vec![btn(to, false)]);
        } else {
            frame(ed, vec![Ev::PointerMoved(from)]);
        }
        frame(ed, vec![]);
    }

    fn count(ed: &Editor, table: &str) -> i64 {
        ed.model.sql().query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn a_dragged_column_type_stands_where_it_is_released() {
        let mut ed = Editor::new_in_memory().unwrap();
        let shape = ddc_model::MemberShape::Rect { b: 0.25, h: 0.7 };
        let id = ed.model.add_member_type("Own section", &shape, "Concrete").unwrap();
        drag(&mut ed, TypeDrag { fam: Fam::Member, id }, false);
        assert_eq!(count(&ed, "col"), 0, "taken back to the tree");
        assert!(!ed.tool_armed(), "and no tool stays");
        drag(&mut ed, TypeDrag { fam: Fam::Member, id }, true);
        assert_eq!(count(&ed, "col"), 1);
        assert!(!ed.tool_armed());
        ed.undo();
        assert_eq!(count(&ed, "col"), 0, "one undo step");
    }

    #[test]
    fn a_dragged_wall_type_starts_a_wall_of_it() {
        let mut ed = Editor::new_in_memory().unwrap();
        let layer = ddc_model::LayerSpec { material: "Brick".into(), thickness: 0.2 };
        let id = ed.model.add_wall_type("Spare", &[layer]).unwrap();
        ed.reload().unwrap();
        drag(&mut ed, TypeDrag { fam: Fam::Wall, id }, true);
        assert_eq!(ed.wall_mode(), Mode::Polyline);
        assert_eq!(ed.types[ed.current_type].id, id);
        ed.handle(Event::Move(ddc_geom::v2(9.0, 7.0)));
        ed.handle(Event::Click(ddc_geom::v2(9.0, 7.0)));
        assert_eq!(count(&ed, "wall"), 1, "the release was its first point");
    }

    #[test]
    fn a_dragged_family_is_placed_once() {
        let mut ed = Editor::new_in_memory().unwrap();
        ed.model.load_library_family("Table").unwrap();
        ed.reload().unwrap();
        let ty: String = ed.model.sql().query_row("SELECT name FROM comp_type ORDER BY id", [], |r| r.get(0)).unwrap();
        drag(&mut ed, Pick { family: "Table".into(), ty, def: None }, true);
        assert_eq!(count(&ed, "comp"), 1);
        assert!(!ed.tool_armed());
    }
}
