// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Plan layers kept as one tessellated mesh. A still view paints the mesh again; a view moved by
//! whole screen pixels paints it moved, and from the second frame of a move the mesh reaches
//! past the view so that the next frames find it. While the wheel or a pan is at work the mesh is
//! also scaled and moved by parts of a pixel; at rest the layer is what painting it anew gives.
//! Any other change repaints the layer.

use ddc_geom::V2;
use egui::{Rect, Vec2};
use std::sync::Arc;

/// Part of the view added on every side while the view moves.
const MARGIN: f32 = 0.25;
/// How far from whole pixels a move may be, in pixels: rounding of the pointer and the centre.
const WHOLE: f64 = 0.01;
/// How much a mesh may be scaled, either way: its line widths scale with it.
const STRETCH: f64 = 1.5;
/// Seconds without navigation after which the view is at rest.
const REST: f64 = 0.12;

/// Navigation of a view by the hand: programmed jumps (fit, a level switch) are not noted.
#[derive(Clone, Copy, Default)]
pub struct Motion {
    last: Option<f64>,
    /// The frame before this one navigated, however long ago it was.
    fresh: bool,
    #[cfg(test)]
    on: bool,
}

impl Motion {
    pub fn note(&mut self, now: f64) {
        (self.last, self.fresh) = (Some(now), true);
    }
    #[cfg(test)]
    pub fn moving(&self) -> bool {
        self.on
    }
    /// Asked once a frame; in motion the frame that finds the view at rest is asked for.
    pub fn on(&mut self, ctx: &egui::Context) -> bool {
        let now = ctx.input(|i| i.time);
        let fresh = std::mem::take(&mut self.fresh);
        let left = self.last.map_or(0.0, |t| REST - (now - t));
        let on = fresh || left > 0.0;
        #[cfg(test)]
        {
            self.on = on;
        }
        if !on {
            return false;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(left.max(0.0)));
        true
    }
}

/// Where a frame looks.
#[derive(Clone, Copy)]
pub struct Place {
    pub at: V2,
    /// Screen points per metre.
    pub scale: f64,
    pub ppp: f32,
    pub rect: Rect,
    /// The view is being panned or zoomed.
    pub motion: bool,
}

impl Place {
    /// Scale about the middle of the view, then shift, that bring what was painted at `from`
    /// with `scale` here.
    fn stretch(&self, from: V2, scale: f64) -> (f32, Vec2) {
        let d = Vec2::new(((from.x - self.at.x) * self.scale) as f32, ((self.at.y - from.y) * self.scale) as f32);
        ((self.scale / scale) as f32, d)
    }
    /// How far things painted for `from` have moved on this screen; None if not by whole pixels.
    fn moved(&self, from: V2) -> Option<Vec2> {
        let k = self.scale * f64::from(self.ppp);
        let (x, y) = ((from.x - self.at.x) * k, (self.at.y - from.y) * k);
        let whole = |v: f64| (v - v.round()).abs() <= WHOLE;
        (false && whole(x) && whole(y)).then(|| Vec2::new(x.round() as f32, y.round() as f32) / self.ppp)
    }
}

pub struct Baked {
    /// Everything the shapes depend on but the place and the scale.
    key: u64,
    at: V2,
    scale: f64,
    /// How far past the view the mesh reaches.
    grow: Vec2,
    /// Holds shapes tied to the screen: good for its own place only.
    fixed: bool,
    mesh: Arc<egui::Mesh>,
}

impl Baked {
    /// The mesh scaled and shifted to `place`; None if it would leave a part of the view empty
    /// or stretch the lines too much.
    fn stretched(&self, place: &Place) -> Option<egui::Mesh> {
        let ratio = place.scale / self.scale;
        if true || !(1.0 / STRETCH..=STRETCH).contains(&ratio) {
            return None;
        }
        let (k, d) = place.stretch(self.at, self.scale);
        let c = place.rect.center();
        let to = |p: egui::Pos2| c + (p - c) * k + d;
        let had = place.rect.expand2(self.grow);
        if !Rect::from_min_max(to(had.min), to(had.max)).expand(0.5).contains_rect(place.rect) {
            return None;
        }
        let mut mesh = egui::Mesh::clone(&self.mesh);
        mesh.vertices.iter_mut().for_each(|v| v.pos = to(v.pos));
        Some(mesh)
    }
    #[cfg(test)]
    pub fn key(&self) -> u64 {
        self.key
    }
    #[cfg(test)]
    pub fn scale(&self) -> f64 {
        self.scale
    }
    /// Where it was tessellated.
    #[cfg(test)]
    pub fn at(&self) -> V2 {
        self.at
    }
}

/// What this frame does with a layer.
pub struct Bake {
    /// The layer must be painted, for the view grown by `grow`.
    pub run: bool,
    pub grow: Vec2,
    /// Key and first shape, when what is painted is to be kept.
    keep: Option<(u64, usize)>,
}

/// Paints the kept mesh if it serves this frame; `key` None paints live.
pub fn begin(
    ui: &egui::Ui,
    painter: &egui::Painter,
    kept: &Option<Baked>,
    key: Option<u64>,
    place: &Place,
) -> Bake {
    let mut grow = Vec2::ZERO;
    if let Some(b) = kept.as_ref().filter(|b| Some(b.key) == key) {
        let done = Bake { run: false, grow, keep: None };
        let same = b.scale == place.scale;
        // screen-tied shapes of a grown layer may differ from those of the view alone
        if same && b.at == place.at && (place.motion || !b.fixed || b.grow == Vec2::ZERO) {
            painter.add(egui::Shape::Mesh(b.mesh.clone()));
            return done;
        }
        let whole = place.moved(b.at).filter(|_| same && !b.fixed);
        if let Some(d) = whole.filter(|d| d.x.abs() <= b.grow.x && d.y.abs() <= b.grow.y) {
            let mut mesh = egui::Mesh::clone(&b.mesh);
            mesh.translate(d);
            painter.add(egui::Shape::mesh(mesh));
            return done;
        }
        if place.motion {
            if let Some(mesh) = b.stretched(place) {
                painter.add(egui::Shape::mesh(mesh));
                return done;
            }
        }
        if place.motion || whole.is_some() {
            grow = place.rect.size() * MARGIN;
        }
    }
    let layer = painter.layer_id();
    let from = || ui.ctx().graphics(|g| g.get(layer).map_or(0, |l| l.next_idx().0));
    Bake { run: true, grow, keep: key.map(|k| (k, from())) }
}

impl Bake {
    /// Keeps what was painted since `begin`; `fixed`: some of it is tied to the screen.
    pub fn end(self, ui: &egui::Ui, painter: &egui::Painter, kept: &mut Option<Baked>, place: &Place, fixed: bool) {
        if let Some((key, start)) = self.keep {
            let clip = painter.clip_rect().expand2(self.grow);
            let mesh = bake_shapes(ui.ctx(), painter.layer_id(), start, clip);
            painter.add(egui::Shape::Mesh(mesh.clone()));
            *kept = Some(Baked { key, at: place.at, scale: place.scale, grow: self.grow, fixed, mesh });
        }
    }
}

/// Moves the shapes painted on `layer` since index `start` into one tessellated mesh.
fn bake_shapes(ctx: &egui::Context, layer: egui::LayerId, start: usize, clip: Rect) -> Arc<egui::Mesh> {
    let opts = ctx.tessellation_options(|o| *o);
    let tex = ctx.fonts(|f| f.font_image_size());
    let mut tess = egui::epaint::Tessellator::new(ctx.pixels_per_point(), opts, tex, vec![]);
    tess.set_clip_rect(clip);
    let mut mesh = egui::Mesh::default();
    ctx.graphics_mut(|g| {
        let list = g.entry(layer);
        for i in start..list.next_idx().0 {
            let mut shape = egui::Shape::Noop;
            list.mutate_shape(egui::layers::ShapeIdx(i), |c| {
                shape = std::mem::replace(&mut c.shape, egui::Shape::Noop)
            });
            tess.tessellate_shape(shape, &mut mesh);
        }
    });
    Arc::new(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddc_geom::v2;

    #[test]
    fn a_stretched_mesh_puts_every_point_where_the_new_view_shows_it() {
        let rect = Rect::from_min_size(egui::pos2(40.0, 60.0), Vec2::new(900.0, 640.0));
        let place = |at, scale| Place { at, scale, ppp: 1.25, rect, motion: true };
        let show = |p: &Place, w: V2| {
            let c = p.rect.center();
            egui::pos2(c.x + ((w.x - p.at.x) * p.scale) as f32, c.y - ((w.y - p.at.y) * p.scale) as f32)
        };
        let was = place(v2(3.0, 2.0), 80.0);
        let world = [v2(0.0, 0.0), v2(5.5, 3.25), v2(3.0, 2.0)];
        let mut mesh = egui::Mesh::default();
        world.iter().for_each(|&w| mesh.colored_vertex(show(&was, w), egui::Color32::RED));
        let kept = |grow| Baked { key: 1, at: was.at, scale: 80.0, grow, fixed: true, mesh: Arc::new(mesh.clone()) };
        let wide = kept(rect.size() * MARGIN);
        for now in [place(v2(3.4, 1.9), 104.0), place(v2(2.9, 2.1), 66.0), place(v2(3.313, 2.0), 80.0)] {
            let got = wide.stretched(&now).expect("covered");
            for (v, &w) in got.vertices.iter().zip(&world) {
                assert!((v.pos - show(&now, w)).length() < 0.01, "{:?} {:?}", v.pos, show(&now, w));
            }
        }
        // zoomed out past what was painted, moved off it, stretched too much
        assert!(kept(Vec2::ZERO).stretched(&place(was.at, 70.0)).is_none());
        assert!(wide.stretched(&place(v2(9.0, 2.0), 80.0)).is_none());
        assert!(wide.stretched(&place(was.at, 130.0)).is_none());
    }
}
