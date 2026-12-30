// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! One member of a group is not changed alone, whichever command tries.

use ddc_model::{LayerSpec, Model, OpeningSpec, Target, WallSpec, GROUP_MEMBER_MSG};

fn bay() -> (Model, [i64; 2], i64, i64) {
    let mut m = Model::open(":memory:").unwrap();
    let level = m.add_level("L1", 0.0).unwrap();
    let layer = LayerSpec {
        material: "Concrete".into(),
        thickness: 0.2,
    };
    let wall_type = m.add_wall_type("W", &[layer]).unwrap();
    let walls = [0.0, 4.0].map(|y| {
        m.add_wall(&WallSpec {
            a: (0.0, y),
            b: (6.0, y),
            level,
            base_offset: 0.0,
            height: 3.0,
            wall_type,
            offset0: None,
        })
        .unwrap()
    });
    let window = m
        .add_opening(
            walls[0],
            &OpeningSpec {
                along: 2.0,
                width: 1.2,
                sill: 0.9,
                height: 1.4,
                kind: "window".into(),
            },
        )
        .unwrap();
    let items = [("wall", walls[0]), ("wall", walls[1]), ("opening", window)];
    let (_, inst) = m.group_create("Bay", &items).unwrap();
    m.guard_groups(true);
    (m, walls, window, inst)
}

fn refused<T>(r: Result<T, ddc_model::Error>) -> bool {
    r.is_err_and(|e| e.to_string().contains(GROUP_MEMBER_MSG))
}

#[test]
fn one_member_is_neither_moved_nor_deleted() {
    let (mut m, walls, window, _) = bay();
    assert!(refused(m.move_elements(&[Target::Wall(walls[0])], (0.0, 1.0))));
    assert!(refused(m.delete_items("wall_delete_items", &[("opening", window)])));
    assert_eq!(m.group_of("opening", window).unwrap(), m.group_of("wall", walls[0]).unwrap());
}

#[test]
fn the_whole_group_moves_and_group_editing_frees_its_members() {
    let (mut m, walls, window, inst) = bay();
    let both = [Target::Wall(walls[0]), Target::Wall(walls[1])];
    m.move_elements(&both, (0.0, 1.0)).unwrap();
    m.edit_group(Some(inst));
    m.delete_items("wall_delete_items", &[("opening", window)]).unwrap();
}

#[test]
fn a_level_moves_although_only_one_wall_of_the_group_follows_it() {
    let (mut m, walls, _, _) = bay();
    let top = m.add_level("L2", 3.0).unwrap();
    m.guard_groups(false);
    m.attach_wall_to_level(walls[0], top, 0.0).unwrap();
    m.guard_groups(true);
    m.update_levels(&[(top, "L2".into(), 3.5)]).unwrap();
}
