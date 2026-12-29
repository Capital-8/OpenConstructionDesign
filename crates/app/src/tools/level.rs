// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Level: in a section or elevation a click places a level at the cursor elevation with an
//! auto-name; outside a section the command opens the level dialog. The active level is unchanged.

use crate::editor::Editor;
use crate::shell::{level_win, EditorApp};
use crate::ui_kit::Tokens;
use crate::units::format_length;
use egui::{self, Pos2, Rect, Stroke};

/// Elevation snap step, m.
const STEP: f64 = 0.05;
/// An elevation counts as taken if a level is closer than this, m.
const TAKEN: f64 = 0.01;

fn snap_z(z: f64) -> f64 {
    (z / STEP).round() * STEP
}

fn taken(ed: &Editor, z: f64) -> bool {
    ed.levels().iter().any(|l| (l.2 - z).abs() < TAKEN)
}

/// New level at a clicked elevation (snapped); None: elevation taken or the model refused.
pub fn place(ed: &mut Editor, z: f64) -> Option<i64> {
    place_exact(ed, snap_z(z))
}

/// The same at exactly `z`: a typed elevation is not snapped.
fn place_exact(ed: &mut Editor, z: f64) -> Option<i64> {
    if taken(ed, z) {
        ed.status = Some(crate::tr("tool.err.level_taken", &[]));
        return None;
    }
    let name = ed.next_level_name(z);
    let cur = ed.level;
    let id = ed.add_level(&name, z)?;
    ed.set_level(cur);
    Some(id)
}

/// Keys of a typed elevation: digits start it, units follow, Enter places the level there.
/// A refused text stays to be corrected.
pub fn type_keys(events: &[egui::Event], typed: &mut String, ed: &mut Editor) {
    for e in events {
        match e {
            egui::Event::Text(t) => {
                for c in t.chars() {
                    let starts = c.is_ascii_digit() || "+-.,\u{b1}".contains(c);
                    if (starts || !typed.is_empty()) && !c.is_control() && typed.chars().count() < 32 {
                        typed.push(c);
                    }
                }
            }
            egui::Event::Key { key: egui::Key::Backspace, pressed: true, .. } => {
                typed.pop();
            }
            egui::Event::Key { key: egui::Key::Enter, pressed: true, .. } if !typed.is_empty() => {
                match typed_elevation(typed, ed) {
                    Some(z) => {
                        if place_exact(ed, z).is_some() {
                            typed.clear();
                        }
                    }
                    None => ed.status = Some(level_win::elevation_bad(ed.tool.units, crate::ui_is_ru())),
                }
            }
            _ => {}
        }
    }
}

/// The typed text as an elevation above project zero, m.
pub fn typed_elevation(typed: &str, ed: &Editor) -> Option<f64> {
    level_win::parse_elevation_in(typed, ed.tool.units)
}

/// Line of the prospective level: name, elevation, distance to the level below. `at` is the
/// screen height and the elevation; `typed` is the text being typed.
pub fn overlay(p: &egui::Painter, rect: Rect, t: &Tokens, ed: &Editor, at: Option<(f32, f64)>, typed: &str) {
    let Some((y, z)) = at else { return };
    let col = if taken(ed, z) { t.text_dim } else { t.accent };
    p.line_segment(
        [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
        Stroke::new(1.5, col),
    );
    let u = ed.tool.units;
    let name = ed.next_level_name(z);
    let mut label = format!("{name}  {}", format_length(z, u));
    let below = ed
        .levels()
        .iter()
        .map(|l| l.2)
        .filter(|e| *e < z - TAKEN)
        .fold(f64::NEG_INFINITY, f64::max);
    if below.is_finite() {
        label += &format!("  Δ{}", format_length(z - below, u));
    }
    if !typed.is_empty() {
        label = format!("{typed}\u{2502}  {label}");
    }
    p.text(
        Pos2::new(rect.left() + 16.0, y - 4.0),
        egui::Align2::LEFT_BOTTOM,
        label,
        ddc_ui::typo::font(ddc_ui::theme::Role::Body),
        col,
    );
}

/// Where the line stands this frame: at the typed elevation, else at the snapped pointer.
/// `y_of` gives the screen height of an elevation.
pub fn line_at(ed: &Editor, typed: &str, hover: Option<f64>, y_of: impl Fn(f64) -> f32) -> Option<(f32, f64)> {
    let z = typed_elevation(typed, ed).filter(|_| !typed.is_empty()).or_else(|| hover.map(snap_z))?;
    Some((y_of(z), z))
}

fn h_level(app: &mut EditorApp) {
    if app.section.is_some() {
        app.sview.level_tool = true;
        app.sview.level_tool_at = app.section;
        app.ed.status = Some(crate::tr("hint.level.place", &[]));
    } else {
        app.start_level_edit(None);
    }
}

pub fn register(app: &mut EditorApp) {
    app.register_command("arch.level", h_level);
}

#[cfg(test)]
mod level_help_tests {
    use ddc_ui::i18n::Lang;

    /// On a plan the command opens a window: its help says so.
    #[test]
    fn the_level_help_tells_about_the_plan() {
        for (lang, word) in [(Lang::En, "plan view"), (Lang::De, "Grundriss"), (Lang::Ar, "المسقط")] {
            for id in ["cmd.arch.level.desc", "cmd.str.level.desc", "cmd.mgr.level.desc"] {
                let text = crate::catalog().t_in(lang, id);
                assert!(text.contains(word), "{lang:?} {id}: {text}");
            }
        }
    }
}
