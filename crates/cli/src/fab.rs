// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! `ddc fab <file> [preview|issue|export]`: pipe and duct runs as the workshop gets them.

use std::path::PathBuf;
use web_time::Instant;

use ddc_model::fab::{CutList, Rules};
use ddc_model::fab_export::{tables, Table};
use ddc_model::fab_issue::{Change, Planned};
use serde_json::json;

use crate::{guarded, progress, Step, EXIT_FAILED, EXIT_OK, LOG_SCHEMA};

pub const USAGE: &str = "ddc fab <file> [preview | issue --out <out.ddc> | export --dir <dir>]
         [--stock M] [--kerf M] [--vehicle L,W,H] [--door W,H] [--force]
    Cut list of pipe and duct runs. preview (the default) counts new, changed and withdrawn
    pieces; issue numbers them in a new file; export writes pieces.csv, spools.csv, bars.csv.
    Lengths in metres. Exit 0 done, 2 nothing saved.
";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Action {
    #[default]
    Preview,
    Issue,
    Export,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Args {
    pub file: PathBuf,
    pub action: Action,
    pub out: Option<PathBuf>,
    pub dir: Option<PathBuf>,
    pub force: bool,
    pub stock: Option<f64>,
    pub kerf: Option<f64>,
    pub vehicle: Option<[f64; 3]>,
    pub door: Option<[f64; 2]>,
}

fn numbers<const N: usize>(v: &str, k: &str) -> Result<[f64; N], String> {
    let parts: Vec<f64> = v
        .split(',')
        // num-lint: a command-line argument, never typed into the UI
        .filter_map(|x| x.trim().parse::<f64>().ok().filter(|x| x.is_finite()))
        .collect();
    let wrong = || format!("fab: {k} needs {N} numbers separated by commas");
    if v.split(',').count() != N {
        return Err(wrong());
    }
    parts.try_into().map_err(|_| wrong())
}

pub fn parse(argv: &[std::ffi::OsString]) -> Result<(Args, bool, bool), String> {
    let (mut a, mut json, mut quiet) = (Args::default(), false, false);
    let mut pos = vec![];
    let mut it = argv.iter().map(|w| w.to_string_lossy().into_owned());
    while let Some(w) = it.next() {
        let mut val = |k: &str| it.next().ok_or(format!("fab: {k} needs a value"));
        match w.as_str() {
            "--json" => json = true,
            "--quiet" | "-q" => quiet = true,
            "--force" => a.force = true,
            "--out" | "-o" => a.out = Some(PathBuf::from(val("--out")?)),
            "--dir" => a.dir = Some(PathBuf::from(val("--dir")?)),
            "--stock" => a.stock = Some(numbers::<1>(&val("--stock")?, "--stock")?[0]),
            "--kerf" => a.kerf = Some(numbers::<1>(&val("--kerf")?, "--kerf")?[0]),
            "--vehicle" => a.vehicle = Some(numbers(&val("--vehicle")?, "--vehicle")?),
            "--door" => a.door = Some(numbers(&val("--door")?, "--door")?),
            f if f.starts_with("--") => return Err(format!("fab: unknown option {f}")),
            _ => pos.push(w),
        }
    }
    let mut pos = pos.into_iter();
    a.file = PathBuf::from(pos.next().ok_or("fab: missing file")?);
    a.action = match pos.next().as_deref() {
        None | Some("preview") => Action::Preview,
        Some("issue") => Action::Issue,
        Some("export") => Action::Export,
        Some(w) => return Err(format!("fab: unknown action {w}")),
    };
    if pos.next().is_some() {
        return Err("fab: too many arguments".into());
    }
    if (a.action == Action::Issue) != a.out.is_some() {
        return Err("fab: issue, and only issue, takes --out <out.ddc>".into());
    }
    // another extension would write an exchange file, which keeps no numbers
    if a.out.as_ref().is_some_and(|o| !o.extension().is_some_and(|e| e.eq_ignore_ascii_case("ddc"))) {
        return Err("fab: --out takes a project file, .ddc".into());
    }
    if (a.action == Action::Export) != a.dir.is_some() {
        return Err("fab: export, and only export, takes --dir <dir>".into());
    }
    Ok((a, json, quiet))
}

/// The settings of the project with those of this call over them.
fn settings(a: &Args, mut r: Rules) -> Rules {
    r.stock = a.stock.unwrap_or(r.stock);
    r.kerf = a.kerf.unwrap_or(r.kerf);
    r.vehicle = a.vehicle.or(r.vehicle);
    r.door = a.door.or(r.door);
    r
}

fn summary(pieces: usize, spools: usize, bars: usize, plan: &[Planned]) -> String {
    let of = |c: Change| plan.iter().filter(|p| p.change == c).count();
    format!(
        "{pieces} pieces, {spools} spools, {bars} bars; new {}, changed {}, withdrawn {}",
        of(Change::New),
        of(Change::Changed),
        of(Change::Withdrawn)
    )
}

/// What the lists do not hold: straights with no length left to cut.
fn left_out(list: &CutList) -> impl Iterator<Item = String> + '_ {
    list.no_room.iter().map(|(run, s)| format!("run {run}: no length to cut at {s:.3} m"))
}

struct Done {
    out: Option<String>,
    warnings: Vec<String>,
    text: String,
    tables: Vec<Table>,
}

fn work(a: &Args) -> Result<Done, String> {
    if let Some(out) = a.out.as_ref().filter(|o| o.exists() && !a.force) {
        return Err(format!("{} exists; choose a new name or add --force", out.display()));
    }
    let mut loaded = crate::load::load(&a.file)?;
    let stored = loaded.model.fab_rules().map_err(|e| e.to_string())?;
    let rules = settings(a, stored.clone());
    if let Some(out) = &a.out {
        let work = ddc_model::tool_steps::ToolWork::begin(&loaded.model).map_err(|e| e.to_string())?;
        if rules != stored {
            loaded.model.set_fab_rules(&rules).map_err(|e| e.to_string())?;
        }
        let (list, plan) = loaded.model.fab_issue(&rules).map_err(|e| e.to_string())?;
        work.end(&loaded.model, false).map_err(|e| e.to_string())?;
        let mut warnings = loaded.warnings.clone();
        warnings.extend(left_out(&list));
        warnings.extend(crate::run::save(&mut loaded.model, out, a.force)?);
        return Ok(Done {
            out: Some(out.to_string_lossy().into_owned()),
            warnings,
            text: summary(list.pieces.len(), list.spools.len(), list.bars.len(), &plan),
            tables: tables(&list, &plan, &rules),
        });
    }
    let (list, plan) = loaded.model.fab_preview(&rules).map_err(|e| e.to_string())?;
    let t = tables(&list, &plan, &rules);
    if let Some(dir) = &a.dir {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let files: Vec<PathBuf> = t.iter().map(|t| dir.join(format!("{}.csv", t.name))).collect();
        if let Some(f) = files.iter().find(|f| f.exists() && !a.force) {
            return Err(format!("{} exists; choose another folder or add --force", f.display()));
        }
        for (table, file) in t.iter().zip(&files) {
            std::fs::write(file, table.csv()).map_err(|e| format!("{}: {e}", file.display()))?;
        }
    }
    Ok(Done {
        out: a.dir.as_ref().map(|d| d.to_string_lossy().into_owned()),
        warnings: loaded.warnings.iter().cloned().chain(left_out(&list)).collect(),
        text: summary(list.pieces.len(), list.spools.len(), list.bars.len(), &plan),
        tables: t,
    })
}

pub fn run(a: &Args, json_out: bool, quiet: bool) -> (String, i32) {
    let t = Instant::now();
    progress(quiet, &format!("reading {}", a.file.display()));
    let (text, said, tables, step) = match guarded(|| work(a)) {
        Ok(d) => {
            let said: String = d.warnings.iter().map(|w| format!("warning: {w}\n")).collect();
            (d.text, said, d.tables, Step::pass("fab", t, d.out, d.warnings))
        }
        Err(e) => (String::new(), String::new(), vec![], Step::fail("fab", t, e)),
    };
    let code = if step.ok { EXIT_OK } else { EXIT_FAILED };
    if json_out {
        let tables: serde_json::Map<_, _> =
            tables.iter().map(|t| (t.name.to_string(), json!({ "columns": t.head, "rows": t.rows }))).collect();
        let j = json!({
            "schema": LOG_SCHEMA, "command": "fab", "exit": code,
            "summary": text, "tables": tables, "steps": [step.to_json()],
        });
        return (j.to_string(), code);
    }
    match &step.error {
        Some(e) => (crate::error_line("fab", e), code),
        None => (format!("{text}\n{said}"), code),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(w: &str) -> Vec<std::ffi::OsString> {
        w.split(' ').map(Into::into).collect()
    }

    #[test]
    fn fab_takes_its_action_and_refuses_the_rest() {
        let (a, _, _) = parse(&words("p.ddc issue --out q.ddc --vehicle 7,2.4,2.4")).unwrap();
        assert_eq!((a.action, a.vehicle), (Action::Issue, Some([7.0, 2.4, 2.4])));
        assert_eq!(parse(&words("p.ddc")).unwrap().0.action, Action::Preview);
        for bad in ["p.ddc issue --out q.ifc", "p.ddc issue --out q.csv", "p.ddc issue", "p.ddc export", "p.ddc preview --out q.ddc", "p.ddc --door 1", "p.ddc cut"] {
            assert!(parse(&words(bad)).is_err(), "{bad}");
        }
    }

    /// A corner with 0.4 m before it, and a take-off of the user that is longer than that.
    fn project(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ddc_cli_fab_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("p.ddc");
        let mut m = ddc_model::Model::open(file.to_str().unwrap()).unwrap();
        let l = m.add_level("L1", 0.0).unwrap();
        let s = m.add_mep_system("HW", ddc_model::SystemKind::Heating).unwrap();
        let pts = vec![(0.0, 0.0, 1.0), (0.4, 0.0, 1.0), (0.4, 3.0, 1.0)];
        let mut r = ddc_model::RunSpec::pipe(s, l, ddc_model::PipeMaterial::Steel, 50, pts).unwrap();
        r.bend = Some(0.1);
        m.add_mep_run(&r).unwrap();
        let takeoff = vec![(ddc_model::fab::End::Elbow, 0.5)];
        let rule = ddc_model::fab::Rule { takeoff, ..Default::default() };
        m.set_fab_rules(&Rules { rules: vec![rule], ..Rules::default() }).unwrap();
        file
    }

    #[test]
    fn a_straight_with_no_length_is_said_in_text_and_json() {
        let a = Args { file: project("room"), ..Args::default() };
        for json_out in [false, true] {
            let (said, code) = run(&a, json_out, true);
            assert!(code == EXIT_OK && said.contains("no length to cut"), "{said}");
        }
    }

    #[test]
    fn impossible_lengths_are_refused_by_preview_too() {
        let file = project("lengths");
        for (stock, kerf) in [(Some(0.0), None), (None, Some(-1.0))] {
            let (said, code) = run(&Args { file: file.clone(), stock, kerf, ..Args::default() }, false, true);
            assert_eq!(code, EXIT_FAILED, "{said}");
        }
    }
}
