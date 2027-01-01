// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! `window-demo NAME`: windows, panels and cards that no command opens alone, on made-up data.
use crate::shell::EditorApp;
use ddc_model::{DimKind, DimRef, DimSpec, DimStyle, SheetDef, ViewKey};
use eframe::egui;

pub(super) fn open(app: &mut EditorApp, ctx: &egui::Context, name: &str) -> Result<(), String> {
    crate::modify_tools::tag_types_ui::close();
    let (what, ask) = name.strip_suffix("-ask").map_or((name, false), |w| (w, true));
    match what {
        "dwg" => {
            let mut w = crate::sheet_view::LayersWin::new(&app.ed, app.sh.cat.lang == ddc_ui::i18n::Lang::Ru);
            if ask {
                w.table.rows[2].name = "A-1".into();
                w.close();
            }
            crate::sheet_view::with(|s| s.layers = Some(w));
        }
        "tags" if ask => crate::modify_tools::tag_types_ui::open_asking(&mut app.ed)?,
        "tags" => crate::modify_tools::tag_types_ui::open(&app.ed, &[]),
        "share" => crate::star::share::open_empty(app),
        // `help:walls`, `help:cmd:arch.door`: one page of the help window
        x if x.starts_with("help:") => crate::help::open_topic(&x["help:".len()..]),
        "numbers" => {
            let mut ids = vec![];
            for n in ["1", "2", "3"] {
                ids.push(app.ed.model.add_sheet(&SheetDef::new(n, n)).map_err(|e| e.to_string())?);
            }
            let w = crate::sheet_view::NumbersWin::new(&app.ed, ids);
            crate::sheet_view::with(|s| s.numbers = Some(w));
        }
        "dimstyle" => dimstyle(app, ctx, ask).map_err(|e| e.to_string())?,
        "scheme" => {
            app.ed.toggle_area_scheme().map_err(|e| e.to_string())?;
            let s = app.ed.area_scheme.as_ref().map(|s| s.scheme.clone()).ok_or("no area scheme is shown")?;
            for (x, n) in [(0.0, "1"), (5.0, "2")] {
                let ring = vec![(x, 0.0), (x + 4.0, 0.0), (x + 4.0, 3.0), (x, 3.0)];
                app.ed.model.add_scheme_area(&s, app.ed.level, n, 100.0, vec![ring]).map_err(|e| e.to_string())?;
            }
            app.ed.reload().map_err(|e| e.to_string())?;
            if ask {
                crate::area_scheme_ui::ask_shown(ctx, &app.ed);
            }
        }
        x => return Err(format!("window-demo: no window {x}")),
    }
    Ok(())
}

/// Two dimensions in a style that the plan also takes for its outer dimensions, one selected.
fn dimstyle(app: &mut EditorApp, ctx: &egui::Context, ask: bool) -> Result<(), ddc_model::Error> {
    let level = app.ed.level;
    let mut ids = vec![];
    for y in [0.0, 2.0] {
        let refs = vec![DimRef::Point((0.0, y)), DimRef::Point((4.0, y))];
        let d = DimSpec { level, kind: DimKind::Linear, refs, dir: (1.0, 0.0), side: 1.0, offset: 1.0, tier: -1, auto: false };
        ids.push(app.ed.model.add_dim(&d)?);
    }
    let style = DimStyle { name: "A".into(), ..Default::default() };
    let id = app.ed.model.add_dim_style(&style, &ids, &[])?;
    app.ed.model.edit_view_gfx(ViewKey::Plan(level), |g| g.dim_style = Some(id))?;
    app.ed.reload()?;
    app.ed.selection.clear();
    app.plan.dims.pick(ids[0]);
    if ask {
        crate::dim_style_ui::ask_shown(ctx, id);
    }
    Ok(())
}
