// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Graphics backend choice: env override → probe in preference order (Windows: DX12, Vulkan, GL),
//! `--safe-graphics` → software adapter. Result is logged to `<data dir>/logs/startup.log`.
#[cfg(feature = "gui")]
use eframe::egui_wgpu::{self, wgpu};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

#[cfg(feature = "gui")]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pick {
    pub backends: wgpu::Backends,
    /// Software (fallback) adapter, e.g. the system rasterizer on Windows.
    pub software: bool,
}

#[cfg(feature = "gui")]
/// Candidates in order. Old GL drivers on integrated GPUs crash inside the driver, so GL is last.
pub fn candidates(env: Option<wgpu::Backends>, safe: bool) -> Vec<Pick> {
    let p = |backends, software| Pick { backends, software };
    if let Some(b) = env {
        return vec![p(b, safe)];
    }
    if safe {
        return if cfg!(windows) {
            vec![p(wgpu::Backends::DX12, true), p(wgpu::Backends::GL, true)]
        } else {
            vec![p(wgpu::Backends::all(), true)]
        };
    }
    if cfg!(windows) {
        vec![
            p(wgpu::Backends::DX12, false),
            p(wgpu::Backends::VULKAN, false),
            p(wgpu::Backends::GL, false),
        ]
    } else if cfg!(target_os = "macos") {
        vec![p(wgpu::Backends::METAL, false)]
    } else {
        vec![
            p(wgpu::Backends::VULKAN, false),
            p(wgpu::Backends::GL, false),
        ]
    }
}

/// What `--safe-graphics` sets on Linux so that Mesa's OpenGL draws without the graphics card:
/// a virtual GPU (virgl in a container) is not a CPU adapter and can show a black window.
pub fn software_env(linux: bool, safe: bool) -> &'static [(&'static str, &'static str)] {
    if linux && safe {
        &[("LIBGL_ALWAYS_SOFTWARE", "1"), ("GALLIUM_DRIVER", "llvmpipe")]
    } else {
        &[]
    }
}

#[cfg(feature = "gui")]
/// A line for the terminal when Linux draws through hardware OpenGL: a black window there raises
/// no error, so the program cannot notice it itself.
pub fn black_window_hint(linux: bool, pick: Pick) -> Option<&'static str> {
    (linux && !pick.software && pick.backends == wgpu::Backends::GL).then_some(
        "drawing with OpenGL. If the window stays black, start with --safe-graphics (draws without the graphics card; needs the package libgl1-mesa-dri or mesa-vulkan-drivers)",
    )
}

#[cfg(feature = "gui")]
/// Order after a driver crash, hardware GL never included. Position 0 equals the normal first
/// choice, so a start that crashed there moves on to position 1.
pub fn recovery_ladder() -> Vec<Pick> {
    let p = |backends, software| Pick { backends, software };
    if cfg!(windows) {
        vec![
            p(wgpu::Backends::DX12, false),
            p(wgpu::Backends::VULKAN, false),
            p(wgpu::Backends::DX12, true),
            p(wgpu::Backends::GL, true),
        ]
    } else if cfg!(target_os = "macos") {
        vec![p(wgpu::Backends::METAL, false), p(wgpu::Backends::all(), true)]
    } else {
        vec![p(wgpu::Backends::VULKAN, false), p(wgpu::Backends::all(), true)]
    }
}

#[cfg(feature = "gui")]
/// Where a chosen back end stands on the ladder. Anything off the ladder (hardware GL of the normal
/// order) is charged to the step before software, so its crash goes straight to software.
pub fn ladder_position(ladder: &[Pick], pick: Pick) -> u32 {
    if let Some(i) = ladder.iter().position(|p| *p == pick) {
        return i as u32;
    }
    let soft = ladder
        .iter()
        .position(|p| p.software)
        .unwrap_or(ladder.len());
    soft.saturating_sub(1) as u32
}

static WINDOW_SAMPLES: AtomicU32 = AtomicU32::new(4);

/// The 4x window stays blank, without an error, on Mesa's software renderer and on the virgl
/// virtual card (seen on an X server without DRI3); such a window draws with one sample.
#[cfg(feature = "gui")]
pub fn single_sample_window(linux: bool, pick: Pick, adapter: &str) -> bool {
    linux && (pick.software || adapter.contains(", Cpu,") || adapter.starts_with("virgl "))
}

/// Multisampling of the window's own pass. The renderer's output pipeline must match it.
pub fn window_samples() -> u32 {
    WINDOW_SAMPLES.load(Ordering::Relaxed)
}

pub fn set_window_samples(n: u32) {
    WINDOW_SAMPLES.store(n.max(1), Ordering::Relaxed);
}

#[cfg(feature = "gui")]
pub fn instance(pick: Pick) -> wgpu::Instance {
    // validation layers of some drivers crash without a window
    instance_with(pick, wgpu::InstanceFlags::empty())
}

#[cfg(feature = "gui")]
/// As `instance`, with explicit flags: tests turn the API validation layer on.
pub fn instance_with(pick: Pick, flags: wgpu::InstanceFlags) -> wgpu::Instance {
    wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: pick.backends,
        flags,
        ..Default::default()
    })
}

#[cfg(feature = "gui")]
pub fn describe(a: &wgpu::Adapter) -> String {
    let i = a.get_info();
    format!(
        "{} ({:?}, {:?}, driver {} {})",
        i.name, i.backend, i.device_type, i.driver, i.driver_info
    )
}

#[cfg(feature = "gui")]
/// Adapter + device for `pick`, or why not.
pub fn open(pick: Pick) -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue), String> {
    open_with(pick, wgpu::InstanceFlags::empty())
}

#[cfg(feature = "gui")]
/// As `open`, on an instance with `flags`.
pub fn open_with(
    pick: Pick,
    flags: wgpu::InstanceFlags,
) -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue), String> {
    #[cfg(target_arch = "wasm32")]
    {
        // no blocking wait in the browser: the page's device comes from eframe's runner
        let _ = (pick, flags);
        return Err("offscreen device not available in the browser".into());
    }
    #[cfg(not(target_arch = "wasm32"))]
    let inst = instance_with(pick, flags);
    #[cfg(not(target_arch = "wasm32"))]
    pollster::block_on(async {
        let adapter = inst
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: pick.software,
                compatible_surface: None,
            })
            .await
            .map_err(|e| format!("no adapter: {e}"))?;
        let (device, queue) = adapter
            .request_device(&device_descriptor(&adapter))
            .await
            .map_err(|e| format!("no device: {e}"))?;
        Ok((adapter, device, queue))
    })
}

#[cfg(feature = "gui")]
/// First candidate whose device opens; `log` receives one line per attempt.
pub fn choose(cands: &[Pick], log: &mut dyn FnMut(String)) -> Option<(Pick, String)> {
    for &c in cands {
        match open(c) {
            Ok((a, _, _)) => {
                let d = describe(&a);
                log(format!(
                    "ok   {:?} software={} → {d}",
                    c.backends, c.software
                ));
                return Some((c, d));
            }
            Err(e) => log(format!(
                "fail {:?} software={}: {e}",
                c.backends, c.software
            )),
        }
    }
    None
}

#[cfg(feature = "gui")]
/// Software steps of the recovery ladder not among `tried`: the last resort when every normal
/// candidate failed.
pub fn fallback_after(tried: &[Pick]) -> Vec<Pick> {
    recovery_ladder()
        .into_iter()
        .filter(|p| p.software && !tried.contains(p))
        .collect()
}

#[cfg(feature = "gui")]
/// A probe outcome: adapter description, or why it failed.
pub type Probe<'a> = &'a mut dyn FnMut(Pick) -> Result<String, String>;

#[cfg(feature = "gui")]
/// First candidate from `start` whose device opens, then (with `fallback`) the software steps
/// not tried yet. Ok: pick, description, index, candidate count; Err: the last failure.
pub fn pick_from(
    cands: &[Pick],
    start: usize,
    fallback: bool,
    probe: Probe<'_>,
    log: &mut dyn FnMut(String),
) -> Result<(Pick, String, usize, usize), String> {
    let mut last = String::from("no graphics back end to try");
    for (i, &c) in cands.iter().enumerate().skip(start) {
        match probe(c) {
            Ok(d) => return Ok((c, d, i, cands.len())),
            Err(e) => last = e,
        }
    }
    if fallback {
        for c in fallback_after(cands) {
            log(format!("fallback {:?} software={}", c.backends, c.software));
            match probe(c) {
                // past the end: a window failure here has no next candidate to relaunch on
                Ok(d) => return Ok((c, d, cands.len(), cands.len())),
                Err(e) => last = e,
            }
        }
    }
    Err(last)
}

#[cfg(feature = "gui")]
/// The real probe for `pick_from`: opens the device, one log line per attempt.
pub fn probe_device(pick: Pick, log: &mut dyn FnMut(String)) -> Result<String, String> {
    let r = open(pick).map(|(a, _, _)| describe(&a));
    match &r {
        Ok(d) => log(format!(
            "ok   {:?} software={} → {d}",
            pick.backends, pick.software
        )),
        Err(e) => log(format!(
            "fail {:?} software={}: {e}",
            pick.backends, pick.software
        )),
    }
    r
}

/// A safe or recovery start (after a crash or a lost device) keeps to the present drawing path:
/// no culling passes, no indirect draws.
pub fn present_path_only(safe: bool, rung: u32, resets: u32) -> bool {
    safe || rung > 0 || resets > 0
}

static PRESENT_PATH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Holds this process to the present path: every renderer installed afterwards, offscreen ones
/// included, builds no culling pipeline. Set before the first device is used.
pub fn keep_present_path(keep: bool) {
    PRESENT_PATH.store(keep, std::sync::atomic::Ordering::Relaxed);
}

pub fn present_path_kept() -> bool {
    PRESENT_PATH.load(std::sync::atomic::Ordering::Relaxed)
}

/// Device lost or a fatal device error, set from wgpu callbacks, taken by the frame loop.
#[derive(Clone, Default)]
pub struct LostFlag(Arc<std::sync::Mutex<Option<String>>>);

impl LostFlag {
    pub fn mark(&self, reason: String) {
        if let Ok(mut g) = self.0.lock() {
            g.get_or_insert(reason);
        }
    }
    pub fn take(&self) -> Option<String> {
        self.0.lock().ok().and_then(|mut g| g.take())
    }
}

#[cfg(feature = "gui")]
/// A graphics call the driver layer refused, once per text: such a frame looks wrong and nothing else tells why.
fn note_validation(e: &str) {
    static TOLD: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let text: String = e.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(800).collect();
    {
        let mut told = TOLD.lock().unwrap_or_else(|p| p.into_inner());
        if told.len() >= 16 || told.contains(&text) {
            return;
        }
        told.push(text.clone());
    }
    StartupLog::append(&format!("graphics call refused: {text}"));
}

#[cfg(feature = "gui")]
/// Routes device loss and out-of-memory / internal errors to `flag` instead of a panic.
/// Validation errors are bugs: they still panic in debug builds and are logged in release.
pub fn watch_device(device: &wgpu::Device, flag: &LostFlag) {
    let f = flag.clone();
    device.set_device_lost_callback(move |reason, msg| {
        // Destroyed comes from our own teardown, not from the driver
        if reason != wgpu::DeviceLostReason::Destroyed {
            f.mark(format!("device lost: {msg}"));
        }
    });
    let f = flag.clone();
    device.on_uncaptured_error(Box::new(move |e| match e {
        wgpu::Error::Validation { .. } => {
            note_validation(&e.to_string());
            debug_assert!(false, "wgpu validation error: {e}");
        }
        other => f.mark(format!("device error: {other}")),
    }));
}

/// Buttons of a native message box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Buttons {
    Ok,
    YesNo,
    YesNoCancel,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    Yes,
    No,
    Cancel,
}

/// A native error box with no graphics device behind it; stderr where there is none.
#[cfg(windows)]
pub fn message_box(title: &str, body: &str, buttons: Buttons) -> Answer {
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, kind: u32) -> i32;
    }
    let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (t, b) = (w(title), w(body));
    // MB_ICONERROR | MB_SETFOREGROUND | MB_TOPMOST
    let kind = 0x10 | 0x1_0000 | 0x4_0000;
    let kind = kind
        | match buttons {
            Buttons::Ok => 0,
            Buttons::YesNoCancel => 3,
            Buttons::YesNo => 4,
        };
    // SAFETY: both strings are NUL-terminated UTF-16 buffers alive for the call; no owner window.
    match unsafe { MessageBoxW(0, b.as_ptr(), t.as_ptr(), kind) } {
        6 => Answer::Yes,
        7 => Answer::No,
        _ => Answer::Cancel,
    }
}

#[cfg(not(windows))]
pub fn message_box(title: &str, body: &str, _buttons: Buttons) -> Answer {
    eprintln!("{title}\n\n{body}");
    Answer::Cancel
}

/// Opens a file in its default app (the startup log); failures are ignored.
pub fn open_path(p: &std::path::Path) {
    if crate::file_pick::refuse_in_browser() {
        return;
    }
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(p).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(p).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(p).spawn();
}

#[cfg(feature = "gui")]
/// Default device, but buffers as large as the adapter allows: big imported models exceed 256 MiB.
pub fn device_descriptor(a: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
    let base = if a.get_info().backend == wgpu::Backend::Gl {
        wgpu::Limits::downlevel_webgl2_defaults()
    } else {
        wgpu::Limits::default()
    };
    wgpu::DeviceDescriptor {
        required_limits: wgpu::Limits {
            max_texture_dimension_2d: 8192.min(a.limits().max_texture_dimension_2d),
            max_buffer_size: a.limits().max_buffer_size,
            ..base
        },
        // only what the adapter has: a device without multi-draw still opens (single indirect draws)
        required_features: ddc_render::gpu_cull::optional_features(a.features()),
        ..Default::default()
    }
}

#[cfg(feature = "gui")]
/// eframe setup restricted to one backend (and the software adapter if asked).
pub fn wgpu_options(pick: Pick) -> egui_wgpu::WgpuConfiguration {
    let mut setup = egui_wgpu::WgpuSetupCreateNew::default();
    setup.instance_descriptor.backends = pick.backends;
    setup.instance_descriptor.flags = wgpu::InstanceFlags::empty();
    setup.power_preference = wgpu::PowerPreference::HighPerformance;
    setup.device_descriptor = Arc::new(device_descriptor);
    if pick.software {
        setup.native_adapter_selector = Some(Arc::new(|adapters, _surface| {
            adapters
                .iter()
                .find(|a| a.get_info().device_type == wgpu::DeviceType::Cpu)
                .or(adapters.first())
                .cloned()
                .ok_or_else(|| "no adapter".to_string())
        }));
    }
    egui_wgpu::WgpuConfiguration {
        wgpu_setup: egui_wgpu::WgpuSetup::CreateNew(setup),
        ..Default::default()
    }
}

/// `%APPDATA%\ddc-editor` (same root as bridges), else `~/.config/ddc-editor`.
pub fn data_dir() -> Option<PathBuf> {
    ddc_ai::profile::default_data_dir()
}

/// Folder of the start logs.
pub fn logs_dir() -> Option<PathBuf> {
    data_dir().map(|d| d.join("logs"))
}

/// Logs of earlier runs kept beside the one of this run.
const LOGS_KEPT: usize = 7;

/// Log of the last run without a window.
const ASIDE: &str = "headless.log";

/// The window before this one was closed by the system: a shutdown, a restart, a sign-out.
pub(crate) fn closed_by_system(dir: &std::path::Path) -> bool {
    std::fs::read(dir.join(log_name(1))).is_ok_and(|b| crate::last_words::by_system(&String::from_utf8_lossy(&b)))
}

fn log_name(i: usize) -> String {
    match i {
        0 => "startup.log".into(),
        i => format!("startup.{i}.log"),
    }
}

/// Every log moves one name on, the oldest goes; `startup.log` is free after it.
fn shift_logs(dir: &std::path::Path) {
    for i in (0..LOGS_KEPT).rev() {
        let _ = std::fs::rename(dir.join(log_name(i)), dir.join(log_name(i + 1)));
    }
}

/// The kept log of the run with the process number `pid`.
pub(crate) fn log_of(dir: &std::path::Path, pid: &str) -> Option<String> {
    let head = format!("run {pid},");
    (0..=LOGS_KEPT)
        .filter_map(|i| std::fs::read(dir.join(log_name(i))).ok())
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .find(|t| t.lines().any(|l| l.starts_with(&head)))
}

/// Log of this run, on this computer only; failures to write are ignored.
pub struct StartupLog {
    file: Option<std::fs::File>,
    pub path: Option<PathBuf>,
}

impl StartupLog {
    /// The log of a window; the logs of earlier windows move on.
    pub fn open() -> Self {
        Self::open_in(logs_dir(), true)
    }

    /// The log of a run without a window of its own: those come in dozens and touch no window's log.
    pub fn open_aside() -> Self {
        Self::open_in(logs_dir(), false)
    }

    fn open_in(dir: Option<PathBuf>, window: bool) -> Self {
        let mut log = Self::start(dir, window);
        log.line(&format!("run {}, version {}", ddc_model::process_id(), env!("CARGO_PKG_VERSION")));
        if let Some(p) = &log.path {
            crate::last_words::arm(p, window);
        }
        log
    }

    fn start(dir: Option<PathBuf>, window: bool) -> Self {
        let path = dir.map(|d| if window { d.join(log_name(0)) } else { d.join(ASIDE) });
        // a relaunch after a device loss keeps the lost session's lines
        let keep = std::env::var_os("DDC_GFX_RESETS").is_some();
        let file = path.as_ref().and_then(|p| {
            std::fs::create_dir_all(p.parent()?).ok()?;
            if !keep {
                if window {
                    shift_logs(p.parent()?);
                }
                std::fs::File::create(p).ok()?;
            }
            // always at the end: `last_words` writes to the same file through a handle of its own
            std::fs::OpenOptions::new().create(true).append(true).open(p).ok()
        });
        Self { file, path }
    }

    /// One line appended to the log of this run, from outside the start; user names and keys are masked.
    pub fn append(s: &str) {
        let s = &crate::shell::report_win::scrub_line_paths(s);
        eprintln!("[startup] {s}");
        if crate::last_words::append(s) {
            return;
        }
        if let Some(p) = logs_dir().map(|d| d.join(log_name(0))) {
            let f = std::fs::OpenOptions::new().append(true).open(p);
            if let Ok(mut f) = f {
                let _ = writeln!(f, "{s}");
            }
        }
    }
    pub fn line(&mut self, s: &str) {
        eprintln!("[startup] {s}");
        let s = crate::shell::report_win::scrub_line_paths(s);
        if let Some(f) = &mut self.file {
            let _ = writeln!(f, "{s}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_linux_window_on_the_processor_or_on_virgl_has_one_sample() {
        let p = |software| Pick {
            backends: wgpu::Backends::GL,
            software,
        };
        let cpu = "llvmpipe (Gl, Cpu, driver  )";
        let virgl = "virgl (Mali-G57 MC2) (Gl, IntegratedGpu, driver  )";
        let card = "Mesa Intel(R) UHD (Gl, IntegratedGpu, driver  )";
        assert!(single_sample_window(true, p(false), cpu));
        assert!(single_sample_window(true, p(true), card));
        assert!(single_sample_window(true, p(false), virgl));
        assert!(
            !single_sample_window(true, p(false), card),
            "a graphics card keeps smooth lines"
        );
        assert!(!single_sample_window(false, p(true), virgl));
    }

    #[test]
    fn the_log_of_an_earlier_run_is_kept_and_found_by_its_process() {
        let d = std::env::temp_dir().join(format!("ddc-logs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for run in 1..=LOGS_KEPT + 3 {
            shift_logs(&d);
            assert!(!d.join(log_name(0)).exists(), "the new run starts an empty log");
            std::fs::write(d.join(log_name(0)), format!("run {run}, version 1\nline of {run}\n")).unwrap();
        }
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), LOGS_KEPT + 1, "the number of logs is bounded");
        let last = LOGS_KEPT + 3;
        assert!(log_of(&d, &(last - 1).to_string()).unwrap().contains(&format!("line of {}", last - 1)));
        assert!(log_of(&d, "1").is_none(), "the oldest are gone, and 1 is not 10");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn runs_without_a_window_leave_the_windows_logs_and_late_lines_follow_the_earlier() {
        let d = std::env::temp_dir().join(format!("ddc-logs-aside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let mut first = StartupLog::start(Some(d.clone()), true);
        first.line("one");
        for _ in 0..LOGS_KEPT + 3 {
            StartupLog::start(Some(d.clone()), false).line("command");
        }
        let mut names: Vec<_> = std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name()).collect();
        names.sort();
        assert_eq!(names, ["headless.log", "startup.log"]);
        assert_eq!(std::fs::read_to_string(d.join(ASIDE)).unwrap(), "command\n");
        // another handle writes in between, as `last_words` does
        let p = d.join(log_name(0));
        writeln!(std::fs::OpenOptions::new().append(true).open(&p).unwrap(), "between").unwrap();
        first.line("two");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "one\nbetween\ntwo\n");
        drop(first);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn safe_graphics_on_linux_forces_software_opengl() {
        assert!(software_env(true, true).contains(&("LIBGL_ALWAYS_SOFTWARE", "1")));
        assert!(software_env(true, false).is_empty() && software_env(false, true).is_empty());
    }

    #[test]
    fn hardware_opengl_on_linux_names_the_way_out_of_a_black_window() {
        let gl = |software| Pick { backends: wgpu::Backends::GL, software };
        assert!(black_window_hint(true, gl(false)).is_some_and(|h| h.contains("--safe-graphics")));
        assert!(black_window_hint(true, gl(true)).is_none() && black_window_hint(false, gl(false)).is_none());
        assert!(black_window_hint(true, Pick { backends: wgpu::Backends::VULKAN, software: false }).is_none());
    }

    #[test]
    fn recovery_never_uses_hardware_gl_and_a_gl_crash_goes_to_software() {
        let l = recovery_ladder();
        assert!(l
            .iter()
            .all(|p| p.software || !p.backends.contains(wgpu::Backends::GL)));
        let last = l.len() as u32 - 1;
        assert_eq!(ladder_position(&l, l[0]), 0);
        assert_eq!(ladder_position(&l, l[last as usize]), last);
        let hard_gl = Pick {
            backends: wgpu::Backends::GL,
            software: false,
        };
        let next = crate::gfx_guard::next_rung(0, Some(ladder_position(&l, hard_gl)), last);
        assert!(l[next as usize].software);
    }

    #[test]
    fn order_prefers_dx12_then_vulkan_then_gl() {
        let c = candidates(None, false);
        if cfg!(windows) {
            let b: Vec<_> = c.iter().map(|p| p.backends).collect();
            assert_eq!(
                b,
                [
                    wgpu::Backends::DX12,
                    wgpu::Backends::VULKAN,
                    wgpu::Backends::GL
                ]
            );
        }
        assert!(c.iter().all(|p| !p.software));
    }

    #[test]
    fn no_hardware_adapter_falls_back_to_software() {
        let cands = candidates(None, false);
        let mut tried = Vec::new();
        let mut probe = |p: Pick| {
            tried.push(p);
            if p.software {
                Ok("soft".to_string())
            } else {
                Err("no adapter: none".to_string())
            }
        };
        let (p, d, i, n) = pick_from(&cands, 0, true, &mut probe, &mut |_| {}).unwrap();
        assert!(p.software && d == "soft");
        // past the end, so a window failure on it is final
        assert_eq!((i, n), (cands.len(), cands.len()));
        assert!(tried[..cands.len()].iter().all(|p| !p.software));
    }

    #[test]
    fn nothing_opens_reports_the_last_reason_and_no_fallback_when_off() {
        let cands = candidates(None, false);
        let mut n = 0;
        let mut probe = |_: Pick| {
            n += 1;
            Err(format!("fail {n}"))
        };
        let e = pick_from(&cands, 0, true, &mut probe, &mut |_| {}).unwrap_err();
        assert!(e.starts_with("fail"));
        let mut calls = 0;
        let mut none = |_: Pick| {
            calls += 1;
            Err("x".to_string())
        };
        assert!(pick_from(&cands, 0, false, &mut none, &mut |_| {}).is_err());
        assert_eq!(calls, cands.len());
        // safe start already tried every software step: nothing new to fall back on
        assert!(fallback_after(&recovery_ladder()).is_empty());
    }

    #[test]
    fn lost_flag_keeps_the_first_reason_once() {
        let f = LostFlag::default();
        assert_eq!(f.take(), None);
        f.clone().mark("device lost: reset".into());
        f.mark("second".into());
        assert_eq!(f.take().as_deref(), Some("device lost: reset"));
        assert_eq!(f.take(), None);
    }

    #[test]
    fn a_safe_or_recovery_start_keeps_the_present_path() {
        assert!(!present_path_only(false, 0, 0));
        assert!(present_path_only(true, 0, 0) && present_path_only(false, 1, 0) && present_path_only(false, 0, 1));
    }

    #[test]
    fn env_override_wins_and_safe_is_software() {
        let c = candidates(Some(wgpu::Backends::VULKAN), false);
        assert_eq!(
            c,
            vec![Pick {
                backends: wgpu::Backends::VULKAN,
                software: false
            }]
        );
        assert!(candidates(None, true).iter().all(|p| p.software));
    }
}
