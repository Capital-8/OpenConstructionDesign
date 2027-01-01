// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! From a drawing to a model in three steps: its size and zero point, what its layers hold, then
//! the proposals with what they leave over.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use ddc_geom::{v2, V2};
use ddc_io::drawing_model::{self as dm, BlockRules, LayerRole, Leftovers, Memory, Proposals, ProposeOptions, Underlay};
use ddc_ui::widgets::{self, Button};
use egui::{self, Color32, Painter, Pos2, Rect, RichText, Stroke};

use super::{Class, Drawings, Recog};
use crate::editor::Editor;
use crate::jobs::{Job, Poll, Progress};
use crate::units::{display_length, Units};

const STEPS: usize = 3;
const CHECK: usize = STEPS - 1;
const ROLE_W: f32 = 190.0;
const LIST_H: f32 = 320.0;
/// Kinds of blocks listed, the most frequent ones first.
const BLOCKS_SHOWN: usize = 12;
/// Lines drawn over the plan for the layer under the cursor.
const HINT_LINES: usize = 20_000;

fn tr(key: &str) -> String {
    crate::tr(key, &[])
}

/// The state a recognition was made from: drawing id and its edit generation.
type Of = (u64, u64);

#[derive(Default)]
pub struct GuideUi {
    step: usize,
    /// The drawing the steps are about.
    of: Option<u64>,
    /// Use of the layers by drawing id; a layer not listed is judged by name and shape.
    pub roles: HashMap<u64, BTreeMap<String, LayerRole>>,
    zero: bool,
    want: bool,
    job: Option<(Of, Job<Found>)>,
    /// What the proposals shown were made from.
    made: Option<(Of, u64, BTreeMap<String, LayerRole>)>,
    left: Option<Left>,
    /// Extents by (drawing id, version).
    size: Option<((u64, u64), Option<(V2, V2)>)>,
    hint: Option<String>,
    spot: Option<(V2, V2)>,
}

struct Left {
    spots: Leftovers,
    at: BTreeMap<String, usize>,
    /// Proposals not chosen when the others were created.
    off: usize,
}

pub(super) struct Found {
    of: Of,
    version: u64,
    roles: BTreeMap<String, LayerRole>,
    props: Proposals,
    spots: Leftovers,
}

/// Everything a recognition needs, apart from the editor.
pub(super) struct Ask {
    of: Of,
    version: u64,
    u: Underlay,
    types: Vec<dm::WallTypeInfo>,
    opt: ProposeOptions,
    roles: BTreeMap<String, LayerRole>,
    height: f64,
}

impl Ask {
    pub(super) fn run(self) -> Found {
        let mut props = dm::propose_by_layer(&self.u, &self.types, &self.opt, &Memory::default(), &self.roles);
        let spots = dm::leftovers(&self.u, &props, &self.opt, &self.roles);
        for w in &mut props.walls {
            w.height = self.height;
        }
        Found {
            of: self.of,
            version: self.version,
            roles: self.roles,
            props,
            spots,
        }
    }
}

fn role_label(r: LayerRole) -> String {
    tr(match r {
        LayerRole::Auto => "wall_ext.auto",
        LayerRole::Walls => "dlg.dw.class.walls",
        LayerRole::Openings => "dwg_layers.part.openings",
        LayerRole::Columns => "dlg.dw.class.columns",
        LayerRole::Grids => "dlg.dw.class.grids",
        LayerRole::Rooms => "dlg.dw.class.rooms",
        LayerRole::Nothing => "dwg_edit.g_out",
    })
}

impl Drawings {
    /// What [`Drawings::recognize`] works on: the visible layers of the current drawing.
    pub(super) fn ask(&self, ed: &Editor) -> Option<Ask> {
        let d = self.list.get(self.sel)?;
        let lang = crate::doc_lang::doc_lang(&ed.model).code().to_string();
        // untouched default rules name their families in the document language
        let rules = if self.rules == BlockRules::default() {
            BlockRules::for_lang(&lang)
        } else {
            self.rules.clone()
        };
        let mut roles = self.guide.roles.get(&d.id).cloned().unwrap_or_default();
        roles.retain(|l, r| *r != LayerRole::Auto && d.shown(l));
        Some(Ask {
            of: (d.id, d.gen),
            version: self.version,
            u: d.visible_underlay(),
            types: dm::wall_types(&ed.model).unwrap_or_default(),
            opt: ProposeOptions {
                rules,
                lang,
                ..Default::default()
            },
            roles,
            height: ed.height,
        })
    }

    /// Shows what was found for choosing. Returns a status line.
    pub(super) fn take_found(&mut self, f: Found) -> String {
        let Some(drawing) = self.list.iter().position(|d| d.id == f.of.0) else {
            return tr("dlg.dw.st.drawing_gone");
        };
        let (props, r) = (f.props, &mut self.guide);
        (r.step, r.of) = (CHECK, Some(f.of.0));
        r.made = Some((f.of, f.version, f.roles));
        r.left = Some(Left {
            spots: f.spots,
            at: BTreeMap::new(),
            off: 0,
        });
        let on = props
            .walls
            .iter()
            .map(|w| (w.id, w.confidence))
            .chain(props.openings.iter().map(|o| (o.id, o.confidence)))
            .chain(props.rooms.iter().map(|r| (r.id, r.confidence)))
            .chain(props.grids.iter().map(|g| (g.id, g.confidence)))
            .chain(props.columns.iter().map(|c| (c.id, c.confidence)))
            .filter(|(_, c)| *c >= 0.5)
            .map(|(i, _)| i)
            .collect();
        let r = &props.report;
        let mut msg = crate::tr(
            "dlg.dw.st.recognized",
            &[
                ("walls", &props.walls.len().to_string()),
                ("doors", &r.doors.to_string()),
                ("windows", &r.windows.to_string()),
                ("rooms", &props.rooms.len().to_string()),
                ("grids", &props.grids.len().to_string()),
                ("columns", &props.columns.len().to_string()),
            ],
        );
        if let Some(note) = super::unreadable_note(r, crate::ui_lang_now()) {
            msg = format!("{msg}; {note}");
        }
        self.recog = Some(Recog { drawing, props, on });
        msg
    }

    /// The chosen proposals of the current drawing were created, `off` others were not.
    pub(super) fn guide_taken(&mut self, off: usize) {
        if let Some(l) = &mut self.guide.left {
            l.off = off;
        }
    }

    /// Recognise again, in the background.
    pub fn guide_run(&mut self) {
        self.guide.want = true;
    }

    /// Once a frame: starts and ends the recognition, and drops proposals of an older state.
    pub fn guide_tick(&mut self, ed: &Editor) -> Option<String> {
        let live = |ds: &Self, of: Of| ds.list.iter().any(|d| (d.id, d.gen) == of);
        if self.recog.is_some() && self.guide.made.as_ref().is_some_and(|m| !live(self, m.0)) {
            self.recog = None;
            self.guide.left = None;
        }
        if std::mem::take(&mut self.guide.want) {
            self.guide_stop();
            self.recog = None;
            self.guide.left = None;
            let ask = self.ask(ed)?;
            let of = ask.of;
            let job = Job::spawn("dlg.dw.recog", move |c: &Arc<Progress>| {
                c.phase("job.stage.prepare", 0.0, 1.0);
                Ok(ask.run())
            });
            self.guide.job = Some((of, job));
        }
        let (of, mut job) = self.guide.job.take()?;
        if !live(self, of) {
            job.cancel();
            self.guide.want = self.list.get(self.sel).is_some_and(|d| d.id == of.0);
            return None;
        }
        match job.poll() {
            Poll::Running => self.guide.job = Some((of, job)),
            Poll::Done(f) => return Some(self.take_found(f)),
            Poll::Failed(e) => return Some(e),
            Poll::Cancelled => return Some(tr("job.cancelled")),
        }
        None
    }

    fn guide_stop(&mut self) -> bool {
        let job = self.guide.job.take();
        if let Some((_, j)) = &job {
            j.cancel();
        }
        job.is_some()
    }

    /// The window was closed.
    pub fn guide_close(&mut self) {
        self.guide_stop();
        self.end_pair();
        (self.guide.hint, self.guide.spot, self.guide.want) = (None, None, false);
    }

    fn end_pair(&mut self) {
        if std::mem::take(&mut self.edit.align.pair) {
            self.edit.align.run = None;
        }
    }

    fn guide_to(&mut self, step: usize) {
        self.end_pair();
        (self.guide.hint, self.guide.spot) = (None, None);
        self.guide.step = step;
        if step != CHECK {
            return;
        }
        // the choice made so far stays while nothing it came from has changed
        let Some(d) = self.list.get(self.sel) else { return };
        let mut roles = self.guide.roles.get(&d.id).cloned().unwrap_or_default();
        roles.retain(|l, r| *r != LayerRole::Auto && d.shown(l));
        let now = ((d.id, d.gen), self.version, roles);
        let same = self.recog.as_ref().is_some_and(|r| r.drawing == self.sel) && self.guide.made == Some(now);
        self.guide.want = !same;
    }

    pub fn guide_back(&mut self) {
        self.guide_to(self.guide.step.saturating_sub(1));
    }

    /// The head of the window, and the whole of the first two steps. `true` with the third one,
    /// whose content follows.
    pub fn guide_ui(&mut self, ui: &mut egui::Ui, ed: &Editor, said: &mut Option<String>) -> bool {
        let Some(id) = self.list.get(self.sel).map(|d| d.id) else {
            return false;
        };
        if self.guide.of != Some(id) {
            self.guide_close();
            let walls = ed.model.sql().query_row("SELECT EXISTS(SELECT 1 FROM wall)", [], |r| r.get(0));
            let g = &mut self.guide;
            (g.of, g.step, g.left) = (Some(id), 0, None);
            // a drawing beside others or under a model has its place already
            g.zero = self.list.len() == 1 && !walls.unwrap_or(true);
        }
        let th = ddc_ui::theme::of(ui.ctx());
        let (step, total) = ((self.guide.step + 1).to_string(), STEPS.to_string());
        let title = tr(["dwg_edit.g_size", "dwg_edit.g_layers", "dwg_edit.g_check"][self.guide.step]);
        let count = crate::tr("onb.counter", &[("n", &step), ("total", &total)]);
        ui.label(RichText::new(format!("{count}: {title}")).strong());
        match self.guide.step {
            0 => self.size_step(ui, &th, ed, said),
            1 => self.layers_step(ui, &th),
            _ => return !self.busy_row(ui, &th, said),
        }
        let mut go = 0i8;
        crate::ui_kit::dialog_footer(ui, |ui| {
            if Button::primary(&tr("onb.next")).show(ui, &th).clicked() {
                go = 1;
            }
            if self.guide.step > 0 && Button::quiet(&tr("onb.back")).show(ui, &th).clicked() {
                go = -1;
            }
        });
        match go {
            1 if self.pair_done() => {
                // two clicked points wait for their distance: it counts
                if self.apply_pair(ed.tool.units, said) {
                    self.guide_to(1);
                }
            }
            1 => self.guide_to(self.guide.step + 1),
            -1 => self.guide_back(),
            _ => {}
        }
        false
    }

    fn busy_row(&mut self, ui: &mut egui::Ui, th: &ddc_ui::Theme, said: &mut Option<String>) -> bool {
        if self.guide.want {
            ui.ctx().request_repaint();
            return true;
        }
        let Some((_, job)) = &self.guide.job else {
            return false;
        };
        let n = self.list.get(self.sel).map_or(0, |d| d.u.lines.len() + d.u.arcs.len());
        let n = crate::jobs::count_text(crate::ui_lang(), n as u64);
        let text = format!("{}: {n} · {}", tr("dlg.dw.recog"), crate::jobs::clock(job.elapsed()));
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        widgets::progress(ui, th, None, &text);
        if Button::quiet(&tr("dlg.cancel")).show(ui, th).clicked() {
            self.guide_stop();
            *said = Some(tr("job.cancelled"));
        }
        true
    }

    fn size_step(&mut self, ui: &mut egui::Ui, th: &ddc_ui::Theme, ed: &Editor, said: &mut Option<String>) {
        let units = ed.tool.units;
        let Some(d) = self.list.get(self.sel) else { return };
        let (id, key) = (d.id, (d.id, self.version));
        let size = match self.guide.size {
            Some((k, s)) if k == key => s,
            _ => d.fit_bbox(),
        };
        self.guide.size = Some((key, size));
        if let Some((lo, hi)) = size {
            let (w, h) = (display_length(hi.x - lo.x, units), display_length(hi.y - lo.y, units));
            ui.label(crate::tr("dwg_edit.g_is", &[("w", &w), ("h", &h)]));
        }
        let weak = |t: String| RichText::new(t).color(th.sem().text_secondary);
        let run = self.edit.align.run.as_ref().filter(|r| r.0 == id && self.edit.align.pair);
        let Some(n) = run.map(|r| r.1.len()) else {
            ui.label(weak(tr("dwg_edit.g_two")));
            if Button::secondary(&tr("dwg_edit.g_click")).show(ui, th).clicked() {
                self.start_pair(ed.level);
            }
            return;
        };
        let n = (n.min(1) + 1).to_string();
        ui.label(weak(crate::tr("dwg_edit.align_from", &[("n", &n)])));
        if !self.pair_done() {
            return;
        }
        widgets::checkbox(ui, th, &mut self.guide.zero, &tr("dwg_edit.g_zero"));
        if self.len_row(ui, units, &tr("view_gfx.apply")) {
            self.apply_pair(units, said);
        }
    }

    /// Clicks in the plan give two points of the current drawing from here on.
    fn start_pair(&mut self, level: i64) {
        let Some(d) = self.list.get_mut(self.sel) else { return };
        let (id, at, hidden) = (d.id, d.level, !d.visible);
        d.visible = true;
        if hidden {
            self.touch();
        }
        self.exit_modes();
        self.edit.align.start_pair(id);
        if at != level {
            if let Some(b) = self.guide.size.and_then(|s| s.1) {
                self.show_box(b, at);
            }
        }
    }

    fn pair_done(&self) -> bool {
        self.edit.align.pair && self.edit.align.run.as_ref().is_some_and(|r| r.1.len() == 2)
    }

    /// The typed distance goes to the two clicked points. `false` when it cannot be read.
    fn apply_pair(&mut self, units: Units, said: &mut Option<String>) -> bool {
        let done = self.align_typed(units, crate::units::flag_mark(crate::ui_is_ru()));
        let done = done.and_then(|len| self.align_len(len, self.guide.zero));
        let ok = done.is_some();
        *said = Some(done.unwrap_or_else(super::align::unread_len));
        ok
    }

    fn layers_step(&mut self, ui: &mut egui::Ui, th: &ddc_ui::Theme) {
        ui.label(RichText::new(tr("dwg_edit.g_hint")).color(th.sem().text_secondary));
        let Some(d) = self.list.get(self.sel) else { return };
        let roles = self.guide.roles.entry(d.id).or_default();
        let names = LayerRole::ALL.map(role_label);
        let mut hint = None;
        egui::ScrollArea::vertical().id_salt("dwg_guide_layers").max_height(LIST_H).show(ui, |ui| {
            for l in d.layers.iter().filter(|l| l.shown() && l.count > 0) {
                let row = ui.horizontal(|ui| {
                    ui.set_min_height(th.d().row);
                    let w = (ui.available_width() - ROLE_W - ui.spacing().item_spacing.x).max(60.0);
                    ui.allocate_ui(egui::vec2(w, th.d().row), |ui| {
                        ui.set_min_width(w);
                        crate::ui_kit::elided(ui, &format!("{} · {}", l.name, l.count));
                    });
                    let was = roles.get(&l.name).copied().unwrap_or_default();
                    let auto = match dm::role_by_name(&l.name) {
                        LayerRole::Auto => names[0].clone(),
                        r => format!("{}: {}", names[0], role_label(r)),
                    };
                    let mut items: Vec<&str> = names.iter().map(String::as_str).collect();
                    items[0] = &auto;
                    let mut at = LayerRole::ALL.iter().position(|r| *r == was).unwrap_or(0);
                    let changed = widgets::field::in_row_named(&l.name, || {
                        widgets::dropdown(ui, th, ("dwg_role", &l.name), &mut at, &items, Some(ROLE_W))
                    })
                    .changed();
                    if changed {
                        roles.insert(l.name.clone(), LayerRole::ALL[at]);
                    }
                });
                if ui.rect_contains_pointer(row.response.rect) {
                    hint = Some(l.name.clone());
                }
            }
        });
        if hint != self.guide.hint {
            self.guide.hint = hint;
            ui.ctx().request_repaint();
        }
    }

    /// What no proposal explains, each with a way to its places.
    pub fn left_ui(&mut self, ui: &mut egui::Ui) {
        let Some(l) = &self.guide.left else { return };
        let mut rows = vec![];
        let mut row = |key: &str, label: &str, name: &str, n: usize| {
            if n > 0 {
                let n = n.to_string();
                rows.push((key.to_string(), crate::tr(label, &[("name", name), ("n", &n)])));
            }
        };
        row("lines", "dwg_edit.g_lines", "", l.spots.lines.len());
        row("openings", "dwg_edit.g_open", "", l.spots.openings.len());
        let mut blocks: Vec<_> = l.spots.blocks.iter().map(|(k, v)| (k.as_str(), v.len())).collect();
        blocks.sort_by(|a, b| b.1.cmp(&a.1));
        for (name, n) in blocks.into_iter().take(BLOCKS_SHOWN) {
            row(&format!("block {name}"), "dwg_edit.g_block", name, n);
        }
        let off = (l.off > 0).then(|| crate::tr("dwg_edit.g_off", &[("n", &l.off.to_string())]));
        if rows.is_empty() && off.is_none() {
            return;
        }
        let th = ddc_ui::theme::of(ui.ctx());
        ui.separator();
        ui.label(RichText::new(tr("dwg_edit.g_left")).strong());
        let mut show = None;
        for (key, text) in rows {
            ui.horizontal(|ui| {
                let tip = Button::quiet(&tr("clash.show")).small().show(ui, &th);
                if tip.clicked() {
                    show = Some(key);
                }
                crate::ui_kit::elided(ui, &text);
            });
        }
        if let Some(t) = off {
            ui.label(t);
        }
        if let Some(key) = show {
            self.show_left(&key);
        }
    }

    /// The next place of one kind of leftovers.
    fn show_left(&mut self, key: &str) {
        let (Some(l), Some(d)) = (&mut self.guide.left, self.list.get(self.sel)) else {
            return;
        };
        let places = match key {
            "lines" => Some(&l.spots.lines),
            "openings" => Some(&l.spots.openings),
            k => k.strip_prefix("block ").and_then(|n| l.spots.blocks.get(n)),
        };
        let Some(places) = places.filter(|p| !p.is_empty()) else { return };
        let at = l.at.entry(key.to_string()).or_insert(0);
        let (lo, hi) = places[*at % places.len()];
        *at += 1;
        let (spot, pad) = ((v2(lo.0, lo.1), v2(hi.0, hi.1)), v2(1.0, 1.0));
        let level = d.level;
        self.guide.spot = Some(spot);
        self.show_box((spot.0 - pad, spot.1 + pad), level);
    }

    /// The layer under the cursor in the list, and the leftover shown last.
    pub(super) fn paint_guide(&self, p: &Painter, to_s: &dyn Fn(V2) -> Pos2, level: i64, accent: Color32) {
        let Some(d) = self.list.get(self.sel).filter(|d| d.level == level) else {
            return;
        };
        let pen = Stroke::new(2.0, accent);
        let at = |q: (f64, f64)| to_s(v2(q.0, q.1));
        if let Some(l) = &self.guide.hint {
            for s in d.u.lines.iter().filter(|s| s.layer == *l).take(HINT_LINES) {
                p.line_segment([at(s.a), at(s.b)], pen);
            }
            for s in d.u.closed.iter().filter(|s| s.layer == *l).take(HINT_LINES / 10) {
                p.add(egui::Shape::closed_line(s.pts.iter().map(|q| at(*q)).collect(), pen));
            }
        }
        if let Some((a, b)) = self.guide.spot {
            let r = Rect::from_two_pos(to_s(a), to_s(b)).expand(4.0);
            p.rect_stroke(r, 0.0, pen, egui::StrokeKind::Outside);
        }
    }
}

/// Number of proposals of all kinds.
pub(super) fn all_of(r: &Recog) -> usize {
    Class::ALL.iter().map(|c| r.ids(*c).len()).sum()
}

#[cfg(test)]
mod tests {
    use super::super::Origin;
    use super::*;
    use ddc_io::drawing_model::ULine;

    /// Two pairs of lines 0.2 apart and 4 m long, from (1, 1) and from (1, 5), on layers of their own.
    fn two_layers() -> (Editor, Drawings) {
        let ed = Editor::new_in_memory().unwrap();
        let mut u = Underlay::default();
        for (layer, y) in [("P1", 1.0), ("P2", 5.0)] {
            for y in [y, y + 0.2] {
                let (a, b) = ((1.0, y), (5.0, y));
                u.lines.push(ULine { layer: layer.into(), a, b, dashed: false, pen: 0 });
            }
        }
        let mut ds = Drawings::default();
        ds.add_underlay(u, 0.001, "plan.dxf", None, ed.level, Origin::AsIs, v2(0.0, 0.0));
        ds.recog_open = true;
        (ed, ds)
    }

    fn wait(ds: &mut Drawings, ed: &Editor) {
        ds.guide_tick(ed);
        while ds.guide.job.is_some() {
            std::thread::sleep(std::time::Duration::from_millis(2));
            ds.guide_tick(ed);
        }
    }

    fn walls(ed: &Editor) -> i64 {
        ed.model.sql().query_row("SELECT count(*) FROM wall", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn two_clicks_and_a_length_give_scale_and_zero_point_in_one_undo_step() {
        let (mut ed, mut ds) = two_layers();
        ds.start_pair(ed.level);
        for p in [v2(5.0, 5.0), v2(1.0, 1.0), v2(1.0, 1.0), v2(5.0, 1.0)] {
            // a third click starts the pair again
            assert!(ds.align_click(&mut ed, p, 0.01));
        }
        assert!(ds.sync_tool(super::super::tool_sig(&ed)).is_none(), "the open window keeps the clicks on");
        assert!(ds.pair_done());
        // 4 m on the drawing are 8 m
        assert!(ds.align_len(8.0, true).is_some());
        let l = &ds.list[0].u.lines[0];
        assert!(l.a.0.hypot(l.a.1) < 1e-9 && (l.b.0 - 8.0).hypot(l.b.1) < 1e-9, "{l:?}");
        assert!((ds.list[0].unit - 0.002).abs() < 1e-12);
        ds.sync_undo(&mut ed);
        ed.undo();
        ds.sync_undo(&mut ed);
        let l = &ds.list[0].u.lines[0];
        assert!((l.a.0 - 1.0).hypot(l.a.1 - 1.0) < 1e-9 && (l.b.0 - 5.0).abs() < 1e-9, "{l:?}");
    }

    #[test]
    fn picked_layers_make_the_walls_and_the_rest_is_counted() {
        let (mut ed, mut ds) = two_layers();
        let id = ds.list[0].id;
        ds.guide_to(CHECK);
        wait(&mut ds, &ed);
        assert_eq!(ds.recog.as_ref().unwrap().props.walls.len(), 2);
        ds.guide_back();
        ds.guide.roles.entry(id).or_default().insert("P2".into(), LayerRole::Walls);
        ds.guide_to(CHECK);
        wait(&mut ds, &ed);
        let rc = ds.recog.as_mut().unwrap();
        assert_eq!(rc.props.walls.len(), 1);
        assert!((rc.props.walls[0].a.1 - 5.1).abs() < 1e-9);
        // nothing changed: the choice stays
        rc.on.clear();
        ds.guide_back();
        ds.guide_to(CHECK);
        wait(&mut ds, &ed);
        assert!(ds.recog.as_ref().unwrap().on.is_empty());
        ds.guide.roles.clear();
        ds.guide_to(CHECK);
        wait(&mut ds, &ed);
        let rc = ds.recog.as_mut().unwrap();
        let first = rc.props.walls[0].id;
        rc.on = [first].into();
        ds.accept(&mut ed).unwrap();
        assert_eq!(walls(&ed), 1);
        assert_eq!(ds.guide.left.as_ref().unwrap().off, 1);
        ed.undo();
        assert_eq!(walls(&ed), 0);
    }

    #[test]
    fn proposals_go_when_undo_gives_the_drawing_another_size() {
        let (mut ed, mut ds) = two_layers();
        ds.start_pair(ed.level);
        for p in [v2(1.0, 1.0), v2(5.0, 1.0)] {
            ds.align_click(&mut ed, p, 0.01);
        }
        ds.align_len(8.0, false).unwrap();
        ds.sync_undo(&mut ed);
        ds.recognize(&ed);
        ds.guide_tick(&ed);
        assert!(ds.recog.is_some());
        ed.undo();
        ds.sync_undo(&mut ed);
        ds.guide_tick(&ed);
        assert!(ds.recog.is_none());
    }
}
