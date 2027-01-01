// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! What a user waits for in a large model: eight office storeys of joined walls, doors, windows,
//! rooms, columns and slabs, about 100 000 elements, driven through the real window frame.
//! Per action one `BIG` line: the longest time the window stands still (the blocking call or a
//! frame), both of them, the time until the
//! window is at rest, and the slowest phases. Run by `perf.yml` with `big=true`.
//! `DDC_BIG_LEVELS` sets the storeys. No GPU: a frame is the application's own share.

use crate::editor::{Editor, OpFn, Sel};
use crate::shell::EditorApp;
use ddc_model::{ColumnSpec, LayerSpec, Model, OpeningSpec, RoomSpec, SectionSpec, SlabSpec, Swing, ViewKind, WallSpec};
use std::sync::Arc;
use std::time::Duration;
use web_time::Instant;

/// Room cells of a storey along x and y, and the cell size, m.
pub(crate) const NX: usize = 50;
pub(crate) const NY: usize = 45;
const CX: f64 = 6.0;
const CY: f64 = 5.0;
const STOREY: f64 = 3.5;
/// The middle frame while something is pulled, walked or measured by hand, ms, in release.
const HAND_MS: f64 = 250.0;

/// Adds one storey; returns its walls.
pub(crate) fn storey(m: &mut Model, level: i64, types: (i64, i64, i64), nx: usize, ny: usize) -> Vec<i64> {
    let (wt, st, mt) = types;
    let wall = |a, b| WallSpec { a, b, level, base_offset: 0.0, height: 3.2, wall_type: wt, offset0: None };
    let at = |i: usize, j: usize| (i as f64 * CX, j as f64 * CY);
    let (mut walls, mut inner) = (vec![], vec![]);
    for j in 0..=ny {
        for i in 0..nx {
            walls.push(wall(at(i, j), at(i + 1, j)));
            inner.push(j > 0 && j < ny);
        }
    }
    for i in 0..=nx {
        for j in 0..ny {
            walls.push(wall(at(i, j), at(i, j + 1)));
            inner.push(i > 0 && i < nx);
        }
    }
    let ids = m.add_walls(&walls).unwrap();
    let open = |along, width, sill, height, kind: &str| OpeningSpec { along, width, sill, height, kind: kind.into() };
    let ops: Vec<_> = ids
        .iter()
        .zip(&inner)
        .enumerate()
        .filter(|(k, (_, inner))| !**inner || k % 2 == 0)
        .map(|(_, (w, inner))| {
            let o = if *inner { open(2.0, 0.9, 0.0, 2.1, "door") } else { open(1.5, 1.8, 0.9, 1.5, "window") };
            (*w, o, Swing::default())
        })
        .collect();
    m.add_openings_with(&ops).unwrap();
    let cols: Vec<_> = (0..=nx)
        .flat_map(|i| (0..=ny).map(move |j| (i, j)))
        .map(|(i, j)| ColumnSpec {
            level,
            top_level: None,
            member_type: mt,
            structural: true,
            at: (i as f64 * CX + 0.8, j as f64 * CY + 0.8),
            base_offset: 0.0,
            top_offset: 3.2,
            rotation: 0.0,
            top_at: None,
        })
        .collect();
    m.add_columns(&cols).unwrap();
    let (w, h) = at(nx, ny);
    m.add_slab(&SlabSpec { level, slab_type: st, offset: 0.0, outer: vec![(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)], holes: vec![] })
        .unwrap();
    let rooms: Vec<_> = (0..nx)
        .flat_map(|i| (0..ny).map(move |j| (i, j)))
        .map(|(i, j)| RoomSpec {
            level,
            name: "Office".into(),
            number: format!("{level}.{}", i * ny + j + 1),
            point: ((i as f64 + 0.5) * CX, (j as f64 + 0.5) * CY),
            height: 3.0,
        })
        .collect();
    m.add_rooms(&rooms).unwrap();
    ids
}

/// The types every storey uses.
pub(crate) fn types(m: &mut Model) -> (i64, i64, i64) {
    let l = |material: &str, thickness| LayerSpec { material: material.into(), thickness };
    (
        m.add_wall_type("Bench W", &[l("gypsum", 0.0125), l("concrete", 0.15), l("gypsum", 0.0125)]).unwrap(),
        m.add_slab_type("Bench S", &[l("concrete", 0.25)]).unwrap(),
        m.add_catalog_member_type("R 400x400").unwrap(),
    )
}

pub(crate) fn count(m: &Model) -> i64 {
    ["wall", "opening", "col", "slab", "room"]
        .iter()
        .filter_map(|t| m.sql().query_row(&format!("SELECT COUNT(*) FROM \"{t}\""), [], |r| r.get::<_, i64>(0)).ok())
        .sum()
}

pub(crate) fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

pub(crate) struct Bench {
    pub(crate) a: EditorApp,
    pub(crate) ctx: egui::Context,
    pub(crate) t: f64,
}

/// Memory only this process holds, MB. The program's own reader is not used: the commit measured
/// before it existed is built with this same file.
#[cfg(windows)]
fn held() -> u64 {
    #[allow(dead_code)] // the layout is the system's
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        page_faults: u32,
        sizes: [usize; 8],
        private: usize,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(h: isize, c: *mut Counters, cb: u32) -> i32;
    }
    let mut c = Counters { cb: std::mem::size_of::<Counters>() as u32, ..Default::default() };
    // SAFETY: `c` is a writable PROCESS_MEMORY_COUNTERS_EX of the size given
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    assert!(ok != 0, "no memory counters");
    c.private as u64 >> 20
}

/// Memory the process holds now, MB.
#[cfg(not(windows))]
fn held() -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let kb = s.lines().find_map(|l| l.strip_prefix("VmRSS:")).and_then(|l| l.split_whitespace().next()?.parse::<u64>().ok());
    kb.unwrap_or(0) >> 10
}

impl Bench {
    /// Half a minute in which nothing is done: the memory that stays.
    fn idle(&mut self, name: &str) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(30) {
            self.frame();
            std::thread::sleep(Duration::from_millis(250));
        }
        println!("BIG idle 30 s {name}: {} MB held", held());
    }

    /// One window frame: its time and whether the window asked for another one soon.
    pub(crate) fn frame(&mut self) -> (f64, bool) {
        self.frame_with(vec![])
    }

    fn frame_with(&mut self, events: Vec<egui::Event>) -> (f64, bool) {
        self.t += 0.016;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0))),
            time: Some(self.t),
            events,
            ..Default::default()
        };
        let t = Instant::now();
        let out = self.ctx.run(input, |c| self.a.ui(c, None));
        let soon = out.viewport_output.values().any(|v| v.repaint_delay < Duration::from_millis(400));
        // painting is part of the frame
        let _ = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        (ms(t), soon)
    }

    /// Frames of a turning camera: the middle and the slowest one.
    fn orbit(&mut self, name: &str) {
        let mut v: Vec<f64> = (0..20)
            .map(|_| {
                self.a.view.camera.yaw += 0.03;
                self.frame().0
            })
            .collect();
        v.sort_by(f64::total_cmp);
        println!("BIG {name}: median frame {:.1} ms, slowest {:.1} ms", v[10], v[19]);
    }

    /// Frames of work with the hand, each with its own input: none may feel stuck.
    fn hand(&mut self, name: &str, frames: impl IntoIterator<Item = Vec<egui::Event>>) {
        let mut v: Vec<f64> = frames.into_iter().map(|e| self.frame_with(e).0).collect();
        v.sort_by(f64::total_cmp);
        let (mid, last) = (v[v.len() / 2], v[v.len() - 1]);
        println!("BIG {name}: median frame {mid:.1} ms, slowest {last:.1} ms");
        assert!(mid <= HAND_MS, "BIG {name}: a frame takes {mid:.0} ms, limit {HAND_MS:.0}");
    }

    /// Section box, hide and isolate, a walk and the measure tool, as a person uses them in 3D.
    fn work_in_3d(&mut self, wall: i64) {
        use egui::{Event, Key, Modifiers, PointerButton};
        let press = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.step("3D: section box on", |a| {
            let all = a.scene.bounds;
            a.view.switch_box(None, all);
        });
        let top = self.a.view.boxed.placed.iter().find(|h| h.face.axis == 2 && h.face.hi).copied().expect("an arrow on top of the box");
        let (from, down) = (top.screen, -top.axis_px.normalized() * 4.0);
        self.frame_with(vec![Event::PointerMoved(from)]);
        self.frame_with(vec![press(from, true)]);
        let before = self.a.view.section_box;
        self.hand("3D: pull the top of the section box", (1..=30).map(|k| vec![Event::PointerMoved(from + down * k as f32)]));
        self.step("3D: let the box go", |_| ());
        self.frame_with(vec![press(from + down * 30.0, false)]);
        self.step("3D: fills of the cut", |_| ());
        assert!(before.is_some() && self.a.view.section_box != before, "the box was not pulled");
        self.step("3D: section box off", |a| a.view.box_off());

        self.step("3D: isolate one", |a| a.plan.b.vis.isolate_parts(&a.ed, &[Sel::Wall(wall)], &[]));
        assert!(self.a.plan.b.vis.temp_on());
        self.step("3D: show all again", |a| a.plan.b.vis.reset());
        self.step("3D: hide one", |a| a.plan.b.vis.hide(&[Sel::Wall(wall)]));
        self.step("3D: show all after hiding", |a| a.plan.b.vis.reset());

        self.step("3D: measure tool", |a| a.view.e3.set_tool(crate::edit3d::Tool::Measure));
        self.hand("3D: measure, moving pointer", (0..30).map(|k| vec![Event::PointerMoved(from + egui::vec2(k as f32 * 4.0 - 60.0, 30.0 + k as f32 * 6.0))]));
        self.step("3D: measure tool off", |a| a.view.e3.set_tool(crate::edit3d::Tool::Select));

        let home = self.a.view.camera.pose();
        self.step("3D: walk", |a| {
            a.view.camera.target = ddc_render::glam::Vec3::new(3.0, 2.0, 1.6);
            a.view.nav.toggle_walk(&mut a.view.camera);
        });
        let eye = self.a.view.camera.eye();
        let key = |pressed| Event::Key { key: Key::ArrowUp, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        self.hand("3D: walk ahead", (0..30).map(|k| if k == 0 { vec![key(true)] } else { vec![] }));
        self.frame_with(vec![key(false)]);
        assert!(self.a.view.camera.eye().distance(eye) > 0.1, "the walker stands still");
        self.step("3D: end of the walk", |a| {
            a.view.nav.walk = None;
            a.view.camera.set_pose(&home);
        });
    }

    /// Runs `act`, then frames until the window is at rest.
    fn step<R>(&mut self, name: &str, act: impl FnOnce(&mut EditorApp) -> R) -> R {
        ddc_model::perf::take();
        let t = Instant::now();
        let r = act(&mut self.a);
        let call = ms(t);
        let (first, _) = self.frame();
        let (mut worst, mut frames, mut quiet) = (first, 1, 0);
        while quiet < 3 && t.elapsed() < Duration::from_secs(240) {
            let (f, soon) = self.frame();
            worst = worst.max(f);
            frames += 1;
            quiet = if soon || self.a.warnings_stale() { 0 } else { quiet + 1 };
            std::thread::sleep(Duration::from_millis(2));
        }
        let rest = ms(t);
        // at rest every further frame is the price of moving the mouse
        let mut still: Vec<f64> = (0..5).map(|_| self.frame().0).collect();
        still.sort_by(f64::total_cmp);
        let mut ph = ddc_model::perf::take();
        ph.sort_by(|a, b| b.ms.total_cmp(&a.ms));
        let ph: Vec<String> = ph.iter().enumerate().filter(|(i, p)| *i < 9 || p.name == "compose.anchor").map(|(_, p)| format!("{} {:.0}x{}", p.name, p.ms, p.calls)).collect();
        println!(
            "BIG {name}: longest standstill {:.0} ms, call {call:.0} ms, first frame {first:.0} ms, worst frame {worst:.0} ms, at rest {rest:.0} ms in {frames} frames, idle frame {:.1} ms, held {} MB, peak {} MB | {}",
            call.max(worst),
            still[2],
            held(),
            crate::headless_file::peak_memory().unwrap_or(0) >> 20,
            ph.join("; ")
        );
        r
    }
}

/// A saved project of `levels` storeys of `nx` by `NY` bays and its element count.
fn project(file: &std::path::Path, levels: usize, nx: usize) -> i64 {
    let mut m = Model::open(":memory:").unwrap();
    let ty = types(&mut m);
    for k in 0..levels {
        let lv = m.add_level(&format!("L{k}"), k as f64 * STOREY).unwrap();
        storey(&mut m, lv, ty, nx, NY);
    }
    let n = count(&m);
    m.save_project_to(file, &mut |_, _| Ok(())).unwrap();
    n
}

/// Opens `file` as the window does, draws it in 3D, closes it for a new project. Held memory
/// (MB) with the project on screen and after the close.
fn open_and_close(b: &mut Bench, file: &std::path::Path, elements: i64, name: &str) -> (u64, u64, (usize, usize)) {
    b.step(&format!("{name} open"), |a| crate::project_ui::request_open(a, file.to_path_buf()));
    let end = Instant::now() + Duration::from_secs(600);
    while b.a.project_ui.undecided() && Instant::now() < end {
        b.frame();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(count(&b.a.ed.model), elements, "{name}: the project did not open");
    b.step(&format!("{name} 3D"), |a| a.view3d = true);
    let meshes: Meshes = b.a.scene.meshes.iter().map(Arc::downgrade).collect();
    assert!(!meshes.is_empty(), "{name}: nothing in 3D");
    let open = held();
    b.step(&format!("{name} close"), |a| {
        crate::project_ui::request_new(a);
        // 3D is left alone: what is let go must not depend on drawing it again
        a.view3d = false;
    });
    assert_eq!(count(&b.a.ed.model), 0, "{name}: the project did not close");
    // they are freed off the window's thread
    let end = Instant::now() + Duration::from_secs(30);
    while live(&meshes).0 > 0 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
    // a kept Weak holds its mesh's allocation: a test that collects them grows by itself
    let left = live(&meshes);
    drop(meshes);
    (open, held(), left)
}

type Meshes = Vec<std::sync::Weak<ddc_render::SceneMesh>>;

/// Megabytes the program holds, without what the allocator keeps back for later.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn heap_in_use() -> u64 {
    #[repr(C)]
    struct Info {
        arena: usize,
        ordblks: usize,
        smblks: usize,
        hblks: usize,
        hblkhd: usize,
        usmblks: usize,
        fsmblks: usize,
        uordblks: usize,
        fordblks: usize,
        keepcost: usize,
    }
    extern "C" {
        fn mallinfo2() -> Info;
    }
    let i = unsafe { mallinfo2() };
    ((i.uordblks + i.hblkhd) >> 20) as u64
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn heap_in_use() -> u64 {
    0
}

/// Meshes still alive: their number and megabytes.
fn live(m: &Meshes) -> (usize, usize) {
    let all: Vec<_> = m.iter().filter_map(std::sync::Weak::upgrade).collect();
    let bytes: usize = all.iter().map(|x| (x.positions.len() + x.triangles.len()) * 12).sum();
    (all.len(), bytes >> 20)
}

/// Slope of the straight line nearest to the values, per step.
fn growth(v: &[u64]) -> f64 {
    let n = v.len() as f64;
    let (mx, my) = ((n - 1.0) / 2.0, v.iter().sum::<u64>() as f64 / n);
    let (mut up, mut down) = (0.0, 0.0);
    for (i, y) in v.iter().enumerate() {
        let dx = i as f64 - mx;
        up += dx * (*y as f64 - my);
        down += dx * dx;
    }
    if down > 0.0 { up / down } else { 0.0 }
}

#[test]
fn growth_is_the_slope_of_the_values() {
    assert_eq!(growth(&[10, 30, 50, 70]), 20.0);
    assert_eq!(growth(&[40, 40, 40]), 0.0);
    assert!(growth(&[40, 60, 40, 60, 40]).abs() < 1e-9);
    assert_eq!((growth(&[7]), growth(&[]).is_nan()), (0.0, false));
}

#[test]
#[ignore = "heavy, release: perf.yml with big=true"]
fn big_model_reopened() {
    let rounds: usize = std::env::var("DDC_BIG_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(10);
    // one file again and again: then a round adds only what the program forgets to let go
    let same = std::env::var("DDC_BIG_SAME").is_ok_and(|v| v == "1");
    let dir = std::env::temp_dir().join(format!("ddc_reopen_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("APPDATA", &dir);
    std::env::set_var("XDG_DATA_HOME", &dir);
    let levels: usize = std::env::var("DDC_BIG_LEVELS").ok().and_then(|v| v.parse().ok()).unwrap_or(8);
    // two different projects in turn: nothing of one can stand in for the other
    let files = [(dir.join("one.ddc"), NX), (dir.join("two.ddc"), NX - 1)];
    let files = files.map(|(f, nx)| {
        let n = project(&f, levels, nx);
        (f, n)
    });

    crate::update::set_freq(crate::update::Freq::Never);
    let mut a = EditorApp::new(Editor::new_in_memory().unwrap(), None, "bench".into());
    a.ed.bg = true;
    a.view3d = false;
    let mut b = Bench { a, ctx: egui::Context::default(), t: 0.0 };
    for _ in 0..5 {
        b.frame();
    }
    let (mut after, mut left) = (vec![], vec![]);
    for k in 1..=rounds {
        let (file, n) = &files[if same { 0 } else { (k - 1) % 2 }];
        let (open, closed, (count, mb)) = open_and_close(&mut b, file, *n, &format!("round {k}"));
        let heap = heap_in_use();
        println!("BIG reopen round {k}, {n} elements: {open} MB resident open, {closed} MB after close, {count} meshes live, {mb} MB of them, {heap} MB of heap in use");
        after.push(closed);
        left.push(count);
    }
    // the first half fills the bounded caches: only a growth of the second half is a leak
    println!("BIG reopen growth: {:.1} MB a round over the last {} rounds", growth(&after[rounds / 2..]), rounds - rounds / 2);
    assert!(left.iter().all(|n| *n == 0), "BIG reopen: meshes of closed projects stay in memory, by round {left:?}");
    let first = after[0];
    let allow = (first / 10).max(150);
    assert!(after.iter().all(|m| *m <= first + allow), "BIG reopen: memory grows with the rounds: {after:?} MB");
    let _ = std::fs::remove_dir_all(&dir);
}

fn set_heights(ids: Vec<i64>, h: f64) -> OpFn {
    let row = crate::geom_props::rows().into_iter().find(|r| r.kind == "wall" && r.key == "geom.height").expect("wall height row");
    let set = row.set;
    OpFn(Arc::new(move |m: &mut Model| ids.iter().try_for_each(|id| set(m, *id, h))))
}

#[test]
#[ignore = "heavy, release: perf.yml with big=true"]
fn big_model_actions() {
    let dir = std::env::temp_dir().join(format!("ddc_big_model_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("APPDATA", &dir);
    std::env::set_var("XDG_DATA_HOME", &dir);
    let levels: usize = std::env::var("DDC_BIG_LEVELS").ok().and_then(|v| v.parse().ok()).unwrap_or(8);
    let file = dir.join("big.ddc");

    let t = Instant::now();
    let mut m = Model::open(":memory:").unwrap();
    let ty = types(&mut m);
    let mut per = vec![];
    for k in 0..levels {
        let lv = m.add_level(&format!("L{k}"), k as f64 * STOREY).unwrap();
        per.push((lv, storey(&mut m, lv, ty, NX, NY)));
        println!("BIG build: storey {k} at {:.0} ms", ms(t));
    }
    let mid = NY as f64 * CY / 2.0 + 0.3;
    let sec = m
        .add_view_def(&SectionSpec { kind: ViewKind::Section, name: "S1".into(), a: (-2.0, mid), b: (NX as f64 * CX + 2.0, mid), depth: 12.0, far_clip: true, steps: vec![] })
        .unwrap();
    let n = count(&m);
    let t = Instant::now();
    m.save_project_to(&file, &mut |_, _| Ok(())).unwrap();
    println!("BIG save: {n} elements, {:.0} ms, {} MB", ms(t), std::fs::metadata(&file).unwrap().len() >> 20);
    drop(m);

    crate::update::set_freq(crate::update::Freq::Never);
    ddc_model::perf::enable(true);
    let t = Instant::now();
    let m = Model::open(file.to_str().unwrap()).unwrap();
    let model_ms = ms(t);
    let mut a = EditorApp::new(Editor::new_in_memory().unwrap(), None, "bench".into());
    a.ed.bg = true;
    a.view3d = false;
    let mut b = Bench { a, ctx: egui::Context::default(), t: 0.0 };
    for _ in 0..5 {
        b.frame();
    }
    println!("BIG open.file: {model_ms:.0} ms");
    b.step("open plan", |a| a.ed.replace_model(m).unwrap());
    b.idle("after opening");
    let (lv, ws) = per[levels / 2].clone();
    b.step("change level", |a| {
        a.ed.level = lv;
        a.ed.reload().unwrap();
    });
    let (w1, w2) = (ws[ws.len() / 4], ws[ws.len() / 4 + 4]);
    b.step("plan: edit one wall", |a| a.ed.run_op(set_heights(vec![w1], 3.0)).unwrap());
    b.step("plan: edit one wall again", |a| a.ed.run_op(set_heights(vec![w2], 3.0)).unwrap());
    b.step("plan: undo one wall", |a| a.ed.undo());
    b.step("plan: select one", |a| a.ed.selection = vec![Sel::Wall(w1)]);
    let many: Vec<Sel> = {
        let ed = &b.a.ed;
        let w = ed.walls.iter().map(|w| Sel::Wall(w.id));
        let o = ed.openings.iter().map(|o| Sel::Opening(o.id));
        w.chain(o).chain(ed.rooms.iter().map(|r| Sel::Room(r.id))).take(10_000).collect()
    };
    println!("BIG selection holds {}, the level has {} walls", many.len(), b.a.ed.walls.len());
    b.step("plan: select 10k", |a| a.ed.selection = many.clone());
    b.step("plan: clear selection", |a| a.ed.selection.clear());
    b.step("3D: first frame", |a| a.view3d = true);
    b.orbit("3D: orbit");
    b.step("3D: edit one wall", |a| a.ed.run_op(set_heights(vec![w1], 2.9)).unwrap());
    b.step("3D: edit one wall again", |a| a.ed.run_op(set_heights(vec![w2], 2.9)).unwrap());
    b.step("3D: undo one wall", |a| a.ed.undo());
    b.step("3D: select one", |a| a.ed.selection = vec![Sel::Wall(w1)]);
    b.step("3D: select 10k", |a| a.ed.selection = many);
    b.orbit("3D: orbit with 10k selected");
    b.step("3D: clear selection", |a| a.ed.selection.clear());
    b.work_in_3d(w1);
    b.step("3D: change level", |a| {
        a.ed.level = per[0].0;
        a.ed.reload().unwrap();
    });
    b.step("3D: change level back", |a| {
        a.ed.level = lv;
        a.ed.reload().unwrap();
    });
    let all = ws.clone();
    // the properties panel's own paths: walls go as one batch, columns element by element
    b.step("3D: edit a storey of walls", |a| assert!(crate::shell::panels::edit_walls(&mut a.ed, &all, None, Some(3.1))));
    b.step("3D: undo a storey of walls", |a| a.ed.undo());
    let cols: Vec<i64> = {
        let mut st = b.a.ed.model.sql().prepare("SELECT id FROM col WHERE level=?1 ORDER BY id").unwrap();
        let ids = st.query_map([lv], |r| r.get(0)).unwrap();
        ids.map(Result::unwrap).collect()
    };
    let top = crate::geom_props::rows().into_iter().find(|r| r.kind == "col" && r.key == "geom.top_offset").expect("column top row");
    // the first hundred: without one shared recompute a whole storey takes many minutes
    let some = cols[..100].to_vec();
    b.step("3D: edit 100 columns", |a| assert_eq!(crate::geom_props::commit_many(&mut a.ed, &top, &some, 3.0), 100));
    b.step("3D: undo 100 columns", |a| a.ed.undo());
    b.step("section: open", |a| a.open_view(sec));
    b.step("section: edit one wall", |a| a.ed.run_op(set_heights(vec![w1], 2.8)).unwrap());
    b.step("section: edit one wall again", |a| a.ed.run_op(set_heights(vec![w2], 2.8)).unwrap());
    b.step("section: first picture again", |a| {
        a.sview = Default::default();
        a.open_view(sec);
    });
    // the same file once more, edited in the first second after opening; then the file as
    // another version would leave it
    b.idle("at the end of the session");
    for (name, other) in [("edit right after opening", false), ("edit right after opening, file of another version", true)] {
        let m = Model::open(file.to_str().unwrap()).unwrap();
        if other {
            m.sql().execute_batch("PRAGMA user_version=0").unwrap();
        }
        let m = if other { Model::from_bytes(&m.to_bytes().unwrap()).unwrap() } else { m };
        b.a.view3d = false;
        b.a.section = None;
        b.a.ed.replace_model(m).unwrap();
        for _ in 0..5 {
            b.frame();
        }
        b.step(name, |a| {
            let w = a.ed.walls[0].id;
            a.ed.run_op(set_heights(vec![w], 3.0)).unwrap();
        });
        b.idle("after it");
    }
    let t = Instant::now();
    b.a.ed.model.save_project_to(&dir.join("again.ddc"), &mut |_, _| Ok(())).unwrap();
    println!("BIG save again: {:.0} ms", ms(t));
    let _ = std::fs::remove_dir_all(&dir);
}
