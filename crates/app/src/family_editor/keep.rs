// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The edited documents of the family editor as plain data, for the recovery copy.

use std::hash::{Hash, Hasher};

use ddc_geom::component::doc::FamDoc;
use ddc_model::Model;
use serde::{Deserialize, Serialize};

use super::{ai_draft, with, Session, STATE};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct KeptDoc {
    text: String,
    /// Text of the Text tab that was not applied yet.
    typed: Option<String>,
    dirty: bool,
    family: Option<i64>,
    draft: Option<i64>,
    ty: Option<String>,
    overwrite_types: bool,
    /// What an assistant's draft is compared with.
    ai_base: Option<String>,
}

/// Feeds the edited documents to `h`; false when there are none.
pub(crate) fn mark(h: &mut impl Hasher) -> bool {
    STATE.with(|s| {
        let Ok(st) = s.try_borrow() else { return false };
        let mut any = false;
        for d in st.docs.iter().filter(|d| d.edited()) {
            any = true;
            (d.serial, d.doc.text(), d.typed().then_some(&d.f.raw), d.doc.dirty).hash(h);
            (d.family, d.draft, &d.ty, d.overwrite_types).hash(h);
        }
        any
    })
}

/// The edited documents, in tab order. Empty also while the window is being drawn.
pub(crate) fn collect() -> Vec<KeptDoc> {
    let one = |d: &Session| KeptDoc {
        text: d.doc.text().to_string(),
        typed: d.typed().then(|| d.f.raw.clone()),
        dirty: d.doc.dirty,
        family: d.family,
        draft: d.draft,
        ty: d.ty.clone(),
        overwrite_types: d.overwrite_types,
        ai_base: d.ai.as_ref().map(|m| m.base.clone()),
    };
    STATE.with(|s| {
        s.try_borrow()
            .map_or_else(|_| vec![], |st| st.docs.iter().filter(|d| d.edited()).map(one).collect())
    })
}

/// Opens the documents of a recovery copy again, as unloaded edits. A link to a family that
/// the model `m` does not hold is dropped: the document is then a new family.
pub(crate) fn bring_back(m: &Model, docs: Vec<KeptDoc>) {
    if docs.is_empty() {
        return;
    }
    with(|st| {
        st.active = st.docs.len();
        for k in docs {
            let mut doc = FamDoc::new(k.text);
            doc.dirty = k.dirty;
            let mut s = Session::new(doc, k.family.filter(|id| m.family_def(*id).is_ok()));
            s.draft = k.draft.filter(|id| m.fam_doc(*id).is_ok());
            (s.ty, s.overwrite_types) = (k.ty, k.overwrite_types);
            s.ai = k.ai_base.map(ai_draft::Meta::new);
            if let Some(raw) = k.typed {
                s.f.raw = raw;
                s.f.raw_for = s.doc.text().to_string();
            }
            st.docs.push(s);
        }
        st.open = true;
    });
}
