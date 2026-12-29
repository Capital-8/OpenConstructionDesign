// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! An area of an own area scheme, drawn with the floor tool: by points, inside a wall loop or
//! from picked walls. One undo step per area.

use super::{opt_field, tup, Active, Opts, Rec};
use crate::editor::Editor;
use crate::units::Units;
use ddc_geom::V2;
use ddc_model::Error;
use ddc_ui::i18n::Catalog;

/// Starts drawing areas of `scheme` on the current level.
pub fn start(ed: &mut Editor, scheme: &str) {
    super::arm(ed, super::Kind::Floor, ddc_ui::i18n::current());
    if let Some(a) = ed.model_tool_mut() {
        a.opts.scheme = Some(scheme.to_string());
        a.types.clear();
    }
}

pub(super) fn rec(a: &Active, scheme: &str, outer: Vec<V2>, holes: Vec<Vec<V2>>) -> Rec {
    let rings: Vec<Vec<(f64, f64)>> = std::iter::once(&outer).chain(&holes).map(|r| r.iter().map(|p| tup(*p)).collect()).collect();
    let (level, share, scheme) = (a.level, a.opts.share, scheme.to_string());
    let (name, lang) = (a.opts.name.trim().to_string(), a.cat.lang);
    Rec::new("scheme_area", move |m| {
        if let Some(n) = m.scheme_overlap(&scheme, level, &rings, None)? {
            return Err(Error::Invalid(crate::tr_in(lang, "area_scheme.overlap", &[("name", &n)])));
        }
        let name = if name.is_empty() {
            let used: Vec<String> = m.scheme_report(&scheme)?.into_iter().flat_map(|l| l.areas).map(|a| a.name).collect();
            let auto = |n: usize| crate::tr_in(lang, "area_scheme.auto", &[("n", &n.to_string())]);
            // one of these is free: there are more of them than names taken
            (1..=used.len() + 1).map(auto).find(|n| !used.contains(n)).unwrap_or_default()
        } else {
            name.clone()
        };
        m.add_scheme_area(&scheme, level, &name, share, rings.clone())?;
        Ok(1)
    })
}

/// Option bar: how the outline is made, the area's name and the percent of it that counts.
pub(super) fn options(ui: &mut egui::Ui, cat: &Catalog, o: &mut Opts, u: Units) {
    super::floor::mode(ui, cat, o);
    if o.walls {
        opt_field::len(ui, &cat.t("core_tools.offset"), &mut o.overhang, (-2.0, 2.0), u);
    }
    ui.label(cat.t("props.name"));
    ui.add(egui::TextEdit::singleline(&mut o.name).desired_width(140.0).hint_text(cat.t("area_scheme.auto").replace("{n}", "1")));
    opt_field::percent(ui, &cat.t("area_scheme.share"), &mut o.share, (0.0, 1000.0));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::area_plan::tests::boxed;
    use crate::wall_tool::{Event, Key};
    use ddc_geom::v2;

    fn click(ed: &mut Editor, x: f64, y: f64) {
        ed.handle(Event::Move(v2(x, y)));
        ed.handle(Event::Click(v2(x, y)));
    }

    #[test]
    fn a_click_in_a_wall_loop_makes_an_area_and_no_slab() {
        let (mut ed, _) = boxed();
        ed.toggle_area_scheme().unwrap();
        let s = ed.area_scheme.clone().expect("the plan shows a scheme").scheme;
        start(&mut ed, &s);
        let undo0 = ed.undo_depth();
        ed.model_tool_mut().unwrap().opts.pick = true;
        ed.model_tool_mut().unwrap().opts.share = 50.0;
        click(&mut ed, 3.0, 2.0);
        assert_eq!(ed.undo_depth(), undo0 + 1);
        let a = ed.area_scheme.clone().unwrap().areas;
        assert_eq!(a.len(), 1, "{:?}", ed.status);
        // between the walls 5.6 x 3.6 m, half of it counted
        assert!((a[0].area() - 20.16).abs() < 1e-6 && (a[0].counted() - 10.08).abs() < 1e-6);
        assert!(!a[0].name.is_empty());
        let slabs: i64 = ed.model.sql().query_row("SELECT count(*) FROM slab", [], |r| r.get(0)).unwrap();
        assert_eq!(slabs, 0);
        // the same loop again is refused and names the area in the way
        click(&mut ed, 3.0, 2.0);
        assert_eq!(ed.undo_depth(), undo0 + 1);
        assert!(ed.status.clone().unwrap().contains(&a[0].name), "{:?}", ed.status);
        ed.undo();
        assert!(ed.area_scheme.clone().unwrap().areas.is_empty());
    }

    #[test]
    fn an_outline_by_points_with_a_niche_is_an_area_of_the_typed_name() {
        let mut ed = Editor::new_in_memory().unwrap();
        ed.toggle_area_scheme().unwrap();
        let s = ed.area_scheme.clone().unwrap().scheme;
        start(&mut ed, &s);
        ed.model_tool_mut().unwrap().opts.name = "Shop".into();
        // 4 x 3 less a 2 x 1 corner
        for p in [(0.0, 0.0), (4.0, 0.0), (4.0, 2.0), (2.0, 2.0), (2.0, 3.0), (0.0, 3.0)] {
            click(&mut ed, p.0, p.1);
        }
        ed.handle(Event::Key(Key::Enter));
        let a = ed.area_scheme.clone().unwrap().areas;
        assert_eq!(a.len(), 1, "{:?}", ed.status);
        assert_eq!(a[0].name, "Shop");
        assert!((a[0].area() - 10.0).abs() < 1e-6, "{}", a[0].area());
    }

    #[test]
    fn another_level_ends_the_drawing_of_areas() {
        let (mut ed, _) = boxed();
        ed.toggle_area_scheme().unwrap();
        let s = ed.area_scheme.clone().unwrap().scheme;
        let up = ed.model.add_level("L2", 3.0).unwrap();
        ed.reload().unwrap();
        start(&mut ed, &s);
        ed.set_level(up);
        assert!(ed.model_tool().is_none());
        assert!(ed.area_scheme.is_none(), "the other plan shows no scheme");
    }
}
