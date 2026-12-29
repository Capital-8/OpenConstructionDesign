// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Lower part of the type editor: conductivity and hatch of the layer materials (shared by the
//! whole project), typed fire and sound ratings, surface resistances and the calculated
//! thermal transmittance. A layer without a conductivity is named; no number is assumed.
use crate::ui_kit as kit;
use crate::units::{fmt_full, parse_field_number, ui_decimal_mark};
use ddc_model::type_facts::{transmittance, typical_materials, Layered, Transmittance, TypeFacts};
use ddc_model::{material_default_hatch, material_defaults, MaterialSpec, Model, LIB_HATCH_PREFIX, MATERIAL_HATCHES};
use ddc_ui::theme::{control, layout, space, Role};
use ddc_ui::{widgets, Catalog, Theme};
use egui::RichText;
use std::collections::{BTreeMap, HashMap};

/// A changed material: name, new conductivity, new hatch (None: as it is).
pub type MatEdit = (String, Option<Option<f64>>, Option<String>);

#[derive(Clone, Debug, Default)]
pub struct Physics {
    pub fire: String,
    pub sound: String,
    pub rsi: String,
    pub rse: String,
    /// Conductivity and hatch typed here, by material name.
    pub cond: BTreeMap<String, String>,
    pub hatch: BTreeMap<String, String>,
    stored: TypeFacts,
    known: HashMap<String, f64>,
    hatches: HashMap<String, String>,
    lib: Vec<String>,
}

fn num_text(v: Option<f64>) -> String {
    v.map_or(String::new(), |x| fmt_full(x, ui_decimal_mark()))
}

/// Empty is "not entered".
fn number(s: &str) -> Result<Option<f64>, ()> {
    if s.trim().is_empty() {
        return Ok(None);
    }
    let x = parse_field_number(s.trim(), ui_decimal_mark()).ok().filter(|x| x.is_finite() && *x >= 0.0);
    x.map(Some).ok_or(())
}

/// A calculated value with three decimals, in the number format of the fields.
fn shown(x: f64) -> String {
    fmt_full((x * 1000.0).round() / 1000.0, ui_decimal_mark())
}

/// Each material once, in layer order.
pub fn distinct(mats: &[String]) -> Vec<&str> {
    let mut out: Vec<&str> = vec![];
    for m in mats.iter().map(|m| m.trim()).filter(|m| !m.is_empty()) {
        if !out.contains(&m) {
            out.push(m);
        }
    }
    out
}

impl Physics {
    pub fn load(m: &Model, t: Layered, id: i64) -> Result<Self, ddc_model::Error> {
        let f = m.type_facts(t, id)?;
        Ok(Physics {
            fire: f.fire.clone(),
            sound: f.sound.clone(),
            rsi: num_text(f.rsi),
            rse: num_text(f.rse),
            cond: BTreeMap::new(),
            hatch: BTreeMap::new(),
            stored: f,
            known: m.known_conductivities()?,
            hatches: m.material_rows()?.into_iter().map(|r| (r.spec.name, r.spec.hatch)).collect(),
            lib: m.drawq_hatches().map(|l| l.names()).unwrap_or_default(),
        })
    }

    /// The typed values; None while a surface resistance does not read as a number.
    pub fn facts(&self) -> Option<TypeFacts> {
        Some(TypeFacts {
            fire: self.fire.trim().to_string(),
            sound: self.sound.trim().to_string(),
            rsi: number(&self.rsi).ok()?,
            rse: number(&self.rse).ok()?,
        })
    }

    /// Conductivity of a material as typed or stored; Err: the text is no number above zero.
    pub fn conductivity(&self, mat: &str) -> Result<Option<f64>, ()> {
        match self.cond.get(mat) {
            Some(s) => number(s).and_then(|v| if v == Some(0.0) { Err(()) } else { Ok(v) }),
            None => Ok(self.known.get(mat).copied()),
        }
    }

    fn stored_hatch<'a>(&'a self, mat: &str) -> &'a str {
        self.hatches.get(mat).map_or_else(|| material_default_hatch(mat), String::as_str)
    }

    pub fn hatch_of<'a>(&'a self, mat: &str) -> &'a str {
        self.hatch.get(mat).map_or_else(|| self.stored_hatch(mat), String::as_str)
    }

    /// What this draft changes in the materials of the layers.
    pub fn material_edits(&self, mats: &[String]) -> Vec<MatEdit> {
        distinct(mats)
            .into_iter()
            .filter_map(|m| {
                let k = self.conductivity(m).ok().filter(|k| *k != self.known.get(m).copied());
                let h = Some(self.hatch_of(m)).filter(|h| *h != self.stored_hatch(m)).map(str::to_string);
                (k.is_some() || h.is_some()).then(|| (m.to_string(), k, h))
            })
            .collect()
    }

    pub fn problem(&self, mats: &[String], ru: bool) -> Option<&'static str> {
        if distinct(mats).iter().any(|m| self.conductivity(m).is_err()) {
            return Some(crate::tr_str(ru, "wall_type.wt.bad_conductivity"));
        }
        self.facts().is_none().then(|| crate::tr_str(ru, "wall_type.wt.bad_surface"))
    }

    pub fn changed(&self, mats: &[String]) -> bool {
        let same = |f: TypeFacts| {
            f.fire == self.stored.fire.trim()
                && f.sound == self.stored.sound.trim()
                && f.rsi == self.stored.rsi
                && f.rse == self.stored.rse
        };
        !self.facts().is_some_and(same)
            || distinct(mats).iter().any(|m| self.conductivity(m).is_err())
            || !self.material_edits(mats).is_empty()
    }

    pub fn result(&self, layers: &[(String, f64)]) -> Transmittance {
        let l: Vec<(f64, Option<f64>)> =
            layers.iter().map(|(m, t)| (*t, self.conductivity(m.trim()).ok().flatten())).collect();
        let films = |s: &str| number(s).ok().flatten();
        transmittance(&l, films(&self.rsi), films(&self.rse))
    }

    /// Materials of the layers whose conductivity is the typical one of their class.
    pub fn typical(&self, layers: &[(String, f64)]) -> Vec<String> {
        typical_materials(layers.iter().map(|(m, _)| (m.trim(), self.conductivity(m.trim()).ok().flatten())))
    }
}

/// Writes the changed conductivities and hatches into the project's materials. A material that
/// had no row yet gets one without the typical conductivity of its class.
pub fn write_materials(m: &mut Model, edits: &[MatEdit]) -> Result<(), ddc_model::Error> {
    if edits.is_empty() {
        return Ok(());
    }
    let rows = m.material_rows()?;
    for (name, k, h) in edits {
        let own = rows.iter().find(|r| r.spec.name == *name).map(|r| r.spec.clone());
        let mut s = own.unwrap_or_else(|| MaterialSpec { conductivity: None, ..material_defaults(name) });
        if let Some(k) = k {
            s.conductivity = *k;
        }
        if let Some(h) = h {
            s.hatch = h.clone();
        }
        m.set_material(name, &s)?;
    }
    Ok(())
}

fn note(ui: &mut egui::Ui, th: &Theme, text: &str, color: &str) {
    let t = RichText::new(text).font(th.font(Role::Caption)).color(th.c(color));
    ui.add(egui::Label::new(t).wrap());
}

/// Hatch choices as (stored key, text): built-in, the project's own, then an unknown stored one.
fn hatch_options(p: &Physics, now: &str, ru: bool) -> Vec<(String, String)> {
    let own = |n: &str| crate::tr_lang(ru, "draw_quality.lib.hatch_of", &[("name", n)]);
    let mut out: Vec<(String, String)> = MATERIAL_HATCHES
        .iter()
        .chain(ddc_model::material_hatch::EXTRA_HATCHES.iter())
        .map(|h| (h.to_string(), crate::tr_lang(ru, &format!("view_gfx.hatch.{h}"), &[])))
        .collect();
    out.extend(p.lib.iter().map(|n| (format!("{LIB_HATCH_PREFIX}{n}"), own(n))));
    if !out.iter().any(|o| o.0 == now) {
        out.push((now.to_string(), own(now.strip_prefix(LIB_HATCH_PREFIX).unwrap_or(now))));
    }
    out
}

/// One row per material: its conductivity and hatch.
fn materials(ui: &mut egui::Ui, th: &Theme, cat: &Catalog, ru: bool, p: &mut Physics, mats: &[String]) {
    let tr = |k: &'static str| crate::tr_str(ru, k);
    for m in distinct(mats) {
        let label = super::type_dialog::material_label(cat, crate::flag_lang(ru), m);
        kit::labeled_row_id(ui, &label, |ui, lid| {
            let before = p.cond.get(m).cloned().unwrap_or_else(|| num_text(p.known.get(m).copied()));
            let mut text = before.clone();
            widgets::TextField::new(&mut text)
                .id_salt(("ag3.wt.cond", m))
                .width(layout::PROP_VALUE * 1.6)
                .unit(tr("view_gfx.unit.conductivity"))
                .right_aligned()
                .error(p.conductivity(m).is_err())
                .labelled_by(lid, tr("view_gfx.mat.conductivity"))
                .show(ui, th);
            if text != before {
                p.cond.insert(m.to_string(), text);
            }
            let now = p.hatch_of(m).to_string();
            let opts = hatch_options(p, &now, ru);
            let items: Vec<&str> = opts.iter().map(|o| o.1.as_str()).collect();
            let mut at = opts.iter().position(|o| o.0 == now).unwrap_or(0);
            let salt = ("ag3.wt.hatch", m);
            if widgets::dropdown(ui, th, salt, &mut at, &items, Some(control::DROPDOWN_W)).changed() {
                p.hatch.insert(m.to_string(), opts[at].0.clone());
            }
        });
    }
    note(ui, th, tr("wall_type.wt.shared_note"), "text.secondary");
}

/// The part of the editor under the section picture. `layers` are (material, thickness).
pub fn show(ui: &mut egui::Ui, th: &Theme, cat: &Catalog, ru: bool, p: &mut Physics, layers: &[(String, f64)]) {
    let tr = |k: &'static str| crate::tr_str(ru, k);
    let mats: Vec<String> = layers.iter().map(|l| l.0.clone()).collect();
    materials(ui, th, cat, ru, p, &mats);
    ui.add_space(space::SM);
    let field = |ui: &mut egui::Ui, key: &'static str, text: &mut String, unit: Option<&'static str>, bad: bool| {
        kit::labeled_row_id(ui, tr(key), |ui, lid| {
            let mut f = widgets::TextField::new(text)
                .id_salt(key)
                .width(layout::PROP_VALUE * 1.6)
                .error(bad)
                .labelled_by(lid, tr(key));
            if let Some(u) = unit {
                f = f.unit(u).right_aligned();
            }
            f.show(ui, th);
        });
    };
    field(ui, "sketch_edit.seed_fire", &mut p.fire, None, false);
    field(ui, "wall_type.wt.sound", &mut p.sound, None, false);
    note(ui, th, tr("wall_type.wt.typed_note"), "text.secondary");
    ui.add_space(space::SM);
    let r = Some(tr("wall_type.wt.unit_r"));
    let bad = [number(&p.rsi).is_err(), number(&p.rse).is_err()];
    field(ui, "wall_type.wt.rsi", &mut p.rsi, r, bad[0]);
    field(ui, "wall_type.wt.rse", &mut p.rse, r, bad[1]);
    note(ui, th, tr("wall_type.wt.surface_note"), "text.secondary");
    let (text, color) = result_text(p, cat, ru, layers);
    kit::labeled_row(ui, tr("wall_type.wt.u"), |ui| note(ui, th, &text, color));
    if let Some(t) = typical_text(p, cat, ru, layers) {
        note(ui, th, &t, "warning");
    }
}

/// Said under a transmittance that rests on typical conductivities; None without a number.
pub fn typical_text(p: &Physics, cat: &Catalog, ru: bool, layers: &[(String, f64)]) -> Option<String> {
    p.result(layers).u?;
    let label = |m: &String| super::type_dialog::material_label(cat, crate::flag_lang(ru), m);
    let names: Vec<String> = p.typical(layers).iter().map(label).collect();
    let list = names.join(", ");
    (!names.is_empty()).then(|| crate::tr_lang(ru, "io.w.u_typical", &[("materials", list.as_str())]))
}

/// The transmittance, or which layers keep it from being calculated.
pub fn result_text(p: &Physics, cat: &Catalog, ru: bool, layers: &[(String, f64)]) -> (String, &'static str) {
    let t = p.result(layers);
    if !t.missing.is_empty() {
        let names: Vec<String> = t
            .missing
            .iter()
            .map(|&i| {
                let name = super::type_dialog::material_label(cat, crate::flag_lang(ru), layers[i].0.trim());
                format!("{} {name}", i + 1)
            })
            .collect();
        let list = names.join(", ");
        return (crate::tr_lang(ru, "wall_type.wt.u_missing", &[("layers", list.as_str())]), "warning");
    }
    let Some(u) = t.u else {
        return ("\u{2014}".into(), "text.secondary");
    };
    let value = format!("{} {}", shown(u), crate::tr_str(ru, "wall_type.wt.unit_u"));
    match p.facts() {
        Some(f) if f.rsi.is_some() && f.rse.is_some() => (value, "text.primary"),
        _ => (crate::tr_lang(ru, "wall_type.wt.u_layers", &[("u", value.as_str())]), "text.secondary"),
    }
}
