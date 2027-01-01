// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Board sums, checked by hand: power factor 1, so 2300 W on 230 V is 10 A.

use super::super::autoroute_tests::{office, place};
use super::*;

fn socket(m: &mut Model, board: i64, comp: i64, watts: f64) -> i64 {
    let device = CircuitDevice { comp, connector: "Power".into(), load: Some(watts) };
    let mut s = CircuitSpec::new(board, CircuitKind::Power, vec![device]);
    s.cos_phi = 1.0;
    m.add_circuit(&s).unwrap()
}

/// Main board with one 2300 W circuit, a second board with 2300 W and 1150 W.
fn two_boards() -> (Model, i64, i64) {
    let (mut m, l, main, sockets) = office();
    let sub = place(&mut m, "Distribution Board", "400x600", l, (16.0, 0.1, 1.2), 0.0);
    socket(&mut m, sub, sockets[0], 2300.0);
    socket(&mut m, sub, sockets[1], 1150.0);
    socket(&mut m, main, sockets[2], 2300.0);
    (m, main, sub)
}

fn row(m: &Model, board: i64) -> BoardRow {
    m.boards().unwrap().rows.into_iter().find(|r| r.id == board).unwrap()
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6)
}

#[test]
fn a_fed_board_adds_its_load_above_and_is_counted_once() {
    let (mut m, main, sub) = two_boards();
    assert_eq!((row(&m, sub).load, m.boards().unwrap().total), (3450.0, 5750.0));
    assert!(near(row(&m, sub).phases, [10.0, 5.0, 0.0]), "{:?}", row(&m, sub).phases);
    m.feed_board(sub, Some(main)).unwrap();
    let (top, below) = (row(&m, main), row(&m, sub));
    assert_eq!((top.load, below.load, m.boards().unwrap().total), (5750.0, 3450.0, 5750.0));
    assert_eq!((top.circuits, top.taken, below.taken), (2, 4, 2));
    assert_eq!(below.fed_by, Some((main, 2)));
    // the feeder is three-phase; the socket circuit of the main board goes onto one phase
    let c = m.circuits(Some(main)).unwrap()[1].spec.clone();
    assert_eq!((c.poles, c.voltage), (3, 400.0));
    // the feeder carries the fed board's phases as they are: 10, 5, 0; the socket takes L3
    assert!(near(top.phases, [10.0, 5.0, 10.0]), "{:?}", top.phases);
    let feeder = m.panel_schedule(main).unwrap().rows[1].current;
    assert!((feeder - 10.0).abs() < 1e-6, "{feeder}");
    // what is added below shows above
    let (second, mut s) = m.circuits(Some(sub)).unwrap().into_iter().map(|c| (c.id, c.spec)).nth(1).unwrap();
    s.devices[0].load = Some(2150.0);
    m.update_circuit(second, &s).unwrap();
    let top = row(&m, main);
    assert_eq!(top.load, 6750.0);
    assert!(near(top.phases, [10.0, 2150.0 / 230.0, 10.0]), "{:?}", top.phases);
    m.assert_integrity();
}

#[test]
fn a_board_cannot_feed_what_feeds_it_and_a_feed_is_one_undo_step() {
    let (mut m, main, sub) = two_boards();
    m.feed_board(sub, Some(main)).unwrap();
    for (child, parent) in [(main, sub), (main, main)] {
        let e = m.feed_board(child, Some(parent)).unwrap_err().to_string();
        assert!(e.contains("mep.err.board_loop"), "{e}");
    }
    m.feed_board(sub, None).unwrap();
    assert_eq!((row(&m, main).circuits, row(&m, sub).fed_by, row(&m, main).load), (1, None, 2300.0));
    m.undo().unwrap();
    assert_eq!(row(&m, sub).fed_by, Some((main, 2)));
    m.undo().unwrap();
    assert_eq!((row(&m, main).circuits, row(&m, sub).fed_by), (1, None));
    m.assert_integrity();
}

#[test]
fn spare_places_are_the_typed_ones_less_the_poles_taken() {
    let (mut m, main, sub) = two_boards();
    assert_eq!(row(&m, sub).spare(), None);
    m.set_board_places(sub, Some(12)).unwrap();
    assert_eq!((row(&m, sub).places, row(&m, sub).spare()), (Some(12), Some(10)));
    m.set_board_places(sub, Some(1)).unwrap();
    assert_eq!(row(&m, sub).spare(), Some(-1));
    m.undo().unwrap();
    assert_eq!(row(&m, sub).places, Some(12));
    m.undo().unwrap();
    assert_eq!(row(&m, sub).places, None);
    assert!(m.set_board_places(main, Some(0)).is_err());
    assert!(m.set_board_places(99_999, Some(12)).is_err());
    assert!(m.feed_board(99_999, Some(main)).is_err() && m.feed_board(sub, Some(99_999)).is_err());
    m.assert_integrity();
}

#[test]
fn a_board_placed_with_a_deleted_id_has_no_places() {
    let (mut m, _, sub) = two_boards();
    let level = m.component(sub).unwrap().level;
    m.set_board_places(sub, Some(24)).unwrap();
    m.delete_component(sub).unwrap();
    assert_eq!(m.board_places(sub).unwrap(), None);
    m.undo().unwrap();
    assert_eq!(m.board_places(sub).unwrap(), Some(24));
    m.delete_component(sub).unwrap();
    let next = place(&mut m, "Distribution Board", "400x600", level, (20.0, 0.1, 1.2), 0.0);
    assert_eq!(next, sub, "the id is taken again");
    assert_eq!(m.board_places(next).unwrap(), None);
    m.assert_integrity();
}

#[test]
fn a_moved_feeder_keeps_its_name_and_breaker() {
    let (mut m, main, sub) = two_boards();
    let level = m.component(sub).unwrap().level;
    let third = place(&mut m, "Distribution Board", "400x600", level, (20.0, 0.1, 1.2), 0.0);
    m.feed_board(sub, Some(main)).unwrap();
    let (id, mut s) = m.circuits(Some(main)).unwrap().into_iter().map(|c| (c.id, c.spec)).nth(1).unwrap();
    (s.name, s.breaker) = ("Riser".into(), 63.0);
    m.update_circuit(id, &s).unwrap();
    m.feed_board(sub, Some(third)).unwrap();
    let moved = m.circuits(Some(third)).unwrap();
    assert_eq!((moved.len(), moved[0].spec.name.as_str(), moved[0].spec.breaker), (1, "Riser", 63.0));
    assert_eq!(m.circuits(Some(main)).unwrap().len(), 1);
    m.assert_integrity();
}
