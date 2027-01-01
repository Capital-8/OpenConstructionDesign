// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Working with the clouds: the level's plan slice (drawn in plan, snapped to by the wall tool),
//! floor heights for new levels, and the deviation of model elements from the scan. Slice and
//! floors of a big cloud take seconds: they run as jobs, the UI thread only polls them.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use ddc_geom::{v2, V2};
use ddc_io::pointcloud::analysis::{self, Mesh, Slice, SliceSnap};

use crate::editor::{Editor, Sel};
use crate::jobs::{Job, Poll, Progress, CANCELLED};
use crate::pointcloud::{clouds, Entry, Heat};

/// Plan slice: the band above the level's elevation, metres (a plan cut at about 1.2 m).
pub const BAND: (f64, f64) = (1.0, 1.4);
/// Plan slice: one point kept per square of this side, metres.
pub const SLICE_CELL: f64 = 0.02;
/// Plan slice: points kept at most.
pub const SLICE_MAX: usize = 400_000;
/// Points around the cursor spread less than this lie on one wall face, metres.
pub const FLAT: f64 = 0.01;
/// Deviation: points measured per run at most (evenly spread); the rest stay gray.
pub const MEASURE_MAX: usize = 4_000_000;
/// Deviation defaults: tolerance and the distance drawn fully red (also the reach), metres.
pub const TOL: f64 = 0.02;
pub const REACH: f64 = 0.10;

/// Project position of every point of a visible cloud.
fn project_points(e: &Entry) -> impl Iterator<Item = [f64; 3]> + '_ {
    let c = &e.data.cloud;
    (0..c.len()).map(move |i| e.r.place(c.world(i)))
}

fn visible() -> Vec<Entry> {
    clouds()
        .into_iter()
        .filter(|e| e.r.visible && !e.data.cloud.is_empty())
        .collect()
}

/// Elevation of the current level and of the next one up.
pub fn level_z(ed: &Editor) -> Option<f64> {
    ed.levels()
        .into_iter()
        .find(|l| l.0 == ed.level)
        .map(|l| l.2)
}

/// The band of the current level's plan slice.
pub fn band(ed: &Editor) -> Option<(f64, f64)> {
    level_z(ed).map(|z| (z + BAND.0, z + BAND.1))
}

/// A result computed in a job, kept for the key it was made for.
struct Bg<K, T> {
    run: Option<(K, Job<T>)>,
    have: Option<(K, Arc<T>)>,
    /// Cancelled (`true`) or failed for this key: not started again for it until a retry.
    stop: Option<(K, bool)>,
    /// The key last asked for.
    asked: Option<K>,
}

impl<K: PartialEq + Clone, T: Send + 'static> Bg<K, T> {
    const fn new() -> Self {
        Bg {
            run: None,
            have: None,
            stop: None,
            asked: None,
        }
    }

    /// Stops the job now: nobody has to poll it for it to be gone.
    fn cancel(&mut self) {
        if let Some((k, j)) = self.run.take() {
            j.cancel();
            // never polled again, so the status bar hears of the end here
            crate::jobs::record_end(j.title, crate::jobs::Ended::Cancelled, None);
            self.stop = Some((k, true));
        }
    }

    /// The result last asked for was cancelled and not started again.
    fn cancelled(&self) -> bool {
        matches!((&self.stop, &self.asked), (Some((k, true)), Some(a)) if k == a)
    }

    /// The result for `key` if it is ready; else starts `work` (once) and gives `None`.
    fn get<F>(&mut self, key: K, title: &'static str, work: F) -> Option<Arc<T>>
    where
        F: FnOnce(&Arc<Progress>) -> Result<T, String> + Send + 'static,
    {
        self.asked = Some(key.clone());
        if self.run.as_ref().is_some_and(|(k, _)| *k != key) {
            if let Some((_, j)) = self.run.take() {
                j.cancel();
            }
        }
        self.poll();
        if let Some((k, t)) = &self.have {
            if *k == key {
                return Some(t.clone());
            }
        }
        if self.run.is_none() && self.stop.as_ref().is_none_or(|s| s.0 != key) {
            self.run = Some((key, Job::spawn(title, work)));
        }
        None
    }

    /// Takes in a job that has ended.
    fn poll(&mut self) {
        if let Some((k, j)) = self.run.as_mut() {
            match j.poll() {
                Poll::Running => {}
                Poll::Done(t) => {
                    self.have = Some((k.clone(), Arc::new(t)));
                    self.run = None;
                }
                Poll::Failed(_) => {
                    self.stop = Some((k.clone(), false));
                    self.run = None;
                }
                Poll::Cancelled => {
                    self.stop = Some((k.clone(), true));
                    self.run = None;
                }
            }
        }
    }

    fn job_view(&self) -> Option<crate::jobs::JobView> {
        self.run.as_ref().map(|(_, j)| j.view(&[], None))
    }

    fn view(&self) -> Option<Busy> {
        self.run.as_ref().map(|(_, j)| {
            let (done, total) = j.ctl.counts();
            Busy {
                title: j.title,
                fraction: j.fraction(),
                done,
                total,
            }
        })
    }
}

/// A slice or floor job in progress, for the window and the plan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Busy {
    pub title: &'static str,
    pub fraction: f32,
    pub done: u64,
    pub total: u64,
}

/// Points the plan and section backgrounds draw at most; 0 leaves sections without the scan.
/// Kept for the user between runs; `UNREAD` until first asked for.
static FLAT_POINTS: AtomicUsize = AtomicUsize::new(UNREAD);
const UNREAD: usize = usize::MAX;

fn flat_file() -> Option<std::path::PathBuf> {
    // tests neither read nor write the user's setting
    (!cfg!(test))
        .then(|| crate::gfx::data_dir())
        .flatten()
        .map(|d| d.join("scan_points.txt"))
}

pub fn flat_points() -> usize {
    let n = FLAT_POINTS.load(Ordering::Relaxed);
    if n != UNREAD {
        return n;
    }
    let n = flat_file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| t.trim().parse::<usize>().ok())
        .map_or(60_000, |n| n.min(SLICE_MAX));
    FLAT_POINTS.store(n, Ordering::Relaxed);
    n
}

pub fn set_flat_points(n: usize) {
    let n = n.min(SLICE_MAX);
    if n == flat_points() {
        return;
    }
    FLAT_POINTS.store(n, Ordering::Relaxed);
    if let Some(f) = flat_file() {
        // a setting that cannot be written still holds for this run
        let _ = std::fs::write(f, n.to_string());
    }
}

/// A section shows the scan from this far in front of its cut to this far behind it, m.
const SECTION_BAND: (f64, f64) = (-0.05, 0.1);

type SectionJob = Bg<(u64, [u64; 4]), Slice>;
/// One job per section view, the last asked at the end: open panes must not cancel each other,
/// and a moved line takes the place of its own job only.
type SectionJobs = Mutex<Vec<(i64, SectionJob)>>;
/// Section views whose slices are kept.
const SECTION_VIEWS: usize = 8;

#[cfg(not(test))]
fn section_jobs() -> &'static SectionJobs {
    static JOBS: SectionJobs = Mutex::new(Vec::new());
    &JOBS
}

#[cfg(test)]
fn section_jobs() -> &'static SectionJobs {
    thread_local! {
        static TEST_SECTIONS: &'static SectionJobs = Box::leak(Box::new(Mutex::new(Vec::new())));
    }
    TEST_SECTIONS.with(|j| *j)
}

/// `p` as a section along a→b sees it: distance along the line, height, depth past the cut.
fn section_coords(p: [f64; 3], a: V2, b: V2) -> [f64; 3] {
    let d = b - a;
    let u = d * (1.0 / d.len().max(1e-12));
    let r = v2(p[0], p[1]) - a;
    [r.dot(u), p[2], r.dot(v2(-u.y, u.x))]
}

/// The visible clouds cut by the section along a→b, in its drawing coordinates (s, z): `None`
/// with nothing to show and while the job that cuts it runs.
pub fn section_slice(view: i64, a: V2, b: V2) -> Option<Arc<Slice>> {
    let vis = visible();
    if vis.is_empty() || flat_points() == 0 {
        return None;
    }
    let line = [a.x, a.y, b.x, b.y].map(f64::to_bits);
    let key = (crate::pointcloud::rev(), line);
    let mut all = section_jobs().lock().unwrap_or_else(|e| e.into_inner());
    let mut job = match all.iter().position(|j| j.0 == view) {
        Some(i) => all.remove(i),
        None => (view, Bg::new()),
    };
    if all.len() >= SECTION_VIEWS {
        all.remove(0).1.cancel();
    }
    let found = job.1.get(key, "job.title.pointcloud_slice", move |ctl| {
        ctl.phase("pointcloud.phase.slice", 0.0, 1.0);
        let len = (b - a).len();
        let seen = counted(&vis, ctl)
            .map(|p| section_coords(p, a, b))
            .filter(|q| q[0] >= 0.0 && q[0] <= len);
        let s = Slice::new(seen, SECTION_BAND.0, SECTION_BAND.1, SLICE_CELL, SLICE_MAX);
        if ctl.is_cancelled() {
            return Err(CANCELLED.into());
        }
        Ok(s)
    });
    all.push(job);
    found.filter(|s| !s.pts.is_empty())
}

/// The section jobs, the ended ones taken in: a closed view never asks for its own again.
fn section_polled() -> std::sync::MutexGuard<'static, Vec<(i64, SectionJob)>> {
    let mut all = section_jobs().lock().unwrap_or_else(|e| e.into_inner());
    all.iter_mut().for_each(|j| j.1.poll());
    all
}

/// A section's slice is being cut.
pub fn section_busy() -> bool {
    // a cut taken in by this very call still asks for the frame that draws it
    let mut all = section_jobs().lock().unwrap_or_else(|e| e.into_inner());
    let mut busy = false;
    for j in all.iter_mut() {
        busy |= j.1.run.is_some();
        j.1.poll();
    }
    busy
}

type SliceKey = (u64, u64, u64);
type SliceJobs = Mutex<Bg<SliceKey, Slice>>;
type FloorJobs = Mutex<Bg<u64, Vec<f64>>>;

#[cfg(not(test))]
fn slice_jobs() -> &'static SliceJobs {
    static JOBS: SliceJobs = Mutex::new(Bg::new());
    &JOBS
}

#[cfg(not(test))]
fn floor_jobs() -> &'static FloorJobs {
    static JOBS: FloorJobs = Mutex::new(Bg::new());
    &JOBS
}

// unit tests run in parallel threads: each has its own jobs, as it has its own clouds
#[cfg(test)]
thread_local! {
    static TEST_SLICES: &'static SliceJobs = Box::leak(Box::new(Mutex::new(Bg::new())));
    static TEST_FLOORS: &'static FloorJobs = Box::leak(Box::new(Mutex::new(Bg::new())));
}

#[cfg(test)]
fn slice_jobs() -> &'static SliceJobs {
    TEST_SLICES.with(|j| *j)
}

#[cfg(test)]
fn floor_jobs() -> &'static FloorJobs {
    TEST_FLOORS.with(|j| *j)
}

/// Project points of `vis` counted into `ctl`; ends early once the job is cancelled.
fn counted<'a>(vis: &'a [Entry], ctl: &'a Progress) -> impl Iterator<Item = [f64; 3]> + 'a {
    ctl.set_total(vis.iter().map(|e| e.data.cloud.len() as u64).sum());
    let mut n = 0u64;
    vis.iter().flat_map(project_points).take_while(move |_| {
        n += 1;
        if n % 65_536 != 0 {
            return true;
        }
        ctl.set(n);
        !ctl.is_cancelled()
    })
}

/// Plan slice of the visible clouds between `z0` and `z1`: `None` with no visible cloud and
/// while the job that cuts it runs (`busy`).
pub fn slice(z0: f64, z1: f64) -> Option<Arc<Slice>> {
    let vis = visible();
    if vis.is_empty() {
        slice_jobs().lock().unwrap_or_else(|e| e.into_inner()).asked = None;
        return None;
    }
    let key = (crate::pointcloud::rev(), z0.to_bits(), z1.to_bits());
    let mut g = slice_jobs().lock().unwrap_or_else(|e| e.into_inner());
    g.get(key, "job.title.pointcloud_slice", move |ctl| {
        ctl.phase("pointcloud.phase.slice", 0.0, 1.0);
        let s = Slice::new(counted(&vis, ctl), z0, z1, SLICE_CELL, SLICE_MAX);
        if ctl.is_cancelled() {
            return Err(CANCELLED.into());
        }
        Ok(s)
    })
}

/// The slice or floor job running now, if any.
pub fn busy() -> Option<Busy> {
    let s = slice_jobs().lock().unwrap_or_else(|e| e.into_inner()).view();
    s.or_else(|| floor_jobs().lock().unwrap_or_else(|e| e.into_inner()).view())
        .or_else(|| section_polled().iter().find_map(|j| j.1.view()))
}

/// The slice or floor job under way with its stage, time and counts, as [`busy`] picks it.
pub fn busy_view() -> Option<crate::jobs::JobView> {
    let s = slice_jobs().lock().unwrap_or_else(|e| e.into_inner()).job_view();
    s.or_else(|| floor_jobs().lock().unwrap_or_else(|e| e.into_inner()).job_view())
        .or_else(|| section_jobs().lock().unwrap_or_else(|e| e.into_inner()).iter().find_map(|j| j.1.job_view()))
}

/// Stops the slice and floor jobs; they stay stopped until the clouds change or a retry.
pub fn cancel_busy() {
    cancel_slice();
    floor_jobs().lock().unwrap_or_else(|e| e.into_inner()).cancel();
    section_jobs().lock().unwrap_or_else(|e| e.into_inner()).iter_mut().for_each(|j| j.1.cancel());
}

/// Stops the slice job alone: the floor search goes on when slices are switched off.
pub fn cancel_slice() {
    slice_jobs().lock().unwrap_or_else(|e| e.into_inner()).cancel();
}

/// The slice the plan last asked for was cancelled.
pub fn slice_cancelled() -> bool {
    // only the plan asks for slices, so `asked` outlives the clouds while no plan is drawn
    !visible().is_empty() && slice_jobs().lock().unwrap_or_else(|e| e.into_inner()).cancelled()
}

/// The floor search of the clouds as they are now was cancelled.
pub fn floors_cancelled() -> bool {
    floor_jobs().lock().unwrap_or_else(|e| e.into_inner()).cancelled()
}

/// A section's slice was cancelled: its view shows no scan until a retry.
pub fn sections_cancelled() -> bool {
    !visible().is_empty()
        && flat_points() > 0
        && section_jobs().lock().unwrap_or_else(|e| e.into_inner()).iter().any(|j| j.1.cancelled())
}

/// Lets a stopped slice job start again.
pub fn retry_slice() {
    slice_jobs().lock().unwrap_or_else(|e| e.into_inner()).stop = None;
    section_jobs().lock().unwrap_or_else(|e| e.into_inner()).iter_mut().for_each(|j| j.1.stop = None);
}

/// Lets a stopped floor search start again.
pub fn retry_floors() {
    floor_jobs().lock().unwrap_or_else(|e| e.into_inner()).stop = None;
}

/// The slice the plan of the current level shows and snaps to; `None` when slices are off.
pub fn slice_for(ed: &Editor) -> Option<Arc<Slice>> {
    if !crate::pointcloud::slice_on() {
        return None;
    }
    let (z0, z1) = band(ed)?;
    slice(z0, z1).filter(|s| !s.pts.is_empty())
}

/// Plan snaps to the slice: a wall face fitted through the points near the cursor, else the
/// nearest point.
pub fn plan_snaps(s: &Slice, p: V2, r: f64) -> Vec<crate::snap::Snap> {
    use crate::snap::{Snap, SnapKind};
    match s.snap([p.x, p.y], r, FLAT) {
        Some(SliceSnap::Face { at, .. }) => vec![Snap {
            p: v2(at[0], at[1]),
            kind: SnapKind::WallFace,
        }],
        Some(SliceSnap::Point(q)) => vec![Snap {
            p: v2(q[0], q[1]),
            kind: SnapKind::Nearest,
        }],
        None => vec![],
    }
}

/// Plan points of the slice inside the view `[lo, hi]`, at most `max` of them, evenly picked.
pub fn slice_in_view(s: &Slice, lo: V2, hi: V2, max: usize) -> Vec<V2> {
    let inside: Vec<&[f64; 2]> = s
        .pts
        .iter()
        .filter(|p| p[0] >= lo.x && p[0] <= hi.x && p[1] >= lo.y && p[1] <= hi.y)
        .collect();
    let step = inside.len().div_ceil(max.max(1)).max(1);
    inside
        .into_iter()
        .step_by(step)
        .map(|p| v2(p[0], p[1]))
        .collect()
}

/// Heights of floors and ceilings in `vis` (project metres); `ctl` counts the points read.
pub fn floor_heights(vis: &[Entry], ctl: &Progress) -> Vec<f64> {
    analysis::floor_heights(counted(vis, ctl).map(|p| p[2]), 0.05, 0.03)
}

/// Heights of floors and ceilings in the visible clouds: `None` while its job runs.
pub fn floors() -> Option<Arc<Vec<f64>>> {
    let vis = visible();
    if vis.is_empty() {
        floor_jobs().lock().unwrap_or_else(|e| e.into_inner()).asked = None;
        return Some(Arc::new(vec![]));
    }
    let rev = crate::pointcloud::rev();
    let mut g = floor_jobs().lock().unwrap_or_else(|e| e.into_inner());
    g.get(rev, "job.title.pointcloud_floors", move |ctl| {
        ctl.phase("pointcloud.phase.floors", 0.0, 1.0);
        let f = floor_heights(&vis, ctl);
        if ctl.is_cancelled() {
            return Err(CANCELLED.into());
        }
        Ok(f)
    })
}

/// Floor heights off the UI thread (the assistant's worker): the ready ones, else read now.
pub fn floors_now() -> Arc<Vec<f64>> {
    let rev = crate::pointcloud::rev();
    {
        let g = floor_jobs().lock().unwrap_or_else(|e| e.into_inner());
        if let Some((k, f)) = &g.have {
            if *k == rev {
                return f.clone();
            }
        }
    }
    Arc::new(floor_heights(&visible(), &Progress::new()))
}

/// Floor heights no level is at yet (within 5 cm); `None` while they are being found.
pub fn new_floors(ed: &Editor) -> Option<Vec<f64>> {
    let lv = ed.levels();
    let f = floors()?;
    let out = f
        .iter()
        .copied()
        .filter(|z| !lv.iter().any(|l| (l.2 - z).abs() < 0.05))
        .collect();
    Some(out)
}

/// Triangles of the elements in `sels` (every element when empty) in project metres, and how
/// many elements gave some.
pub fn triangles(ed: &mut Editor, sels: &[Sel]) -> (Vec<[[f64; 3]; 3]>, usize) {
    let scene = ed.scene_all();
    // the scene is built from the current level; clouds are measured in project z
    let z0 = ed.elevation;
    let mut tris = vec![];
    let mut els = std::collections::HashSet::new();
    for m in &scene.meshes {
        let s = ed.sel_of_element(m.element);
        if !sels.is_empty() && !s.is_some_and(|s| sels.contains(&s)) {
            continue;
        }
        let p = |i: u32| {
            let v = m.positions[i as usize];
            [f64::from(v[0]), f64::from(v[1]), f64::from(v[2])]
        };
        let before = tris.len();
        tris.extend(m.triangles.iter().map(|t| [p(t[0]), p(t[1]), p(t[2])]));
        if tris.len() > before {
            els.insert(m.element);
        }
    }
    // repeated bodies (families, furniture): one mesh, placed many times
    for g in &scene.instanced {
        for i in g.inst.iter() {
            let s = ed.sel_of_element(i.element);
            if !sels.is_empty() && !s.is_some_and(|s| sels.contains(&s)) {
                continue;
            }
            let before = tris.len();
            placed_triangles(&g.proto, i.m, &mut tris);
            if tris.len() > before {
                els.insert(i.element);
            }
        }
    }
    for p in tris.iter_mut().flatten() {
        p[2] += z0;
    }
    (tris, els.len())
}

/// The triangles of `proto` placed by `m`; a mirrored placement turns the winding, so the
/// faces keep facing out.
fn placed_triangles(proto: &ddc_render::SceneMesh, m: ddc_render::glam::Mat4, out: &mut Vec<[[f64; 3]; 3]>) {
    let p = |k: u32| {
        let v = m.transform_point3(ddc_render::glam::Vec3::from(proto.positions[k as usize]));
        [f64::from(v.x), f64::from(v.y), f64::from(v.z)]
    };
    let flip = m.determinant() < 0.0;
    out.extend(proto.triangles.iter().map(|t| {
        if flip {
            [p(t[0]), p(t[2]), p(t[1])]
        } else {
            [p(t[0]), p(t[1]), p(t[2])]
        }
    }));
}

/// Signed distances of the points of `clouds` near the triangles, up to `reach` (positive in
/// front of a face); `step` reports (done, total) between chunks, false stops with `None`.
pub fn measure(
    tris: Vec<[[f64; 3]; 3]>,
    elements: usize,
    clouds: &[Entry],
    tol: f64,
    reach: f64,
    step: &mut dyn FnMut(u64, u64) -> bool,
) -> Option<Heat> {
    let reach = reach.max(tol).max(1e-3);
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for t in &tris {
        for p in t {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k] - reach);
                hi[k] = hi[k].max(p[k] + reach);
            }
        }
    }
    let mesh = Mesh::new(tris, reach);
    let total: usize = clouds.iter().map(|e| e.data.cloud.len()).sum();
    let stride = total.div_ceil(MEASURE_MAX).max(1);
    let mut done = 0u64;
    let mut per = vec![];
    let mut all = vec![];
    for e in clouds {
        let c = &e.data.cloud;
        let mut d = vec![f32::NAN; c.len()];
        for i in (0..c.len()).step_by(stride) {
            if done % 65_536 == 0 && !step(done, total.div_ceil(stride) as u64) {
                return None;
            }
            done += 1;
            let p = e.r.place(c.world(i));
            if (0..3).any(|k| p[k] < lo[k] || p[k] > hi[k]) || mesh.is_empty() {
                continue;
            }
            if let Some(v) = mesh.signed(p) {
                d[i] = v as f32;
                all.push(v as f32);
            }
        }
        per.push((e.data.clone(), Arc::new(d)));
    }
    Some(Heat {
        per,
        tol: tol as f32,
        max: reach as f32,
        stats: analysis::stats(&all, tol),
        elements,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pointcloud::{add, remove, Data};
    use ddc_io::pointcloud::{Cloud, PointCloudRef};

    use crate::pointcloud::TEST_LOCK as ONE;

    #[test]
    fn a_section_sees_the_scan_along_its_line_height_and_depth() {
        let (a, b) = (v2(1.0, 2.0), v2(1.0, 12.0));
        // along +Y the view looks along -X: a point at x 0.9 lies 0.1 m past the cut
        let q = section_coords([0.9, 5.0, 2.5], a, b);
        assert!((q[0] - 3.0).abs() < 1e-9 && (q[1] - 2.5).abs() < 1e-9 && (q[2] - 0.1).abs() < 1e-9, "{q:?}");
    }

    /// A wall face x = 0 (y 0..4, z 0..3) sampled every 5 cm, with `dx` added to x.
    fn wall(dx: f32) -> Entry {
        let mut c = Cloud::default();
        for j in 0..=80 {
            for k in 0..=60 {
                c.pos.push([dx, j as f32 * 0.05, k as f32 * 0.05]);
            }
        }
        Entry {
            r: PointCloudRef::new("wall.e57"),
            data: Arc::new(Data::new(c)),
        }
    }

    fn clear() {
        while !clouds().is_empty() {
            remove(0);
        }
        crate::pointcloud::set_heat(None);
        crate::pointcloud::set_slice_on(true);
    }

    /// Polls like the UI does, frame after frame, until the job's result is there.
    fn wait<T>(mut f: impl FnMut() -> Option<T>) -> T {
        let t = web_time::Instant::now();
        loop {
            if let Some(v) = f() {
                return v;
            }
            assert!(t.elapsed().as_secs() < 60, "the job never finished");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn the_level_slice_is_cached_and_follows_the_clouds() {
        let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        assert!(slice(1.0, 1.4).is_none(), "no cloud, no slice");
        add(wall(0.0));
        let a = wait(|| slice(1.0, 1.4));
        assert!(!a.pts.is_empty() && a.pts.iter().all(|p| p[0].abs() < 1e-9));
        assert!(Arc::ptr_eq(&a, &slice(1.0, 1.4).unwrap()), "cached");
        let mut r = clouds()[0].r.clone();
        r.offset = [2.0, 0.0, 0.0];
        crate::pointcloud::set_ref(0, r);
        let b = wait(|| slice(1.0, 1.4));
        assert!(
            b.pts.iter().all(|p| (p[0] - 2.0).abs() < 1e-6),
            "placement moves the slice"
        );
        let mut r = clouds()[0].r.clone();
        r.visible = false;
        crate::pointcloud::set_ref(0, r);
        assert!(slice(1.0, 1.4).is_none(), "a hidden cloud is not sliced");
        clear();
    }

    /// Tests run side by side: Esc in one test's app must not stop the slice another one waits for.
    #[test]
    fn esc_in_another_tests_app_leaves_this_slice_running() {
        let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        add(wall(0.0));
        assert!(slice(1.0, 1.4).is_none(), "only started");
        let took = std::thread::spawn(|| {
            let mut other = crate::layout_contract::app_in(ddc_ui::Lang::En);
            let ctx = egui::Context::default();
            let esc = egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            ctx.begin_pass(egui::RawInput {
                events: vec![esc],
                ..Default::default()
            });
            let took = crate::shell::tasks_ui::frame(&mut other, &ctx, false);
            let _ = ctx.end_pass();
            took
        })
        .join()
        .unwrap();
        assert!(!took, "Esc reached the job of another test");
        assert!(!wait(|| slice(1.0, 1.4)).pts.is_empty());
        clear();
    }

    #[test]
    fn a_cancelled_job_stays_stopped_until_retry_or_a_new_key() {
        let mut bg: Bg<u8, u8> = Bg::new();
        let slow = |ctl: &Arc<Progress>| {
            while !ctl.is_cancelled() {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            Err(CANCELLED.to_string())
        };
        assert!(bg.get(1, "job.title.pointcloud_slice", slow).is_none(), "only started");
        assert!(bg.view().is_some_and(|b| b.title == "job.title.pointcloud_slice"));
        bg.run.as_ref().unwrap().1.cancel();
        wait(|| {
            let _ = bg.get(1, "job.title.pointcloud_slice", |_| Ok(2));
            bg.view().is_none().then_some(())
        });
        assert!(
            bg.get(1, "job.title.pointcloud_slice", |_| Ok(2)).is_none() && bg.view().is_none(),
            "a cancelled key is not started again"
        );
        bg.stop = None;
        assert_eq!(*wait(|| bg.get(1, "job.title.pointcloud_slice", |_| Ok(2))), 2);
        assert_eq!(*wait(|| bg.get(2, "job.title.pointcloud_slice", |_| Ok(3))), 3);
    }

    /// Two section panes ask in turn every frame: each gets its own slice, and a cancelled one
    /// starts again on retry.
    #[test]
    fn two_sections_asked_in_turn_both_get_the_scan() {
        let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        add(wall(0.0));
        let cut = |y: f64| section_slice(y as i64, v2(-1.0, y), v2(1.0, y));
        let (a, b) = wait(|| {
            let (a, b) = (cut(1.0), cut(2.0));
            a.zip(b)
        });
        assert!(a.pts.iter().chain(&b.pts).all(|p| (p[0] - 1.0).abs() < 1e-9));
        assert!(Arc::ptr_eq(&a, &cut(1.0).unwrap()), "kept");
        assert!(cut(3.0).is_none() && section_busy());
        // the same view with its line moved: one job, not two
        assert!(section_slice(3, v2(-1.0, 3.5), v2(1.0, 3.5)).is_none());
        assert_eq!(section_jobs().lock().unwrap().len(), 3);
        crate::pointcloud::set_slice_on(false);
        cancel_busy();
        assert!(sections_cancelled(), "said with the plan slice off too");
        assert!(section_slice(3, v2(-1.0, 3.5), v2(1.0, 3.5)).is_none() && !section_busy(), "no restart by itself");
        crate::pointcloud::set_slice_on(true);
        retry_slice();
        assert!(!sections_cancelled());
        // a view closed while its cut runs is never asked again, and still ends
        assert!(section_slice(4, v2(-1.0, 0.5), v2(1.0, 0.5)).is_none());
        wait(|| (!section_busy()).then_some(()));
        wait(|| section_slice(3, v2(-1.0, 3.5), v2(1.0, 3.5)));
        clear();
    }

    #[test]
    fn a_cancelled_slice_says_so_and_starts_again_only_when_asked() {
        let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        add(wall(0.0));
        assert!(floors().is_none() && slice(1.0, 1.4).is_none(), "both only started");
        let _ = crate::jobs::take_end();
        cancel_busy();
        assert_eq!(crate::jobs::take_end().map(|e| e.ended), Some(crate::jobs::Ended::Cancelled), "the status bar");
        assert!(slice_cancelled() && floors_cancelled());
        assert!(slice(1.0, 1.4).is_none() && floors().is_none() && busy().is_none(), "no restart by itself");
        // another level and back
        wait(|| slice(2.0, 2.4));
        assert!(!slice_cancelled());
        assert!(slice(1.0, 1.4).is_none() && slice_cancelled() && busy().is_none());
        retry_slice();
        assert!(!wait(|| slice(1.0, 1.4)).pts.is_empty());
        retry_floors();
        wait(floors);
        assert!(!slice_cancelled() && !floors_cancelled());
        clear();
    }

    #[test]
    fn with_no_cloud_left_nothing_is_said_to_be_cancelled() {
        let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        add(wall(0.0));
        assert!(floors().is_none() && slice(1.0, 1.4).is_none(), "both only started");
        cancel_busy();
        wait(|| {
            let _ = (slice(1.0, 1.4), floors());
            (slice_cancelled() && floors_cancelled()).then_some(())
        });
        clear();
        assert!(!slice_cancelled(), "no plan drawn since");
        let _ = (slice(1.0, 1.4), floors());
        assert!(!slice_cancelled() && !floors_cancelled());
    }

    /// The checkbox switched off and on again before anyone polled the cancelled job.
    #[test]
    fn a_slice_switched_off_and_on_while_computed_comes() {
        let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        add(wall(0.0));
        assert!(slice(1.0, 1.4).is_none(), "only started");
        cancel_slice();
        assert!(busy().is_none(), "no task is left being cancelled");
        retry_slice();
        assert!(!wait(|| slice(1.0, 1.4)).pts.is_empty());
        clear();
    }

    #[test]
    fn plan_snaps_give_the_wall_face_then_nothing() {
        let s = Slice::new(
            project_points(&wall(0.0)).collect::<Vec<_>>().into_iter(),
            1.0,
            1.4,
            SLICE_CELL,
            SLICE_MAX,
        );
        let hits = plan_snaps(&s, v2(0.06, 2.013), 0.15);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].kind, crate::snap::SnapKind::WallFace);
        assert!(
            hits[0].p.x.abs() < 1e-6 && (hits[0].p.y - 2.013).abs() < 1e-6,
            "{:?}",
            hits[0].p
        );
        assert!(plan_snaps(&s, v2(1.0, 2.0), 0.15).is_empty());
        let few = slice_in_view(&s, v2(-1.0, -1.0), v2(1.0, 5.0), 10);
        assert!(!few.is_empty() && few.len() <= 10);
        assert!(slice_in_view(&s, v2(3.0, 3.0), v2(4.0, 4.0), 10).is_empty());
    }

    #[test]
    fn floors_come_from_the_visible_clouds() {
        let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        assert!(floors().unwrap().is_empty());
        let mut c = Cloud::default();
        for i in 0..40 {
            for j in 0..40 {
                c.pos.push([i as f32 * 0.1, j as f32 * 0.1, 0.0]);
                c.pos.push([i as f32 * 0.1, j as f32 * 0.1, 3.2]);
            }
        }
        add(Entry {
            r: PointCloudRef::new("f.las"),
            data: Arc::new(Data::new(c)),
        });
        let f = wait(floors);
        assert_eq!(f.len(), 2, "{f:?}");
        assert_eq!(*floors_now(), *f, "the worker gets the same heights");
        assert!(f[0].abs() < 1e-6 && (f[1] - 3.2).abs() < 1e-5);
        clear();
    }

    #[test]
    fn deviation_measures_points_near_the_elements_only() {
        let a = [0.0, 0.0, 0.0];
        let tris = vec![
            [a, [0.0, 4.0, 0.0], [0.0, 4.0, 3.0]],
            [a, [0.0, 4.0, 3.0], [0.0, 0.0, 3.0]],
        ];
        // a scan 1 cm off the face, and one 50 cm off (beyond the reach)
        let near = wall(0.01);
        let far = wall(0.5);
        let mut calls = 0;
        let h = measure(
            tris.clone(),
            1,
            &[near.clone(), far.clone()],
            TOL,
            REACH,
            &mut |_, _| {
                calls += 1;
                true
            },
        )
        .unwrap();
        assert!(calls > 0, "progress is reported");
        assert_eq!(h.stats.n, near.data.cloud.len());
        assert!(h.stats.mean_signed > 0.0, "the scan is in front of the face");
        assert_eq!(h.stats.within, h.stats.n);
        assert!((h.stats.max - 0.01).abs() < 1e-6 && h.elements == 1);
        assert!(
            h.per[1].1.iter().all(|d| d.is_nan()),
            "too far: not measured"
        );
        // cancelled
        assert!(measure(tris, 1, &[near], TOL, REACH, &mut |_, _| false).is_none());
    }

    /// A family body placed plain and mirrored: every face still looks out of the box, and a
    /// scan 1 cm outside each face of the mirrored copy reads +10 mm.
    #[test]
    fn a_mirrored_instance_keeps_its_faces_outward() {
        use ddc_render::glam::{vec3, Mat4};
        // unit cube, counter-clockwise seen from outside
        let mut proto = ddc_render::SceneMesh::default();
        for a in 0..3 {
            let (u, v) = ((a + 1) % 3, (a + 2) % 3);
            for side in [0.0f32, 1.0] {
                let b = proto.positions.len() as u32;
                for (du, dv) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
                    let mut q = [0.0f32; 3];
                    q[a] = side;
                    q[u] = du;
                    q[v] = dv;
                    proto.positions.push(q);
                }
                if side > 0.5 {
                    proto.triangles.extend([[b, b + 1, b + 2], [b, b + 2, b + 3]]);
                } else {
                    proto.triangles.extend([[b, b + 2, b + 1], [b, b + 3, b + 2]]);
                }
            }
        }
        let outward = |tris: &[[[f64; 3]; 3]], mid: [f64; 3]| {
            tris.iter().all(|t| {
                let a = [t[1][0] - t[0][0], t[1][1] - t[0][1], t[1][2] - t[0][2]];
                let b = [t[2][0] - t[0][0], t[2][1] - t[0][1], t[2][2] - t[0][2]];
                let n = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
                (0..3).map(|k| n[k] * ((t[0][k] + t[1][k] + t[2][k]) / 3.0 - mid[k])).sum::<f64>() > 0.0
            })
        };
        let mut plain = vec![];
        placed_triangles(&proto, Mat4::IDENTITY, &mut plain);
        assert_eq!(plain.len(), 12);
        assert!(outward(&plain, [0.5; 3]), "the test cube itself faces out");
        let mirror = Mat4::from_translation(vec3(5.0, 0.0, 0.0)) * Mat4::from_scale(vec3(-1.0, 1.0, 1.0));
        assert!(mirror.determinant() < 0.0);
        let mut mirrored = vec![];
        placed_triangles(&proto, mirror, &mut mirrored);
        // the mirrored cube spans x 4..5
        assert!(outward(&mirrored, [4.5, 0.5, 0.5]), "mirrored copy faces inward");

        let mut c = Cloud::default();
        // 1 cm outside the faces x 4 / x 5, y 0 / y 1, z 0 / z 1
        for (k, at) in [(0usize, 3.99f32), (0, 5.01), (1, -0.01), (1, 1.01), (2, -0.01), (2, 1.01)] {
            let mut q = [4.5f32, 0.5, 0.5];
            q[k] = at;
            c.pos.push(q);
        }
        let scan = Entry {
            r: PointCloudRef::new("mirror.e57"),
            data: Arc::new(Data::new(c)),
        };
        let h = measure(mirrored, 1, &[scan], 0.005, 0.05, &mut |_, _| true).unwrap();
        let dev = &h.per[0].1;
        assert_eq!(dev.len(), 6);
        assert!(dev.iter().all(|d| (f64::from(*d) - 0.01).abs() < 1e-4), "{dev:?}");
    }
}
