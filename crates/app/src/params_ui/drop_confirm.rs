// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Save of a parameter edit that removes values or category codes: a confirm names each
//! category, its value count and its code; Cancel keeps everything, Confirm saves as one undo step.

use super::{category_name, plural, run};
use crate::editor::Editor;
use crate::ui_kit as kit;
use ddc_model::{ParamExt, ParamLoss, ParamSpec};

/// An edit whose Save waits for the answer, with what it removes in the parameter's order.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Pending {
    pub id: i64,
    pub spec: ParamSpec,
    pub ext: ParamExt,
    pub drops: Vec<ParamLoss>,
    /// The type changes: codes of categories that stay ticked go too.
    pub retyped: bool,
}

impl Pending {
    /// (values, category codes) the edit removes.
    pub fn totals(&self) -> (usize, usize) {
        totals(&self.drops)
    }
}

pub(super) fn totals(drops: &[ParamLoss]) -> (usize, usize) {
    (drops.iter().map(|l| l.values).sum(), drops.iter().filter(|l| l.code.is_some()).count())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Ask {
    Confirm,
    Cancel,
}

/// Save of an edit. Nothing would go: saves now (Some). Otherwise parks it for the confirm
/// and returns None; the model is not touched.
pub(super) fn save_edit(
    ed: &mut Editor,
    pending: &mut Option<Pending>,
    id: i64,
    spec: ParamSpec,
    ext: ParamExt,
) -> Option<Result<(), String>> {
    match ed.model.param_losses(id, Some(&spec)) {
        Err(e) => Some(Err(e.to_string())),
        Ok(drops) if drops.is_empty() => Some(run(ed, move |m| m.save_param(Some(id), &spec, &ext).map(|_| ()))),
        Ok(drops) => {
            let was = ed.model.params().ok().and_then(|p| p.into_iter().find(|d| d.id == id));
            let retyped = was.is_some_and(|d| d.spec.ptype != spec.ptype);
            *pending = Some(Pending { id, spec, ext, drops, retyped });
            None
        }
    }
}

/// Applies the answer. Cancel: nothing changes (None). Confirm: the edit runs (Some).
pub(super) fn answer(
    ed: &mut Editor,
    pending: &mut Option<Pending>,
    ask: Ask,
) -> Option<Result<(), String>> {
    let Pending { id, spec, ext, .. } = pending.take()?;
    match ask {
        Ask::Cancel => None,
        Ask::Confirm => Some(run(ed, move |m| m.save_param(Some(id), &spec, &ext).map(|_| ()))),
    }
}

/// What goes, per category: a line with the value count, a line with the code.
pub(super) fn lines(p: &Pending, ru: bool) -> Vec<String> {
    let mut out = vec![];
    for l in &p.drops {
        let cat = category_name(&l.category, ru);
        if l.values > 0 {
            let n = plural(ru, "params_list.n_values", l.values);
            out.push(crate::tr_lang(ru, "param_drop.line", &[("category", cat), ("values", &n)]));
        }
        if let Some(code) = &l.code {
            out.push(crate::tr_lang(ru, "param_drop.code_line", &[("category", cat), ("code", code)]));
        }
    }
    out
}

/// Both numbers in one line: "3 values · Category codes: 2".
pub(super) fn total_line((values, codes): (usize, usize), ru: bool) -> String {
    let codes = crate::tr_lang(ru, "param_drop.codes", &[("n", &codes.to_string())]);
    format!("{} · {codes}", plural(ru, "params_list.n_values", values))
}

/// The modal; the answer of this frame, if any. Esc is Cancel; Enter never confirms.
pub(super) fn modal(ctx: &egui::Context, p: &Pending, ru: bool) -> Option<Ask> {
    let tr = |k: &'static str| crate::tr_str(ru, k);
    let th = ddc_ui::theme::of(ctx);
    let mut ev = None;
    let out = kit::modal_dialog("xs45.drop", ctx, |ui| {
        ui.set_width(th.d().row * 16.0);
        let (values, codes) = p.totals();
        kit::modal_title(ui, tr(if values > 0 { "param_drop.title" } else { "param_drop.title_codes" }));
        let intro = if p.retyped { "param_drop.intro_type" } else { "param_drop.intro" };
        ui.label(crate::tr_lang(ru, intro, &[("name", &p.spec.name)]));
        egui::ScrollArea::vertical().max_height(th.d().row * 10.0).show(ui, |ui| {
            for l in lines(p, ru) {
                ui.label(l);
            }
        });
        ui.label(egui::RichText::new(total_line((values, codes), ru)).strong());
        ui.label(egui::RichText::new(tr("param_drop.undo")).color(th.sem().text_secondary));
        kit::dialog_footer(ui, |ui| {
            let yes = if codes > 0 { "param_drop.confirm_codes" } else { "param_drop.confirm" };
            if kit::confirm_danger_button(ui, tr(yes), true).clicked() {
                ev = Some(Ask::Confirm);
            }
            if kit::cancel_button(ui, tr("param_drop.cancel")).clicked() {
                ev = Some(Ask::Cancel);
            }
        });
    });
    if out.should_close() {
        ev = Some(Ask::Cancel);
    }
    ev
}

/// Draws the pending confirm and applies its answer; Some when an edit ran.
pub(super) fn show(
    ctx: &egui::Context,
    ed: &mut Editor,
    pending: &mut Option<Pending>,
    ru: bool,
) -> Option<Result<(), String>> {
    let ask = modal(ctx, pending.as_ref()?, ru)?;
    answer(ed, pending, ask)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddc_model::{LayerSpec, OpeningSpec, PVal, ParamSet, ParamType, WallSpec};

    /// Context with the named font weights: a bare one panics on the first labelled button.
    fn font_ctx() -> egui::Context {
        let ctx = egui::Context::default();
        ddc_ui::theme::install_fonts(&ctx);
        let _ = ctx.run(Default::default(), |_| {});
        ctx
    }

    fn enter() -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0))),
            events: vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        }
    }

    struct Fx {
        ed: Editor,
        pid: i64,
        doors: Vec<i64>,
        win: i64,
        wall: i64,
    }

    /// "Mark" on walls, doors and windows: 3 door values, 1 window value, 1 wall value.
    fn fixture() -> Fx {
        let mut ed = Editor::new_in_memory().unwrap();
        let m = &mut ed.model;
        let lv = m.add_level("L1", 0.0).unwrap();
        let t = m
            .add_wall_type(
                "w",
                &[LayerSpec {
                    material: "brick".into(),
                    thickness: 0.2,
                }],
            )
            .unwrap();
        let wall = m
            .add_wall(&WallSpec {
                a: (0.0, 0.0),
                b: (5.0, 0.0),
                level: lv,
                base_offset: 0.0,
                height: 3.0,
                wall_type: t,
                offset0: None,
            })
            .unwrap();
        let mut open = |along: f64, kind: &str| {
            m.add_opening(
                wall,
                &OpeningSpec {
                    along,
                    width: 0.9,
                    sill: 0.0,
                    height: 2.1,
                    kind: kind.into(),
                },
            )
            .unwrap()
        };
        let doors = vec![open(0.5, "door"), open(1.5, "door"), open(2.5, "door")];
        let win = open(3.8, "window");
        let pid = m.add_param(&spec(&["wall", "door", "window"])).unwrap();
        let mut sets: Vec<ParamSet> = doors
            .iter()
            .chain([&win])
            .map(|d| ParamSet {
                param: pid,
                kind: "opening".into(),
                id: *d,
                value: Some(PVal::Text(format!("V{d}"))),
            })
            .collect();
        sets.push(ParamSet {
            param: pid,
            kind: "wall".into(),
            id: wall,
            value: Some(PVal::Text("A1".into())),
        });
        m.set_param_values(&sets).unwrap();
        Fx {
            ed,
            pid,
            doors,
            win,
            wall,
        }
    }

    fn spec(cats: &[&str]) -> ParamSpec {
        ParamSpec {
            name: "Mark".into(),
            ptype: ParamType::Text,
            per_type: false,
            unit: String::new(),
            group: String::new(),
            guid: None,
            categories: cats.iter().map(|c| c.to_string()).collect(),
        }
    }

    fn values(p: &Pending) -> Vec<(String, usize)> {
        p.drops.iter().map(|l| (l.category.clone(), l.values)).collect()
    }

    /// A classification with a code for walls and doors and no value on any element.
    fn coded() -> (Editor, i64) {
        let mut ed = Editor::new_in_memory().unwrap();
        ed.model.set_category_code("S", "wall", Some("21.10")).unwrap();
        ed.model.set_category_code("S", "door", Some("25.30")).unwrap();
        let id = ed.model.param_by_name("Classification.S").unwrap().unwrap().id;
        (ed, id)
    }

    fn codes(ed: &Editor, id: i64) -> Vec<String> {
        ed.model.param_losses(id, None).unwrap().into_iter().filter_map(|l| l.code).collect()
    }

    fn of(ed: &Editor, id: i64) -> ParamSpec {
        ed.model.params().unwrap().into_iter().find(|d| d.id == id).unwrap().spec
    }

    #[test]
    fn untick_with_only_a_code_asks_also_after_a_rename_to_a_plain_name() {
        for name in ["Classification.S", "Mark"] {
            let (mut ed, id) = coded();
            let mut pending = None;
            let mut s = ParamSpec { name: name.into(), ..of(&ed, id) };
            save_edit(&mut ed, &mut pending, id, s.clone(), ParamExt::default()).expect("a rename asks nothing").unwrap();
            s.categories.retain(|c| c != "wall");
            assert!(save_edit(&mut ed, &mut pending, id, s.clone(), ParamExt::default()).is_none(), "{name}");
            let p = pending.clone().unwrap();
            assert_eq!((p.totals(), p.retyped), ((0, 1), false));
            assert_eq!(codes(&ed, id), ["21.10", "25.30"]);
            for ru in [false, true] {
                let l = lines(&p, ru);
                assert_eq!(l.len(), 1);
                assert!(l[0].contains(category_name("wall", ru)) && l[0].contains("21.10") && !l[0].contains('{'), "{l:?}");
                let t = total_line(p.totals(), ru);
                assert!(t.contains('0') && t.contains('1') && !t.contains('{'), "{t}");
            }
            assert!(answer(&mut ed, &mut pending, Ask::Cancel).is_none());
            assert_eq!(codes(&ed, id), ["21.10", "25.30"]);
            let _ = save_edit(&mut ed, &mut pending, id, s, ParamExt::default());
            answer(&mut ed, &mut pending, Ask::Confirm).unwrap().unwrap();
            assert_eq!(codes(&ed, id), ["25.30"]);
            ed.undo();
            assert_eq!(codes(&ed, id), ["21.10", "25.30"]);
        }
    }

    #[test]
    fn type_change_with_only_codes_asks() {
        let (mut ed, id) = coded();
        let mut pending = None;
        let s = ParamSpec { ptype: ParamType::Number, ..of(&ed, id) };
        assert!(save_edit(&mut ed, &mut pending, id, s, ParamExt::default()).is_none());
        let p = pending.clone().unwrap();
        assert_eq!((p.totals(), p.retyped, lines(&p, false).len()), ((0, 2), true, 2));
        assert_eq!(of(&ed, id).ptype, ParamType::Text);
        answer(&mut ed, &mut pending, Ask::Confirm).unwrap().unwrap();
        assert!(codes(&ed, id).is_empty());
        ed.undo();
        assert_eq!(codes(&ed, id), ["21.10", "25.30"]);
    }

    #[test]
    fn type_change_with_values_is_refused_without_asking() {
        let mut f = fixture();
        let mut pending = None;
        let s = ParamSpec { ptype: ParamType::Number, ..spec(&["wall", "door", "window"]) };
        let r = save_edit(&mut f.ed, &mut pending, f.pid, s, ParamExt::default());
        assert!(matches!(r, Some(Err(_))) && pending.is_none());
        assert_eq!(count(&f), 5);
    }

    fn count(f: &Fx) -> usize {
        f.ed.model.param_values(f.pid).unwrap().len()
    }

    #[test]
    fn untick_with_values_asks_with_the_count_and_changes_nothing() {
        let mut f = fixture();
        let mut pending = None;
        let r = save_edit(&mut f.ed, &mut pending, f.pid, spec(&["wall", "window"]), ParamExt::default());
        assert!(r.is_none(), "Save must wait for the confirm");
        let p = pending.clone().expect("confirm shown");
        assert_eq!(values(&p), vec![("door".to_string(), 3)]);
        assert_eq!(count(&f), 5);
        assert_eq!(f.ed.model.params().unwrap()[0].spec.categories.len(), 3);
        for ru in [false, true] {
            let l = lines(&p, ru);
            assert_eq!(l.len(), 1);
            assert!(l[0].contains(category_name("door", ru)) && l[0].contains('3'), "{l:?}");
            assert!(!l[0].contains('{'), "{l:?}");
        }
    }

    #[test]
    fn cancel_keeps_values_and_categories() {
        let mut f = fixture();
        let mut pending = None;
        let _ = save_edit(&mut f.ed, &mut pending, f.pid, spec(&["wall"]), ParamExt::default());
        assert_eq!(
            values(pending.as_ref().unwrap()),
            vec![("door".to_string(), 3), ("window".to_string(), 1)]
        );
        assert!(answer(&mut f.ed, &mut pending, Ask::Cancel).is_none());
        assert!(pending.is_none());
        assert_eq!(count(&f), 5);
        assert_eq!(f.ed.model.params().unwrap()[0].spec.categories.len(), 3);
    }

    #[test]
    fn confirm_removes_in_one_undo_step_and_spares_other_categories() {
        let mut f = fixture();
        let mut pending = None;
        let _ = save_edit(&mut f.ed, &mut pending, f.pid, spec(&["wall", "window"]), ParamExt::default());
        answer(&mut f.ed, &mut pending, Ask::Confirm).unwrap().unwrap();
        assert!(pending.is_none());
        let left = f.ed.model.param_values(f.pid).unwrap();
        assert_eq!(left.len(), 2);
        assert!(left.contains_key(&("opening".to_string(), f.win)));
        assert!(left.contains_key(&("wall".to_string(), f.wall)));
        f.ed.undo();
        for d in &f.doors {
            assert_eq!(
                f.ed.model.param_value(f.pid, "opening", *d).unwrap(),
                Some(PVal::Text(format!("V{d}")))
            );
        }
        assert_eq!(count(&f), 5);
        assert_eq!(f.ed.model.params().unwrap()[0].spec.categories.len(), 3);
    }

    #[test]
    fn untick_without_values_saves_without_asking() {
        let mut f = fixture();
        let sets: Vec<ParamSet> = f
            .doors
            .iter()
            .map(|d| ParamSet {
                param: f.pid,
                kind: "opening".into(),
                id: *d,
                value: None,
            })
            .collect();
        f.ed.model.set_param_values(&sets).unwrap();
        let mut pending = None;
        let r = save_edit(&mut f.ed, &mut pending, f.pid, spec(&["wall", "window"]), ParamExt::default());
        assert!(pending.is_none());
        r.expect("saved at once").unwrap();
        assert_eq!(f.ed.model.params().unwrap()[0].spec.categories.len(), 2);
        assert_eq!(count(&f), 2);
    }

    #[test]
    fn modal_draws_in_both_languages_and_enter_does_not_confirm() {
        let mut f = fixture();
        for ru in [false, true] {
            let ctx = font_ctx();
            let mut pending = None;
            let _ = save_edit(&mut f.ed, &mut pending, f.pid, spec(&["wall", "window"]), ParamExt::default());
            for _ in 0..3 {
                let _ = ctx.run(enter(), |c| {
                    assert!(show(c, &mut f.ed, &mut pending, ru).is_none());
                });
            }
            assert!(pending.is_some(), "Enter must not answer the confirm");
            assert_eq!(count(&f), 5);
            assert!(crate::tr_str(ru, "param_drop.title") != "param_drop.title");
        }
    }

    #[test]
    fn strings_exist_in_both_languages() {
        for key in ["param_drop.title", "param_drop.intro", "param_drop.line", "param_drop.undo", "param_drop.confirm", "param_drop.cancel", "param_drop.title_codes", "param_drop.intro_type", "param_drop.code_line", "param_drop.codes", "param_drop.confirm_codes"] {
            let (en, ru) = (crate::tr_str(false, key), crate::tr_str(true, key));
            assert_ne!(en, key);
            assert_ne!(ru, key);
            assert_ne!(en, ru, "{key} not translated");
        }
    }
}
