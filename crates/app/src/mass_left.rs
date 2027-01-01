// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A form changed and something made from it did not follow: one toast says how many and
//! offers "Select".

use crate::fault::Said;
use crate::shell::EditorApp;
use ddc_ui::notify::Level;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

/// Command of the toast button; the shell runs [`fire`] for it.
pub const CMD: &str = "mass.left_select";
/// The button that puts elements edited by hand back on their form.
pub const FOLLOW_CMD: &str = "mass.follow_form";
/// The button that selects those same elements.
pub const SHOW_CMD: &str = "mass.kept_show";

type Item = (String, i64);

/// A form and the floors on its storeys; the file path keeps two documents apart.
type Floors = BTreeMap<(Option<String>, i64), (ddc_model::Form, BTreeSet<i64>)>;

thread_local! {
    static FLOORS: RefCell<Floors> = RefCell::new(Floors::new());
    static KEPT: RefCell<(Option<String>, Vec<Item>)> = const { RefCell::new((None, Vec::new())) };
    static SEEN: RefCell<BTreeSet<Item>> = const { RefCell::new(BTreeSet::new()) };
}

/// Those left behind since the last look; nothing for a change nobody made by hand.
fn fresh(now: &BTreeSet<Item>, seen: &BTreeSet<Item>, by_hand: bool) -> Vec<Item> {
    match by_hand {
        true => now.difference(seen).cloned().collect(),
        false => vec![],
    }
}

/// Levels that got a floor in the step that changed their form.
fn followed(a: &EditorApp) -> BTreeSet<i64> {
    let mut now = Floors::new();
    let mut out = BTreeSet::new();
    let doc = a.ed.model.db_path();
    for id in a.ed.model.masses().unwrap_or_default() {
        let hosts = a.ed.model.mass_hosts(id).unwrap_or_default();
        let floors: Vec<_> = hosts.iter().filter(|h| h.floor_level.is_some()).collect();
        let (false, Ok(spec)) = (floors.is_empty(), a.ed.model.mass(id)) else { continue };
        FLOORS.with(|s| {
            if let Some((_, had)) = s.borrow().get(&(doc.clone(), id)).filter(|o| o.0 != spec.form) {
                out.extend(floors.iter().filter(|h| !had.contains(&h.id)).filter_map(|h| h.floor_level));
            }
        });
        now.insert((doc.clone(), id), (spec.form, floors.iter().map(|h| h.id).collect()));
    }
    FLOORS.with(|s| *s.borrow_mut() = now);
    out
}

/// Called after the model changed.
pub fn after_change(a: &mut EditorApp) {
    let kept = a.ed.model.take_mass_kept();
    if !kept.is_empty() {
        let text = crate::tr("status.mass.kept_edited", &[("n", &kept.len().to_string())]);
        let label = crate::tr("undo.mass.follow", &[]);
        let names: Vec<String> = (kept.iter().take(5))
            .map(|(k, id)| format!("{} #{id}", a.sh.cat.t(&format!("ai.ctx.cat.{k}"))))
            .collect();
        let more = if kept.len() > names.len() { ", \u{2026}" } else { "" };
        KEPT.with(|k| *k.borrow_mut() = (a.ed.model.db_path(), kept));
        a.sh.toasts.push_cmd(Level::Warning, text, label, FOLLOW_CMD);
        let shown = format!("{}{more}", names.join(", "));
        a.sh.toasts.push_cmd(Level::Info, shown, crate::tr("query.pal.select", &[]), SHOW_CMD);
    }
    let added = followed(a);
    if !added.is_empty() && a.ed.top_entry().is_some() {
        let names: Vec<String> = a.ed.levels().into_iter().filter(|l| added.contains(&l.0)).map(|l| l.1).collect();
        let text = crate::tr("status.mass.floors_followed", &[("levels", &names.join(", "))]);
        a.sh.toasts.push(Level::Info, text, None);
    }
    let Ok(now) = a.ed.model.mass_left() else { return };
    let now: BTreeSet<Item> = now.into_iter().collect();
    // a model just opened has nothing to undo: what it holds was left before, not now
    let by_hand = a.ed.top_entry().is_some();
    let total = now.len().to_string();
    let new = SEEN.with(|s| {
        let new = fresh(&now, &s.borrow(), by_hand);
        *s.borrow_mut() = now;
        new
    });
    if new.is_empty() {
        return;
    }
    let text = crate::tr("status.mass.left_behind", &[("n", &total)]);
    let label = crate::tr("query.pal.select", &[]);
    a.sh.toasts.push_cmd(Level::Warning, text, label, CMD);
}

/// The toast button: selects what is left now, so an older toast is never out of date.
pub fn fire(a: &mut EditorApp) {
    let items = a.ed.model.mass_left().unwrap_or_default();
    let picked: Vec<_> = items.iter().filter_map(|(k, id)| crate::clip_tools::sel_of(k, *id)).collect();
    if !picked.is_empty() {
        a.ed.selection = picked;
    }
}

pub fn show(a: &mut EditorApp) {
    let (doc, items) = KEPT.with(|k| k.borrow().clone());
    if doc == a.ed.model.db_path() {
        let picked: Vec<_> = items.iter().filter_map(|(k, id)| crate::clip_tools::sel_of(k, *id)).collect();
        if !picked.is_empty() {
            a.ed.selection = picked;
        }
    }
}

/// The other button: only now is what was edited by hand written over.
pub fn follow(a: &mut EditorApp) {
    let (doc, items) = KEPT.with(|k| std::mem::take(&mut *k.borrow_mut()));
    // an old button in another project would find other elements under the same numbers
    if items.is_empty() || doc != a.ed.model.db_path() {
        return;
    }
    let rec = crate::editor::Rec::new("undo.mass.follow", move |m| m.follow_form(&items).map(|()| 1));
    if let Err(e) = a.ed.apply_ext(rec) {
        a.ed.status = Some(e.in_words().to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_a_hand_edit_newly_left_is_offered() {
        let one: BTreeSet<Item> = [("wall".to_string(), 1)].into();
        let two: BTreeSet<Item> = [("wall".to_string(), 1), ("slab".to_string(), 2)].into();
        assert_eq!(fresh(&two, &one, true), vec![("slab".to_string(), 2)]);
        assert!(fresh(&two, &two, true).is_empty());
        assert!(fresh(&two, &one, false).is_empty());
    }
}
