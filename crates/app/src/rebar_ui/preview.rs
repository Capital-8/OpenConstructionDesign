// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The form's live preview: the bars the Add button would make, counted, weighed and drawn in two
//! views of the first host, before anything is stored.

use std::sync::Arc;

use ddc_geom::V3;
use ddc_model::{Model, RebarOutline, RebarPreview, RebarSetSpec};
use ddc_ui::theme::Theme;

use super::t;
use crate::units::fmt_num;

const HEIGHT: f32 = 150.0;
/// Share of the width of the left view.
const LEFT: f32 = 0.36;
/// How far the two scales of a view may differ: a long beam stays readable.
const STRETCH: f32 = 4.0;

type Asked = (u64, Vec<(String, i64)>, Vec<RebarSetSpec>, Vec<(String, f64)>);

/// The last preview, kept until the model or a value of the form changes.
#[derive(Default)]
pub(super) struct Cache(Option<(Asked, Option<Arc<RebarPreview>>)>);

impl Cache {
    pub(super) fn get(
        &mut self,
        model: &Model,
        revision: u64,
        hosts: &[(String, i64)],
        add: Vec<RebarSetSpec>,
        covers: Vec<(String, f64)>,
    ) -> Option<Arc<RebarPreview>> {
        let asked = (revision, hosts.to_vec(), add, covers);
        if let Some((a, p)) = &self.0 {
            if *a == asked {
                return p.clone();
            }
        }
        // a value the model refuses has no picture; the Add button says why when pressed
        let p = model
            .rebar_preview(&asked.1, &asked.2, &asked.3)
            .ok()
            .map(Arc::new);
        crate::rebar_scene::set_preview(p.as_deref());
        self.0 = Some((asked, p.clone()));
        p
    }

    /// The form has nothing to show: the last bars leave the 3D view.
    pub(super) fn clear(&mut self) {
        if self.0.take().is_some() {
            crate::rebar_scene::set_preview(None);
        }
    }
}

/// Why these sets would make no bar at all, in words.
pub(super) fn refusal(p: &RebarPreview) -> Option<String> {
    let code = p.issues.first().filter(|_| p.bars.is_empty())?;
    Some(t(&format!("rebar.issue.{code}")))
}

/// One view: lines and dots (with the bar diameter) on two axes of the host, metres.
#[derive(Default)]
struct Flat {
    outline: Vec<Vec<[f64; 2]>>,
    lines: Vec<[[f64; 2]; 2]>,
    dots: Vec<([f64; 2], f64)>,
}

/// The preview seen along the host axis that is neither `i` nor `j` (0 x, 1 y, 2 z).
fn flat(p: &RebarPreview, i: usize, j: usize) -> Flat {
    let mut out = Flat::default();
    let Some(s) = &p.shell else { return out };
    let local = |q: V3| {
        let d = q - s.origin;
        [d.dot(s.axes[0]), d.dot(s.axes[1]), d.dot(s.axes[2])]
    };
    let rect = |a: (f64, f64), b: (f64, f64)| {
        vec![[a.0, b.0], [a.1, b.0], [a.1, b.1], [a.0, b.1], [a.0, b.0]]
    };
    match &s.outline {
        RebarOutline::Rect { len, y, z } => {
            let span = [(0.0, *len), *y, *z];
            out.outline.push(rect(span[i], span[j]));
        }
        RebarOutline::Round { len, center, r } => {
            if i == 0 {
                let across = if j == 1 { center.0 } else { center.1 };
                out.outline.push(rect((0.0, *len), (across - r, across + r)));
            } else {
                out.outline.push(
                    (0..=32)
                        .map(|k| {
                            let a = std::f64::consts::TAU * f64::from(k) / 32.0;
                            [center.0 + r * a.cos(), center.1 + r * a.sin()]
                        })
                        .collect(),
                );
            }
        }
        RebarOutline::Plate { rings, t } => {
            if j == 1 {
                for ring in rings {
                    let mut v: Vec<[f64; 2]> = ring.iter().map(|q| [q.x, q.y]).collect();
                    v.extend(v.first().copied());
                    out.outline.push(v);
                }
            } else {
                let xs = rings.iter().flatten().map(|q| q.x);
                let lo = xs.clone().fold(f64::MAX, f64::min);
                let hi = xs.fold(f64::MIN, f64::max);
                out.outline.push(rect((lo, hi), (0.0, *t)));
            }
        }
    }
    for b in &p.bars {
        let pts: Vec<[f64; 3]> = b.bar.points(b.d).into_iter().map(local).collect();
        for w in pts.windows(2) {
            let (a, c) = ([w[0][i], w[0][j]], [w[1][i], w[1][j]]);
            let seen = (c[0] - a[0]).hypot(c[1] - a[1]);
            let real: f64 = (0..3).map(|k| (w[1][k] - w[0][k]).powi(2)).sum::<f64>().sqrt();
            if seen < 1e-4 && real > 1e-9 {
                out.dots.push((a, b.d));
            } else if seen >= 1e-9 {
                out.lines.push([a, c]);
            }
        }
    }
    out
}

fn draw(painter: &egui::Painter, area: egui::Rect, v: &Flat, same_scale: bool, ink: [egui::Color32; 2]) {
    let mut lo = [f64::MAX; 2];
    let mut hi = [f64::MIN; 2];
    for p in v.outline.iter().flatten() {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    if hi[0] <= lo[0] || hi[1] <= lo[1] {
        return;
    }
    let mut sx = area.width() / (hi[0] - lo[0]) as f32;
    let mut sy = area.height() / (hi[1] - lo[1]) as f32;
    let least = sx.min(sy);
    let most = if same_scale { 1.0 } else { STRETCH };
    (sx, sy) = (sx.min(least * most), sy.min(least * most));
    let mid = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    let at = |p: [f64; 2]| {
        area.center() + egui::vec2((p[0] - mid[0]) as f32 * sx, -((p[1] - mid[1]) as f32) * sy)
    };
    let thin = egui::Stroke::new(1.0, ink[0]);
    for ring in &v.outline {
        for w in ring.windows(2) {
            painter.line_segment([at(w[0]), at(w[1])], thin);
        }
    }
    let bar = egui::Stroke::new(1.5, ink[1]);
    for l in &v.lines {
        painter.line_segment([at(l[0]), at(l[1])], bar);
    }
    for (c, d) in &v.dots {
        let r = (*d as f32 / 2.0 * sx.min(sy)).max(2.0);
        painter.circle_filled(at(*c), r, ink[1]);
    }
}

/// Totals, what is wrong, and the two views.
pub(super) fn show(ui: &mut egui::Ui, th: &Theme, p: &RebarPreview) {
    if !p.bars.is_empty() {
        let kg: f64 = p.bars.iter().map(|b| b.weight()).sum();
        ui.label(crate::tr(
            "rebar.schedule.total",
            &[("n", &p.bars.len().to_string()), ("kg", &fmt_num(kg, 1))],
        ));
    }
    for code in &p.issues {
        crate::ui_kit::warn_note(ui, t(&format!("rebar.issue.{code}")));
    }
    let Some(shell) = &p.shell else { return };
    let size = egui::vec2(ui.available_width(), HEIGHT);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let ink = [th.sem().text_secondary, th.sem().text_primary];
    let split = rect.left() + rect.width() * LEFT;
    let left = egui::Rect::from_min_max(rect.min, egui::pos2(split, rect.bottom())).shrink(ddc_ui::theme::space::SM);
    let right = egui::Rect::from_min_max(egui::pos2(split, rect.top()), rect.max).shrink(ddc_ui::theme::space::SM);
    let painter = ui.painter_at(rect);
    match shell.outline {
        // mesh: the plan and the section through the thickness
        RebarOutline::Plate { .. } => {
            draw(&painter, left, &flat(p, 0, 1), true, ink);
            draw(&painter, right, &flat(p, 0, 2), false, ink);
        }
        // member: the cross section and the side
        _ => {
            draw(&painter, left, &flat(p, 1, 2), true, ink);
            draw(&painter, right, &flat(p, 0, 2), false, ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddc_geom::rebar::{Bar, Hook, ShapeCode};
    use ddc_geom::v3;
    use ddc_model::{RebarBar, RebarShell};

    #[test]
    fn a_bar_along_the_view_is_a_dot_and_across_it_a_line() {
        let bar = RebarBar {
            set: -1,
            host_kind: "beam",
            host: 1,
            level: 1,
            mark: String::new(),
            rtype: 1,
            shape: ShapeCode::Straight,
            hooks: (Hook::None, Hook::None),
            dims: vec![2.0],
            d: 0.012,
            grade: String::new(),
            length: 2.0,
            unit_mass: 0.888,
            ligature: false,
            bar: Bar::straight(v3(0.0, 0.1, 0.1), v3(2.0, 0.1, 0.1), 0.012),
        };
        let p = RebarPreview {
            bars: vec![bar],
            issues: vec![],
            shell: Some(RebarShell {
                origin: v3(0.0, 0.0, 0.0),
                axes: [v3(1.0, 0.0, 0.0), v3(0.0, 1.0, 0.0), v3(0.0, 0.0, 1.0)],
                outline: RebarOutline::Rect {
                    len: 2.0,
                    y: (0.0, 0.3),
                    z: (0.0, 0.5),
                },
            }),
        };
        let section = flat(&p, 1, 2);
        assert_eq!((section.dots.len(), section.lines.len()), (1, 0));
        let side = flat(&p, 0, 2);
        assert_eq!((side.dots.len(), side.lines.len()), (0, 1));
        assert_eq!(refusal(&p), None);
    }
}
