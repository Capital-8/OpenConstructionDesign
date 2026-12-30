// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The schedule in languages read from the right, used with the mouse and the keys.

use super::*;
use crate::layout_contract::{driven_ctx, pass_on, Probe};
use ddc_ui::i18n::Lang;
use egui::{Event, Key, Modifiers, PointerButton, Pos2};

const SCREEN: (f32, f32) = (900.0, 500.0);
const TURNED: [Lang; 4] = [Lang::Ar, Lang::He, Lang::Fa, Lang::Ur];

struct Desk {
    ctx: egui::Context,
    th: Theme,
    v: View,
    /// Table indices and English titles of the two visible columns, in the order of the file.
    cols: Vec<usize>,
    names: Vec<String>,
}

impl Desk {
    fn new(lang: Lang) -> (Editor, Self) {
        let (e, mut v, _, _) = crate::with_test_locale(Lang::En, super::tests::sheet);
        v.lang = lang;
        v.show_filters = false;
        let cols = v.visible_cols();
        let tb = v.table.as_ref().unwrap();
        let names = cols.iter().map(|&j| tb.cols[j].title.to_string()).collect();
        let (ctx, th) = driven_ctx();
        let mut d = Self { ctx, th, v, cols, names };
        d.pass(vec![]);
        d.pass(vec![]);
        (e, d)
    }

    fn pass(&mut self, events: Vec<Event>) -> Probe {
        let v = &mut self.v;
        pass_on(&self.ctx, &mut self.th, egui::Id::new("none"), SCREEN, events, &mut |c| {
            let th = ddc_ui::theme::of(c);
            egui::CentralPanel::default().show(c, |ui| v.show(ui, &th, &[], Units::Metric));
        })
    }

    /// Where the header of the column `k` stands.
    fn head(&mut self, k: usize) -> Rect {
        let p = self.pass(vec![]);
        let name = &self.names[k];
        let r = p.spans.iter().find(|s| s.0.contains(name)).map(|s| s.1);
        r.unwrap_or_else(|| panic!("no {name} in {:?}", p.text))
    }

    fn button(&mut self, at: Pos2, pressed: bool) {
        let e = Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.pass(vec![Event::PointerMoved(at), e]);
    }

    fn click(&mut self, at: Pos2) {
        self.pass(vec![Event::PointerMoved(at)]);
        self.button(at, true);
        self.button(at, false);
        self.pass(vec![]);
    }

    /// Clicks the cell of the first row under the header of the column `k`.
    fn click_cell(&mut self, k: usize) {
        let h = self.head(k);
        let body = egui::TextStyle::Body.resolve(&self.ctx.style());
        let rh = (self.ctx.fonts(|f| f.row_height(&body)) + 8.0).round();
        self.click(h.center() + Vec2::new(0.0, rh));
    }

    fn key(&mut self, key: Key) -> Option<usize> {
        let ev = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        self.pass(vec![ev(true)]);
        self.pass(vec![ev(false)]);
        let j = self.v.active?.1;
        self.cols.iter().position(|&c| c == j)
    }
}

/// The first column stands at the right, its edge drags to the left, and what is copied and
/// pasted keeps the order of the file.
#[test]
fn columns_stand_from_the_right_and_the_file_keeps_its_order() {
    for lang in [Lang::En, Lang::Ar, Lang::He, Lang::Fa, Lang::Ur] {
        crate::with_test_locale(lang, || {
            let (mut e, mut d) = Desk::new(lang);
            let turned = TURNED.contains(&lang);
            assert_eq!(d.cols.len(), 2);
            let (a, b) = (d.head(0), d.head(1));
            assert_eq!(a.center().x > b.center().x, turned, "{lang:?}: {a:?} {b:?}");
            assert_eq!(a.right() > SCREEN.0 - 40.0, turned, "{lang:?}: at the edge of the pane, {a:?}");
            let file = d.v.tsv(Units::Metric);
            let heads: Vec<&str> = file.lines().next().unwrap().split('\t').collect();
            assert_eq!(heads.len(), 2, "{lang:?}: {heads:?}");
            assert!(heads.iter().zip(&d.names).all(|(h, n)| h.starts_with(n.as_str())), "{lang:?}: copied {heads:?}");

            if turned {
                let w = d.v.col_widths()[d.cols[0]];
                let at = Pos2::new(a.right() + cols::PAD - w, a.center().y);
                d.pass(vec![Event::PointerMoved(at)]);
                d.button(at, true);
                for dx in [10.0, 25.0, 40.0] {
                    d.pass(vec![Event::PointerMoved(at - Vec2::new(dx, 0.0))]);
                }
                d.button(at - Vec2::new(40.0, 0.0), false);
                let now = d.v.col_widths()[d.cols[0]];
                assert!((now - w - 40.0).abs() < 1.5, "{lang:?}: {w} became {now}");
                assert!((d.head(0).right() - a.right()).abs() < 1.5, "{lang:?}: the first column stays at the right");
            }

            d.click_cell(0);
            assert_eq!(d.v.active, Some((d.v.ord[0] as usize, d.cols[0])), "{lang:?}: the cell under the pointer");
            let price = d.names.iter().position(|n| n == "Price").unwrap();
            let line = if price == 0 { "9\t5" } else { "5\t9" };
            d.v.paste(&mut e, line);
            d.v.sync(&e);
            let tb = d.v.table.as_ref().unwrap();
            assert_eq!(tb.rows[d.v.ord[0] as usize].vals[d.cols[price]], Val::N(9.0), "{lang:?}: pasted");
        });
    }
}

/// An arrow goes to the cell it points at; Tab, Home and End follow the reading order.
#[test]
fn arrows_go_to_the_cell_they_point_at() {
    for lang in [Lang::En, Lang::Ar, Lang::He, Lang::Fa, Lang::Ur] {
        crate::with_test_locale(lang, || {
            let (_e, mut d) = Desk::new(lang);
            let (on, back) = match TURNED.contains(&lang) {
                true => (Key::ArrowLeft, Key::ArrowRight),
                false => (Key::ArrowRight, Key::ArrowLeft),
            };
            d.click_cell(0);
            crate::clip_tools::focus_table();
            for (key, want) in [(back, 0), (on, 1), (on, 1), (back, 0), (Key::Tab, 1), (Key::Home, 0), (Key::End, 1)] {
                assert_eq!(d.key(key), Some(want), "{lang:?}: {key:?}");
            }
        });
    }
}

/// The menu of a button hangs from the button's right edge, its lines too.
#[test]
fn a_menu_opens_from_the_right_edge_of_its_button() {
    for lang in [Lang::En, Lang::Ar] {
        crate::with_test_locale(lang, || {
            let (_e, mut d) = Desk::new(lang);
            let title = crate::tr("sch.ui.columns", &[]);
            let shaped = ddc_ui::rtl::display(&title).into_owned();
            let p = d.pass(vec![]);
            let b = p.controls.iter().find(|c| c.label == title || c.label == shaped).expect("the button").rect;
            d.click(b.center());
            d.pass(vec![]);
            let p = d.pass(vec![]);
            let row = p.controls.iter().find(|c| c.label.contains("Price")).expect("a line of the menu").rect;
            let (near, far) = match lang.is_rtl() {
                true => (b.right() - row.right(), b.left() - row.left()),
                false => (row.left() - b.left(), row.right() - b.right()),
            };
            assert!((0.0..=20.0).contains(&near), "{lang:?}: button {b:?}, line {row:?}");
            assert_ne!(near, far, "{lang:?}");
        });
    }
}

/// A number in a column the pane's edge cuts, at either side, never shows some of its digits alone.
#[test]
fn a_number_at_the_edge_is_shortened_not_cut() {
    let (ctx, mut th) = driven_ctx();
    let mut cut = vec![];
    pass_on(&ctx, &mut th, egui::Id::new("none"), SCREEN, vec![], &mut |c| {
        cut.clear();
        egui::CentralPanel::default().show(c, |ui| {
            let y = egui::Rangef::new(100.0, 124.0);
            let font = egui::TextStyle::Body.resolve(ui.style());
            for turned in [false, true] {
                let lay = cols::Lay { xs: &[0.0, 120.0], span: egui::Rangef::new(200.0, 320.0), turned };
                for pane in [150.0..=800.0, 290.0..=800.0, 150.0..=230.0] {
                    ui.set_clip_rect(Rect::from_x_y_ranges(pane, 0.0..=400.0));
                    let c = lay.paint_cell(ui, lay.cell(0, y), 0.0, "10,129.75", font.clone(), egui::Color32::WHITE, true);
                    cut.push(c);
                }
            }
        });
    });
    assert_eq!(cut, [false, true, true, false, true, true], "whole in the pane, shortened at both edges");
}

/// The pane's edge covers a header without shortening it; a narrow column shortens it, and both
/// ask for the tooltip.
#[test]
fn a_header_at_the_edge_is_covered_not_shortened() {
    let (ctx, mut th) = driven_ctx();
    for turned in [false, true] {
        for (width, pane, tip, short) in [
            (160.0, 150.0..=800.0, false, false),
            (160.0, 330.0..=800.0, true, false),
            (160.0, 150.0..=230.0, true, false),
            (48.0, 150.0..=800.0, true, true),
        ] {
            let mut cut = false;
            let p = pass_on(&ctx, &mut th, egui::Id::new("none"), SCREEN, vec![], &mut |c| {
                egui::CentralPanel::default().show(c, |ui| {
                    let font = egui::TextStyle::Body.resolve(ui.style());
                    let xs = [0.0, width];
                    let lay = cols::Lay { xs: &xs, span: egui::Rangef::new(200.0, 200.0 + width), turned };
                    ui.set_clip_rect(Rect::from_x_y_ranges(pane.clone(), 0.0..=400.0));
                    let r = lay.cell(0, egui::Rangef::new(100.0, 124.0));
                    cut = lay.paint_head(ui, r, "Phase created", font, egui::Color32::WHITE, false);
                });
            });
            assert_eq!((cut, !p.elided.is_empty()), (tip, short), "{turned} {width} {pane:?}: {:?}", p.elided);
        }
    }
}

/// A column nobody has set a width for opens as wide as its header, of text too.
#[test]
fn a_column_opens_no_narrower_than_its_header() {
    for lang in [Lang::En, Lang::Ar] {
        crate::with_test_locale(lang, || {
            let (_e, mut d) = Desk::new(lang);
            let title = "W".repeat(24);
            for &j in &d.cols {
                d.v.table.as_mut().unwrap().cols[j].title = title.clone();
            }
            d.v.widened = false;
            d.pass(vec![]);
            let p = d.pass(vec![]);
            assert!(p.text.iter().any(|s| s.contains(&title)), "{lang:?}: {:?}", p.text);
            assert!(!p.elided.iter().any(|s| s.contains("WW")), "{lang:?}: {:?}", p.elided);
        });
    }
}

/// A schedule opens wide enough for its numbers; in a column made narrow the number of a row, of a
/// group and of the total is shortened and its tooltip has the whole of it.
#[test]
fn numbers_open_whole_and_a_shortened_one_has_its_tooltip() {
    for lang in [Lang::En, Lang::Ar] {
        crate::with_test_locale(lang, || {
            let (mut e, mut d) = Desk::new(lang);
            let price = d.names.iter().position(|n| n == "Price").unwrap();
            let j = d.cols[price];
            d.click_cell(price);
            d.v.paste(&mut e, "10129756789");
            let (own, other) = (d.v.lang, d.cols[1 - price]);
            d.v.sync(&e);
            // a kind that has totals: a plain number parameter is not summed
            let tb = d.v.table.as_mut().unwrap();
            tb.cols[j].kind = Kind::Area;
            let (kind, by) = (Kind::Area, tb.cols[other].key.clone());
            let full = fmt(&Val::N(10129756789.0), kind, Units::Metric);
            let t = &mut d.v.tabs[d.v.cat.index()];
            (t.group, t.subtotals) = (vec![by], true);
            d.v.dirty = true;
            d.v.reorder(Units::Metric);
            d.pass(vec![]);
            let p = d.pass(vec![]);
            assert!(p.text.iter().any(|s| s.contains(&full)), "{own:?}: {full} in {:?}", p.text);
            assert!(!p.elided.iter().any(|s| s.contains(&full)), "{own:?}: {:?}", p.elided);

            d.v.set_col_width(j, cols::MIN_W);
            let seen = |p: &Probe| p.spans.iter().filter(|s| s.0.contains(&full)).map(|s| s.1).collect::<Vec<_>>();
            d.pass(vec![]);
            let p = d.pass(vec![]);
            let at = seen(&p);
            assert!(at.len() >= 3, "{own:?}: a row, its group and the total: {at:?}");
            assert_eq!(p.elided.iter().filter(|s| s.contains(&full)).count(), at.len(), "{own:?}: each is shortened");
            for r in &at {
                d.pass(vec![Event::PointerMoved(r.center())]);
                // a second of frames: longer than a tooltip waits
                let most = (0..60).map(|_| seen(&d.pass(vec![])).len()).max().unwrap_or(0);
                assert!(most > at.len(), "{own:?}: no tooltip with {full} at {r:?}");
                d.pass(vec![Event::PointerMoved(Pos2::new(5.0, 5.0))]);
                d.pass(vec![]);
            }
        });
    }
}
