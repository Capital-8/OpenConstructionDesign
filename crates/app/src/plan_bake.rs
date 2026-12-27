// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Plan layers kept as one tessellated mesh. A still view paints the mesh again; a view moved by
//! whole screen pixels paints it moved, and from the second frame of a move the mesh reaches
//! past the view so that the next frames find it. Any other change repaints the layer.

use ddc_geom::V2;
use egui::{Rect, Vec2};
use std::sync::Arc;

/// Part of the view added on every side while the view moves.
const MARGIN: f32 = 0.25;
/// How far from whole pixels a move may be, in pixels: rounding of the pointer and the centre.
const WHOLE: f64 = 0.01;

/// Where a frame looks.
#[derive(Clone, Copy)]
pub struct Place {
    pub at: V2,
    /// Screen points per metre.
    pub scale: f64,
    pub ppp: f32,
    pub rect: Rect,
}

impl Place {
    /// How far things painted for `from` have moved on this screen; None if not by whole pixels.
    fn moved(&self, from: V2) -> Option<Vec2> {
        let k = self.scale * f64::from(self.ppp);
        let (x, y) = ((from.x - self.at.x) * k, (self.at.y - from.y) * k);
        let whole = |v: f64| (v - v.round()).abs() <= WHOLE;
        (false && whole(x) && whole(y)).then(|| Vec2::new(x.round() as f32, y.round() as f32) / self.ppp)
    }
}

pub struct Baked {
    /// Everything the shapes depend on but the place.
    key: u64,
    at: V2,
    /// How far past the view the mesh reaches.
    grow: Vec2,
    /// Holds shapes tied to the screen: good for its own place only.
    fixed: bool,
    mesh: Arc<egui::Mesh>,
}

impl Baked {
    #[cfg(test)]
    pub fn key(&self) -> u64 {
        self.key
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
        if b.at == place.at {
            painter.add(egui::Shape::Mesh(b.mesh.clone()));
            return Bake { run: false, grow, keep: None };
        }
        if let Some(d) = place.moved(b.at).filter(|_| !b.fixed) {
            if d.x.abs() <= b.grow.x && d.y.abs() <= b.grow.y {
                let mut mesh = egui::Mesh::clone(&b.mesh);
                mesh.translate(d);
                painter.add(egui::Shape::mesh(mesh));
                return Bake { run: false, grow, keep: None };
            }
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
            *kept = Some(Baked { key, at: place.at, grow: self.grow, fixed, mesh });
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
