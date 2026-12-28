// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use super::*;
use ddc_model::{Din277, LayerSpec, Model, PlanViewSpec, RoomSpec, WallSpec};

fn box_with_room(name: &str) -> (Model, i64) {
    let mut m = Model::open(":memory:").unwrap();
    let lv = m.add_level("L1", 0.0).unwrap();
    let wt = m.add_wall_type("W", &[LayerSpec { material: "Brick".into(), thickness: 0.2 }]).unwrap();
    let c = [(0.0, 0.0), (6.0, 0.0), (6.0, 4.0), (0.0, 4.0)];
    let specs: Vec<WallSpec> = (0..4)
        .map(|k| WallSpec { a: c[k], b: c[(k + 1) % 4], level: lv, base_offset: 0.0, height: 3.0, wall_type: wt, offset0: Some(0.0) })
        .collect();
    m.add_walls(&specs).unwrap();
    m.add_room(&RoomSpec { level: lv, name: name.into(), number: "1".into(), point: (3.0, 2.0), height: 3.0 }).unwrap();
    (m, lv)
}

fn colour_fills(m: &Model, lv: i64) -> Vec<[u8; 3]> {
    let view = m.plan_view(&PlanViewSpec { level: lv, cut_height: 1.2, grids: vec![] }).unwrap();
    let d = compose(&SheetSpec {
        paper: "A3".into(),
        landscape: true,
        standard: "iso".into(),
        pens: None,
        fields: BTreeMap::new(),
        viewports: vec![Viewport { view: &view, scale: 50.0, rect: None, title: "Area plan".into() }],
        units: LengthUnits::Metric,
        area_unit: None,
        logo: None,
        words: None,
    })
    .unwrap();
    d.marks
        .iter()
        .filter_map(|(vp, mk)| match mk {
            Mark::Fill { rgb: Some(c), .. } if vp.is_some() => Some(*c),
            _ => None,
        })
        .collect()
}

#[test]
fn a_sheet_prints_an_area_plan_in_the_category_colours() {
    let (mut m, lv) = box_with_room("Corridor");
    assert!(colour_fills(&m, lv).is_empty(), "a plain plan prints no colour fill");
    m.set_area_plan(lv, true).unwrap();
    assert_eq!(colour_fills(&m, lv), [Din277::Vf.rgb()]);
}

#[test]
fn the_din277_schedule_totals_nrf_kgf_and_bgf_by_storey() {
    let (m, _) = box_with_room("Corridor");
    let text = |k: &str| if k == "dset.area.decimal" { ".".to_string() } else { k.to_string() };
    let t = super::dset_area::din277(&m, &text, super::LengthUnits::Metric).unwrap();
    assert_eq!(t.header.len(), 3, "{:?}", t.header);
    assert_eq!(t.header[1], "L1");
    let row = |k: &str| t.rows.iter().find(|r| r[0] == k).unwrap_or_else(|| panic!("{k}: {:?}", t.rows)).clone();
    // 6 x 4 outside, 0.2 walls: 5.6 x 3.6 inside, all of it a corridor
    assert_eq!(row("area_plan.cat.vf")[1..], ["20.16", "20.16"]);
    assert_eq!(row("area_plan.sum.nuf")[1..], ["0.00", "0.00"]);
    assert_eq!(row("area_plan.sum.nrf")[1..], ["20.16", "20.16"]);
    assert_eq!(row("area_plan.sum.kgf")[1..], ["3.84", "3.84"]);
    assert_eq!(row("area_plan.sum.bgf")[1..], ["24.00", "24.00"]);
    assert!(t.rows.iter().any(|r| r[0] == "area_plan.guessed"), "a guessed category is said so");
}

#[test]
fn an_own_scheme_prints_its_areas_and_sums_what_the_user_counts() {
    let (mut m, l1) = box_with_room("Corridor");
    let l2 = m.add_level("L2", 3.0).unwrap();
    let rect = |x0: f64, y0: f64, x1: f64, y1: f64| vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
    m.add_area_scheme("Lettable").unwrap();
    // 5 x 3 less a 1 x 1 shaft = 14, whole; 5 x 2 = 10 at a quarter; upstairs 4 x 2.5 = 10, whole
    m.add_scheme_area("Lettable", l1, "Shop", 100.0, vec![rect(0.2, 0.2, 5.2, 3.2), rect(1.0, 1.0, 2.0, 2.0)]).unwrap();
    m.add_scheme_area("Lettable", l1, "Balcony", 25.0, vec![rect(0.0, 5.0, 5.0, 7.0)]).unwrap();
    m.add_scheme_area("Lettable", l2, "Shop", 100.0, vec![rect(0.0, 0.0, 4.0, 2.5)]).unwrap();
    assert!(colour_fills(&m, l1).is_empty(), "a scheme prints only where the plan shows it");
    m.show_area_scheme(l1, "Lettable").unwrap();
    let rgb: Vec<[u8; 3]> = m.scheme_areas("Lettable", l1).unwrap().iter().map(|a| a.rgb).collect();
    assert_eq!(colour_fills(&m, l1), rgb);

    let text = |k: &str| if k == "dset.area.decimal" { ".".to_string() } else { k.to_string() };
    let table = |m: &Model, key: &str| scheme_table(m, key, &text, LengthUnits::Metric).unwrap().unwrap();
    let key = scheme_tables(&m)[0].0.clone();
    let t = table(&m, &key);
    let rows: Vec<String> = t.rows.iter().map(|r| r[1..].join("|")).collect();
    assert_eq!(
        rows,
        [
            "L1|Shop|14.00|100|14.00",
            "L1|Balcony|10.00|25|2.50",
            "L1|dset.total|24.00||16.50",
            "L2|Shop|10.00|100|10.00",
            "L2|dset.total|10.00||10.00",
            "|dset.total|34.00||26.50",
        ]
    );
    assert_eq!(t.swatches.len(), t.rows.len());
    assert!(t.rows.iter().all(|r| r.len() == t.header.len()));
    // a table on a sheet keeps its scheme under a new name; without the scheme it is empty
    m.rename_area_scheme("Lettable", "Rent").unwrap();
    assert_eq!((table(&m, &key).title, table(&m, &key).rows), ("Rent".to_string(), t.rows));
    m.delete_area_scheme("Rent").unwrap();
    assert!(table(&m, &key).rows.is_empty());
    assert!(scheme_table(&m, "doors", &text, LengthUnits::Metric).unwrap().is_none());
}
