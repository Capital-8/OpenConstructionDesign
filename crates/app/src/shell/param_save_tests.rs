// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The parameter window saved by its own OK button.
use super::*;
use crate::layout_contract::{app_in, driven_ctx, pass_on, Probe};
use ddc_geom::component::Value;
use egui::{Event, Modifiers, PointerButton};

struct Win {
    a: EditorApp,
    ctx: egui::Context,
    th: Theme,
    opening: i64,
    fid: i64,
}

impl Win {
    /// A wall with one window that is a component of a generated family, selected.
    fn new() -> Win {
        crate::layout_contract::own_folder();
        on_model_reset();
        let mut a = app_in(Lang::En);
        let wt = type_dialog::types_of(&a.ed.model, Fam::Wall)[0].0;
        let level = a.ed.level;
        let m = &mut a.ed.model;
        let wall = m
            .add_wall(&ddc_model::WallSpec {
                a: (0.0, 0.0),
                b: (8.0, 0.0),
                level,
                base_offset: 0.0,
                height: 3.0,
                wall_type: wt,
                offset0: None,
            })
            .unwrap();
        let opening = m
            .add_opening(
                wall,
                &ddc_model::OpeningSpec {
                    along: 2.0,
                    width: 1.2,
                    sill: 0.9,
                    height: 1.4,
                    kind: "window".into(),
                },
            )
            .unwrap();
        m.migrate_openings_to_components().unwrap();
        let comp = m.opening_component(opening).unwrap().unwrap();
        let fid = crate::fam_params_ui::family_of(m, comp).unwrap();
        a.ed.selection = vec![Sel::Opening(opening)];
        let (ctx, th) = driven_ctx();
        Win {
            a,
            ctx,
            th,
            opening,
            fid,
        }
    }

    fn frame(&mut self, events: Vec<Event>) -> Probe {
        let id = egui::Id::new(("ddc.dialog", "param_editor"));
        let a = &mut self.a;
        pass_on(
            &self.ctx,
            &mut self.th,
            id,
            (1600.0, 1000.0),
            events,
            &mut |c: &egui::Context| windows(c, a),
        )
    }

    fn ok(&mut self) {
        for _ in 0..5 {
            self.frame(vec![]);
        }
        let p = self.frame(vec![]);
        let pos = p
            .controls
            .iter()
            .find(|c| c.label == "OK" && !c.clipped_out)
            .unwrap_or_else(|| panic!("no OK: {:?}", p.text))
            .rect
            .center();
        let btn = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![btn(true)]);
        self.frame(vec![btn(false)]);
    }

    /// Opens the window as the command does, lets `edit` change what it holds, presses OK.
    fn save(&mut self, edit: impl FnOnce(&mut Draft)) -> bool {
        open_params(&mut self.a);
        with(|s| edit(s.params.as_mut().unwrap()));
        self.ok();
        with(|s| s.params.is_none())
    }

    /// The type of the selected window: the family also carries sizes nobody is placed with.
    fn placed(&self, d: &Draft) -> (i64, usize) {
        let m = &self.a.ed.model;
        let t = m
            .component(m.opening_component(self.opening).unwrap().unwrap())
            .unwrap()
            .ctype;
        let name = m
            .comp_types(self.fid)
            .unwrap()
            .into_iter()
            .find(|x| x.0 == t)
            .unwrap()
            .1;
        (t, d.types.iter().position(|x| x.0 == name).unwrap())
    }

    fn width(&self) -> f64 {
        self.a.ed.opening(self.opening).unwrap().width
    }

    fn reopened(&mut self) -> Draft {
        with(|s| s.params = None);
        open_params(&mut self.a);
        with(|s| s.params.take()).unwrap()
    }
}

fn row<'a>(d: &'a mut Draft, name: &str) -> &'a mut param_editor::Row {
    d.rows.iter_mut().find(|r| r.name == name).unwrap()
}

#[test]
fn a_default_a_formula_and_a_new_parameter_are_saved_and_undone() {
    let mut w = Win::new();
    assert!(w.save(|d| {
        d.rows.push(param_editor::Row {
            name: "Gap".into(),
            kind: ddc_geom::component::Kind::Length,
            instance: false,
            value: "15mm".into(),
            formula: String::new(),
        });
    }));
    let mut d = w.reopened();
    assert_eq!(row(&mut d, "Gap").value, "15mm");
    assert!(w.save(|d| row(d, "Gap").value = "25mm".into()));
    assert_eq!(row(&mut w.reopened(), "Gap").value, "25mm");
    assert!(w.save(|d| row(d, "Gap").formula = "Width / 10".into()));
    assert_eq!(row(&mut w.reopened(), "Gap").formula, "Width / 10");
    w.a.ed.undo();
    assert_eq!(row(&mut w.reopened(), "Gap").formula, "");
    w.a.ed.undo();
    w.a.ed.undo();
    assert!(
        !w.reopened().rows.iter().any(|r| r.name == "Gap"),
        "one step each"
    );
}

#[test]
fn a_type_size_moves_the_hole_and_is_shown_again() {
    let mut w = Win::new();
    let d = w.reopened();
    let at = d.rows.iter().position(|r| r.name == "Width").unwrap();
    let (t, row_of_t) = w.placed(&d);
    assert!(w.save(|d| d.types[row_of_t].1[at] = "1500mm".into()));
    assert!((w.width() - 1.5).abs() < 1e-9, "{}", w.width());
    assert_eq!(w.reopened().types[row_of_t].1[at], "1500mm");
    assert!(w
        .a
        .ed
        .model
        .comp_type_values(t)
        .unwrap()
        .contains(&("Width".into(), Value::Num(1.5))));
    w.a.ed.undo();
    assert!((w.width() - 1.2).abs() < 1e-9);
}

#[test]
fn a_rename_and_a_broken_formula_save_nothing_and_keep_the_window() {
    let mut w = Win::new();
    assert!(w.save(|d| {
        d.rows.push(param_editor::Row {
            name: "Gap".into(),
            kind: ddc_geom::component::Kind::Length,
            instance: false,
            value: "15mm".into(),
            formula: String::new(),
        });
    }));
    let before = w.reopened();
    let at = before.rows.iter().position(|r| r.name == "Width").unwrap();
    let row_of_t = w.placed(&before).1;
    assert!(!w.save(|d| {
        d.types[row_of_t].1[at] = "1500mm".into();
        row(d, "Gap").name = "G2".into();
    }));
    assert!(
        w.a.ed.status.as_deref().is_some_and(|s| s.contains("Gap")),
        "{:?}",
        w.a.ed.status
    );
    assert!((w.width() - 1.2).abs() < 1e-9, "nothing half saved");
    with(|s| s.params = None);
    assert!(!w.save(|d| {
        d.types[row_of_t].1[at] = "1500mm".into();
        row(d, "Gap").formula = "NoSuch * 2".into();
    }));
    assert_eq!(w.reopened(), before);
}
