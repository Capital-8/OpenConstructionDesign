// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! What the window shows and hides besides the saved view: temporary hiding and isolation,
//! hidden categories, parts hidden for good. A file beside the copy carries it to the program
//! that paints a picture (`--shown FILE`).

use serde::{Deserialize, Serialize};

use super::saved::{sel_from_key, sel_key};
use super::TempCats;
use crate::editor::Sel;
use crate::isolate::{Part, Temp};
use crate::links_ui::pick::Named;
use crate::shell::EditorApp;

type Keys = Vec<(String, i64)>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Set {
    Hide(Keys),
    Isolate(Keys),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    temp: Option<Set>,
    /// Elements without `Sel` in the temporary set.
    parts: Vec<Part>,
    hidden_parts: Vec<Part>,
    /// Elements of linked models in the temporary set, and those hidden for good.
    links: Vec<Named>,
    /// Taken out of the isolation by hiding.
    #[serde(default)]
    less: Keys,
    #[serde(default)]
    less_parts: Vec<Part>,
    hidden_links: Vec<Named>,
    cats: Option<TempCats>,
}

impl Shown {
    pub fn of(a: &EditorApp) -> Shown {
        let vis = &a.plan.b.vis;
        let keys = |s: &std::collections::HashSet<Sel>| s.iter().copied().filter_map(sel_key).collect();
        Shown {
            temp: match &vis.temp {
                Temp::Off => None,
                Temp::Hide(s) => Some(Set::Hide(keys(s))),
                Temp::Isolate(s) => Some(Set::Isolate(keys(s))),
            },
            parts: vis.parts.iter().copied().collect(),
            hidden_parts: vis.hidden_parts.iter().copied().collect(),
            links: a.links.names(&vis.links),
            less: keys(&vis.less.sels),
            less_parts: vis.less.parts.iter().copied().collect(),
            hidden_links: a.links.names(&vis.hidden_links),
            cats: a.view.nav.temp.clone(),
        }
    }

    /// Hides the same in `a`; opening a saved view ends temporary hiding, so this comes after it.
    pub fn apply(&self, a: &mut EditorApp) {
        let sels = |k: &Keys| k.iter().filter_map(|(k, id)| sel_from_key(k, *id)).collect();
        let vis = &mut a.plan.b.vis;
        vis.temp = match &self.temp {
            None => Temp::Off,
            Some(Set::Hide(k)) => Temp::Hide(sels(k)),
            Some(Set::Isolate(k)) => Temp::Isolate(sels(k)),
        };
        vis.less = crate::isolate::Less { sels: sels(&self.less), parts: self.less_parts.iter().copied().collect() };
        vis.parts = self.parts.iter().copied().collect();
        vis.hidden_parts = self.hidden_parts.iter().copied().collect();
        a.view.nav.temp = self.cats.clone();
    }

    /// The part of [`Shown::apply`] that needs the linked models loaded. Returns the links that
    /// no longer have a hidden or kept element.
    pub fn apply_links(&self, a: &mut EditorApp) -> Vec<String> {
        let (links, mut lost) = a.links.find(&self.links);
        let (hidden, more) = a.links.find(&self.hidden_links);
        lost.extend(more);
        (a.plan.b.vis.links, a.plan.b.vis.hidden_links) = (std::sync::Arc::new(links), std::sync::Arc::new(hidden));
        lost.into_iter().collect()
    }

    pub fn write(&self, to: &std::path::Path) -> Result<(), String> {
        let text = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        std::fs::write(to, text).map_err(|e| e.to_string())
    }

    pub fn read(from: &str) -> Result<Shown, String> {
        let text = std::fs::read(from).map_err(|e| format!("--shown {from}: {e}"))?;
        serde_json::from_slice(&text).map_err(|e| format!("--shown {from}: {e}"))
    }
}
