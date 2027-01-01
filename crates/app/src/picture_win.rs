// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The "Picture" window of the 3D view: a mood sets light and style at once (the view shows the
//! result), a size for screen or paper, then the file is painted in the background. The last
//! pictures of this run lie side by side.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ddc_model::{Ground, Model, RenderPreset, SunSetting, ViewKey, ViewRender};
use ddc_render::VisualStyle;

use crate::editor::OpFn;
use crate::fault::Said as _;
use crate::shell::EditorApp;
use crate::ui_kit as kit;

const MOODS: [&str; 5] = ["morning", "midday", "evening", "mono", "drawing"];
/// The day taken when the view has none.
const DATE: &str = "2026-09-21";
/// Paper: name, width and height in millimetres, dots per inch.
const PAPERS: [(&str, u32, u32, u32); 5] = [("A4", 297, 210, 300), ("A3", 420, 297, 150), ("A3", 420, 297, 300), ("A2", 594, 420, 150), ("A1", 841, 594, 150)];
const THUMB_W: u32 = 240;
const KEPT: usize = 4;

#[derive(Default)]
struct State {
    open: bool,
    recent: Vec<Recent>,
}

struct Recent {
    name: String,
    thumb: Thumb,
    shown: Option<egui::TextureHandle>,
}

/// A small copy of a written picture, made on the worker.
pub(crate) struct Thumb {
    /// Size of the picture itself.
    full: (u32, u32),
    size: (u32, u32),
    rgba: Vec<u8>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn tr(k: &str) -> String {
    crate::tr(&format!("picture_win.{k}"), &[])
}

/// Light and style of mood `i` (an index of [`MOODS`]); `place` is the project's latitude and
/// longitude. Everything else of `now` stays.
pub(crate) fn mood(i: usize, now: &ViewRender, place: (f64, f64)) -> (ViewRender, VisualStyle) {
    if MOODS.get(i) == Some(&"drawing") {
        return (ViewRender { preset: RenderPreset::Presentation, ..now.clone() }, VisualStyle::HiddenLine);
    }
    let (ev, saturation) = match i {
        2 => (0.3, 1.0),
        3 => (0.6, 0.0),
        _ => (0.0, 1.0),
    };
    let date = match &now.sun {
        SunSetting::Place { date, .. } => date.clone(),
        _ => DATE.into(),
    };
    let (lat, lon) = place;
    let hour = hour_of(i, lat, lon, &date);
    let r = ViewRender {
        sun: SunSetting::Place { lat, lon, date, hour, tz: SunSetting::zone_of(lon), dst: false },
        ev,
        saturation,
        auto_exposure: true,
        ground: Ground::Auto,
        export_clear: false,
        preset: RenderPreset::Presentation,
        ..now.clone()
    };
    (r, VisualStyle::Realistic)
}

/// Height of the sun the morning and evening moods look for, degrees.
const LOW_SUN: f32 = 8.0;

/// The clock hour of mood `i` by the sun of that day: the first and the last quarter hour with the
/// sun at [`LOW_SUN`] or higher, else round the highest sun.
fn hour_of(i: usize, lat: f64, lon: f64, date: &str) -> f64 {
    let tz = SunSetting::zone_of(lon);
    let up: Vec<(f64, f32)> = (0..96)
        .map(|q| f64::from(q) * 0.25)
        .map(|h| (h, crate::render_look::place_sun(lat, lon, date, h, tz, false).z))
        .collect();
    let noon = up.iter().copied().fold((12.0, f32::MIN), |best, x| if x.1 > best.1 { x } else { best }).0;
    let low = LOW_SUN.to_radians().sin();
    let lit = |x: &&(f64, f32)| x.1 >= low;
    match i {
        0 => up.iter().find(lit).map_or(noon, |x| x.0),
        2 => up.iter().rev().find(lit).map_or(noon, |x| x.0),
        // from the side, so the faces differ
        3 => noon - 1.5,
        _ => noon,
    }
}

fn print_px(w_mm: u32, h_mm: u32, dpi: u32) -> (u32, u32) {
    let px = |mm: u32| (f64::from(mm) / 25.4 * f64::from(dpi)).round() as u32;
    (px(w_mm), px(h_mm))
}

/// The sizes offered: screen first, then the papers; each with its pixels and dpi.
fn sizes() -> Vec<(String, (u32, u32), u32)> {
    let mut out = vec![("1920×1080".to_string(), (1920, 1080), 96)];
    out.extend(PAPERS.iter().map(|(n, w, h, dpi)| (format!("{n} ({w}×{h}), {dpi} dpi"), print_px(*w, *h, *dpi), *dpi)));
    out
}

/// The text of a field being typed into; dropped once the stored value is another.
pub(crate) fn typed(ui: &egui::Ui, id: egui::Id, stored: &str) -> String {
    ui.data(|m| m.get_temp::<(String, String)>(id)).filter(|t| t.0 == stored).map_or_else(|| stored.to_string(), |t| t.1)
}

/// A copy of the PNG at `path` no wider than [`THUMB_W`], read row by row.
pub(crate) fn thumb(path: &Path) -> Option<Thumb> {
    let mut dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).ok()?));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().ok()?;
    let (w, h) = (reader.info().width, reader.info().height);
    let n = reader.output_color_type().0.samples();
    let step = w.div_ceil(THUMB_W).max(1);
    let size = (w.div_ceil(step), h.div_ceil(step));
    let mut rgba = Vec::with_capacity((size.0 * size.1 * 4) as usize);
    let mut y = 0;
    while let Some(row) = reader.next_row().ok()? {
        if y % step == 0 {
            for x in (0..w).step_by(step as usize) {
                let p = &row.data()[x as usize * n..][..n];
                match n {
                    1 => rgba.extend([p[0], p[0], p[0], 255]),
                    2 => rgba.extend([p[0], p[0], p[0], p[1]]),
                    3 => rgba.extend([p[0], p[1], p[2], 255]),
                    _ => rgba.extend_from_slice(&p[..4]),
                }
            }
        }
        y += 1;
    }
    (rgba.len() == (size.0 * size.1 * 4) as usize).then_some(Thumb { full: (w, h), size, rgba })
}

/// Puts a written picture first among the last ones.
pub(crate) fn remember(path: &Path, thumb: Option<Thumb>) {
    let Some(thumb) = thumb else { return };
    let name = path.file_name().map(PathBuf::from).unwrap_or_default().display().to_string();
    STATE.with(|s| {
        let recent = &mut s.borrow_mut().recent;
        recent.insert(0, Recent { name, thumb, shown: None });
        recent.truncate(KEPT);
    });
}

pub fn open(_: &mut EditorApp) {
    STATE.with(|s| s.borrow_mut().open = true);
}

/// Once per frame.
pub fn frame(app: &mut EditorApp, ctx: &egui::Context) {
    if !STATE.with(|s| s.borrow().open) {
        return;
    }
    let now = app.ed.model.view_gfx(ViewKey::ThreeD).map(|s| s.effective.render).unwrap_or_default();
    let place = app.ed.model.site().map_or((48.0, 11.0), |s| (s.latitude, s.longitude));
    let (mut open, mut next, mut make) = (true, None, false);
    kit::Dialog::new("picture_win", tr("title"), kit::DialogSize::Form).open(&mut open).show(ctx, |ui| {
        let th = ddc_ui::theme::of(ui.ctx());
        ui.horizontal_wrapped(|ui| {
            for (i, key) in MOODS.iter().enumerate() {
                if ddc_ui::widgets::Button::secondary(&tr(key)).small().show(ui, &th).clicked() {
                    next = Some(mood(i, &now, place));
                }
            }
        });
        kit::props(ui, "picture_win", |ui| {
            let mut list = sizes();
            if !list.iter().any(|s| (s.1, s.2) == (now.export_px, now.dpi)) {
                let (w, h) = now.export_px;
                list.insert(0, (format!("{w}×{h}, {} dpi", now.dpi), now.export_px, now.dpi));
            }
            let labels: Vec<&str> = list.iter().map(|s| s.0.as_str()).collect();
            let was = list.iter().position(|s| (s.1, s.2) == (now.export_px, now.dpi)).unwrap_or(0);
            let mut i = was;
            kit::kv_dropdown(ui, &tr("size"), "picture_win.size", &mut i, &labels);
            if i != was {
                next = Some((ViewRender { export_px: list[i].1, dpi: list[i].2, ..now.clone() }, app.view.nav.style));
            }
            if let SunSetting::Place { date, .. } = &now.sun {
                // the typed text lives until it is applied; a wrong date is not taken
                let id = egui::Id::new("picture_win.date");
                let mut buf = typed(ui, id, date);
                match kit::kv_edit(ui, &tr("date"), &mut buf, "", &crate::tr("render_pro.date_tip", &[])) {
                    Some(d) => {
                        ui.data_mut(|m| m.remove_temp::<(String, String)>(id));
                        if crate::render_look::day_of_year(&d).is_some() && d != *date {
                            let mut r = now.clone();
                            if let SunSetting::Place { date, .. } = &mut r.sun {
                                *date = d;
                            }
                            next = Some((r, app.view.nav.style));
                        }
                    }
                    None => ui.data_mut(|m| m.insert_temp(id, (date.clone(), buf))),
                }
            }
        });
        make = ddc_ui::widgets::Button::primary(&tr("make")).show(ui, &th).clicked();
        ui.separator();
        ui.label(tr("recent"));
        STATE.with(|s| {
            let recent = &mut s.borrow_mut().recent;
            if recent.is_empty() {
                ui.label(egui::RichText::new(tr("none")).weak());
            }
            ui.horizontal_wrapped(|ui| {
                for r in recent {
                    let t = &r.thumb;
                    let tex = r.shown.get_or_insert_with(|| {
                        let img = egui::ColorImage::from_rgba_unmultiplied([t.size.0 as usize, t.size.1 as usize], &t.rgba);
                        ui.ctx().load_texture(&r.name, img, egui::TextureOptions::LINEAR)
                    });
                    ui.vertical(|ui| {
                        ui.set_max_width(THUMB_W as f32);
                        ui.image((tex.id(), egui::vec2(t.size.0 as f32, t.size.1 as f32)));
                        ui.add(egui::Label::new(format!("{} {}×{}", r.name, t.full.0, t.full.1)).truncate());
                    });
                }
            });
        });
    });
    if let Some((r, style)) = next {
        // the view shows the mood at once, under its own sun and not the one of a sun study
        (app.view.nav.style, app.view.sun) = (style, None);
        if r != now {
            if let Err(e) = app.ed.run_op(OpFn(Arc::new(move |m: &mut Model| m.set_view_render(ViewKey::ThreeD, r.clone())))) {
                app.ed.status = Some(crate::tr("view_props.refused", &[("why", &e.in_words())]));
            }
        }
    }
    if make {
        crate::view3d::picture::ask(app);
    }
    STATE.with(|s| s.borrow_mut().open = open);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mood_sets_the_sun_of_the_project_place_and_the_style() {
        let now = ViewRender::default();
        let (r, style) = mood(2, &now, (-33.9, 151.2));
        assert!(matches!(r.sun, SunSetting::Place { lat, hour, .. } if lat == -33.9 && hour > 12.0), "{:?}", r.sun);
        assert_eq!(style, VisualStyle::Realistic);
        assert_eq!(mood(3, &now, (48.0, 11.0)).0.saturation, 0.0);
        let (r, style) = mood(4, &now, (48.0, 11.0));
        assert_eq!((r.sun, style), (now.sun.clone(), VisualStyle::HiddenLine));
    }

    #[test]
    fn every_mood_has_the_sun_up_in_winter_and_at_the_edge_of_a_zone() {
        for (lat, lon, day) in [(48.0, 11.0, "2026-12-21"), (48.0, 7.47, "2026-09-21"), (48.0, 7.47, "2026-12-21")] {
            let sun = SunSetting::Place { lat: 0.0, lon: 0.0, date: day.into(), hour: 12.0, tz: 0.0, dst: false };
            let now = ViewRender { sun, ..ViewRender::default() };
            for i in 0..4 {
                let SunSetting::Place { lat, lon, date, hour, tz, dst } = mood(i, &now, (lat, lon)).0.sun else { panic!("no place sun") };
                assert_eq!(date, day);
                let z = crate::render_look::place_sun(lat, lon, &date, hour, tz, dst).z;
                assert!(z > 0.05, "mood {i} at {lat} {lon} on {day}: {hour} h, height {z}");
            }
        }
    }

    #[test]
    fn a_typed_text_is_dropped_when_the_stored_value_changes() {
        egui::__run_test_ui(|ui| {
            let id = egui::Id::new("t.typed");
            ui.data_mut(|m| m.insert_temp(id, ("a".to_string(), "ab".to_string())));
            assert_eq!(typed(ui, id, "a"), "ab");
            assert_eq!(typed(ui, id, "c"), "c");
        });
    }

    #[test]
    fn a_paper_size_is_its_millimetres_at_the_dpi() {
        assert_eq!(print_px(297, 210, 300), (3508, 2480));
        assert_eq!(print_px(420, 297, 150), (2480, 1754));
    }

    #[test]
    fn the_last_pictures_keep_a_small_copy_each() {
        let path = std::env::temp_dir().join(format!("ddc_picture_win_{}.png", std::process::id()));
        let png = crate::ai::session::encode_png(&vec![200u8; 1000 * 500 * 4], 1000, 500).unwrap();
        std::fs::write(&path, png).unwrap();
        let t = thumb(&path).unwrap();
        assert_eq!((t.full, t.size), ((1000, 500), (200, 100)));
        for _ in 0..KEPT + 2 {
            remember(&path, thumb(&path));
        }
        assert_eq!(STATE.with(|s| s.borrow().recent.len()), KEPT);
        let _ = std::fs::remove_file(&path);
    }
}
