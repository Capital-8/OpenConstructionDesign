// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Column widths of the schedule grid: drag the header edge to resize, double-click the edge to
//! fit the content, text that does not fit is elided with a tooltip. The decisions are pure
//! functions (clamp, fit, edge hit, scroll to a column) and are tested without a frame.

use super::*;
use std::collections::HashMap;

/// Narrowest a column can be dragged.
pub const MIN_W: f32 = 48.0;
/// Widest a column can be dragged or fitted.
pub const MAX_W: f32 = 640.0;
/// Pointer distance from a column edge that still grabs it.
pub const SLOP: f32 = 4.0;
/// Text inset on each side of a cell.
pub const PAD: f32 = 6.0;
/// Rows measured by "fit to content".
pub const FIT_ROWS: usize = 500;

pub fn rgb(c: [u8; 3]) -> egui::Color32 {
    egui::Color32::from_rgb(c[0], c[1], c[2])
}

pub fn clamp_width(w: f32) -> f32 {
    if w.is_finite() {
        w.clamp(MIN_W, MAX_W)
    } else {
        MIN_W
    }
}

/// Width that shows the widest of `text_widths` whole, clamped to `min..=max`.
pub fn autofit(text_widths: &[f32], min: f32, max: f32) -> f32 {
    let widest = text_widths
        .iter()
        .copied()
        .filter(|w| w.is_finite())
        .fold(0.0f32, f32::max);
    (widest + 2.0 * PAD).clamp(min, max.max(min))
}

/// Which column's right edge is under `x` (grid coordinates): index into the visible columns.
/// `xs` are the cumulative edges, `xs[0] == 0`; the nearest edge within `slop` wins.
pub fn hit_edge(x: f32, xs: &[f32], slop: f32) -> Option<usize> {
    (1..xs.len())
        .map(|e| (e - 1, (xs[e] - x).abs()))
        .filter(|&(_, d)| d <= slop)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(k, _)| k)
}

/// Room for text in a column of width `w`.
#[cfg(test)]
pub fn text_room(w: f32) -> f32 {
    (w - 2.0 * PAD).max(1.0)
}

/// True when text of width `text_w` does not fit a column of width `col_w`
/// (the painted decision is the galley's own `elided`; this one pins the rule).
#[cfg(test)]
pub fn is_cut(text_w: f32, col_w: f32) -> bool {
    text_w > text_room(col_w) + 0.5
}

/// Width of every table column: the stored width (by column key) or the built default.
pub fn widths(cols: &[Col], stored: &HashMap<String, f32>) -> Vec<f32> {
    cols.iter()
        .map(|c| clamp_width(stored.get(&c.key).copied().unwrap_or(c.width)))
        .collect()
}

/// Cumulative edges of the visible columns `vis` (table indices), counted from the side the
/// table is read from: `xs[0] == 0`.
pub fn edges(ws: &[f32], vis: &[usize]) -> Vec<f32> {
    let mut xs = vec![0.0f32];
    for &j in vis {
        xs.push(xs.last().copied().unwrap_or(0.0) + ws.get(j).copied().unwrap_or(MIN_W));
    }
    xs
}

/// Where the visible columns stand on the screen: `xs` counts from the side the table is read
/// from, `span` holds all of them.
#[derive(Clone, Copy)]
pub struct Lay<'a> {
    pub xs: &'a [f32],
    pub span: egui::Rangef,
    pub turned: bool,
}

impl Lay<'_> {
    /// Distance of the screen place `x` from the side the first column stands at.
    pub fn from_start(&self, x: f32) -> f32 {
        if self.turned { self.span.max - x } else { x - self.span.min }
    }

    /// Screen place at the distance `d` from that side.
    pub fn at(&self, d: f32) -> f32 {
        if self.turned { self.span.max - d } else { self.span.min + d }
    }

    /// The cells `a..b` of the line `y` as one.
    pub fn cells(&self, a: usize, b: usize, y: egui::Rangef) -> Rect {
        let (p, q) = (self.at(self.xs[a]), self.at(self.xs[b]));
        Rect::from_x_y_ranges(p.min(q)..=p.max(q), y)
    }

    pub fn cell(&self, k: usize, y: egui::Rangef) -> Rect {
        self.cells(k, k + 1, y)
    }

    /// The column under the screen place `x`.
    pub fn col_at(&self, x: f32) -> Option<usize> {
        let d = self.from_start(x);
        (1..self.xs.len()).find(|&e| d < self.xs[e]).map(|e| e - 1)
    }

    /// Where a list under `cell` hangs, and by which corner.
    pub fn under(&self, cell: Rect) -> (Align2, egui::Pos2) {
        match self.turned {
            true => (Align2::RIGHT_TOP, cell.right_bottom()),
            false => (Align2::LEFT_TOP, cell.left_bottom()),
        }
    }

    /// One line of text in a cell (`indent` extra at its start), elided when it does not fit the
    /// cell or the part of it the pane shows.
    /// Numbers stand at the right whichever way the table reads, so their digits line up.
    /// Returns true when it was cut, so the caller can offer the full text in a tooltip.
    #[allow(clippy::too_many_arguments)]
    pub fn paint_cell(
        &self,
        ui: &egui::Ui,
        cell: Rect,
        indent: f32,
        text: &str,
        font: egui::FontId,
        color: egui::Color32,
        right: bool,
    ) -> bool {
        let mut inner = Self::inner(cell);
        if self.turned {
            inner.max.x = (inner.max.x - indent).max(inner.min.x);
        } else {
            inner.min.x = (inner.min.x + indent).min(inner.max.x);
        }
        ddc_ui::widgets::text::paint_shown(ui, inner, text, font, color, self.side(right))
    }

    /// The header over a column of cells: the pane's edge covers it, only a narrow column
    /// shortens it.
    pub fn paint_head(
        &self,
        ui: &egui::Ui,
        cell: Rect,
        text: &str,
        font: egui::FontId,
        color: egui::Color32,
        right: bool,
    ) -> bool {
        ddc_ui::widgets::text::paint_head(ui, Self::inner(cell), text, font, color, self.side(right))
    }

    fn inner(cell: Rect) -> Rect {
        cell.shrink2(Vec2::new(PAD.min(cell.width() / 2.0), 0.0))
    }

    fn side(&self, right: bool) -> egui::Align {
        if right || self.turned { egui::Align::Max } else { egui::Align::Min }
    }
}

/// Tooltip of the cell `r`: its text when that is cut, then what else there is to say.
pub(super) fn cell_tip(ui: &egui::Ui, r: Rect, id: egui::Id, lines: Vec<String>) {
    if !lines.is_empty() {
        ui.interact(r, id, Sense::hover()).on_hover_text(lines.join("\n"));
    }
}

/// The sideways scroll of a table read from the right. egui counts its offset from the left; the
/// table counts from the right, where its first column stands.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FromRight {
    /// Width of the content, of the pane and of what the pane showed, last frame.
    content: f32,
    pane: f32,
    view: f32,
}

impl FromRight {
    /// The offset to set before a frame that shows `content` in `pane`, `want` from the right.
    /// `None` leaves the scroll as the person left it.
    pub fn offset(&self, content: f32, pane: f32, want: f32, asked: bool) -> Option<f32> {
        if !asked && self.content == content && self.pane == pane {
            return None;
        }
        Some((content - self.room(pane) - want).max(0.0))
    }

    /// Width `pane` shows: less than its own when a bar stood beside the content last frame.
    pub fn room(&self, pane: f32) -> f32 {
        if self.pane == pane { self.view } else { pane }
    }

    /// Notes what the frame showed; the distance from the right it came to.
    pub fn note(&mut self, content: f32, pane: f32, view: f32, offset: f32) -> f32 {
        *self = Self { content, pane, view };
        (content.max(view) - view - offset).max(0.0)
    }
}

/// Horizontal scroll offset that brings visible column `k` fully into the viewport
/// `[offset, offset + view_w]`; `None` when it already is. A column wider than the viewport
/// aligns its left edge.
pub fn scroll_x_for(xs: &[f32], k: usize, offset: f32, view_w: f32) -> Option<f32> {
    let (l, r) = (*xs.get(k)?, *xs.get(k + 1)?);
    if l < offset || r - l > view_w {
        Some(l.max(0.0))
    } else if r > offset + view_w {
        Some((r - view_w).max(0.0))
    } else {
        None
    }
}

fn drag_id() -> egui::Id {
    egui::Id::new("ddc.table.col_drag")
}

/// Edge grab zone of column `j` whose far edge is at `x`, its left one when `turned`: returns a
/// new width while dragging
/// and `fit` on a double-click.
pub(super) struct EdgeOut {
    pub width: Option<(usize, f32)>,
    pub fit: Option<usize>,
}

pub(super) fn edge_widget(
    ui: &mut egui::Ui,
    hdr: Rect,
    (x, turned): (f32, bool),
    j: usize,
    width: f32,
    accent: egui::Color32,
    out: &mut EdgeOut,
) {
    let zone = Rect::from_center_size(
        egui::pos2(x, hdr.center().y),
        Vec2::new(SLOP * 2.0, hdr.height()),
    );
    let r = ui.interact(
        zone,
        ui.id().with(("hdr_edge", j)),
        Sense::click_and_drag(),
    );
    if r.hovered() || r.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeColumn);
        ui.painter()
            .line_segment([zone.center_top(), zone.center_bottom()], (1.5, accent));
    }
    if r.hovered() && !r.dragged() {
        r.clone().on_hover_text(crate::tr("sch.ui.col_edge", &[]));
    }
    if r.double_clicked() {
        out.fit = Some(j);
        return;
    }
    if r.drag_started() {
        ui.ctx().data_mut(|d| d.insert_temp(drag_id(), width));
    }
    if r.dragged() {
        let base: Option<f32> = ui.ctx().data(|d| d.get_temp(drag_id()));
        let (now, origin) = ui.input(|i| (i.pointer.interact_pos(), i.pointer.press_origin()));
        if let (Some(b), Some(n), Some(o)) = (base, now, origin) {
            out.width = Some((j, clamp_width(if turned { b + o.x - n.x } else { b + n.x - o.x })));
        }
    }
}

/// Width of `s` as painted: shaped letters are not as wide as the written ones.
fn text_width(ui: &egui::Ui, s: &str, font: &egui::FontId) -> f32 {
    let shown = ddc_ui::rtl::display(s).into_owned();
    ui.painter().layout_no_wrap(shown, font.clone(), egui::Color32::PLACEHOLDER).size().x
}

/// Width of a column that shows its header whole, with the mark of the sorted column.
fn head_width(ui: &egui::Ui, c: &Col, u: Units, font: &egui::FontId) -> f32 {
    autofit(&[text_width(ui, &format!("{} ▲", header(c, u)), font).ceil()], MIN_W, MAX_W)
}

impl View {
    /// Widths of all table columns on the current tab.
    pub(super) fn col_widths(&self) -> Vec<f32> {
        let Some(tb) = self.table.as_ref() else {
            return vec![];
        };
        widths(&tb.cols, &self.tabs[self.cat.index()].widths)
    }

    /// Edges of the visible columns.
    pub(super) fn col_xs(&self) -> Vec<f32> {
        edges(&self.col_widths(), &self.visible_cols())
    }

    pub(super) fn set_col_width(&mut self, j: usize, w: f32) {
        let Some(key) = self
            .table
            .as_ref()
            .and_then(|t| t.cols.get(j))
            .map(|c| c.key.clone())
        else {
            return;
        };
        self.tabs[self.cat.index()]
            .widths
            .insert(key, clamp_width(w));
    }

    /// Width that shows whole the header, the first `FIT_ROWS` values of column `j` and, of
    /// numbers, the largest, the smallest and the total.
    pub(super) fn fit_width(&self, ui: &egui::Ui, j: usize, u: Units, font: &egui::FontId) -> f32 {
        let Some(tb) = self.table.as_ref() else {
            return MIN_W;
        };
        let measure = |s: String| text_width(ui, &s, font);
        let c = &tb.cols[j];
        let mut ws = vec![head_width(ui, c, u, font) - 2.0 * PAD];
        let shown = self.ord.iter().take(FIT_ROWS).map(|&i| fmt(&tb.rows[i as usize].vals[j], c.kind, u));
        if !c.kind.numeric() {
            ws.extend(shown.map(measure));
            return autofit(&ws, MIN_W, MAX_W);
        }
        let mut texts: Vec<String> = shown.collect();
        let nums = self.ord.iter().filter_map(|&i| match &tb.rows[i as usize].vals[j] {
            Val::N(x) if x.is_finite() => Some(*x),
            _ => None,
        });
        let ends = nums.fold(None, |e: Option<(f64, f64)>, x| Some(e.map_or((x, x), |(a, b)| (a.min(x), b.max(x)))));
        let tot = self.tot.get(j).copied().flatten();
        for x in [ends.map(|e| e.0), ends.map(|e| e.1), tot].into_iter().flatten() {
            texts.push(fmt(&Val::N(x), c.kind, u));
        }
        if let (Some(p), Some(s)) = (self.part.get(j).and_then(Option::as_ref), texts.last()) {
            let s = p.label(s);
            texts.push(s);
        }
        // numbers of one form are measured once, in the widest digit
        let digit = ('0'..='9').max_by(|a, b| measure(a.to_string()).total_cmp(&measure(b.to_string()))).unwrap_or('0');
        let forms: HashSet<String> =
            texts.iter().map(|s| s.chars().map(|c| if c.is_ascii_digit() { digit } else { c }).collect()).collect();
        ws.extend(forms.into_iter().map(|s| measure(s).ceil()));
        autofit(&ws, MIN_W, MAX_W)
    }

    /// Widens the columns nobody has set a width for, so that a schedule opens with its headers
    /// and its numbers whole.
    pub(super) fn widen_cols(&mut self, ui: &egui::Ui, u: Units, font: &egui::FontId) {
        if std::mem::replace(&mut self.widened, true) {
            return;
        }
        let stored = &self.tabs[self.cat.index()].widths;
        let need: Vec<(usize, f32)> = self.table.iter().flat_map(|tb| tb.cols.iter().enumerate())
            .filter(|(_, c)| !stored.contains_key(&c.key))
            .map(|(j, c)| (j, if c.kind.numeric() { self.fit_width(ui, j, u, font) } else { head_width(ui, c, u, font) }))
            .collect();
        let Some(tb) = self.table.as_mut() else { return };
        for (j, w) in need {
            tb.cols[j].width = tb.cols[j].width.max(w);
        }
    }

    /// Keep the active column inside the horizontal viewport (uses the current widths).
    pub(super) fn reveal_col(&mut self, j: usize) {
        let vis = self.visible_cols();
        let Some(k) = vis.iter().position(|&c| c == j) else {
            return;
        };
        let (off, w) = self.hview;
        if let Some(x) = scroll_x_for(&self.col_xs(), k, off, w) {
            self.scroll_x = Some(x);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col_of(key: &str, w: f32) -> Col {
        let mut c = col(key, key, Kind::Text, Edit::No);
        c.width = w;
        c
    }

    #[test]
    fn width_clamps_to_min_and_max() {
        assert_eq!(clamp_width(10.0), MIN_W);
        assert_eq!(clamp_width(-5.0), MIN_W);
        assert_eq!(clamp_width(100.0), 100.0);
        assert_eq!(clamp_width(5000.0), MAX_W);
        assert_eq!(clamp_width(f32::NAN), MIN_W);
    }

    #[test]
    fn autofit_takes_widest_plus_padding_and_clamps() {
        assert_eq!(autofit(&[40.0, 90.0, 70.0], MIN_W, MAX_W), 90.0 + 2.0 * PAD);
        assert_eq!(autofit(&[], MIN_W, MAX_W), MIN_W);
        assert_eq!(autofit(&[5.0], MIN_W, MAX_W), MIN_W);
        assert_eq!(autofit(&[9000.0], MIN_W, MAX_W), MAX_W);
        assert_eq!(autofit(&[f32::NAN, 60.0], MIN_W, MAX_W), 60.0 + 2.0 * PAD);
    }

    #[test]
    fn edge_hit_uses_slop_and_picks_nearest() {
        let xs = [0.0, 100.0, 180.0, 300.0];
        assert_eq!(hit_edge(100.0, &xs, SLOP), Some(0));
        assert_eq!(hit_edge(104.0, &xs, SLOP), Some(0));
        assert_eq!(hit_edge(96.0, &xs, SLOP), Some(0));
        assert_eq!(hit_edge(104.5, &xs, SLOP), None);
        assert_eq!(hit_edge(50.0, &xs, SLOP), None);
        assert_eq!(hit_edge(300.0, &xs, SLOP), Some(2));
        // the left border of the first column is not an edge
        assert_eq!(hit_edge(0.0, &xs, SLOP), None);
        // two edges inside the slop: the nearer one
        let tight = [0.0, 10.0, 16.0];
        assert_eq!(hit_edge(14.0, &tight, SLOP), Some(1));
        assert_eq!(hit_edge(5.0, &[0.0], SLOP), None);
    }

    #[test]
    fn a_table_read_from_the_right_scrolls_from_its_right_end() {
        let mut s = FromRight::default();
        assert_eq!(s.offset(900.0, 400.0, 0.0, false), Some(500.0), "opens at the first column");
        assert_eq!(s.note(900.0, 400.0, 400.0, 500.0), 0.0);
        assert_eq!(s.offset(900.0, 400.0, 0.0, false), None, "the person's own scroll stays");
        assert_eq!(s.note(900.0, 400.0, 400.0, 380.0), 120.0);
        // a column dragged wider: the same distance from the right is kept
        assert_eq!(s.offset(950.0, 400.0, 120.0, false), Some(430.0));
        assert_eq!(s.offset(900.0, 400.0, 500.0, true), Some(0.0), "the last column");
        // a bar beside the content
        assert_eq!(s.note(900.0, 400.0, 384.0, 500.0), 16.0);
        assert_eq!(s.offset(900.0, 400.0, 0.0, true), Some(516.0));
        // narrower than the pane
        assert_eq!(s.note(399.0, 400.0, 400.0, 0.0), 0.0);
    }

    #[test]
    fn cells_stand_from_the_side_the_table_is_read_from() {
        let xs = [0.0, 100.0, 180.0, 300.0];
        let span = egui::Rangef::new(20.0, 320.0);
        let y = egui::Rangef::new(0.0, 20.0);
        for (turned, first, last, run) in [(false, 20.0, 200.0, 20.0), (true, 220.0, 20.0, 140.0)] {
            let l = Lay { xs: &xs, span, turned };
            assert_eq!(l.cell(0, y).left(), first);
            assert_eq!(l.cell(2, y).left(), last);
            assert_eq!(l.cells(0, 2, y), Rect::from_x_y_ranges(run..=run + 180.0, y));
            for k in 0..3 {
                assert_eq!(l.col_at(l.cell(k, y).center().x), Some(k));
            }
        }
    }

    #[test]
    fn hidden_columns_have_no_edge() {
        let cols = [col_of("a", 100.0), col_of("b", 80.0), col_of("c", 60.0)];
        let ws = widths(&cols, &HashMap::new());
        let vis = [0usize, 2];
        let xs = edges(&ws, &vis);
        assert_eq!(xs, vec![0.0, 100.0, 160.0]);
        // the edge at x=180 (end of hidden "b" when shown) grabs nothing
        assert_eq!(hit_edge(180.0, &xs, SLOP), None);
        let k = hit_edge(160.0, &xs, SLOP).unwrap();
        assert_eq!(vis[k], 2);
    }

    #[test]
    fn cut_decision_follows_room() {
        assert_eq!(text_room(100.0), 88.0);
        assert!(!is_cut(88.0, 100.0));
        assert!(is_cut(90.0, 100.0));
        assert!(!is_cut(0.0, 10.0));
        assert!(text_room(0.0) >= 1.0);
    }

    #[test]
    fn stored_widths_override_defaults_by_key_and_clamp() {
        let cols = [col_of("a", 100.0), col_of("b", 80.0)];
        let mut st = HashMap::new();
        st.insert("b".to_string(), 250.0);
        st.insert("zzz".to_string(), 10.0);
        assert_eq!(widths(&cols, &st), vec![100.0, 250.0]);
        st.insert("a".to_string(), 3.0);
        assert_eq!(widths(&cols, &st), vec![MIN_W, 250.0]);
        // other column order: the width follows the key
        let swapped = [cols[1].clone(), cols[0].clone()];
        assert_eq!(widths(&swapped, &st), vec![250.0, MIN_W]);
    }

    #[test]
    fn scroll_x_reveals_column_with_custom_widths() {
        let xs = edges(&[100.0, 300.0, 100.0], &[0, 1, 2]);
        assert_eq!(xs, vec![0.0, 100.0, 400.0, 500.0]);
        // viewport 0..250: column 1 (100..400) is wider than the view -> left edge aligns
        assert_eq!(scroll_x_for(&xs, 1, 0.0, 250.0), Some(100.0));
        // viewport wide enough: align the right edge
        assert_eq!(scroll_x_for(&xs, 1, 0.0, 450.0), None);
        assert_eq!(scroll_x_for(&xs, 2, 0.0, 450.0), Some(50.0));
        // already inside
        assert_eq!(scroll_x_for(&xs, 0, 0.0, 250.0), None);
        // scrolled past it to the left
        assert_eq!(scroll_x_for(&xs, 0, 120.0, 250.0), Some(0.0));
        assert_eq!(scroll_x_for(&xs, 9, 0.0, 250.0), None);
    }

    #[test]
    fn view_widths_persist_per_tab_and_drive_the_cursor_scroll() {
        let (_e, mut v, jp, jl) = super::super::tests::sheet();
        let k0 = v.col_xs();
        // two visible columns, defaults
        assert_eq!(k0.len(), 3);
        let (a, b) = (jp.min(jl), jp.max(jl));
        v.set_col_width(a, 300.0);
        v.set_col_width(b, 2.0);
        let xs = v.col_xs();
        assert_eq!(xs, vec![0.0, 300.0, 300.0 + MIN_W]);
        // survives a table rebuild of the same tab
        let tb = v.table.clone().unwrap();
        v.set_table(tb, Units::Metric);
        assert_eq!(v.col_xs(), xs);
        // a viewport of 200 px: revealing the second column scrolls to its right edge
        v.hview = (0.0, 200.0);
        v.reveal_col(b);
        assert_eq!(v.scroll_x, Some(300.0 + MIN_W - 200.0));
        // other tab keeps its own widths
        let other = (v.cat.index() + 1) % Cat::ALL.len();
        assert!(v.tabs[other].widths.is_empty());
    }
}
