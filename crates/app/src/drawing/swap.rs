// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Exchange of an underlay for a newer version of its file: the new content takes the place,
//! scale, level and display of the old one. One undo step.

use std::path::PathBuf;

use ddc_io::drawing_model::Underlay;

use super::history::Step;
use super::{canon_layers, Drawing, Drawings};

fn size(u: &Underlay) -> Option<f64> {
    u.bbox()
        .map(|(a, b)| (b.0 - a.0).hypot(b.1 - a.1))
        .filter(|s| s.is_finite() && *s > 0.0)
}

/// Metres per unit for the new version, read at `own`: those of the old one, scale included,
/// unless the new file is drawn in other units and only `own` gives it a like size.
fn unit_for(old: &Drawing, new: &Underlay, own: f64) -> f64 {
    let (Some(o), Some(n)) = (size(&old.u), size(new)) else {
        return old.unit;
    };
    let off = |unit: f64| (n * unit / own / o).ln().abs();
    if off(own) < 2f64.ln() && off(old.unit) > 5f64.ln() {
        own
    } else {
        old.unit
    }
}

impl Drawings {
    /// Put `u` (m, read at `unit` metres per unit) in the place of drawing `id`. Returns what to
    /// say; `None` when the drawing is gone.
    pub fn swap_version(&mut self, id: u64, mut u: Underlay, unit: f64, path: PathBuf) -> Option<String> {
        let k = self.list.iter().position(|d| d.id == id)?;
        let name = path.file_name().map_or_else(
            || crate::tr("dlg.dw.default_name", &[]),
            |n| n.to_string_lossy().to_string(),
        );
        if u.bbox().is_none() && u.texts.is_empty() {
            return Some(crate::tr("dwg_edit.swap_empty", &[("name", &name)]));
        }
        canon_layers(&mut u);
        let d = &self.list[k];
        let fit = unit_for(d, &u, unit);
        if fit != unit {
            u.scale((0.0, 0.0), fit / unit);
        }
        u.transform((0.0, 0.0), d.rot, (d.offset.x, d.offset.y));
        let gen = d.next_gen + 1;
        let mut new = Drawing {
            id,
            name,
            path: Some(path),
            level: d.level,
            u,
            unit: fit,
            offset: d.offset,
            rot: d.rot,
            layers: d.layers.clone(),
            visible: d.visible,
            halftone: d.halftone,
            on_sheets: d.on_sheets,
            print_grey: d.print_grey,
            idx: d.idx.clone(),
            cur_layer: d.cur_layer.clone(),
            dirty: false,
            gen,
            saved_gen: gen,
            next_gen: gen,
            parked: d.parked.clone(),
        };
        for l in &mut new.layers {
            if let Some(f) = new.u.layers.iter().find(|f| f.name == l.name) {
                l.file_color = f.color;
            }
        }
        new.sync_layers();
        let said = super::summary(&new.name, &new.u, new.layers.len(), fit);
        let old = std::mem::replace(&mut self.list[k], new);
        let hash = self.source_hash(id, None);
        self.steps.push(Step::version(old, hash));
        self.version_changed(k);
        Some(format!("{} {said}", crate::tr("dwg_edit.swap_done", &[])))
    }

    /// Pick and recognition of drawing `k` index its old content.
    pub(super) fn version_changed(&mut self, k: usize) {
        if self.pick.as_ref().is_some_and(|p| p.0 == k) {
            self.pick = None;
        }
        if self.recog.as_ref().is_some_and(|r| r.drawing == k) {
            self.recog = None;
        }
        self.edit.align.run = None;
        self.touch();
    }
}

#[cfg(test)]
mod tests {
    use super::super::Origin;
    use super::*;
    use crate::editor::Editor;
    use ddc_geom::v2;
    use ddc_io::drawing_model::{ULayer, ULine};

    /// An L of two lines, `w` by `h` drawing units from (x, y), read at `unit`, on two layers.
    fn plan(x: f64, y: f64, w: f64, h: f64, unit: f64, second: &str) -> Underlay {
        let mut u = Underlay::default();
        for n in ["Walls", second] {
            u.layers.push(ULayer {
                name: n.into(),
                color: None,
                off: false,
                frozen: false,
                linetype: String::new(),
                weight_mm: 0.0,
            });
        }
        let p = |a: f64, b: f64| ((x + a) * unit, (y + b) * unit);
        for (l, a, b) in [("Walls", p(0.0, 0.0), p(w, 0.0)), (second, p(w, 0.0), p(w, h))] {
            u.lines.push(ULine { layer: l.into(), a, b, dashed: false, pen: 0 });
        }
        u
    }

    fn placed() -> (Editor, Drawings) {
        let ed = Editor::new_in_memory().unwrap();
        let mut ds = Drawings::default();
        let u = plan(0.0, 0.0, 10_000.0, 5_000.0, 0.001, "Doors");
        ds.add_underlay(u, 0.001, "a.dxf", Some("a.dxf".into()), ed.level, Origin::AsIs, v2(3.0, 4.0));
        (ed, ds)
    }

    fn end(ds: &Drawings) -> (f64, f64) {
        ds.list[0].u.lines[0].b
    }

    fn at(got: (f64, f64), x: f64, y: f64) {
        assert!((got.0 - x).abs() < 1e-9 && (got.1 - y).abs() < 1e-9, "{got:?} for ({x}, {y})");
    }

    #[test]
    fn a_newer_version_takes_the_place_scale_and_layer_settings_and_undo_returns() {
        let (mut ed, mut ds) = placed();
        ds.list[0].layers[0].visible = false;
        ds.list[0].halftone = true;
        // twice as large about (3, 4), then a quarter turn about it
        ds.place_whole(0, v2(3.0, 4.0), 2.0, std::f64::consts::FRAC_PI_2, v2(3.0, 4.0));
        at(end(&ds), 3.0, 24.0);
        let (id, before) = (ds.list[0].id, ds.list[0].u.clone());
        // the new version is 1 m longer and has windows in place of doors
        let said = ds.swap_version(id, plan(0.0, 0.0, 11_000.0, 5_000.0, 0.001, "Windows"), 0.001, "b.dxf".into());
        assert!(said.is_some());
        let d = &ds.list[0];
        at(end(&ds), 3.0, 26.0);
        assert_eq!((d.name.as_str(), d.id, d.halftone, d.dirty), ("b.dxf", id, true, false));
        let shown: Vec<_> = d.layers.iter().map(|l| (l.name.as_str(), l.visible)).collect();
        assert_eq!(shown, [("Walls", false), ("Windows", true)]);
        ds.sync_undo(&mut ed);
        ed.undo();
        ds.sync_undo(&mut ed);
        assert_eq!((&ds.list[0].u, ds.list[0].name.as_str()), (&before, "a.dxf"));
        ed.redo();
        ds.sync_undo(&mut ed);
        at(end(&ds), 3.0, 26.0);
    }

    #[test]
    fn a_newer_version_in_other_units_keeps_its_size() {
        let (_, mut ds) = placed();
        let id = ds.list[0].id;
        // the same plan in metres, its file says so
        ds.swap_version(id, plan(0.0, 0.0, 10.0, 5.0, 1.0, "Doors"), 1.0, "b.dxf".into()).unwrap();
        at(end(&ds), 13.0, 4.0);
        assert_eq!(ds.list[0].unit, 1.0);
        // read in the wrong unit: the one chosen before stays
        ds.swap_version(id, plan(0.0, 0.0, 12.0, 5.0, 0.0254, "Doors"), 0.0254, "c.dxf".into()).unwrap();
        at(end(&ds), 15.0, 4.0);
    }

    #[test]
    fn an_empty_version_leaves_the_old_one() {
        let (_, mut ds) = placed();
        let (id, before) = (ds.list[0].id, ds.list[0].u.clone());
        assert!(ds.swap_version(id, Underlay::default(), 0.001, "b.dxf".into()).is_some());
        assert_eq!((&ds.list[0].u, ds.list[0].name.as_str()), (&before, "a.dxf"));
        assert!(ds.swap_version(id + 9, Underlay::default(), 0.001, "b.dxf".into()).is_none());
    }
}
