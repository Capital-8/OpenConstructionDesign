// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The form under the types table: a new type, its name, its values. A value is entered with
//! Enter or by leaving the field, one undo step each.

use ddc_geom::component::doc::FamDoc;
use ddc_geom::component::{catalog, Family, Value};
use ddc_ui::widgets::field::NumberFormat;
use ddc_ui::widgets::TextField;
use ddc_ui::{Catalog, Theme};
use egui::{self, RichText};

use super::ahead::Typed;
use super::tabs::{gated_button, is_text, num_parts, trial_value, unit_of, NUM_COL_W};
use super::Session;

#[derive(Default)]
pub struct Form {
    /// Text, type, units and language the fields were filled from.
    from: (String, String, bool, Option<ddc_ui::Lang>),
    name: String,
    vals: Vec<String>,
}

/// The type whose values are shown: the picked one, else the first.
pub(super) fn shown<'a>(s: &Session, f: &'a Family) -> Option<&'a str> {
    let picked = s.ty.as_deref().and_then(|t| f.types.iter().find(|x| x.name == t));
    picked.or(f.types.first()).map(|t| t.name.as_str())
}

/// A value as it is typed: without the separators between thousands.
fn plain(p: &ddc_geom::component::Param, v: &Value, imperial: bool, nf: NumberFormat) -> String {
    match v {
        Value::Text(t) => t.clone(),
        v => num_parts(p.kind, v, imperial, NumberFormat { group: None, ..nf }).0,
    }
}

pub(super) fn show(ui: &mut egui::Ui, th: &Theme, cat: &Catalog, s: &mut Session, f: &Family, imperial: bool) {
    let nf = NumberFormat::for_lang(cat.lang);
    let cols = catalog::columns(f);
    let ty = shown(s, f).map(str::to_string);
    let from = (s.doc.text().to_string(), ty.clone().unwrap_or_default(), imperial, Some(cat.lang));
    if s.f.types.from != from {
        let vals = ty.as_deref().and_then(|t| f.type_values(t)).unwrap_or_default();
        let own = |p: &ddc_geom::component::Param| vals.iter().find(|v| v.0 == p.name).map(|v| plain(p, &v.1, imperial, nf));
        s.f.types.vals = cols.iter().map(|p| own(p).unwrap_or_default()).collect();
        s.f.types.name = from.1.clone();
        s.f.types.from = from;
    }
    name_row(ui, th, cat, s, f, ty.as_deref());
    let Some(ty) = ty else { return };
    let mut entered: Option<(String, Option<Value>)> = None;
    for (i, p) in cols.iter().enumerate() {
        let was = f.type_values(&ty).and_then(|v| v.iter().find(|v| v.0 == p.name)).map(|v| &v.1);
        let before = was.map(|v| plain(p, v, imperial, nf)).unwrap_or_default();
        let label = f.label(&p.name);
        let id = egui::Id::new(("g11.fe.tval.lbl", i));
        let default = plain(p, &p.default, imperial, nf);
        let bad = trial_value(p.kind, &s.f.types.vals[i], nf, imperial).is_err();
        let bad_t = cat.t("fe.flex.trial_bad");
        let out = ui.horizontal(|ui| {
            let mut field = TextField::new(&mut s.f.types.vals[i])
                .id_salt(("g11.fe.tval", i))
                .labelled_by(id, label)
                .hint(&default)
                .unit(unit_of(p.kind, imperial))
                .error(bad)
                .error_text(&bad_t)
                .width(NUM_COL_W * 1.5);
            if !is_text(p.kind) {
                field = field.right_aligned();
            }
            let out = field.show(ui, th);
            ui.label(RichText::new(label).color(th.c("text.secondary")));
            out
        });
        let text = s.f.types.vals[i].trim().to_string();
        if text == before.trim() {
            continue;
        }
        let Ok(v) = trial_value(p.kind, &text, nf, imperial) else { continue };
        if out.inner.committed {
            entered = Some((p.name.clone(), v));
        } else if out.inner.response.has_focus() {
            s.typing = Some((p.name.clone(), text));
            if let Some(why) = s.ahead.fault() {
                crate::ui_kit::warn_note(ui, why);
            }
        }
    }
    if let Some((param, v)) = entered {
        s.set_type_value(cat, &ty, &param, v);
    }
}

fn name_row(ui: &mut egui::Ui, th: &Theme, cat: &Catalog, s: &mut Session, f: &Family, ty: Option<&str>) {
    let name_l = cat.t("fe.col.type");
    ui.horizontal(|ui| {
        TextField::new(&mut s.f.types.name)
            .id_salt("g11.fe.tname")
            .labelled_by(egui::Id::new("g11.fe.tname.lbl"), &name_l)
            .hint(&name_l)
            .width(NUM_COL_W * 1.5)
            .show(ui, th);
        let name = s.f.types.name.split_whitespace().collect::<Vec<_>>().join(" ").replace('"', "'");
        let why = (name.is_empty() || f.types.iter().any(|t| t.name == name)).then_some("fe.type.exists");
        if gated_button(ui, th, cat, "fe.add", why) {
            let r = s.doc.add_type(&name, ty);
            let ok = r.is_ok();
            s.apply(cat, r);
            if ok {
                s.ty = Some(name.clone());
            }
        }
        let Some(ty) = ty else { return };
        if gated_button(ui, th, cat, "browser.rename", why) {
            s.rename_type(cat, ty, &name);
        }
        if gated_button(ui, th, cat, "fe.remove", None) {
            let r = s.doc.remove_type(ty);
            s.ty = None;
            s.apply(cat, r);
        }
    });
    super::tabs::hint(ui, th, cat, "fe.type.add_tip");
}

/// The text with the typed value in the shown type.
pub(super) fn typed(s: &Session, param: &str, text: &str, imperial: bool) -> Option<Typed> {
    let f = s.eval.family.as_ref()?;
    let ty = shown(s, f)?;
    let v = trial_value(f.param(param)?.kind, text, NumberFormat::for_lang(crate::ui_lang()), imperial).ok()?;
    let mut d = FamDoc::new(s.doc.text());
    d.set_type_value(ty, param, v.as_ref()).ok()?;
    Some(Typed { text: d.text().to_string(), ty: s.ty.clone(), was: s.doc.text().to_string() })
}
