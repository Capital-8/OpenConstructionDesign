// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A film that flies through the saved 3D views in their order, lit by the 3D view's render
//! settings. It shows the whole model: section boxes and hidden elements of the views do not apply.

use std::f64::consts::{PI, TAU};
use std::path::{Path, PathBuf};

use ddc_model::{View3dCamera, ViewKey, ViewRender};
use ddc_render::glam::Vec3;
use ddc_render::reveal::Timeline;
use ddc_render::OrbitCamera;
use ddc_ui::notify::Level;

use crate::editor::Editor;
use crate::jobs::{Progress, CANCELLED};
use crate::shell::EditorApp;

const FPS: u32 = 30;
/// Frames of the flight from one view to the next: four seconds.
const LEG: u32 = 4 * FPS;
const SIZE: (u32, u32) = (1920, 1080);
const SAMPLES: u32 = 4;

/// The cameras of every frame: each leg eases in and out, the turn goes the short way.
pub(crate) fn path(views: &[View3dCamera], leg: u32) -> Vec<View3dCamera> {
    let mut out = vec![];
    for w in views.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        let turn = (b.yaw - a.yaw + PI).rem_euclid(TAU) - PI;
        for k in 0..leg {
            let t = f64::from(k) / f64::from(leg);
            let s = t * t * (3.0 - 2.0 * t);
            let mix = |x: f64, y: f64| x + (y - x) * s;
            out.push(View3dCamera {
                target: std::array::from_fn(|i| mix(a.target[i], b.target[i])),
                yaw: a.yaw + turn * s,
                pitch: mix(a.pitch, b.pitch),
                distance: mix(a.distance, b.distance),
                fov_y: mix(a.fov_y, b.fov_y),
                ortho: a.ortho,
            });
        }
    }
    out.extend(views.last().cloned());
    out
}

/// `c` over `base`, which holds the clipping distances of the scene; heights are from `elevation`.
fn camera(base: &OrbitCamera, c: &View3dCamera, elevation: f64) -> OrbitCamera {
    let mut cam = base.clone();
    cam.target = Vec3::new(c.target[0] as f32, c.target[1] as f32, (c.target[2] - elevation) as f32);
    cam.yaw = c.yaw as f32;
    cam.pitch = c.pitch as f32;
    cam.distance = (c.distance as f32).max(1e-3);
    cam.fov_y = c.fov_y as f32;
    cam.ortho = c.ortho;
    cam
}

/// One realistic picture of the still `scene` for every camera.
fn frames(
    scene: &ddc_render::Scene,
    cams: &[OrbitCamera],
    look: &ViewRender,
    north_deg: f64,
    size: (u32, u32),
    samples: u32,
    mut out: impl FnMut(usize, ddc_render::reveal_export::Rgba8Image) -> Result<(), String>,
) -> Result<(), String> {
    let aspect = size.0 as f32 / size.1.max(1) as f32;
    // a timeline with no tracks draws the finished scene
    let tl = Timeline::new(FPS, vec![]);
    let at = std::cell::Cell::new(0usize);
    let cam_of = |_: u32| cams[at.get()].clone();
    let lit = |u: ddc_render::renderer::FrameUniforms, cam: &OrbitCamera| {
        let dof = look.dof.map(|(f, n)| (f as f32, n as f32));
        let u = crate::render_look::apply(u.with_style(ddc_render::VisualStyle::Realistic), look, None);
        let u = if look.sun != ddc_model::SunSetting::Sky { crate::render_look::turn_sun(u, north_deg) } else { u };
        u.with_lens(cam, aspect, look.vertical_correction, dof)
    };
    let mut r = ddc_render::reveal_export::render_timeline(scene, &tl, &cam_of, size)?;
    r.set_look(&lit);
    r.set_samples(samples);
    for i in 0..cams.len() {
        at.set(i);
        out(i, r.render_frame(0)?)?;
    }
    Ok(())
}

/// Writes the film to `out` (a video file) and returns the number of frames. On the worker: `ed`
/// is its own copy of the project.
fn write(ed: &mut Editor, out: &Path, c: &Progress) -> Result<usize, String> {
    let stages = crate::view3d::picture::PAINT_STAGES;
    c.phase(stages[0], 0.0, 0.05);
    let views: Vec<View3dCamera> = ed.model.view3ds().map_err(|e| e.to_string())?.into_iter().map(|v| v.1.camera).collect();
    let look = ed.model.view_gfx(ViewKey::ThreeD).map(|s| s.effective.render).unwrap_or_default();
    let (north, elevation) = (ed.model.true_north_deg(), ed.elevation);
    let (scene, keys) = crate::reveal::keyed_scene(ed, &[]);
    // the scene is counted from the level, a ground at a fixed height too
    let look = crate::render_look::over_level(&look, elevation);
    crate::video_badge::fill_auto(&ed.model, keys.len());
    let badge = crate::video_badge::lines();
    let mut base = OrbitCamera::default();
    if let Some(b) = scene.bounds {
        base.fit(&b, SIZE.0 as f32 / SIZE.1 as f32);
    }
    let cams: Vec<OrbitCamera> = path(&views, LEG).iter().map(|v| camera(&base, v, elevation)).collect();
    let stem = out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let dir: PathBuf = out.with_file_name(format!("{stem}.frames"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let n = cams.len();
    let done = frames(&scene, &cams, &look, north, SIZE, SAMPLES, |i, mut img| {
        if c.is_cancelled() {
            return Err(CANCELLED.to_string());
        }
        c.phase(stages[1], 0.05 + 0.85 * i as f32 / n as f32, 0.05 + 0.85 * (i + 1) as f32 / n as f32);
        if let Some(l) = &badge {
            crate::video_badge::stamp(&mut img.px, img.w, img.h, l);
        }
        let png = crate::ai::session::encode_png(&img.px, img.w, img.h)?;
        std::fs::write(dir.join(format!("frame_{i:04}.png")), png).map_err(|e| e.to_string())
    });
    if let Err(e) = done {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e);
    }
    c.phase(stages[2], 0.9, 1.0);
    crate::reveal::encode(&dir, FPS, out)?;
    Ok(n)
}

/// Asks where to, then films the saved 3D views.
pub fn ask(a: &mut EditorApp) {
    if a.ed.model.view3ds().map_or(0, |v| v.len()) < 2 {
        let text = crate::tr("render_pro.film_few", &[]);
        a.sh.toasts.push(Level::Warning, text, None);
        return;
    }
    let stem = a.ed.project.path().and_then(|p| p.file_stem()).map_or_else(|| "3D".to_string(), |s| s.to_string_lossy().into_owned());
    crate::file_pick::Dlg::new()
        .add_filter("MP4", &["mp4"])
        .set_file_name(format!("{stem}.mp4"))
        .save_file_then(a, |a, path| {
            if let Some(p) = path {
                start(a, p);
            }
        });
}

fn start(a: &mut EditorApp, mut to: PathBuf) {
    if !crate::reveal::is_video(&to) {
        // appended: replacing "house.v2" could overwrite a file the dialog never asked about
        let mut name = to.into_os_string();
        name.push(".mp4");
        to = name.into();
    }
    let file = to.file_name().map(|n| n.to_string_lossy().into_owned());
    let shown = to.display().to_string();
    crate::export_job::start_copy(
        a,
        "job.title.export",
        crate::view3d::picture::PAINT_STAGES,
        file,
        move |ed, c| write(ed, &to, c),
        move |a, done: Result<usize, String>| {
            let (level, text) = match done {
                Ok(_) => (Level::Success, a.sh.cat.tf("render_pro.export_done", &[("path", &shown)])),
                Err(e) => (Level::Error, a.sh.cat.tf("render_pro.export_failed", &[("why", &e)])),
            };
            a.sh.toasts.push(level, text, None);
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flight_starts_and_ends_on_the_views_and_turns_the_short_way() {
        let a = View3dCamera { yaw: 3.0, distance: 10.0, ..Default::default() };
        let b = View3dCamera { yaw: -3.0, distance: 30.0, ..Default::default() };
        let p = path(&[a.clone(), b.clone()], 4);
        assert_eq!(p.len(), 5);
        assert_eq!((p[0].distance, p[4].clone()), (10.0, b));
        assert_eq!(p[2].distance, 20.0);
        // through pi, not back through zero
        assert!(p.iter().take(4).all(|c| c.yaw.abs() >= 3.0), "{p:?}");
    }

    /// Pictures of the moods and of the flight, for the eye: kept with the re-pinned files
    /// (`DDC_GOLDEN_UPDATE`) as `render/tests/golden/w14_*.png`.
    #[test]
    fn the_ready_looks_and_a_flight_make_pictures() {
        let mut ed = Editor::new_in_memory().unwrap();
        crate::shot_scenes::build(&mut ed, "all3d").unwrap();
        ed.reload().unwrap();
        let Some(_) = ddc_render::test_env::gpu_or_skip(crate::ai::render_off::gpu()) else { return };
        let scene = crate::reveal::keyed_scene(&mut ed, &[]).0;
        let size = (640u32, 360u32);
        let mut base = OrbitCamera::default();
        base.fit(&scene.bounds.unwrap(), 16.0 / 9.0);
        let keep = std::env::var_os("DDC_GOLDEN_UPDATE").is_some();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../render/tests/golden");
        let mut shot = |name: &str, cam: OrbitCamera, look: &ViewRender| -> Vec<u8> {
            let mut px = vec![];
            frames(&scene, &[cam], look, 0.0, size, 4, |_, img| {
                if keep {
                    let png = crate::ai::session::encode_png(&img.px, img.w, img.h)?;
                    std::fs::write(dir.join(format!("w14_{name}.png")), png).map_err(|e| e.to_string())?;
                }
                px = img.px;
                Ok(())
            })
            .unwrap();
            px
        };
        let looks: Vec<Vec<u8>> = ["morning", "midday", "evening", "mono"]
            .into_iter()
            .enumerate()
            .map(|(i, n)| shot(n, base.clone(), &crate::picture_win::mood(i, &ViewRender::default(), (48.0, 11.0)).0))
            .collect();
        assert_ne!(looks[0], looks[2], "morning and evening light differ");
        let from = View3dCamera {
            target: [f64::from(base.target.x), f64::from(base.target.y), f64::from(base.target.z)],
            yaw: f64::from(base.yaw),
            pitch: f64::from(base.pitch),
            distance: f64::from(base.distance),
            fov_y: f64::from(base.fov_y),
            ortho: false,
        };
        let to = View3dCamera { yaw: from.yaw + 1.5, distance: from.distance * 0.7, ..from.clone() };
        let day = crate::picture_win::mood(1, &ViewRender::default(), (48.0, 11.0)).0;
        let flight: Vec<Vec<u8>> = path(&[from, to], 2)
            .iter()
            .enumerate()
            .map(|(i, v)| shot(&format!("film_{i}"), camera(&base, v, 0.0), &day))
            .collect();
        assert_ne!(flight[0], flight[2], "the camera moves");
    }
}
