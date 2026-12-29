// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Offline queue: a revision package built while the ERP could not be reached waits in the work
//! folder (`queue/`) with the parent it was built on, and goes first at the next send. A queued
//! package whose parent is no longer the chain tip is a version conflict: it is kept, never sent
//! over a newer revision, and the person builds again from the current state.
//! The answer to an upload can be lost although the ERP took the package: before a queued package
//! goes out, the ERP is asked for its id, and one it already has is never sent twice.

use std::path::{Path, PathBuf};

use ddc_link::{Client, LinkError, RevisionView};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Queued {
    pub revision_id: String,
    /// Revision the package was built on; `None` for the first one.
    pub parent: Option<String>,
    /// Seconds since 1970, the order of sending.
    pub queued_at: i64,
    /// Hash of the project file the package was built from: the same file needs no second package.
    #[serde(default)]
    pub source: Option<String>,
    /// The ERP got all of it and gave no clear answer: when it does not have it, it is not sent again.
    #[serde(default)]
    pub unsure: bool,
    /// Left in `out/` by a crash or a full disk: whether the ERP got it is not known.
    #[serde(default)]
    pub found: bool,
}

/// A queued package the ERP has now.
#[derive(Debug)]
pub struct Sent {
    pub view: RevisionView,
    pub source: Option<String>,
    /// The ERP had it before this send: only its answer was lost.
    pub before: bool,
}

/// What happened to the queue at a send.
#[derive(Debug)]
pub enum Drained {
    /// Every queued package was sent, in order (possibly none).
    Clear(Vec<Sent>),
    /// Still no connection: these were sent before it broke, the rest waits.
    Offline(Vec<Sent>, String),
    /// Cancel was pressed: the rest waits in the queue.
    Cancelled(Vec<Sent>),
    /// The ERP moved on since the package was built (another revision came first).
    Conflict(Vec<Sent>, Queued),
    /// The ERP refuses this package whatever the next send does.
    Refused(Vec<Sent>, Queued, LinkError),
    /// The last send may still be on its way into the ERP: nothing is sent beside it.
    Storing(Vec<Sent>),
    Failed(Vec<Sent>, LinkError),
}

/// Seconds an ERP may need to store a package after its answer was lost; until then it says the
/// revision is not there.
const STORING: i64 = 180;

pub(super) fn now() -> i64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn dir(work: &Path) -> PathBuf {
    work.join("queue")
}

fn entry(work: &Path, id: &str) -> PathBuf {
    dir(work).join(format!("{id}.json"))
}

/// Moves a built package into the queue, whole or not at all: an entry without its package counts
/// for nothing, so it is written first. Fails only on the file system; the package then stays
/// where it was and [`recover`] finds it.
pub fn enqueue(work: &Path, package: &Path, q: &Queued) -> std::io::Result<PathBuf> {
    let d = dir(work);
    std::fs::create_dir_all(&d)?;
    let meta = serde_json::to_vec_pretty(q).map_err(std::io::Error::other)?;
    let entry = entry(work, &q.revision_id);
    ddc_io::fsutil::replace_durably_bytes(&entry, &meta).map_err(std::io::Error::other)?;
    let to = d.join(format!("{}.ddcrev", q.revision_id));
    if let Err(e) = bring(package, &to) {
        let _ = std::fs::remove_file(&entry);
        return Err(e);
    }
    Ok(to)
}

fn bring(package: &Path, to: &Path) -> std::io::Result<()> {
    if package == to || std::fs::rename(package, to).is_ok() {
        return Ok(());
    }
    let part = ddc_io::fsutil::part_path(to);
    if let Err(e) = std::fs::copy(package, &part) {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    ddc_io::fsutil::commit_part(&part, to)?;
    let _ = std::fs::remove_file(package);
    Ok(())
}

/// Finished packages a crash or a full disk left in `out/` go into the queue; one the ERP has
/// already is recognised there by its id. `queue/` is not searched: a package without an entry
/// there was set aside.
pub fn recover(work: &Path, project_id: &str) {
    let Ok(rd) = std::fs::read_dir(work.join("out")) else { return };
    for p in rd.filter_map(Result::ok).map(|e| e.path()) {
        let Some(id) = p.file_stem().and_then(|s| s.to_str()).map(String::from) else { continue };
        if p.extension().is_none_or(|x| x != "ddcrev") || aside(work, &id).exists() {
            continue;
        }
        if entry(work, &id).is_file() {
            let _ = bring(&p, &dir(work).join(format!("{id}.ddcrev")));
            continue;
        }
        let Ok(m) = super::package::verify(&p) else { continue };
        if m["revision_id"] != id.as_str() || m["project_ref"]["erp_project_id"] != project_id {
            continue;
        }
        let at = std::fs::metadata(&p).and_then(|m| ddc_model::wtime::modified(&m)).ok();
        let secs = at.and_then(|t| t.duration_since(web_time::UNIX_EPOCH).ok()).map_or(0, |t| t.as_secs() as i64);
        let model = m["files"].as_array().and_then(|f| f.iter().find(|x| x["path"] == "model.ddc"));
        let q = Queued {
            revision_id: id,
            parent: m["parent_revision_id"].as_str().map(String::from),
            queued_at: secs,
            source: model.and_then(|x| x["sha256"].as_str()).map(String::from),
            unsure: false,
            found: true,
        };
        let _ = enqueue(work, &p, &q);
    }
}

/// Queued packages, oldest first; an entry without its package is left out.
pub fn list(work: &Path) -> Vec<Queued> {
    let Ok(rd) = std::fs::read_dir(dir(work)) else { return vec![] };
    let mut out: Vec<Queued> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| serde_json::from_slice::<Queued>(&std::fs::read(&p).ok()?).ok())
        .filter(|q| dir(work).join(format!("{}.ddcrev", q.revision_id)).is_file())
        .collect();
    out.sort_by(|a, b| (a.queued_at, &a.revision_id).cmp(&(b.queued_at, &b.revision_id)));
    out
}

fn forget(work: &Path, q: &Queued) {
    let _ = std::fs::remove_file(entry(work, &q.revision_id));
}

/// The package is in the ERP: it moves to `revs/`, the parent of the next diff.
fn keep(work: &Path, q: &Queued) {
    let revs = work.join("revs");
    let _ = std::fs::create_dir_all(&revs);
    let name = format!("{}.ddcrev", q.revision_id);
    let _ = std::fs::rename(dir(work).join(&name), revs.join(&name));
    forget(work, q);
}

/// Sends the queue in order. `on` gets the bytes sent of the package on its way and answers
/// `false` to stop.
pub fn drain(client: &Client, project_id: &str, work: &Path, on: &dyn Fn(u64, u64) -> bool) -> Drained {
    let mut sent = vec![];
    for q in list(work) {
        if !on(0, 0) {
            return Drained::Cancelled(sent);
        }
        match client.revision(&q.revision_id) {
            Ok(view) if view.project_id == project_id => {
                keep(work, &q);
                sent.push(Sent { view, source: q.source, before: true });
                continue;
            }
            Err(LinkError::NotFound(_)) if (q.unsure || q.found) && (0..STORING).contains(&(now() - q.queued_at)) => return Drained::Storing(sent),
            // the open file is packed anew, so nothing is lost
            Err(LinkError::NotFound(_)) if q.unsure => {
                let _ = std::fs::remove_file(dir(work).join(format!("{}.ddcrev", q.revision_id)));
                forget(work, &q);
                continue;
            }
            Ok(_) | Err(LinkError::NotFound(_)) => {}
            Err(LinkError::Network(m)) => return Drained::Offline(sent, m),
            Err(e) => return Drained::Failed(sent, e),
        }
        let tip = match client.chain_tip(project_id) {
            Ok(t) => t.map(|t| t.revision_id),
            Err(LinkError::Network(m)) => return Drained::Offline(sent, m),
            Err(e) => return Drained::Failed(sent, e),
        };
        if tip != q.parent {
            return Drained::Conflict(sent, q);
        }
        let pkg = dir(work).join(format!("{}.ddcrev", q.revision_id));
        let stop = std::cell::Cell::new(false);
        let tick = |d: u64, t: u64| {
            stop.set(!on(d, t));
            !stop.get()
        };
        match client.upload_with(project_id, &pkg, &tick) {
            Ok(view) => {
                keep(work, &q);
                sent.push(Sent { view, source: q.source, before: false });
            }
            Err(LinkError::Network(_)) if stop.get() => return Drained::Cancelled(sent),
            Err(LinkError::Network(m)) => return Drained::Offline(sent, m),
            Err(LinkError::ParentMoved { .. }) => return Drained::Conflict(sent, q),
            Err(e @ (LinkError::Rejected(_) | LinkError::TooLarge(_))) => return Drained::Refused(sent, q, e),
            Err(e) => return Drained::Failed(sent, e),
        }
    }
    Drained::Clear(sent)
}

/// Drops a conflicting or refused package from the queue; the file stays in `queue/` for a manual hand-over.
pub fn set_aside(work: &Path, q: &Queued) {
    if std::fs::rename(entry(work, &q.revision_id), aside(work, &q.revision_id)).is_err() {
        forget(work, q);
    }
}

/// A package in `out/` for a manual hand-over: [`recover`] leaves it alone.
pub fn hold(work: &Path, id: &str) {
    let _ = std::fs::create_dir_all(dir(work));
    let _ = std::fs::write(aside(work, id), b"");
}

fn aside(work: &Path, id: &str) -> PathBuf {
    dir(work).join(format!("{id}.aside"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ddc_queue_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn queued_packages_list_in_order_and_need_their_file() {
        let w = tmp("order");
        for (i, at) in [(1, 30), (2, 10), (3, 20)] {
            let p = w.join(format!("p{i}.ddcrev"));
            std::fs::write(&p, b"pkg").unwrap();
            enqueue(&w, &p, &Queued { revision_id: format!("r{i}"), parent: None, queued_at: at, source: None, unsure: false, found: false }).unwrap();
            assert!(!p.exists(), "the package moves into the queue");
        }
        std::fs::remove_file(w.join("queue/r3.ddcrev")).unwrap();
        let ids: Vec<String> = list(&w).into_iter().map(|q| q.revision_id).collect();
        assert_eq!(ids, ["r2", "r1"]);
        assert!(list(&tmp("none")).is_empty());
    }

    fn linked(erp: &ddc_link::mock::MockErp, w: &Path) -> ddc_link::Linked {
        let f = w.join("p.ddclink");
        std::fs::write(&f, erp.link_file("new", None)).unwrap();
        ddc_link::connect(&f, &ddc_link::MemoryTokens::new(), &ddc_link::ClientInfo::editor("0.0.1-test")).unwrap().0
    }

    fn put(w: &Path, pid: &str, rid: &str, parent: Option<&str>, at: i64) {
        let p = w.join(format!("{rid}.tmp"));
        std::fs::write(&p, ddc_link::mock::package(pid, rid, parent, &[])).unwrap();
        enqueue(w, &p, &Queued { revision_id: rid.into(), parent: parent.map(String::from), queued_at: at, source: None, unsure: false, found: false }).unwrap();
    }

    #[test]
    fn a_package_without_a_clear_answer_is_not_sent_again() {
        let (erp, w) = (ddc_link::mock::MockErp::start(), tmp("unsure"));
        let l = linked(&erp, &w);
        let (pid, rid) = (erp.project_id.clone(), new_id(1));
        put(&w, &pid, &rid, None, 1);
        let q = Queued { unsure: true, ..list(&w).remove(0) };
        std::fs::write(w.join(format!("queue/{rid}.json")), serde_json::to_vec(&q).unwrap()).unwrap();
        assert!(matches!(drain(&l.client, &pid, &w, &|_, _| true), Drained::Clear(s) if s.is_empty()));
        assert!(list(&w).is_empty() && !w.join(format!("queue/{rid}.ddcrev")).exists());
        assert!(erp.state().uploads.is_empty(), "the ERP does not have it, and it is not sent");
    }

    /// The entry cannot be written: the package stays where it was, and the next send finds it.
    #[test]
    fn a_failed_entry_leaves_no_half_and_the_package_is_found_again() {
        let (w, pid, rid) = (tmp("half"), ddc_link::mock::uuid(9), new_id(1));
        std::fs::create_dir_all(w.join("out")).unwrap();
        let out = w.join(format!("out/{rid}.ddcrev"));
        std::fs::write(&out, ddc_link::mock::package(&pid, &rid, None, &[])).unwrap();
        let block = ddc_io::fsutil::part_path(&entry(&w, &rid));
        std::fs::create_dir_all(&block).unwrap();
        let q = Queued { revision_id: rid.clone(), parent: None, queued_at: 1, source: None, unsure: false, found: false };
        assert!(enqueue(&w, &out, &q).is_err());
        assert!(out.is_file() && list(&w).is_empty(), "neither entry nor package went over");
        std::fs::remove_dir(&block).unwrap();
        recover(&w, &pid);
        let ids = |w: &Path| list(w).into_iter().map(|q| q.revision_id).collect::<Vec<_>>();
        assert_eq!(ids(&w), [rid.clone()]);
        assert!(list(&w)[0].found);
        // set aside on purpose, also by an earlier version that left no mark: it does not come back
        set_aside(&w, &list(&w)[0]);
        recover(&w, &pid);
        assert!(list(&w).is_empty());
        std::fs::remove_file(aside(&w, &rid)).unwrap();
        recover(&w, &pid);
        assert!(list(&w).is_empty() && w.join(format!("queue/{rid}.ddcrev")).is_file());
        // kept in out/ for a manual hand-over
        let kept = new_id(2);
        let out = w.join(format!("out/{kept}.ddcrev"));
        std::fs::write(&out, ddc_link::mock::package(&pid, &kept, None, &[])).unwrap();
        hold(&w, &kept);
        recover(&w, &pid);
        assert!(list(&w).is_empty() && out.is_file());
    }

    /// Found after a crash: it waits while the ERP may still store it, then goes under its own id.
    #[test]
    fn a_found_package_waits_and_is_then_sent_once() {
        let (erp, w) = (ddc_link::mock::MockErp::start(), tmp("found"));
        let l = linked(&erp, &w);
        let (pid, rid) = (erp.project_id.clone(), new_id(1));
        l.client.take_lock(&pid).unwrap();
        std::fs::create_dir_all(w.join("out")).unwrap();
        std::fs::write(w.join(format!("out/{rid}.ddcrev")), ddc_link::mock::package(&pid, &rid, None, &[])).unwrap();
        recover(&w, &pid);
        assert!(matches!(drain(&l.client, &pid, &w, &|_, _| true), Drained::Storing(_)));
        assert!(erp.state().uploads.is_empty());
        let old = Queued { queued_at: 1, ..list(&w).remove(0) };
        std::fs::write(entry(&w, &rid), serde_json::to_vec(&old).unwrap()).unwrap();
        assert!(matches!(drain(&l.client, &pid, &w, &|_, _| true), Drained::Clear(s) if s.len() == 1));
        assert_eq!(erp.state().uploads.len(), 1);
    }

    /// A lost answer seconds ago: the ERP may still store the package, so nothing goes beside it.
    #[test]
    fn a_package_the_erp_may_still_be_storing_waits() {
        let (erp, w) = (ddc_link::mock::MockErp::start(), tmp("storing"));
        let l = linked(&erp, &w);
        let (pid, rid) = (erp.project_id.clone(), new_id(1));
        put(&w, &pid, &rid, None, now());
        let q = Queued { unsure: true, ..list(&w).remove(0) };
        std::fs::write(w.join(format!("queue/{rid}.json")), serde_json::to_vec(&q).unwrap()).unwrap();
        assert!(matches!(drain(&l.client, &pid, &w, &|_, _| true), Drained::Storing(s) if s.is_empty()));
        assert_eq!(list(&w), [q], "kept as it was");
    }

    /// A page of another server says nothing about the revision: the package stays.
    #[test]
    fn a_404_of_another_server_does_not_empty_the_queue() {
        let (erp, w) = (ddc_link::mock::MockErp::start(), tmp("elsewhere"));
        let l = linked(&erp, &w);
        let (pid, rid) = (erp.project_id.clone(), new_id(1));
        put(&w, &pid, &rid, None, 1);
        let q = Queued { unsure: true, ..list(&w).remove(0) };
        std::fs::write(w.join(format!("queue/{rid}.json")), serde_json::to_vec(&q).unwrap()).unwrap();
        erp.state().answers.insert(format!("/revisions/{rid}"), (404, serde_json::json!({"detail": "Not Found"})));
        let r = drain(&l.client, &pid, &w, &|_, _| true);
        assert!(matches!(&r, Drained::Failed(s, LinkError::NoRoute(_)) if s.is_empty()), "{r:?}");
        assert_eq!(list(&w), [q]);
    }

    #[test]
    fn a_package_the_erp_refuses_is_named_and_can_be_set_aside() {
        let (erp, w) = (ddc_link::mock::MockErp::start(), tmp("refused"));
        let l = linked(&erp, &w);
        let (pid, rid) = (erp.project_id.clone(), new_id(1));
        l.client.take_lock(&pid).unwrap();
        put(&w, &pid, &rid, None, 1);
        std::fs::write(w.join(format!("queue/{rid}.ddcrev")), b"no package").unwrap();
        match drain(&l.client, &pid, &w, &|_, _| true) {
            Drained::Refused(sent, q, LinkError::Rejected(_)) => {
                assert!(sent.is_empty());
                set_aside(&w, &q);
            }
            other => panic!("{other:?}"),
        }
        assert!(list(&w).is_empty(), "the next send is free");
        assert!(w.join(format!("queue/{rid}.ddcrev")).is_file(), "the file stays for the person");
    }

    fn new_id(n: u32) -> String {
        format!("00000000-0000-4000-8000-{n:012}")
    }

    #[test]
    fn the_queue_goes_in_order_and_stops_at_a_version_conflict() {
        let erp = ddc_link::mock::MockErp::start();
        let w = tmp("drain");
        let l = linked(&erp, &w);
        let (c, p) = (&l.client, l.project_id.as_str());
        c.take_lock(p).unwrap();
        let (r1, r2) = (ddc_link::mock::uuid(1), ddc_link::mock::uuid(2));
        put(&w, p, &r1, None, 1);
        put(&w, p, &r2, Some(&r1), 2);
        match drain(c, p, &w, &|_, _| true) {
            Drained::Clear(v) => assert_eq!(v.iter().map(|x| x.view.revision_id.clone()).collect::<Vec<_>>(), [r1.clone(), r2.clone()]),
            other => panic!("{other:?}"),
        }
        assert!(list(&w).is_empty());
        assert!(w.join("revs").join(format!("{r2}.ddcrev")).is_file(), "a sent package is the next parent");
        // built offline on r1, but r2 is the tip now: kept, never sent over the newer revision
        let r3 = ddc_link::mock::uuid(3);
        put(&w, p, &r3, Some(&r1), 3);
        match drain(c, p, &w, &|_, _| true) {
            Drained::Conflict(sent, q) => assert!(sent.is_empty() && q.revision_id == r3),
            other => panic!("{other:?}"),
        }
        assert_eq!(erp.state().revisions.len(), 2);
    }

    #[test]
    fn a_package_the_erp_already_has_is_recognised_and_the_next_one_builds_on_it() {
        let erp = ddc_link::mock::MockErp::start();
        let w = tmp("lost");
        let l = linked(&erp, &w);
        let (c, p) = (&l.client, l.project_id.as_str());
        c.take_lock(p).unwrap();
        let (r1, r2) = (ddc_link::mock::uuid(1), ddc_link::mock::uuid(2));
        put(&w, p, &r1, None, 1);
        put(&w, p, &r2, Some(&r1), 2);
        erp.state().lose_reply = true;
        match drain(c, p, &w, &|_, _| true) {
            Drained::Offline(sent, _) => assert!(sent.is_empty()),
            other => panic!("{other:?}"),
        }
        assert_eq!((erp.state().revisions.len(), list(&w).len()), (1, 2), "taken, but nobody here knows");
        match drain(c, p, &w, &|_, _| true) {
            Drained::Clear(v) => assert_eq!(v.iter().map(|x| x.before).collect::<Vec<_>>(), [true, false]),
            other => panic!("{other:?}"),
        }
        assert_eq!(erp.state().revisions.len(), 2, "each package is one revision");
        assert!(list(&w).is_empty());
    }
}
