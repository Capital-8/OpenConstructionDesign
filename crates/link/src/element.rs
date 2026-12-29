// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! What the ERP holds about single elements: the priced works of a revision (`ddc-lines/1`), and
//! quantities, documents and open remarks (`element-context`). Shown only; kept in the ERP.

use std::collections::HashMap;

use serde::Deserialize;

use crate::loose::{list, num, text};
use crate::LinkError;

/// Most elements the ERP takes in one question.
pub const KEYS_MAX: usize = 500;

/// Most documents or remarks one answer holds; it does not say when there are more.
pub const CONTEXT_MAX: usize = 50;

/// One work on an element. `quantity` and `total` belong to the whole position, `share` to the
/// element. A price the ERP does not have is `None`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Work {
    #[serde(deserialize_with = "text")]
    pub text: Option<String>,
    #[serde(deserialize_with = "num")]
    pub quantity: Option<f64>,
    #[serde(deserialize_with = "text")]
    pub unit: Option<String>,
    #[serde(deserialize_with = "num")]
    pub unit_rate: Option<f64>,
    #[serde(deserialize_with = "num")]
    pub total: Option<f64>,
    #[serde(deserialize_with = "num")]
    pub shared_by: Option<f64>,
    #[serde(deserialize_with = "num")]
    pub share: Option<f64>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct LineRow {
    #[serde(deserialize_with = "text")]
    pub element_key: Option<String>,
    /// `priced`, `unpriced`, or `changed`: the prices come from another revision.
    #[serde(deserialize_with = "text")]
    pub state: Option<String>,
    #[serde(deserialize_with = "list")]
    pub works: Vec<Work>,
}

impl LineRow {
    /// Cost of the element; `None` as soon as one work has no price.
    pub fn cost(&self) -> Option<f64> {
        if self.works.is_empty() {
            return None;
        }
        self.works.iter().map(|w| w.share).sum()
    }

    pub fn unpriced(&self) -> usize {
        self.works.iter().filter(|w| w.share.is_none()).count()
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct LinesPage {
    #[serde(deserialize_with = "text")]
    schema: Option<String>,
    #[serde(deserialize_with = "text")]
    pub currency: Option<String>,
    #[serde(deserialize_with = "num")]
    part: Option<f64>,
    #[serde(deserialize_with = "num")]
    parts: Option<f64>,
    #[serde(deserialize_with = "list")]
    pub rows: Vec<LineRow>,
}

impl LinesPage {
    pub(crate) fn check(self, part: u64) -> Result<Self, LinkError> {
        if self.schema.as_deref() != Some("ddc-lines/1") {
            let s: String = self.schema.unwrap_or_default().chars().take(40).collect();
            return Err(LinkError::Protocol(format!("lines schema '{s}'")));
        }
        if self.part.is_some_and(|p| p as u64 != part) {
            return Err(LinkError::Protocol("the lines are of another part than asked".into()));
        }
        Ok(self)
    }

    pub(crate) fn parts(&self) -> u64 {
        self.parts.map_or(1, |p| p as u64).max(1)
    }
}

/// All parts joined, by element key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinesBook {
    pub currency: Option<String>,
    pub by_key: HashMap<String, LineRow>,
}

/// The model's quantity of one kind; `kind` carries the unit (`area_m2`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Quantity {
    #[serde(deserialize_with = "text")]
    pub kind: Option<String>,
    #[serde(deserialize_with = "num")]
    pub value: Option<f64>,
}

/// A document or an open remark, with its page in the ERP.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Entry {
    #[serde(deserialize_with = "text", alias = "document_id")]
    pub id: Option<String>,
    #[serde(deserialize_with = "text", alias = "title")]
    pub name: Option<String>,
    #[serde(deserialize_with = "text")]
    pub due: Option<String>,
    #[serde(deserialize_with = "text")]
    pub url: Option<String>,
}

/// Elements without a quantity of this kind: they are not in its sum.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Lacking {
    #[serde(deserialize_with = "text")]
    pub kind: Option<String>,
    #[serde(deserialize_with = "num")]
    pub elements: Option<f64>,
}

/// Quantities are sums over all the elements asked for.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct ElementContext {
    /// How many of the asked elements the published revision has.
    #[serde(deserialize_with = "num")]
    pub found: Option<f64>,
    #[serde(deserialize_with = "list")]
    pub quantities: Vec<Quantity>,
    #[serde(deserialize_with = "list")]
    pub empty: Vec<Lacking>,
    #[serde(deserialize_with = "list")]
    pub documents: Vec<Entry>,
    #[serde(deserialize_with = "list")]
    pub remarks: Vec<Entry>,
    /// An answer was full: there may be more documents, more remarks.
    #[serde(skip)]
    pub more: (bool, bool),
}

fn join(mine: &mut Vec<Entry>, new: Vec<Entry>) {
    for e in new {
        // one document or remark can belong to elements of two questions
        if e.id.is_none() || !mine.iter().any(|m| m.id == e.id) {
            mine.push(e);
        }
    }
}

impl ElementContext {
    pub(crate) fn full(mut self) -> Self {
        self.more = (self.documents.len() >= CONTEXT_MAX, self.remarks.len() >= CONTEXT_MAX);
        self
    }

    /// Adds the answer about other elements. A sum that lacks a part is no sum: it becomes `None`.
    pub(crate) fn add(&mut self, o: ElementContext) {
        self.found = self.found.zip(o.found).map(|(a, b)| a + b);
        for q in o.quantities {
            match self.quantities.iter_mut().find(|m| m.kind == q.kind) {
                Some(m) => m.value = m.value.zip(q.value).map(|(a, b)| a + b),
                None => self.quantities.push(q),
            }
        }
        self.empty.extend(o.empty);
        join(&mut self.documents, o.documents);
        join(&mut self.remarks, o.remarks);
        self.more = (self.more.0 || o.more.0, self.more.1 || o.more.1);
    }
}
