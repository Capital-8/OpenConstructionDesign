// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! `shot NAME.png windows KofN`: every window a command opens, pictured on the sample project, so
//! a person can judge them all on one sheet.
use super::{key, Run, Step};
use crate::editor::{Editor, Sel};
use crate::shell::EditorApp;
use eframe::egui;
use std::path::PathBuf;

pub(super) struct Part<'a> {
    pub k: usize,
    pub n: usize,
    /// Path and first part of every file name.
    pub stem: String,
    pub backend: &'a str,
}

/// `2of4` -> (2, 4).
pub(super) fn part(s: &str) -> Option<(usize, usize)> {
    let (k, n) = s.trim().split_once("of")?;
    let (k, n) = (k.parse().ok()?, n.parse().ok()?);
    (1..=n).contains(&k).then_some((k, n))
}

/// Asks the network, or changes the language of the whole run.
const SKIP: [&str; 2] = ["help.check_update", "set.lang"];

/// A folder of its own for a script that sweeps: the commands it runs write preferences and use
/// saved connections, which must never be the ones of the person at this computer.
pub(super) fn own_home(steps: &[Step]) -> Option<PathBuf> {
    let sweeps = steps.iter().any(|s| s.verb == "shot" && s.arg.contains(" windows "));
    sweeps.then(|| std::env::temp_dir().join(format!("ddc_windows_{}", std::process::id())))
}

/// The commands of part `k` of `n`, in an order that does not change between runs.
fn commands(app: &EditorApp, k: usize, n: usize) -> Vec<String> {
    let mut ids: std::collections::BTreeSet<String> = ddc_ui::commands::Registry::builtin().all().iter().map(|c| c.id.clone()).collect();
    ids.extend(app.handlers.keys().map(|k| k.to_string()));
    ids.into_iter().filter(|id| !SKIP.contains(&id.as_str())).skip(k - 1).step_by(n).collect()
}

/// The window a command opened over the `before` dialogs: a question, else the dialog opened last.
fn window(ctx: &egui::Context, before: usize) -> Option<egui::Rect> {
    match ctx.memory(|m| m.top_modal_layer()) {
        Some(layer) => ctx.memory(|m| m.area_rect(layer.id)),
        None => {
            let mut all = crate::ui_kit::window_rects(ctx);
            if all.len() > before { all.pop() } else { None }
        }
    }
}

/// The sample project with one wall selected: most windows ask for a selection.
fn sample(r: &Run, app: &mut EditorApp) {
    crate::help::load_sample(app);
    if let Some(w) = app.ed.walls.first() {
        app.ed.selection = vec![Sel::Wall(w.id)];
    }
    r.pass(app, vec![], 2);
}

pub(super) fn run(
    r: &Run,
    app: &mut Box<EditorApp>,
    fresh: &dyn Fn() -> Result<Box<EditorApp>, String>,
    at: Part,
) -> Result<Vec<PathBuf>, String> {
    let esc = || vec![key(egui::Key::Escape, egui::Modifiers::NONE)];
    let screen = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(r.size.0 as f32 / r.scale, r.size.1 as f32 / r.scale),
    );
    let reset = |app: &mut Box<EditorApp>| -> Result<(), String> {
        crate::sheet_view::with(|st| *st = Default::default());
        // the old editor lets go of the project before the next one is opened
        let blank = Editor::new_in_memory().map_err(|e| e.to_string())?;
        **app = EditorApp::new(blank, Some(r.rs), at.backend.to_string());
        *app = fresh()?;
        sample(r, app);
        Ok(())
    };
    let (mut out, mut report) = (vec![], String::new());
    let log = format!("{}.txt", at.stem);
    std::fs::write(&log, &report).map_err(|e| e.to_string())?;
    sample(r, app);
    for id in commands(app, at.k, at.n) {
        eprintln!("windows: {id}");
        let revision = app.ed.revision;
        let before = crate::ui_kit::window_rects(&r.ctx).len();
        app.run(&id);
        r.pass(app, vec![], 3);
        let Some(win) = window(&r.ctx, before) else {
            r.pass(app, esc(), 1);
            if app.ed.revision != revision {
                reset(app)?;
            }
            continue;
        };
        let px = r.pass(app, vec![], 3);
        let file = PathBuf::from(format!("{}-{id}.png", at.stem));
        crate::shot::save_png(&file, r.size, &px)?;
        out.push(file);
        if !screen.expand(1.0).contains_rect(win) {
            report += &format!("{id}: off the screen {win:?}\n");
        }
        r.pass(app, esc(), 3);
        if window(&r.ctx, before).is_some() {
            report += &format!("{id}: Esc does not close it\n");
        }
        // after every window, so a run cut short keeps what it found
        std::fs::write(&log, &report).map_err(|e| e.to_string())?;
        reset(app)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_part_is_k_of_n() {
        assert_eq!(super::part("2of4"), Some((2, 4)));
        assert_eq!(super::part("5of4"), None);
        assert_eq!(super::part("0of4"), None);
        assert_eq!(super::part("2/4"), None);
    }

    #[test]
    fn a_sweep_never_works_in_the_persons_own_folder() {
        let steps = |t: &str| crate::ui_shot::parse(t).unwrap();
        let home = super::own_home(&steps("shot all.png windows 1of4")).expect("own folder");
        assert!(home.starts_with(std::env::temp_dir()));
        assert_eq!(super::own_home(&steps("shot all.png")), None);
    }
}
