// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! "Save picture" of the 3D view. The view is written as a saved view into a copy of the
//! project and our own program paints that copy off screen, so a large picture neither blocks
//! the window nor shares its graphics memory. Cancel ends that program.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use ddc_model::ViewKey;
use ddc_ui::notify::Level;

use crate::editor::Editor;
use crate::jobs::{Progress, CANCELLED};
use crate::shell::EditorApp;

const STAGES: &[&str] = &["save.stage.snapshot", "render_pro.export_stage", "save.stage.write"];
/// Name of the view in the copy; the project itself never gets it.
const VIEW: &str = "ddc picture export";
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// What the picture is painted with besides the saved view.
#[derive(Clone, Debug, Default, PartialEq)]
struct Shot {
    size: (u32, u32),
    dpi: u32,
    sun: Option<ddc_render::sun::SunAt>,
    sky: Option<ddc_render::SkyPreset>,
    safe: bool,
}

/// The command line of the program that paints `file` into `out`.
fn args(file: &Path, out: &Path, s: &Shot) -> Vec<std::ffi::OsString> {
    let mut v: Vec<std::ffi::OsString> = vec!["--file".into(), file.into(), "--screenshot".into(), out.into()];
    let mut put = |k: &str, x: String| {
        v.push(k.into());
        v.push(x.into());
    };
    put("--view", format!("3d:{VIEW}"));
    put("--size", format!("{}x{}", s.size.0, s.size.1));
    if let Some(a) = s.sun {
        put("--sun", format!("{},{},{}", a.latitude, a.day, a.hour));
    }
    if let Some(k) = s.sky {
        put("--sky", k.key().to_string());
    }
    if s.safe {
        v.push("--safe-graphics".into());
    }
    v
}

/// A folder of its own for the copy, the picture and what the painting program leaves beside
/// them; gone when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Result<Self, String> {
        static N: AtomicU64 = AtomicU64::new(0);
        let ns = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let n = N.fetch_add(1, Ordering::Relaxed);
        let d = ddc_model::temp_dir().join(format!("ddc-picture-{}-{ns}-{n}", ddc_model::process_id()));
        std::fs::create_dir(&d).map_err(|e| e.to_string())?;
        Ok(Folder(d))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // Windows may hold a file of the ended program for a moment
        for _ in 0..10 {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// The painting program, ended when dropped.
struct Painter(Child);

impl Drop for Painter {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Runs `cmd` to its end; a cancel ends it at once. Its last words are the reason of a failure.
fn run(mut cmd: Command, words: &Path, c: &Progress) -> Result<(), String> {
    let log = std::fs::File::create(words).map_err(|e| e.to_string())?;
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(log);
    let mut p = Painter(cmd.spawn().map_err(|e| e.to_string())?);
    loop {
        if c.is_cancelled() {
            return Err(CANCELLED.to_string());
        }
        match p.0.try_wait().map_err(|e| e.to_string())? {
            Some(st) if st.success() => return Ok(()),
            Some(st) => {
                let text = std::fs::read(words).unwrap_or_default();
                return Err(reason(&String::from_utf8_lossy(&text)).unwrap_or_else(|| st.to_string()));
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// The last `error:` line of the program, else its last line.
fn reason(words: &str) -> Option<String> {
    let mut lines = words.lines().rev().map(str::trim).filter(|l| !l.is_empty());
    let last = lines.clone().next()?;
    Some(lines.find_map(|l| l.strip_prefix("error: ")).unwrap_or(last).to_string())
}

fn crc32(b: &[u8]) -> u32 {
    !b.iter().fold(!0u32, |c, x| (0..8).fold(c ^ u32::from(*x), |c, _| (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg())))
}

/// `png` with its resolution written in, right after the header chunk.
fn with_dpi(mut png: Vec<u8>, dpi: u32) -> Result<Vec<u8>, String> {
    // signature 8, then the header chunk: length 4, name 4, data 13, checksum 4
    if !png.starts_with(PNG_SIGNATURE) || png.get(12..16) != Some(b"IHDR") || png.len() < 33 {
        return Err("not a PNG picture".into());
    }
    let per_metre = (f64::from(dpi) / 0.0254).round() as u32;
    let mut chunk = b"pHYs".to_vec();
    chunk.extend(per_metre.to_be_bytes());
    chunk.extend(per_metre.to_be_bytes());
    chunk.push(1);
    let crc = crc32(&chunk);
    let mut all = 9u32.to_be_bytes().to_vec();
    all.extend(chunk);
    all.extend(crc.to_be_bytes());
    png.splice(33..33, all);
    Ok(png)
}

/// On the worker: `ed` is its own copy of the project.
fn paint(ed: &mut Editor, spec: &ddc_model::View3dSpec, s: &Shot, to: &Path, c: &Progress) -> Result<(), String> {
    let dir = Folder::new()?;
    let (file, out) = (dir.0.join("view.ddc"), dir.0.join("view.png"));
    ed.model.add_view3d(spec).map_err(|e| e.to_string())?;
    ed.model.snapshot_to(&file).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    cmd.args(args(&file, &out, s));
    run(cmd, &dir.0.join("words.txt"), c)?;
    c.phase(STAGES[2], 0.85, 1.0);
    let png = with_dpi(std::fs::read(&out).map_err(|e| e.to_string())?, s.dpi)?;
    if c.is_cancelled() {
        return Err(CANCELLED.to_string());
    }
    ddc_io::fsutil::replace_durably_bytes(to, &png)
}

/// Asks where to, then paints the 3D view as it is now with the size of its properties.
pub fn ask(a: &mut EditorApp) {
    let stem = a.ed.project.path().and_then(|p| p.file_stem()).map_or_else(|| "3D".to_string(), |s| s.to_string_lossy().into_owned());
    crate::file_pick::Dlg::new()
        .add_filter("PNG", &["png"])
        .set_file_name(format!("{stem}.png"))
        .save_file_then(a, |a, path| {
            if let Some(p) = path {
                start(a, p);
            }
        });
}

/// The picture as the properties of the 3D view ask for it.
fn shot(ed: &Editor, sun: Option<ddc_render::sun::SunAt>, sky: Option<ddc_render::SkyPreset>) -> Shot {
    let r = ed.model.view_gfx(ViewKey::ThreeD).map(|s| s.effective.render).unwrap_or_default();
    Shot { size: r.export_px, dpi: r.dpi, sun, sky, safe: std::env::args().any(|s| s == "--safe-graphics") }
}

fn start(a: &mut EditorApp, mut to: PathBuf) {
    if !to.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")) {
        let mut name = to.into_os_string();
        name.push(".png");
        to = name.into();
    }
    let shot = shot(&a.ed, a.view.sun, a.view.sky);
    let spec = super::saved::current_spec(a, VIEW);
    let file = to.file_name().map(|n| n.to_string_lossy().into_owned());
    let shown = to.display().to_string();
    crate::export_job::start_copy(
        a,
        "job.title.export",
        STAGES,
        file,
        move |ed, c| paint(ed, &spec, &shot, &to, c),
        move |a, done: Result<(), String>| {
            let (level, text) = match done {
                Ok(()) => (Level::Success, a.sh.cat.tf("render_pro.export_done", &[("path", &shown)])),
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
    fn the_painting_program_reads_back_what_the_view_asks_for() {
        let s = Shot {
            size: (3840, 2160),
            dpi: 300,
            sun: ddc_render::sun::SunAt::parse("48.1,172,15.5"),
            sky: Some(ddc_render::SkyPreset::Evening),
            safe: true,
        };
        let mut argv = vec!["ddc-app".to_string()];
        argv.extend(args(Path::new("a b.ddc"), Path::new("o.png"), &s).into_iter().map(|x| x.into_string().unwrap()));
        let fa = crate::headless_file::parse(&argv).unwrap().unwrap();
        assert_eq!((fa.file, fa.screenshot), ("a b.ddc".into(), Some("o.png".into())));
        assert_eq!(crate::report_shot::saved_view_name(&fa.view), Some(VIEW));
        assert_eq!((fa.size, fa.look.sun, fa.look.sky), (s.size, s.sun, s.sky));
    }

    #[test]
    fn the_resolution_is_written_into_a_picture_that_still_reads() {
        let dir = Folder::new().unwrap();
        let p = dir.0.join("a.png");
        crate::shot::save_png(&p, (2, 1), &[1, 2, 3, 255, 4, 5, 6, 255]).unwrap();
        let b = with_dpi(std::fs::read(&p).unwrap(), 300).unwrap();
        let mut r = png::Decoder::new(std::io::Cursor::new(b)).read_info().unwrap();
        let d = r.info().pixel_dims.unwrap();
        assert_eq!((d.xppu, d.yppu, d.unit), (11811, 11811, png::Unit::Meter));
        let mut px = [0; 8];
        r.next_frame(&mut px).unwrap();
        assert_eq!(px, [1, 2, 3, 255, 4, 5, 6, 255]);
        assert!(with_dpi(b"no picture".to_vec(), 300).is_err());
    }

    /// Types `text` over the number in the row `label` of the 3D view's render properties.
    fn type_into(ed: &mut Editor, label: &str, text: &str) {
        let ctx = ddc_ui::theme::headless_ctx();
        let mut frame = |events: Vec<egui::Event>| {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 4000.0));
            let _ = ctx.run(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |c| {
                egui::CentralPanel::default().show(c, |ui| crate::render_panel::panel(ui, ed, ViewKey::ThreeD));
            });
        };
        let key = |key, modifiers| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        frame(vec![]);
        frame(vec![]);
        let pos = crate::ui_kit::probed(&ctx, label).unwrap_or_else(|| panic!("no field {label}")).center();
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        for e in [
            egui::Event::PointerMoved(pos),
            button(true),
            button(false),
            key(egui::Key::A, egui::Modifiers::COMMAND),
            egui::Event::Text(text.into()),
            key(egui::Key::Enter, egui::Modifiers::NONE),
        ] {
            frame(vec![e]);
        }
        frame(vec![]);
    }

    #[test]
    fn the_size_fields_of_the_view_change_the_saved_picture() {
        let mut ed = Editor::new_in_memory().unwrap();
        let was = shot(&ed, None, None);
        for (k, v) in [("width", "640"), ("height", "360"), ("dpi", "200")] {
            type_into(&mut ed, &crate::tr(&format!("render_pro.{k}"), &[]), v);
        }
        let s = shot(&ed, None, None);
        assert_ne!((was.size, was.dpi), (s.size, s.dpi));
        assert_eq!((s.size, s.dpi), ((640, 360), 200));

        let Some(rs) = ddc_render::test_env::gpu_or_skip(crate::ai::render_off::gpu()) else { return };
        let dir = Folder::new().unwrap();
        let out = dir.0.join("view.png");
        let spec = ddc_model::View3dSpec { name: VIEW.into(), style: "shaded".into(), ..Default::default() };
        ed.model.add_view3d(&spec).unwrap();
        let mut argv = vec!["ddc-app".to_string()];
        argv.extend(args(Path::new("view.ddc"), &out, &s).into_iter().map(|x| x.into_string().unwrap()));
        let fa = crate::headless_file::parse(&argv).unwrap().unwrap();
        let l = crate::headless_file::Loaded { ed, drawings: crate::drawing::Drawings::new() };
        crate::report_shot::render(l, &fa, &rs, "test".into()).unwrap();
        let png = with_dpi(std::fs::read(&out).unwrap(), s.dpi).unwrap();
        let r = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
        assert_eq!((r.info().width, r.info().height), (640, 360));
        assert_eq!(r.info().pixel_dims.map(|d| d.xppu), Some(7874));
    }

    #[test]
    fn the_reason_of_a_failure_is_the_error_line() {
        assert_eq!(reason("note: x\nerror: too large\n\nbye\n").as_deref(), Some("too large"));
        assert_eq!(reason("driver gone\n").as_deref(), Some("driver gone"));
        assert_eq!(reason("\n"), None);
    }

    #[test]
    fn a_cancel_ends_the_program_and_the_folder_goes() {
        let dir = Folder::new().unwrap();
        let at = dir.0.clone();
        let cmd = if cfg!(windows) {
            let mut c = Command::new("ping");
            c.args(["-n", "60", "127.0.0.1"]);
            c
        } else {
            let mut c = Command::new("sleep");
            c.arg("60");
            c
        };
        let c = Progress::new();
        let stop = c.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            stop.cancel();
        });
        let began = std::time::Instant::now();
        assert_eq!(run(cmd, &dir.0.join("words.txt"), &c), Err(CANCELLED.to_string()));
        assert!(began.elapsed() < Duration::from_secs(30));
        t.join().unwrap();
        drop(dir);
        assert!(!at.exists());
    }
}
