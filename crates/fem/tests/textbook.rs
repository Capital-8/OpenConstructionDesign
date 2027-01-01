// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Five textbook frames. The expected values are the closed forms, confirmed apart from this
//! solver by the force and unit-load method (numeric integration, no stiffness matrix).

use ddc_fem::*;
use Restraint::{Fixed as X, Free as O};

const E: f64 = 210e9;
const IY: f64 = 8e-5;
const A: f64 = 5e-3;

fn frame(nodes: Vec<[f64; 3]>, area: f64, members: &[(usize, usize)]) -> Frame {
    Frame {
        nodes,
        materials: vec![Material { e: E, g: 81e9, density: 7850.0 }],
        sections: vec![Section::new(area, IY, 2e-5, 1e-6)],
        members: members.iter().map(|&(i, j)| Member::new(i, j, 0, 0)).collect(),
        ..Frame::default()
    }
}

fn run(mut fr: Frame, loads: Vec<Load>) -> CaseResult {
    fr.cases = vec![LoadCase { name: "P".into(), loads }];
    // nine stations: eighths of a member, where the extremes of these cases lie
    let s = solve(&fr, &Options { stations: 9, ..Options::default() }).expect("solves");
    s.cases[0].clone()
}

fn udl(member: usize, q: f64) -> Load {
    Load::udl(member, [0.0, 0.0, -q], Axes::Global)
}

#[track_caller]
fn close(got: f64, want: f64) {
    assert!((got - want).abs() <= 1e-4 * want.abs(), "got {got}, want {want}");
}

fn reaction(r: &CaseResult, node: usize) -> [f64; 6] {
    r.reactions.iter().find(|x| x.0 == node).expect("support").1
}

/// Value `k` of [N, Vy, Vz, T, My, Mz] at distance `x` along member `m`.
fn at(r: &CaseResult, m: usize, x: f64, k: usize) -> f64 {
    let d = &r.diagrams[m];
    let i = d.x.iter().position(|v| (v - x).abs() < 1e-9).unwrap_or_else(|| panic!("no station {x}"));
    d.f[i][k]
}

#[test]
fn propped_cantilever_under_uniform_load() {
    let (l, q) = (4.0, 10e3);
    let mut fr = frame(vec![[0.0; 3], [l, 0.0, 0.0]], A, &[(0, 1)]);
    fr.supports = vec![Support::fixed(0), Support::roller(1, 2)];
    let r = run(fr, vec![udl(0, q)]);
    close(reaction(&r, 0)[2], 5.0 * q * l / 8.0);
    close(reaction(&r, 1)[2], 3.0 * q * l / 8.0);
    // hogging at the wall is positive, sagging negative
    close(at(&r, 0, 0.0, 4), q * l * l / 8.0);
    close(at(&r, 0, 5.0 * l / 8.0, 4), -9.0 * q * l * l / 128.0);
}

#[test]
fn two_equal_spans_under_uniform_load() {
    let (l, q) = (5.0, 12e3);
    let mut fr = frame(vec![[0.0; 3], [l, 0.0, 0.0], [2.0 * l, 0.0, 0.0]], A, &[(0, 1), (1, 2)]);
    let roller = [O, X, X, O, O, O];
    fr.supports = vec![Support::new(0, [X, X, X, X, O, O]), Support::new(1, roller), Support::new(2, roller)];
    let r = run(fr, vec![udl(0, q), udl(1, q)]);
    close(reaction(&r, 0)[2], 3.0 * q * l / 8.0);
    close(reaction(&r, 1)[2], 5.0 * q * l / 4.0);
    close(at(&r, 0, l, 4), q * l * l / 8.0);
    close(at(&r, 0, 3.0 * l / 8.0, 4), -9.0 * q * l * l / 128.0);
    close(r.disp[0][4], q * l * l * l / (48.0 * E * IY));
}

#[test]
fn fixed_ends_with_a_load_off_centre() {
    let (l, a, p) = (6.0, 2.0, 30e3);
    let b = l - a;
    let mut fr = frame(vec![[0.0; 3], [l, 0.0, 0.0]], A, &[(0, 1)]);
    fr.supports = vec![Support::fixed(0), Support::fixed(1)];
    let load = Load::Point { member: 0, a, f: [0.0, 0.0, -p], m: [0.0; 3], axes: Axes::Global };
    let r = run(fr, vec![load]);
    close(reaction(&r, 0)[2], p * b * b * (3.0 * a + b) / l.powi(3));
    close(at(&r, 0, 0.0, 4), p * a * b * b / (l * l));
    close(at(&r, 0, l, 4), p * a * a * b / (l * l));
    close(at(&r, 0, a, 4), -2.0 * p * a * a * b * b / l.powi(3));
}

#[test]
fn portal_on_pinned_feet_under_a_loaded_beam() {
    let (h, l, q) = (4.0, 6.0, 20e3);
    let nodes = vec![[0.0; 3], [0.0, 0.0, h], [l, 0.0, h], [l, 0.0, 0.0]];
    // a large area: the formula leaves out the shortening of the members
    let mut fr = frame(nodes, 100.0, &[(0, 1), (1, 2), (3, 2)]);
    let foot = [X, X, X, X, O, X];
    fr.supports = vec![Support::new(0, foot), Support::new(3, foot)];
    let r = run(fr, vec![udl(1, q)]);
    let k = h / l;
    let push = q * l * l / (4.0 * h * (2.0 * k + 3.0));
    close(reaction(&r, 0)[0], push);
    close(reaction(&r, 3)[0], -push);
    close(reaction(&r, 0)[2], q * l / 2.0);
    close(at(&r, 1, 0.0, 4), push * h);
    close(at(&r, 1, l / 2.0, 4), -(q * l * l / 8.0 - push * h));
}

#[test]
fn triangular_truss_with_a_load_at_the_apex() {
    let p = 50e3;
    let mut fr = frame(vec![[0.0; 3], [4.0, 0.0, 0.0], [2.0, 0.0, 1.5]], A, &[(0, 2), (1, 2), (0, 1)]);
    for m in &mut fr.members {
        *m = m.clone().pin_end(0).pin_end(1);
    }
    fr.supports = vec![
        Support::new(0, [X, X, X, X, X, X]),
        Support::new(1, [O, X, X, X, X, X]),
        Support::new(2, [O, X, O, X, X, X]),
    ];
    let r = run(fr, vec![Load::Node { node: 2, f: [0.0, 0.0, -p, 0.0, 0.0, 0.0] }]);
    close(reaction(&r, 0)[2], p / 2.0);
    close(at(&r, 0, 0.0, 0), -p / 1.2);
    close(at(&r, 2, 0.0, 0), p * 2.0 / 3.0);
    close(r.disp[2][2], -5.25 * p / (E * A));
    close(r.disp[1][0], p * 2.0 / 3.0 * 4.0 / (E * A));
}
