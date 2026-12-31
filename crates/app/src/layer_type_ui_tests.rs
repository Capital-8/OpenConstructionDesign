// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Layers of walls, floors, roofs and ceilings changed in the properties, by the real fields.
use super::*;
use crate::layout_contract::{driven_ctx, pass_on, Probe};
use ddc_model::{CeilingSpec, LayerSpec, OpeningSpec, SlabSpec, WallSpec};
use egui::{Event, Key, Modifiers, PointerButton};

struct Hand {
    ed: Editor,
    ctx: egui::Context,
    th: ddc_ui::Theme,
    walls: Vec<i64>,
}

const T1: &str = "1 · Thickness";
const T2: &str = "2 · Thickness";

impl Hand {
    /// Three walls of one type of brick 200 and plaster 20, the first selected; a door in it.
    fn new() -> Hand {
        crate::layout_contract::own_folder();
        crate::shell::highlight::clear();
        let mut ed = Editor::new_in_memory().unwrap();
        let level = ed.level;
        let layers = [LayerSpec { material: "brick".into(), thickness: 0.2 }, LayerSpec { material: "plaster".into(), thickness: 0.02 }];
        let wall_type = ed.model.add_wall_type("Brick 220", &layers).unwrap();
        let walls: Vec<i64> = (0..3)
            .map(|i| {
                let y = f64::from(i) * 5.0;
                let s = WallSpec { a: (0.0, y), b: (6.0, y), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None };
                ed.model.add_wall(&s).unwrap()
            })
            .collect();
        let door = OpeningSpec { along: 1.0, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() };
        ed.model.add_opening(walls[0], &door).unwrap();
        ed.reload().unwrap();
        ed.selection = vec![Sel::Wall(walls[0])];
        let (ctx, th) = driven_ctx();
        Hand { ed, ctx, th, walls }
    }

    fn frame(&mut self, events: Vec<Event>) -> Probe {
        let ed = &mut self.ed;
        pass_on(&self.ctx, &mut self.th, egui::Id::new("layer_type_hand"), (600.0, 1000.0), events, &mut |c: &egui::Context| {
            egui::CentralPanel::default().show(c, |ui| props(ui, ed, false));
        })
    }

    fn texts(&mut self) -> Vec<String> {
        self.frame(vec![]);
        self.frame(vec![]).text
    }

    fn says(&mut self, part: &str) -> bool {
        self.texts().iter().any(|t| t.contains(part))
    }

    /// Clicks the `n`-th control of that name.
    fn click_nth(&mut self, label: &str, n: usize) {
        for _ in 0..4 {
            self.frame(vec![]);
        }
        let p = self.frame(vec![]);
        let hits: Vec<_> = p.controls.iter().filter(|c| c.label == label && !c.clipped_out).collect();
        let pos = hits.get(n).unwrap_or_else(|| panic!("no {label:?} {n}: {:?}", p.text)).rect.center();
        let btn = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![btn(true)]);
        self.frame(vec![btn(false)]);
        self.frame(vec![]);
    }

    fn click(&mut self, label: &str) {
        self.click_nth(label, 0);
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
    }

    fn enter(&mut self, field: &str, text: &str) {
        self.click(field);
        self.key(Key::A, Modifiers::COMMAND);
        self.frame(vec![Event::Text(text.into())]);
        self.key(Key::Enter, Modifiers::NONE);
        self.frame(vec![]);
    }

    fn type_of(&self, table: &str, id: i64) -> TypeRef {
        self.ed.model.type_ref(table, id).unwrap().unwrap()
    }

    fn name(&self, t: TypeRef) -> String {
        self.ed.model.type_info(t).unwrap().unwrap().name
    }

    /// Thicknesses of the layers of wall `i`, in tenths of a millimetre.
    fn mm(&self, i: usize) -> Vec<i64> {
        sizes(&self.ed.model, self.type_of("wall", self.walls[i]))
    }
}

fn sizes(m: &Model, t: TypeRef) -> Vec<i64> {
    layers_of(m, t).unwrap().iter().map(|l| (l.thickness * 1e4).round() as i64).collect()
}

#[test]
fn a_thickness_changes_all_of_the_type_in_one_step_and_offers_undo() {
    let mut h = Hand::new();
    assert!(h.says("All 3 of this type"), "the count stands before the change");
    assert!(h.says("Doors and windows in these walls: 1"));
    let step = h.ed.top_entry();
    h.enter(T1, "300");
    assert!((0..3).all(|i| h.mm(i) == [3000, 200]), "{:?}", h.mm(1));
    assert!(h.ed.status.as_deref().is_some_and(|s| s.contains('3')), "{:?}", h.ed.status);
    assert!(h.ed.undo_offer.is_some());
    assert!(crate::shell::highlight::shows(&[mark(h.type_of("wall", h.walls[0]))]));
    h.click("Rename to Brick 320");
    assert_eq!(h.name(h.type_of("wall", h.walls[2])), "Brick 320");
    h.ed.undo();
    assert_eq!((h.mm(2), h.ed.top_entry()), (vec![2000, 200], step), "one step holds the size and the name");
}

#[test]
fn only_this_one_moves_to_a_copy_of_the_type() {
    let mut h = Hand::new();
    h.click("Only this one");
    h.enter(T1, "+50");
    assert_eq!((h.mm(0), h.mm(1), h.mm(2)), (vec![2500, 200], vec![2000, 200], vec![2000, 200]));
    assert_eq!(h.name(h.type_of("wall", h.walls[0])), "Brick 270");
    assert!(h.ed.status.as_deref().is_some_and(|s| s.contains("Brick 270")), "{:?}", h.ed.status);
    h.ed.undo();
    assert_eq!(h.type_of("wall", h.walls[0]), h.type_of("wall", h.walls[1]), "one step back");
}

#[test]
fn several_selected_walls_change_together_and_mixed_types_show_nothing() {
    let mut h = Hand::new();
    h.ed.selection = vec![Sel::Wall(h.walls[0]), Sel::Wall(h.walls[1])];
    h.click("Only these 2");
    h.enter(T2, "30");
    assert_eq!((h.mm(0), h.mm(1), h.mm(2)), (vec![2000, 300], vec![2000, 300], vec![2000, 200]));
    h.ed.selection = vec![Sel::Wall(h.walls[0]), Sel::Wall(h.walls[2])];
    assert!(!h.says("Thickness"), "one field for two types would be untrue");
}

#[test]
fn a_refused_thickness_stays_with_reason_and_range() {
    let mut h = Hand::new();
    let step = h.ed.top_entry();
    for (typed, range) in [("-5", "above zero"), ("0", "above zero"), ("abc", "above zero"), ("9000", "At most ")] {
        h.enter(T1, typed);
        assert_eq!(h.mm(0), [2000, 200], "{typed}");
        let t = h.texts();
        assert!(t.iter().any(|t| t.starts_with("1 · Thickness: ") && t.contains(range)), "{typed}: {t:?}");
        assert!(t.iter().any(|t| t == typed), "the typed text stays: {t:?}");
    }
    assert_eq!(h.ed.top_entry(), step);
    h.enter("Total", "15");
    assert!(h.says("Total: At least "), "the plaster alone is 20");
    h.enter(T1, "240");
    assert_eq!(h.mm(0), [2400, 200]);
    assert!(!h.says("At most ") && !h.says("At least "));
}

#[test]
fn a_new_total_goes_to_the_core() {
    let mut h = Hand::new();
    h.enter("Total", "320");
    assert_eq!(h.mm(1), [3000, 200]);
}

#[test]
fn layers_are_added_and_removed_but_the_last_one_stays() {
    let mut h = Hand::new();
    h.click("Add layer");
    assert_eq!(h.mm(2), [2000, 200, 200]);
    h.click_nth("Remove layer", 1);
    h.click_nth("Remove layer", 1);
    assert_eq!(h.mm(2), [2000]);
    let p = h.frame(vec![]);
    assert!(!p.controls.iter().any(|c| c.label == "Remove layer"), "a type needs a layer");
    h.ed.undo();
    assert_eq!(h.mm(2), [2000, 200]);
}

#[test]
fn pinned_walls_are_asked_about_first() {
    let mut h = Hand::new();
    h.ed.model.pin(&[("wall", h.walls[1])]).unwrap();
    h.ed.reload().unwrap();
    h.enter(T1, "300");
    assert_eq!(h.mm(0), [2000, 200], "nothing before the answer");
    assert!(h.says("Pinned elements of this type: 1"));
    h.click("Cancel");
    assert!(!h.says("Pinned elements") && h.mm(0) == [2000, 200]);
    h.enter(T1, "300");
    h.click("Without pinned");
    assert_eq!((h.mm(0), h.mm(1), h.mm(2)), (vec![3000, 200], vec![2000, 200], vec![3000, 200]));
    h.ed.undo();
    h.enter(T1, "300");
    h.click("Change them too");
    assert_eq!((h.mm(0), h.mm(1)), (vec![3000, 200], vec![3000, 200]));
    assert!(h.ed.model.is_pinned("wall", h.walls[1]).unwrap());
}

#[test]
fn only_a_pinned_wall_is_asked_about_too() {
    let mut h = Hand::new();
    h.ed.model.pin(&[("wall", h.walls[0])]).unwrap();
    h.ed.reload().unwrap();
    h.click("Only this one");
    h.enter(T1, "300");
    assert_eq!(h.mm(0), [2000, 200], "nothing before the answer");
    let p = h.frame(vec![]);
    assert!(!p.controls.iter().any(|c| c.label == "Without pinned"), "nothing would be left to change");
    h.click("Change them too");
    assert_eq!((h.mm(0), h.mm(1)), (vec![3000, 200], vec![2000, 200]));
    assert!(h.ed.model.is_pinned("wall", h.walls[0]).unwrap());
}

#[test]
fn floors_and_ceilings_of_one_type_are_counted_and_changed_the_same_way() {
    let mut h = Hand::new();
    let level = h.ed.level;
    let slab_type = h.ed.model.add_slab_type("Deck 200", &[LayerSpec { material: "concrete".into(), thickness: 0.2 }]).unwrap();
    let ring = |x: f64| vec![(x, 20.0), (x + 4.0, 20.0), (x + 4.0, 24.0), (x, 24.0)];
    let floor = SlabSpec { level, slab_type, offset: 0.0, outer: ring(0.0), holes: vec![] };
    let a = h.ed.model.add_slab(&floor).unwrap();
    let ceiling = CeilingSpec { level, slab_type, height: 2.7, outer: ring(6.0), holes: vec![] };
    let b = h.ed.model.add_ceiling(&ceiling).unwrap();
    h.ed.reload().unwrap();
    h.ed.selection = vec![Sel::Slab(a)];
    assert!(h.says("All 2 of this type") && h.says("The top stays in place."));
    h.enter(T1, "250");
    assert_eq!(sizes(&h.ed.model, h.type_of("ceiling", b)), [2500]);
    h.ed.selection = vec![Sel::Body(crate::editor::bodies::BodyKind::Ceiling, b)];
    assert!(h.says("The underside stays in place."));
    h.click("Only this one");
    h.enter(T1, "100");
    assert_eq!(sizes(&h.ed.model, h.type_of("ceiling", b)), [1000]);
    assert_eq!(sizes(&h.ed.model, h.type_of("slab", a)), [2500]);
}

/// The whole panel, not the section alone: one and several selected.
#[test]
fn the_properties_panel_shows_the_layers_for_one_and_for_several() {
    let mut h = Hand::new();
    let walls = h.walls.clone();
    let mut app = crate::shell::EditorApp::new(h.ed, None, "t".into());
    app.sh.cat = ddc_ui::Catalog::new(ddc_ui::Lang::En);
    for sel in [&walls[..1], &walls[..2]] {
        app.ed.selection = sel.iter().map(|w| Sel::Wall(*w)).collect();
        let mut p = Probe::default();
        for _ in 0..4 {
            p = pass_on(&h.ctx, &mut h.th, egui::Id::new("layer_type_app"), (1600.0, 4000.0), vec![], &mut |c: &egui::Context| app.ui(c, None));
        }
        for want in ["All 3 of this type", T1] {
            assert!(p.text.iter().any(|t| t == want), "{} selected, {want}: {:?}", sel.len(), p.text);
        }
    }
}
