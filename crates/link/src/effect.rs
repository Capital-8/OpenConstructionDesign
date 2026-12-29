// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! What a revision would do to the schedule (`ddc-schedule-impact/1`) and to the take-off for
//! purchasing (`ddc-procurement-impact/1`) in the ERP: dry runs, shown only.

use serde::Deserialize;

use crate::loose::{list, num, part, text, yes};
use crate::LinkError;

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct ActivityChange {
    #[serde(deserialize_with = "text")]
    pub label: Option<String>,
    #[serde(deserialize_with = "text")]
    pub storey: Option<String>,
    /// Whole working days.
    #[serde(deserialize_with = "num")]
    pub delta_days: Option<f64>,
    #[serde(deserialize_with = "num")]
    pub new_days: Option<f64>,
    /// The duration was set by hand in the ERP and stays.
    #[serde(deserialize_with = "yes", rename = "override")]
    pub by_hand: Option<bool>,
    #[serde(deserialize_with = "part")]
    pub provenance: Option<Basis>,
}

/// What the ERP worked a duration out from.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Basis {
    #[serde(deserialize_with = "num")]
    pub quantity: Option<f64>,
    #[serde(deserialize_with = "text")]
    pub quantity_unit: Option<String>,
    #[serde(deserialize_with = "num")]
    pub labour_h_per_unit: Option<f64>,
    #[serde(deserialize_with = "text")]
    pub rate_unit: Option<String>,
    #[serde(deserialize_with = "num")]
    pub crew: Option<f64>,
    #[serde(deserialize_with = "num")]
    pub hours_per_day: Option<f64>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct ScheduleTotals {
    #[serde(deserialize_with = "text")]
    pub current_finish: Option<String>,
    #[serde(deserialize_with = "text")]
    pub after_finish: Option<String>,
    #[serde(deserialize_with = "num")]
    pub delta_days: Option<f64>,
}

/// A work the ERP has no duration for or does not plan, with the reason in its words.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Unrated {
    #[serde(deserialize_with = "text")]
    pub label: Option<String>,
    #[serde(deserialize_with = "text", alias = "missing")]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct ScheduleImpact {
    #[serde(deserialize_with = "text")]
    schema: Option<String>,
    #[serde(deserialize_with = "text")]
    revision_id: Option<String>,
    /// False: the project has no schedule to compare with.
    #[serde(deserialize_with = "yes")]
    pub schedule: Option<bool>,
    #[serde(deserialize_with = "list")]
    pub rows: Vec<ActivityChange>,
    #[serde(deserialize_with = "part")]
    pub totals: Option<ScheduleTotals>,
    #[serde(deserialize_with = "list")]
    pub rate_missing: Vec<Unrated>,
    #[serde(deserialize_with = "list")]
    pub not_scheduled: Vec<Unrated>,
    #[serde(deserialize_with = "yes")]
    pub complete: Option<bool>,
}

/// A tender package of the ERP.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Package {
    #[serde(deserialize_with = "text")]
    pub id: Option<String>,
    #[serde(deserialize_with = "text")]
    pub name: Option<String>,
    #[serde(deserialize_with = "text")]
    pub status: Option<String>,
}

impl Package {
    /// Bidders have it already.
    pub fn issued(&self) -> bool {
        matches!(self.status.as_deref(), Some("issued" | "collecting" | "evaluating" | "awarded" | "closed"))
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct TakeoffChange {
    #[serde(deserialize_with = "text")]
    pub label: Option<String>,
    #[serde(deserialize_with = "text")]
    pub unit: Option<String>,
    #[serde(deserialize_with = "num")]
    pub current_quantity: Option<f64>,
    #[serde(deserialize_with = "num")]
    pub new_quantity: Option<f64>,
    #[serde(deserialize_with = "num")]
    pub quantity_delta: Option<f64>,
    #[serde(deserialize_with = "part")]
    pub package: Option<Package>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct TakeoffTotals {
    #[serde(deserialize_with = "num")]
    pub packages_affected: Option<f64>,
    #[serde(deserialize_with = "num")]
    pub packages_new: Option<f64>,
    #[serde(deserialize_with = "num")]
    pub issued_packages_affected: Option<f64>,
}

/// Quantities only: this answer never holds prices or orders.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct ProcurementImpact {
    #[serde(deserialize_with = "text")]
    schema: Option<String>,
    #[serde(deserialize_with = "text")]
    revision_id: Option<String>,
    /// False: the project has no take-off yet.
    #[serde(deserialize_with = "yes")]
    pub procurement: Option<bool>,
    #[serde(deserialize_with = "list")]
    pub rows: Vec<TakeoffChange>,
    #[serde(deserialize_with = "part")]
    pub totals: Option<TakeoffTotals>,
}

fn check(what: &str, schema: &Option<String>, got: &Option<String>, revision_id: &str) -> Result<(), LinkError> {
    if schema.as_deref() != Some(what) {
        let s: String = schema.as_deref().unwrap_or_default().chars().take(40).collect();
        return Err(LinkError::Protocol(format!("{what}: schema '{s}'")));
    }
    if got.as_deref().is_some_and(|g| g != revision_id) {
        return Err(LinkError::Protocol(format!("{what}: the answer is for another revision")));
    }
    Ok(())
}

impl ScheduleImpact {
    pub(crate) fn check(self, revision_id: &str) -> Result<Self, LinkError> {
        check("ddc-schedule-impact/1", &self.schema, &self.revision_id, revision_id)?;
        Ok(self)
    }
}

impl ProcurementImpact {
    pub(crate) fn check(self, revision_id: &str) -> Result<Self, LinkError> {
        check("ddc-procurement-impact/1", &self.schema, &self.revision_id, revision_id)?;
        Ok(self)
    }
}
