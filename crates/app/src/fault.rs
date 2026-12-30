// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A failure as a person reads it: what happened and what to do, in their language; the words of
//! the engine follow in brackets.
use ddc_model::Error;

fn with_detail(key: &str, detail: &dyn std::fmt::Display) -> String {
    format!("{} ({detail})", crate::tr(key, &[]))
}

/// The engine writes its messages in lower-case English. A text that starts otherwise was
/// written for a person by the caller and is shown as it is.
fn for_a_person(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_uppercase() || !c.is_ascii())
}

pub(crate) fn model(e: &Error) -> String {
    let ru = crate::ui_is_ru();
    match e {
        Error::Field(f) => {
            let args = f.args();
            let args: Vec<(&str, &str)> = args.iter().map(|(k, v)| (*k, v.as_str())).collect();
            crate::tr(f.key(), &args)
        }
        Error::Sheet(_) => crate::sheet_view::err_text(ru, e),
        Error::Stage(_) => crate::editor::stage::stage_text(ru, e),
        Error::Conflict(_) => crate::tr("modify_ops.con.refused", &[("why", &crate::constraints_ui::conflict_why(e))]),
        Error::Invalid(k) if k.contains('.') && !k.contains(' ') && crate::tr(k, &[]) != *k => crate::tr(k, &[]),
        Error::Invalid(s) if for_a_person(s) => s.clone(),
        Error::Invalid(s) => with_detail("fault.refused", s),
        // the app raises some of these itself, already in the person's language
        Error::Geom(m) | Error::Degenerate(m) if for_a_person(m) => m.clone(),
        Error::Geom(m) | Error::Degenerate(m) => with_detail("fault.shape", m),
        Error::Unsupported(m) => with_detail("fault.unsupported", m),
        Error::Modify(m) => with_detail("fault.modify", m),
        Error::Referenced { .. } => with_detail("fault.used", e),
        Error::OpeningOutsideHost { .. } => with_detail("fault.opening", e),
        Error::NewerVersion { .. } => with_detail("fault.newer", e),
        Error::Db(_) => with_detail("fault.db", e),
        Error::Json(_) | Error::Corrupt(_) => with_detail("fault.damaged", e),
        Error::Io(x) => io(x),
        Error::NothingToUndo => crate::tr("fault.undo", &[]),
        Error::Cancelled => crate::tr("fault.cancelled", &[]),
        Error::SharedType { .. } | Error::SharedParam { .. } => with_detail("fault.shared", e),
        Error::DrivenPart { .. } => with_detail("fault.formula", e),
    }
}

pub(crate) fn io(e: &std::io::Error) -> String {
    with_detail("fault.io", e)
}

pub(crate) fn family(e: &ddc_geom::component::FamilyError) -> String {
    with_detail("fault.family", e)
}

pub(crate) fn table(e: &ddc_geom::component::catalog::CatalogError) -> String {
    with_detail("fault.table", e)
}

/// A failure with no kind of its own.
pub(crate) fn other(e: &dyn std::fmt::Display) -> String {
    with_detail("fault.other", e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_says_what_to_do_and_keeps_the_detail_behind() {
        for e in [
            Error::Invalid("thickness must be positive".into()),
            Error::Geom("zero length".into()),
            Error::Corrupt("bad row".into()),
            Error::Unsupported("mirror: level".into()),
        ] {
            let (raw, said) = (e.to_string(), crate::said(&e));
            assert_ne!(said, raw);
            assert!(!said.starts_with("fault."), "{said}");
            assert!(said.ends_with(')') && said.chars().next().is_some_and(char::is_uppercase), "{said}");
        }
        let beam = crate::tr("rbdrag.beam", &[]);
        assert_eq!(crate::said(&Error::Degenerate(beam.clone())), beam);
        let own = "Pick the rooms first".to_string();
        assert_eq!(crate::said(&Error::Invalid(own.clone())), own);
    }

    /// An error put on screen goes through `fault`, never as the engine wrote it.
    #[test]
    fn no_error_is_shown_as_the_engine_wrote_it() {
        const FIELDS: [&str; 6] = ["status", "error", "msg", "err", "load_error", "note"];
        let mut bad = Vec::new();
        let mut dirs = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).expect("source folder").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&path) else { continue };
                for (n, line) in text.lines().enumerate() {
                    // not on screen: the text goes back to the model that asked for the tool
                    let ai = line.contains("reload_error");
                    let raw = FIELDS.iter().any(|f| {
                        ["e", "err"].iter().any(|v| {
                            line.contains(&format!("{f} = Some({v}.to_string())"))
                                || line.contains(&format!("{f} = Some((true, {v}.to_string()))"))
                        })
                    });
                    if raw && !ai && !path.ends_with("fault.rs") {
                        bad.push(format!("{}:{}", path.display(), n + 1));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "say it with crate::said or crate::fault:\n{}", bad.join("\n"));
    }
}
