// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Autosave of a page without a host: copies of the unsaved project in this browser's own storage,
//! offered back after a reload or a crash. Nothing leaves the computer. A hosted page keeps its
//! drafts by itself (tools/web/entry.js), the desktop has `shell/recover_win.rs`.

use std::time::Duration;

use ddc_ui::i18n::Catalog;
use web_time::Instant;

use crate::shell::EditorApp;
use crate::ui_kit as kit;

#[cfg(all(feature = "web", target_arch = "wasm32"))]
pub mod idb;

/// Time between two copies while edits go on, and the quiet time before one is taken: taking the
/// bytes holds the page for a moment, which must not fall into a drag or a series of clicks.
pub const EVERY: Duration = Duration::from_secs(20);
pub const QUIET: Duration = Duration::from_millis(1500);
/// Edits that never pause are copied at least this often.
pub const LONGEST: Duration = Duration::from_secs(60);
/// Complete copies of one page's work that stay.
pub const GENERATIONS: usize = 2;
/// Copies nobody asked for go after this long.
pub const MAX_AGE_MS: f64 = 30.0 * 24.0 * 3600.0 * 1000.0;

/// One complete copy. `session` names the page that wrote it, `at` is its time (ms since 1970).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Head {
    pub v: u32,
    pub session: String,
    pub at: f64,
    pub parts: u32,
    pub bytes: u64,
    /// Local time as the person reads it.
    pub when: String,
    pub name: Option<String>,
}

/// Never raise it: pages of 2.1.4 and 2.1.5 may still be open or cached, and they delete a copy
/// whose head has another number. A new optional field does not need it, they skip what they do not know.
pub const VERSION: u32 = 1;

/// The copies this page can read among the heads `texts`, and the sessions of those it cannot,
/// written by a newer page: they stay stored and the person is told.
pub fn readable<'a>(texts: impl IntoIterator<Item = &'a str>) -> (Vec<Head>, Vec<String>) {
    #[derive(Default, serde::Deserialize)]
    #[serde(default)]
    struct Any {
        v: Option<u32>,
        session: String,
    }
    let (mut own, mut newer) = (vec![], vec![]);
    for t in texts {
        let any: Any = serde_json::from_str(t).unwrap_or_default();
        match serde_json::from_str::<Head>(t) {
            Ok(h) if h.v == VERSION => own.push(h),
            _ if any.v.is_none_or(|v| v > VERSION) => newer.push(any.session),
            _ => {}
        }
    }
    (own, newer)
}

/// Copies among the part keys `parts` that have no head among `heads` (every key there is, also of
/// copies this page cannot read): they were cut short.
pub fn headless<'a>(parts: impl IntoIterator<Item = &'a str>, heads: &[String]) -> Vec<String> {
    let of = |p: &str, h: &str| p.strip_prefix(h).is_some_and(|rest| rest.starts_with('/'));
    let mut cut: Vec<String> = parts
        .into_iter()
        .filter(|p| !heads.iter().any(|h| of(p, h)))
        .filter_map(|p| Some(p.rsplit_once('/')?.0.to_owned()))
        .collect();
    cut.dedup();
    cut
}

impl Head {
    /// Key of this copy; its parts are `<key>/<n>`.
    pub fn key(&self) -> String {
        format!("{}/{:015.0}", self.session, self.at)
    }
}

/// What the keys of the copies of `h`'s page start with.
fn own(h: &Head) -> String {
    format!("{}/", h.session)
}

/// Why no copy could be kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Full,
    Refused,
}

/// What the storage answered.
pub enum Event {
    /// Copies of pages that are gone, newest first; may come a second time.
    Found(Vec<Head>),
    /// The storage holds a copy only a newer page can read.
    Newer,
    /// The copy of revision `.0` is complete, or why not.
    Kept(u64, Result<String, Why>),
    /// The copy that was asked for; `None`: it cannot be read.
    Opened(Option<Vec<u8>>),
}

/// The storage, as the editor uses it: every call returns at once, answers come as [`Event`]s.
pub trait Store {
    fn find(&self);
    /// Writes a copy and drops this page's copies beyond [`GENERATIONS`].
    fn keep(&self, rev: u64, name: Option<String>, bytes: &[u8]);
    fn open(&self, h: &Head);
    /// Drops the copies whose key starts with `prefix`; `None`: this page's own. Copies another open
    /// page may still count on stay and are only not offered again.
    fn forget(&self, prefix: Option<&str>);
    fn events(&self) -> Vec<Event>;
}

/// The last-copy state of one page.
pub struct Keep {
    store: Box<dyn Store>,
    started: bool,
    /// The page has put in its own first model, and the person chose the kept work.
    loaded: bool,
    resumed: bool,
    /// Asked the storage for earlier work; no copy is written before the answer.
    ready: bool,
    offers: Vec<Head>,
    opening: bool,
    /// The session whose copy was opened: it goes once this page has its own.
    opened: Option<String>,
    /// Sessions with a copy this page could not open, though it is not damaged: that copy stays.
    refused: Vec<String>,
    /// A damaged copy as it was stored, until the person has answered.
    damaged: Option<(Head, Vec<u8>)>,
    newer_told: bool,
    /// The revision being written.
    writing: Option<u64>,
    /// The revision of the last complete copy and its time.
    kept: Option<(u64, String)>,
    trouble: Option<Why>,
    /// The revision of the last attempt: one that failed is repeated only after another edit.
    tried: Option<u64>,
    seen: u64,
    edited_at: Instant,
    last_at: Option<Instant>,
    first_unkept: Option<Instant>,
}

impl Keep {
    pub fn new(store: Box<dyn Store>) -> Self {
        store.find();
        Keep {
            store,
            started: false,
            loaded: false,
            resumed: false,
            ready: false,
            offers: vec![],
            opening: false,
            opened: None,
            refused: vec![],
            damaged: None,
            newer_told: false,
            writing: None,
            kept: None,
            trouble: None,
            tried: None,
            seen: 0,
            edited_at: Instant::now(),
            last_at: None,
            first_unkept: None,
        }
    }

    /// The last copy holds everything up to revision `rev`.
    pub fn holds(&self, rev: u64) -> bool {
        self.kept.as_ref().is_some_and(|k| k.0 == rev)
    }

    /// The page brings a model. Its first one may arrive after the person opened the kept work
    /// (a slow download): that one stays out.
    pub fn admits_load(&mut self) -> bool {
        std::mem::replace(&mut self.loaded, true) || !self.resumed
    }

    /// A copy is complete or on its way: a reload has something to offer.
    pub fn will_offer(&self) -> bool {
        self.kept.is_some() || self.writing.is_some()
    }

    /// There is a copy a reload would offer.
    pub fn any(&self) -> bool {
        self.kept.is_some()
    }

    /// Text key and time for the status bar; the flag marks trouble.
    pub fn label(&self) -> (&'static str, Option<&str>, bool) {
        match (&self.trouble, &self.writing, &self.kept) {
            (Some(_), _, _) => ("autosave.failed", None, true),
            (None, Some(_), _) => ("autosave.saving", None, false),
            (None, None, Some(k)) => ("autosave.saved_at", Some(&k.1), false),
            (None, None, None) => ("autosave.idle", None, false),
        }
    }

    /// Time until a copy is due; `None`: nothing to copy now.
    fn wait(&self, rev: u64, now: Instant) -> Option<Duration> {
        if !self.ready || !self.offers.is_empty() || self.damaged.is_some() || self.writing.is_some() || self.tried == Some(rev) {
            return None;
        }
        let left = |from: Instant, d: Duration| d.saturating_sub(now.saturating_duration_since(from));
        let quiet = left(self.edited_at, QUIET).max(self.last_at.map_or(Duration::ZERO, |t| left(t, EVERY)));
        Some(self.first_unkept.map_or(quiet, |t| quiet.min(left(t, LONGEST))))
    }
}

/// Every frame of a page that keeps its work itself.
pub fn tick(a: &mut EditorApp, ctx: &egui::Context) {
    let Some(mut k) = a.web_keep.take() else { return };
    if !std::mem::replace(&mut k.started, true) {
        // the empty project or the example a page starts with is nobody's work yet
        let m = a.ed.save_mark();
        a.ed.draft_saved(m);
    }
    answers(a, &mut k);
    offer(a, &mut k, ctx);
    let rev = a.ed.revision;
    if !a.ed.is_dirty() {
        // the work is in a file now, or undone: no copy is needed
        if k.kept.take().is_some() {
            k.store.forget(None);
        }
        if let Some(old) = k.opened.take() {
            k.store.forget(Some(&old));
        }
        (k.seen, k.first_unkept, k.tried, k.trouble) = (rev, None, None, None);
    } else {
        let now = Instant::now();
        if k.seen != rev {
            (k.seen, k.edited_at) = (rev, now);
            k.first_unkept.get_or_insert(now);
        }
        let held = ctx.input(|i| i.pointer.any_down()) || ctx.dragged_id().is_some();
        match k.wait(rev, now) {
            Some(d) if d.is_zero() && !held => {
                write(a, &mut k);
                ctx.request_repaint_after(EVERY);
            }
            Some(d) => ctx.request_repaint_after(d.max(Duration::from_millis(250))),
            None => {}
        }
    }
    a.web_keep = Some(k);
}

/// The page is being hidden or left: what is not copied yet goes now, without the quiet time.
pub fn now(a: &mut EditorApp) {
    let Some(mut k) = a.web_keep.take() else { return };
    if k.wait(a.ed.revision, Instant::now()).is_some() && a.ed.is_dirty() {
        write(a, &mut k);
    }
    a.web_keep = Some(k);
}

fn write(a: &mut EditorApp, k: &mut Keep) {
    if a.ed.model.query_only() || crate::ai::apply_job::away() {
        return;
    }
    (k.last_at, k.first_unkept) = (Some(Instant::now()), None);
    // the copy carries the placed drawings; without them it is still most of the work
    if let Err(e) = crate::drawing::store::persist(a) {
        a.ed.status = Some(e);
    }
    let (rev, name) = (a.ed.revision, a.ed.project_name());
    k.tried = Some(rev);
    let done = a.ed.model.with_file_bytes(|b| k.store.keep(rev, name, b));
    match done {
        Ok(()) => k.writing = Some(rev),
        // a write is open: the same state is tried again after the usual time
        Err(_) => k.tried = None,
    }
}

fn answers(a: &mut EditorApp, k: &mut Keep) {
    for e in k.store.events() {
        match e {
            Event::Found(v) if !k.ready => (k.ready, k.offers) = (true, v),
            // found late: not over work that has begun here, the next page offers it
            Event::Found(v) => {
                if !a.ed.is_dirty() && k.offers.is_empty() && !k.opening {
                    k.offers = v;
                }
            }
            Event::Newer => {
                if !std::mem::replace(&mut k.newer_told, true) {
                    let text = a.sh.cat.t("web_keep.newer");
                    a.sh.toasts.push(ddc_ui::notify::Level::Warning, text, None);
                }
            }
            Event::Kept(rev, r) => {
                k.writing = None;
                match r {
                    Ok(when) => {
                        (k.kept, k.trouble) = (Some((rev, when)), None);
                        if let Some(old) = k.opened.take() {
                            k.store.forget(Some(&old));
                        }
                    }
                    Err(why) => {
                        // said once; the status bar keeps showing it
                        if k.trouble.replace(why) != Some(why) {
                            let key = if why == Why::Full { "web_keep.full" } else { "web_keep.refused" };
                            let text = a.sh.cat.t(key);
                            a.sh.toasts.push(ddc_ui::notify::Level::Warning, text, None);
                        }
                    }
                }
            }
            Event::Opened(_) if k.offers.is_empty() => k.opening = false,
            Event::Opened(bytes) => {
                k.opening = false;
                let read = bytes.as_deref().map(ddc_model::Model::project_from_bytes);
                let damaged = matches!(read, Some(Err(ddc_model::Error::Corrupt(_))));
                let newer = matches!(read, Some(Err(ddc_model::Error::NewerVersion { .. })));
                let shown = read.and_then(Result::ok).is_some_and(|m| a.ed.replace_model(m).is_ok());
                if shown {
                    crate::project_ui::after_swap(a);
                    // the swap drops the file's name: a later Save would suggest another one
                    if let Some(n) = &k.offers[0].name {
                        a.ed.set_host_name(n);
                    }
                    a.ed.mark_unsaved();
                    let h = &k.offers[0];
                    k.opened = (!k.refused.contains(&h.session)).then(|| own(h));
                    k.offers.clear();
                } else {
                    // the copy before it may be whole; a damaged one may go, but only the person says
                    // so, and a newer version of the page or a later visit can open any other
                    let bad = k.offers.remove(0);
                    if let Some(raw) = bytes.filter(|_| damaged) {
                        k.damaged = Some((bad, raw));
                        continue;
                    }
                    k.refused.push(bad.session);
                    let text = a.sh.cat.t(if newer { "web_keep.newer" } else { "web_keep.damaged" });
                    a.sh.toasts.push(ddc_ui::notify::Level::Error, text, None);
                }
            }
        }
    }
}

/// "Your work of 14:32 is here": Open or Discard; nothing is written before the answer.
fn offer(a: &mut EditorApp, k: &mut Keep, ctx: &egui::Context) {
    if let Some((h, raw)) = k.damaged.take() {
        match ask_damaged(&a.sh.cat, &h, ctx) {
            // nobody can tell whether the file arrived: the stored copy stays as well
            Some(true) => match crate::web_files::download(&raw_name(&h), &raw) {
                Ok(()) => k.refused.push(h.session),
                Err(e) => {
                    a.sh.toasts.push(ddc_ui::notify::Level::Error, e, None);
                    k.damaged = Some((h, raw));
                }
            },
            Some(false) => k.store.forget(Some(&h.key())),
            None => k.damaged = Some((h, raw)),
        }
        return;
    }
    let Some(h) = k.offers.first().cloned() else { return };
    // a view-only page could not go on with it
    if k.opening || a.ed.model.query_only() {
        return;
    }
    match ask(&a.sh.cat, &h, ctx) {
        Some(true) => {
            (k.opening, k.resumed) = (true, true);
            k.store.open(&h);
        }
        Some(false) => {
            if k.refused.contains(&h.session) {
                // the answer is about this copy, not about the one that could not be opened
                k.store.forget(Some(&h.key()));
                k.offers.remove(0);
            } else {
                k.store.forget(Some(&own(&h)));
                k.offers.retain(|o| o.session != h.session);
            }
        }
        None => {}
    }
}

/// The question itself: `true` opens the copy `h`, `false` discards it.
pub(crate) fn ask(c: &Catalog, h: &Head, ctx: &egui::Context) -> Option<bool> {
    let (mut open, mut discard) = (false, false);
    // Esc and a click beside it decide nothing: one of them would throw the work away
    kit::modal_dialog("web_keep", ctx, |ui| {
        ui.set_width(ddc_ui::theme::layout::DIALOG_TOOL);
        kit::modal_title(ui, c.t("web_keep.title"));
        ui.label(c.tf("web_keep.body", &[("time", &h.when)]));
        if let Some(n) = &h.name {
            ui.label(egui::RichText::new(n).strong());
        }
        kit::dialog_footer(ui, |ui| {
            open = kit::primary_action(ui, c.t("web_keep.open"), None);
            discard = kit::confirm_danger_button(ui, c.t("web_keep.discard"), true).clicked();
        });
    });
    (open || discard).then_some(open)
}

/// File name for the damaged copy `h`; not the project's own, which may lie in the same folder.
fn raw_name(h: &Head) -> String {
    let stem = h.name.as_deref().map_or("project", |n| n.strip_suffix(".ddc").unwrap_or(n));
    format!("{stem}-damaged.ddc")
}

/// The copy `h` is damaged: `true` downloads it as it is, `false` discards it.
pub(crate) fn ask_damaged(c: &Catalog, h: &Head, ctx: &egui::Context) -> Option<bool> {
    let (mut get, mut discard) = (false, false);
    kit::modal_dialog("web_keep_damaged", ctx, |ui| {
        ui.set_width(ddc_ui::theme::layout::DIALOG_TOOL);
        kit::modal_title(ui, c.t("web_keep.damaged"));
        ui.label(c.tf("web_keep.raw", &[("time", &h.when)]));
        if let Some(n) = &h.name {
            ui.label(egui::RichText::new(n).strong());
        }
        kit::dialog_footer(ui, |ui| {
            get = kit::primary_action(ui, c.t("complib.card.download"), None);
            discard = kit::confirm_danger_button(ui, c.t("web_keep.discard"), true).clicked();
        });
    });
    (get || discard).then_some(get)
}

#[cfg(test)]
pub(crate) fn sample() -> Head {
    Head { v: VERSION, session: "old".into(), at: 1.0, parts: 1, bytes: 1, when: "14:32".into(), name: None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddc_geom::v2;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Default)]
    struct Log {
        kept: Vec<(u64, Vec<u8>)>,
        forgot: Vec<Option<String>>,
        opened: Vec<String>,
        events: Vec<Event>,
    }

    struct Fake(Rc<RefCell<Log>>);

    impl Store for Fake {
        fn find(&self) {}
        fn keep(&self, rev: u64, _: Option<String>, bytes: &[u8]) {
            self.0.borrow_mut().kept.push((rev, bytes.to_vec()));
        }
        fn open(&self, h: &Head) {
            self.0.borrow_mut().opened.push(h.key());
        }
        fn forget(&self, p: Option<&str>) {
            self.0.borrow_mut().forgot.push(p.map(str::to_owned));
        }
        fn events(&self) -> Vec<Event> {
            std::mem::take(&mut self.0.borrow_mut().events)
        }
    }

    fn app(found: Vec<Head>) -> (EditorApp, Rc<RefCell<Log>>) {
        let ed = crate::editor::Editor::start_project().unwrap();
        let mut a = EditorApp::new(ed, None, "test".into());
        let log = Rc::new(RefCell::new(Log::default()));
        a.web_keep = Some(Keep::new(Box::new(Fake(log.clone()))));
        log.borrow_mut().events.push(Event::Found(found));
        (a, log)
    }

    fn wall(a: &mut EditorApp, y: f64) {
        a.ed.commit_walls(vec![(v2(0.0, y), v2(5.0, y))]);
    }

    fn frame(a: &mut EditorApp, keys: Vec<egui::Event>) {
        let ctx = a_ctx();
        let input = egui::RawInput { events: keys, ..Default::default() };
        let _ = ctx.run(input, |c| tick(a, c));
    }

    thread_local!(static CTX: egui::Context = {
        let ctx = egui::Context::default();
        ddc_ui::theme::install_fonts(&ctx);
        ctx
    });
    fn a_ctx() -> egui::Context {
        CTX.with(Clone::clone)
    }

    /// As if the last edit and the last copy were `d` ago.
    fn ago(a: &mut EditorApp, d: Duration) {
        let k = a.web_keep.as_mut().unwrap();
        let back = |t: Instant| t.checked_sub(d).unwrap();
        k.edited_at = back(k.edited_at);
        k.last_at = k.last_at.map(back);
        k.first_unkept = k.first_unkept.map(back);
    }

    fn answer(log: &Rc<RefCell<Log>>, r: Result<String, Why>) {
        let rev = log.borrow().kept.last().unwrap().0;
        log.borrow_mut().events.push(Event::Kept(rev, r));
    }

    fn texts(s: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match s {
            egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            _ => {}
        }
    }

    /// The person clicks the button with the text `key`.
    fn click(a: &mut EditorApp, key: &str) {
        let (ctx, label) = (egui::Context::default(), a.sh.cat.t(key));
        ddc_ui::theme::install_fonts(&ctx);
        let mut go = |events: Vec<egui::Event>| {
            let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0)));
            let out = ctx.run(egui::RawInput { screen_rect, events, ..Default::default() }, |c| tick(a, c));
            let mut all = vec![];
            out.shapes.iter().for_each(|s| texts(&s.shape, &mut all));
            all
        };
        for _ in 0..3 {
            go(vec![]);
        }
        let shown = go(vec![]);
        let at = shown.iter().find(|t| t.0 == label).unwrap_or_else(|| panic!("no {label}: {shown:?}")).1.center();
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        go(vec![egui::Event::PointerMoved(at)]);
        go(vec![press(true)]);
        go(vec![press(false)]);
    }

    fn head(session: &str, at: f64) -> Head {
        Head { session: session.into(), at, ..sample() }
    }

    #[test]
    fn a_copy_waits_for_a_quiet_moment_and_goes_once_per_state() {
        let (mut a, log) = app(vec![]);
        ago(&mut a, LONGEST);
        frame(&mut a, vec![]);
        assert!(log.borrow().kept.is_empty(), "nothing was edited");
        wall(&mut a, 0.0);
        frame(&mut a, vec![]);
        assert!(log.borrow().kept.is_empty(), "the edit is a moment old");
        ago(&mut a, QUIET);
        frame(&mut a, vec![]);
        assert_eq!(log.borrow().kept.len(), 1);
        let m = ddc_model::Model::from_bytes(&log.borrow().kept[0].1).unwrap();
        let walls = crate::headless_file::counts(&m).into_iter().find(|c| c.0.to_string() == "wall").map(|c| c.1 as usize);
        assert_eq!(walls, Some(1), "the copy holds the wall");
        assert_eq!(a.autosave_label().0, a.sh.cat.t("autosave.saving"));
        answer(&log, Ok("14:32".into()));
        ago(&mut a, LONGEST);
        frame(&mut a, vec![]);
        assert!(a.web_keep.as_ref().unwrap().holds(a.ed.revision));
        assert!(a.autosave_label().0.contains("14:32"));
        ago(&mut a, LONGEST);
        frame(&mut a, vec![]);
        assert_eq!(log.borrow().kept.len(), 1, "the same state is not written again");
        wall(&mut a, 1.0);
        ago(&mut a, QUIET);
        frame(&mut a, vec![]);
        ago(&mut a, EVERY);
        frame(&mut a, vec![]);
        assert_eq!(log.borrow().kept.len(), 2);
    }

    #[test]
    fn a_page_put_away_is_copied_without_the_wait() {
        let (mut a, log) = app(vec![]);
        frame(&mut a, vec![]);
        now(&mut a);
        assert!(log.borrow().kept.is_empty(), "nothing to copy");
        wall(&mut a, 0.0);
        now(&mut a);
        now(&mut a);
        assert_eq!(log.borrow().kept.len(), 1);
    }

    #[test]
    fn a_storage_that_takes_nothing_is_said_once_and_not_tried_every_frame() {
        for (why, key) in [(Why::Full, "web_keep.full"), (Why::Refused, "web_keep.refused")] {
            let (mut a, log) = app(vec![]);
            frame(&mut a, vec![]);
            let want = a.sh.cat.t(key);
            for n in 1..=2 {
                wall(&mut a, f64::from(n));
                now(&mut a);
                assert_eq!(log.borrow().kept.len(), n as usize, "another edit tries again");
                answer(&log, Err(why));
                for _ in 0..3 {
                    frame(&mut a, vec![]);
                    ago(&mut a, LONGEST);
                }
                assert_eq!(log.borrow().kept.len(), n as usize, "the same state does not");
            }
            assert_eq!(a.sh.toasts.live.iter().filter(|t| t.text == want).count(), 1);
            assert_eq!(a.autosave_label(), (a.sh.cat.t("autosave.failed"), true));
            assert!(!a.web_keep.as_ref().unwrap().holds(a.ed.revision), "leaving still asks");
        }
    }

    #[test]
    fn work_in_a_file_needs_no_copy() {
        let (mut a, log) = app(vec![]);
        frame(&mut a, vec![]);
        wall(&mut a, 0.0);
        now(&mut a);
        answer(&log, Ok("14:32".into()));
        frame(&mut a, vec![]);
        assert!(log.borrow().forgot.is_empty());
        a.ed.undo();
        frame(&mut a, vec![]);
        frame(&mut a, vec![]);
        assert!(!a.ed.is_dirty());
        assert_eq!(log.borrow().forgot, [None], "dropped once");
    }

    #[test]
    fn work_found_late_is_offered_only_before_the_first_edit() {
        for edited in [false, true] {
            let (mut a, log) = app(vec![]);
            frame(&mut a, vec![]);
            if edited {
                wall(&mut a, 0.0);
            }
            log.borrow_mut().events.push(Event::Found(vec![head("crashed", 1.0)]));
            frame(&mut a, vec![]);
            assert_eq!(a.web_keep.as_ref().unwrap().offers.is_empty(), edited);
        }
    }

    #[test]
    fn opened_work_keeps_its_file_name() {
        let (mut a, log) = app(vec![Head { name: Some("House.ddc".into()), ..head("old", 1.0) }]);
        let bytes = crate::editor::Editor::start_project().unwrap().model.to_bytes().unwrap();
        frame(&mut a, vec![]);
        a.web_keep.as_mut().unwrap().opening = true;
        log.borrow_mut().events.push(Event::Opened(Some(bytes)));
        frame(&mut a, vec![]);
        assert_eq!(a.ed.project_name().as_deref(), Some("House.ddc"));
    }

    #[test]
    fn earlier_work_is_offered_and_opened() {
        let (mut a, log) = app(vec![head("old", 2.0), head("old", 1.0)]);
        let mut kept = crate::editor::Editor::start_project().unwrap();
        kept.commit_walls(vec![(v2(0.0, 0.0), v2(5.0, 0.0)), (v2(0.0, 1.0), v2(5.0, 1.0))]);
        let bytes = kept.model.to_bytes().unwrap();
        frame(&mut a, vec![]);
        frame(&mut a, vec![]);
        let enter = egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        };
        frame(&mut a, vec![enter]);
        assert_eq!(log.borrow().opened, [head("old", 2.0).key()], "Enter opens the newest");
        let k = a.web_keep.as_mut().unwrap();
        assert_eq!((k.admits_load(), k.admits_load()), (false, true), "the page's own sample comes too late");
        log.borrow_mut().events.push(Event::Opened(Some(b"cut".to_vec())));
        frame(&mut a, vec![]);
        assert!(log.borrow().forgot.is_empty(), "a broken copy goes only when the person says so");
        click(&mut a, "web_keep.discard");
        assert_eq!(log.borrow().forgot, [Some(head("old", 2.0).key())], "a broken copy goes, the one before stays");
        assert_eq!(a.web_keep.as_ref().unwrap().offers.len(), 1);
        a.web_keep.as_mut().unwrap().opening = true;
        log.borrow_mut().events.push(Event::Opened(Some(bytes)));
        frame(&mut a, vec![]);
        assert_eq!(a.ed.walls.len(), 2);
        assert!(a.ed.is_dirty(), "the work is still in no file");
        assert_eq!(log.borrow().forgot.len(), 1, "its copy stays until this page has its own");
        now(&mut a);
        answer(&log, Ok("14:40".into()));
        frame(&mut a, vec![]);
        assert_eq!(log.borrow().forgot.last().unwrap().as_deref(), Some("old/"));
    }

    /// Going back to an older page, or a kept old one, must not cost the work of a newer one.
    #[test]
    fn a_copy_of_a_newer_version_is_refused_and_stays() {
        let next = ddc_model::SCHEMA_VERSION + 1;
        // the second one says this version may read it: an edit here could still empty what it holds
        for reader in [next, ddc_model::SCHEMA_VERSION] {
            newer_copy(next, reader);
        }
    }

    fn newer_copy(next: i64, reader: i64) {
        let (mut a, log) = app(vec![head("old", 2.0), head("old", 1.0)]);
        let mut ed = crate::editor::Editor::start_project().unwrap();
        let whole = ed.model.with_file_bytes(<[u8]>::to_vec).unwrap();
        let claim = format!(
            "INSERT OR REPLACE INTO meta(key, value) VALUES ('schema_version', {next}), ('min_reader', {reader}), ('min_reader_for', {next})"
        );
        ed.model.sql().execute_batch(&claim).unwrap();
        let newer = ed.model.with_file_bytes(<[u8]>::to_vec).unwrap();
        frame(&mut a, vec![]);
        a.web_keep.as_mut().unwrap().opening = true;
        log.borrow_mut().events.push(Event::Opened(Some(newer)));
        frame(&mut a, vec![]);
        assert!(log.borrow().forgot.is_empty(), "nothing is deleted");
        assert_eq!(a.web_keep.as_ref().unwrap().offers, [head("old", 1.0)], "the one before is offered");
        let want = a.sh.cat.t("web_keep.newer");
        assert_eq!(a.sh.toasts.live.iter().filter(|t| t.text == want).count(), 1);
        // the one before is opened and this page gets a copy of its own: the refused one still stays
        a.web_keep.as_mut().unwrap().opening = true;
        log.borrow_mut().events.push(Event::Opened(Some(whole)));
        frame(&mut a, vec![]);
        now(&mut a);
        answer(&log, Ok("14:40".into()));
        frame(&mut a, vec![]);
        assert!(a.web_keep.as_ref().unwrap().any(), "this page has its own copy");
        assert!(log.borrow().forgot.is_empty(), "the refused copy goes with nobody else's");
    }

    /// The bytes may be all that is left of the work: they are handed over before anything goes.
    #[test]
    fn a_damaged_copy_can_be_downloaded_and_stays() {
        let (mut a, log) = app(vec![Head { name: Some("House.ddc".into()), ..head("old", 2.0) }, head("old", 1.0)]);
        frame(&mut a, vec![]);
        a.web_keep.as_mut().unwrap().opening = true;
        log.borrow_mut().events.push(Event::Opened(Some(b"cut".to_vec())));
        crate::web_files::play(true);
        crate::web_files::downloaded();
        click(&mut a, "complib.card.download");
        let got = crate::web_files::downloaded();
        crate::web_files::play(false);
        assert_eq!(got, [("House-damaged.ddc".to_string(), b"cut".to_vec())], "byte for byte, once");
        assert!(log.borrow().forgot.is_empty(), "the stored copy stays");
        let k = a.web_keep.as_ref().unwrap();
        assert!(k.damaged.is_none(), "asked once");
        assert_eq!(k.offers, [head("old", 1.0)], "the one before is offered");
        click(&mut a, "web_keep.discard");
        assert_eq!(log.borrow().forgot, [Some(head("old", 1.0).key())], "only the one that was asked about");
    }

    #[test]
    fn a_head_of_a_newer_page_is_kept_and_said() {
        let own = serde_json::to_string(&head("mine", 1.0)).unwrap();
        let newer = r#"{"v":2,"session":"next","shape":"other"}"#;
        let (heads, left) = readable([own.as_str(), newer, "no json"]);
        assert_eq!(heads, [head("mine", 1.0)]);
        assert_eq!(left, ["next", ""]);
        let keys = [head("mine", 1.0).key(), "next/7".to_string()];
        let mine = format!("{}/000000", keys[0]);
        let parts = [mine.as_str(), "next/7/000000", "next/7/more/000000", "cut/5/000000", "cut/5/000001", "next/70/000000"];
        assert_eq!(headless(parts, &keys), ["cut/5", "next/70"], "only what has no head at all");

        let (mut a, log) = app(vec![]);
        for _ in 0..2 {
            log.borrow_mut().events.push(Event::Newer);
            frame(&mut a, vec![]);
        }
        let want = a.sh.cat.t("web_keep.newer");
        assert_eq!(a.sh.toasts.live.iter().filter(|t| t.text == want).count(), 1, "said once");
    }

    #[test]
    fn the_version_of_a_head_is_not_raised() {
        assert_eq!(
            VERSION, 1,
            "pages of 2.1.4 and 2.1.5 delete copies whose head has another number: unsaved work would \
             be lost in an older tab or a cached page. Add an optional field to Head instead"
        );
    }
}
