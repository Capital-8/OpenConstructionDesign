// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Probe, not for main: what Windows shows for the program after a large project is closed.
use super::*;

/// Working set, private bytes (commit) and private working set (Task Manager's "Memory"), MB.
#[cfg(windows)]
fn task_memory() -> (u64, u64, u64) {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        page_faults: u32,
        peak_working_set: usize,
        working_set: usize,
        quota: [usize; 4],
        pagefile: usize,
        peak_pagefile: usize,
        private_usage: usize,
        private_working_set: usize,
        shared_commit: u64,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(h: isize, c: *mut Counters, cb: u32) -> i32;
    }
    let mut c = Counters { cb: std::mem::size_of::<Counters>() as u32, ..Default::default() };
    // SAFETY: `c` is a writable PROCESS_MEMORY_COUNTERS_EX2 of the size given
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    assert!(ok != 0, "no memory counters");
    (c.working_set as u64 >> 20, c.private_usage as u64 >> 20, c.private_working_set as u64 >> 20)
}

#[cfg(not(windows))]
fn task_memory() -> (u64, u64, u64) {
    (0, 0, 0)
}

/// Gives the free blocks of the process heap back to the system.
#[cfg(windows)]
fn trim() {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetProcessHeap() -> isize;
        fn HeapCompact(heap: isize, flags: u32) -> usize;
    }
    // SAFETY: the process heap is serialised; compacting it moves no block
    unsafe { HeapCompact(GetProcessHeap(), 0) };
}

#[cfg(not(windows))]
fn trim() {}

fn show((ws, private, private_ws): (u64, u64, u64)) -> String {
    format!("working set {ws}, private bytes {private}, private working set {private_ws}")
}

#[test]
#[ignore = "probe, release, Windows"]
fn memory_after_close() {
    let label = std::env::var("PROBE_LABEL").unwrap_or_default();
    let dir = std::env::temp_dir().join(format!("ddc_memwin_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("APPDATA", &dir);
    std::env::set_var("XDG_DATA_HOME", &dir);
    let files = [(dir.join("one.ddc"), NX), (dir.join("two.ddc"), NX - 1)].map(|(f, nx)| {
        let mut m = Model::open(":memory:").unwrap();
        let ty = types(&mut m);
        for k in 0..8 {
            let lv = m.add_level(&format!("L{k}"), k as f64 * STOREY).unwrap();
            storey(&mut m, lv, ty, nx, NY);
        }
        let n = count(&m);
        m.save_project_to(&f, &mut |_, _| Ok(())).unwrap();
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
    println!("MEMWIN {label} start: {}", show(task_memory()));
    for k in 1..=5 {
        let (file, n) = &files[(k - 1) % 2];
        b.step("open", |a| crate::project_ui::request_open(a, file.clone()));
        let end = Instant::now() + Duration::from_secs(600);
        while b.a.project_ui.undecided() && Instant::now() < end {
            b.frame();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(count(&b.a.ed.model), *n, "the project did not open");
        b.step("3D", |a| a.view3d = true);
        let meshes: Vec<_> = b.a.scene.meshes.iter().map(Arc::downgrade).collect();
        assert!(!meshes.is_empty(), "nothing in 3D");
        let open = task_memory();
        b.step("close", |a| {
            crate::project_ui::request_new(a);
            a.view3d = false;
        });
        assert_eq!(count(&b.a.ed.model), 0, "the project did not close");
        let end = Instant::now() + Duration::from_secs(30);
        while meshes.iter().any(|m| m.strong_count() > 0) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        let live = meshes.iter().filter(|m| m.strong_count() > 0).count();
        drop(meshes);
        std::thread::sleep(Duration::from_secs(2));
        let closed = task_memory();
        trim();
        let trimmed = task_memory();
        println!("MEMWIN {label} round {k}, {n} elements, open: {}", show(open));
        println!("MEMWIN {label} round {k}, closed, {live} meshes live: {}", show(closed));
        println!("MEMWIN {label} round {k}, closed and heap compacted: {}", show(trimmed));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
