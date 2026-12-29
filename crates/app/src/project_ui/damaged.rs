// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A project file that cannot be read is no dead end: the copies kept for it are offered with
//! their dates, the newest usable one first. The damaged file is only read, never written.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use web_time::{SystemTime, UNIX_EPOCH};

use ddc_ui::theme::{layout, space};
use ddc_ui::Catalog;
use egui::{self, RichText};

use super::Notice;
use crate::jobs::{Job, Poll};
use crate::shell::recover_win;
use crate::shell::EditorApp;
use crate::ui_kit as kit;

/// A copy kept for the project.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Kept {
    pub path: PathBuf,
    pub at: SystemTime,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    Checking,
    Whole,
    Damaged,
    /// The person ended the check before this one was read.
    Stopped,
}

/// Reads one copy to its end off the UI thread; the flag ends it early.
type Check = Arc<dyn Fn(&Row, &Arc<AtomicBool>) -> bool + Send + Sync>;

#[derive(Clone, Debug)]
pub(super) struct Row {
    pub kept: Kept,
    /// An autosave snapshot, not a kept copy.
    pub snap: bool,
}

/// Everything found for the damaged file, newest first, and how far its check has come.
pub(super) struct Copies {
    rows: Vec<Row>,
    states: Arc<Mutex<Vec<State>>>,
    stop: Arc<AtomicBool>,
    job: Option<Job<()>>,
    check: Check,
}

impl Default for Copies {
    fn default() -> Self {
        Self::of(vec![], Arc::new(whole))
    }
}

impl Copies {
    fn of(mut rows: Vec<Row>, check: Check) -> Self {
        rows.sort_by(|a, b| b.kept.at.cmp(&a.kept.at));
        let states = Arc::new(Mutex::new(vec![State::Checking; rows.len()]));
        Self { rows, states, stop: Default::default(), job: None, check }
    }

    /// Reads the copies `which` one after another on a worker thread.
    fn start(&mut self, which: Vec<usize>) {
        self.stop = Default::default();
        let work: Vec<_> = which.into_iter().map(|i| (i, self.rows[i].clone())).collect();
        for (i, _) in &work {
            set(&self.states, *i, State::Checking);
        }
        let (states, stop, check) = (self.states.clone(), self.stop.clone(), self.check.clone());
        self.job = Some(Job::spawn("job.title.open", move |_| {
            for (i, row) in work {
                let ok = !stop.load(Ordering::Relaxed) && check(&row, &stop);
                if !ok && stop.load(Ordering::Relaxed) {
                    break;
                }
                set(&states, i, if ok { State::Whole } else { State::Damaged });
            }
            Ok(())
        }));
    }

    /// Whether the check still runs. What it left unread, also by a panic, counts as stopped.
    fn running(&mut self) -> bool {
        if self.job.as_mut().is_some_and(|j| !matches!(j.poll_finished(), Poll::Running)) {
            self.job = None;
            for s in self.states.lock().unwrap_or_else(PoisonError::into_inner).iter_mut() {
                if *s == State::Checking {
                    *s = State::Stopped;
                }
            }
        }
        self.job.is_some()
    }

    fn end(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    fn list(&self) -> Vec<(Row, State)> {
        let stopped = self.stop.load(Ordering::Relaxed);
        let states = self.states.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let shown = states.into_iter().map(|s| match s {
            State::Checking if stopped => State::Stopped,
            s => s,
        });
        self.rows.iter().cloned().zip(shown).collect()
    }

    /// Time of the newest whole one; before there is one, of the newest still to be read.
    fn newest(&self, snap: bool) -> Option<SystemTime> {
        let of: Vec<_> = self.list().into_iter().filter(|(r, _)| r.snap == snap).collect();
        let whole = of.iter().any(|(_, s)| *s == State::Whole);
        let may = |s: State| s == State::Whole || (s == State::Checking && !whole);
        of.iter().find(|(_, s)| may(*s)).map(|(r, _)| r.kept.at)
    }

    fn snap_in(&self, state: State) -> bool {
        self.list().iter().any(|(r, s)| r.snap && *s == state)
    }

    /// Paths of the damaged ones, kept copies before snapshots.
    fn bad(&self) -> Vec<PathBuf> {
        let mut v: Vec<Row> =
            self.list().into_iter().filter(|(_, s)| *s == State::Damaged).map(|(r, _)| r).collect();
        v.sort_by_key(|r| r.snap);
        v.into_iter().map(|r| r.kept.path).collect()
    }
}

fn set(states: &Mutex<Vec<State>>, i: usize, to: State) {
    if let Some(s) = states.lock().unwrap_or_else(PoisonError::into_inner).get_mut(i) {
        *s = to;
    }
}

impl Drop for Copies {
    fn drop(&mut self) {
        self.end();
    }
}

pub(super) struct Damaged {
    pub path: PathBuf,
    pub detail: String,
    /// The file is not there any more.
    pub missing: bool,
    /// The copy to open: the chosen one, else the newest that passed the check.
    pub prev: Option<Kept>,
    pub chosen: bool,
    /// Kept versions, `_ddc_backup/<name>.prev`, `.original`, `<name>.bak-v*` and the snapshots.
    pub copies: Copies,
    /// Newest usable autosave snapshot of this project and how many usable ones there are.
    pub snaps: Option<(SystemTime, usize)>,
    /// The snapshots for the recovery dialog, none checked in it.
    pub recover: Option<recover_win::Recover>,
    /// Save mark and drawing signature of the failed Open: edits made since still ask.
    pub since: Option<(crate::project::SaveMark, u64)>,
    /// Elements with a number that is infinite or not a number.
    pub affected: Vec<ddc_model::Affected>,
    /// The search for them, still running off the UI thread.
    pub scan: Option<super::repair::Scan>,
    /// The project is open already: only the repair is offered, no kept copies.
    pub opened: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    OpenPrev,
    Snapshots,
    ShowFolder,
    Repair,
    Close,
}

/// The time in a file name. One past the year 9999 puts the copy last; it is offered all the same.
fn time_of(ms: u64) -> SystemTime {
    const YEAR_9999: u64 = 253_402_300_799_999;
    UNIX_EPOCH + std::time::Duration::from_millis(if ms > YEAR_9999 { 0 } else { ms })
}

/// Copies that saves and format upgrades kept for `path`, newest first, not checked.
fn kept_copies(path: &Path) -> Vec<Kept> {
    let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return vec![];
    };
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let bak = dir.join(crate::save::job::BACKUP_DIR);
    let mut found = vec![bak.join(format!("{name}.prev")), bak.join(format!("{name}.original"))];
    let pre = format!("{name}.bak-v");
    if let Ok(rd) = std::fs::read_dir(dir) {
        found.extend(rd.flatten().map(|e| e.path()).filter(|p| {
            p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&pre))
        }));
    }
    let mut out: Vec<Kept> = found
        .into_iter()
        .filter(|p| p.is_file())
        .filter_map(|p| {
            let m = std::fs::metadata(&p).ok()?;
            Some(Kept { at: ddc_model::wtime::modified(&m).ok()?, bytes: m.len(), path: p })
        })
        .collect();
    // every save of a project keeps a version
    out.extend(ddc_model::versions::list(path).unwrap_or_default().into_iter().map(|v| Kept {
        at: time_of(u64::try_from(v.at_ms).unwrap_or(0)),
        bytes: v.bytes,
        path: v.path,
    }));
    // last: nobody can say when they were kept
    out.extend(ddc_model::versions::undated(path).into_iter().map(|(path, bytes)| Kept { at: UNIX_EPOCH, bytes, path }));
    out.sort_by(|a, b| b.at.cmp(&a.at));
    out
}

/// It reads as a project and passes the full check: a damaged copy is never offered as good.
fn whole(r: &Row, stop: &Arc<AtomicBool>) -> bool {
    (r.snap || ddc_model::probe_project(&r.kept.path).is_ok())
        && ddc_model::check_snapshot_until(&r.kept.path, stop).is_ok()
}

/// `path` was a project once: the file is empty or gone, or copies are kept for it. A cut write
/// or a sync client leaves such files, and they read as "not a project".
pub(super) fn was_project(d: &Damaged) -> bool {
    std::fs::metadata(&d.path).is_ok_and(|m| m.is_file() && m.len() == 0) || !d.copies.rows.is_empty()
}

/// What can stand in for the damaged `path`; `autosave` is the snapshot folder. Only lists:
/// reading a large copy takes long, so a worker checks them, the newest first.
pub(super) fn find(path: &Path, detail: String, autosave: Option<&Path>) -> Damaged {
    find_with(path, detail, autosave, Arc::new(whole))
}

fn find_with(path: &Path, detail: String, autosave: Option<&Path>, check: Check) -> Damaged {
    let recover = autosave.and_then(|d| recover_win::all_for(d, path));
    let mut rows: Vec<Row> = kept_copies(path).into_iter().map(|kept| Row { kept, snap: false }).collect();
    rows.extend(recover.iter().flat_map(|r| &r.snaps).map(|s| {
        let at = time_of(u64::try_from(s.ms).unwrap_or(0));
        Row { kept: Kept { path: s.path.clone(), at, bytes: s.bytes }, snap: true }
    }));
    let mut copies = Copies::of(rows, check);
    if !copies.rows.is_empty() {
        copies.start((0..copies.rows.len()).collect());
    }
    Damaged {
        path: path.to_path_buf(),
        detail,
        missing: !path.exists(),
        prev: None,
        chosen: false,
        copies,
        snaps: None,
        recover,
        since: None,
        affected: vec![],
        scan: super::repair::scan(path),
        opened: false,
    }
}

/// Moves what the check found into the dialog; whether it still runs.
fn take_checks(d: &mut Damaged) -> bool {
    let running = d.copies.running();
    let good: Vec<Row> =
        d.copies.list().into_iter().filter(|(_, s)| *s == State::Whole).map(|(r, _)| r).collect();
    if !d.chosen {
        d.prev = good.iter().find(|r| !r.snap).map(|r| r.kept.clone());
    }
    let snaps: Vec<_> = good.iter().filter(|r| r.snap).collect();
    d.snaps = snaps.first().map(|r| (r.kept.at, snaps.len()));
    running
}

/// Screenshots: three copies and a snapshot, being read (`checking`), the second whole (`good`)
/// or none (`bad`).
pub(crate) fn demo(a: &mut EditorApp, which: &str) {
    let path = PathBuf::from("C:/projects/storage_building_block_b.ddc");
    let row = |i: u64, snap| Row {
        kept: Kept {
            path: path.with_extension(format!("{i}")),
            at: SystemTime::now() - std::time::Duration::from_secs(5400 * (i + 1)),
            bytes: 48_000_000 - i * 1_700_000,
        },
        snap,
    };
    let (reading, good) = (which == "checking", which == "good");
    let check: Check = Arc::new(move |r, stop| {
        // the page has no thread to hold the check in "being read"
        #[cfg(not(target_arch = "wasm32"))]
        while reading && !stop.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        #[cfg(target_arch = "wasm32")]
        let _ = (reading, stop);
        good && r.kept.path.extension().is_some_and(|e| e == "1")
    });
    let mut copies = Copies::of(vec![row(0, false), row(1, false), row(2, false), row(3, true)], check);
    copies.start((0..4).collect());
    a.project_ui.notice = Some(Notice::Damaged(Damaged {
        path,
        detail: "file is not a database".into(),
        missing: false,
        prev: None,
        chosen: false,
        copies,
        snaps: None,
        recover: None,
        since: None,
        affected: vec![],
        scan: None,
        opened: false,
    }));
}

/// The dialog of the layout probe: every copy is there and checked.
#[cfg(test)]
pub(super) fn all_whole(copies: Vec<Kept>, snaps: Vec<Kept>) -> Copies {
    let of = |v: Vec<Kept>, snap| v.into_iter().map(move |kept| Row { kept, snap });
    let c = Copies::of(of(copies, false).chain(of(snaps, true)).collect(), Arc::new(|_, _| true));
    c.states.lock().unwrap().fill(State::Whole);
    c
}

#[cfg(test)]
pub(super) fn settle(d: &mut Damaged) {
    let end = web_time::Instant::now() + std::time::Duration::from_secs(60);
    while take_checks(d) {
        assert!(web_time::Instant::now() < end, "the check did not end");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Footer actions, the far-right (primary, Enter) first: the newest usable copy leads. One that
/// is still being checked has its button already, so the footer does not move under the mouse.
pub(super) fn actions(d: &Damaged) -> Vec<Act> {
    let (copy, snap) = (d.copies.newest(false), d.copies.newest(true));
    let mut v = match (copy, snap) {
        (Some(at), Some(s)) if s > at => vec![Act::Snapshots, Act::OpenPrev],
        (Some(_), Some(_)) => vec![Act::OpenPrev, Act::Snapshots],
        (Some(_), None) => vec![Act::OpenPrev],
        (None, Some(_)) => vec![Act::Snapshots],
        (None, None) => vec![],
    };
    // after a Cancel nobody read them: they can still be chosen there and are read then
    if snap.is_none() && d.copies.snap_in(State::Stopped) {
        v.push(Act::Snapshots);
    }
    // after the kept copies, which lose nothing
    if d.affected.iter().any(|a| a.removable) {
        v.push(Act::Repair);
    }
    v.push(Act::Close);
    v
}

/// The recovery dialog shows all snapshots at once, so it waits for the check of all of them.
fn ready(d: &Damaged, act: Act) -> bool {
    match act {
        Act::OpenPrev => d.prev.is_some(),
        Act::Snapshots => !d.copies.snap_in(State::Checking),
        _ => true,
    }
}

fn label(c: &Catalog, act: Act) -> String {
    c.t(match act {
        Act::OpenPrev => "project.damaged.open_prev",
        Act::Snapshots => "project.damaged.snaps",
        Act::ShowFolder => "xlsx_readonly.show_in_folder",
        Act::Repair => "project.repair.button",
        Act::Close => "project.damaged.close",
    })
}

/// Body lines: the cause, then each kept copy with its date.
pub(super) fn lines(c: &Catalog, d: &Damaged, ru: bool) -> Vec<String> {
    if d.opened {
        return super::repair::lines(c, &d.affected, true);
    }
    let detail = crate::ui_err::humanize(&d.detail, ru);
    // "The file was not changed" says nothing about a file that is gone
    let body = if d.missing { "project.open_failed.body" } else { "project.damaged.body" };
    let mut v = vec![c.tf(body, &[("detail", detail.as_str())])];
    if let Some(p) = &d.prev {
        // a version is named by its time and hash: the project's name says more
        let version = p.path.parent() == Some(ddc_model::versions::versions_dir(&d.path).as_path());
        let name = super::file_name(if version { &d.path } else { &p.path });
        let date = recover_win::fmt_time(p.at);
        v.push(c.tf("project.damaged.prev", &[("name", name.as_str()), ("date", date.as_str())]));
    }
    if let Some((at, n)) = d.snaps {
        let (date, n) = (recover_win::fmt_time(at), n.to_string());
        v.push(c.tf("project.damaged.snap", &[("date", date.as_str()), ("count", n.as_str())]));
    }
    if d.copies.rows.is_empty() {
        v.push(c.t("project.damaged.none"));
    }
    v.extend(super::repair::lines(c, &d.affected, false));
    v
}

/// Damaged copies are no offer, but nobody shall believe that there are none.
fn bad_line(c: &Catalog, d: &Damaged) -> Option<String> {
    let n = d.copies.bad().len();
    (n > 0).then(|| c.tf("project.damaged.bad", &[("count", n.to_string().as_str())]))
}

pub(super) fn window(a: &mut EditorApp, ctx: &egui::Context, mut d: Damaged) {
    super::repair::take_scan(&mut d);
    if d.scan.is_some() {
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    } else if d.opened && d.affected.is_empty() {
        return;
    }
    let running = take_checks(&mut d);
    let ru = a.sh.cat.lang == ddc_ui::Lang::Ru;
    let (c, th) = (&a.sh.cat, &a.sh.theme);
    if running {
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
    // a damaged copy is no offer and leaves the list
    let mut copies: Vec<_> = d.copies.list().into_iter().enumerate().collect();
    copies.retain(|(_, (r, s))| !r.snap && *s != State::Damaged);
    let (mut chosen, mut again, mut stop) = (None, None, false);
    let acts = actions(&d);
    let body = lines(c, &d, ru);
    let mut pick = None;
    let m = kit::modal_dialog("project.damaged", ctx, |ui| {
        ui.set_width(layout::DIALOG_FORM);
        let title = if d.opened {
            "project.repair.title"
        } else if !d.missing {
            "project.damaged.title"
        } else {
            "recover.file_missing"
        };
        kit::modal_title(ui, c.t(title));
        for l in &body {
            ui.label(RichText::new(l.as_str()).color(th.c("text.secondary")));
            ui.add_space(space::XS);
        }
        if !copies.is_empty() {
            let row_h = 2.0 * th.control_h(ddc_ui::theme::ControlSize::Medium);
            kit::scroll_list(ui, "damaged_copies", 4, row_h, |ui| {
                for (i, (Row { kept: k, .. }, state)) in &copies {
                    let on = d.prev.as_ref().is_some_and(|p| p.path == k.path);
                    let (date, size) = (recover_win::fmt_time(k.at), kit::fmt_size(c, k.bytes));
                    let about = match state {
                        State::Checking => format!("{size} \u{b7} {}", c.t("gen.checking")),
                        State::Stopped => format!("{size} \u{b7} {}", c.t("ms.never")),
                        State::Whole | State::Damaged => size,
                    };
                    if kit::banner::file_row(ui, th, on, &date, &about, &k.path.display().to_string()).clicked() {
                        match state {
                            State::Whole => chosen = Some(k.clone()),
                            // a stopped one is read after all
                            State::Stopped => again = Some(*i),
                            State::Checking | State::Damaged => {}
                        }
                    }
                }
            });
            ui.add_space(space::XS);
        }
        if running {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(c.t("gen.checking"));
                stop = kit::secondary_button(ui, c.t("job.cancel")).clicked();
            });
        }
        if d.scan.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(c.t("project.repair.checking"));
            });
        }
        if let Some(l) = bad_line(c, &d) {
            ui.label(RichText::new(l).color(th.c("text.secondary")));
            ui.add_space(space::XS);
        }
        // the folder holds the file and its kept copies: a way out without leaving the dialog
        if kit::secondary_button(ui, label(c, Act::ShowFolder)).clicked() {
            pick = Some(Act::ShowFolder);
        }
        kit::dialog_footer(ui, |ui| {
            for (i, act) in acts.iter().enumerate() {
                let text = label(c, *act);
                let wait = (!ready(&d, *act)).then(|| c.t("gen.checking"));
                let hit = if i == 0 {
                    kit::primary_action(ui, text, wait.as_deref())
                } else if *act == Act::Close {
                    kit::cancel_button(ui, text).clicked()
                } else {
                    let why = || wait.clone().unwrap_or_default();
                    crate::off_why::gate_text(ui, wait.is_none(), why, |ui| kit::secondary_button(ui, text).clicked()).inner
                };
                if hit {
                    pick = Some(*act);
                }
            }
        });
    });
    if chosen.is_some() {
        (d.prev, d.chosen) = (chosen, true);
    }
    if stop {
        d.copies.end();
    }
    if let (Some(i), false) = (again, running) {
        d.copies.start(vec![i]);
        ctx.request_repaint();
    }
    if pick.is_none() && m.should_close() {
        pick = Some(Act::Close);
    }
    match pick {
        None => a.project_ui.notice = Some(Notice::Damaged(d)),
        Some(act) => run(a, act, d),
    }
}

/// A kept copy or snapshot comes back bound to no file, so Save asks for a name: the damaged
/// file and its `.prev` are never replaced or rotated.
pub(super) fn run(a: &mut EditorApp, act: Act, d: Damaged) {
    match act {
        Act::Close => {}
        Act::OpenPrev => {
            if let Some(p) = d.prev {
                super::start_open(a, p.path, true);
                if let Some(super::Running::Open(j)) = a.project_ui.job.as_mut() {
                    // adopted unbound: Save never writes the copy or the damaged file
                    j.recovered_from = Some(d.path.clone());
                    // edits made while the failed Open ran were never asked about: Adopt asks
                    if let Some((mark, drawings)) = d.since {
                        j.mark = mark;
                        j.drawings = drawings;
                    }
                }
            }
        }
        Act::Snapshots => {
            let checked = d.copies.list();
            let state = |p: &Path| checked.iter().find(|(r, _)| r.kept.path == p).map(|(_, s)| *s);
            a.recover = d.recover.map(|mut r| {
                for s in &mut r.snaps {
                    match state(&s.path) {
                        Some(State::Whole) => {}
                        Some(State::Damaged) => s.damage = Some(recover_win::MALFORMED.into()),
                        _ => r.unread.paths.push(s.path.clone()),
                    }
                }
                let read = r.snaps.iter().position(|s| state(&s.path) == Some(State::Whole));
                r.pick = read.unwrap_or_else(|| recover_win::first_good(&r.snaps));
                r.damaged = true;
                r
            });
        }
        Act::Repair => match super::repair::pick(a, &d.path) {
            Some(dst) => super::repair::start(a, d.path, dst),
            None => a.project_ui.notice = Some(Notice::Damaged(d)),
        },
        Act::ShowFolder => {
            // a damaged copy may still be of use to a person or to support
            let bad = d.copies.bad();
            crate::shell::xlsx_head::show_in_folder(bad.first().unwrap_or(&d.path));
            a.project_ui.notice = Some(Notice::Damaged(d));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddc_ui::Lang;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ddc-dmg-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn project(path: &Path) {
        let mut ed = crate::editor::Editor::new_in_memory().unwrap();
        ed.save_project_as(path).unwrap();
    }

    #[test]
    fn a_damaged_file_with_a_prev_offers_it_first() {
        let d = scratch("prev");
        let file = d.join("a.ddc");
        std::fs::write(&file, b"not a database").unwrap();
        let bak = d.join(crate::save::job::BACKUP_DIR);
        std::fs::create_dir_all(&bak).unwrap();
        project(&bak.join("a.ddc.prev"));
        let before = std::fs::read(&file).unwrap();
        let dm = found(&file, None);
        assert_eq!(dm.prev.as_ref().map(|k| k.path.clone()), Some(bak.join("a.ddc.prev")));
        assert_eq!(actions(&dm), vec![Act::OpenPrev, Act::Close]);
        for lang in [Lang::En, Lang::Ru] {
            let c = Catalog::new(lang);
            let l = lines(&c, &dm, lang == Lang::Ru);
            assert_eq!(l.len(), 2, "cause and the copy");
            let date = recover_win::fmt_time(dm.prev.as_ref().unwrap().at);
            assert!(l[1].contains("a.ddc.prev") && l[1].contains(&date), "{}", l[1]);
            assert_ne!(label(&c, Act::OpenPrev), "project.damaged.open_prev");
        }
        assert_eq!(std::fs::read(&file).unwrap(), before, "the damaged file is not touched");
        let _ = std::fs::remove_dir_all(&d);
    }

    fn found(file: &Path, autosave: Option<&Path>) -> Damaged {
        let mut dm = find(file, "file is not a database".into(), autosave);
        settle(&mut dm);
        dm
    }

    fn good(d: &Damaged) -> Vec<PathBuf> {
        d.copies.list().into_iter().filter(|(_, s)| *s == State::Whole).map(|(r, _)| r.kept.path).collect()
    }

    /// A project saved twice and then damaged: its kept versions are offered, a damaged one is
    /// passed over.
    #[test]
    fn the_newest_whole_version_of_a_damaged_project_is_offered() {
        use ddc_model::versions::{self, Keep};
        let d = scratch("versions");
        let file = d.join("a.ddc");
        let mut ed = crate::editor::Editor::new_in_memory().unwrap();
        ed.save_project_as(&file).unwrap();
        let now = 1_800_000_000_000;
        let first = versions::record(&file, now, &Keep::default()).unwrap().added.unwrap();
        ed.model.add_level("second", 30.0).unwrap();
        ed.save_project_as(&file).unwrap();
        let second = versions::record(&file, now + 1000, &Keep::default()).unwrap().added.unwrap();
        std::fs::write(&file, b"not a database").unwrap();
        let dm = found(&file, None);
        assert_eq!(dm.prev.as_ref().map(|k| &k.path), Some(&second.path));
        assert_eq!(good(&dm), [second.path.clone(), first.path.clone()], "newest first");
        let all = &dm.copies.rows;
        assert!(all[0].kept.at > all[1].kept.at && all.iter().all(|r| r.kept.bytes > 0));
        assert_eq!(actions(&dm), vec![Act::OpenPrev, Act::Close]);
        let l = lines(&Catalog::new(Lang::En), &dm, false);
        assert!(l[1].contains("a.ddc"), "{}", l[1]);
        std::fs::write(&second.path, b"junk").unwrap();
        let dm = found(&file, None);
        assert_eq!(dm.prev.as_ref().map(|k| &k.path), Some(&first.path));
        assert_eq!(good(&dm), [first.path], "no damaged copy");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn without_a_prev_there_is_no_open_prev() {
        let d = scratch("none");
        let file = d.join("a.ddc");
        std::fs::write(&file, b"not a database").unwrap();
        // a .prev that is damaged too is no offer
        let bak = d.join(crate::save::job::BACKUP_DIR);
        std::fs::create_dir_all(&bak).unwrap();
        std::fs::write(bak.join("a.ddc.prev"), b"junk").unwrap();
        let dm = found(&file, Some(&d.join("auto")));
        assert!(dm.prev.is_none());
        assert_eq!(actions(&dm), vec![Act::Close]);
        let c = Catalog::new(Lang::En);
        let none = c.t("project.damaged.none");
        assert!(!lines(&c, &dm, false).contains(&none), "there is one, though damaged");
        assert!(bad_line(&c, &dm).is_some_and(|l| l.contains('1')));
        assert_eq!(dm.copies.bad(), [bak.join("a.ddc.prev")], "the folder button shows it");
        std::fs::remove_file(bak.join("a.ddc.prev")).unwrap();
        let dm = found(&file, Some(&d.join("auto")));
        assert_eq!(lines(&c, &dm, false).last(), Some(&none));
        assert_eq!(bad_line(&c, &dm), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_newer_snapshot_leads_over_an_older_prev() {
        let d = scratch("snap");
        let auto = d.join("auto");
        let file = d.join("a.ddc");
        let bak = d.join(crate::save::job::BACKUP_DIR);
        std::fs::create_dir_all(&bak).unwrap();
        project(&bak.join("a.ddc.prev"));
        std::fs::write(&file, b"not a database").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let m = ddc_model::Model::open(":memory:").unwrap();
        m.autosave_as(&auto.join(recover_win::autosave_name(Some(&file))), 3).unwrap();
        let dm = found(&file, Some(&auto));
        assert_eq!(dm.snaps.map(|s| s.1), Some(1), "older than the damaged file still counts");
        assert_eq!(actions(&dm), vec![Act::Snapshots, Act::OpenPrev, Act::Close]);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Two copies whose check waits for the test: the window goes on painting, says "checking"
    /// per copy and offers the newest one as soon as it passed.
    #[test]
    fn the_window_paints_while_a_slow_check_runs() {
        use crate::layout_contract as lc;
        let d = scratch("slow");
        let file = d.join("a.ddc");
        std::fs::write(&file, b"not a database").unwrap();
        let bak = d.join(crate::save::job::BACKUP_DIR);
        std::fs::create_dir_all(&bak).unwrap();
        for ext in ["prev", "original"] {
            std::fs::write(bak.join(format!("a.ddc.{ext}")), b"large").unwrap();
        }
        let (go, wait) = std::sync::mpsc::channel::<bool>();
        let wait = Mutex::new(wait);
        let ui = std::thread::current().id();
        let slow: Check = Arc::new(move |_, _| {
            assert_ne!(std::thread::current().id(), ui, "off the UI thread");
            wait.lock().unwrap().recv().unwrap_or(false)
        });
        let mut a = lc::app_in(Lang::En);
        a.project_ui.notice = Some(Notice::Damaged(find_with(&file, "x".into(), None, slow)));
        let (ctx, mut th) = lc::driven_ctx();
        let id = egui::Id::new(("ddc.modal", "project.damaged"));
        let c = Catalog::new(Lang::En);
        let mut paint = |a: &mut EditorApp| {
            lc::pass(&ctx, &mut th, id, vec![], &mut |ctx| {
                if let Some(Notice::Damaged(d)) = a.project_ui.notice.take() {
                    window(a, ctx, d);
                }
            });
            let Some(Notice::Damaged(d)) = &a.project_ui.notice else { panic!("the dialog stays") };
            let states: Vec<State> = d.copies.list().into_iter().map(|(_, s)| s).collect();
            (states, d.prev.clone(), actions(d), ready(d, Act::OpenPrev))
        };
        for _ in 0..20 {
            let (states, prev, acts, open) = paint(&mut a);
            assert_eq!(states, [State::Checking; 2]);
            assert!(prev.is_none() && !open, "nothing unchecked is offered");
            assert_eq!(acts, [Act::OpenPrev, Act::Close], "the footer does not move later");
        }
        go.send(true).unwrap();
        let end = web_time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            let (states, prev, _, open) = paint(&mut a);
            if states[0] == State::Whole && open {
                assert_eq!(states[1], State::Checking, "the older one is still read");
                assert!(prev.is_some());
                break;
            }
            assert!(web_time::Instant::now() < end, "the first copy never passed");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let Some(Notice::Damaged(d1)) = &a.project_ui.notice else { panic!() };
        let l = lines(&c, d1, false);
        assert!(!l.contains(&c.t("project.damaged.none")), "{l:?}");
        drop(go);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Cancel keeps the list and what passed; a stopped copy can be read after all. Closing the
    /// dialog ends the check too.
    #[test]
    fn cancel_and_close_end_the_check() {
        let d = scratch("stop");
        let file = d.join("a.ddc");
        std::fs::write(&file, b"not a database").unwrap();
        let bak = d.join(crate::save::job::BACKUP_DIR);
        std::fs::create_dir_all(&bak).unwrap();
        std::fs::write(bak.join("a.ddc.prev"), b"large").unwrap();
        // told at the start of a check and at its end
        let (tell, told) = std::sync::mpsc::channel::<()>();
        let tell = Mutex::new(tell);
        let until_stopped: Check = Arc::new(move |_, stop| {
            let _ = tell.lock().unwrap().send(());
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            let _ = tell.lock().unwrap().send(());
            false
        });
        let mut dm = find_with(&file, "x".into(), None, until_stopped);
        let limit = std::time::Duration::from_secs(60);
        told.recv_timeout(limit).expect("the check starts");
        assert!(take_checks(&mut dm));
        dm.copies.end();
        assert_eq!(dm.copies.list()[0].1, State::Stopped, "said at once");
        settle(&mut dm);
        told.recv_timeout(limit).expect("Cancel ends the check");
        assert_eq!(dm.copies.list()[0].1, State::Stopped, "stopped is not damaged");
        assert!(dm.prev.is_none());
        assert_eq!(actions(&dm), [Act::Close]);
        dm.copies.start(vec![0]);
        told.recv_timeout(limit).expect("the check starts again");
        assert!(take_checks(&mut dm), "read again");
        drop(dm);
        told.recv_timeout(limit).expect("closing ends the check");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_kept_version_with_an_absurd_time_in_its_name_is_still_listed() {
        let d = scratch("absurd");
        let file = d.join("a.ddc");
        std::fs::write(&file, b"not a database").unwrap();
        let mut ed = crate::editor::Editor::new_in_memory().unwrap();
        ed.save_project_as(&d.join("b.ddc")).unwrap();
        let kept = ddc_model::versions::record(&d.join("b.ddc"), 1, &Default::default()).unwrap().added.unwrap();
        let odd = d.join(crate::save::job::BACKUP_DIR).join("a.ddc.versions").join(format!("{}.ddc", i64::MAX));
        std::fs::create_dir_all(odd.parent().unwrap()).unwrap();
        std::fs::copy(&kept.path, &odd).unwrap();
        let dm = found(&file, None);
        assert_eq!(dm.prev.map(|k| k.path), Some(odd));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Snapshots nobody read because of a Cancel stay on offer, marked as not checked.
    #[test]
    fn snapshots_left_unread_stay_in_the_recovery_dialog() {
        let (d, mut a) = (scratch("unread"), crate::layout_contract::app_in(Lang::En));
        let (auto, file) = (d.join("auto"), d.join("a.ddc"));
        std::fs::write(&file, b"not a database").unwrap();
        let m = ddc_model::Model::open(":memory:").unwrap();
        m.autosave_as(&auto.join(recover_win::autosave_name(Some(&file))), 3).unwrap();
        let mut dm = find_with(&file, "x".into(), Some(&auto), Arc::new(|_, stop| {
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            false
        }));
        assert!(!ready(&dm, Act::Snapshots), "while they are read");
        dm.copies.end();
        settle(&mut dm);
        assert_eq!(actions(&dm), [Act::Snapshots, Act::Close]);
        assert!(ready(&dm, Act::Snapshots));
        run(&mut a, Act::Snapshots, dm);
        let r = a.recover.take().expect("the recovery dialog");
        assert_eq!(r.snaps.len(), 1);
        assert_eq!(r.unread.paths, [r.snaps[0].path.clone()]);
        let _ = std::fs::remove_dir_all(&d);
    }
}
