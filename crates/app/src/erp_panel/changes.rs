// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! What a new revision would change: the rows of the check against the last package kept on this
//! computer, element by element, with the old and the new quantity.

use ddc_model::ElKey;
use ddc_ui::i18n::Catalog;

/// Rows kept per kind; the counts stay whole.
#[cfg(feature = "link")]
const KEEP: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Added,
    Changed,
    Removed,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Kind::Added => "erp_panel.changed.added",
            Kind::Changed => "erp_panel.changed.changed",
            Kind::Removed => "erp_panel.changed.removed",
        }
    }
}

/// Measured quantities a price can hang on, in the order they are said.
pub const QUANTITIES: [&str; 5] = ["length_m", "area_m2", "volume_m3", "weight_kg", "count"];

#[derive(Clone, Debug, PartialEq)]
pub enum Fact {
    /// Field of [`QUANTITIES`], before and now.
    Quantity(&'static str, Option<f64>, Option<f64>),
    /// Type, material or storey: text key of its name, before and now.
    Text(&'static str, String, String),
    Shape,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub kind: Kind,
    /// The element in the open model; a removed one has none.
    pub el: Option<ElKey>,
    pub name: String,
    pub facts: Vec<Fact>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changes {
    /// Added, changed, removed.
    pub counts: [usize; 3],
    pub rows: Vec<Row>,
    /// Sum over all elements, before and now, per field of [`QUANTITIES`] that differs.
    pub totals: Vec<(&'static str, f64, f64)>,
}

fn number(field: &str, v: Option<f64>) -> String {
    let Some(v) = v else { return "–".into() };
    match field {
        "length_m" => crate::unit_text::len_sum_ui_d(v, 2),
        "area_m2" => crate::unit_text::area_ui_d(v, 2),
        "volume_m3" => crate::unit_text::vol_ui_d(v, 3),
        "weight_kg" => crate::unit_text::mass_ui_d(v, 1),
        _ => format!("{v:.0}"),
    }
}

/// "name: old → new", its arrow towards the new value: a line with right-to-left words runs
/// from the right, one with a Latin name only stays left to right in every language.
pub fn from_to(c: &Catalog, name: &str, old: &str, new: &str) -> String {
    let words = [name, old, new];
    if !(c.lang.is_rtl() && words.iter().any(|w| ddc_ui::rtl::contains_rtl(w))) {
        return c.tf_iso("erp_tab.from_to", &[("name", name), ("old", old), ("new", new)]);
    }
    let [name, old, new] = words.map(ddc_ui::rtl::isolate);
    c.t("erp_tab.from_to")
        .replace('→', "←")
        .replace("{name}", &name)
        .replace("{old}", &old)
        .replace("{new}", &new)
}

/// "Area: 12.50 m² → 14.00 m²"
pub fn quantity_line(c: &Catalog, field: &str, old: Option<f64>, new: Option<f64>) -> String {
    let (name, old, new) = (c.t(&format!("erp_tab.q.{field}")), number(field, old), number(field, new));
    from_to(c, &name, &old, &new)
}

pub fn fact_line(c: &Catalog, f: &Fact) -> String {
    match f {
        Fact::Quantity(field, old, new) => quantity_line(c, field, *old, *new),
        Fact::Text(key, old, new) => {
            let dash = |s: &String| if s.is_empty() { "–".to_string() } else { s.clone() };
            from_to(c, &c.t(key), &dash(old), &dash(new))
        }
        Fact::Shape => c.t("erp_tab.q.shape"),
        Fact::Other => c.t("erp_tab.q.other"),
    }
}

#[cfg(test)]
mod arrow_tests {
    use super::*;
    use ddc_ui::i18n::Lang;

    #[test]
    fn the_arrow_points_to_the_new_value_in_both_directions() {
        for lang in [Lang::Ar, Lang::He, Lang::Fa, Lang::Ur] {
            let c = Catalog::new(lang);
            let own = from_to(&c, &c.t("erp_revs.time.finish"), "2027-06-10", "2027-06-12");
            assert!(own.contains('←') && !own.contains('→'), "{own}");
            let latin = from_to(&c, "Masonry blocks", "168.00", "186.40 m2");
            assert_eq!(latin, "Masonry blocks: 168.00 → 186.40 m2");
            let total = c.t("erp_revs.cost.total");
            assert!(total.contains('←') && !total.contains('→'), "{total}");
        }
        let ar = Catalog::new(Lang::Ar);
        for key in ["erp_revs.cost.unpriced", "erp_pick.all", "erp_pick.some"] {
            let t = ar.tf(key, &[("n", "5"), ("m", "7"), ("k", "2")]);
            let shown = ddc_ui::rtl::display_for(&t, true).into_owned();
            assert!(shown.contains("5 :ERP") && !shown.contains('\u{200F}'), "{key}: {shown:?}");
        }
        let en = from_to(&Catalog::new(Lang::En), "Finish", "1", "2");
        assert_eq!(en, "Finish: 1 → 2");
    }
}

#[cfg(feature = "link")]
pub use compare::between;

#[cfg(feature = "link")]
mod compare {
    use std::collections::HashMap;

    use ddc_io::elements_parquet::ElementRow;

    use super::*;

    fn value(r: &ElementRow, field: &str) -> Option<f64> {
        match field {
            "length_m" => r.length_m,
            "area_m2" => r.area_m2,
            "volume_m3" => r.volume_m3,
            "weight_kg" => r.weight_kg,
            _ => r.count.map(|n| n as f64),
        }
        .filter(|v| v.is_finite())
    }

    fn facts(old: &ElementRow, new: &ElementRow, fields: &serde_json::Value) -> Vec<Fact> {
        let names: Vec<&str> = fields.as_array().into_iter().flatten().filter_map(|f| f["field"].as_str()).collect();
        let mut v: Vec<Fact> = QUANTITIES
            .into_iter()
            .filter(|q| names.contains(q))
            .map(|q| Fact::Quantity(q, value(old, q), value(new, q)))
            .collect();
        let text = |o: &Option<String>| o.clone().unwrap_or_default();
        for (field, key, a, b) in [
            ("name", "erp_tab.q.name", old.name.clone(), new.name.clone()),
            ("material", "erp_tab.q.material", text(&old.material), text(&new.material)),
            ("storey", "erp_tab.q.storey", text(&old.storey), text(&new.storey)),
        ] {
            if names.contains(&field) {
                v.push(Fact::Text(key, a, b));
            }
        }
        if v.is_empty() {
            v.push(if names.contains(&"geometry_hash") { Fact::Shape } else { Fact::Other });
        }
        v
    }

    /// `now` against the `old` rows; `known`: elements of the open model with their keys.
    pub fn between(old: &[ElementRow], now: &[ElementRow], known: &HashMap<ElKey, String>) -> Changes {
        let d = crate::link::diff::diff("", None, old, now);
        let el: HashMap<&str, &ElKey> = known.iter().map(|(el, k)| (k.as_str(), el)).collect();
        let by = |rows: &[ElementRow]| -> HashMap<String, usize> { rows.iter().enumerate().map(|(i, r)| (r.key.clone(), i)).collect() };
        let (was, is) = (by(old), by(now));
        let list = |k: &str| d[k].as_array().cloned().unwrap_or_default();
        let (added, changed, removed) = (list("added"), list("changed"), list("removed"));
        let mut rows = vec![];
        for x in changed.iter().take(KEEP) {
            let key = x["element_key"].as_str().unwrap_or_default();
            let (Some(o), Some(n)) = (was.get(key).map(|i| &old[*i]), is.get(key).map(|i| &now[*i])) else { continue };
            rows.push(Row { kind: Kind::Changed, el: el.get(key).map(|e| (*e).clone()), name: n.name.clone(), facts: facts(o, n, &x["fields"]) });
        }
        let whole = |kind: Kind, r: &ElementRow| {
            let q = |f: &'static str| {
                let v = value(r, f)?;
                Some(if kind == Kind::Added { Fact::Quantity(f, None, Some(v)) } else { Fact::Quantity(f, Some(v), None) })
            };
            let el = el.get(r.key.as_str()).filter(|_| kind == Kind::Added).map(|e| (*e).clone());
            Row { kind, el, name: r.name.clone(), facts: QUANTITIES.into_iter().filter_map(q).collect() }
        };
        for (kind, keys, at, all) in [(Kind::Added, &added, &is, now), (Kind::Removed, &removed, &was, old)] {
            let of = keys.iter().take(KEEP).filter_map(|k| at.get(k.as_str()?)).map(|i| &all[*i]);
            rows.extend(of.map(|r| whole(kind, r)));
        }
        let sum = |rows: &[ElementRow], f: &str| rows.iter().filter_map(|r| value(r, f)).sum::<f64>();
        let totals = QUANTITIES
            .into_iter()
            .map(|f| (f, sum(old, f), sum(now, f)))
            .filter(|(_, a, b)| (a - b).abs() > 1e-6 * a.abs().max(b.abs()).max(1.0))
            .collect();
        Changes { counts: [added.len(), changed.len(), removed.len()], rows, totals }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn row(key: &str, area: f64) -> ElementRow {
            ElementRow {
                key: key.into(),
                element_type: "wall".into(),
                ifc_class: "IfcWall".into(),
                type_key: "wall/x".into(),
                name: format!("Wall {key}"),
                storey: None,
                space: None,
                discipline: "architecture".into(),
                material: None,
                phase: None,
                space_usage: None,
                geometry_hash: "h".into(),
                length_m: None,
                area_m2: Some(area),
                area_gross_m2: None,
                volume_m3: None,
                volume_gross_m3: None,
                weight_kg: None,
                count: None,
                bbox: [0.0; 6],
                props: None,
            }
        }

        #[test]
        fn a_changed_wall_shows_its_old_and_new_area() {
            let known = HashMap::from([(("wall".to_string(), 7), "b".to_string())]);
            let c = between(&[row("a", 1.0), row("b", 10.0)], &[row("b", 12.5), row("c", 3.0)], &known);
            assert_eq!(c.counts, [1, 1, 1]);
            assert_eq!(c.totals, [("area_m2", 11.0, 15.5)]);
            let first = &c.rows[0];
            assert_eq!((first.kind, first.facts.as_slice()), (Kind::Changed, &[Fact::Quantity("area_m2", Some(10.0), Some(12.5))][..]));
            assert!(first.el.is_some(), "it can be shown in the model");
            let gone = c.rows.iter().find(|r| r.kind == Kind::Removed).unwrap();
            assert_eq!((gone.name.as_str(), gone.el.is_none()), ("Wall a", true));
            let cat = Catalog::new(ddc_ui::i18n::Lang::En);
            let line = fact_line(&cat, &first.facts[0]);
            assert!(line.contains("10") && line.contains("12.5"), "{line}");
        }

        #[test]
        fn the_same_rows_change_nothing() {
            let c = between(&[row("a", 1.0)], &[row("a", 1.0)], &HashMap::new());
            assert_eq!(c, Changes::default());
        }
    }
}
