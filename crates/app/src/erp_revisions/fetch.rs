// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Revisions of the linked project and what changed in each, read from the ERP over the routes
//! it has today. Only on a press; nothing is sent and no lock is taken.

use std::path::Path;
use std::sync::Arc;

use ddc_link::{Client, ErpUrl, Impact, LinkError, ProcurementImpact, RevisionView, ScheduleImpact, TokenStore};
use serde::Deserialize;

use crate::jobs::Progress;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevStatus {
    Shared,
    Published,
    Rejected,
    Archived,
}

/// Differences left out are not known; an empty list says there are none.
#[derive(Clone, Debug, PartialEq)]
pub struct Revision {
    pub revision_id: String,
    pub number: u32,
    pub status: RevStatus,
    pub created_at: String,
    pub message: Option<String>,
    pub added: Option<Vec<String>>,
    pub changed: Option<Vec<String>>,
    pub removed: Option<Vec<String>>,
    /// What the revision does to the estimate in the ERP; `None` until asked.
    pub cost: Option<Cost>,
    /// What it does to the schedule and to the take-off for purchasing; `None` until asked.
    pub time: Option<Effect<ScheduleImpact>>,
    pub buy: Option<Effect<ProcurementImpact>>,
}

/// One more answer of the ERP about a revision.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect<T> {
    /// The ERP has no such route (an older one).
    NoRoute,
    Failed(String),
    Told(T),
}

impl<T> Effect<T> {
    fn of(r: Result<Option<T>, String>) -> Effect<T> {
        match r {
            Ok(Some(t)) => Effect::Told(t),
            Ok(None) => Effect::NoRoute,
            Err(e) => Effect::Failed(e),
        }
    }
}

/// The answer of the ERP about the estimate of a revision.
#[derive(Clone, Debug, PartialEq)]
pub enum Cost {
    /// The ERP has no such route (an older one).
    NoRoute,
    Failed(String),
    /// Positions with the largest change of cost first.
    Told(Impact),
}

/// A decimal the ERP wrote; 0 when it is not one.
pub fn dec(s: &str) -> f64 {
    ddc_model::num_text::parse_invariant(s).unwrap_or(0.0)
}

fn link_json(model: &Path) -> Option<serde_json::Value> {
    let raw = std::fs::read(model.parent()?.join("link.json")).ok()?;
    serde_json::from_slice(&raw).ok()
}

/// The project of the ERP work folder the model lies in.
pub fn linked_project(model: &Path) -> Option<String> {
    link_json(model)?["project_id"].as_str().map(String::from)
}

/// Address of the ERP of the work folder the model lies in.
pub fn linked_base(model: &Path) -> Option<String> {
    let v = link_json(model)?;
    Some(ErpUrl::parse(v["erp_url"].as_str()?).ok()?.base)
}

/// Where revisions come from: the ERP, or a fixed list in a test.
pub trait Source {
    fn revisions(&self) -> Result<Vec<Revision>, String>;
    /// `diff.json` of a revision; `None` when the revision has none (the first one).
    fn diff(&self, revision_id: &str) -> Result<Option<Vec<u8>>, String>;
    /// `ddc-impact/1` of a revision; `None` when the ERP has no such route.
    fn impact(&self, _revision_id: &str) -> Result<Option<Impact>, String> {
        Ok(None)
    }
    fn schedule(&self, _revision_id: &str) -> Result<Option<ScheduleImpact>, String> {
        Ok(None)
    }
    fn procurement(&self, _revision_id: &str) -> Result<Option<ProcurementImpact>, String> {
        Ok(None)
    }
}

#[derive(Deserialize)]
struct Change {
    element_key: String,
}

/// The part of `ddc-diff/1` the colours need.
#[derive(Deserialize)]
struct Diff {
    schema: String,
    added: Vec<String>,
    changed: Vec<Change>,
    removed: Vec<String>,
}

/// Newest first.
pub fn list(s: &dyn Source) -> Result<Vec<Revision>, String> {
    let mut v = s.revisions()?;
    v.sort_by(|a, b| b.number.cmp(&a.number));
    Ok(v)
}

/// `r` with the element keys its `diff.json` names.
pub fn with_diff(s: &dyn Source, mut r: Revision) -> Result<Revision, String> {
    let Some(bytes) = s.diff(&r.revision_id)? else {
        return Ok(r);
    };
    let d: Diff = serde_json::from_slice(&bytes).map_err(|e| format!("diff.json: {e}"))?;
    if d.schema != "ddc-diff/1" {
        return Err(format!(
            "diff.json: {}",
            d.schema.chars().take(40).collect::<String>()
        ));
    }
    r.added = Some(d.added);
    r.changed = Some(d.changed.into_iter().map(|k| k.element_key).collect());
    r.removed = Some(d.removed);
    Ok(r)
}

/// `r` with what it does to the estimate. A failure here leaves the differences as they are.
pub fn with_cost(s: &dyn Source, mut r: Revision) -> Revision {
    r.cost = Some(match s.impact(&r.revision_id) {
        Ok(None) => Cost::NoRoute,
        Err(e) => Cost::Failed(e),
        Ok(Some(mut i)) => {
            let size = |x: &ddc_link::ImpactRow| dec(&x.cost_delta).abs();
            i.rows.sort_by(|a, b| size(b).total_cmp(&size(a)));
            Cost::Told(i)
        }
    });
    r
}

/// `r` with what it does to the schedule and to purchasing; each may fail on its own.
pub fn with_effects(s: &dyn Source, mut r: Revision) -> Revision {
    r.time = Some(Effect::of(s.schedule(&r.revision_id).map(|t| {
        t.map(|mut t| {
            let size = |x: &ddc_link::ActivityChange| x.delta_days.unwrap_or(0.0).abs();
            t.rows.sort_by(|a, b| size(b).total_cmp(&size(a)));
            t
        })
    })));
    r.buy = Some(Effect::of(s.procurement(&r.revision_id)));
    r
}

/// The ERP the model was opened from, with the key kept on this computer.
pub struct Erp {
    client: Client,
    project: String,
    told: Arc<Progress>,
    url: ErpUrl,
    /// What a 404 of the ERP means, for the person.
    gone: String,
    /// An answer was 401.
    refused: std::sync::atomic::AtomicBool,
}

impl Erp {
    /// `base`: the address the person agreed to. `Ok(None)`: no key for it on this computer.
    pub fn open(base: &str, project: &str, keys: &dyn TokenStore) -> Result<Option<Erp>, String> {
        let text = |e: LinkError| e.to_string();
        let url = ErpUrl::parse(base).map_err(text)?;
        let linked = ddc_link::resume(&url, project, keys).map_err(text)?;
        Ok(linked.map(|l| Erp {
            client: l.client,
            project: project.to_string(),
            told: Progress::new(),
            url,
            gone: String::new(),
            refused: Default::default(),
        }))
    }

    fn text(&self, e: LinkError) -> String {
        match e {
            LinkError::Unauthorized => self.refused.store(true, std::sync::atomic::Ordering::Relaxed),
            LinkError::NotFound(_) if !self.gone.is_empty() => return self.gone.clone(),
            _ => {}
        }
        e.to_string()
    }

    /// A key the ERP refused leaves `keys`. True: it was refused and is still there.
    pub fn key_stays(&self, keys: &dyn TokenStore) -> bool {
        self.refused.load(std::sync::atomic::Ordering::Relaxed)
            && ddc_link::drop_refused(&LinkError::Unauthorized, &self.url, &self.project, keys)
    }

    /// `gone`: the words for "not there, or no access".
    pub fn saying(mut self, gone: String) -> Erp {
        self.gone = gone;
        self
    }

    /// Steps and counts go to `c`, and its Cancel stops the reading.
    pub fn telling(mut self, c: &Arc<Progress>) -> Erp {
        self.told = c.clone();
        self
    }

    /// The answer of a route an older ERP may not have.
    fn optional<T>(&self, r: Result<T, LinkError>) -> Result<Option<T>, String> {
        match r {
            Ok(t) => Ok(Some(t)),
            Err(LinkError::NoRoute(_)) => Ok(None),
            Err(e) => Err(self.text(e)),
        }
    }

    fn step(&self, key: &'static str, lo: f32, hi: f32, bytes: bool) -> impl Fn(u64, u64) -> bool + '_ {
        self.told.phase(key, lo, hi);
        self.told.set_bytes(bytes);
        move |done, total| {
            self.told.set_total(total);
            self.told.set(done);
            !self.told.is_cancelled()
        }
    }
}

/// Steps of the reading in the task card.
pub const STAGES: &[&str] = &["erp.step.connect", "erp_revs.step.list", "erp_revs.step.diff", "erp_revs.step.cost", "erp_revs.time.title", "erp_revs.buy.title"];

fn revision(v: RevisionView) -> Result<Revision, String> {
    let status = match v.status.as_str() {
        "shared" => RevStatus::Shared,
        "published" => RevStatus::Published,
        "rejected" => RevStatus::Rejected,
        "archived" => RevStatus::Archived,
        s => {
            return Err(format!(
                "revision {}: {}",
                v.number,
                s.chars().take(40).collect::<String>()
            ))
        }
    };
    Ok(Revision {
        revision_id: v.revision_id,
        number: v.number,
        status,
        created_at: v.created_at,
        message: Some(v.message).filter(|m| !m.is_empty()),
        added: None,
        changed: None,
        removed: None,
        cost: None,
        time: None,
        buy: None,
    })
}

impl Source for Erp {
    fn revisions(&self) -> Result<Vec<Revision>, String> {
        let all = self
            .client
            .revisions_with(&self.project, &self.step(STAGES[1], 0.1, 1.0, false))
            .map_err(|e| self.text(e))?;
        all.into_iter().map(revision).collect()
    }

    fn diff(&self, revision_id: &str) -> Result<Option<Vec<u8>>, String> {
        match self.client.download_with(revision_id, "diff.json", &self.step(STAGES[2], 0.1, 0.7, true)) {
            Ok(b) => Ok(Some(b)),
            Err(LinkError::NotFound(_)) => Ok(None),
            Err(e) => Err(self.text(e)),
        }
    }

    fn impact(&self, revision_id: &str) -> Result<Option<Impact>, String> {
        let _ = self.step(STAGES[3], 0.7, 0.8, false);
        self.optional(self.client.impact(revision_id))
    }

    fn schedule(&self, revision_id: &str) -> Result<Option<ScheduleImpact>, String> {
        let _ = self.step(STAGES[4], 0.8, 0.9, false);
        self.optional(self.client.schedule_impact(revision_id))
    }

    fn procurement(&self, revision_id: &str) -> Result<Option<ProcurementImpact>, String> {
        let _ = self.step(STAGES[5], 0.9, 1.0, false);
        self.optional(self.client.procurement_impact(revision_id))
    }
}
