// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The colour rules worked with the mouse and the keys, as a person does it, also in German.

use super::*;
use crate::editor::Editor;
use crate::layout_contract::{driven_ctx, pass_on, Control, Probe};
use crate::schedule::{paint, Cat, Table as Tb};
use crate::units::{set_ui_decimal_mark, DecimalMark};
use egui::accesskit::Role as Kin;
use serde_json::json;

struct Desk {
    ctx: egui::Context,
    th: Theme,
    tb: Tb,
    rules: Vec<Rule>,
    lang: Lang,
}

/// Four walls, 6 000 and 4 000 mm long twice, in four columns (a short list shows them all), with
/// `stored` as the rules read from the project.
fn desk(lang: Lang, stored: serde_json::Value) -> Desk {
    let mut e = Editor::new_in_memory().unwrap();
    crate::schedule::test_room(&mut e);
    let (ctx, th) = driven_ctx();
    let mut tb = crate::schedule::build_in(&e, Cat::Walls, lang);
    let keep: Vec<usize> = (0..tb.cols.len()).filter(|&j| ["id", "type", "len", "h"].contains(&tb.cols[j].key.as_str())).collect();
    tb.cols = keep.iter().map(|&j| tb.cols[j].clone()).collect();
    for r in &mut tb.rows {
        r.vals = keep.iter().map(|&j| r.vals[j].clone()).collect();
    }
    Desk { ctx, th, tb, rules: paint::from_json(&stored).unwrap(), lang }
}

impl Desk {
    fn pass(&mut self, ev: Vec<egui::Event>) -> Probe {
        let (tb, rules, lang) = (&self.tb, &mut self.rules, self.lang);
        let shown: Vec<usize> = ["id", "len"].iter().map(|k| tb.cols.iter().position(|c| c.key == *k).unwrap()).collect();
        let rows: Vec<u32> = (0..tb.rows.len() as u32).collect();
        pass_on(&self.ctx, &mut self.th, egui::Id::new("desk"), (1280.0, 1000.0), ev, &mut |c| {
            let th = ddc_ui::theme::of(c);
            egui::CentralPanel::default().show(c, |ui| {
                let src = Source {
                    cols: &tb.cols,
                    shown: &shown,
                    rows: &rows,
                    val: &|i, j| tb.rows.get(i as usize)?.vals.get(j),
                    stamp: 1,
                };
                editor(ui, &th, "desk", rules, &src, Units::Metric, lang);
            });
        })
    }

    fn click(&mut self, r: egui::Rect) {
        let b = |pressed| egui::Event::PointerButton {
            pos: r.center(),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.pass(vec![egui::Event::PointerMoved(r.center())]);
        self.pass(vec![b(true)]);
        self.pass(vec![b(false)]);
        self.pass(vec![]);
    }

    /// The controls of a kind as they are read: line by line, from the left.
    fn all(&mut self, role: Kin) -> Vec<Control> {
        self.pass(vec![]);
        let mut all: Vec<Control> = self.pass(vec![]).controls.into_iter().filter(|c| c.role == role).collect();
        all.sort_by_key(|c| ((c.rect.center().y / 4.0).round() as i32, c.rect.center().x as i32));
        all
    }

    fn button(&mut self, label: &str, n: usize) {
        let all = self.all(Kin::Button);
        let hit: Vec<_> = all.iter().filter(|c| c.label == label).collect();
        assert!(n < hit.len(), "no {n}. «{label}» in {all:?}");
        self.click(hit[n].rect);
    }

    /// Opens the `n`-th list (three to a rule: column, condition, colour) and picks `item`.
    fn pick(&mut self, n: usize, item: &str) {
        let r = self.all(Kin::ComboBox)[n].rect;
        self.click(r);
        self.button(item, 0);
    }

    fn write(&mut self, n: usize, text: &str) {
        let r = self.all(Kin::TextInput)[n].rect;
        self.click(r);
        for c in text.chars() {
            self.pass(vec![egui::Event::Text(c.to_string())]);
        }
        self.pass(vec![]);
    }

    fn tr(&self, k: &str) -> String {
        crate::tr_in(self.lang, k, &[])
    }

    fn title(&self, key: &str) -> String {
        header(self.tb.cols.iter().find(|c| c.key == key).unwrap(), Units::Metric)
    }

    fn says(&mut self, text: &str) -> bool {
        self.pass(vec![]);
        self.pass(vec![]).text.iter().any(|t| t.contains(text))
    }

    fn stored(&self) -> serde_json::Value {
        paint::to_json(&self.rules)
    }
}

/// Numbers typed as in `lang`; the mark of the thread comes back.
fn in_marks(lang: Lang, f: impl FnOnce()) {
    let prev = ui_decimal_mark();
    set_ui_decimal_mark(DecimalMark::for_lang(lang));
    f();
    set_ui_decimal_mark(prev);
}

#[test]
fn a_rule_is_picked_not_typed_in_english_and_german() {
    for (lang, number, count) in [(Lang::En, "4500.5", "Rows coloured: 2"), (Lang::De, "4500,5", "Eingefärbte Zeilen: 2")] {
        in_marks(lang, || {
            let mut d = desk(lang, json!([]));
            let (add, len) = (d.tr("sch.fmt.add"), d.title("len"));
            let (less, green) = (d.tr("view_gfx.op.lt"), d.tr("sch.fmt.green"));
            d.button(&add, 0);
            d.pick(0, &len);
            d.pick(1, &less);
            d.write(0, number);
            d.pick(2, &green);
            assert_eq!(d.stored(), json!([{ "col": "len", "when": format!("<{number}"), "color": "green" }]), "{lang:?}");
            assert!(d.says(count), "{lang:?}: {count}");
            assert!(d.says(&d.tr("norms.example")), "{lang:?}: the example");
        });
    }
}

#[test]
fn the_order_decides_and_a_deleted_rule_goes() {
    in_marks(Lang::De, || {
        let red = json!({ "col": "len", "when": ">1000", "color": "red" });
        let blue = json!({ "col": "len", "when": ">5000", "color": "blue" });
        let mut d = desk(Lang::De, json!([red, blue]));
        assert!(d.says("Eingefärbte Zeilen: 4") && d.says("Eingefärbte Zeilen: 0"), "the first rule takes all");
        d.button("Nach oben", 1);
        assert_eq!(d.stored(), json!([blue, red]));
        assert!(d.says("Eingefärbte Zeilen: 2") && !d.says("Eingefärbte Zeilen: 4"));
        d.button("Nach oben", 0);
        assert_eq!(d.stored(), json!([blue, red]), "the first stays first");
        d.button("Nach unten", 0);
        assert_eq!(d.stored(), json!([red, blue]));
        d.button("Regel löschen", 0);
        assert_eq!(d.stored(), json!([blue]));
    });
}

#[test]
fn what_this_build_does_not_know_stays_until_it_is_changed() {
    let stored = json!([
        { "col": "len", "when": ">5000", "color": "pink", "bold": true },
        { "col": "len", "color": "red" },
        "a later form",
        { "col": "gone", "when": "x", "color": "red" },
        { "col": "len", "when": "!>5000", "color": "Red" },
    ]);
    let mut d = desk(Lang::En, stored.clone());
    assert!(d.says("pink") && d.says("a later form") && d.says("gone") && d.says("other condition"));
    assert_eq!(d.stored(), stored, "looking changes nothing");
    let row = d.all(Kin::CheckBox)[0].rect;
    d.click(row);
    let mut want = stored.clone();
    want[0]["row"] = json!(true);
    assert_eq!(d.stored(), want, "only what was changed");
    d.pick(2, "Gray");
    want[0]["color"] = json!("gray");
    assert_eq!(d.stored(), want, "gray is a choice, not the stand-in");
    d.button("Delete rule", 2);
    want.as_array_mut().unwrap().remove(2);
    assert_eq!(d.stored(), want);
}

/// "leer" alone asks for blank cells; on the way to "leerstand" the field must not vanish.
#[test]
fn a_word_that_begins_like_another_condition_is_typed_to_its_end() {
    in_marks(Lang::En, || {
        let mut d = desk(Lang::En, json!([{ "col": "type", "when": "", "color": "red" }]));
        d.write(0, "empty ward");
        assert_eq!(d.rules[0].when, "empty ward");
        assert_eq!(d.all(Kin::TextInput).len(), 1);
    });
}

#[test]
fn a_value_that_is_no_number_is_said() {
    in_marks(Lang::En, || {
        let mut d = desk(Lang::En, json!([{ "col": "len", "when": ">", "color": "red" }]));
        assert!(!d.says("Not a number"), "nothing typed yet");
        d.write(0, "abc");
        assert_eq!(d.rules[0].when, ">abc");
        assert!(d.says("Not a number") && d.says("Rows coloured: 0"));
    });
}

#[test]
fn a_comparison_moved_to_words_searches_for_its_text() {
    let mut d = desk(Lang::En, json!([{ "col": "len", "when": ">5", "color": "red" }]));
    let to = d.title("type");
    d.pick(0, &to);
    assert_eq!((d.rules[0].key.as_str(), d.rules[0].when.as_str()), ("type", "5"));
}

#[test]
fn conditions_come_apart_and_together_the_same() {
    let c = |op, a: &str, b: &str| Cond { op, a: a.into(), b: b.into() };
    for (when, want) in [
        ("x", c(Op::Has, "x", "")),
        ("!x", c(Op::HasNot, "x", "")),
        ("=5", c(Op::Eq, "5", "")),
        ("<>5", c(Op::Ne, "5", "")),
        ("<5", c(Op::Lt, "5", "")),
        ("<=5 m", c(Op::Le, "5 m", "")),
        (">5", c(Op::Gt, "5", "")),
        (">=5", c(Op::Ge, "5", "")),
        ("1..5", c(Op::Between, "1", "5")),
        ("empty", c(Op::Empty, "", "")),
        ("!empty", c(Op::Filled, "", "")),
        ("!>5", c(Op::Other, "!>5", "")),
        ("", c(Op::Has, "", "")),
        ("!", c(Op::HasNot, "", "")),
        ("..", c(Op::Between, "", "")),
    ] {
        assert_eq!(split(when, true), want, "{when}");
        assert_eq!(join(&want), when);
    }
    // a text column finds these as plain text, and that is what the row says
    assert_eq!(split(">5", false), c(Op::Has, ">5", ""));
    assert_eq!(split("1..5", false), c(Op::Has, "1..5", ""));
    assert_eq!(split("<>5", false), c(Op::Other, "<>5", ""));
    assert_eq!(split(" > 5 ", true), c(Op::Gt, "5", ""));
}

/// A table of more rows than one frame counts is counted to its end.
#[test]
fn a_big_table_is_counted_over_several_frames() {
    let mut d = desk(Lang::En, json!([{ "col": "len", "when": ">5000", "color": "red" }]));
    let four = d.tb.rows.clone();
    while d.tb.rows.len() < 2 * SLICE + 4 {
        d.tb.rows.extend(four.iter().cloned());
    }
    let half = d.tb.rows.len() / 2;
    d.pass(vec![]);
    d.pass(vec![]);
    let say = format!("Rows coloured: {}", fmt_num(half as f64, 0));
    assert!(d.says(&say), "{say}");
}
