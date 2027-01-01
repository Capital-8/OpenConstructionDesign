// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Why a view leaves an element out or draws it as it does, and the one step that changes it.
//! View range, crop and section box are geometry, not settings, and are not answered here.

use super::{category_ids, eval, state, TemplateField, ViewFilterSpec, GFX_CATEGORIES};
use crate::phases::{PhaseFilter, PhaseIndex, PhaseShow, PhaseStatus, ViewKey, ViewPhase, PHASED};
use crate::{Error, FilterRule, Model, RuleOp};

/// One reason an element is not drawn in a view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HideCause {
    /// Hidden in this view by hand.
    ByHand,
    /// Its category is switched off.
    Category(&'static str),
    /// A view filter hides it: id and name.
    Filter(i64, String),
    /// The view's phase filter leaves it out.
    PhaseFilter,
    /// Built after the view's phase or demolished before it; with the phase that would show it,
    /// when asked about one element.
    OtherPhase(Option<i64>),
    /// An opening of a wall that is not drawn.
    HostWall(i64),
}

/// One setting that changes how an element is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LookCause {
    Filter(i64, String),
    /// A look set for the category, in the view or as the project's object style.
    Category(&'static str),
    Phase,
}

fn category_of(m: &Model, table: &str, id: i64) -> Result<Option<(&'static str, &'static str)>, Error> {
    for (cat, t) in GFX_CATEGORIES {
        if t == table && !category_ids(&m.db, cat, t, Some(&[id]))?.is_empty() {
            return Ok(Some((cat, t)));
        }
    }
    Ok(None)
}

/// The phase an element of another phase stands in: an opening needs its wall there too.
fn standing_phase(m: &Model, ix: &PhaseIndex, table: &str, id: i64, future: bool) -> Result<Option<i64>, Error> {
    let mut rows = vec![ix.get(table, id)];
    if table == "opening" {
        let wall: i64 = m.db.query_row("SELECT wall FROM opening WHERE id=?1", [id], |r| r.get(0))?;
        rows.push(ix.get("wall", wall));
    }
    let phases = rows.iter().filter_map(|e| if future { Some(e.created) } else { e.demolished });
    Ok(if future { phases.max_by_key(|p| ix.pos(*p)) } else { phases.min_by_key(|p| ix.pos(*p)) })
}

impl Model {
    /// What the view's settings hide, and how many elements each reason covers.
    pub fn view_hides(&self, v: ViewKey) -> Result<Vec<(HideCause, usize)>, Error> {
        let g = state(&self.db, v)?.effective;
        let mut out = vec![];
        let by_hand = self.view_hidden(v)?.len();
        if by_hand > 0 {
            out.push((HideCause::ByHand, by_hand));
        }
        for (cat, table) in GFX_CATEGORIES {
            if !g.category(v, cat).visible {
                let n = category_ids(&self.db, cat, table, None)?.len();
                if n > 0 {
                    out.push((HideCause::Category(cat), n));
                }
            }
        }
        for u in g.filters.iter().filter(|u| u.enabled && !u.visible) {
            if let Some(f) = super::load_filter(&self.db, u.filter)? {
                let n = eval::matching(self, &f.spec, None)?.len();
                if n > 0 {
                    out.push((HideCause::Filter(f.id, f.spec.name), n));
                }
            }
        }
        let (vp, ix) = (self.view_phase(v)?, self.phase_index()?);
        let (mut filtered, mut other) = (0, 0);
        for (cat, table) in GFX_CATEGORIES {
            if !PHASED.contains(&table) {
                continue;
            }
            for id in category_ids(&self.db, cat, table, None)? {
                if ix.show(table, id, vp) != PhaseShow::Hidden {
                    continue;
                }
                match ix.status(table, id, vp.phase) {
                    PhaseStatus::Future | PhaseStatus::Gone => other += 1,
                    _ => filtered += 1,
                }
            }
        }
        if filtered > 0 {
            out.push((HideCause::PhaseFilter, filtered));
        }
        if other > 0 {
            out.push((HideCause::OtherPhase(None), other));
        }
        Ok(out)
    }

    /// Every setting that keeps this element out of the view; empty means none does.
    pub fn why_hidden(&self, v: ViewKey, table: &str, id: i64) -> Result<Vec<HideCause>, Error> {
        let g = state(&self.db, v)?.effective;
        let mut out = vec![];
        if self.view_hidden(v)?.iter().any(|(t, e)| t == table && *e == id) {
            out.push(HideCause::ByHand);
        }
        let Some((cat, table)) = category_of(self, table, id)? else {
            return Ok(out);
        };
        if !g.category(v, cat).visible {
            out.push(HideCause::Category(cat));
        }
        for u in g.filters.iter().filter(|u| u.enabled && !u.visible) {
            if let Some(f) = super::load_filter(&self.db, u.filter)? {
                if !eval::matching(self, &f.spec, Some((table, id)))?.is_empty() {
                    out.push(HideCause::Filter(f.id, f.spec.name));
                }
            }
        }
        if PHASED.contains(&table) {
            let (vp, ix) = (self.view_phase(v)?, self.phase_index()?);
            if ix.show(table, id, vp) == PhaseShow::Hidden {
                out.push(match ix.status(table, id, vp.phase) {
                    s @ (PhaseStatus::Future | PhaseStatus::Gone) => {
                        HideCause::OtherPhase(standing_phase(self, &ix, table, id, s == PhaseStatus::Future)?)
                    }
                    _ => HideCause::PhaseFilter,
                });
            }
        }
        if table == "opening" {
            let wall: i64 = self.db.query_row("SELECT wall FROM opening WHERE id=?1", [id], |r| r.get(0))?;
            if !self.why_hidden(v, "wall", wall)?.is_empty() {
                out.push(HideCause::HostWall(wall));
            }
        }
        Ok(out)
    }

    /// The settings that change how this element is drawn; empty means it looks as modelled.
    pub fn why_looks(&self, v: ViewKey, table: &str, id: i64) -> Result<Vec<LookCause>, Error> {
        let Some((cat, table)) = category_of(self, table, id)? else {
            return Ok(vec![]);
        };
        let g = state(&self.db, v)?.effective;
        let mut out = vec![];
        for u in g.filters.iter().filter(|u| u.enabled && u.visible && !u.over.is_empty()) {
            if let Some(f) = super::load_filter(&self.db, u.filter)? {
                if !eval::matching(self, &f.spec, Some((table, id)))?.is_empty() {
                    out.push(LookCause::Filter(f.id, f.spec.name));
                }
            }
        }
        if !g.category(v, cat).over.is_empty() || self.object_styles()?.get(cat).is_some_and(|s| !s.is_empty()) {
            out.push(LookCause::Category(cat));
        }
        if PHASED.contains(&table) {
            let shown = self.phase_index()?.show(table, id, self.view_phase(v)?);
            if matches!(shown, PhaseShow::Halftone | PhaseShow::Dashed) {
                out.push(LookCause::Phase);
            }
        }
        Ok(out)
    }

    /// Whether the linked view template holds the setting behind this cause.
    pub fn hide_cause_locked(&self, v: ViewKey, c: &HideCause) -> Result<bool, Error> {
        let field = match c {
            HideCause::Category(_) => TemplateField::Categories,
            HideCause::Filter(..) => TemplateField::Filters,
            _ => return Ok(false),
        };
        Ok(state(&self.db, v)?.locked.contains(&field))
    }

    /// Lifts one cause in one undo step. A wall's openings follow the wall, so `HostWall`
    /// and a group of other phases change nothing here.
    pub fn view_show(&mut self, v: ViewKey, c: &HideCause) -> Result<(), Error> {
        match c {
            HideCause::ByHand => self.show_in_view(v).map(|_| ()),
            HideCause::Category(cat) => self.set_view_category_visible(v, cat, true),
            HideCause::Filter(id, _) => {
                let id = *id;
                self.edit_view_gfx(v, |g| g.filters.iter_mut().filter(|u| u.filter == id).for_each(|u| u.visible = true))
            }
            HideCause::PhaseFilter => {
                let vp = self.view_phase(v)?;
                self.set_view_phase(v, ViewPhase { filter: PhaseFilter::Off, ..vp })
            }
            HideCause::OtherPhase(Some(phase)) => {
                let vp = self.view_phase(v)?;
                self.set_view_phase(v, ViewPhase { phase: *phase, ..vp })
            }
            HideCause::OtherPhase(None) | HideCause::HostWall(_) => Ok(()),
        }
    }

    /// [`Self::view_show`] asked about one element: only it comes back from being hidden by hand,
    /// and a view moved to its phase drops a phase filter that would still leave it out.
    pub fn view_show_element(&mut self, v: ViewKey, table: &str, id: i64, c: &HideCause) -> Result<(), Error> {
        match c {
            HideCause::ByHand => self.show_element_in_view(v, table, id),
            HideCause::OtherPhase(Some(phase)) => {
                let vp = self.view_phase(v)?;
                let status = self.phase_index()?.status(table, id, *phase);
                let filter = if vp.filter.show(status) == PhaseShow::Hidden { PhaseFilter::Off } else { vp.filter };
                self.set_view_phase(v, ViewPhase { phase: *phase, filter })
            }
            _ => self.view_show(v, c),
        }
    }

    /// A filter made by picking an element: its category and, when it has one, its type.
    /// The caller names it and may edit it before it is stored.
    pub fn filter_from_element(&self, table: &str, id: i64) -> Result<Option<ViewFilterSpec>, Error> {
        let Some((cat, table)) = category_of(self, table, id)? else {
            return Ok(None);
        };
        let kind = eval::type_name(self, cat, table, id)?;
        Ok(Some(ViewFilterSpec {
            name: String::new(),
            categories: vec![cat.to_string()],
            any: false,
            rules: kind
                .map(|value| FilterRule { param: "type".into(), op: RuleOp::Eq, value })
                .into_iter()
                .collect(),
        }))
    }

    /// How many elements a filter, stored or still a draft, matches now.
    pub fn filter_match_count(&self, spec: &ViewFilterSpec) -> Result<usize, Error> {
        Ok(eval::matching(self, spec, None)?.len())
    }

    /// The settings of `v` that applying the template would change.
    pub fn template_changes(&self, template: i64, v: ViewKey) -> Result<Vec<TemplateField>, Error> {
        let tpl = super::need_template(&self.db, template)?;
        let st = state(&self.db, v)?;
        Ok(tpl
            .fields
            .iter()
            .copied()
            .filter(|f| !st.locked.contains(f) && !f.same(&st.own, &tpl.spec))
            .collect())
    }
}

#[cfg(test)]
#[path = "why_tests.rs"]
mod tests;
