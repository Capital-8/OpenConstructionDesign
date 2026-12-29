// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Writes a project of this release for the tests of later ones, zlib-packed.

use ddc_geom::curtain_edit::{CurtainEdit, PanelType};
use ddc_model::{
    BeamJoin, BeamSpec, ColumnSpec, CurtainSpec, GridLines, Just, LineSections, MemberShape, Model, MullionSection, PanelKind, PanelSpec,
};

#[test]
fn write_the_project() {
    let mut m = Model::open(":memory:").unwrap();
    let level = m.add_level("L1", 0.0).unwrap();
    let frame = MullionSection::Rect { w: 0.05, d: 0.15 };
    let hand = MullionSection::Rect { w: 0.06, d: 0.2 };
    let wall = |name: &str, y: f64, lines: LineSections| CurtainSpec {
        level,
        name: name.into(),
        a: (0.0, y),
        b: (6.01, y),
        bulge: 0.0,
        base_offset: 0.0,
        height: 3.0,
        u: GridLines::Spacing(1.5),
        v: GridLines::Spacing(1.0),
        interior: frame,
        border: frame,
        lines,
        top: vec![],
    };
    let typed = m.add_curtain_wall(&wall("Typed", 10.0, LineSections { u: vec![(4, None, hand)], v: vec![] })).unwrap();
    let panel = |kind: PanelKind, name: &str| PanelSpec { kind, name: name.into(), swing_side: true, swing_hinge: true };
    m.set_curtain_panel(typed, 3, 0, &panel(PanelKind::Door, "Next to it")).unwrap();
    m.set_curtain_panel(typed, 4, 0, &panel(PanelKind::Door, "Last")).unwrap();
    m.set_curtain_panel(typed, 4, 1, &panel(PanelKind::Solid, "Plate")).unwrap();
    let edited = m.add_curtain_wall(&wall("Edited", 14.0, LineSections::default())).unwrap();
    let mut e = CurtainEdit::new(vec![0.0, 1.5, 3.0, 4.5, 6.0, 6.01], vec![0.0, 1.0, 2.0, 3.0], frame, frame);
    e.set_panel((3, 0), PanelType::Door).unwrap();
    e.set_panel((4, 0), PanelType::Door).unwrap();
    e.set_mullion((true, 4, 0), hand).unwrap();
    m.save_curtain_edit(edited, &e).unwrap();

    let col = m.add_member_type("R 400x400", &MemberShape::Rect { b: 0.4, h: 0.4 }, "Concrete").unwrap();
    let beam = m.add_member_type("R 200x300", &MemberShape::Rect { b: 0.2, h: 0.3 }, "Concrete").unwrap();
    let (sin, cos) = 60f64.to_radians().sin_cos();
    let mut beams = vec![];
    // level; sloping; set off to one side
    for (x, rise, yjust) in [(0.0, 0.0, Just::Center), (-8.0, 1.0, Just::Center), (8.0, 0.0, Just::Neg)] {
        let at = ColumnSpec {
            level, top_level: None, member_type: col, structural: true, at: (x, 0.0), base_offset: 0.0, top_offset: 3.0, rotation: 0.0, top_at: None,
        };
        m.add_column(&at).unwrap();
        let s = BeamSpec {
            level, member_type: beam, a: (x, 0.0, 3.0), b: (x + 4.0 * cos, 4.0 * sin, 3.0 + rise), bulge: 0.0, yjust, zjust: Just::Pos,
            rotation: 0.0, start_ext: 0.0, end_ext: 0.0, join_start: BeamJoin::Auto, join_end: BeamJoin::Auto, top_level: None,
        };
        beams.push(m.add_beam(&s).unwrap());
    }
    for id in [typed, edited] {
        let q = m.curtain_quantities(id).unwrap();
        println!("OLD-PROJECT curtain {id} doors {} panels {} mullions {} panel area {}", q.doors, q.panels, q.mullion_length, q.panel_area);
    }
    for id in &beams {
        println!("OLD-PROJECT beam {id} volume {}", m.beam_quantities(*id).unwrap().volume);
    }
    let dir = std::env::temp_dir().join(format!("ddc-old-project-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("p.ddc");
    m.snapshot_to(&file).unwrap();
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(&std::fs::read(&file).unwrap(), 9);
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/old_project.ddc.z");
    std::fs::write(&out, packed).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
