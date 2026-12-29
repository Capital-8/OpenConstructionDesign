// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Every way that brings a family into the project asks here first: its text is parsed and every
//! type built on a thread of its own, and only then the way goes on and writes, as one undo step.
//! A small family is ready within [`SHORT_WAIT`], so the way goes on in the same click and
//! nothing is shown; a heavy one is a task with its phase, count, time and Cancel. Until the
//! write the project is untouched. The browser has no threads: there the load builds as it writes.

use std::cell::RefCell;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, TryRecvError};

use ddc_model::{FamilyChecks, FamilyWrite, Model};
use web_time::Duration;

use crate::editor::Editor;
use crate::jobs::{JobView, Progress, Watch};

/// The click waits this long for a small family.
const SHORT_WAIT: Duration = Duration::from_millis(60);
/// A task that takes less is never shown.
pub(crate) const SHOWN_AFTER: f64 = 0.5;
/// Nested geometry needs room.
const STACK: usize = 64 << 20;

const STAGES: &[&str] = &["job.stage.start", "job.stage.kernel"];

/// What goes on when the checks end; `false`: they were stopped.
type Then = Box<dyn FnOnce(&mut Editor, bool)>;

struct Job {
    name: String,
    key: Vec<[u8; 32]>,
    watch: Watch,
    rx: Receiver<Result<(), String>>,
    /// In the order they were asked for; none for a family that is only in hand.
    then: Vec<Then>,
}

impl Job {
    fn runs(&self, key: &[[u8; 32]]) -> bool {
        self.key == key && !self.watch.ctl.is_cancelled()
    }
}

thread_local! {
    static JOBS: RefCell<Vec<Job>> = const { RefCell::new(vec![]) };
    /// Tests wait for the checks, so a click has its result at once; `Some` sets another wait.
    #[cfg(test)]
    pub(crate) static WAIT: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
    /// Tests: the next checks do not start before a message comes.
    #[cfg(test)]
    pub(crate) static HOLD: RefCell<Option<Receiver<()>>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Vec<Job>) -> R) -> R {
    JOBS.with(|j| f(&mut j.borrow_mut()))
}

#[cfg(not(test))]
fn short_wait() -> Duration {
    SHORT_WAIT
}

#[cfg(test)]
fn short_wait() -> Duration {
    WAIT.with(|w| w.get()).unwrap_or(SHORT_WAIT * 5000)
}

/// The builds that loading `def` as the new family `name` needs; none when the project has it.
pub fn new_family(m: &Model, name: &str, def: &str) -> Vec<FamilyChecks> {
    if !matches!(crate::fam_pick::present(m, name, def), Ok(None)) {
        return vec![];
    }
    m.family_checks(name, def, FamilyWrite::New).into_iter().collect()
}

/// `true`: the checks run on and `then` is called when they are done: the caller returns.
/// `false`: nothing to wait for, the caller goes on itself and `then` is dropped.
pub fn later(name: &str, checks: Vec<FamilyChecks>, then: impl FnOnce(&mut Editor) + 'static) -> bool {
    later_or(name, checks, move |ed, whole| {
        if whole {
            then(ed);
        }
    })
}

/// [`later`] for a write that names the `rows` (table, id) of the project: when one of them has
/// gone meanwhile, its id may belong to another element, so nothing is written and the status says why.
pub fn later_on(
    m: &Model,
    rows: &[(&str, i64)],
    name: &str,
    checks: Vec<FamilyChecks>,
    then: impl FnOnce(&mut Editor) + 'static,
) -> bool {
    if checks.is_empty() {
        return false;
    }
    // a row that is not there is refused by the write itself
    let rows: Vec<_> = rows.iter().filter_map(|&(t, id)| m.watch_row(t, id)).collect();
    let family = name.to_string();
    later(name, checks, move |ed| {
        if rows.iter().all(|r| ed.model.same_row(r)) {
            return then(ed);
        }
        let why = crate::tr("warn.gone", &[]);
        ed.status = Some(crate::tr("browser.family_load_failed", &[("name", &family), ("e", &why)]));
    })
}

/// [`later`]; `then` also hears of a stop (`false`).
pub fn later_or(name: &str, checks: Vec<FamilyChecks>, then: impl FnOnce(&mut Editor, bool) + 'static) -> bool {
    let Some(key) = begin(name, checks) else { return false };
    let wait = short_wait();
    with(|jobs| {
        let Some(at) = jobs.iter().position(|j| j.runs(&key)) else { return false };
        // a second click on a family already shown as a task does not wait again
        let wait = if jobs[at].watch.elapsed() < wait.as_secs_f64() { wait } else { Duration::ZERO };
        #[cfg(not(target_arch = "wasm32"))]
        let got = jobs[at].rx.recv_timeout(wait);
        // the page has no thread to wait for: an end that is there is taken, none is awaited
        #[cfg(target_arch = "wasm32")]
        let got = {
            let _ = wait;
            jobs[at].rx.try_recv().map_err(|_| RecvTimeoutError::Timeout)
        };
        match got {
            // clicks before this one wait for the same end: they go first
            Ok(Ok(())) if jobs[at].then.is_empty() => {
                jobs.remove(at);
                return false;
            }
            Ok(r) => {
                let (tx, rx) = channel();
                let _ = tx.send(r);
                jobs[at].rx = rx;
            }
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {}
        }
        jobs[at].then.push(Box::new(then));
        true
    })
}

/// A family taken in hand (armed, chosen for a tool) is checked while the person aims.
pub fn warm(ed: &Editor, name: &str, def: &str) {
    let checks = new_family(&ed.model, name, def);
    let Some(key) = begin(name, checks) else { return };
    // the family put down again needs no checks
    with(|jobs| {
        jobs.retain(|j| {
            let keep = j.key == key || !j.then.is_empty();
            if !keep {
                j.watch.ctl.cancel();
            }
            keep
        })
    });
}

/// Whether the family `name` is being checked: nothing of it is built in the window meanwhile.
pub fn pending(name: &str) -> bool {
    with(|jobs| jobs.iter().any(|j| j.name == name))
}

/// Starts the checks unless they run already; `None`: nothing to wait for.
fn begin(name: &str, checks: Vec<FamilyChecks>) -> Option<Vec<[u8; 32]>> {
    let checks: Vec<FamilyChecks> = checks.into_iter().filter(|c| !c.ready()).collect();
    if checks.is_empty() || crate::web_files::in_browser() {
        return None;
    }
    let key: Vec<[u8; 32]> = checks.iter().map(|c| c.key()).collect();
    if with(|jobs| jobs.iter().any(|j| j.runs(&key))) {
        return Some(key);
    }
    let ctl = Progress::new();
    ctl.phase(STAGES[0], 0.0, 0.02);
    let (tx, rx) = channel();
    let fail = tx.clone();
    let c = ctl.clone();
    #[cfg(test)]
    let hold = HOLD.with(|h| h.borrow_mut().take());
    let work = move || {
        #[cfg(test)]
        if let Some(h) = hold {
            let _ = h.recv();
        }
        let r = ddc_geom::cancel::scope(&c.token(), || run(&checks, &c));
        let _ = tx.send(r);
    };
    let spawned = crate::jobs::spawn_guarded_sized("family-load", Some(STACK), work, move |why| {
        let _ = fail.send(Err(why));
    });
    // no thread to be had: the load builds as it writes
    spawned.ok()?;
    let watch = Watch::new("cmd.mgr.load.short", ctl);
    with(|jobs| jobs.push(Job { name: name.to_string(), key: key.clone(), watch, rx, then: vec![] }));
    Some(key)
}

fn run(checks: &[FamilyChecks], ctl: &Progress) -> Result<(), String> {
    let of = checks.len() as f32;
    for (i, c) in checks.iter().enumerate() {
        let (lo, hi) = (0.02 + 0.98 * i as f32 / of, 0.02 + 0.98 * (i + 1) as f32 / of);
        let mut begun = false;
        c.run(&mut |done, total| {
            if !begun {
                ctl.phase(STAGES[1], lo, hi);
                ctl.set_total(total as u64);
                begun = true;
            }
            ctl.set(done as u64);
        })
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Once a frame: families whose checks ended are written, those stopped are let go.
pub fn poll(ctx: &egui::Context, ed: &mut Editor) {
    // the model is with another writer: the families wait for it
    if crate::ai::apply_job::away() {
        return;
    }
    if step(ed) {
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}

/// One look at every job; `true` while some still run.
pub(crate) fn step(ed: &mut Editor) -> bool {
    let mut ended = vec![];
    with(|jobs| {
        let mut i = 0;
        while i < jobs.len() {
            // a stop lets go at once, the thread ends by itself
            let end = match jobs[i].rx.try_recv() {
                _ if jobs[i].watch.ctl.is_cancelled() => Some(Ok(false)),
                Ok(Ok(())) => Some(Ok(true)),
                Ok(Err(why)) => Some(Err(why)),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err(crate::jobs::internal_error())),
            };
            match end {
                Some(e) => ended.push((jobs.remove(i), e)),
                None => i += 1,
            }
        }
    });
    // out of the borrow: what goes on may ask for the next family
    for (j, end) in ended {
        let whole = end == Ok(true);
        if !whole {
            ed.status = Some(match &end {
                Err(why) => crate::tr("browser.family_load_failed", &[("name", &j.name), ("e", why)]),
                _ => crate::tr("ux_library.load_cancelled", &[("file", &j.name)]),
            });
        }
        for t in j.then {
            t(ed, whole);
        }
    }
    with(|jobs| !jobs.is_empty())
}

/// The task for the status bar's list: the first job that takes long enough to be noticed.
pub fn view() -> Option<JobView> {
    with(|jobs| {
        let j = jobs.iter().find(|j| j.watch.elapsed() >= SHOWN_AFTER)?;
        Some(j.watch.view(STAGES, Some(j.name.clone())))
    })
}

/// Cancel of the task [`view`] shows.
pub fn cancel() {
    with(|jobs| {
        if let Some(j) = jobs.iter().find(|j| j.watch.elapsed() >= SHOWN_AFTER) {
            j.watch.ctl.cancel();
        }
    });
}

/// Another project: nothing asked for the old one is written into it.
pub(crate) fn on_model_reset(ed: &mut Editor) {
    for j in with(std::mem::take) {
        j.watch.ctl.cancel();
        for t in j.then {
            t(ed, false);
        }
    }
}

#[cfg(test)]
#[path = "family_load_tests.rs"]
pub(crate) mod tests;
