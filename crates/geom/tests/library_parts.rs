// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The discipline files of the built-in library: every type, and each of its limits at both
//! ends, is a closed solid with a volume and a plan symbol.

use ddc_geom::component::{Family, Kind, Lod, Value};

const PARTS: [(&str, &str); 3] = [
    ("core", include_str!("../../model/data/library_core.ddcf")),
    ("services", include_str!("../../model/data/library_services.ddcf")),
    ("structure", include_str!("../../model/data/library_structure.ddcf")),
];
const LODS: [Lod; 3] = [Lod::Coarse, Lod::Medium, Lod::Fine];
/// The text is part of the web program: each file stays small.
const BYTES_MAX: usize = 150_000;

fn check(f: &Family, values: &[(String, Value)], what: &str, bad: &mut Vec<String>) {
    let (inst, ty): (Vec<_>, Vec<_>) = values
        .iter()
        .cloned()
        .partition(|(k, _)| f.param(k).is_some_and(|p| p.instance));
    for lod in LODS {
        let built = f
            .resolve(&ty, &inst)
            .map_err(|e| e.to_string())
            .and_then(|r| f.build(&r, lod).map_err(|e| e.to_string()));
        let why = match built {
            Err(e) => e,
            Ok(b) if b.volume.is_nan() || b.volume <= 0.0 => format!("volume {}", b.volume),
            // one block of 8 corners is a placeholder, not a thing
            Ok(b) if b.mesh.positions.len() <= 8 => "a lone block".into(),
            Ok(b) if !b.mesh.is_watertight() => "open solid".into(),
            Ok(b) if b.plan.is_empty() => "no plan symbol".into(),
            Ok(_) => continue,
        };
        bad.push(format!("{} [{what}] {lod:?}: {why}", f.name));
    }
}

#[test]
fn every_added_family_holds_at_its_limits() {
    let mut bad = vec![];
    for (part, text) in PARTS {
        assert!(text.len() <= BYTES_MAX, "{part}: {} bytes", text.len());
        for s in text.split("\n---").filter(|s| s.lines().any(|l| l.starts_with("family "))) {
            let f = Family::parse(s.trim_start_matches('\n')).unwrap_or_else(|e| panic!("{part}: {e}"));
            if f.types.is_empty() {
                bad.push(format!("{}: no types", f.name));
            }
            let sized: Vec<&str> = f
                .params
                .iter()
                .filter(|p| p.formula.is_none() && !p.kind.is_text() && p.kind != Kind::Bool)
                .map(|p| p.name.as_str())
                .filter(|n| f.types.iter().any(|t| t.values.iter().any(|(k, v)| k == n && matches!(v, Value::Num(_)))))
                .collect();
            for t in &f.types {
                check(&f, &t.values, &t.name, &mut bad);
                for &n in &sized {
                    let Some(l) = f.limits.iter().find(|l| l.param == n) else { continue };
                    for end in [l.min, l.max].into_iter().flatten() {
                        let mut v = t.values.clone();
                        v.retain(|(k, _)| k != n);
                        v.push((n.to_string(), Value::Num(end)));
                        check(&f, &v, &format!("{} {n}={end}", t.name), &mut bad);
                    }
                }
            }
            for n in sized {
                if !f.limits.iter().any(|l| l.param == n && l.min.is_some() && l.max.is_some()) {
                    bad.push(format!("{}: no limit for {n}", f.name));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} problems:\n{}", bad.len(), bad.join("\n"));
}
