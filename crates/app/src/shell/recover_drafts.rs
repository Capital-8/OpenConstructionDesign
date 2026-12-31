// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Family edits that are not in the model yet. They are kept beside the working file, every
//! recovery copy takes them along, and a restore opens them again.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use web_time::Instant;

use crate::family_editor::keep as docs;
use crate::family_inplace::{self as inplace, KeptEdit};
use crate::shell::EditorApp;

/// Typing is written at most this often; the start and the end of an edit in place at once.
const EVERY: Duration = Duration::from_secs(2);

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Drafts {
    docs: Vec<docs::KeptDoc>,
    in_place: Option<KeptEdit>,
}

/// What lies beside the working file now.
#[derive(Default)]
pub(crate) struct Written {
    work: Option<PathBuf>,
    /// `None`: no drafts.
    mark: Option<u64>,
    in_place: Option<(i64, i64)>,
    at: Option<Instant>,
}

fn mark_now() -> Option<u64> {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let edited = docs::mark(&mut h);
    let edit = inplace::session_key();
    edit.hash(&mut h);
    (edited || edit.is_some()).then(|| h.finish())
}

fn write(work: &Path) {
    let d = Drafts { docs: docs::collect(), in_place: inplace::kept() };
    let some = !d.docs.is_empty() || d.in_place.is_some();
    let body = some.then(|| serde_json::to_string(&d).ok()).flatten();
    if let Err(e) = ddc_model::write_drafts(work, body.as_deref()) {
        eprintln!("drafts beside {}: {e}", work.display());
    }
}

/// Every frame: the file beside the working copy follows the open drafts.
pub(crate) fn tick(a: &mut EditorApp, ctx: &egui::Context) {
    let Some(work) = a.ed.project.work_path().map(Path::to_path_buf) else {
        return;
    };
    let w = &mut a.autosave.drafts;
    if w.work.as_ref() != Some(&work) {
        *w = Written { work: Some(work.clone()), ..Default::default() };
    }
    let mark = mark_now();
    if mark == w.mark {
        return;
    }
    let edit = inplace::session_key();
    let gone = w.at.map_or(EVERY, |t| t.elapsed());
    if mark.is_some() && edit == w.in_place && gone < EVERY {
        ctx.request_repaint_after(EVERY - gone);
        return;
    }
    write(&work);
    (w.mark, w.in_place, w.at) = (mark, edit, Some(Instant::now()));
}

/// After a caught panic. The family window may have been taken apart by it: then the last
/// file stays as it is.
pub(crate) fn on_crash(a: &EditorApp) {
    if let Some(work) = a.ed.project.work_path() {
        if !docs::collect().is_empty() {
            write(work);
        }
    }
}

/// The drafts a recovery copy carries.
pub(crate) fn of_copy(snap: &Path) -> Drafts {
    ddc_model::snapshot_drafts(snap)
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Opens them again on the model restored from that copy.
pub(crate) fn bring_back(a: &mut EditorApp, d: Drafts) {
    docs::bring_back(&a.ed.model, d.docs);
    if let Some(k) = d.in_place {
        inplace::resume(a, k);
    }
}
