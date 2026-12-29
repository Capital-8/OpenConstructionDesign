// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Library looks as texture layers: an element whose material has no slot still gets the layer
//! of its look, a colour edit repaints, and the scene carries the layer on the face tag.

use super::*;
use crate::edit3d::scene3d;

fn column(ed: &mut Editor, material: &str) -> i64 {
    let shape = ddc_geom::member::catalog().into_iter().find(|c| c.0 == "R 400x400").unwrap().1;
    let mt = ed.model.add_member_type(&format!("C {material}"), &shape, material).unwrap();
    let id = ed
        .model
        .add_column(&ddc_model::ColumnSpec {
            level: ed.level,
            top_level: None,
            member_type: mt,
            structural: true,
            at: (1.0, 1.0),
            base_offset: 0.0,
            top_offset: 3.0,
            rotation: 0.0,
            top_at: None,
        })
        .unwrap();
    ed.reload().unwrap();
    id
}

fn look_key(ed: &Editor, table: &'static str, id: i64) -> Option<String> {
    let l = layers(ed);
    let i = *l.elem.get(&(table, id))? as usize;
    CACHE.with(|c| c.borrow().as_ref().map(|c| c.all_keys[i].clone()))
}

#[test]
fn an_element_without_a_slot_takes_the_layer_of_its_look() {
    let mut ed = Editor::new_in_memory().unwrap();
    let steel = column(&mut ed, "steel S355");
    let timber = column(&mut ed, "glulam GL24h");
    let unknown = column(&mut ed, "XYZ");
    let k = look_key(&ed, "col", steel).expect("steel column has a layer");
    assert!(k.starts_with("look|metal|"), "{k}");
    assert!(look_key(&ed, "col", timber).unwrap().starts_with("look|wood|"));
    assert_eq!(look_key(&ed, "col", unknown), None, "no look, no layer");
    // two names of one class share one layer
    let other = column(&mut ed, "S355");
    let l = layers(&ed);
    assert_eq!(l.elem[&("col", steel)], l.elem[&("col", other)]);
}

#[test]
fn a_colour_edit_gives_the_material_a_new_layer() {
    let mut ed = Editor::new_in_memory().unwrap();
    let id = column(&mut ed, "Custom steel");
    let before = look_key(&ed, "col", id).unwrap();
    let mut spec = ddc_model::material_defaults("Custom steel");
    spec.color = Some(0x2F5C9E);
    // the member type already wrote the row of its material text
    ed.model.set_material("Custom steel", &spec).unwrap();
    ed.reload().unwrap();
    let after = look_key(&ed, "col", id).unwrap();
    assert_ne!(before, after);
    assert!(after.contains("|2f5c9e|"), "{after}");
}

#[test]
fn the_scene_tag_carries_the_look_layer_and_keeps_the_category() {
    let mut ed = Editor::new_in_memory().unwrap();
    let id = column(&mut ed, "concrete C30/37");
    let (sc, ts) = scene3d::compose(&mut ed);
    let k = ts
        .iter()
        .position(|t| *t == crate::edit3d::pick::Target::new(crate::edit3d::pick::Cat::Column, id))
        .unwrap();
    let m = sc
        .meshes
        .iter()
        .find(|m| m.element == crate::scene_ids::EXT_BASE + k as u32)
        .unwrap();
    assert!(texture::layer_of(m.tag).is_some(), "{:#x}", m.tag);
    assert_eq!(ddc_render::style::base_tag(m.tag), scene3d::TAG_MEMBER);
}

#[test]
fn a_part_takes_the_look_of_its_material() {
    use ddc_geom::{arc::BulgeRing, v2};
    use ddc_model::{SolidForm, SolidFrame, SolidSpec};
    let mut ed = Editor::new_in_memory().unwrap();
    let ring = |r: f64| BulgeRing {
        pts: (0..8).map(|i| (std::f64::consts::TAU * i as f64 / 8.0, r)).map(|(a, r)| v2(r * a.cos(), r * a.sin())).collect(),
        bulges: vec![0.0; 8],
    };
    let mut add = |material: &str, top: f64| {
        ed.model
            .add_solid(&SolidSpec {
                level: ed.level,
                name: "p".into(),
                void: false,
                material: material.into(),
                frame: SolidFrame::default(),
                form: SolidForm::Blend { bottom: ring(1.0), top: ring(top), height: 1.0 },
                ifc: None,
            })
            .unwrap()
    };
    let (steel, grass) = (add("steel", 0.8), add("grass", 0.5));
    ed.reload().unwrap();
    let (sc, ts) = scene3d::compose(&mut ed);
    let tag_of = |id: i64| {
        let k = ts.iter().position(|t| *t == crate::edit3d::pick::Target::new(crate::edit3d::pick::Cat::Ext(crate::scene_ids::EXT_SOLID), id)).unwrap();
        sc.meshes.iter().find(|m| m.element == crate::scene_ids::EXT_BASE + k as u32).unwrap().tag
    };
    assert!(texture::layer_of(tag_of(steel)).is_some(), "{:#x}", tag_of(steel));
    assert_eq!(tag_of(grass) & ddc_render::scene::TAG_RGB, ddc_render::scene::TAG_RGB);
}

#[test]
fn a_body_shows_its_material_colour_clear_glass_and_a_row_for_a_new_name() {
    use ddc_geom::{arc::BulgeRing, v2};
    use ddc_model::{SolidForm, SolidFrame, SolidSpec};
    let mut ed = Editor::new_in_memory().unwrap();
    let ring = |r: f64| BulgeRing {
        pts: (0..8).map(|i| (std::f64::consts::TAU * i as f64 / 8.0, r)).map(|(a, r)| v2(r * a.cos(), r * a.sin())).collect(),
        bulges: vec![0.0; 8],
    };
    let n = std::cell::Cell::new(0.0);
    // distinct shapes: equal bodies are drawn as instances without a mesh of their own
    let mut add = |material: &str| {
        ed.model
            .add_solid(&SolidSpec {
                level: ed.level,
                name: "p".into(),
                void: false,
                material: material.into(),
                frame: SolidFrame::default(),
                form: SolidForm::Blend { bottom: ring(1.0), top: ring({ n.set(n.get() + 0.1); 0.9 - n.get() }), height: 1.0 },
                ifc: None,
            })
            .unwrap()
    };
    let (concrete, glass, brown, hex) = (add("concrete"), add("glass"), add("Eiffel Tower Brown"), add("Facade #a0522d"));
    let water = add("water");
    ed.reload().unwrap();
    let (sc, ts) = scene3d::compose(&mut ed);
    let tag_of = |id: i64| {
        let k = ts.iter().position(|t| *t == crate::edit3d::pick::Target::new(crate::edit3d::pick::Cat::Ext(crate::scene_ids::EXT_SOLID), id)).unwrap();
        sc.meshes.iter().find(|m| m.element == crate::scene_ids::EXT_BASE + k as u32).unwrap().tag
    };
    let rgb = ddc_render::scene::TAG_RGB;
    // a textured structural class keeps its texture layer
    assert!(texture::layer_of(tag_of(concrete)).is_some(), "{:#x}", tag_of(concrete));
    assert!(ddc_render::is_translucent(tag_of(glass)), "{:#x}", tag_of(glass));
    // water keeps its colour as an opaque body until the glass pass can tint by material
    assert!(!ddc_render::is_translucent(tag_of(water)) && tag_of(water) & rgb == rgb, "{:#x}", tag_of(water));
    assert_ne!(tag_of(water) & 0xFF_FFFF, 0);
    assert_eq!(tag_of(brown) & 0xFF_FFFF, 0x6B4A32);
    assert_eq!(tag_of(hex) & 0xFF_FFFF, 0xA0522D);
    // a new material text got its row, so colour and properties are editable
    assert!(ed.model.materials().unwrap().iter().any(|m| m.spec.name == "Eiffel Tower Brown" && m.id != 0));
}

#[test]
fn a_revealed_body_keeps_its_material_colour() {
    use ddc_geom::{arc::BulgeRing, v2};
    use ddc_model::{SolidForm, SolidFrame, SolidSpec};
    let mut ed = Editor::new_in_memory().unwrap();
    let ring = |r: f64| BulgeRing {
        pts: (0..8).map(|i| (std::f64::consts::TAU * i as f64 / 8.0, r)).map(|(a, r)| v2(r * a.cos(), r * a.sin())).collect(),
        bulges: vec![0.0; 8],
    };
    let id = ed
        .model
        .add_solid(&SolidSpec {
            level: ed.level,
            name: "lawn".into(),
            void: false,
            material: "grass".into(),
            frame: SolidFrame::default(),
            form: SolidForm::Blend { bottom: ring(1.0), top: ring(0.8), height: 1.0 },
            ifc: None,
        })
        .unwrap();
    ed.reload().unwrap();
    let plain = ed.scene();
    let shown = crate::reveal::with_materials(&ed, ed.scene());
    let e = crate::solid_tools::SOLID_BASE + id as u32;
    let tag = |s: &ddc_render::Scene| s.meshes.iter().find(|m| m.element == e).map(|m| m.tag);
    assert!(tag(&plain).is_some(), "the editor scene draws the solid");
    let t = tag(&shown).unwrap();
    assert_eq!(t & ddc_render::scene::TAG_RGB, ddc_render::scene::TAG_RGB, "{t:#x}");
    assert_eq!(t & 0xFF_FFFF, 0x5E8C3A);
}

#[test]
fn a_see_through_body_stays_clear_with_a_texture_and_by_its_opacity() {
    use ddc_geom::{arc::BulgeRing, v2};
    use ddc_model::{MaterialSurface, MaterialTexture, SolidForm, SolidFrame, SolidSpec};
    let mut ed = Editor::new_in_memory().unwrap();
    let ring = |r: f64| BulgeRing {
        pts: (0..8).map(|i| (std::f64::consts::TAU * i as f64 / 8.0, r)).map(|(a, r)| v2(r * a.cos(), r * a.sin())).collect(),
        bulges: vec![0.0; 8],
    };
    let mut ids = vec![];
    // (material, opacity, texture slot, clear)
    let cases = [
        ("glass", None, true, true),
        ("Facade glass", Some(0.3), true, true),
        ("concrete", Some(0.4), true, true),
        ("steel", Some(0.4), false, true),
        ("Veil", Some(0.3), false, true),
        ("polycarbonate", Some(1.0), true, false),
        ("brick", None, true, false),
        ("timber", Some(1.0), true, false),
    ];
    for (i, (material, opacity, slot, _)) in cases.into_iter().enumerate() {
        // distinct shapes: equal bodies are drawn as instances without a mesh of their own
        let form = SolidForm::Blend { bottom: ring(1.0), top: ring(0.9 - 0.05 * i as f64), height: 1.0 };
        let spec = SolidSpec {
            level: ed.level,
            name: "p".into(),
            void: false,
            material: material.into(),
            frame: SolidFrame::default(),
            form,
            ifc: None,
        };
        ids.push(ed.model.add_solid(&spec).unwrap());
        if opacity.is_some() {
            ed.model.set_material_surface(material, &MaterialSurface { opacity, ..Default::default() }).unwrap();
        }
        if slot {
            ed.model.set_material_texture(material, Some((MaterialTexture::builtin("brick", 1.0), None))).unwrap();
        }
    }
    ed.reload().unwrap();
    let (sc, ts) = scene3d::compose(&mut ed);
    for (id, (material, _, slot, clear)) in ids.into_iter().zip(cases) {
        let at = crate::edit3d::pick::Target::new(crate::edit3d::pick::Cat::Ext(crate::scene_ids::EXT_SOLID), id);
        let k = ts.iter().position(|t| *t == at).unwrap();
        let tag = sc.meshes.iter().find(|m| m.element == crate::scene_ids::EXT_BASE + k as u32).unwrap().tag;
        assert_eq!(ddc_render::is_translucent(tag), clear, "{material}: {tag:#x}");
        assert_eq!(texture::layer_of(tag).is_some(), slot && !clear, "{material}: {tag:#x}");
    }
}

/// Looks (texture names) of the up, down and upright faces of the one element with a layered type.
fn worn(ed: &mut Editor, c: &mut scene3d::Cache, cat: crate::edit3d::pick::Cat, id: i64) -> [Vec<String>; 3] {
    let (sc, ts) = scene3d::compose_with(ed, c);
    let slab = crate::edit3d::pick::Target::new(cat, id);
    let n = ts.iter().position(|t| *t == slab).map(|k| crate::scene_ids::EXT_BASE + k as u32);
    let mut out: [Vec<String>; 3] = Default::default();
    for m in sc.meshes.iter().filter(|m| Some(m.element) == n) {
        // gutters and copings carry a colour of their own
        let Some(l) = texture::layer_of(m.tag) else { continue };
        let key = CACHE.with(|c| c.borrow().as_ref().map(|c| c.all_keys[l as usize].clone())).unwrap();
        let look = key.split('|').nth(1).unwrap_or_default().to_string();
        for t in &m.triangles {
            let [a, b, c] = t.map(|i| ddc_render::glam::Vec3::from(m.positions[i as usize]));
            let z = (b - a).cross(c - a).normalize_or_zero().z;
            let side = if z > 0.5 { 0 } else if z < -0.5 { 1 } else { 2 };
            if !out[side].contains(&look) {
                out[side].push(look.clone());
            }
        }
    }
    out
}

/// The whole roof wore the look of its thickest layer, the insulation: the outside layer decides
/// what is seen from outside, the inside layer what is seen from below.
#[test]
fn a_roof_wears_its_outside_layer_above_and_its_inside_layer_below() {
    use ddc_model::{LayerSpec, RoofKind, RoofSpec};
    for slope in [35.0, 2.0] {
        let mut ed = Editor::new_in_memory().unwrap();
        let layers = [("tile", 0.02), ("insulation", 0.2), ("wood", 0.02)].map(|(m, t)| LayerSpec { material: m.into(), thickness: t });
        let slab_type = ed.model.add_slab_type("R", &layers).unwrap();
        let ring = vec![(0.0, 0.0), (6.0, 0.0), (6.0, 4.0), (0.0, 4.0)];
        let kind = RoofKind::Footprint { ring, slopes: vec![Some(slope), None, Some(slope), None], mansard: None };
        let id = ed.model.add_roof(&RoofSpec { level: ed.level, slab_type, offset: 3.0, overhang: 0.3, fascia: 0.0, kind }).unwrap();
        ed.reload().unwrap();
        let mut c = scene3d::Cache::default();
        let [up, down, side] = worn(&mut ed, &mut c, crate::edit3d::pick::Cat::Roof, id);
        assert_eq!((up, down), (vec!["tile".to_string()], vec!["wood".to_string()]), "slope {slope}");
        assert!(!side.contains(&"insulation".to_string()), "slope {slope}: the edges show {side:?}");
    }
}

/// The pieces of an unchanged element stay the same meshes: the renderer uploads by pointer.
#[test]
fn the_pieces_of_a_layered_roof_are_kept_between_builds() {
    use ddc_model::{LayerSpec, RoofKind, RoofSpec};
    let mut ed = Editor::new_in_memory().unwrap();
    let layers = [("tile", 0.02), ("insulation", 0.2), ("wood", 0.02)].map(|(m, t)| LayerSpec { material: m.into(), thickness: t });
    let slab_type = ed.model.add_slab_type("R", &layers).unwrap();
    let ring = vec![(0.0, 0.0), (6.0, 0.0), (6.0, 4.0), (0.0, 4.0)];
    let kind = RoofKind::Footprint { ring, slopes: vec![Some(30.0), None, Some(30.0), None], mansard: None };
    ed.model.add_roof(&RoofSpec { level: ed.level, slab_type, offset: 3.0, overhang: 0.3, fascia: 0.0, kind }).unwrap();
    ed.reload().unwrap();
    let mut c = scene3d::Cache::default();
    let mut dressed = || -> Vec<usize> {
        let (sc, _) = scene3d::compose_with(&mut ed, &mut c);
        sc.meshes.iter().filter(|m| texture::layer_of(m.tag).is_some()).map(|m| std::sync::Arc::as_ptr(m) as usize).collect()
    };
    let first = dressed();
    assert!(first.len() >= 2, "{first:?}");
    assert_eq!(first, dressed());
}

/// The top of a floor shows its covering, its underside the lining, whatever is thickest.
#[test]
fn a_slab_wears_its_covering_above_and_its_lining_below() {
    use ddc_model::{LayerSpec, SlabSpec};
    let mut ed = Editor::new_in_memory().unwrap();
    let layers = [("oak", 0.02), ("concrete", 0.2), ("gypsum", 0.02)].map(|(m, t)| LayerSpec { material: m.into(), thickness: t });
    let slab_type = ed.model.add_slab_type("F", &layers).unwrap();
    let outer = vec![(0.0, 0.0), (6.0, 0.0), (6.0, 4.0), (0.0, 4.0)];
    let id = ed.model.add_slab(&SlabSpec { level: ed.level, slab_type, offset: 0.0, outer, holes: vec![] }).unwrap();
    ed.reload().unwrap();
    let texl = super::layers(&ed);
    let flat = |z: f32| [[0.0, 0.0, z], [6.0, 0.0, z], [6.0, 4.0, z], [0.0, 4.0, z]];
    let m = ddc_render::SceneMesh {
        element: 1,
        tag: ddc_render::TAG_SLAB,
        positions: [flat(0.0), flat(0.24)].concat(),
        triangles: vec![[4, 5, 6], [4, 6, 7], [0, 2, 1], [0, 3, 2], [0, 1, 5], [0, 5, 4]],
    };
    let parts = texl.split("slab", id, &m, m.tag).expect("the faces look different");
    let look = |z: f32| {
        let p = parts.iter().find(|p| p.triangles.iter().any(|t| t.iter().all(|&i| p.positions[i as usize][2] == z))).unwrap();
        let l = texture::layer_of(p.tag).unwrap() as usize;
        CACHE.with(|c| c.borrow().as_ref().map(|c| c.all_keys[l].clone())).unwrap()
    };
    assert!(look(0.24).starts_with("look|wood|"), "{}", look(0.24));
    assert!(look(0.0).starts_with("look|plaster|"), "{}", look(0.0));
    let side = texl.elem("slab", id, m.tag);
    assert!(parts.iter().any(|p| p.tag == side), "the edge keeps the thickest layer");
    // two layers of one look need no splitting
    let same = [("screed", 0.06), ("insulation", 0.04), ("concrete", 0.19)].map(|(m, t)| LayerSpec { material: m.into(), thickness: t });
    let slab_type = ed.model.add_slab_type("G", &same).unwrap();
    let outer = vec![(0.0, 9.0), (6.0, 9.0), (6.0, 12.0), (0.0, 12.0)];
    let id = ed.model.add_slab(&SlabSpec { level: ed.level, slab_type, offset: 0.0, outer, holes: vec![] }).unwrap();
    ed.reload().unwrap();
    assert!(super::layers(&ed).split("slab", id, &m, m.tag).is_none());
}
