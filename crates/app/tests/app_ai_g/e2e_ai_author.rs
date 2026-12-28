// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Ten unlike things built from nothing with the family tools, written the way an agent writes
//! them, then changed twice. Volumes are worked out by hand, in litres.

use ddc_app::ai::headless::LiveProject;
use serde_json::{json, Value as J};

fn call(s: &mut LiveProject, tool: &str, args: J) -> String {
    let o = s.invoke(tool, &args);
    assert!(!o.is_error, "{tool}: {}", o.text);
    o.text
}

fn refused(s: &mut LiveProject, tool: &str, args: J) -> String {
    let o = s.invoke(tool, &args);
    assert!(o.is_error, "{tool} was accepted: {}", o.text);
    o.text
}

fn family(name: &str, host: &str, params: &[(&str, &str, &str)], forms: J) -> J {
    let params: Vec<J> = params.iter().map(|(n, t, d)| json!({"name": n, "type": t, "default": d})).collect();
    json!({"name": name, "category": if host == "wall" { "door" } else { "generic" }, "host": host, "unit": "mm",
        "params": params, "forms": forms})
}

/// Defines the family, types it and places one.
fn build(fam: J) -> LiveProject {
    let mut s = LiveProject::open(None).unwrap();
    let (name, host) = (fam["name"].as_str().unwrap().to_string(), fam["host"].clone());
    call(&mut s, "define_family", json!({"title": name, "family": fam}));
    call(&mut s, "create_type", json!({"title": "t", "cat": "comp", "name": "T", "fields": {"family": name}}));
    let mut item = json!({"type": "T", "at": [0, 0]});
    if host == "wall" {
        let o = call(&mut s, "create_elements", json!({"title": "w", "cat": "wall", "items": [{"a": [0, 0], "b": [5, 0]}]}));
        let v: J = serde_json::from_str(&o).unwrap();
        item = json!({"type": "T", "host": v["created"][0], "at": [2.5, 0]});
    }
    call(&mut s, "create_elements", json!({"title": "p", "cat": "comp", "items": [item]}));
    s
}

fn is_litres(s: &mut LiveProject, want: f64) {
    let o = call(s, "quantities", json!({"target": "category=comp", "group_by": "type"}));
    let v: J = serde_json::from_str(&o).unwrap();
    let got = v["groups"][0]["volume"].as_f64().unwrap() * 1000.0;
    assert!((got - want).abs() <= (want * 0.01).max(0.002), "{got} litres, not {want}");
    assert_eq!(v["not_measured"], 0, "{o}");
}

fn change(s: &mut LiveProject, set: J, want: f64) {
    call(s, "update_elements", json!({"title": "u", "target": {"filter": "category=comp"}, "set": set}));
    is_litres(s, want);
}

/// A change that would turn a body inside out is refused and nothing moves.
fn stays(s: &mut LiveProject, set: J, body: &str, litres: f64) {
    let o = refused(s, "update_elements", json!({"title": "u", "target": {"filter": "category=comp"}, "set": set}));
    assert!(o.contains("invalid_args") && o.contains(body) && o.contains("inside out"), "{o}");
    is_litres(s, litres);
}

#[test]
fn a_double_door_with_raised_panels_and_a_lever() {
    let x = "-Width/2+Stile";
    let mut s = build(family("Door set", "wall", &[("Width", "length", "1600mm"), ("Height", "length", "2100mm"), ("Stile", "length", "100mm")], json!([
        {"name": "Opening", "void": true, "cuts": ["host"], "extrude": {"rect": ["-Width/2", -500, "Width/2", 500]}, "z": [0, "Height"]},
        {"name": "Leaf", "extrude": {"rect": ["-Width/2", 0, 0, 44]}, "z": [0, "Height"], "pattern": "array(2, Width/2, 0, 0)"},
        {"name": "Sink", "void": true, "inside": "Leaf", "extrude": {"rect": [x, 0, "-Stile", 10]}, "z": ["Stile", "Height-Stile"], "pattern": "array(2, Width/2, 0, 0)"},
        {"name": "Raised", "extrude": {"rect": [format!("{x}+40mm"), 0, "-Stile-40mm", 10]}, "z": ["Stile+40mm", "Height-Stile-40mm"], "pattern": "array(2, Width/2, 0, 0)"},
        {"name": "Lever", "sweep": {"circle": [0, 0, 9]}, "path": [-60, -10, 1050, -60, -55, 1050, -180, -55, 1050]}])));
    is_litres(&mut s, 144.010);
    change(&mut s, json!({"Width": "1200mm"}), 107.370);
    change(&mut s, json!({"Height": "2400mm"}), 122.730);
    stays(&mut s, json!({"Width": "300mm"}), "Sink", 122.730);
}

#[test]
fn a_spiral_stair_with_a_rail() {
    let mut s = build(family("Turned stair", "none", &[("R", "length", "1100mm"), ("H", "length", "3000mm"), ("N", "int", "16"), ("Rh", "length", "900mm")], json!([
        {"name": "Pole", "extrude": {"circle": [0, 0, 80]}, "z": [0, "H+Rh"]},
        {"name": "Tread", "extrude": {"poly": [80, 0, "R", 0, "R*cos(360deg/N)", "R*sin(360deg/N)", "80mm*cos(360deg/N)", "80mm*sin(360deg/N)"]},
            "z": ["H/N-40mm", "H/N"], "pattern": "each(i, N) turn(i*360deg/N, 0, 0) move(0, 0, i*H/N)"},
        {"name": "Rail", "sweep": {"circle": [0, 0, 21]}, "coil": ["R", "H", 1], "z": ["Rh", "H+Rh"]},
        {"name": "Baluster", "extrude": {"circle": ["R-30mm", 0, 12]}, "z": ["H/N", "H/N+Rh"], "pattern": "each(i, N) turn(i*360deg/N, 0, 0) move(0, 0, i*H/N)"}])));
    is_litres(&mut s, 242.758);
    change(&mut s, json!({"N": 24}), 248.152);
    change(&mut s, json!({"H": "4000mm"}), 268.878);
    // the post is wider than the flight: the tread would be mirrored
    stays(&mut s, json!({"R": "50mm"}), "Tread (R)", 268.878);
}

#[test]
fn a_flange_with_a_bolt_circle() {
    let mut s = build(family("Bolted ring", "none", &[("D", "length", "165mm"), ("K", "length", "125mm"), ("N", "int", "4")], json!([
        {"name": "Disc", "extrude": {"ring": [0, 0, "D/2", 30]}, "z": [0, 20]},
        {"name": "Bolts", "void": true, "extrude": {"circle": ["K/2", 0, 9]}, "z": [0, 20], "pattern": {"polar": ["N", 0, 0]}}])));
    is_litres(&mut s, 0.3507);
    change(&mut s, json!({"D": "200mm", "K": "160mm"}), 0.5514);
    change(&mut s, json!({"N": 8}), 0.5310);
}

#[test]
fn a_gusset_node() {
    let mut s = build(family("Node plate", "none", &[("W", "length", "400mm"), ("t", "length", "12mm"), ("Ang", "angle", "45deg")], json!([
        {"name": "Plate", "extrude": {"poly": ["-W/2", 0, "W/2", 0, "W/2", 300, "-W/2", 300]}, "dir": "y", "z": [0, "t"]},
        {"name": "Chord", "extrude": {"rect": ["-W", -40, "W", 40]}, "z": [-40, 40]},
        {"name": "Diagonal", "extrude": {"rect": [0, -30, "W", 30]}, "z": ["t", "t+8mm"], "turn": ["Ang", 0, 0]},
        {"name": "Holes", "void": true, "inside": "Plate", "extrude": {"circle": [60, 40, 9]}, "dir": "y", "z": [0, "t"], "pattern": "array(3, 40mm, 0, 40mm)"}])));
    is_litres(&mut s, 6.743);
    change(&mut s, json!({"t": "20mm"}), 7.697);
    change(&mut s, json!({"W": "500mm"}), 9.625);
}

#[test]
fn a_kitchen_base_unit() {
    let fw = "Width/Doors-50mm";
    let mut s = build(family("Base unit", "none", &[("Width", "length", "900mm"), ("Height", "length", "870mm"), ("Doors", "int", "2"), ("Shelves", "int", "1")], json!([
        {"name": "Side", "extrude": {"rect": [0, 0, 18, 580]}, "z": [100, "Height"], "pattern": "array(2, Width-18mm, 0, 0)"},
        {"name": "Bottom", "extrude": {"rect": [18, 0, "Width-18mm", 580]}, "z": [100, 118]},
        {"name": "Shelf", "extrude": {"rect": [18, 20, "Width-18mm", 580]}, "z": ["100mm+(Height-100mm)/(Shelves+1)", "118mm+(Height-100mm)/(Shelves+1)"],
            "pattern": {"array": ["Shelves", 0, 0, "(Height-100mm)/(Shelves+1)"]}},
        {"name": "Back", "extrude": {"rect": [18, 576, "Width-18mm", 580]}, "z": [100, "Height"]},
        {"name": "Front", "extrude": {"rect": [1.5, -18, "Width/Doors-1.5mm", 0]}, "z": [103, "Height-3mm"], "pattern": "array(Doors, Width/Doors, 0, 0)"},
        {"name": "Handle", "sweep": {"circle": [0, 0, 6]}, "path": [fw, -18, 600, fw, -48, 600, fw, -48, 760, fw, -18, 760], "pattern": "array(Doors, Width/Doors, 0, 0)"}])));
    is_litres(&mut s, 48.812);
    change(&mut s, json!({"Doors": 3}), 48.796);
    change(&mut s, json!({"Shelves": 3}), 66.213);
    stays(&mut s, json!({"Height": "90mm"}), "Side", 66.213);
}

#[test]
fn a_curved_roof_light() {
    let mut s = build(family("Vault light", "none", &[("Len", "length", "2400mm"), ("Bars", "int", "4")], json!([
        {"name": "Glass", "extrude": {"poly": [[-600, 0], {"arc": [-180, 0, 0]}, [600, 0], [590, 0], {"arc": [180, 0, 0]}, [-590, 0]]}, "dir": "y", "z": [0, "Len"]},
        {"name": "Rib", "sweep": {"rect": [-15, -15, 15, 15]}, "path": [-600, 0, 0, 0, 0, 400, 600, 0, 0], "curve": "arc", "pattern": "array(Bars, 0, Len/(Bars-1), 0)"},
        {"name": "Kerb", "extrude": {"frame": [-660, 0, 660, "Len", 60]}, "z": [-100, 0]}])));
    is_litres(&mut s, 93.566);
    change(&mut s, json!({"Bars": 7}), 97.694);
    change(&mut s, json!({"Len": "3000mm"}), 116.109);
}

#[test]
fn a_bench_with_a_curved_back() {
    let mut s = build(family("Slat bench", "none", &[("Len", "length", "1800mm"), ("N", "int", "7")], json!([
        {"name": "Seat", "extrude": {"rect": ["-Len/2", -30, "Len/2", 30]}, "z": [430, 460], "pattern": {"array": ["N", 0, 72, 0]}},
        {"name": "Leg", "extrude": {"rect": ["-Len/2+100mm", 0, "-Len/2+160mm", "(N-1)*72mm"]}, "z": [0, 430], "pattern": "array(2, Len-260mm, 0, 0)"},
        {"name": "Back", "sweep": {"rect": [-30, -12, 30, 12]}, "path": [["-Len/2", 500, 600], [0, 560, 600], ["Len/2", 500, 600]], "curve": "arc"}])));
    is_litres(&mut s, 47.571);
    change(&mut s, json!({"N": 10}), 68.437);
    change(&mut s, json!({"Len": "2400mm"}), 80.099);
}

#[test]
fn a_louvre_panel() {
    let mut fam = family("Blade panel", "none", &[("H", "length", "1200mm"), ("Pitch", "length", "75mm"), ("Tilt", "angle", "40deg")], json!([
        {"name": "Surround", "extrude": {"frame": [-450, 0, 450, "H", 40]}, "dir": "y", "z": [0, 80]},
        {"name": "Blade", "extrude": {"rect": [-4, -40, 4, 40]}, "dir": "x", "z": [-410, 410], "turn": ["Tilt", 40, "40mm+Pitch/2", "x"],
            "pattern": {"array": ["n", 0, 0, "Pitch"]}}]));
    fam["params"].as_array_mut().unwrap().push(json!({"name": "n", "type": "int", "formula": "floor((H-80mm)/Pitch)"}));
    let mut s = build(fam);
    is_litres(&mut s, 20.275);
    change(&mut s, json!({"H": "2000mm"}), 31.168);
    change(&mut s, json!({"Pitch": "100mm"}), 28.019);
}

#[test]
fn a_street_lamp() {
    let mut s = build(family("Post light", "none", &[("H", "length", "5000mm"), ("Reach", "length", "900mm")], json!([
        {"name": "Base", "extrude": {"circle": [0, 0, 150]}, "z": [0, 20]},
        {"name": "Anchor", "void": true, "inside": "Base", "extrude": {"circle": [115, 0, 11]}, "z": [0, 20], "pattern": "polar(4, 0, 0)"},
        {"name": "Pole", "loft": [{"circle": [0, 0, 80]}, {"circle": [0, 0, 45]}], "z": [20, "H"]},
        {"name": "Arm", "sweep": {"circle": [0, 0, 30]}, "path": [0, 0, "H", 0, 0, "H+300mm", "Reach", 0, "H+300mm"]},
        {"name": "Head", "revolve": {"poly": [0, 0, 180, 0, 60, 120, 0, 120]}, "axis": ["Reach", 0, "H+280mm", 0, 0, 1]}])));
    is_litres(&mut s, 73.37);
    change(&mut s, json!({"H": "7000mm"}), 98.55);
    change(&mut s, json!({"Reach": "1500mm"}), 100.25);
}

#[test]
fn a_hand_wheel() {
    let mut s = build(family("Spoked wheel", "none", &[("D", "length", "300mm"), ("Spokes", "int", "5")], json!([
        {"name": "Rim", "revolve": {"circle": ["D/2", 0, 12]}},
        {"name": "Boss", "extrude": {"ring": [0, 0, 25, 9]}, "z": [-20, 20]},
        {"name": "Spoke", "extrude": {"circle": [0, 0, 8]}, "dir": "x", "z": [25, "D/2"], "pattern": {"polar": ["Spokes", 0, 0]}}])));
    is_litres(&mut s, 0.6204);
    change(&mut s, json!({"Spokes": 8}), 0.6958);
    change(&mut s, json!({"D": "500mm"}), 1.1409);
}

#[test]
fn counts_and_factors_of_a_form_need_no_unit_and_a_flat_outline_is_said_back() {
    let mut s = LiveProject::open(None).unwrap();
    let o = call(&mut s, "define_family", json!({"title": "a", "family": family("Tapered rod", "none", &[], json!([
        {"name": "Rod", "sweep": [{"circle": [0, 0, 9]}, {"circle": [0, 0, 5]}], "path": [0, 0, 0, 0, 0, 500], "at": [0, 1], "scale": [1, 0.5]},
        {"name": "Vase", "loft": [{"circle": [100, 0, 40]}, {"circle": [100, 0, 30]}, {"circle": [100, 0, 35]}], "z": [0, 100, 200], "smooth": 2}]))}));
    assert!(o.contains("a flat list read as 2 points [x, y, z]"), "{o}");
}

#[test]
fn a_refused_definition_says_what_was_expected() {
    let mut s = LiveProject::open(None).unwrap();
    let bad = family("Short", "none", &[], json!([{"name": "A", "extrude": {"poly": [0, 0, 10, 0, 10]}, "z": [0, 10]}]));
    let o = refused(&mut s, "define_family", json!({"title": "a", "family": bad}));
    assert!(o.contains("invalid_args") && o.contains("expected a point [x, y]"), "{o}");
    assert!(!o.contains("Look the elements up"), "{o}");
    let o = refused(&mut s, "create_type", json!({"title": "t", "cat": "comp", "name": "T", "fields": {"family": "Short"}}));
    assert!(o.contains("define_family refused") && !o.contains("library"), "{o}");
    let o = refused(&mut s, "create_type", json!({"title": "t", "cat": "door", "name": "T", "fields": {"family": "Short"}}));
    assert!(o.contains("placed as cat"), "{o}");
}

#[test]
fn a_new_type_that_turns_a_body_over_or_leaves_nothing_is_refused() {
    let mut s = LiveProject::open(None).unwrap();
    let fam = family("Frame block", "none", &[("W", "length", "400mm"), ("Rise", "length", "50mm"), ("Off", "length", "300mm")], json!([
        {"name": "Plate", "extrude": {"rect": [100, 0, "W-100mm", 100]}, "z": [0, 10]},
        {"name": "Wedge", "extrude": {"poly": [[0, 200], [100, 200], [100, "200mm+Rise"]]}, "z": [0, 10]},
        {"name": "Tab", "extrude": {"rect": [0, "Off", 50, "Off+50mm"]}, "z": [0, 10]}]));
    call(&mut s, "define_family", json!({"title": "a", "family": fam}));
    let typed = |name: &str, fam: &str, values: J| json!({"title": "t", "cat": "comp", "name": name, "fields": {"family": fam, "values": values}});
    let o = refused(&mut s, "create_type", typed("Narrow", "Frame block", json!({"W": "150mm"})));
    assert!(o.contains("Plate") && o.contains("inside out"), "{o}");
    let o = refused(&mut s, "create_type", typed("Back", "Frame block", json!({"W": "50mm"})));
    assert!(o.contains("inside out"), "{o}");
    // small but the right way round
    call(&mut s, "create_type", typed("Slim", "Frame block", json!({"W": "201mm"})));
    // a negative offset or slope is a value like any other
    call(&mut s, "create_type", typed("Below", "Frame block", json!({"Off": "-300mm", "Rise": "-50mm"})));
    let bored = family("Bored block", "none", &[("Hole", "length", "40mm")], json!([
        {"name": "Block", "extrude": {"rect": [-50, -50, 50, 50]}, "z": [0, 10]},
        {"name": "Bore", "void": true, "extrude": {"rect": ["-Hole/2", "-Hole/2", "Hole/2", "Hole/2"]}, "z": [0, 10]}]));
    call(&mut s, "define_family", json!({"title": "b", "family": bored}));
    let o = refused(&mut s, "create_type", typed("Gone", "Bored block", json!({"Hole": "100mm"})));
    assert!(o.contains("leave nothing"), "{o}");
    // a refused redefinition leaves the family usable
    let bad = family("Bored block", "none", &[], json!([{"name": "A", "extrude": {"poly": [0, 0, 10, 0, 10]}, "z": [0, 10]}]));
    refused(&mut s, "define_family", json!({"title": "c", "family": bad}));
    call(&mut s, "create_type", typed("Again", "Bored block", json!({})));
}

/// What the answer of `define_family` measured.
fn facts_of(s: &mut LiveProject, fam: J) -> J {
    let o = call(s, "define_family", json!({"title": "f", "family": fam}));
    let v: J = serde_json::from_str(&o).unwrap();
    assert!(v["facts"].is_object(), "{o}");
    v["facts"].clone()
}

#[test]
fn outlines_by_name_mean_one_thing_and_the_answer_tells_every_size() {
    let fam = family("Named outlines", "none", &[("W", "length", "1350mm"), ("D", "length", "450mm"), ("Dia", "length", "300mm")], json!([
        {"name": "Board", "extrude": {"rect": {"x": 0, "y": 0, "width": "W", "depth": "D"}}, "z": [0, 40]},
        {"name": "Post", "extrude": {"circle": {"cx": "W/2", "cy": "D/2", "diameter": "Dia"}}, "z": [40, 1040]},
        {"name": "Cap", "extrude": {"rect": {"cx": "W/2", "cy": "D/2", "width": 400, "depth": 400}}, "z": [1040, 1060]}]));
    let f = facts_of(&mut LiveProject::open(None).unwrap(), fam.clone());
    assert_eq!(f["types"][0]["size"], json!([1350, 450, 1060]), "{f}");
    let sizes: Vec<J> = f["parts"]["rows"].as_array().unwrap().iter().map(|r| r[2].clone()).collect();
    assert_eq!(sizes, [json!([1350, 450, 40]), json!([300, 300, 1000]), json!([400, 400, 20])], "{f}");
    let mut s = build(fam);
    is_litres(&mut s, 98.186);
    change(&mut s, json!({"Dia": "200mm"}), 58.916);
}

#[test]
fn a_cut_that_takes_nothing_and_a_loose_part_are_told_at_once() {
    let fam = family("Loose ends", "none", &[("W", "length", "600mm")], json!([
        {"name": "Board", "extrude": {"rect": [0, 0, "W", 300]}, "z": [0, 40]},
        {"name": "Knob", "extrude": {"circle": {"x": 100, "y": 100, "radius": 20}}, "z": [200, 240]},
        {"name": "Drain", "void": true, "extrude": {"circle": {"x": 300, "y": 150, "radius": 20}}, "z": [100, 140]}]));
    let check = facts_of(&mut LiveProject::open(None).unwrap(), fam)["check"].to_string();
    assert!(check.contains("Knob floats") && check.contains("Drain takes nothing"), "{check}");
}

#[test]
fn usual_spellings_of_category_and_host_are_read_and_a_refusal_lists_the_choices() {
    let mut s = LiveProject::open(None).unwrap();
    let mut fam = family("Spelled", "none", &[("W", "length", "100mm")], json!([{"name": "B", "extrude": {"rect": [0, 0, "W", "W"]}, "z": [0, "W"]}]));
    fam["category"] = json!("Pipe Fitting");
    fam["host"] = json!("wall mounted");
    let o = call(&mut s, "define_family", json!({"title": "s", "family": fam}));
    assert!(o.contains("read as pipe_fitting") && o.contains("read as wall"), "{o}");
    fam["name"] = json!("Unspelled");
    fam["category"] = json!("cable tray");
    fam["host"] = json!("window");
    let o = refused(&mut s, "define_family", json!({"title": "s", "family": fam}));
    assert!(o.contains("pipe_fitting") && o.contains("generic") && o.contains("ceiling") && o.contains("host wall"), "{o}");
    let by_size = family("Sized", "none", &[("W", "length", "100mm")], json!([{"name": "B", "extrude": {"rect": {"width": "W", "depth": "W"}}, "z": [0, "W"]}]));
    let o = refused(&mut s, "define_family", json!({"title": "s", "family": by_size}));
    assert!(o.contains("two opposite corners") && o.contains("cx, cy, width, depth"), "{o}");
}

#[test]
fn a_size_by_name_below_zero_is_refused_not_flipped() {
    let mut s = LiveProject::open(None).unwrap();
    for rect in [
        json!({"cx": 0, "cy": 0, "width": -400, "depth": 300}),
        json!({"x": 0, "y": 0, "width": "-400mm", "depth": 300}),
        json!({"x": 0, "y": 0, "width": "W - 1000mm", "depth": 300}),
    ] {
        let fam = family("Below zero", "none", &[("W", "length", "600mm")], json!([{"name": "B", "extrude": {"rect": rect}, "z": [0, 40]}]));
        let o = refused(&mut s, "define_family", json!({"title": "s", "family": fam}));
        assert!(o.contains("must be positive") && o.contains("width"), "{rect}: {o}");
    }
    let mut fam = family("Outer", "none", &[("W", "length", "600mm")], json!([{"name": "B", "extrude": {"rect": [0, 0, "W", "W"]}, "z": [0, 40]}]));
    fam["families"] = json!([family("Inner", "none", &[("W", "length", "600mm")], json!([
        {"name": "C", "extrude": {"rect": {"x": 0, "y": 0, "width": "W - 1000mm", "depth": 300}}, "z": [0, 40]}]))]);
    fam["nests"] = json!([{"name": "In", "family": "Inner", "at": [0, 0, 40]}]);
    let o = refused(&mut s, "define_family", json!({"title": "s", "family": fam}));
    assert!(o.contains("must be positive") && o.contains("/families/0"), "{o}");
}

#[test]
fn copies_of_unequal_size_are_not_told_as_one() {
    let fam = family("Stepped posts", "none", &[("W", "length", "100mm")], json!([
        {"name": "Post", "extrude": {"rect": [0, 0, "W", "W"]}, "z": [0, "(i + 1) * W"], "pattern": "each(i, 3) move(i * 2 * W, 0, 0)"}]));
    let f = facts_of(&mut LiveProject::open(None).unwrap(), fam);
    assert_eq!(f["parts"]["rows"][0][2], json!({"least": [100, 100, 100], "most": [100, 100, 300]}), "{f}");
}

/// Defines and places one; gives the reference of the instance.
fn placed(s: &mut LiveProject, fam: J) -> String {
    let name = fam["name"].as_str().unwrap().to_string();
    call(s, "define_family", json!({"title": name, "family": fam}));
    call(s, "create_type", json!({"title": "t", "cat": "comp", "name": "T", "fields": {"family": name}}));
    let o = call(s, "create_elements", json!({"title": "p", "cat": "comp", "items": [{"type": "T", "at": [0, 0]}]}));
    serde_json::from_str::<J>(&o).unwrap()["created"][0].as_str().unwrap().to_string()
}

fn two_materials() -> J {
    family("Two stuffs", "none", &[("W", "length", "200mm")], json!([
        {"name": "Plate", "extrude": {"rect": [0, 0, "W", "W"]}, "z": [0, 100], "material": "Steel"},
        {"name": "Slot", "void": true, "cuts": ["Plate"], "extrude": {"rect": [0, 0, "W/2", "W"]}, "z": [0, 100]},
        {"name": "Peg", "extrude": {"rect": [1000, 0, 1100, 100]}, "z": [0, 100], "material": "Oak"}]))
}

#[test]
fn a_volume_is_the_bodies_not_the_box_around_them() {
    let mut s = LiveProject::open(None).unwrap();
    let id = placed(&mut s, two_materials());
    let o = call(&mut s, "measure", json!({"kind": "volume", "a": id}));
    let v: J = serde_json::from_str(&o).unwrap();
    assert!((v["value"].as_f64().unwrap() - 0.003).abs() < 1e-4 && v["source"] == "exact", "{o}");
}

#[test]
fn quantities_by_material_name_the_materials_of_a_family() {
    let mut s = LiveProject::open(None).unwrap();
    placed(&mut s, two_materials());
    let o = call(&mut s, "quantities", json!({"target": "category=comp", "group_by": "material"}));
    let v: J = serde_json::from_str(&o).unwrap();
    let of = |name: &str| v["groups"].as_array().unwrap().iter().find(|g| g["key"] == name).and_then(|g| g["volume"].as_f64());
    assert!((of("Steel").unwrap() - 0.002).abs() < 1e-4, "{o}");
    assert!((of("Oak").unwrap() - 0.001).abs() < 1e-4, "{o}");
}

#[test]
fn a_part_buried_in_its_wall_or_past_its_end_is_told() {
    let mut fam = family("Panel on a wall", "wall", &[("W", "length", "400mm")], json!([
        {"name": "Body", "extrude": {"rect": [0, 30, "W", 130]}, "z": [200, 600]}]));
    fam["category"] = json!("equipment");
    let mut s = LiveProject::open(None).unwrap();
    call(&mut s, "define_family", json!({"title": "f", "family": fam}));
    call(&mut s, "create_type", json!({"title": "t", "cat": "comp", "name": "T", "fields": {"family": "Panel on a wall"}}));
    let o = call(&mut s, "create_elements", json!({"title": "w", "cat": "wall", "items": [{"a": [0, 0], "b": [5, 0]}]}));
    let wall = serde_json::from_str::<J>(&o).unwrap()["created"][0].clone();
    let mut put = |at: J| call(&mut s, "create_elements", json!({"title": "p", "cat": "comp", "items": [{"type": "T", "host": wall, "at": at}]}));
    let buried = put(json!([1, 0]));
    assert!(buried.contains("inside the wall") && buried.contains("offset left of the centreline"), "{buried}");
    let past = put(json!([4.9, 0.6]));
    assert!(past.contains("passes the end of the wall by 300 mm"), "{past}");
    let clear = put(json!([2, 0.6]));
    assert!(!clear.contains("warnings"), "{clear}");
}

const HINGED: &str = "ddcf 4\nfamily Hinged\ncategory casework\nhost none\nparam W length type 600mm\n\
extrude Carcass rect(0, 0, W, 500mm) z(0, 700mm) mat(\"Oak\")\nextrude Leaf rect(0, -20mm, W, 0) z(0, 700mm) mat(\"Oak\")\n\
joint LeftDoor hinge moves(Leaf) at(0, 0, 0) dir(z) range(0deg, 90deg)\n";

#[test]
fn header_lines_are_not_demanded_for_placing_and_a_placed_door_opens() {
    let mut s = LiveProject::open(None).unwrap();
    let o = call(&mut s, "load_family", json!({"title": "l", "def": HINGED, "place": {"at": [0, 0]}}));
    let id = serde_json::from_str::<J>(&o).unwrap()["created"][0].clone();
    let set = |v: J| json!({"title": "o", "target": {"refs": [id]}, "set": v});
    call(&mut s, "update_elements", set(json!({"joint:LeftDoor": "45deg"})));
    let o = refused(&mut s, "update_elements", set(json!({"joint:NoSuch": "45deg"})));
    assert!(o.contains("unknown joint"), "{o}");
}

#[test]
fn a_refusal_says_what_to_write() {
    let mut s = LiveProject::open(None).unwrap();
    let text = "family Legs\ncategory furniture\nhost none\nparam R length type 300mm\nparam C length type R - 50mm\n\
extrude B rect(0, 0, C, C) z(0, R)\n";
    let o = refused(&mut s, "load_family", json!({"title": "l", "def": text}));
    assert!(o.contains("a formula starts with `=`") && !o.contains("chars cut"), "{o}");
    let fam = family("Named stuff", "none", &[("W", "length", "100mm")], json!([
        {"name": "B", "extrude": {"rect": [0, 0, "W", "W"]}, "z": [0, "W"], "mat": "Steel"}]));
    let o = refused(&mut s, "define_family", json!({"title": "n", "family": fam}));
    assert!(o.contains("material") && o.contains("in place of"), "{o}");
    let o = call(&mut s, "create_elements", json!({"title": "r", "cat": "roof", "items": [{"ring": [[0, 0], [4, 0], [4, 4], [0, 4]]}]}));
    let roof = serde_json::from_str::<J>(&o).unwrap()["created"][0].clone();
    let o = call(&mut s, "create_elements", json!({"title": "c", "cat": "column", "items": [{"at": [9, 9]}]}));
    let column = serde_json::from_str::<J>(&o).unwrap()["created"][0].clone();
    placed(&mut s, two_materials());
    let on = |host: &J, at: [i32; 2]| json!({"title": "h", "cat": "comp", "items": [{"type": "T", "host": host, "at": at}]});
    call(&mut s, "create_elements", on(&roof, [1, 1]));
    let o = refused(&mut s, "create_elements", on(&column, [9, 9]));
    assert!(o.contains("leave host out") && o.contains("invalid_args"), "{o}");
    let o = call(&mut s, "family_reference", json!({}));
    assert!(o.contains("limit Width") && o.contains("kind generic") && o.contains("offset left of the centreline"), "{o}");
}
