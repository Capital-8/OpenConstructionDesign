// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Long-span blocks: member counts, proportions, deflection and strength checks, supports
//! and connections, rules that steer the sizing, and the refusals.

use ddc_ops::{Cat, GeoOp, Op, Ref};
use ddc_script::{GeoScript, RunOpts, Sandbox, ScriptError, ScriptRun};
use serde_json::json;

// the object scripts are scene fixtures; the technique examples are in `ddc_script::recipes`
#[path = "data/scenes.rs"]
mod scenes;
use scenes::scene as recipe;

fn run(src: &str) -> Result<ScriptRun, ScriptError> {
    let o = RunOpts::new(Ref::name(Cat::Level, "Level 1"), json!({}));
    Sandbox.run(src, &o)
}

fn ok(src: &str) -> ScriptRun {
    run(src).unwrap_or_else(|e| panic!("{e}\n{src}"))
}

fn fail(src: &str) -> String {
    run(src).expect_err("script must fail").message
}

fn role(r: &ScriptRun, role: &str) -> usize {
    r.env.groups[0]
        .ops
        .iter()
        .filter(|op| match op {
            Op::Geometry(GeoOp::Solid { name: Some(n), .. }) => n.split(' ').next() == Some(role),
            _ => false,
        })
        .count()
}

/// The numbers a script printed as `K name value`.
fn num(r: &ScriptRun, name: &str) -> f64 {
    let key = format!("K {name} ");
    r.log
        .iter()
        .find_map(|l| l.strip_prefix(&key))
        .unwrap_or_else(|| panic!("no `{key}` in {:?}", r.log))
        .trim()
        .parse()
        .unwrap()
}

/// Prints the measured check of the last block call as `K name value` lines.
const PROBE: &str = "
local c = info.check
print('K util ' .. c.util_max)
print('K defl ' .. c.deflection_mm)
print('K limit ' .. c.limit_mm)
print('K ratio ' .. c.span_depth)
print('K mass ' .. c.mass_t)
print('K freq ' .. c.f1_hz)
print('K ok ' .. (c.ok and 1 or 0))
print('K strength ' .. (c.strength_ok and 1 or 0))
print('K notes ' .. #c.notes)
print('K why ' .. #c.why)
";

fn probe(call: &str) -> ScriptRun {
    ok(&format!("local g, info = {call}\n{PROBE}audit{{strict = true}}"))
}

const H10: &str = "bridge{kind = 'arch', span = 90, rise = 15, width = 4.5, bays = 30, deck_z = 6, ramp_slope = 0.05}";

#[test]
fn arch_footbridge_has_hangers_bearings_abutments_piers_and_ramps() {
    let r = probe(H10);
    assert_eq!(role(&r, "hanger"), 2 * 29, "a hanger per arch node");
    assert_eq!(role(&r, "arch"), 60);
    assert_eq!(role(&r, "abutment"), 2);
    assert_eq!(role(&r, "wind_brace"), 30);
    // two bearings per abutment, two under each ramp pier
    assert!(role(&r, "bearing") >= 4 + 2 * 2 * 2, "bearings {}", role(&r, "bearing"));
    assert!(role(&r, "pier") >= 8, "ramp piers {}", role(&r, "pier"));
    assert!(role(&r, "footing") >= 2 + role(&r, "pier"), "a footing under every pier and abutment");
    assert!(role(&r, "handrail") > 80 && role(&r, "baluster") > 80);
    // members: girders and cross beams, arch, hangers, bracing: more than the brief's 80
    let members = role(&r, "girder") + role(&r, "cross_beam") + role(&r, "arch") + role(&r, "hanger") + role(&r, "wind_brace");
    assert!(members >= 80 + 30, "{members}");
    // ramp deck panels come on top of the 30 main-span panels
    assert!(role(&r, "deck") > 30 + 20);
}

#[test]
fn arch_footbridge_passes_its_own_checks_and_is_proportioned() {
    let r = probe(H10);
    assert!(num(&r, "ok") == 1.0 || num(&r, "notes") >= 1.0, "a failing check says why: {:?}", r.log);
    assert_eq!(num(&r, "strength"), 1.0, "strength and deflection pass: {:?}", r.log);
    let slow = r.log.iter().any(|l| l.contains("strength passes, vibration NOT shown: "));
    assert_eq!(num(&r, "ok") == 1.0, !slow, "a vibration not shown is no pass: {:?}", r.log);
    assert!(num(&r, "util") <= 0.95 + 1e-9, "util {}", num(&r, "util"));
    assert!(num(&r, "util") > 0.3, "sections are not wildly oversized: {}", num(&r, "util"));
    assert!(num(&r, "defl") <= num(&r, "limit") + 1e-9, "{} > {}", num(&r, "defl"), num(&r, "limit"));
    // limit is span/400 = 225 mm
    assert!((num(&r, "limit") - 225.0).abs() < 1.0, "{}", num(&r, "limit"));
    assert!((num(&r, "ratio") - 6.0).abs() < 1e-9, "span/rise {}", num(&r, "ratio"));
    assert!(num(&r, "freq") > 0.5 && num(&r, "freq") < 20.0);
    assert!(num(&r, "why") >= 8.0, "every rule explained");
    assert!(r.log.iter().any(|l| l.starts_with("bridge check:") && l.contains("Hz")), "{:?}", r.log);
}

#[test]
fn check_text_names_each_rule_with_its_reason() {
    let r = ok(&format!(
        "local g, info = {H10}\nfor _, l in ipairs(info.check.why) do print('W ' .. l) end\naudit{{strict = true}}"
    ));
    let why: Vec<&String> = r.log.iter().filter(|l| l.starts_with("W ")).collect();
    for key in ["[util_max", "[defl_bridge", "[f_min", "proportions:", "bearings:", "footings:", "ramps:", "hanger:", "arch:", "girder:"] {
        assert!(why.iter().any(|l| l.contains(key)), "missing `{key}` in {why:?}");
    }
}

/// A bridge's check states its steel per m2 of deck, and a note warns above the usual 800.
#[test]
fn a_bridge_check_states_steel_per_deck_area_and_warns_when_implausible() {
    for (call, area) in [(H10, 90.0 * 4.5), ("bridge{kind = 'cable_stayed', span = 80, width = 4}", 80.0 * 4.0)] {
        let r = ok(&format!(
            "local g, info = {call}\n{PROBE}for _, l in ipairs(info.check.why) do print('W ' .. l) end\n\
             for _, l in ipairs(info.check.notes) do print('N ' .. l) end"
        ));
        let kg = num(&r, "mass") * 1000.0 / area;
        let line = format!("W steel: {kg:.0} kg/m2 of deck; usual up to 800");
        assert!(r.log.iter().any(|l| *l == line), "{call}: no `{line}` in {:?}", r.log);
        let warned = r.log.iter().any(|l| l.starts_with("N steel ") && l.contains("kg/m2 of deck is above the usual 800"));
        assert_eq!(warned, kg > 800.0, "{call}: {kg:.0} kg/m2, {:?}", r.log);
    }
}

#[test]
fn stricter_rules_cost_steel_and_deeper_trusses_save_it() {
    let mass = |extra: &str| num(&probe(&format!("bridge{{kind = 'truss', span = 48, bays = 12, depth = 4, width = 4{extra}}}")), "mass");
    let base = mass("");
    let strict = mass(", rules = {util_max = 0.5}");
    assert!(strict > base, "strict {strict} vs base {base}");
    let shallow = num(&probe("bridge{kind = 'truss', span = 48, bays = 12, depth = 3, width = 4}"), "mass");
    let deep = num(&probe("bridge{kind = 'truss', span = 48, bays = 12, depth = 6, width = 4}"), "mass");
    assert!(deep < shallow, "deep {deep} t vs shallow {shallow} t");
    // a longer span needs more steel than twice the shorter one
    let short = num(&probe("bridge{kind = 'girder', span = 20, bays = 8, width = 4}"), "mass");
    let long = num(&probe("bridge{kind = 'girder', span = 40, bays = 16, width = 4}"), "mass");
    assert!(long > 2.0 * short, "{long} vs {short}");
}

#[test]
fn deflection_limit_is_met_for_girders_with_piers() {
    let r = probe("bridge{kind = 'girder', span = 60, bays = 12, width = 5, piers = 2, deck_z = 7}");
    assert!(num(&r, "defl") <= num(&r, "limit") + 1e-9);
    // limit follows the longest sub-span: 20 m / 400 = 50 mm
    assert!((num(&r, "limit") - 50.0).abs() < 0.5, "{}", num(&r, "limit"));
    assert_eq!(role(&r, "pier"), 4, "two interior supports, one pier under each girder");
    assert_eq!(role(&r, "bearing"), 4 + 4, "end bearings and pier bearings");
    assert_eq!(role(&r, "abutment"), 2);
}

#[test]
fn railings_stand_clear_of_stays_hangers_and_truss_webs() {
    for call in [
        "bridge{kind = 'truss', span = 36, width = 3.5, depth = 3, bays = 9, deck_z = 4}",
        H10,
        "bridge{kind = 'cable_stayed', span = 80, width = 4, bays = 16, pylon_h = 30, pylon_at = 0.3, deck_z = 6}",
        "bridge{kind = 'girder', span = 30, width = 3, bays = 6, deck_z = 5, ramp_slope = 0.05}",
    ] {
        let r = ok(&format!("{call}\naudit{{strict = true}}"));
        assert!(role(&r, "handrail") > 0 && role(&r, "baluster") > 0, "{call}");
    }
}

/// Axis ends (start, end) in metres of every extruded part named after `role`.
fn axes(r: &ScriptRun, role: &str) -> Vec<([f64; 3], [f64; 3])> {
    r.env.groups[0]
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::Geometry(GeoOp::Solid { form: ddc_ops::Form::Extrude { frame, start, end, .. }, name: Some(n), .. })
                if n.split(' ').next() == Some(role) =>
            {
                let (o, z) = (frame.origin.to_m(), frame.z);
                let at = |t: f64| [o[0] + z.x * t, o[1] + z.y * t, o[2] + z.z * t];
                Some((at(start.to_m()), at(end.to_m())))
            }
            _ => None,
        })
        .collect()
}

/// Members meet at nodes, so a pylon leg is split where stays reach it: `legs` vertical chains
/// from the ground to one top, unbroken, and every stay's upper end is a node of a leg.
fn legs_carry_the_stays_at_nodes(r: &ScriptRun, legs: usize) {
    let eq = |a: f64, b: f64| (a - b).abs() < 1e-3;
    let mut chains: Vec<([f64; 2], Vec<(f64, f64)>)> = vec![];
    let pylon = axes(r, "pylon");
    for (a, b) in &pylon {
        assert!(eq(a[0], b[0]) && eq(a[1], b[1]), "a leg piece is vertical: {a:?} {b:?}");
        let seg = (a[2].min(b[2]), a[2].max(b[2]));
        match chains.iter_mut().find(|c| eq(c.0[0], a[0]) && eq(c.0[1], a[1])) {
            Some(c) => c.1.push(seg),
            None => chains.push(([a[0], a[1]], vec![seg])),
        }
    }
    assert_eq!(chains.len(), legs, "legs {chains:?}");
    let top = pylon.iter().map(|(a, b)| a[2].max(b[2])).fold(f64::MIN, f64::max);
    for (at, segs) in &mut chains {
        segs.sort_by(|p, q| p.0.total_cmp(&q.0));
        assert!(eq(segs[0].0, 0.0), "leg at {at:?} stands on the ground: {segs:?}");
        assert!(segs.windows(2).all(|w| eq(w[0].1, w[1].0)), "leg at {at:?} is unbroken: {segs:?}");
        assert!(eq(segs[segs.len() - 1].1, top), "leg at {at:?} reaches the top {top}: {segs:?}");
    }
    let node = |p: [f64; 3]| pylon.iter().any(|(a, b)| [a, b].iter().any(|q| (0..3).all(|k| eq(q[k], p[k]))));
    let stays = axes(r, "stay");
    assert!(!stays.is_empty() && stays.len() == role(r, "stay"), "every stay is a straight member");
    for (a, b) in stays {
        let up = if a[2] > b[2] { a } else { b };
        assert!(node(up), "stay ends off a leg node at {up:?}");
    }
}

#[test]
fn cable_stayed_stays_are_tension_rods_and_pylon_stands_on_the_ground() {
    let r = probe("bridge{kind = 'cable_stayed', span = 80, width = 4, bays = 16, pylon_h = 30, pylon_at = 0.3, deck_z = 6}");
    legs_carry_the_stays_at_nodes(&r, 2);
    assert!(role(&r, "stay") >= 20);
    assert!(num(&r, "util") <= 0.95 + 1e-9);
    assert!(num(&r, "defl") <= num(&r, "limit") + 1e-9);
}

#[test]
fn profile_option_fixes_a_group_and_size_false_skips_the_check() {
    let r = ok("local g, info = bridge{kind = 'truss', span = 36, bays = 9, depth = 3, girder = 'I 900x400'}\n\
                print('S ' .. info.check.sections.girder)\naudit{strict = true}");
    assert!(r.log.iter().any(|l| l == "S given by the script"), "{:?}", r.log);
    let r = ok("local g, info = bridge{kind = 'truss', span = 36, bays = 9, depth = 3, size = false}\n\
                print('C ' .. tostring(info.check.ok))\naudit{strict = true}");
    assert!(r.log.iter().any(|l| l == "C nil"), "{:?}", r.log);
    assert!(r.log.iter().any(|l| l.starts_with("bridge check: check not run")), "{:?}", r.log);
}

#[test]
fn rules_are_refused_by_name_and_range() {
    let e = fail("bridge{rules = {nonsense = 1}}");
    assert!(e.contains("not a rule") && e.contains("util_max"), "{e}");
    let e = fail("bridge{rules = {util_max = 2}}");
    assert!(e.contains("outside its range"), "{e}");
    let e = fail("bridge{kind = 'arch', piers = 1}");
    assert!(e.contains("piers apply to the truss and girder kinds"), "{e}");
    let e = fail("bridge{kind = 'truss', deck_z = 0.6}");
    assert!(e.contains("deck_z leaves less than 0.3 m"), "{e}");
    let e = fail("space_frame{nx = 6, ny = 6, bay = 4, height = 12, depth = 3, columns = 'perimeter', crane_z = 11}");
    assert!(e.contains("crane_z must be at least 0.5 m under the bottom chords"), "{e}");
}

#[test]
fn stadium_roof_has_trusses_columns_back_stays_and_a_seating_bowl() {
    let r = probe("stadium_roof{a = 60, b = 42, depth = 24, bays = 32, divisions = 5, height = 28, bowl = true}");
    assert_eq!(role(&r, "column"), 64);
    assert_eq!(role(&r, "stay"), 16, "a back stay on every second truss");
    assert_eq!(role(&r, "footing"), 16, "an anchor pad under each stay");
    assert_eq!(role(&r, "front_ring"), 32);
    let trusses = role(&r, "top_chord") + role(&r, "bottom_chord") + role(&r, "diagonal") + role(&r, "vertical");
    assert!(trusses >= 300, "{trusses}");
    assert!(role(&r, "slab") >= 3 * 32, "three tiers all round: {}", role(&r, "slab"));
    assert!(role(&r, "post") > 100);
    // the roof's own check: cantilever tip deflection limit is the overhang / 150 = 160 mm
    assert!((num(&r, "limit") - 160.0).abs() < 1.0, "{}", num(&r, "limit"));
    assert!(num(&r, "util") <= 0.95 + 1e-9, "util {}", num(&r, "util"));
    assert!(num(&r, "defl") <= num(&r, "limit") + 1e-9);
    assert!((num(&r, "ratio") - 4.0).abs() < 1e-9);
}

/// Prints what the check of the last block call says, as `W line` and `N line`.
const SAID: &str = "
for _, l in ipairs(info.check.why) do print('W ' .. l) end
for _, l in ipairs(info.check.notes) do print('N ' .. l) end
";

/// A ramp 1.9 m high at 1:10 has no piers: each girder is one simple span of 19 m under
/// 5 kN/m2 x 2 m = 10 kN/m, seven loads P of 23.75 kN at its eighths. I 400x200 (web 10, flanges 16)
/// has I = 2.77595e-4 m4, so 0.102865 P L^3 / E I = 287.4 mm (even load: 5/384 q L^4 / E I = 291 mm),
/// over cos(slope) = 288.9 mm, against 19 m / 400 = 47.5 mm.
#[test]
fn a_ramp_is_calculated_with_the_given_girder_and_counts_in_the_verdict() {
    let r = ok(&format!(
        "local g, info = bridge{{kind = 'girder', span = 6, bays = 2, width = 4, deck_z = 1.9, ramp_slope = 0.1, girder = 'I 400x200'}}\n{PROBE}{SAID}"
    ));
    let line = r.log.iter().find(|l| l.starts_with("W ramps:")).unwrap_or_else(|| panic!("{:?}", r.log));
    let defl: f64 = line.split("deflection ").nth(1).and_then(|s| s.split(' ').next()).unwrap().parse().unwrap();
    assert!((defl - 288.9).abs() <= 2.0, "{line}");
    assert!(line.contains(" of 48 mm") || line.contains(" of 47 mm"), "{line}");
    assert!(num(&r, "util") <= 0.95 && num(&r, "defl") <= num(&r, "limit"), "the span itself holds: {:?}", r.log);
    assert_eq!(num(&r, "ok"), 0.0, "{:?}", r.log);
    assert!(r.log.iter().any(|l| l.starts_with("N approach ramps: ")), "{:?}", r.log);
}

/// One chord profile fixes both layers, so both are checked with it.
#[test]
fn a_space_frame_with_only_the_chord_given_checks_the_bottom_layer_too() {
    let r = ok(&format!(
        "local g, info = space_frame{{nx = 6, ny = 6, bay = 3, height = 8, chord = 'CHS 168.3x10'}}\n{PROBE}{SAID}"
    ));
    assert!(!r.log.iter().any(|l| l.contains("was not checked")), "{:?}", r.log);
    assert!(r.log.iter().any(|l| l.starts_with("W bottom: given by the script (ratio ")), "{:?}", r.log);
}

/// The log lines `P name|state|why` of the parts in the verdict.
const PARTS: &str = "
for _, p in ipairs(info.check.parts) do print('P ' .. p.name .. '|' .. p.state .. '|' .. p.why) end
for _, u in ipairs(info.check.unlisted) do print('U ' .. u) end
";

#[test]
fn every_part_of_a_block_has_an_entry_in_the_verdict() {
    for call in [
        "bridge{kind = 'truss', span = 36, width = 4, depth = 3, bays = 9, deck_z = 4, piers = 2, ramp_slope = 0.1}",
        "bridge{kind = 'girder', span = 30, width = 4, bays = 6, deck_z = 5, piers = 1}",
        H10,
        "bridge{kind = 'cable_stayed', span = 80, width = 4, bays = 16, pylon_h = 30, pylon_at = 0.3, deck_z = 6}",
        "stadium_roof{a = 60, b = 42, depth = 24, bays = 32, divisions = 5, height = 28, bowl = true}",
        "space_frame{nx = 12, ny = 8, bay = 4, depth = 3, height = 14, columns = 'perimeter', crane_z = 8, gates = 2, deck = 0.1}",
    ] {
        let r = ok(&format!("local g, info = {call}\n{PARTS}"));
        assert!(!r.log.iter().any(|l| l.starts_with("U ")), "{call}: {:?}", r.log);
        assert!(r.log.iter().any(|l| l.contains(" not checked: ")), "{call}: {:?}", r.log);
        assert!(r.log.iter().any(|l| l.starts_with("P joints of the other members|not_checked|")), "{call}: {:?}", r.log);
    }
}

/// Reactions of a beam over equal spans of length 1 with the load `w` on each: three-moment
/// equation, support moments as hogging: M(left) + 4 M + M(right) = (w(left) + w(right)) / 4.
fn beam_reactions(w: &[f64]) -> Vec<f64> {
    let n = w.len();
    let mut m = vec![0.0; n + 1];
    // so few unknowns settle by going round
    for _ in 0..200 {
        for i in 1..n {
            m[i] = ((w[i - 1] + w[i]) / 4.0 - m[i - 1] - m[i + 1]) / 4.0;
        }
    }
    let mut r = vec![0.0; n + 1];
    for k in 0..n {
        r[k] += w[k] / 2.0 + m[k] - m[k + 1];
        r[k + 1] += w[k] / 2.0 - m[k] + m[k + 1];
    }
    r
}

/// The largest live load on support `k` over all choices of loaded spans, as part of q l.
fn most_on(spans: usize, k: usize) -> f64 {
    let sets = (0..1u32 << spans).map(|bits| (0..spans).map(|i| f64::from(bits >> i & 1)).collect::<Vec<_>>());
    sets.map(|w| beam_reactions(&w)[k]).fold(0.0, f64::max)
}

/// The live load stands where it does most harm. Deflection against one span of the same girder,
/// 5/384 q l^4 / EI: with M at the inner support an end span sags by
/// (x - 2 x^3 + x^4) / 24 - M (x - x^3) / 6. Two spans, one loaded: M = 1/16; three spans, the
/// outer two loaded: 4 M + M = 1/4, M = 1/20. All spans loaded would give 1/8 and 1/10.
#[test]
fn the_live_load_stands_on_the_worst_spans() {
    let run = |spans: usize| {
        ok(&format!(
            "local g, info = bridge{{kind = 'girder', span = {}, bays = {}, piers = {}, width = 4, deck_z = 7, girder = 'I 1000x300'}}\n{PROBE}{PARTS}{SAID}",
            20 * spans,
            8 * spans,
            spans - 1
        ))
    };
    let one = num(&run(1), "defl");
    for (spans, m, case) in [(2, 1.0 / 16.0, "live load on span 1 only"), (3, 1.0 / 20.0, "live load on spans 1 and 3 only")] {
        let r = run(spans);
        let sag = |x: f64| (x - 2.0 * x.powi(3) + x.powi(4)) / 24.0 - m * (x - x.powi(3)) / 6.0;
        let want = (0..=8).map(|i| sag(f64::from(i) / 8.0)).fold(0.0, f64::max) / (5.0 / 384.0);
        let got = num(&r, "defl") / one;
        assert!((got / want - 1.0).abs() < 0.03, "{spans} spans: {got:.3} against {want:.3} of one span");
        assert!(r.log.iter().any(|l| l.starts_with("W deflection governed by ") && l.ends_with(case)), "{:?}", r.log);

        // permanent load on all spans, live load where the first pier gets most of it
        let g = 1.35 * (9.81 * num(&r, "mass") / (20 * spans) as f64 / 2.0 + 3.0 * 4.0);
        let q = 1.5 * 2.5 * 4.0;
        let n = 20.0 * (g * beam_reactions(&vec![1.0; spans])[1] + q * most_on(spans, 1));
        let pier = r.log.iter().find(|l| l.starts_with("P pier at x = 20.0 m|")).unwrap();
        let told = numbers(pier.split('|').nth(2).unwrap())[2];
        assert!((told / n - 1.0).abs() < 0.02, "{spans} spans: {pier}, by hand {n:.0} kN");
    }
}

/// Equal spans of a girder swing against each other, each like a simple span: piers between
/// them do not raise the first frequency.
#[test]
fn piers_between_equal_spans_leave_the_frequency_of_one_span() {
    let freq = |spans: usize| {
        let r = ok(&format!(
            "local g, info = bridge{{kind = 'girder', span = {}, bays = {}, piers = {}, width = 4, deck_z = 7, girder = 'I 1000x300'}}\n{PROBE}",
            20 * spans,
            8 * spans,
            spans - 1
        ));
        num(&r, "freq")
    };
    let one = freq(1);
    for spans in [2, 3] {
        assert!((freq(spans) / one - 1.0).abs() < 0.03, "{spans} spans: {} Hz, one span {one} Hz", freq(spans));
    }
}

/// With piers the inner supports take more than the ends, and each pier has a section of its own.
#[test]
fn every_pier_is_sized_for_its_own_reaction() {
    let r = ok(&format!(
        "local g, info = bridge{{kind = 'girder', span = 60, bays = 12, width = 5, piers = 3, deck_z = 7}}\n{PROBE}{PARTS}"
    ));
    let piers: Vec<&String> = r.log.iter().filter(|l| l.starts_with("P pier at x = ")).collect();
    assert_eq!(piers.len(), 6, "{:?}", r.log);
    assert!(piers.iter().all(|l| l.contains("|passes|") && l.contains(", ratio ")), "{piers:?}");
    // vertical and sideways force of the first pier at x
    let forces = |x: &str| -> Vec<f64> {
        let l = piers.iter().find(|l| l.contains(x)).unwrap();
        let words: Vec<&str> = l.split([' ', ',']).collect();
        words.windows(2).filter(|w| w[1] == "kN").map(|w| w[0].parse().unwrap()).collect()
    };
    let (end, mid) = (forces("x = 15.0 m"), forces("x = 30.0 m"));
    // permanent load on all four spans, live load where it does most for each pier
    let (g, q) = (1.35 * (9.81 * num(&r, "mass") / 60.0 / 2.0 + 3.0 * 5.0), 1.5 * 2.5 * 5.0);
    let by_hand = |k: usize| g * beam_reactions(&[1.0; 4])[k] + q * most_on(4, k);
    assert!((end[0] / mid[0] - by_hand(1) / by_hand(2)).abs() < 0.05, "{piers:?}");
    assert!(end[1] > 0.0 && mid[1] > 0.0, "the wind reaches the piers: {piers:?}");
}

/// Tubes a pier is chosen from, mm.
const TUBES: [(f64, f64); 22] = [
    (60.3, 3.0), (76.1, 3.0), (88.9, 4.0), (114.3, 4.0), (139.7, 5.0), (168.3, 6.0), (193.7, 6.0), (219.1, 8.0),
    (244.5, 8.0), (273.0, 10.0), (323.9, 10.0), (355.6, 12.0), (406.4, 12.0), (457.0, 14.0), (508.0, 16.0), (559.0, 18.0),
    (610.0, 20.0), (711.0, 22.0), (813.0, 25.0), (914.0, 28.0), (1016.0, 32.0), (1219.0, 36.0),
];

/// Second calculation of a cantilever pier, S355: buckling over twice its length (imperfection
/// 0.21) plus bending at the foot. kN, m.
fn pier_by_hand((d, t): (f64, f64), n: f64, h: f64, l: f64) -> f64 {
    use std::f64::consts::PI;
    let (d, i) = (d / 1e3, (d - 2.0 * t) / 1e3);
    let (a, j) = (PI / 4.0 * (d * d - i * i), PI / 64.0 * (d.powi(4) - i.powi(4)));
    let slender = 2.0 * l / (j / a).sqrt() / (PI * (210e6f64 / 355e3).sqrt());
    let p = 0.5 * (1.0 + 0.21 * (slender - 0.2) + slender * slender);
    let chi = (1.0 / (p + (p * p - slender * slender).max(0.0).sqrt())).min(1.0);
    n / (chi * a * 355e3) + h * l / (j / (d / 2.0) * 355e3)
}

/// Net pressure under a square block 0.8 m thick, kPa, soil without tension.
fn soil_by_hand(n: f64, m: f64, b: f64) -> f64 {
    let v = n + 19.2 * b * b;
    let edge = b / 2.0 - m / v;
    let most = if m / v <= b / 6.0 { v / (b * b) + 6.0 * m / b.powi(3) } else { 2.0 * v / (3.0 * b * edge.max(1e-9)) };
    most - 19.2
}

fn numbers(s: &str) -> Vec<f64> {
    s.split(|c: char| !c.is_ascii_digit() && c != '.').filter_map(|w| w.parse().ok()).collect()
}

/// Four bridges against a calculation of their own: reactions of a continuous beam (1.25 q l on
/// one inner support, 1.143 q l on the outer ones of three), pier and footing by the formulas above.
#[test]
fn piers_and_footings_agree_with_a_second_calculation() {
    // kind, span, bays, piers, width, deck height, depth of the wind face; vertical and sideways
    // force of the most loaded pier by hand, kN
    for (kind, span, bays, piers, width, z, face, n0, h0) in [
        ("girder", 60.0, 12, 3, 5.0, 7.0, 1.3, 690.0, 16.5),
        ("girder", 60.0, 12, 1, 4.0, 6.0, 1.3, 1336.0, 36.4),
        ("truss", 120.0, 24, 1, 4.0, 8.0, 4.3, 3419.0, 241.5),
        ("truss", 120.0, 24, 2, 4.0, 8.0, 4.3, 1866.0, 141.7),
    ] {
        let depth = if kind == "truss" { ", depth = 3" } else { "" };
        let r = ok(&format!(
            "local g, info = bridge{{kind = '{kind}', span = {span}, bays = {bays}, piers = {piers}, width = {width}, deck_z = {z}{depth}}}\n{PROBE}{PARTS}"
        ));
        let run = span / (piers + 1) as f64;
        // steel, deck 0.2 m and surfacing (6 kN/m2), people 5 kN/m2, on one girder
        let q = 1.35 * (9.81 * num(&r, "mass") / span / 2.0 + 3.0 * width) + 1.5 * 2.5 * width;
        let wind = 1.5 * face / 2.0;
        let list: Vec<&String> = r.log.iter().filter(|l| l.starts_with("P pier at x = ")).collect();
        assert_eq!(list.len(), 2 * piers, "{:?}", r.log);
        let (mut n_most, mut h_most) = (0.0f64, 0.0f64);
        for line in list {
            let at = line.split('|').next().unwrap().trim_start_matches("P ");
            // tube, wall, vertical, sideways, ratio
            let v = numbers(line.split('|').nth(2).unwrap());
            let (tube, n, h, ratio) = ((v[0], v[1]), v[2], v[3], v[4]);
            let k = TUBES.iter().position(|t| *t == tube).unwrap_or_else(|| panic!("{line}"));
            // the girder over the pier is 0.3 to 1.5 m deep
            let (short, long) = (z - 0.9, z - 0.25);
            assert!(pier_by_hand(tube, n, h - 0.5, short) <= ratio + 0.02 && pier_by_hand(tube, n, h + 0.5, long) >= ratio - 0.02, "{line}");
            assert!(ratio <= 0.95 && pier_by_hand(TUBES[k - 1], n, h + 0.5, long) > 0.95, "one size smaller would do: {line}");
            // sized for the vertical force alone it would not pass
            let mid = (short + long) / 2.0;
            let old = TUBES.iter().find(|t| pier_by_hand(**t, n, 0.0, mid) <= 0.95).unwrap();
            assert!(pier_by_hand(*old, n, h, mid) > 0.95, "{old:?} {line}");
            let foot = r.log.iter().find(|l| l.starts_with(&format!("P footing of the {at}|"))).unwrap_or_else(|| panic!("{at}: {:?}", r.log));
            let b = *numbers(foot.split('|').nth(2).unwrap()).last().unwrap();
            assert!(foot.contains("|passes|"), "{foot}");
            assert!(soil_by_hand(n / 1.4, (h - 0.5) * short / 1.4, b + 0.05) <= 201.0, "{foot}; {line}");
            let b_old = (n / 1.4 / 200.0).sqrt().max(1.6);
            assert!(soil_by_hand(n / 1.4, (h + 0.5) * long / 1.4, b_old) > 200.0 && b + 0.05 > b_old, "{b_old} {foot}");
            println!("{kind} {span} m, {piers} piers, {at}: {n} kN, {h} kN; {old:?} -> {tube:?} ratio {ratio}; footing {b_old:.2} -> {b} m");
            (n_most, h_most) = (n_most.max(n), h_most.max(h));
        }
        // a truss gives way in shear too: its inner supports take less than those of a beam
        let coef = if piers == 1 { 1.25 } else if piers == 2 { 1.1 } else { 1.143 };
        let least = if kind == "truss" { 0.97 } else { coef * 0.95 };
        assert!(n_most >= least * q * run && n_most <= coef * 1.05 * q * run, "{kind} {piers}: {n_most} kN, q l = {:.0}", q * run);
        assert!(h_most >= 0.9 * wind * run && h_most <= 1.35 * wind * run, "{kind} {piers}: {h_most} kN, w l = {:.0}", wind * run);
        assert!((n_most / n0 - 1.0).abs() < 0.15 && (h_most / h0 - 1.0).abs() < 0.3, "{kind} {piers}: {n_most}, {h_most} against {n0}, {h0}");
    }
}

/// The depth of a bridge with piers is measured against its longest span between supports.
#[test]
fn span_to_depth_is_that_of_the_longest_span_between_supports() {
    for (call, ratio, usual) in [
        ("kind = 'truss', span = 48, bays = 12, depth = 4", 12.0, true),
        ("kind = 'truss', span = 120, bays = 24, depth = 3, piers = 1", 20.0, false),
        ("kind = 'truss', span = 120, bays = 24, depth = 3, piers = 2", 40.0 / 3.0, true),
        // five bays of 10 m: the pier stands after the second one
        ("kind = 'truss', span = 50, bays = 5, depth = 2.5, piers = 1", 12.0, true),
        ("kind = 'girder', span = 60, bays = 12, girder = 'I 1000x300', piers = 2", 20.0, true),
    ] {
        let r = ok(&format!(
            "local g, info = bridge{{{call}, width = 4, deck_z = 7, size = false}}\nprint('K ratio ' .. info.check.span_depth)\n{SAID}"
        ));
        assert!((num(&r, "ratio") - ratio).abs() < 1e-6, "{call}: {} instead of {ratio}", num(&r, "ratio"));
        let warned = r.log.iter().any(|l| l.starts_with("N span/depth "));
        assert_eq!(warned, !usual, "{call}: {:?}", r.log);
    }
}

/// A truss without a given depth gets one that suits its spans; a given depth stays.
#[test]
fn the_default_depth_of_a_truss_follows_its_longest_span() {
    for piers in 0..=2 {
        for (depth, ratio) in [("", 12.0), (", depth = 5", 60.0 / (piers + 1) as f64 / 5.0)] {
            let r = ok(&format!(
                "local g, info = bridge{{kind = 'truss', span = 60, bays = 12, piers = {piers}, size = false{depth}}}\nprint('K ratio ' .. info.check.span_depth)\n{SAID}"
            ));
            assert!((num(&r, "ratio") - ratio).abs() < 1e-6, "{piers} piers{depth}: {}", num(&r, "ratio"));
            let warned = r.log.iter().any(|l| l.starts_with("N span/depth "));
            assert!(!warned || !depth.is_empty(), "{piers} piers: it warns about its own default: {:?}", r.log);
        }
    }
}

/// The lower truss that comes with piers holds, sized by the program.
#[test]
fn a_truss_of_the_default_depth_is_sized_and_holds() {
    for piers in 0..=2 {
        let r = ok(&format!(
            "local g, info = bridge{{kind = 'truss', span = 60, bays = 12, piers = {piers}, width = 4, deck_z = 7}}\n{PROBE}{PARTS}{SAID}"
        ));
        assert!(num(&r, "ok") == 1.0 && num(&r, "strength") == 1.0, "{piers} piers: {:?}", r.log);
        assert!(num(&r, "util") <= 0.95 + 1e-9 && num(&r, "defl") <= num(&r, "limit"), "{piers} piers: {:?}", r.log);
        // less than 2.6 m deep it has no bracing between the top chords
        let held = r.log.iter().any(|l| l.starts_with("P sideways buckling of the top chord|passes|") && l.contains(", free over "));
        assert_eq!(held, piers > 0, "{piers} piers: {:?}", r.log);
    }
}

/// A top chord held by slender verticals alone buckles sideways over more than one bay. Per
/// frame, h = 2.5 m, b = 4 m: CHS 114.3x5 has I = 2.569e-6 m4, so h^3 / 3 E I = 9.65e-6 m/N, and
/// the cross beam I 300x200 (I = 1.13e-4) adds h^2 b / 2 E I = 0.53e-6: k = 98.2 kN/m every 5 m.
/// Chord CHS 219.1x8, E I = 6216 kN m2: on such springs, its force falling to the ends as the
/// moment does, it takes 755 to 938 kN in the middle, a pinned bar of 9.0 to 8.1 m.
#[test]
fn a_low_top_chord_is_checked_sideways() {
    let r = ok(&format!(
        "local g, info = bridge{{kind = 'truss', span = 30, bays = 6, depth = 2.5, width = 4, deck_z = 6, girder = 'I 600x300', cross = 'I 300x200', chord = 'CHS 219.1x8', web = 'CHS 114.3x5'}}\n{PROBE}{PARTS}"
    ));
    let line = r.log.iter().find(|l| l.starts_with("P sideways buckling of the top chord|")).unwrap_or_else(|| panic!("{:?}", r.log));
    assert!(line.contains("|fails|"), "{line}");
    let free: f64 = line.split("free over ").nth(1).and_then(|s| s.split(' ').next()).unwrap().parse().unwrap();
    assert!(free > 7.7 && free < 9.5, "{line}");
    assert_eq!(num(&r, "ok"), 0.0, "{:?}", r.log);
    let r = ok(&format!(
        "local g, info = bridge{{kind = 'truss', span = 30, bays = 6, depth = 2.5, width = 4, deck_z = 6, web = '2L 100x65x10'}}\n{PROBE}{PARTS}"
    ));
    assert!(r.log.iter().any(|l| l.starts_with("P sideways buckling of the top chord|not_shown|")), "{:?}", r.log);
}

/// Spans of 20 and 30 m: the long one governs, against 30 m / 400 and not against the mean.
#[test]
fn unequal_spans_are_held_against_their_own_length() {
    let r = ok(&format!(
        "local g, info = bridge{{kind = 'girder', span = 50, bays = 5, width = 4, piers = 1, deck_z = 7}}\n{PROBE}{PARTS}{SAID}"
    ));
    assert!((num(&r, "limit") - 75.0).abs() < 1e-6, "{}", num(&r, "limit"));
    assert!(num(&r, "defl") <= 75.0 && num(&r, "util") <= 0.95 + 1e-9, "{:?}", r.log);
    let told = "deflection governed by the span x = 20.0 to 50.0 m";
    assert!(r.log.iter().any(|l| l.starts_with("P main span|passes|") && l.contains(told)), "{:?}", r.log);
    assert!(r.log.iter().any(|l| l.starts_with("W ") && l.contains(told)), "{:?}", r.log);
}

/// Equal spans keep the limit they had when the mean span was used.
#[test]
fn equal_spans_have_the_limit_of_the_mean_span() {
    let r = probe("bridge{kind = 'truss', span = 120, bays = 24, piers = 1, width = 4, deck_z = 8, depth = 3}");
    assert!((num(&r, "limit") - 150.0).abs() < 1e-6, "{}", num(&r, "limit"));
}

/// A deck 6 m up at 1:20 has a ramp of 120 m: piers every 10 m down to 1 m height and a last run
/// of 20 m. With 40 m there the pier before it would be lifted by about 680 kN.
#[test]
fn no_ramp_pier_is_lifted_and_the_ramp_passes() {
    let r = ok(&format!(
        "local g, info = bridge{{kind = 'girder', span = 20, bays = 4, width = 4.5, deck_z = 6, ramp_slope = 0.05}}\n{PROBE}{PARTS}"
    ));
    assert_eq!(role(&r, "pier"), 2 * 2 * 10, "ten joints a ramp, two girders, two ramps");
    let ramp: Vec<&String> = r.log.iter().filter(|l| l.starts_with("P ") && l.contains("ramp")).collect();
    assert!(ramp.iter().any(|l| l.contains("ramp pier 100.0 m from the abutment")), "{ramp:?}");
    assert!(!ramp.iter().any(|l| l.contains("|fails|") || l.contains("lifted")), "{ramp:?}");
}

/// A pier 60 x 60 x 2.9 mm cannot carry a bridge: the whole does not pass and the pier is named.
#[test]
fn a_pier_given_too_thin_fails_the_bridge() {
    let r = ok(&format!(
        "local g, info = bridge{{kind = 'girder', span = 60, bays = 12, width = 5, piers = 2, deck_z = 7, pier = 'CHS 60.3x2.9'}}\n{PROBE}{PARTS}"
    ));
    assert_eq!(num(&r, "ok"), 0.0, "{:?}", r.log);
    assert!(num(&r, "util") <= 0.95 + 1e-9, "the span itself holds: {:?}", r.log);
    assert!(r.log.iter().any(|l| l.starts_with("bridge check:") && l.contains("does not pass: pier at x = 20.0 m")), "{:?}", r.log);
}

/// On soil of 50 kPa a footing of the largest side, 9 m, carries 4050 kN; a pier has 50 m x 6 m of
/// deck (0.93 to 1.14 times that, continuous over three piers).
#[test]
fn a_footing_at_its_largest_size_that_is_not_enough_fails_the_bridge() {
    let r = ok(&format!(
        "local g, info = bridge{{kind = 'girder', span = 200, bays = 40, width = 12, piers = 3, deck_z = 8, deck = 0.2, rules = {{soil = 50, live_deck = 10}}}}\n{PROBE}{PARTS}"
    ));
    // 6 kN/m2 permanent and 10 imposed: (1.35 x 6 + 1.5 x 10) / 1.4 x 0.93 x 300 m2 = 4600 kN or more
    let over = r.log.iter().any(|l| l.starts_with("P footing of the pier") && l.contains("|fails|"));
    assert_eq!(over, r.log.iter().any(|l| l.contains("does not pass: ") && l.contains("footing of the pier")), "{:?}", r.log);
    assert!(over && num(&r, "ok") == 0.0, "{:?}", r.log);
}

#[test]
fn the_long_span_recipes_build_clean_and_check() {
    for name in ["tied_arch_bridge", "hangar_space_frame", "stadium_roof", "truss_footbridge", "cable_stayed_footbridge", "space_frame_hall"] {
        let r = ok(recipe(name).unwrap());
        assert!(
            r.log.iter().any(|l| l.contains(" check: ratio ") && (l.ends_with(", passes") || l.contains("strength passes, vibration NOT shown: "))),
            "{name} does not pass its own check: {:?}",
            r.log
        );
    }
}

#[test]
fn hangar_spans_80_m_clear_with_runway_crane_girder_and_gates() {
    let r = ok(&format!("local g, info = space_frame{{nx = 20, ny = 16, bay = 5, depth = 4.5, height = 28, columns = 'perimeter', column_every = 2, crane_z = 14, gates = 4, gate_h = 20}}\n{PROBE}audit{{strict = true}}"));
    assert_eq!(role(&r, "crane_girder"), 1);
    assert!(role(&r, "crane_beam") >= 8, "{}", role(&r, "crane_beam"));
    assert_eq!(role(&r, "gate"), 4);
    assert!(role(&r, "gate_header") >= 3);
    let lattice = role(&r, "top_chord") + role(&r, "bottom_chord") + role(&r, "diagonal");
    assert!(lattice >= 2000, "{lattice}");
    // clear span 80 m = 16 bays of 5 m; depth 4.5 m gives span/depth 17.8
    assert!((num(&r, "ratio") - 80.0 / 4.5).abs() < 1e-9);
    assert!((num(&r, "limit") - 320.0).abs() < 1.0, "span/250: {}", num(&r, "limit"));
    assert!(num(&r, "util") <= 0.95 + 1e-9 && num(&r, "defl") <= num(&r, "limit") + 1e-9);
    // runway beams and the crane load reach the check: sizes only grow from their start, so a
    // far heavier crane costs steel where a lighter one does not
    let heavy = num(
        &ok(&format!("local g, info = space_frame{{nx = 20, ny = 16, bay = 5, depth = 4.5, height = 28, columns = 'perimeter', column_every = 2, crane_z = 14, rules = {{crane = 1500}}}}
{PROBE}audit{{strict = true}}")),
        "mass",
    );
    assert!(heavy > num(&r, "mass"), "{heavy} vs {}", num(&r, "mass"));
}

#[test]
fn long_span_blocks_are_deterministic() {
    let a = ok(recipe("tied_arch_bridge").unwrap());
    let b = ok(recipe("tied_arch_bridge").unwrap());
    assert_eq!(a.hash, b.hash);
}

#[test]
fn imported_scripts_keep_the_new_roles_classified() {
    let r = ok(&format!("{H10}\naudit{{strict = true}}"));
    for (role_name, class) in [("hanger", "IfcMember"), ("bearing", "IfcMember"), ("abutment", "IfcFooting"), ("wind_brace", "IfcMember")] {
        let found = r.env.groups[0].ops.iter().find_map(|op| match op {
            Op::Geometry(GeoOp::Solid { name: Some(n), ifc, .. }) if n.split(' ').next() == Some(role_name) => Some(ifc.clone()),
            _ => None,
        });
        let c = found.unwrap_or_else(|| panic!("no {role_name}")).unwrap_or_else(|| panic!("{role_name} unclassed"));
        assert_eq!(c.class, class, "{role_name}");
    }
}

/// Count of every role in the first group's solids.
fn roles(r: &ScriptRun) -> std::collections::BTreeMap<String, usize> {
    let mut m = std::collections::BTreeMap::new();
    for op in &r.env.groups[0].ops {
        if let Op::Geometry(GeoOp::Solid { name: Some(n), .. }) = op {
            *m.entry(n.split(' ').next().unwrap_or("").to_string()).or_insert(0) += 1;
        }
    }
    m
}

#[test]
fn sizing_changes_sections_not_the_layout_of_the_older_recipes() {
    for (name, call) in [
        ("truss_footbridge", "bridge{"),
        ("cable_stayed_footbridge", "bridge{"),
        ("space_frame_hall", "space_frame{"),
    ] {
        let src = recipe(name).unwrap();
        let sized = ok(src);
        let plain = ok(&src.replace(call, &format!("{call}size = false, ")));
        // the plates of the rod joints are the only parts the check adds
        let (a, b) = (roles(&sized), roles(&plain));
        for (k, n) in &b {
            assert_eq!(a.get(k), Some(n), "{name}: role {k} changed by sizing");
        }
        assert!(plain.log.iter().any(|l| l.contains("check not run")), "{name}: {:?}", plain.log);
        assert!(sized.log.iter().any(|l| l.contains(" check: ratio ")), "{name} says what it checked");
    }
}

#[test]
fn analysis_model_matches_the_geometry_and_has_no_free_ends() {
    let r = ok(&format!(
        "local g, info = {H10}
local c = info.check
print('K free ' .. c.free_ends)
print('K members ' .. c.members)
         for k, n in pairs(c.group_members) do print('G ' .. k .. ' ' .. n) end
audit{{strict = true}}"
    ));
    assert_eq!(num(&r, "free"), 0.0, "every node of the analysis is held: {:?}", r.log);
    let g = |name: &str| -> usize {
        let key = format!("G {name} ");
        r.log.iter().find_map(|l| l.strip_prefix(&key)).map_or(0, |n| n.trim().parse().unwrap())
    };
    // the analysed lattice has the members of the emitted parts, one for one
    assert_eq!(g("arch"), role(&r, "arch"));
    assert_eq!(g("hanger"), role(&r, "hanger"));
    assert_eq!(g("wind_brace"), role(&r, "wind_brace"));
    assert!(num(&r, "members") as usize >= g("arch") + g("hanger"));
}

#[test]
fn every_long_span_recipe_analyses_a_held_model() {
    for (name, call) in [
        ("stadium_roof", "stadium_roof{"),
        ("hangar_space_frame", "space_frame{"),
        ("space_frame_hall", "space_frame{"),
        ("truss_footbridge", "bridge{"),
        ("cable_stayed_footbridge", "bridge{"),
    ] {
        let src = recipe(name).unwrap().replacen(call, &format!("local _g, info = {call}"), 1);
        let r = ok(&format!("{src}
print('K free ' .. info.check.free_ends)
print('K strength ' .. (info.check.strength_ok and 1 or 0))"));
        assert_eq!(num(&r, "free"), 0.0, "{name}: {:?}", r.log);
        assert_eq!(num(&r, "strength"), 1.0, "{name}: {:?}", r.log);
    }
}

#[test]
fn a_given_catalogue_section_is_checked_as_given() {
    let r = probe("bridge{kind = 'girder', span = 30, bays = 3, width = 4, girder = 'IPE 200', size = true}");
    assert_eq!(num(&r, "ok"), 0.0, "a light rolled beam cannot span 10 m under crowd load: {:?}", r.log);
    assert!(num(&r, "util") > 0.95 || num(&r, "defl") > num(&r, "limit"), "{:?}", r.log);
}

#[test]
fn many_checks_in_one_script_hit_the_analysis_budget_not_the_sandbox() {
    let t = std::time::Instant::now();
    let e = run("for i = 1, 200 do bridge{kind = 'truss', span = 60, bays = 20, depth = 4, width = 4, name = 'b' .. i} end").expect_err("a script cannot run unbounded checks");
    assert!(t.elapsed().as_secs() < 150, "{:?}", t.elapsed());
    assert!(!e.message.is_empty());
}

#[test]
fn rod_joints_have_gusset_plates_and_bolts_sized_by_the_force() {
    let r = ok(&format!("{H10}\naudit{{strict = true}}"));
    let ends = 2 * role(&r, "hanger");
    assert!(role(&r, "plate") >= ends, "a gusset plate on each end of every hanger");
    assert!(role(&r, "bolt") >= 2 * role(&r, "plate").min(ends), "at least two bolts on each plate: {}", role(&r, "bolt"));
    assert!(r.log.iter().any(|l| l.starts_with("bridge check:")), "{:?}", r.log);
    let heavy = ok("bridge{kind = 'arch', span = 90, rise = 15, width = 4.5, bays = 30, deck_z = 6, rules = {live_deck = 10}}");
    assert!(role(&heavy, "bolt") >= role(&r, "bolt"), "more load never needs fewer bolts");
}

#[test]
fn zz_table_of_bridges() {
    let mut out = String::new();
    for call in [
        "kind='truss',span=36,width=4,depth=3,bays=9,deck_z=4,piers=2,ramp_slope=0.1",
        "kind='girder',span=60,bays=12,width=5,piers=3,deck_z=7",
        "kind='girder',span=60,bays=12,width=5,piers=2,deck_z=7",
        "kind='girder',span=60,bays=12,width=4,piers=1,deck_z=6",
        "kind='girder',span=50,bays=5,width=4,piers=1,deck_z=7",
        "kind='truss',span=120,bays=24,width=4,depth=3,piers=1,deck_z=8",
        "kind='truss',span=120,bays=24,width=4,depth=3,piers=2,deck_z=8",
        "kind='girder',span=200,bays=40,width=12,piers=3,deck_z=8,deck=0.2,rules={soil=50,live_deck=10}",
        "kind='truss',span=60,bays=12,width=4,piers=1,deck_z=7",
        "kind='truss',span=60,bays=12,width=4,piers=2,deck_z=7",
        "kind='truss',span=60,bays=12,width=4,deck_z=7",
    ] {
        let r = ok(&format!("local g, info = bridge{{{call}}}\n{PROBE}{PARTS}{SAID}"));
        out += &format!("BRIDGE {call}\n");
        for l in r.log.iter().filter(|l| l.starts_with("K ") || l.starts_with("P pier") || l.starts_with("P main") || (l.starts_with("W ") && l.contains("(ratio"))) {
            out += &format!("  {l}\n");
        }
    }
    panic!("table\n{out}");
}
