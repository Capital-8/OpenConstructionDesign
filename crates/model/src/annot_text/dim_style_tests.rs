// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use super::*;
use crate::annot_text::{AnnoShape, AnnoView, TextNote};
use crate::views::tests::room_6x4;
use crate::{AnnoCtx, AnnoStroke, DimGeom, DimRef, PlanViewSpec, ViewPrim};

fn style(name: &str) -> DimStyle {
    DimStyle { name: name.into(), height_mm: 3.5, ends: DimEnds::Arrow, color: Some([200, 0, 10]), ..Default::default() }
}

fn worn(m: &Model, lv: i64) -> Vec<Option<i64>> {
    m.dims(lv).unwrap().iter().map(|d| d.style.as_ref().map(|s| s.id)).collect()
}

fn ids(m: &Model, lv: i64) -> Vec<i64> {
    m.dims(lv).unwrap().iter().map(|d| d.id).collect()
}

fn chain(m: &mut Model, lv: i64) -> i64 {
    let shape = AnnoShape::Dims { pts: vec![(0.0, 0.0), (1.234, 0.0), (6.0, 0.0)], at: (0.0, -1.0) };
    m.add_anno(AnnoView::Plan(lv), &shape, None, None).unwrap()
}

#[test]
fn one_style_goes_to_many_dimensions_and_its_change_reaches_all_in_one_step() {
    let (mut m, lv) = room_6x4(&[("Brick", 0.2)]);
    let all = m.auto_dimension(lv).unwrap();
    let ch = chain(&mut m, lv);
    let s = m.add_dim_style(&style("Walls"), &all[..3], &[ch]).unwrap();
    assert_eq!(worn(&m, lv).iter().filter(|w| **w == Some(s)).count(), 3);
    assert_eq!(m.dim_style_users(s).unwrap(), 4);
    assert_eq!(m.anno(ch).unwrap().dim.unwrap().name, "Walls");
    m.undo().unwrap();
    assert!(m.dim_styles().unwrap().is_empty() && worn(&m, lv).iter().all(Option::is_none));
    m.redo().unwrap();

    assert_eq!(m.set_dim_style(Some(s), &all, &[ch]).unwrap(), all.len() - 3, "only what changes counts");
    let mut x = m.dim_styles().unwrap().remove(0);
    x.height_mm = 5.0;
    m.update_dim_style(&x).unwrap();
    let high = |m: &Model| m.dims(lv).unwrap().iter().filter(|d| d.style.as_ref().is_some_and(|s| s.height_mm == 5.0)).count();
    assert_eq!(high(&m), all.len());
    let v = m.plan_view(&PlanViewSpec { level: lv, cut_height: 1.2, grids: vec![] }).unwrap();
    assert!(v.prims.iter().any(|p| matches!(p, ViewPrim::Annot { style: Some(s), .. } if s.height_mm == 5.0)));
    m.undo().unwrap();
    assert_eq!(high(&m), 0);
    m.redo().unwrap();

    m.delete_dim_style(s).unwrap();
    assert!(worn(&m, lv).iter().all(Option::is_none) && m.anno(ch).unwrap().dim.is_none());
    m.undo().unwrap();
    assert_eq!(high(&m), all.len());
    assert!(m.anno(ch).unwrap().dim.is_some());
}

#[test]
fn a_style_is_saved_and_a_file_without_styles_opens() {
    let (mut m, lv) = room_6x4(&[("Brick", 0.2)]);
    let all = m.auto_dimension(lv).unwrap();
    let ch = chain(&mut m, lv);
    let s = m.add_dim_style(&style("Walls"), &all, &[ch]).unwrap();
    let again = Model::from_bytes(&m.to_bytes().unwrap()).unwrap();
    assert_eq!(again.dim_styles().unwrap(), m.dim_styles().unwrap());
    assert_eq!(worn(&again, lv), vec![Some(s); all.len()]);
    assert_eq!(again.anno(ch).unwrap().dim.unwrap().color, Some([200, 0, 10]));

    m.sql()
        .execute_batch("DROP TABLE anno_dim_style; ALTER TABLE anno DROP COLUMN dim_style; ALTER TABLE dim DROP COLUMN annot_style;")
        .unwrap();
    let mut old = Model::from_bytes(&m.to_bytes().unwrap()).unwrap();
    assert_eq!(worn(&old, lv), vec![None; all.len()]);
    assert!(old.dim_styles().unwrap().is_empty());
    old.add_dim_style(&style("New"), &all, &[ch]).unwrap();
}

#[test]
fn a_dimension_made_again_or_split_keeps_its_style() {
    let (mut m, lv) = room_6x4(&[("Brick", 0.2)]);
    let all = m.auto_dimension(lv).unwrap();
    let s = m.add_dim_style(&style("Walls"), &all, &[]).unwrap();
    let again = m.auto_dimension(lv).unwrap();
    assert_eq!(worn(&m, lv), vec![Some(s); again.len()]);
    // one dimension without the style stays so, the rest keep it
    m.set_dim_style(None, &again[..1], &[]).unwrap();
    m.auto_dimension(lv).unwrap();
    assert_eq!(worn(&m, lv).iter().filter(|w| w.is_none()).count(), 1);

    let d = m.dims(lv).unwrap().into_iter().find(|d| d.style.is_some()).unwrap();
    let DimGeom::Linear(l) = &d.geom else { panic!("linear expected") };
    let mid = (l.a + l.b) * 0.5;
    let new = m.split_dim(d.id, DimRef::Point((mid.x, mid.y))).unwrap();
    assert_eq!(m.dim_styles_of(&[d.id, new], &[]).unwrap(), [Some(s)].into());
}

#[test]
fn a_length_is_written_in_the_unit_and_step_of_its_style() {
    let s = |units, round_mm| DimStyle { units, round_mm, ..Default::default() };
    let m = 4.2368;
    assert_eq!(s(DimUnits::Project, 1.0).length(m, false, "."), "4237");
    assert_eq!(s(DimUnits::Mm, 0.1).length(m, false, ","), "4236,8");
    assert_eq!(s(DimUnits::Mm, 5.0).length(m, false, "."), "4235");
    assert_eq!(s(DimUnits::Cm, 1.0).length(m, false, ","), "423,7");
    assert_eq!(s(DimUnits::Cm, 10.0).length(m, false, ","), "424");
    assert_eq!(s(DimUnits::M, 1.0).length(m, false, ","), "4,237");
    assert_eq!(s(DimUnits::M, 5.0).length(m, false, "."), "4.235");
    assert_eq!(s(DimUnits::M, 10.0).length(m, false, "."), "4.24");
    assert_eq!(s(DimUnits::M, 50.0).length(m, false, "."), "4.25");
    assert_eq!(s(DimUnits::Mm, 1.0).length(m, true, "."), "4237", "a unit of its own wins over the project");
    let feet = crate::annot_text::feet_inches(m);
    assert_eq!(s(DimUnits::Project, 1.0).length(m, true, "."), feet);
    assert_eq!(s(DimUnits::Feet, 1.0).length(m, false, "."), feet);
    assert_eq!(s(DimUnits::Mm, 1.0).length(-0.0001, false, "."), "0");
}

#[test]
fn a_chain_of_a_view_is_drawn_as_its_style_says() {
    let (mut m, lv) = room_6x4(&[("Brick", 0.2)]);
    let ch = chain(&mut m, lv);
    let strokes = |m: &Model| {
        let measure = |s: &str, h: f64| s.len() as f64 * h * 0.5;
        let c = AnnoCtx { scale: 100.0, sep: ",", north: "N", east: "E", measure: &measure, feet: false };
        m.anno(ch).unwrap().strokes(&c)
    };
    let count = |v: &[AnnoStroke]| {
        let of = |f: fn(&AnnoStroke) -> bool| v.iter().filter(|s| f(s)).count();
        (of(|s| matches!(s, AnnoStroke::Line { .. })), of(|s| matches!(s, AnnoStroke::Fill { .. })))
    };
    assert_eq!(count(&strokes(&m)), (7, 0), "three extension lines, three ticks and the line");
    let x = DimStyle { witness: false, units: DimUnits::M, ..style("Site") };
    m.add_dim_style(&x, &[], &[ch]).unwrap();
    let v = strokes(&m);
    assert_eq!(count(&v), (1, 4), "the line and an arrow at each end of both spans");
    let texts: Vec<(String, f64)> = v.iter().filter_map(|s| if let AnnoStroke::Text { s, h_mm, .. } = s { Some((s.clone(), *h_mm)) } else { None }).collect();
    assert_eq!(texts, [("1,234".to_string(), 3.5), ("4,766".to_string(), 3.5)]);
}

#[test]
fn a_copied_chain_wears_the_style_of_its_original() {
    let (mut m, lv) = room_6x4(&[("Brick", 0.2)]);
    let ch = chain(&mut m, lv);
    let s = m.add_dim_style(&style("Site"), &[], &[ch]).unwrap();
    let made = m.copy_annos(&[ch], &[crate::AnnoXf::Move((0.0, -2.0))]).unwrap();
    assert_eq!(m.dim_styles_of(&[], &made).unwrap(), [Some(s)].into());
}

#[test]
fn bad_styles_and_strange_ids_are_refused() {
    let (mut m, lv) = room_6x4(&[("Brick", 0.2)]);
    let all = m.auto_dimension(lv).unwrap();
    for bad in [
        DimStyle { name: " ".into(), ..style("x") },
        DimStyle { height_mm: 0.0, ..style("x") },
        DimStyle { round_mm: 0.0, ..style("x") },
        DimStyle { gap_mm: f64::NAN, ..style("x") },
    ] {
        assert!(m.add_dim_style(&bad, &all, &[]).is_err(), "{bad:?}");
    }
    assert!(m.set_dim_style(Some(99), &all, &[]).is_err());
    assert!(m.add_dim_style(&style("x"), &[987_654], &[]).is_err());
    assert!(m.dim_styles().unwrap().is_empty(), "a refused step leaves nothing");
    let a = m.add_dim_style(&style("x"), &[], &[]).unwrap();
    m.add_dim_style(&style("x"), &[], &[]).unwrap();
    let names: Vec<String> = m.dim_styles().unwrap().into_iter().map(|s| s.name).collect();
    assert!(names[0] == "x" && names[1] != "x", "{names:?}");
    assert!(m.update_dim_style(&DimStyle { id: a, ..style(&names[1]) }).is_err(), "the name is taken");
    assert_eq!(ids(&m, lv).len(), all.len());
}

#[test]
fn the_text_size_of_many_notes_changes_at_once() {
    let (mut m, lv) = room_6x4(&[("Brick", 0.2)]);
    let mut note = |x: f64| m.add_anno(AnnoView::Plan(lv), &AnnoShape::Text(TextNote::new((x, 1.0), "note")), None, None).unwrap();
    let notes = [note(1.0), note(2.0)];
    let ch = chain(&mut m, lv);
    assert_eq!(m.annos_with_text(&[notes[0], ch, notes[1]]).unwrap(), (notes.to_vec(), vec![ch]));
    let s = m.add_text_style_to(&TextStyle { name: "Big".into(), height_mm: 6.0, ..Default::default() }, &notes).unwrap();
    let h = |m: &Model| notes.map(|n| m.anno(n).unwrap().text.height_mm);
    assert_eq!(h(&m), [6.0, 6.0]);
    let mut x = m.text_styles().unwrap().into_iter().find(|t| t.id == s).unwrap();
    x.height_mm = 4.0;
    m.update_text_style(&x).unwrap();
    assert_eq!((h(&m), m.text_style_users(s).unwrap()), ([4.0, 4.0], 2));
    m.undo().unwrap();
    assert_eq!(h(&m), [6.0, 6.0]);
    m.set_text_style(None, &notes).unwrap();
    m.undo().unwrap();
    assert_eq!(m.text_styles_of(&notes).unwrap(), [Some(s)].into());
    assert!(m.set_text_style(Some(s), &[ch]).is_err(), "a chain takes a dimension style");
}
