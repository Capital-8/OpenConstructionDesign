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

/// A work the ERP has no duration for: it is missing from the result.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Unrated {
    #[serde(deserialize_with = "text")]
    pub label: Option<String>,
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
    #[serde(deserialize_with = "yes")]
    pub complete: Option<bool>,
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
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct TakeoffTotals {
    #[serde(deserialize_with = "num")]
    pub packages_affected: Option<f64>,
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
