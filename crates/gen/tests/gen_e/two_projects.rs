// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Measures two pinned projects; it always fails so that the log keeps what it prints.
use ddc_gen::project::{build_project, check_project, fire, nav, parse_spec, PStorey, RoomKind};
use serde_json::json;
use std::collections::BTreeMap;

fn mid(p: &[(f64, f64)]) -> (f64, f64) {
    let n = p.len() as f64;
    (p.iter().map(|q| q.0).sum::<f64>() / n, p.iter().map(|q| q.1).sum::<f64>() / n)
}
fn shut(st: &PStorey, was: &PStorey, k: usize) -> (Vec<String>, f64) {
    let d = nav::exit_distances(st, k);
    let cut = d.iter().zip(&was.rooms).filter(|(d, m)| d.is_none() && !matches!(m.kind, RoomKind::Stair | RoomKind::Lift));
    (cut.map(|(_, m)| format!("{}:{:?}", m.number, m.kind)).collect(), d.iter().flatten().fold(0.0, |a: f64, &b| a.max(b)))
}

#[test]
fn measure_two_projects() {
    let school = serde_json::from_str(include_str!("../data/school.json")).unwrap();
    for (name, v) in [("data_school", school), ("section_5", json!({"typology": "apartment_section", "floors": 5}))] {
        let s = parse_spec(&v).unwrap();
        let p = build_project(&s).unwrap();
        for id in ["egress.max_travel", "egress.dead_end", "egress.exit_separation", "egress.door_per_person", "egress.stair_per_person", "egress.single_exit_people"] {
            println!("PX {name} rule {id} {}", s.rules.get(id));
        }
        println!("PX {name} copies {} footprint {:?} apartments {}", p.copies, p.footprint, p.apartments);
        println!("PX {name} missing {:?}", fire::exits_missing(&s, &p));
        println!("PX {name} head {:?}", p.fire.head_issues);
        for f in nav::check(&s, &p) {
            println!("PX {name} finding {}", f.line());
        }
        let g = check_project(&s, &p);
        println!("PX {name} failures {:?}", g.failures);
        for w in &g.warnings {
            println!("PX {name} warning {w}");
        }
        println!("PX {name} not_met {}", ddc_gen::project::brief::check(&s, &p).report["not_met"]);
        for (k, (st, f)) in p.storeys.iter().zip(fire::measure(&s, &p)).enumerate() {
            let l = &st.layout;
            println!("PX {name} s{k} fire {f:?}");
            let mut by: BTreeMap<String, (usize, f64, f64)> = BTreeMap::new();
            for (r, m) in l.rooms.iter().zip(&st.rooms) {
                let e = by.entry(format!("{:?}", m.kind)).or_default();
                e.0 += 1;
                e.1 += nav::area(&r.polygon);
                e.2 += m.asked.unwrap_or(0.0);
                println!("PX {name} s{k} room {} {} {:?} {:.2} asked {:?} at {:.2?}", m.number, r.name, m.kind, nav::area(&r.polygon), m.asked, mid(&r.polygon));
            }
            println!("PX {name} s{k} kinds {by:.2?}");
            println!("PX {name} s{k} slab {:.2} {:.2?}", nav::area(&l.slab), l.slab);
            println!("PX {name} s{k} shut {:?}", shut(st, st, k));
            for i in (0..st.rooms.len()).filter(|&i| st.rooms[i].kind == RoomKind::Stair) {
                let c = mid(&l.rooms[i].polygon);
                let near: Vec<usize> = (0..st.rooms.len())
                    .filter(|&j| st.rooms[j].kind == RoomKind::Stair)
                    .filter(|&j| {
                        let o = mid(&l.rooms[j].polygon);
                        (c.0 - o.0).hypot(c.1 - o.1) < 10.0
                    })
                    .collect();
                let mut lost = st.clone();
                for &j in &near {
                    lost.rooms[j].kind = RoomKind::Technical;
                }
                let names: Vec<&str> = near.iter().map(|&j| st.rooms[j].number.as_str()).collect();
                println!("PX {name} s{k} lose {names:?} at {c:.2?}: shut in, farthest {:?}", shut(&lost, st, k));
            }
            for x in &l.stairs {
                println!("PX {name} s{k} stair {x:?}");
            }
            for o in &l.openings {
                let at = fire::centre(l, o).unwrap_or_default();
                let of: Vec<&str> = (0..l.rooms.len()).filter(|&r| fire::on_outline(&l.rooms[r].polygon, at)).map(|r| st.rooms[r].number.as_str()).collect();
                println!("PX {name} s{k} opening door={} w={:.2} at {at:.2?} rooms {of:?}", o.door, o.width);
            }
            if name == "section_5" {
                for w in &l.walls {
                    println!("PX {name} s{k} wall {w:?}");
                }
                for x in &l.fixtures {
                    println!("PX {name} s{k} fixture {x:?}");
                }
                println!("PX {name} s{k} rest {:?} {:?} {:?} {:?} {:?} {:?}", l.slab_holes, l.columns, l.shafts, st.fit, st.curtains, st.railings);
            }
        }
        if name == "section_5" {
            let q = &p;
            println!("PX {name} tail roof {:?}", q.roof);
            println!("PX {name} tail metrics {:?}", q.metrics);
            println!("PX {name} tail hvac {:?}", q.hvac);
            println!("PX {name} tail services {:?}", q.services);
            println!("PX {name} tail site {:?}", q.site);
            println!("PX {name} tail fire {:?}", q.fire);
            println!("PX {name} tail lifts {:?}", q.lifts);
        }
    }
    panic!("measured");
}
