// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The person's own unit prices per element type, kept with the project.

use std::collections::BTreeMap;

use crate::{Error, MaterialRate, Model};

/// The project key the table is stored under: its stored text tells whether prices changed.
pub const TYPE_PRICE_KEY: &str = "type_price";
const KEY: &str = TYPE_PRICE_KEY;

impl Model {
    /// Unit price by type key; empty when none was typed or loaded.
    pub fn type_prices(&self) -> Result<BTreeMap<String, MaterialRate>, Error> {
        let Some(text) = self.ai_policy(KEY)? else { return Ok(BTreeMap::new()) };
        let rows: BTreeMap<String, (f64, String)> =
            serde_json::from_str(&text).map_err(|e| Error::Invalid(format!("bad {KEY} table: {e}")))?;
        Ok(rows.into_iter().map(|(k, (value, unit))| (k, MaterialRate { value, unit })).collect())
    }

    /// Replaces the price table; one undo step.
    pub fn set_type_prices(&mut self, prices: &BTreeMap<String, MaterialRate>) -> Result<(), Error> {
        let mut rows = BTreeMap::new();
        for (k, p) in prices {
            if !(p.value.is_finite() && p.value >= 0.0 && crate::RATE_UNITS.contains(&p.unit.as_str())) {
                return Err(Error::Invalid(format!("price of '{k}' needs a number of 0 or more and a unit")));
            }
            rows.insert(k.clone(), (p.value, p.unit.clone()));
        }
        let text = serde_json::to_string(&rows).map_err(|e| Error::Invalid(e.to_string()))?;
        self.policy_op("type_price", KEY, &text)
    }
}
