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
    Failed(Vec<Sent>, LinkError),
}

fn dir(work: &Path) -> PathBuf {
    work.join("queue")
}

/// Moves a built package into the queue. Fails only on the file system.
pub fn enqueue(work: &Path, package: &Path, q: &Queued) -> std::io::Result<PathBuf> {
    let d = dir(work);
    std::fs::create_dir_all(&d)?;
    let to = d.join(format!("{}.ddcrev", q.revision_id));
    if std::fs::rename(package, &to).is_err() {
        std::fs::copy(package, &to)?;
        let _ = std::fs::remove_file(package);
    }
    let meta = serde_json::to_vec_pretty(q).map_err(std::io::Error::other)?;
    ddc_io::fsutil::replace_durably_bytes(&d.join(format!("{}.json", q.revision_id)), &meta).map_err(std::io::Error::other)?;
    Ok(to)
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
    let _ = std::fs::remove_file(dir(work).join(format!("{}.json", q.revision_id)));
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
            Err(e) => return Drained::Failed(sent, e),
        }
    }
    Drained::Clear(sent)
}

/// Drops a conflicting package from the queue; the file stays in `queue/` for a manual hand-over.
pub fn set_aside(work: &Path, q: &Queued) {
    forget(work, q);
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
            enqueue(&w, &p, &Queued { revision_id: format!("r{i}"), parent: None, queued_at: at, source: None, unsure: false }).unwrap();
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
        enqueue(w, &p, &Queued { revision_id: rid.into(), parent: parent.map(String::from), queued_at: at, source: None, unsure: false }).unwrap();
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
