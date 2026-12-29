// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A linked session of the editor: open a `.ddclink`, hold the project lock, publish the open
//! model as a revision (contract `ddc-erp-link/1`). No window code here; `panel` drives it
//! from background jobs, the tests drive it directly.
//!
//! Files live in a work folder per project, `<data dir>/erp/<host_port>/<project id>/`:
//! `link.json` (where the ERP is; no token, no key), models opened or generated from the ERP,
//! and `revs/` with the packages this editor published or the parent data it fetched. The
//! token is only in the OS key store; the context's AI block is only in memory.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ddc_link::{Action, Context, ErpUrl, Keeper, LinkError, Linked, LockState, RevisionView, TokenStore};
use serde_json::{json, Value};

use super::publish::{self, PublishArgs};
use crate::jobs::Progress;
use super::{gen, package};

/// Why a step failed; `Link` keeps the variant so the window can say what to do.
#[derive(Debug)]
pub enum Fail {
    Link(LinkError),
    Generate(String),
    Publish(String),
    Io(String),
    /// A file could not be written; the old one is whole.
    Disk(String),
    /// The revision (its number) is a converter model wrapped by the ERP: nothing to open or diff against.
    Imported(u32),
    /// The user pressed Cancel: nothing was kept (no half-written revision or model).
    Cancelled,
    /// The file is not the project this link was made for.
    WrongProject,
    /// No connection at upload: the package (its revision id) waits in the queue for the next send.
    Queued(String),
    /// A queued package was built on a revision that is no longer the newest one in the ERP.
    QueueConflict(String),
    /// The ERP refuses a queued package for good: the file stays, the next send goes on without it.
    QueueRefused(LinkError),
    /// The last send may still be on its way into the ERP.
    Storing,
    /// The ERP already has this state of the project (its answer was lost): nothing was sent.
    Already(Box<RevisionView>),
}

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fail::Link(e) => e.fmt(f),
            Fail::Generate(m) | Fail::Publish(m) | Fail::Io(m) | Fail::Disk(m) => f.write_str(m),
            Fail::Cancelled => f.write_str("cancelled"),
            Fail::WrongProject => f.write_str("not the project this link was made for"),
            Fail::Imported(n) => write!(f, "revision {n} is an imported model: the editor cannot build on it"),
            Fail::Queued(r) => write!(f, "no connection: revision {r} waits to be sent"),
            Fail::QueueRefused(e) => write!(f, "the queued revision was refused: {e}"),
            Fail::Storing => f.write_str("the ERP may still be storing the last revision"),
            Fail::QueueConflict(r) => write!(f, "queued revision {r} was built on an older revision"),
            Fail::Already(v) => write!(f, "revision {} already holds this state", v.number),
        }
    }
}

impl From<LinkError> for Fail {
    fn from(e: LinkError) -> Self {
        Fail::Link(e)
    }
}

fn io(p: &Path, e: std::io::Error) -> Fail {
    Fail::Io(format!("{}: {e}", p.display()))
}

/// Writes a file of the work folder; on any failure the old one stays whole.
fn put(p: &Path, bytes: &[u8]) -> Result<(), Fail> {
    ddc_io::fsutil::replace_durably_bytes(p, bytes).map_err(|e| Fail::Disk(format!("{}: {e}", p.display())))
}

/// The work folder of one ERP project.
pub fn work_dir(base: &Path, erp: &ErpUrl, project_id: &str) -> PathBuf {
    let host: String = erp.authority.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
    base.join("erp").join(host).join(project_id)
}

/// What the lock looks like to the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LockView {
    Mine,
    HeldBy(String),
    Lost,
    /// Read-only role: no lock is taken.
    ReadOnly,
    Stopped(Vec<u32>),
    Unauthorized,
    Released,
}

/// Who has the project lock after asking for it.
pub enum Asked {
    Mine(ddc_link::Lock),
    Held(String),
}

/// Asks for the project lock. Network only: the caller gives the answer to [`Session::locked`].
pub fn ask_lock(client: &ddc_link::Client, project_id: &str) -> Result<Asked, Fail> {
    match client.take_lock(project_id) {
        Ok(l) => Ok(Asked::Mine(l)),
        Err(LinkError::LockHeld { held_by, .. }) => Ok(Asked::Held(held_by)),
        Err(e) => Err(e.into()),
    }
}

pub struct Session {
    pub linked: Linked,
    pub ctx: Context,
    pub work: PathBuf,
    keeper: Option<Keeper>,
    held_by: Option<String>,
    /// The brief the open model was generated from, until its first revision is published.
    pub generated_from: Option<PathBuf>,
    /// The revision opened or last published by this editor.
    pub revision: Option<RevisionView>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session").field("project", &self.ctx.project.name).field("work", &self.work).finish()
    }
}

/// An opened link: the session and the model to open in the window (none for `new`).
pub struct Opened {
    pub session: Session,
    pub model: Option<PathBuf>,
    /// This computer has the revision with changes saved later: the person picks this file or
    /// [`fetch_again`]; `model` is `None` until then.
    pub mine: Option<PathBuf>,
    pub action: Action,
}

impl Session {
    /// Pictures only: connected with the lock in this editor's hands, without asking anybody.
    pub(super) fn made_up(linked: Linked, ctx: Context, revision: Option<RevisionView>) -> Session {
        let work = PathBuf::from(&linked.project_id);
        let mut s = Session { linked, ctx, work, keeper: None, held_by: None, generated_from: None, revision };
        s.locked(Asked::Mine(ddc_link::Lock { held_by: "Editor".into(), mine: true, expires_at: String::new() }));
        s
    }

    fn start(linked: Linked, base: &Path) -> Result<Session, Fail> {
        let ctx = linked.client.context(&linked.project_id)?;
        let work = work_dir(base, &linked.erp, &linked.project_id);
        std::fs::create_dir_all(work.join("revs")).map_err(|e| io(&work, e))?;
        let uid = work_uid(&work);
        let meta = json!({"schema": "ddc-link-work/1", "project_uid": uid, "erp_url": linked.erp.base, "project_id": linked.project_id,
                          "project_name": ctx.project.name});
        let p = work.join("link.json");
        put(&p, &serde_json::to_vec_pretty(&meta).unwrap_or_default())?;
        let mut s = Session { linked, ctx, work, keeper: None, held_by: None, generated_from: None, revision: None };
        s.take_lock()?;
        Ok(s)
    }

    /// Takes the project lock and starts the heartbeat. Someone else holding it is not an
    /// error: the session stays, Publish waits.
    pub fn take_lock(&mut self) -> Result<(), Fail> {
        if !self.ctx.permissions.can_publish {
            return Ok(());
        }
        self.keeper = None;
        let r = ask_lock(&self.linked.client, &self.linked.project_id)?;
        self.locked(r);
        Ok(())
    }

    /// The answer of [`ask_lock`], which may have run on another thread.
    pub fn locked(&mut self, r: Asked) {
        self.keeper = None;
        match r {
            Asked::Mine(l) => {
                self.held_by = Some(l.held_by);
                self.keeper = Some(Keeper::start(self.linked.client.clone(), &self.linked.project_id, l.expires_at, ddc_link::HEARTBEAT));
            }
            Asked::Held(by) => self.held_by = Some(by),
        }
    }

    pub fn lock(&self) -> LockView {
        if let Some(s) = self.linked.client.stopped_with() {
            return LockView::Stopped(s);
        }
        if !self.ctx.permissions.can_publish {
            return LockView::ReadOnly;
        }
        match &self.keeper {
            Some(k) => match k.state().0 {
                LockState::Mine { .. } => LockView::Mine,
                LockState::Lost => LockView::Lost,
                LockState::Stopped { supported } => LockView::Stopped(supported),
                LockState::Unauthorized => LockView::Unauthorized,
                LockState::Released => LockView::Released,
            },
            None => match &self.held_by {
                Some(h) => LockView::HeldBy(h.clone()),
                None => LockView::Released,
            },
        }
    }

    pub fn can_publish(&self) -> bool {
        self.lock() == LockView::Mine
    }

    /// Tests: another heartbeat, at this pace.
    #[cfg(test)]
    pub(super) fn beat_every(&mut self, every: std::time::Duration) {
        let l = &self.linked;
        self.keeper = Some(ddc_link::Keeper::start(l.client.clone(), &l.project_id, String::new(), every));
    }

    /// Gives the lock back (closing the link). The token stays in the key store.
    pub fn close(&mut self) -> Result<(), Fail> {
        match self.keeper.take() {
            Some(k) => {
                // our own name stays in `held_by` otherwise and the panel shows us as the other holder
                self.held_by = None;
                k.release().map_err(Fail::from)
            }
            None => Ok(()),
        }
    }

    /// The ERP said the lock is gone (upload 409).
    pub fn lock_lost(&mut self) {
        if let Some(k) = &self.keeper {
            k.mark_lost();
        }
    }

    /// Everything a publish job needs, taken out so it can run on another thread.
    pub fn publish_job(&self, file: &Path, message: Option<String>) -> Result<PublishJob, Fail> {
        if !self.can_publish() {
            return Err(Fail::Link(LinkError::LockLost));
        }
        Ok(PublishJob {
            client: self.linked.client.clone(),
            erp: self.linked.erp.clone(),
            project_id: self.linked.project_id.clone(),
            project_name: self.ctx.project.name.clone(),
            author: self.held_by.clone(),
            depth: self.ctx.brief.as_ref().and_then(|b| b["depth_level"].as_str().map(String::from)),
            brief: self.generated_from.clone(),
            file: file.to_path_buf(),
            work: self.work.clone(),
            message,
            only: None,
            left_out: Arc::default(),
        })
    }

    /// A publish job came back.
    pub fn published(&mut self, r: &Result<RevisionView, Fail>) {
        match r {
            Ok(v) => {
                self.generated_from = None;
                self.revision = Some(v.clone());
            }
            Err(Fail::Already(v)) => {
                self.generated_from = None;
                self.revision = Some((**v).clone());
            }
            Err(Fail::Link(LinkError::LockLost)) => self.lock_lost(),
            Err(_) => {}
        }
    }

    /// Re-reads the context (revision, lock holder, permissions).
    pub fn refresh(&mut self) -> Result<(), Fail> {
        self.ctx = self.linked.client.context(&self.linked.project_id)?;
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

/// Opens a `.ddclink`: token, context, lock, and the model the link asks for.
pub fn open_link(path: &Path, store: &dyn TokenStore, base: &Path) -> Result<Opened, Fail> {
    open_read(path, &ddc_link::LinkFile::read(path)?, store, base)
}

/// [`open_link`] with the link as it was shown to the user: the file is not read again.
pub fn open_read(path: &Path, link: &ddc_link::LinkFile, store: &dyn TokenStore, base: &Path) -> Result<Opened, Fail> {
    open_read_with(path, link, store, base, &Progress::new())
}

/// Phases of an open: connect, then the model's download.
const OPEN_CONNECT: f32 = 0.25;

fn stopped(c: &Progress) -> Result<(), Fail> {
    if c.is_cancelled() {
        Err(Fail::Cancelled)
    } else {
        Ok(())
    }
}

/// [`open_read`] that reports to `c` and stops at Cancel: the session made so far is closed (lock
/// released), no model file is left in the work folder.
pub fn open_read_with(path: &Path, link: &ddc_link::LinkFile, store: &dyn TokenStore, base: &Path, c: &Arc<Progress>) -> Result<Opened, Fail> {
    c.phase("erp.step.connect", 0.0, OPEN_CONNECT);
    let info = ddc_link::ClientInfo::editor(env!("CARGO_PKG_VERSION"));
    let linked = ddc_link::connect_read(path, link, store, &info)?;
    stopped(c)?;
    let mut session = Session::start(linked, base)?;
    stopped(c)?;
    let mut mine = None;
    let model = match link.action {
        Action::New => None,
        Action::Open => {
            let id = link.revision_id.as_deref().unwrap_or_default();
            let rev = session.linked.client.revision(id)?;
            mine = own_copy(&session.work, &rev);
            match mine {
                Some(_) => {
                    session.revision = Some(rev);
                    None
                }
                None => Some(fetch_model(&mut session, rev, c)?),
            }
        }
        Action::Generate => {
            c.phase("erp.step.build", OPEN_CONNECT, 1.0);
            let out = generate(&mut session)?;
            if c.is_cancelled() {
                let _ = std::fs::remove_file(&out);
                return Err(Fail::Cancelled);
            }
            Some(out)
        }
    };
    c.finish();
    Ok(Opened { session, model, mine, action: link.action })
}

/// The revision once more, in a file of its own beside the person's version.
pub fn fetch_again(mut session: Session, c: &Arc<Progress>) -> Result<Opened, Fail> {
    stopped(c)?;
    let rev = session.revision.clone().ok_or_else(|| Fail::Io("no revision to fetch".into()))?;
    let model = Some(fetch_model(&mut session, rev, c)?);
    c.finish();
    Ok(Opened { session, model, mine: None, action: Action::Open })
}

/// Files of revision `n` in the work folder: `R<n>.ddc`, `R<n> (2).ddc`, ...
fn copies(work: &Path, n: u32) -> Vec<PathBuf> {
    let stem = format!("R{n}");
    let is = |p: &Path| {
        let s = p.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        let again = s.strip_prefix(&stem).and_then(|r| r.strip_prefix(" (")).and_then(|r| r.strip_suffix(')'));
        p.extension().is_some_and(|e| e == ddc_model::PROJECT_EXT) && (s == stem || again.is_some_and(|k| k.parse::<u32>().is_ok()))
    };
    let Ok(rd) = std::fs::read_dir(work) else { return vec![] };
    rd.filter_map(Result::ok).map(|e| e.path()).filter(|p| is(p)).collect()
}

fn model_hash(rev: &RevisionView) -> Option<&str> {
    rev.manifest["files"].as_array()?.iter().find(|x| x["path"] == "model.ddc")?["sha256"].as_str()
}

/// The newest file of this revision that is no longer what the ERP sent. A file that cannot be
/// read counts as changed: it is never written over.
fn own_copy(work: &Path, rev: &RevisionView) -> Option<PathBuf> {
    let sent = model_hash(rev);
    let changed = |p: &PathBuf| sent.is_none() || publish::file_hash(p).as_deref() != sent;
    let mut own: Vec<PathBuf> = copies(work, rev.number).into_iter().filter(changed).collect();
    own.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
    own.pop()
}

/// A name in the work folder nobody has yet.
pub(super) fn free_file(work: &Path, stem: &str) -> PathBuf {
    crate::open::free_name(work, stem, &|p| p.exists())
}

/// A project linked before (its `link.json`), with the token from the key store.
pub fn resume(work: &Path, store: &dyn TokenStore, base: &Path) -> Result<Session, Fail> {
    let (erp, pid) = work_link(work)?;
    resume_at(&erp, &pid, store, base)
}

/// [`resume`] at the address shown to the user: `link.json` is not read again.
pub fn resume_at(erp: &ErpUrl, project_id: &str, store: &dyn TokenStore, base: &Path) -> Result<Session, Fail> {
    resume_at_with(erp, project_id, store, base, &Progress::new())
}

/// [`resume_at`] that reports to `c` and stops at Cancel (the lock taken so far is released).
pub fn resume_at_with(erp: &ErpUrl, project_id: &str, store: &dyn TokenStore, base: &Path, c: &Arc<Progress>) -> Result<Session, Fail> {
    c.phase("erp.step.connect", 0.0, 1.0);
    let linked = ddc_link::resume(erp, project_id, store)?.ok_or(Fail::Link(LinkError::NoToken))?;
    stopped(c)?;
    let s = Session::start(linked, base)?;
    stopped(c)?;
    c.finish();
    Ok(s)
}

/// Where a work folder was linked to: the ERP and the project of its `link.json`.
pub fn work_link(work: &Path) -> Result<(ErpUrl, String), Fail> {
    let p = work.join("link.json");
    let meta: Value = serde_json::from_slice(&std::fs::read(&p).map_err(|e| io(&p, e))?)
        .map_err(|e| Fail::Io(format!("{}: {e}", p.display())))?;
    let erp = ErpUrl::parse(meta["erp_url"].as_str().unwrap_or_default())?;
    Ok((erp, meta["project_id"].as_str().unwrap_or_default().to_string()))
}

/// The number of the project the work folder was linked for.
pub fn work_uid(work: &Path) -> Option<i64> {
    let meta: Value = serde_json::from_slice(&std::fs::read(work.join("link.json")).ok()?).ok()?;
    meta["project_uid"].as_i64()
}

/// Writes down which project the work folder is linked for.
pub fn bind_work(work: &Path, uid: i64) -> Result<(), Fail> {
    let p = work.join("link.json");
    let mut meta: Value = serde_json::from_slice(&std::fs::read(&p).map_err(|e| io(&p, e))?)
        .map_err(|e| Fail::Io(format!("{}: {e}", p.display())))?;
    meta["project_uid"] = json!(uid);
    put(&p, &serde_json::to_vec_pretty(&meta).unwrap_or_default())
}

/// The work folder holding `file`, when `file` came from an ERP project.
pub fn work_of(file: &Path) -> Option<PathBuf> {
    let d = file.parent()?;
    d.join("link.json").is_file().then(|| d.to_path_buf())
}

/// Downloads `model.ddc` of a revision into a new file of the work folder; an untouched copy
/// already there is used as it is.
fn fetch_model(s: &mut Session, rev: RevisionView, c: &Arc<Progress>) -> Result<PathBuf, Fail> {
    if rev.imported() {
        return Err(Fail::Imported(rev.number));
    }
    let whole = |p: &PathBuf| publish::file_hash(p).is_some_and(|h| Some(h.as_str()) == model_hash(&rev));
    if let Some(p) = copies(&s.work, rev.number).into_iter().find(whole) {
        s.revision = Some(rev);
        return Ok(p);
    }
    c.phase("erp.step.download", OPEN_CONNECT, 1.0);
    c.set_bytes(true);
    let bytes = s.linked.client.download_with(&rev.revision_id, "model.ddc", &|d, t| {
        c.set_total(t);
        c.set(d);
        !c.is_cancelled()
    });
    let bytes = match bytes {
        Err(_) if c.is_cancelled() => return Err(Fail::Cancelled),
        r => r?,
    };
    stopped(c)?;
    if model_hash(&rev) != Some(package::sha256(&bytes).as_str()) {
        return Err(Fail::Link(LinkError::Protocol("model.ddc does not match its manifest hash".into())));
    }
    let out = free_file(&s.work, &format!("R{}", rev.number));
    put(&out, &bytes)?;
    s.revision = Some(rev);
    Ok(out)
}

/// Generates the model from the project brief of the context.
fn generate(s: &mut Session) -> Result<PathBuf, Fail> {
    let brief = s.ctx.brief.clone().ok_or_else(|| Fail::Generate("the ERP project has no brief yet".into()))?;
    let v = brief["version"].as_i64().unwrap_or(0);
    let bp = s.work.join(format!("brief-v{v}.json"));
    put(&bp, &serde_json::to_vec_pretty(&brief).unwrap_or_default())?;
    // an earlier one may hold the person's own changes
    let out = free_file(&s.work, &format!("generated-v{v}"));
    gen::generate(&brief, &out).map_err(|e| Fail::Generate(e.to_string()))?;
    s.generated_from = Some(bp);
    Ok(out)
}

/// Share of a publish where the package build starts and where the upload starts.
const BUILD_FROM: f32 = 0.05;
const UPLOAD_FROM: f32 = 0.6;
/// Steps `publish::publish` reports for a package without sheets and IFC; each of the two adds one.
const BUILD_STEPS: u64 = 10;

fn build_steps(a: &PublishArgs) -> u64 {
    BUILD_STEPS + u64::from(a.sheets) + u64::from(a.ifc)
}

/// One publish, ready to run off the window thread.
pub struct PublishJob {
    client: ddc_link::Client,
    erp: ErpUrl,
    project_id: String,
    project_name: String,
    author: Option<String>,
    depth: Option<String>,
    brief: Option<PathBuf>,
    file: PathBuf,
    work: PathBuf,
    message: Option<String>,
    only: Option<i64>,
    /// Bodies the built package does not carry, for the result text.
    left_out: Arc<std::sync::atomic::AtomicUsize>,
}

/// The project's own number (`meta.project_uid`), kept through saving.
pub fn project_uid(db: &rusqlite::Connection) -> Option<i64> {
    db.query_row("SELECT value FROM meta WHERE key='project_uid'", [], |r| r.get(0)).ok()
}

impl PublishJob {
    pub fn left_out(&self) -> Arc<std::sync::atomic::AtomicUsize> {
        self.left_out.clone()
    }

    /// Sends only a file that holds this project.
    pub fn only(mut self, uid: i64) -> PublishJob {
        self.only = Some(uid);
        self
    }

    fn check(&self) -> Result<(), Fail> {
        let Some(uid) = self.only else { return Ok(()) };
        let db = rusqlite::Connection::open_with_flags(&self.file, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY);
        match db.ok().and_then(|d| project_uid(&d)) {
            Some(u) if u == uid => Ok(()),
            _ => Err(Fail::WrongProject),
        }
    }

    /// Hash of the project file as it lies on disk.
    fn source(&self) -> Option<String> {
        publish::file_hash(&self.file)
    }

    /// Builds the package against the chain tip, uploads it, keeps it as the next parent.
    pub fn run(self, progress: &mut dyn FnMut(&str)) -> Result<RevisionView, Fail> {
        self.run_with(&Progress::new(), progress)
    }

    /// [`PublishJob::run`] that reports phases, step counts and uploaded bytes to `c` and stops
    /// at Cancel: the package built so far is deleted and the ERP gets no revision (an upload
    /// broken off midway is refused by the ERP as incomplete). A revision the ERP already
    /// accepted is returned as sent even when Cancel came late.
    pub fn run_with(self, c: &Arc<Progress>, progress: &mut dyn FnMut(&str)) -> Result<RevisionView, Fail> {
        self.check()?;
        // what waited offline goes first, in order, and only onto the revision it was built on
        super::queue::recover(&self.work, &self.project_id);
        if !super::queue::list(&self.work).is_empty() {
            c.phase("erp.step.upload", 0.0, BUILD_FROM);
            c.set_bytes(true);
        }
        let on = |d: u64, t: u64| {
            c.set_total(t);
            c.set(d);
            !c.is_cancelled()
        };
        match super::queue::drain(&self.client, &self.project_id, &self.work, &on) {
            super::queue::Drained::Clear(mut sent) => {
                // the last one was built from this very file: a second package would repeat it
                if let Some(s) = sent.pop().filter(|s| s.source.is_some() && s.source == self.source()) {
                    c.finish();
                    return if s.before { Err(Fail::Already(Box::new(s.view))) } else { Ok(s.view) };
                }
            }
            super::queue::Drained::Cancelled(_) => return Err(Fail::Cancelled),
            super::queue::Drained::Offline(_, m) => return Err(Fail::Link(LinkError::Network(m))),
            super::queue::Drained::Conflict(_, q) => {
                super::queue::set_aside(&self.work, &q);
                return Err(Fail::QueueConflict(q.revision_id));
            }
            super::queue::Drained::Refused(_, q, e) => {
                super::queue::set_aside(&self.work, &q);
                return Err(Fail::QueueRefused(e));
            }
            super::queue::Drained::Storing(_) => return Err(Fail::Storing),
            super::queue::Drained::Failed(_, e) => return Err(e.into()),
        }
        c.phase("erp.step.tip", 0.0, BUILD_FROM);
        progress("tip");
        let tip = self.client.chain_tip(&self.project_id)?;
        stopped(c)?;
        let parent = match &tip {
            Some(t) => Some(self.parent_package(t)?),
            None => None,
        };
        let qto = self.client.takes_qto(&self.project_id);
        stopped(c)?;
        let out_dir = self.work.join("out");
        std::fs::create_dir_all(&out_dir).map_err(|e| io(&out_dir, e))?;
        let rid = publish::new_uuid().map_err(Fail::Publish)?;
        let out = out_dir.join(format!("{rid}.ddcrev"));
        let args = PublishArgs {
            file: self.file.clone(),
            out: out.clone(),
            parent,
            qto,
            force: true,
            // the open project keeps the keys its revisions are sent under
            in_place: true,
            depth: self.depth.clone(),
            name: Some(self.project_name.clone()),
            author: self.author.clone(),
            message: self.message.clone(),
            project_id: Some(self.project_id.clone()),
            erp_url: Some(self.erp.base.clone()),
            brief: self.brief.clone(),
            revision_id: Some(rid.clone()),
            ..PublishArgs::default()
        };
        c.phase("erp.step.build", BUILD_FROM, UPLOAD_FROM);
        c.set_total(build_steps(&args));
        let built = {
            let mut on = |s: &str| {
                c.add(1);
                progress(s);
            };
            super::parts::with_stop(c.cancel_flag(), || publish::publish(&args, &mut on))
        };
        if let Ok(r) = &built {
            self.left_out.store(r.left_out, std::sync::atomic::Ordering::Relaxed);
        }
        let source = match built {
            Ok(r) => r.source,
            Err(e) => {
                let _ = std::fs::remove_file(&out);
                return Err(if e.kind == super::parts::CANCELLED_KIND || c.is_cancelled() {
                    Fail::Cancelled
                } else {
                    Fail::Publish(format!("{}: {}", e.kind, e.msg))
                });
            }
        };
        if let Err(e) = self.check() {
            let _ = std::fs::remove_file(&out);
            return Err(e);
        }
        if c.is_cancelled() {
            let _ = std::fs::remove_file(&out);
            return Err(Fail::Cancelled);
        }
        c.phase("erp.step.upload", UPLOAD_FROM, 1.0);
        c.set_bytes(true);
        progress("upload");
        let replied = std::cell::Cell::new(false);
        let up = self.client.upload_with(&self.project_id, &out, &|d, t| upload_tick(c, &replied, d, t));
        let v = match up {
            Ok(v) => v,
            Err(e) => {
                let stop = c.is_cancelled();
                let unsure = match after_failure(replied.get(), stop, &e) {
                    After::Drop => {
                        // an ERP this editor cannot talk to: the package stays for a manual hand-over
                        if stop || !e.is_stop() {
                            let _ = std::fs::remove_file(&out);
                        } else {
                            super::queue::hold(&self.work, &rid);
                        }
                        return Err(if stop { Fail::Cancelled } else { e.into() });
                    }
                    After::Wait => false,
                    After::Ask => true,
                };
                let secs = super::queue::now();
                let q = super::queue::Queued { revision_id: rid.clone(), parent: tip.as_ref().map(|t| t.revision_id.clone()), queued_at: secs, source, unsure, found: false };
                return Err(match super::queue::enqueue(&self.work, &out, &q) {
                    Err(e) => Fail::Disk(format!("{}: {e}", out.display())),
                    Ok(_) if stop => Fail::Cancelled,
                    Ok(_) if unsure => e.into(),
                    Ok(_) => Fail::Queued(rid),
                });
            }
        };
        // the reader may not have asked for the last bytes: the sent package is complete
        c.set(c.counts().1);
        c.finish();
        let keep = self.work.join("revs").join(format!("{}.ddcrev", v.revision_id));
        if std::fs::rename(&out, &keep).is_err() {
            let _ = std::fs::remove_file(&out);
        }
        Ok(v)
    }

    /// The parent for the diff: this editor's own package of that revision, else the
    /// revision's element table fetched from the ERP in a package of its own (manifest
    /// listing only that file, so the package check still holds).
    fn parent_package(&self, tip: &RevisionView) -> Result<PathBuf, Fail> {
        if tip.imported() {
            return Err(Fail::Imported(tip.number));
        }
        let revs = self.work.join("revs");
        let own = revs.join(format!("{}.ddcrev", tip.revision_id));
        if package::verify(&own).is_ok_and(|m| m["revision_id"] == tip.revision_id.as_str()) {
            return Ok(own);
        }
        let stub = revs.join(format!("{}.parent.ddcrev", tip.revision_id));
        if package::verify(&stub).is_ok_and(|m| m["revision_id"] == tip.revision_id.as_str()) {
            return Ok(stub);
        }
        let entry = tip.manifest["files"]
            .as_array()
            .and_then(|f| f.iter().find(|x| x["role"] == "elements"))
            .cloned()
            .ok_or_else(|| Fail::Link(LinkError::Protocol("the parent revision lists no element table".into())))?;
        let path = entry["path"].as_str().unwrap_or("elements.parquet").to_string();
        let bytes = self.client.download(&tip.revision_id, &path)?;
        if entry["sha256"].as_str() != Some(package::sha256(&bytes).as_str()) {
            return Err(Fail::Link(LinkError::Protocol(format!("{path} of the parent does not match its manifest hash"))));
        }
        let mut m = tip.manifest.clone();
        m["files"] = json!([entry]);
        let entries = vec![("manifest.json".to_string(), serde_json::to_vec(&m).unwrap_or_default()), (path, bytes)];
        let zip = package::zip_bytes(&entries, &|_| false).map_err(Fail::Io)?;
        put(&stub, &zip)?;
        Ok(stub)
    }
}

/// What becomes of a package whose upload failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum After {
    /// Refused or stopped on the way: the ERP has no revision.
    Drop,
    /// No connection: it goes first at the next send.
    Wait,
    /// The ERP got it all and gave no clear answer: the next send asks whether it has it.
    Ask,
}

fn after_failure(all_out: bool, cancelled: bool, e: &LinkError) -> After {
    let unclear = match e {
        LinkError::Network(_) | LinkError::Protocol(_) => true,
        LinkError::Server { status, .. } => *status >= 500,
        _ => false,
    };
    match e {
        LinkError::Network(_) if !cancelled => After::Wait,
        _ if all_out && unclear => After::Ask,
        _ => After::Drop,
    }
}

/// One progress report of the upload. All bytes out: the wait for the ERP's reply begins, and
/// Cancel can no longer stop the revision, so the card says so (whether or not Cancel was
/// pressed yet: the reader may never call again). Returns false to stop the upload.
pub(super) fn upload_tick(c: &Progress, replied: &std::cell::Cell<bool>, d: u64, t: u64) -> bool {
    if t > 0 && d >= t && !replied.replace(true) {
        c.phase("erp.step.reply", UPLOAD_FROM, 1.0);
        c.set_bytes(true);
    }
    c.set_total(t);
    c.set(d);
    !c.is_cancelled()
}

#[cfg(test)]
mod step_tests {
    use super::*;

    /// A folder in the place of the side file, and on Linux a full disk: the old file stays whole.
    #[test]
    fn a_failed_write_keeps_the_old_work_file() {
        let d = std::env::temp_dir().join(format!("ddc_erp_put_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("link.json");
        let old = r#"{"project_uid": 1}"#;
        std::fs::write(&p, old).unwrap();
        let part = ddc_io::fsutil::part_path(&p);
        let refused = || {
            let e = bind_work(&d, 2);
            assert!(matches!(&e, Err(Fail::Disk(m)) if m.contains("link.json")), "{e:?}");
            assert_eq!(std::fs::read_to_string(&p).unwrap(), old);
        };
        std::fs::create_dir(&part).unwrap();
        refused();
        std::fs::remove_dir(&part).unwrap();
        #[cfg(target_os = "linux")]
        {
            std::os::unix::fs::symlink("/dev/full", &part).unwrap();
            refused();
        }
        bind_work(&d, 2).unwrap();
        assert_eq!(work_uid(&d), Some(2));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn only_a_package_the_erp_may_have_is_asked_about() {
        let net = LinkError::Network("reset".into());
        let bad = LinkError::Protocol("html".into());
        let server = |status| LinkError::Server { status, detail: String::new() };
        assert_eq!(after_failure(false, false, &net), After::Wait);
        assert_eq!(after_failure(true, false, &net), After::Wait);
        assert_eq!(after_failure(false, true, &net), After::Drop, "stopped on the way");
        assert_eq!(after_failure(true, true, &net), After::Ask, "Cancel after the last byte");
        for e in [&bad, &server(502)] {
            assert_eq!(after_failure(true, false, e), After::Ask, "{e:?}");
            assert_eq!(after_failure(true, true, e), After::Ask, "{e:?}");
            assert_eq!(after_failure(false, false, e), After::Drop, "{e:?}");
        }
        for e in [server(418), LinkError::Rejected("hash".into()), LinkError::Unauthorized] {
            assert_eq!(after_failure(true, false, &e), After::Drop, "{e:?}");
        }
    }

    #[test]
    fn the_build_bar_counts_the_optional_steps() {
        let mut a = PublishArgs::default();
        assert_eq!(build_steps(&a), 10);
        a.sheets = true;
        a.ifc = true;
        assert_eq!(build_steps(&a), 12);
    }
}
