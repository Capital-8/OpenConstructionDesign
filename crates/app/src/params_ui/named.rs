// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The "Named values" window: one size with a name, what it drives, what saving it would change.

use std::cell::RefCell;
use std::sync::Arc;

use ddc_model::{ConstraintRef, Drives, Model, Named, NamedKind, NamedSpec};
use ddc_ui::theme::{space, Role};
use ddc_ui::widgets::{self, Button, TextField};

use crate::editor::{Editor, OpFn, Sel};
use crate::ui_kit as kit;

#[derive(Default)]
struct State {
    open: bool,
    /// The value in the form; None: a new one.
    id: Option<i64>,
    name: String,
    /// A length in the project units, or a formula.
    text: String,
    /// Each link with who held the element numbers when it was made.
    drives: Vec<(Drives, [i64; 2])>,
    /// Links whose element went; an undo brings it back under the same stamp.
    gone: Vec<(Drives, [i64; 2])>,
    storey: usize,
    from: usize,
    to: usize,
    msg: Option<String>,
    /// Plan lines of what saving would move.
    ghosts: Vec<[(f64, f64); 2]>,
    /// Elevations the levels would move to, shown in sections and in 3D.
    levels: Vec<f64>,
}

impl State {
    fn load(&mut self, m: &Model, v: Option<&Named>) {
        *self = State { open: self.open, ..State::default() };
        let Some(v) = v else { return };
        self.id = Some(v.id);
        self.name = v.spec.name.clone();
        self.text = match &v.spec.formula {
            Some(f) => f.clone(),
            None => crate::units::edit_length(v.spec.value, crate::units::active_units()),
        };
        self.drives = v.spec.drives.iter().filter_map(|&d| Some((d, m.drive_stamp(d).ok()??))).collect();
    }

    /// A typed length is a value, anything else a formula.
    fn spec(&self) -> NamedSpec {
        let typed = crate::units::parse_length(&self.text, crate::units::active_units()).ok();
        NamedSpec {
            name: self.name.clone(),
            kind: NamedKind::Length,
            value: typed.unwrap_or(0.0),
            formula: typed.is_none().then(|| self.text.clone()),
            drives: self.drives.iter().map(|l| l.0).collect(),
        }
    }

    /// Sets aside the links whose element is gone, or whose number another element has taken.
    fn prune(&mut self, m: &Model) {
        let there = |l: &(Drives, [i64; 2])| m.drive_stamp(l.0).ok().flatten() == Some(l.1);
        let (back, mut gone): (Vec<_>, Vec<_>) = std::mem::take(&mut self.gone).into_iter().partition(there);
        let (kept, lost): (Vec<_>, Vec<_>) = std::mem::take(&mut self.drives).into_iter().partition(there);
        self.drives = kept;
        self.drives.extend(back);
        gone.extend(lost);
        self.gone = gone;
    }

    /// Saves the form and shows the value as it was stored.
    fn save(&mut self, ed: &mut Editor) -> Result<(), ddc_model::Error> {
        self.prune(&ed.model);
        let (id, spec) = (self.id, self.spec());
        ed.run_op(OpFn(Arc::new(move |m: &mut Model| m.set_named_value(id, &spec).map(|_| ()))))?;
        let name = self.name.trim().to_string();
        let saved = ed.model.named_values().unwrap_or_default();
        self.load(&ed.model, saved.iter().find(|v| v.spec.name == name));
        Ok(())
    }

    /// A size joins the value; an empty field takes the size the element has.
    fn link(&mut self, m: &Model, d: Drives) {
        let Ok(Some(stamp)) = m.drive_stamp(d) else { return };
        if self.drives.iter().any(|l| l.0 == d) {
            return;
        }
        if self.text.trim().is_empty() {
            if let Ok(Some(v)) = m.driven_size(d) {
                self.text = crate::units::edit_length(v, crate::units::active_units());
            }
        }
        self.drives.push((d, stamp));
    }
}

thread_local! {
    static WIN: RefCell<State> = RefCell::new(State::default());
}

pub fn open_window() {
    WIN.with(|w| w.borrow_mut().open = true);
}

/// The dashed lines of the sizes the form would set, drawn while the window is open.
pub(crate) fn paint(painter: &egui::Painter, to_s: &dyn Fn(ddc_geom::math::V2) -> egui::Pos2) {
    WIN.with(|w| {
        let Ok(st) = w.try_borrow() else { return };
        if !st.open || st.ghosts.is_empty() {
            return;
        }
        let color = ddc_ui::theme::of(painter.ctx()).sem().text_secondary;
        for [a, b] in &st.ghosts {
            let ends = [to_s(ddc_geom::math::v2(a.0, a.1)), to_s(ddc_geom::math::v2(b.0, b.1))];
            painter.extend(egui::Shape::dashed_line(&ends, egui::Stroke::new(2.0, color), 6.0, 4.0));
        }
    });
}

/// The elevations shown while the window is open; none when it is closed.
fn shown_levels() -> Vec<f64> {
    WIN.with(|w| w.try_borrow().ok().filter(|s| s.open).map(|s| s.levels.clone()).unwrap_or_default())
}

/// New level lines across a section or elevation; `y_of` places an elevation on the screen.
pub(crate) fn paint_levels(painter: &egui::Painter, rect: egui::Rect, y_of: &dyn Fn(f64) -> f32) {
    let color = ddc_ui::theme::of(painter.ctx()).sem().text_secondary;
    for z in shown_levels() {
        let y = y_of(z);
        let ends = [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)];
        painter.extend(egui::Shape::dashed_line(&ends, egui::Stroke::new(2.0, color), 6.0, 4.0));
    }
}

/// In 3D: the outline of the plan of the walls at each new elevation.
pub(crate) fn paint_3d(app: &crate::shell::EditorApp, ctx: &egui::Context) {
    let levels = shown_levels();
    if levels.is_empty() || !app.view3d {
        return;
    }
    let Some(rect) = app.view.frame_rect() else { return };
    let ends: Result<(f64, f64, f64, f64), _> = app.ed.model.sql().query_row(
        "SELECT min(min(ax,bx)), min(min(ay,by)), max(max(ax,bx)), max(max(ay,by)) FROM wall",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    );
    let Ok((x0, y0, x1, y1)) = ends else { return };
    let layer = egui::LayerId::new(egui::Order::Middle, egui::Id::new("ddc.named.levels"));
    ddc_ui::z::canvas(ctx, layer);
    let p = egui::Painter::new(ctx.clone(), layer, rect);
    let color = ddc_ui::theme::of(ctx).sem().text_secondary;
    for z in levels {
        let b = ddc_render::Aabb {
            min: ddc_render::glam::Vec3::new(x0 as f32, y0 as f32, z as f32),
            max: ddc_render::glam::Vec3::new(x1 as f32, y1 as f32, z as f32),
        };
        crate::ai::preview::draw_box(&p, &app.view, &b, app.ed.scene_origin(), egui::Stroke::new(1.5, color));
    }
}

/// Another project has other ids: nothing typed may wait for them.
pub(super) fn forget() {
    WIN.with(|w| *w.borrow_mut() = State::default());
}

/// The elements that hang on these sizes: the openings themselves, the walls of a driven
/// storey, the walls held to either grid of a driven spacing.
pub(super) fn hanging(m: &Model, drives: &[Drives]) -> Vec<(String, i64)> {
    let mut out: Vec<(String, i64)> = vec![];
    let walls = |level: i64| -> Vec<i64> {
        let Ok(mut st) = m.sql().prepare("SELECT id FROM wall WHERE level=?1 ORDER BY id") else { return vec![] };
        let ids = st.query_map([level], |r| r.get(0)).map(|r| r.filter_map(Result::ok).collect());
        ids.unwrap_or_default()
    };
    for &d in drives {
        let found: Vec<(&str, i64)> = match d {
            Drives::Width { opening } | Drives::Height { opening } | Drives::Sill { opening } => {
                vec![("opening", opening)]
            }
            Drives::Storey { level } => walls(level).into_iter().map(|w| ("wall", w)).collect(),
            Drives::Spacing { from, to } => m
                .constraints()
                .unwrap_or_default()
                .into_iter()
                .filter(|(_, s)| s.refs().iter().any(|r| matches!(r, ConstraintRef::Grid(g) if *g == from || *g == to)))
                .flat_map(|(_, s)| s.refs())
                .filter_map(|r| match r {
                    ConstraintRef::Wall(w) => Some(("wall", w)),
                    _ => None,
                })
                .collect(),
        };
        for (t, id) in found {
            if !out.iter().any(|x| x.0 == t && x.1 == id) {
                out.push((t.to_string(), id));
            }
        }
    }
    out
}

/// What a driven size is called: "Storey above L1", "Width of Window #12".
pub(super) fn words(m: &Model, d: Drives, ru: bool) -> String {
    let tr = |k: &str, what: &str| crate::tr_lang(ru, k, &[("what", what)]);
    let grid = |id: i64| m.grid(id).map_or_else(|_| "?".to_string(), |g| g.name);
    let opening = |id: i64| {
        let kind: String = m
            .sql()
            .query_row("SELECT kind FROM opening WHERE id=?1", [id], |r| r.get(0))
            .unwrap_or_default();
        format!("{} #{id}", super::category_name(&kind, ru))
    };
    match d {
        Drives::Storey { level } => {
            let levels = m.level_list().unwrap_or_default();
            let name = levels.iter().find(|l| l.0 == level).map_or("?", |l| l.1.as_str());
            tr("named.storey", name)
        }
        Drives::Spacing { from, to } => tr("named.spacing", &format!("{}\u{2013}{}", grid(from), grid(to))),
        Drives::Width { opening: id } => tr("named.width", &opening(id)),
        Drives::Height { opening: id } => tr("named.height", &opening(id)),
        Drives::Sill { opening: id } => tr("named.sill", &opening(id)),
    }
}

fn caption(ui: &mut egui::Ui, th: &ddc_ui::Theme, text: &str) {
    ui.add_space(space::SM);
    ui.label(egui::RichText::new(text).font(th.font(Role::Label)).color(th.sem().text_secondary));
}

pub(super) fn window(ctx: &egui::Context, ed: &mut Editor, ru: bool) {
    let mut st = WIN.with(|w| std::mem::take(&mut *w.borrow_mut()));
    if !st.open {
        WIN.with(|w| *w.borrow_mut() = st);
        return;
    }
    let tr = |k: &'static str| crate::tr_str(ru, k);
    let th = ddc_ui::theme::of(ctx);
    let mut open = true;
    kit::Dialog::new("named_values", tr("named.title"), kit::DialogSize::Tool)
        .open(&mut open)
        .stable()
        .show(ctx, |ui| body(ui, &th, ed, &mut st, ru));
    st.open = open;
    WIN.with(|w| *w.borrow_mut() = st);
}

fn body(ui: &mut egui::Ui, th: &ddc_ui::Theme, ed: &mut Editor, st: &mut State, ru: bool) {
    let tr = |k: &'static str| crate::tr_str(ru, k);
    let u = crate::units::active_units();
    let len = |v: f64| crate::units::edit_length(v, u);
    let values = ed.model.named_values().unwrap_or_default();
    st.prune(&ed.model);
    if values.is_empty() {
        kit::empty_note(ui, tr("named.empty"), Some(tr("named.empty_hint")));
    }
    for v in &values {
        let used: Vec<String> = (v.spec.drives.iter().map(|&d| words(&ed.model, d, ru)))
            .chain(ed.model.named_value_users(v.id).unwrap_or_default())
            .collect();
        ui.horizontal(|ui| {
            let title = format!("{} = {}", v.spec.name, len(v.value));
            if Button::quiet(&title).show(ui, th).clicked() {
                st.load(&ed.model, Some(v));
            }
        });
        if !used.is_empty() {
            let list = used.join(", ");
            ui.label(egui::RichText::new(crate::tr_lang(ru, "named.used_by", &[("list", &list)])).color(th.sem().text_secondary));
        }
        let on = hanging(&ed.model, &v.spec.drives);
        if !on.is_empty() && Button::quiet(tr("llist.show")).show(ui, th).clicked() {
            super::show_elements(ed, &on);
        }
        // a size somebody changed on the element itself
        for &d in &v.spec.drives {
            if let Ok(Some(at)) = ed.model.driven_size(d) {
                if (at - v.value).abs() > 1e-6 {
                    ui.label(format!("{}: {} \u{2192} {}", words(&ed.model, d, ru), len(at), len(v.value)));
                }
            }
        }
    }
    ui.separator();
    if st.id.is_some() && Button::quiet(tr("named.new")).show(ui, th).clicked() {
        st.load(&ed.model, None);
    }
    let cap = tr("sketch_edit.p_name");
    super::form_row(ui, th, cap, |ui, lid| {
        TextField::new(&mut st.name).id_salt("ddc.named.name").labelled_by(lid, cap).show(ui, th);
    });
    let cap = tr("named.field");
    super::form_row(ui, th, cap, |ui, lid| {
        TextField::new(&mut st.text).id_salt("ddc.named.value").labelled_by(lid, cap).show(ui, th);
    });
    let others: Vec<String> = values
        .iter()
        .filter(|v| Some(v.id) != st.id)
        .map(|v| format!("[{}] = {}", v.spec.name, len(v.value)))
        .collect();
    let help = crate::tr_lang(ru, "named.help", &[("names", &others.join(", "))]);
    ui.label(egui::RichText::new(help).color(th.sem().text_secondary));
    // the slider fills the field; the lines below follow it while it moves
    let mut released = false;
    let spec = st.spec();
    if spec.formula.is_none() && spec.value > 0.0 {
        // the range stands still while the button is down, or the knob would run away
        let held = ui.input(|i| i.pointer.any_down());
        let top = ui.data_mut(|d| {
            let id = egui::Id::new(("ddc.named.top", st.id));
            let top = d.get_temp_mut_or(id, spec.value * 2.0);
            if !held {
                *top = spec.value * 2.0;
            }
            *top
        });
        let mut v = spec.value;
        let r = ui.add(egui::Slider::new(&mut v, 0.01..=top.max(spec.value)).show_value(false));
        if r.changed() {
            st.text = len((v * 100.0).round() / 100.0);
        }
        released = r.drag_stopped();
    }

    caption(ui, th, tr("named.drives"));
    let mut release = None;
    for (i, &(d, _)) in st.drives.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(words(&ed.model, d, ru));
            if Button::quiet(tr("named.release")).show(ui, th).clicked() {
                release = Some(i);
            }
        });
    }
    if let Some(i) = release {
        st.drives.remove(i);
    }
    let mut levels = ed.model.level_list().unwrap_or_default();
    levels.sort_by(|a, b| a.2.total_cmp(&b.2));
    // the top level has no storey above it
    levels.pop();
    if !levels.is_empty() {
        let names: Vec<&str> = levels.iter().map(|l| l.1.as_str()).collect();
        st.storey = st.storey.min(names.len() - 1);
        ui.horizontal(|ui| {
            ddc_ui::widgets::field::in_row_named(tr("named.add_storey"), || widgets::dropdown(ui, th, "ddc.named.storey", &mut st.storey, &names, None));
            if Button::secondary(tr("named.add_storey")).show(ui, th).clicked() {
                st.link(&ed.model, Drives::Storey { level: levels[st.storey].0 });
            }
        });
    }
    let grids = ed.model.grids().unwrap_or_default();
    if grids.len() > 1 {
        let names: Vec<&str> = grids.iter().map(|g| g.name.as_str()).collect();
        st.from = st.from.min(names.len() - 1);
        st.to = st.to.min(names.len() - 1);
        ui.horizontal(|ui| {
            ddc_ui::widgets::field::in_row_named(tr("named.add_spacing"), || widgets::dropdown(ui, th, "ddc.named.from", &mut st.from, &names, None));
            ddc_ui::widgets::field::in_row_named(tr("named.add_spacing"), || widgets::dropdown(ui, th, "ddc.named.to", &mut st.to, &names, None));
            if Button::secondary(tr("named.add_spacing")).show(ui, th).clicked() && st.from != st.to {
                st.link(&ed.model, Drives::Spacing { from: grids[st.from].id, to: grids[st.to].id });
            }
        });
    }
    let picked: Vec<i64> = ed
        .selection
        .iter()
        .filter_map(|s| match s {
            Sel::Opening(id) => Some(*id),
            _ => None,
        })
        .collect();
    if picked.is_empty() {
        ui.label(egui::RichText::new(tr("named.add_openings")).color(th.sem().text_secondary));
    }
    ui.horizontal(|ui| {
        type Make = fn(i64) -> Drives;
        let sizes: [Make; 3] = [
            |opening| Drives::Width { opening },
            |opening| Drives::Height { opening },
            |opening| Drives::Sill { opening },
        ];
        for make in sizes {
            let label = match picked.as_slice() {
                [] => continue,
                [first] => words(&ed.model, make(*first), ru),
                [first, rest @ ..] => format!("{} +{}", words(&ed.model, make(*first), ru), rest.len()),
            };
            if Button::secondary(&label).show(ui, th).clicked() {
                for &id in &picked {
                    st.link(&ed.model, make(id));
                }
            }
        }
    });

    ui.separator();
    let spec = st.spec();
    let ready = !spec.name.trim().is_empty() && !st.text.trim().is_empty();
    let preview = ready.then(|| ed.model.preview_named_value(st.id, &spec));
    st.ghosts = match &preview {
        Some(Ok(lines)) => ed.model.named_ghosts(lines, ed.level).unwrap_or_default(),
        _ => vec![],
    };
    st.levels = match &preview {
        Some(Ok(lines)) => ed.model.named_levels(lines).unwrap_or_default(),
        _ => vec![],
    };
    match &preview {
        Some(Ok(lines)) => {
            for &(d, at, to) in lines.iter().filter(|l| (l.1 - l.2).abs() > 1e-6) {
                ui.label(format!("{}: {} \u{2192} {}", words(&ed.model, d, ru), len(at), len(to)));
            }
        }
        Some(Err(e)) => {
            ui.label(crate::said(e));
        }
        None => {}
    }
    if let Some(m) = &st.msg {
        ui.label(m);
    }
    let fine = matches!(preview, Some(Ok(_)));
    let mut save = released && st.id.is_some() && fine;
    let mut delete = false;
    ui.horizontal(|ui| {
        save |= ui.add_enabled_ui(fine, |ui| Button::primary(tr("sketch_edit.p_save")).show(ui, th).clicked()).inner;
        delete = st.id.is_some() && Button::quiet(tr("params_list.confirm_btn")).show(ui, th).clicked();
    });
    if save {
        if let Err(e) = st.save(ed) {
            st.msg = Some(crate::said(&e));
        }
    } else if let (true, Some(id)) = (delete, st.id) {
        match ed.run_op(OpFn(Arc::new(move |m: &mut Model| m.delete_named_value(id)))) {
            Ok(()) => st.load(&ed.model, None),
            Err(e) => st.msg = Some(crate::said(&e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddc_model::{LayerSpec, OpeningSpec, WallSpec};

    fn opening(along: f64, width: f64, kind: &str) -> OpeningSpec {
        OpeningSpec { along, width, sill: 0.0, height: 2.1, kind: kind.into() }
    }

    /// A wall with one window, and the window.
    fn with_window() -> (Editor, i64, i64) {
        let mut ed = Editor::new_in_memory().unwrap();
        let level = ed.model.add_level("Named L1", 0.0).unwrap();
        let wall_type = ed
            .model
            .add_wall_type("Named W", &[LayerSpec { material: "Concrete".into(), thickness: 0.2 }])
            .unwrap();
        let spec = WallSpec { a: (0.0, 0.0), b: (6.0, 0.0), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None };
        let wall = ed.model.add_wall(&spec).unwrap();
        let window = ed.model.add_opening(wall, &opening(2.0, 1.0, "window")).unwrap();
        (ed, wall, window)
    }

    /// The window goes and a door takes its number; the form is then saved.
    fn replace_and_save(st: &mut State, ed: &mut Editor, wall: i64, window: i64) {
        ed.model.delete_opening(window).unwrap();
        let door = ed.model.add_opening(wall, &opening(2.0, 0.9, "door")).unwrap();
        assert_eq!(door, window, "the number is used again");
        st.text = "1400 mm".into();
        st.save(ed).unwrap();
        assert_eq!(ed.model.driven_size(Drives::Width { opening: door }).unwrap(), Some(0.9));
        assert!(ed.model.named_values().unwrap()[0].spec.drives.is_empty());
    }

    #[test]
    fn a_form_does_not_hand_a_saved_link_to_the_element_that_takes_the_number() {
        let (mut ed, wall, window) = with_window();
        let mut st = State { name: "W".into(), ..State::default() };
        st.link(&ed.model, Drives::Width { opening: window });
        st.save(&mut ed).unwrap();
        assert_eq!(st.drives.len(), 1);
        replace_and_save(&mut st, &mut ed, wall, window);
    }

    #[test]
    fn an_undone_delete_brings_the_link_back_into_the_open_form() {
        let (mut ed, _, window) = with_window();
        let mut st = State { name: "W".into(), ..State::default() };
        st.link(&ed.model, Drives::Width { opening: window });
        ed.run_op(OpFn(Arc::new(move |m: &mut Model| m.delete_opening(window).map(|_| ())))).unwrap();
        st.prune(&ed.model);
        assert!(st.drives.is_empty());
        ed.model.undo().unwrap();
        st.prune(&ed.model);
        assert_eq!(st.drives.len(), 1);
    }

    #[test]
    fn a_named_value_finds_what_hangs_on_it_once() {
        let (mut ed, wall, window) = with_window();
        let level = ed.model.level_list().unwrap()[0].0;
        let on = hanging(&ed.model, &[Drives::Width { opening: window }, Drives::Sill { opening: window }]);
        assert_eq!(on, [("opening".to_string(), window)]);
        assert!(hanging(&ed.model, &[Drives::Storey { level }]).contains(&("wall".to_string(), wall)));
        assert!(super::super::show_elements(&mut ed, &on));
        assert_eq!(ed.selection.len(), 1);
    }

    #[test]
    fn a_form_does_not_hand_an_unsaved_link_to_the_element_that_takes_the_number() {
        let (mut ed, wall, window) = with_window();
        let mut st = State { name: "W".into(), ..State::default() };
        st.link(&ed.model, Drives::Width { opening: window });
        replace_and_save(&mut st, &mut ed, wall, window);
    }
}
