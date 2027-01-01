// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! What is wrong with a family, for the person who builds it: with the names and the units they
//! see. What is not known here is said by `crate::fault`.

use ddc_geom::component::flex::{Broke, Failure};
use ddc_geom::component::{Family, FamilyError, Kind, Value, OUT_OF_RANGE};
use ddc_ui::widgets::field::NumberFormat;

use super::tabs::{num_parts, with_unit};
use crate::fault::Said as _;
use crate::tr;

/// A number in project units.
pub(super) fn value(kind: Kind, v: f64) -> String {
    let imperial = crate::units::active_units() == crate::units::Units::Imperial;
    let (t, u) = num_parts(kind, &Value::Num(v), imperial, NumberFormat::for_lang(crate::ui_lang()));
    with_unit(&t, u)
}

pub(super) fn broke(f: &Family, b: &Broke) -> String {
    let (bad, good) = (value(b.kind, b.bad), value(b.kind, b.works));
    tr("fe.broke", &[("name", f.label(&b.param)), ("bad", &bad), ("good", &good)])
}

/// The text between `a` and the next `b`.
fn between<'a>(s: &'a str, a: &str, b: &str) -> Option<&'a str> {
    let rest = &s[s.find(a)? + a.len()..];
    rest.find(b).map(|i| &rest[..i])
}

/// The error in words of the family; `None`: not one of the known ones.
fn known(f: Option<&Family>, e: &FamilyError) -> Option<String> {
    let label = |id: &str| f.map_or(id, |f| f.label(id)).to_string();
    let (at, msg) = match e {
        FamilyError::Cycle(p) => {
            let list: Vec<String> = p.iter().map(|id| label(id)).collect();
            return Some(tr("fe.why.cycle", &[("list", &list.join(" \u{2192} "))]));
        }
        FamilyError::Param { name, msg } => (label(name), msg),
        FamilyError::Geometry { solid, msg } => (label(solid), msg),
        FamilyError::Parse { line, msg } => (line.to_string(), msg),
    };
    if let Some(bad) = between(msg, "unknown name '", "'") {
        let said = tr("fe.why.unknown", &[("at", &at), ("name", bad)]);
        let names: Vec<&str> = f.map(|f| f.item_names().chain(f.labels.iter().map(|l| l.1.as_str())).collect()).unwrap_or_default();
        return Some(match ddc_ai::schema::closest_name(bad, &names) {
            Some(near) => format!("{said} {}", tr("fe.why.near", &[("name", &label(near))])),
            None => said,
        });
    }
    if msg.starts_with(OUT_OF_RANGE) {
        let FamilyError::Param { name, .. } = e else { return None };
        let l = f?.limits.iter().find(|l| l.param == *name)?;
        let kind = f?.param(name)?.kind;
        let end = |x: Option<f64>| x.map_or("\u{2026}".to_string(), |x| value(kind, x));
        return Some(tr("fe.why.limit", &[("name", &at), ("lo", &end(l.min)), ("hi", &end(l.max))]));
    }
    let bare = ["expected length, got number", "expected angle, got number", ": length and number", ": number and length", ": angle and number", ": number and angle"];
    if bare.iter().any(|b| msg.contains(b)) {
        return Some(tr("fe.why.unit", &[("name", &at)]));
    }
    if msg.starts_with("turned inside out") {
        return Some(tr("fe.why.inside_out", &[("form", &at)]));
    }
    match msg.as_str() {
        "duplicate parameter" => Some(tr("fe.add_why_exists", &[])),
        "duplicate type" | "the type has no name" => Some(tr("fe.type.exists", &[])),
        _ => None,
    }
}

pub(super) fn said(f: Option<&Family>, e: &FamilyError) -> String {
    known(f, e).unwrap_or_else(|| e.in_words())
}

/// The error of the shown text: in words where they are known, else `other`.
pub(super) fn said_or(f: Option<&Family>, e: FamilyError, other: impl FnOnce(FamilyError) -> String) -> String {
    known(f, &e).unwrap_or_else(|| other(e))
}

pub(super) fn failure(f: &Family, e: &Failure) -> String {
    match e {
        Failure::Resolve(e) | Failure::Geometry(e) => said(Some(f), e),
        e => e.in_words(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddc_geom::component::doc::FamDoc;

    #[test]
    fn a_wrong_formula_is_explained_with_the_names_of_the_family() {
        const T: &str = "family T\nparam Seat_width length type 1m\nlabel Seat_width \"Seat width\"\nparam H length type = Seat_width / 2\n\
            extrude B rect(0, 0, Seat_width, 1m) z(0, H)\nlimit Seat_width 400mm 2m\n";
        crate::with_test_locale(ddc_ui::i18n::Lang::En, || {
            let f = Family::parse(T).unwrap();
            let tail = |t: &str| {
                let e = FamDoc::new(T).set_param("H", Kind::Length, false, t).unwrap_err();
                said(Some(&f), &e)
            };
            let typo = tail("= Seat_widht / 2");
            assert!(typo.contains("Seat_widht") && typo.contains("Did you mean Seat width?"), "{typo}");
            let round = Family::parse(&T.replace("type 1m", "type = H * 2").replace("limit Seat_width 400mm 2m\n", "")).and_then(|f| f.resolve(&[], &[]).map(|_| ())).unwrap_err();
            let round = said(Some(&f), &round);
            assert!(round.contains("Seat width \u{2192} ") || round.contains(" \u{2192} Seat width"), "{round}");
            let e = f.resolve(&[("Seat_width".into(), Value::Num(3.0))], &[]).unwrap_err();
            let limit = said(Some(&f), &e);
            assert!(limit.contains("Seat width") && limit.contains("400 mm"), "{limit}");
            let units: Vec<String> = ["= 300", "= Seat_width + 300", "= 300 + Seat_width"]
                .map(|t| {
                    let f = Family::parse(&T.replace("= Seat_width / 2", t)).unwrap();
                    said(Some(&f), &f.resolve(&[], &[]).unwrap_err())
                })
                .into();
            assert!(units.iter().all(|t| *t == tr("fe.why.unit", &[("name", "H")])), "{units:?}");
            for t in [&typo, &round, &limit] {
                assert!(!t.contains("fe.why") && !t.contains("parameter H:"), "{t}");
            }
        });
    }
}
