// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use super::*;

pub(crate) const SHELF: &str = "family Slim Shelf\ncategory furniture\nhost floor\nparam Width length type 1200mm\nparam Turn angle type 0deg\nparam Half length type = Width / 2\ntype \"Wide\" Width=1200mm\ntype \"Small\" Width=600mm\nextrude Board rect(0, 0, Width, 300mm) z(0, 40mm)\nsymbol rect(0, 0, Width, 300mm)\n";

#[test]
fn the_words_of_the_place_go_before_the_persons_own() {
    let seed = Seed {
        category: Some(Category::Door),
        hosting: Some(Hosting::Wall),
        like: Some(Like { family: "Leaf".into(), ty: "900".into(), sizes: "900 mm x 2100 mm".into(), def: None }),
    };
    let b = brief("  with a glass strip ", &seed);
    assert_eq!(b, "Category door. Host wall. Like the family Leaf, type 900, sizes 900 mm x 2100 mm. with a glass strip");
    assert_eq!(brief("a bench", &Seed::default()), "a bench");
    let soft = Seed { category: Some(Category::Door), ..Seed::default() };
    assert!(brief("a bench", &soft).contains("unless"), "a list on screen does not rule over the words");
}

#[test]
fn a_like_family_goes_along_unless_it_is_too_long() {
    let m = Model::open(":memory:").unwrap();
    let like = |def: String| Seed { like: Some(Like { family: "Slim Shelf".into(), def: Some(def), ..Like::default() }), ..Seed::default() };
    assert_eq!(Order::new(&m, "x", &like(SHELF.into())).ask.like.as_deref(), Some(SHELF));
    assert_eq!(Order::new(&m, "x", &like(SHELF.repeat(40))).ask.like, None);
}

#[test]
fn a_value_is_set_for_the_type_on_screen_and_a_wrong_one_changes_nothing() {
    let mut m = Made::of(SHELF, Some("Small")).unwrap();
    assert_eq!(m.ty.as_deref(), Some("Small"));
    assert_eq!(m.shown(0), "600mm");
    m.set(0, "750").unwrap();
    assert_eq!(m.shown(0), "750mm", "a bare number is in millimetres");
    m.set(0, "0.8m").unwrap();
    assert_eq!(m.shown(0), "800mm");
    let wide = Made::of(m.text(), Some("Wide")).unwrap();
    assert_eq!(wide.shown(0), "1200mm", "the other type keeps its size");
    let before = m.text().to_string();
    assert!(m.set(0, "wide").is_err());
    assert!(m.set(0, "").is_err());
    assert_eq!(m.text(), before);
    assert!(!m.plan.is_empty());
}

#[test]
fn a_typed_number_is_read_as_the_language_writes_it_or_refused() {
    use crate::units::{set_ui_decimal_mark, DecimalMark};
    let mut m = Made::of(SHELF, Some("Small")).unwrap();
    set_ui_decimal_mark(DecimalMark::Point);
    m.set(0, "1,200").unwrap();
    assert_eq!(m.shown(0), "1200mm", "a thousands comma, not 1.2 mm");
    let before = m.text().to_string();
    for bad in ["10,5", "10' 6\""] {
        assert!(m.set(0, bad).is_err(), "{bad}");
        assert_eq!(m.text(), before, "{bad}");
    }
    set_ui_decimal_mark(DecimalMark::Comma);
    m.set(0, "750,5").unwrap();
    assert_eq!(m.shown(0), "750.5mm");
}

#[test]
fn a_name_and_a_category_are_written_into_the_text() {
    let t = named(SHELF, "Corner Shelf 2", Some(Category::Casework)).unwrap();
    let f = Family::parse(&t).unwrap();
    assert_eq!((f.name.as_str(), f.category), ("Corner Shelf 2", Category::Casework));
    assert_eq!(f.types.len(), 2);
    assert_eq!(clean_name("  a\n\"b\" "), Some("ab".into()));
    assert_eq!(clean_name(" \t"), None);
}
