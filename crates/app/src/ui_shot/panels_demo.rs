// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! `panel-demo NAME`: the project browser, the properties, the library and the type windows in
//! the states a picture needs. The scripts are in tests/shots/families216.
use crate::editor::Sel;
use crate::shell::panels::type_dialog::{types_by_name, Fam};
use crate::shell::panels::{browser, library_fav, library_win, replace_type, type_catalog_view, type_drag, type_library};
use crate::shell::EditorApp;
use ddc_model::{ColumnSpec, CompSpec, LayerSpec, MemberShape, RampSpec, ShaftSpec, TypeKind};
use eframe::egui;

pub(super) fn open(app: &mut EditorApp, ctx: &egui::Context, what: &str) -> Result<(), String> {
    let (name, arg) = what.split_once(' ').unwrap_or((what, ""));
    let used = |app: &EditorApp, fam| {
        let m = &app.ed.model;
        let of = |t: &(i64, String)| {
            let act = browser::Act::Type(fam, t.0);
            replace_type::instances(m, act, None).len()
        };
        types_by_name(m, fam).into_iter().max_by_key(of).map(|t| t.0).ok_or_else(|| "the project has no such type".to_string())
    };
    match name {
        "fill" => fill(app).map_err(|e| e.to_string())?,
        "big" => big(app, arg.parse().map_err(|_| "panel-demo big N")?).map_err(|e| e.to_string())?,
        "width" => width(app, ctx, arg)?,
        "feet" => app.ed.set_units(crate::units::Units::Imperial),
        "expand" => browser::with(|s| s.expand = true),
        "find" => browser::with(|s| {
            s.expand = false;
            s.query = arg.to_string();
        }),
        "find-prop" => ctx.memory_mut(|m| m.request_focus(crate::ui_kit::find::find_id())),
        "select-wall" => {
            let id = app.ed.walls.first().ok_or("no wall on this level")?.id;
            app.ed.selection = vec![Sel::Wall(id)];
        }
        "wall-type" => {
            let id = used(app, Fam::Wall)?;
            crate::shell::panels::with_type_dialog(&app.ed, Fam::Wall, id);
        }
        "member-type" => {
            let id = used(app, Fam::Member)?;
            crate::shell::panels::with_type_dialog(&app.ed, Fam::Member, id);
        }
        "replace" | "replace-pinned" => {
            let id = used(app, Fam::Wall)?;
            let to = types_by_name(&app.ed.model, Fam::Wall).into_iter().find(|t| t.0 != id);
            if name == "replace-pinned" {
                replace_type::pin_first(&mut app.ed, browser::Act::Type(Fam::Wall, id))?;
            }
            replace_type::open_with(browser::Act::Type(Fam::Wall, id), to.map(|t| t.0));
            if name == "replace-pinned" {
                replace_type::ask_shown();
            }
        }
        "shelves" => shelves(app, arg != "none"),
        "pins" => {
            // as the settings file has them, by the names of the rows
            let rows = if arg == "none" { "" } else { ">props.height|>props.length" };
            app.prefs = crate::prefs::Prefs::parse(&format!("{}props.pins={rows}\n", app.prefs.text()));
        }
        "names" => {
            let all = app.ed.model.type_catalog(TypeKind::Wall).map_err(|e| e.to_string())?;
            let t = all.first().ok_or("no wall type")?;
            let edit = Some(type_catalog_view::Edit::Rename(t.id, t.name.clone()));
            let st = type_catalog_view::CatState { edit, ..Default::default() };
            let mode = type_library::Mode::Catalog(st);
            type_library::with(|l| *l = Some(type_library::Library { mode, ..Default::default() }));
        }
        "drag" => {
            let id = used(app, Fam::Member)?;
            egui::DragAndDrop::set_payload(ctx, type_drag::TypeDrag { fam: Fam::Member, id });
        }
        "library" => library(app, arg)?,
        "close" => {
            browser::with(|s| {
                s.library = None;
                s.type_dlg = None;
            });
            type_library::with(|l| *l = None);
            crate::shell::panels::wall_type_editor::with(|d| *d = None);
            replace_type::close();
        }
        x => return Err(format!("panel-demo: no state {x}")),
    }
    Ok(())
}

/// `browser|props N|min`: a panel at that width.
fn width(app: &mut EditorApp, ctx: &egui::Context, arg: &str) -> Result<(), String> {
    let (panel, w) = arg.split_once(' ').ok_or("panel-demo width browser|props N|min")?;
    let least = match panel {
        "browser" => crate::shell::dock_ui::BROWSER_MIN_W,
        "props" => {
            // the least width is that of the small default layout
            app.prefs.compact_default |= w == "min";
            app.prefs.props_min_w()
        }
        x => return Err(format!("panel-demo width: no panel {x}")),
    };
    let w = match w {
        "min" => least,
        n => n.parse().map_err(|_| "panel-demo width: a number or min")?,
    };
    match panel {
        "browser" => app.prefs.browser_width = w,
        _ => app.prefs.props_width = w,
    }
    // a panel keeps the width of its first frame: forget it
    ctx.data_mut(|d| d.remove_by_type::<egui::containers::panel::PanelState>());
    Ok(())
}

/// Favourites and recent of the browser: the board of [`fill`] and families of the library.
fn shelves(app: &mut EditorApp, on: bool) {
    let all = if on { ddc_model::library().unwrap_or_default() } else { vec![] };
    let some = all.iter().step_by(all.len().div_ceil(4).max(1)).filter_map(|f| Some((f.name.clone(), f.types.first()?.name.clone())));
    let mut used: Vec<(String, String)> = if on { vec![("Board".into(), "A".into())] } else { vec![] };
    used.extend(some);
    app.prefs.fav_families = used.iter().take(2).map(|u| u.0.clone()).collect();
    app.prefs.recent_families = used.into_iter().map(|(f, t)| format!("{f} : {t}")).collect();
}

/// Two boards of one type, one of them lifted: the type has two versions.
fn boards(m: &mut ddc_model::Model, level: i64) -> Result<(), ddc_model::Error> {
    let def = "family Board\ncategory furniture\nparam Width length type 800mm\nparam Lift length instance 0mm\n\
               extrude Plate rect(0, 0, Width, 20mm) z(Lift, Lift + 20mm)\ntype A Width=800mm\n";
    let family = m.load_family(def)?;
    let Some(ty) = m.comp_type_id(family, "A")? else { return Ok(()) };
    let mut spec = CompSpec::at(level, ty, -8.0, -8.0);
    m.add_component(&spec)?;
    spec.values = vec![("Lift".into(), ddc_geom::component::Value::Num(0.1))];
    m.add_component(&spec)?;
    Ok(())
}

/// Wall types that sort by number, a ramp, a shaft and a duct beside what the project has.
fn fill(app: &mut EditorApp) -> Result<(), ddc_model::Error> {
    let level = app.ed.level;
    let top = app.ed.levels().into_iter().map(|l| l.0).find(|l| *l != level);
    let m = &mut app.ed.model;
    for mm in [1000, 100, 200] {
        let layer = LayerSpec { material: "Brick".into(), thickness: f64::from(mm) / 1000.0 };
        m.add_wall_type(&format!("Brick {mm}"), &[layer])?;
    }
    m.add_member_type("Column 300x300", &MemberShape::Rect { b: 0.3, h: 0.3 }, "Concrete")?;
    boards(m, level)?;
    m.add_ramp(&RampSpec::new(level, None, vec![(0.0, -12.0), (12.0, -12.0)]))?;
    if let Some(top_level) = top {
        let ring = vec![(-6.0, -6.0), (-4.0, -6.0), (-4.0, -4.0), (-6.0, -4.0)];
        m.add_shaft(&ShaftSpec { level, top_level, base_offset: 0.0, top_offset: 0.0, ring })?;
    }
    let s = m.add_mep_system("S1", ddc_model::SystemKind::SupplyAir)?;
    let round = ddc_model::MepSection::new(ddc_model::MepDomain::Duct, ddc_model::MepShape::Round { d: 0.4 });
    m.add_mep_run(&ddc_model::RunSpec::new(s, level, round, vec![(0.0, -16.0, 3.0), (8.0, -16.0, 3.0)]))?;
    app.ed.reload()?;
    app.plan.fit(&app.ed);
    Ok(())
}

/// `n` columns of forty sections on twenty levels: the tree of a large project.
fn big(app: &mut EditorApp, n: usize) -> Result<(), ddc_model::Error> {
    const LEVELS: usize = 20;
    const TYPES: usize = 40;
    let m = &mut app.ed.model;
    let mut levels = vec![];
    for i in 0..LEVELS {
        levels.push(m.add_level(&format!("T{:02}", i + 1), 10.0 + 3.0 * i as f64)?);
    }
    let mut types = vec![];
    for i in 0..TYPES {
        let b = 0.2 + 0.01 * i as f64;
        let name = format!("Column {}x{}", 200 + 10 * i, 200 + 10 * i);
        types.push(m.add_member_type(&name, &MemberShape::Rect { b, h: b }, "Concrete")?);
    }
    // the plan shows the lowest level: few columns there, the picture is of the tree
    let shown = n.div_ceil(LEVELS).min(200);
    let per = (n - shown).div_ceil(LEVELS - 1).max(1);
    let side = (per as f64).sqrt().ceil() as usize;
    let specs: Vec<ColumnSpec> = (0..n)
        .map(|i| {
            let (floor, k) = if i < shown { (0, i) } else { (1 + (i - shown) / per, (i - shown) % per) };
            ColumnSpec {
                level: levels[floor],
                top_level: None,
                member_type: types[i % TYPES],
                structural: true,
                at: ((k % side) as f64 * 3.0, (k / side) as f64 * 3.0),
                base_offset: 0.0,
                top_offset: 2.8,
                rotation: 0.0,
                top_at: None,
            }
        })
        .collect();
    m.add_columns(&specs)?;
    app.ed.reload()?;
    app.ed.set_level(levels[0]);
    app.plan.fit(&app.ed);
    Ok(())
}

/// `cards` (nothing picked), `size` (the third size of a family picked), `fav`, `recent`.
fn library(app: &mut EditorApp, what: &str) -> Result<(), String> {
    let all = ddc_model::library().map_err(|e| e.to_string())?;
    let sized = all.iter().find(|f| f.types.len() > 2).ok_or("no family with three sizes")?;
    let some: Vec<String> = all.iter().step_by(all.len().div_ceil(6).max(1)).map(|f| f.name.clone()).collect();
    let mut lib = library_win::Library::default();
    match what {
        "cards" => {}
        "size" => {
            lib.pick = Some(sized.name.clone());
            lib.ty = Some(sized.types[2].name.clone());
        }
        "fav" => {
            app.prefs.fav_families = some;
            lib.shelf = Some(library_fav::Shelf::Favourites);
        }
        "recent" => {
            app.prefs.recent_families = some.into_iter().map(|f| format!("{f} : {f}")).collect();
            lib.shelf = Some(library_fav::Shelf::Recent);
        }
        x => return Err(format!("panel-demo library: no state {x}")),
    }
    browser::with(|s| s.library = Some(lib));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_panel_state_of_the_scripts_opens() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/shots/families216");
        let mut n = 0;
        for f in std::fs::read_dir(dir).unwrap() {
            let f = f.unwrap().path();
            let steps = super::super::parse(&std::fs::read_to_string(&f).unwrap()).unwrap_or_else(|e| panic!("{f:?}: {e}"));
            let ed = crate::editor::Editor::new_in_memory().unwrap();
            let mut app = EditorApp::new(ed, None, String::new());
            let ctx = egui::Context::default();
            for s in steps {
                match s.verb.as_str() {
                    "sample-demo" => {
                        let kind = ddc_io::sheets::dset_samples::Sample::parse(&s.arg).unwrap();
                        ddc_io::sheets::dset_samples::sample_into(&mut app.ed.model, kind).unwrap();
                        app.ed.reload().unwrap();
                    }
                    "panel-demo" => {
                        // the pictures take the whole number, the check a small one
                        let arg = if s.arg.starts_with("big ") { "big 200" } else { &s.arg };
                        open(&mut app, &ctx, arg).unwrap_or_else(|e| panic!("{f:?} line {}: {e}", s.line));
                        n += 1;
                    }
                    _ => {}
                }
            }
            open(&mut app, &ctx, "close").unwrap();
            browser::with(|s| *s = browser::LaneC::default());
        }
        crate::units::set_active_units(crate::units::Units::Metric);
        assert!(n > 20, "{n}");
    }
}
