// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Highlight from the project browser: the elements of a family, type, system or category row
//! stand out in 3D and the rest is pale. Screen only: never stored, printed or exported.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ddc_geom::{v2, V2};
use ddc_model::Model;
use ddc_render::reveal::{ElemAnim, ElemTint};
use egui::Color32;

use crate::editor::{Editor, Sel};
use crate::reveal::Frame;
use crate::shell::panels::browser::Act;
use crate::shell::panels::type_dialog::Fam;

/// What the rest of the model keeps of itself, and how far it goes to the background colour.
const REST_ALPHA: f32 = 0.5;
const REST_FADE: f32 = 0.6;
/// How far a chosen element goes to the accent colour.
const CHOSEN_TINT: f32 = 0.75;
/// How long changed elements stay marked, in seconds.
const FLASH_S: f64 = 0.9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item {
    pub sel: Sel,
    pub level: Option<i64>,
}

#[derive(Clone, Copy)]
enum Flash {
    /// Asked for; the clock starts with the next frame.
    Asked,
    Until(f64),
}

#[derive(Default)]
struct State {
    acts: Vec<Act>,
    label: String,
    items: Arc<[Item]>,
    revision: u64,
    next: usize,
    /// The selection the highlight goes with; another one ends it.
    selection: Vec<Sel>,
    /// "Only these" is on: the rest is hidden.
    only: bool,
    /// The marked set "Only these" was applied to.
    only_of: u64,
    /// An "Only these" whose highlight is gone: the rest has to come back.
    owes: bool,
    /// Just set: a show that plays ends.
    fresh: bool,
    /// A short mark after a change, without the header line.
    flash: Option<Flash>,
    /// Counts changes of the highlighted set, for the frame cache.
    stamp: u64,
    /// Counts frames made: their revision for the renderer.
    made: u64,
    frame: Option<((u64, u64, [u8; 6]), Arc<Frame>)>,
    /// Plan shapes of the marked elements of one level, for (stamp, level).
    marks: Option<((u64, i64), Arc<[Mark]>)>,
}

/// One marked element in the plan: a point, a line or a closed ring.
struct Mark {
    pts: Vec<V2>,
    closed: bool,
}

thread_local! {
    static ST: RefCell<State> = RefCell::new(State::default());
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    ST.with(|s| f(&mut s.borrow_mut()))
}

pub fn active() -> bool {
    with(|s| !s.items.is_empty())
}

/// Changes with the marked set; none while nothing is marked.
pub fn stamp() -> Option<u64> {
    with(|s| (!s.items.is_empty()).then_some(s.stamp))
}

/// The marked elements are those of the rows `acts`.
pub fn shows(acts: &[Act]) -> bool {
    with(|s| !s.items.is_empty() && s.acts == acts)
}

pub fn clear() {
    with(|s| {
        *s = State {
            stamp: s.stamp.wrapping_add(1),
            made: s.made,
            owes: s.owes || s.only,
            ..State::default()
        }
    });
}

/// Marks the elements of the rows `acts`; a row without elements ends the highlight.
pub fn set(ed: &Editor, label: String, acts: Vec<Act>) {
    let items: Arc<[Item]> = members(&ed.model, &acts).into();
    with(|s| {
        s.stamp = s.stamp.wrapping_add(1);
        (s.acts, s.label, s.items, s.next, s.fresh) = (acts, label, items, 0, true);
        (s.revision, s.selection) = (ed.revision, ed.selection.clone());
        s.flash = None;
        s.owes |= std::mem::take(&mut s.only);
    });
}

/// Marks the changed elements of the rows `acts` for a moment. A highlight the person set stays,
/// and with reduced motion nothing blinks.
pub fn flash(ed: &Editor, acts: Vec<Act>) {
    if active() && with(|s| s.flash.is_none()) {
        return;
    }
    set(ed, String::new(), acts);
    with(|s| s.flash = Some(Flash::Asked));
}

/// Ends the flash when its time is up.
fn run_flash(ctx: &egui::Context, flash: Flash) {
    if ddc_ui::theme::of(ctx).reduced_motion {
        return clear();
    }
    let now = ctx.input(|i| i.time);
    let until = match flash {
        Flash::Asked => now + FLASH_S,
        Flash::Until(t) => t,
    };
    if now >= until {
        clear();
        ctx.request_repaint();
    } else {
        with(|s| s.flash = Some(Flash::Until(until)));
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(until - now));
    }
}

/// The elements of the rows, each once. Every table is read once, however many types the rows
/// name.
pub fn members(m: &Model, acts: &[Act]) -> Vec<Item> {
    let (mut walls, mut slabs, mut mtypes) = (HashSet::new(), HashSet::new(), HashSet::new());
    let (mut families, mut ctypes, mut systems) = (HashSet::new(), HashSet::new(), HashSet::new());
    let mut sizes = HashSet::new();
    for &act in acts {
        match act {
            Act::Type(Fam::Wall, t) => walls.insert(t),
            Act::Type(Fam::Slab, t) => slabs.insert(t),
            Act::Type(Fam::Member, t) => mtypes.insert(t),
            Act::Comp(family, 0) => families.insert(family),
            Act::Comp(_, t) => ctypes.insert(t),
            Act::System(id) => systems.insert(id),
            Act::Size(door, w, h) => sizes.insert((door == 1, w, h)),
            _ => false,
        };
    }
    let mut seen = HashSet::new();
    let mut out = vec![];
    // the rows of `sql` (id, level, then what `keep` looks at)
    let mut scan = |table: &str, sql: &str, keep: &dyn Fn(&rusqlite::Row) -> rusqlite::Result<bool>| {
        let Ok(mut st) = m.sql().prepare_cached(sql) else { return };
        let Ok(mut rows) = st.query([]) else { return };
        while let Ok(Some(r)) = rows.next() {
            let (Ok(id), Ok(level), Ok(true)) = (r.get::<_, i64>(0), r.get::<_, Option<i64>>(1), keep(r)) else {
                continue;
            };
            if let Some(sel) = sel_of(table, id) {
                if seen.insert(sel) {
                    out.push(Item { sel, level });
                }
            }
        }
    };
    if !walls.is_empty() {
        scan("wall", "SELECT id, level, wtype FROM wall ORDER BY id", &|r| Ok(walls.contains(&r.get(2)?)));
    }
    if !slabs.is_empty() {
        scan("slab", "SELECT id, level, stype FROM slab ORDER BY id", &|r| Ok(slabs.contains(&r.get(2)?)));
    }
    if !mtypes.is_empty() {
        for table in ["col", "beam", "brace", "beam_system"] {
            let sql = format!("SELECT id, level, mtype FROM {table} ORDER BY id");
            scan(table, &sql, &|r| Ok(mtypes.contains(&r.get(2)?)));
        }
        scan("truss", "SELECT id, level, chord_type, web_type FROM truss ORDER BY id", &|r| {
            Ok(mtypes.contains(&r.get(2)?) || mtypes.contains(&r.get(3)?))
        });
    }
    if !families.is_empty() || !ctypes.is_empty() {
        let sql = "SELECT c.id, c.level, c.ctype, t.family FROM comp c JOIN comp_type t ON c.ctype=t.id ORDER BY c.id";
        scan("comp", sql, &|r| Ok(ctypes.contains(&r.get(2)?) || families.contains(&r.get(3)?)));
    }
    if !systems.is_empty() {
        scan("mep_run", "SELECT id, level, system FROM mep_run ORDER BY id", &|r| Ok(systems.contains(&r.get(2)?)));
    }
    if !sizes.is_empty() {
        let sql = "SELECT o.id, w.level, o.kind, CAST(round(o.width*1000) AS INTEGER), \
                   CAST(round(o.height*1000) AS INTEGER) FROM opening o JOIN wall w ON w.id=o.wall ORDER BY o.id";
        scan("opening", sql, &|r| {
            let door = match r.get::<_, String>(2)?.as_str() {
                "door" => true,
                "window" => false,
                _ => return Ok(false),
            };
            Ok(sizes.contains(&(door, r.get(3)?, r.get(4)?)))
        });
    }
    out
}

fn sel_of(table: &str, id: i64) -> Option<Sel> {
    match table {
        "wall" => Some(Sel::Wall(id)),
        "slab" => Some(Sel::Slab(id)),
        "comp" => Some(Sel::Comp(id)),
        "opening" => Some(Sel::Opening(id)),
        "mep_run" => Some(Sel::Mep(id)),
        _ => crate::editor::structx::sel(table, id),
    }
}

fn channels(c: Color32) -> [f32; 3] {
    let c = egui::Rgba::from(c);
    [c.r(), c.g(), c.b()]
}

/// The per-element look of the scene of `count` elements: `chosen` in the accent colour, the
/// rest half open and faded towards `back`.
pub fn paint(count: usize, chosen: &[(u32, u32)], accent: Color32, back: Color32) -> Frame {
    let mut anim = vec![ElemAnim { offset: [0.0; 3], alpha: REST_ALPHA }; count];
    let mut tint = vec![ElemTint { rgb: channels(back), k: REST_FADE }; count];
    let on = ElemTint { rgb: channels(accent), k: CHOSEN_TINT };
    for &(a, b) in chosen {
        for e in (a as usize).min(count)..(b as usize).min(count) {
            anim[e] = ElemAnim::REST;
            tint[e] = on;
        }
    }
    Frame { anim, tint }
}

/// The frame the 3D view draws while a highlight is on, and its revision. The revision has the
/// top bit set, apart from those of the show-as-built player.
pub fn frame(ed: &Editor, scene: u64, count: usize, accent: Color32, back: Color32) -> Option<(u64, Arc<Frame>)> {
    refresh(ed);
    with(|s| {
        if s.items.is_empty() || count == 0 {
            return None;
        }
        let colors = [accent.r(), accent.g(), accent.b(), back.r(), back.g(), back.b()];
        let key = (s.stamp, scene, colors);
        if s.frame.as_ref().is_none_or(|(k, _)| *k != key) {
            s.made = s.made.wrapping_add(1);
            let chosen: Vec<(u32, u32)> = s.items.iter().filter_map(|i| ed.element_range(i.sel)).collect();
            let made = Arc::new(paint(count, &chosen, accent, back));
            s.frame = Some((key, made));
        }
        let made = s.made;
        s.frame.as_ref().map(|(_, f)| ((1 << 63) | made, f.clone()))
    })
}

/// The marked elements of the current level as plan shapes.
fn marks(ed: &Editor, items: &[Item]) -> Vec<Mark> {
    let walls: HashMap<i64, (V2, V2)> = ed.walls.iter().map(|w| (w.id, (w.a, w.b))).collect();
    let openings: HashMap<i64, (i64, f64, f64)> =
        ed.openings.iter().map(|o| (o.id, (o.wall, o.along, o.width))).collect();
    let slabs: HashMap<i64, &Vec<Vec<V2>>> = ed.slabs.iter().map(|s| (s.id, &s.rings)).collect();
    // each table is read once, when the first of its elements is met
    let mut read: HashMap<&str, HashMap<i64, Vec<V2>>> = HashMap::new();
    let mut points = |table: &'static str, id: i64| -> Vec<V2> {
        let of = read.entry(table).or_insert_with(|| {
            let (sql, ends) = match table {
                "comp" | "col" => (format!("SELECT id, x, y FROM {table}"), false),
                "beam_system_vertex" => (format!("SELECT sys, x, y FROM {table} ORDER BY sys, idx"), false),
                _ => (format!("SELECT id, ax, ay, bx, by FROM {table}"), true),
            };
            let mut of: HashMap<i64, Vec<V2>> = HashMap::new();
            let Ok(mut st) = ed.model.sql().prepare_cached(&sql) else { return of };
            let Ok(mut rows) = st.query([]) else { return of };
            while let Ok(Some(r)) = rows.next() {
                let (Ok(id), Ok(x), Ok(y)) = (r.get::<_, i64>(0), r.get(1), r.get(2)) else { continue };
                let pts = of.entry(id).or_default();
                pts.push(v2(x, y));
                if let (true, Ok(x), Ok(y)) = (ends, r.get(3), r.get(4)) {
                    pts.push(v2(x, y));
                }
            }
            of
        });
        of.get(&id).cloned().unwrap_or_default()
    };
    let mut out = vec![];
    let line = |pts| Mark { pts, closed: false };
    for item in items.iter().filter(|i| i.level == Some(ed.level)) {
        match item.sel {
            Sel::Wall(id) => out.extend(walls.get(&id).map(|&(a, b)| line(vec![a, b]))),
            Sel::Opening(id) => out.extend(openings.get(&id).and_then(|&(wall, along, width)| {
                let &(a, b) = walls.get(&wall)?;
                let dir = (b - a) * (1.0 / (b - a).len().max(1e-9));
                Some(line(vec![a + dir * (along - width / 2.0), a + dir * (along + width / 2.0)]))
            })),
            Sel::Slab(id) => out.extend(
                slabs.get(&id).into_iter().flat_map(|r| r.iter()).map(|r| Mark { pts: r.clone(), closed: true }),
            ),
            Sel::Comp(id) => out.push(line(points("comp", id))),
            Sel::Mep(id) => out.extend(
                ed.model.mep_run(id).ok().map(|r| line(r.points.iter().map(|p| v2(p.0, p.1)).collect())),
            ),
            Sel::Ext(code, id) => {
                let pts = match crate::editor::structx::kind_of(code) {
                    Some(t @ ("col" | "beam" | "brace" | "truss")) => points(t, id),
                    Some("beam_system") => points("beam_system_vertex", id),
                    _ => vec![],
                };
                out.push(Mark { closed: pts.len() > 2, pts });
            }
            _ => {}
        }
    }
    out
}

/// Screen only: the plan goes pale and the marked elements are drawn over it in the accent.
pub(crate) fn paint_plan(
    painter: &egui::Painter,
    ed: &Editor,
    to_s: &dyn Fn(V2) -> egui::Pos2,
    rect: egui::Rect,
    accent: Color32,
    paper: Color32,
) {
    refresh(ed);
    let Some((stamp, items)) = with(|s| (!s.items.is_empty()).then(|| (s.stamp, s.items.clone()))) else {
        return;
    };
    let key = (stamp, ed.level);
    let cached = with(|s| s.marks.as_ref().filter(|(k, _)| *k == key).map(|(_, m)| m.clone()));
    let shapes = cached.unwrap_or_else(|| {
        let made: Arc<[Mark]> = marks(ed, &items).into();
        with(|s| s.marks = Some((key, made.clone())));
        made
    });
    painter.rect_filled(rect, 0.0, paper.gamma_multiply(0.65));
    let stroke = egui::Stroke::new(4.0, accent);
    for m in shapes.iter() {
        let p: Vec<egui::Pos2> = m.pts.iter().map(|q| to_s(*q)).collect();
        if p.is_empty() || !rect.intersects(egui::Rect::from_points(&p).expand(8.0)) {
            continue;
        }
        match p.len() {
            1 => {
                painter.circle_filled(p[0], 6.0, accent);
            }
            _ if m.closed => {
                painter.add(egui::Shape::closed_line(p, stroke));
            }
            _ => {
                painter.add(egui::Shape::line(p, stroke));
            }
        }
    }
}

/// After an edit the rows name what is there now.
fn refresh(ed: &Editor) {
    let stale = with(|s| (!s.acts.is_empty() && s.revision != ed.revision).then(|| s.acts.clone()));
    if let Some(acts) = stale {
        let items: Arc<[Item]> = members(&ed.model, &acts).into();
        with(|s| {
            s.stamp = s.stamp.wrapping_add(1);
            (s.items, s.revision, s.next) = (items, ed.revision, 0);
        });
    }
}

enum Press {
    All,
    Zoom,
    Next,
    Only,
    Close,
}

/// The header line above the views and the ways a highlight ends. Call before the views are laid
/// out: what is left of the window after it is them.
pub(crate) fn bar(a: &mut crate::shell::EditorApp, ctx: &egui::Context) {
    refresh(&a.ed);
    // "Only these" was ended by another command: what is hidden now is not ours to show
    if !matches!(a.plan.b.vis.temp, crate::isolate::Temp::Isolate(_)) {
        with(|s| s.only = false);
    }
    if with(|s| std::mem::take(&mut s.owes) || (s.items.is_empty() && std::mem::take(&mut s.only))) {
        a.plan.b.vis.reset();
    }
    let (label, items, selection, next, only) =
        with(|s| (s.label.clone(), s.items.clone(), s.selection.clone(), s.next, s.only));
    if let Some(flash) = with(|s| s.flash) {
        return run_flash(ctx, flash);
    }
    if items.is_empty() {
        return;
    }
    // an edit changed the marked set: a new element of the family is one of these
    if only && with(|s| std::mem::replace(&mut s.only_of, s.stamp) != s.stamp) {
        let all: Vec<Sel> = items.iter().map(|i| i.sel).collect();
        a.plan.b.vis.isolate(&a.ed, &all);
    }
    // the highlight wins over a playing show; a show started later wins over it
    if with(|s| std::mem::take(&mut s.fresh)) {
        crate::reveal::end(a);
    } else if a.reveal.is_some() {
        clear();
        return;
    }
    let here = items.iter().filter(|i| i.level == Some(a.ed.level)).count();
    let (n, here) = (items.len().to_string(), here.to_string());
    let text = crate::tr("browser.highlight.count", &[("name", &label), ("n", &n), ("here", &here)]);
    let mut press = None;
    let rtl = a.sh.cat.lang.is_rtl();
    egui::TopBottomPanel::top("browser.highlight").show(ctx, |ui| {
        let th = ddc_ui::theme::of(ui.ctx());
        let flow = if rtl { egui::Layout::right_to_left } else { egui::Layout::left_to_right };
        let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(size, flow(egui::Align::Center).with_main_wrap(true), |ui| {
            // a wrapping label starts at the left edge whatever the row's direction
            let wrap = if rtl { egui::TextWrapMode::Truncate } else { egui::TextWrapMode::Wrap };
            ui.add(egui::Label::new(text).wrap_mode(wrap));
            let next = match next {
                0 => crate::tr("erp_revs.next", &[]),
                at => format!("{} {at}/{n}", crate::tr("erp_revs.next", &[])),
            };
            let only = if only { "cmd.mod.reveal" } else { "cmd.mod.isolate.short" };
            let buttons = [
                (Press::All, crate::tr("cmd.edit.select_all.short", &[])),
                (Press::Zoom, crate::tr("browser.highlight.zoom", &[])),
                (Press::Next, next),
                (Press::Only, crate::tr(only, &[])),
                (Press::Close, "×".to_string()),
            ];
            for (what, name) in buttons {
                if ddc_ui::widgets::Button::secondary(&name).show(ui, &th).clicked() {
                    press = Some(what);
                }
            }
        });
    });
    let views = ctx.available_rect();
    let beside = ctx.input(|i| {
        i.pointer.primary_clicked() && i.pointer.interact_pos().filter(|p| views.contains(*p)).is_some()
    });
    // a click in a window that floats over the views is not a click beside
    let over_window = ctx
        .input(|i| i.pointer.interact_pos())
        .and_then(|p| ctx.layer_id_at(p))
        .is_some_and(|l| l.order != egui::Order::Background);
    let beside = beside && !over_window;
    let escaped = !esc_is_taken(a, ctx) && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if press.is_none() && (escaped || a.ed.selection != selection || (beside && a.ed.selection.is_empty())) {
        clear();
        return;
    }
    let all: Vec<Sel> = items.iter().map(|i| i.sel).collect();
    match press {
        Some(Press::All) => a.ed.selection = all,
        Some(Press::Zoom) => zoom(a, &all),
        Some(Press::Next) => {
            let at = next % items.len();
            with(|s| s.next = at + 1);
            let item = items[at];
            if let Some(l) = item.level.filter(|l| *l != a.ed.level) {
                a.ed.set_level(l);
            }
            a.ed.selection = vec![item.sel];
        }
        Some(Press::Only) => {
            if only {
                a.plan.b.vis.reset();
            } else {
                a.plan.b.vis.isolate(&a.ed, &all);
            }
            with(|s| (s.only, s.only_of) = (!only, s.stamp));
        }
        Some(Press::Close) => {
            clear();
            return;
        }
        None => return,
    }
    with(|s| s.selection = a.ed.selection.clone());
    ctx.request_repaint();
}

/// A menu, a dialog or a running tool gets Esc first.
fn esc_is_taken(a: &crate::shell::EditorApp, ctx: &egui::Context) -> bool {
    let tools = &a.plan.b;
    a.ed.tool_armed()
        || crate::interact::sessions::owns_selection(&a.ed)
        || tools.dim.is_some()
        || tools.dist.is_some()
        || tools.mt.is_some()
        || tools.ann.is_some()
        || tools.ms.is_some()
        || ctx.wants_keyboard_input()
        || egui::Popup::is_any_open(ctx)
        || ctx.memory(|m| m.top_modal_layer().is_some())
        || ddc_ui::z::top_window(ctx).is_some()
        || !crate::ui_kit::canvas_owns_keys(ctx)
}

/// Frames the marked elements; the selection stays as it was.
fn zoom(a: &mut crate::shell::EditorApp, all: &[Sel]) {
    if !a.view3d {
        let keep = std::mem::replace(&mut a.ed.selection, all.to_vec());
        crate::open::summary::frame_plan(a);
        a.ed.selection = keep;
        return;
    }
    let ranges: Vec<(u32, u32)> = all.iter().filter_map(|s| a.ed.element_range(*s)).collect();
    let Some(b) = a.scene.bounds_of_set(&ranges) else { return };
    let corners: Vec<_> = (0..8)
        .map(|i| {
            ddc_render::glam::Vec3::new(
                if i & 1 == 0 { b.min.x } else { b.max.x },
                if i & 2 == 0 { b.min.y } else { b.max.y },
                if i & 4 == 0 { b.min.z } else { b.max.z },
            )
        })
        .collect();
    let aspect = a.view.nav.aspect;
    a.view.nav.walk = None;
    a.view.nav.fit_tight_animated(&mut a.view.camera, &corners, aspect);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modify_tools::tests::walls;

    #[test]
    fn a_type_row_marks_its_elements_and_the_rest_is_pale() {
        let mut ed = Editor::new_in_memory().unwrap();
        walls(&mut ed, &[((0.0, 0.0), (4.0, 0.0)), ((0.0, 2.0), (4.0, 2.0))]);
        let id = ed.walls[0].id;
        let wtype: i64 = ed
            .model
            .sql()
            .query_row("SELECT wtype FROM wall WHERE id=?1", [id], |r| r.get(0))
            .unwrap();
        clear();
        set(&ed, "Wall".into(), vec![Act::Type(Fam::Wall, wtype)]);
        let found = members(&ed.model, &[Act::Type(Fam::Wall, wtype), Act::Type(Fam::Wall, wtype)]);
        assert_eq!(found.len(), 2, "each element once");
        assert_eq!(found[0].sel, Sel::Wall(id));
        assert_eq!(found[0].level, Some(ed.level));
        assert!(active());

        let f = paint(4, &[(1, 2), (3, 9)], Color32::RED, Color32::WHITE);
        let alpha: Vec<f32> = f.anim.iter().map(|a| a.alpha).collect();
        assert_eq!(alpha, [REST_ALPHA, 1.0, REST_ALPHA, 1.0]);
        assert_eq!((f.tint[0].k, f.tint[1].k), (REST_FADE, CHOSEN_TINT));
        clear();
        assert!(!active());
    }

    #[test]
    fn a_flash_ends_by_itself_and_leaves_a_set_highlight_alone() {
        let (ctx, _) = crate::layout_contract::driven_ctx();
        let mut a = crate::layout_contract::app_in(ddc_ui::i18n::Lang::En);
        walls(&mut a.ed, &[((0.0, 0.0), (4.0, 0.0))]);
        let wtype: i64 = a.ed.model.sql().query_row("SELECT wtype FROM wall", [], |r| r.get(0)).unwrap();
        let row = vec![Act::Type(Fam::Wall, wtype)];
        let at = |time| egui::RawInput { time: Some(time), ..Default::default() };
        clear();
        flash(&a.ed, row.clone());
        let _ = ctx.run(at(10.0), |cx| bar(&mut a, cx));
        assert!(active());
        let _ = ctx.run(at(10.5), |cx| bar(&mut a, cx));
        assert!(active());
        let _ = ctx.run(at(11.0), |cx| bar(&mut a, cx));
        assert!(!active());
        set(&a.ed, "Wall".into(), row.clone());
        flash(&a.ed, vec![]);
        assert!(shows(&row));
        clear();
    }

    #[test]
    fn escape_that_closes_an_open_list_keeps_the_highlight() {
        let (ctx, _) = crate::layout_contract::driven_ctx();
        let mut a = crate::layout_contract::app_in(ddc_ui::i18n::Lang::En);
        walls(&mut a.ed, &[((0.0, 0.0), (4.0, 0.0))]);
        let wtype: i64 = a.ed.model.sql().query_row("SELECT wtype FROM wall", [], |r| r.get(0)).unwrap();
        clear();
        set(&a.ed, "Wall".into(), vec![Act::Type(Fam::Wall, wtype)]);
        let mut frame = |list: bool, esc: bool| {
            let events = if esc {
                vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }]
            } else {
                vec![]
            };
            let _ = ctx.run(egui::RawInput { events, ..Default::default() }, |cx| {
                crate::ui_kit::keys_frame_begin(cx, false);
                if list {
                    crate::ui_kit::hold_esc(cx);
                }
                bar(&mut a, cx);
            });
            active()
        };
        assert!(frame(true, false));
        assert!(frame(false, true), "the list takes this Esc");
        assert!(frame(false, false));
        assert!(!frame(false, true), "with no list the highlight ends");
        clear();
    }

    #[test]
    fn the_strip_starts_on_the_right_in_arabic() {
        for (lang, rtl) in [(ddc_ui::i18n::Lang::En, false), (ddc_ui::i18n::Lang::Ar, true)] {
            let (ctx, _) = crate::layout_contract::driven_ctx();
            let mut a = crate::layout_contract::app_in(lang);
            walls(&mut a.ed, &[((0.0, 0.0), (4.0, 0.0))]);
            let wtype: i64 = a.ed.model.sql().query_row("SELECT wtype FROM wall", [], |r| r.get(0)).unwrap();
            clear();
            set(&a.ed, "Zq".into(), vec![Act::Type(Fam::Wall, wtype)]);
            let _ = ctx.run(Default::default(), |cx| bar(&mut a, cx));
            let out = ctx.run(Default::default(), |cx| bar(&mut a, cx));
            let at = |has: &str| {
                out.shapes.iter().find_map(|c| match &c.shape {
                    egui::Shape::Text(t) if t.galley.text().contains(has) => Some(t.pos.x),
                    _ => None,
                })
            };
            let (name, close) = (at("Zq").expect("the name"), at("\u{d7}").expect("the close button"));
            assert_eq!(close < name, rtl, "{lang:?}: close {close}, name {name}");
        }
        clear();
    }

    #[test]
    fn escape_goes_to_a_running_tool_first() {
        let (ctx, _) = crate::layout_contract::driven_ctx();
        let mut a = crate::layout_contract::app_in(ddc_ui::i18n::Lang::En);
        walls(&mut a.ed, &[((0.0, 0.0), (4.0, 0.0))]);
        let wtype: i64 = a.ed.model.sql().query_row("SELECT wtype FROM wall", [], |r| r.get(0)).unwrap();
        clear();
        set(&a.ed, "Wall".into(), vec![Act::Type(Fam::Wall, wtype)]);
        assert!(!esc_is_taken(&a, &ctx));
        a.plan.b.ms = Some(crate::tools::measure::MeasureTool::new(crate::edit3d::measure_saved::Mode::Clear));
        let esc = || egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let _ = ctx.run(esc(), |cx| bar(&mut a, cx));
        assert!(active(), "the tool takes the first Esc");
        a.plan.b.ms = None;
        let _ = ctx.run(esc(), |cx| bar(&mut a, cx));
        assert!(!active());
    }

    #[test]
    fn only_these_ends_with_its_highlight() {
        let (ctx, _) = crate::layout_contract::driven_ctx();
        let mut a = crate::layout_contract::app_in(ddc_ui::i18n::Lang::En);
        walls(&mut a.ed, &[((0.0, 0.0), (4.0, 0.0))]);
        let wtype: i64 = a.ed.model.sql().query_row("SELECT wtype FROM wall", [], |r| r.get(0)).unwrap();
        let row = vec![Act::Type(Fam::Wall, wtype)];
        for by_next_row in [false, true] {
            clear();
            set(&a.ed, "Wall".into(), row.clone());
            let all: Vec<Sel> = members(&a.ed.model, &row).iter().map(|i| i.sel).collect();
            a.plan.b.vis.isolate(&a.ed, &all);
            with(|s| s.only = true);
            assert!(a.plan.b.vis.any());
            if by_next_row {
                set(&a.ed, "Wall".into(), row.clone());
            } else {
                clear();
            }
            let _ = ctx.run(Default::default(), |cx| bar(&mut a, cx));
            assert!(!a.plan.b.vis.any(), "by_next_row {by_next_row}");
        }
        clear();
    }

    #[test]
    fn only_these_follows_the_model_and_leaves_a_later_hiding_alone() {
        let (ctx, _) = crate::layout_contract::driven_ctx();
        let mut a = crate::layout_contract::app_in(ddc_ui::i18n::Lang::En);
        walls(&mut a.ed, &[((0.0, 0.0), (4.0, 0.0))]);
        let wtype: i64 = a.ed.model.sql().query_row("SELECT wtype FROM wall", [], |r| r.get(0)).unwrap();
        clear();
        with(|s| s.owes = false);
        a.ed.selection.clear();
        set(&a.ed, "Wall".into(), vec![Act::Type(Fam::Wall, wtype)]);
        a.plan.b.vis.isolate(&a.ed, &[Sel::Wall(a.ed.walls[0].id)]);
        with(|s| (s.only, s.only_of) = (true, s.stamp));
        walls(&mut a.ed, &[((0.0, 2.0), (4.0, 2.0))]);
        a.ed.selection.clear();
        let _ = ctx.run(Default::default(), |cx| bar(&mut a, cx));
        let ids: Vec<i64> = a.ed.walls.iter().map(|w| w.id).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.iter().all(|id| a.plan.b.vis.visible(&a.ed, Sel::Wall(*id))), "the new wall is one of these");
        // another command ends the isolation and hides a wall: closing the highlight keeps that
        a.plan.b.vis.hide(&[Sel::Wall(ids[0])]);
        let _ = ctx.run(Default::default(), |cx| bar(&mut a, cx));
        clear();
        let _ = ctx.run(Default::default(), |cx| bar(&mut a, cx));
        assert!(!a.plan.b.vis.visible(&a.ed, Sel::Wall(ids[0])));
    }

    #[test]
    fn a_size_row_marks_the_doors_of_that_size() {
        let mut ed = Editor::new_in_memory().unwrap();
        walls(&mut ed, &[((0.0, 0.0), (8.0, 0.0))]);
        let wall = ed.walls[0].id;
        let door = |along: f64, width: f64| ddc_model::OpeningSpec {
            along,
            width,
            sill: 0.0,
            height: 2.1,
            kind: "door".into(),
        };
        let mut add = |spec| ed.model.add_opening_typed(wall, &spec, ddc_model::Swing::default(), None).unwrap();
        let a = add(door(1.0, 0.9));
        add(door(3.0, 1.2));
        ed.reload().unwrap();
        let found: Vec<Sel> = members(&ed.model, &[Act::Size(1, 900, 2100)]).iter().map(|i| i.sel).collect();
        assert_eq!(found, [Sel::Opening(a.0)]);
    }
}
