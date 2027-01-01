// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use super::*;
use crate::{PipeMaterial, RunSpec, SystemKind};

#[test]
fn the_lists_agree_with_each_other_and_make_csv() {
    let mut m = Model::open(":memory:").unwrap();
    let l = m.add_level("L1", 0.0).unwrap();
    let s = m.add_mep_system("HW", SystemKind::Heating).unwrap();
    let r = RunSpec::pipe(s, l, PipeMaterial::Steel, 50, vec![(0.0, 0.0, 1.0), (14.0, 0.0, 1.0)]).unwrap();
    m.add_mep_run(&r).unwrap();
    let t = m.fab_tables(&Rules::default()).unwrap();
    let column = |t: &Table, name: &str| {
        let k = t.head.iter().position(|h| *h == name).unwrap();
        t.rows.iter().map(|r| r[k].clone()).collect::<Vec<_>>()
    };
    let sum = |v: Vec<String>| v.iter().map(|x| x.parse::<i64>().unwrap()).sum::<i64>();
    assert_eq!(sum(column(&t[0], "cut_mm")), 14_000);
    assert_eq!(column(&t[0], "number"), ["1", "2", "3"]);
    assert_eq!(column(&t[1], "pipe_mm"), ["14000"]);
    assert_eq!(column(&t[1], "shop_welds"), ["2"]);
    assert_eq!(sum(column(&t[2], "stock_mm")) - sum(column(&t[2], "remnant_mm")) - sum(column(&t[2], "waste_mm")), 14_000);
    let csv = t[0].csv();
    assert!(csv.starts_with("number,revision,spool,") && csv.lines().count() == 4, "{csv}");
    let quoted = Table { name: "x", head: vec!["a"], rows: vec![vec!["1,5 \"x\"".into()]] };
    assert_eq!(quoted.csv(), "a\r\n\"1,5 \"\"x\"\"\"\r\n");
}

#[test]
fn a_shop_weld_at_an_open_socket_joint_is_counted_once() {
    let mut m = Model::open(":memory:").unwrap();
    let l = m.add_level("L1", 0.0).unwrap();
    let s = m.add_mep_system("HW", SystemKind::Heating).unwrap();
    let pts = vec![(0.0, -1.0, 1.0), (0.0, 0.0, 1.0), (9.0, 0.0, 1.0), (9.0, 1.0, 1.0)];
    let mut r = RunSpec::pipe(s, l, PipeMaterial::Steel, 50, pts).unwrap();
    r.bend = Some(0.1);
    m.add_mep_run(&r).unwrap();
    let rules = Rules {
        vehicle: Some([7.0, 2.4, 2.4]),
        rules: vec![crate::fab::Rule { joint: crate::fab::Joint::Socket, ..Default::default() }],
        ..Rules::default()
    };
    let (list, plan) = m.fab_preview(&rules).unwrap();
    let t = tables(&list, &plan, &rules);
    let k = t[1].head.iter().position(|h| *h == "shop_welds").unwrap();
    let sum: u32 = t[1].rows.iter().map(|r| r[k].parse::<u32>().unwrap()).sum();
    let shop: u32 = list.welds.iter().filter(|w| !w.site).map(|w| w.count).sum();
    assert!(list.spools.len() == 2 && list.welds.iter().any(|w| w.site), "{:?}", list.spools);
    assert_eq!(sum, shop, "{:?}", t[1].rows);
}
