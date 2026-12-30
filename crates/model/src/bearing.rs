// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The layer of a wall type that carries: the one marked as structure, else the thickest that is
//! neither insulation nor finish. Neighbouring concrete layers count as one.
use crate::concrete::{material_kinds_in, MatKind};
use crate::{wall_types, Error, LayerFn, Model};
use rusqlite::Connection;

/// The load-bearing layer of a wall type.
#[derive(Clone, Debug, PartialEq)]
pub struct BearingLayer {
    pub material: String,
    pub kind: MatKind,
    /// Thickness of the layers before it, from the first face, m.
    pub skin: f64,
    /// Its own thickness, m.
    pub thickness: f64,
    /// Someone chose it as structure; otherwise it is taken by thickness.
    pub marked: bool,
    /// Another layer is as thick and as eligible: which one carries is not known.
    pub doubtful: bool,
}

/// Coatings and sheets that never carry, whatever language names them.
fn coating(material: &str) -> bool {
    crate::material_look::look_of(material)
        .is_some_and(|l| matches!(l.key, "plaster" | "render" | "paint" | "roofing" | "glass"))
}

pub(crate) fn bearing_in(db: &Connection, wtype: i64) -> Result<Option<BearingLayer>, Error> {
    let layers = wall_types::read_layers(db, wtype)?;
    let kinds = material_kinds_in(db, layers.iter().map(|l| l.material.as_str()))?;
    let kind = |i: usize| kinds.get(&layers[i].material).copied().unwrap_or(MatKind::Unknown);
    let marked = layers.iter().any(|l| l.function == LayerFn::Structure && !l.guessed);
    let carries = |i: usize| {
        let l = &layers[i];
        if marked {
            return l.function == LayerFn::Structure && !l.guessed;
        }
        // a guess names a single structural layer; here every layer that could carry is compared
        let soft = kind(i) == MatKind::Unknown
            && matches!(LayerFn::guess(&l.material), LayerFn::Insulation | LayerFn::Air | LayerFn::Membrane | LayerFn::Finish1);
        (l.guessed || matches!(l.function, LayerFn::Structure | LayerFn::Substrate))
            && kind(i) != MatKind::Insulation
            && !coating(&l.material)
            && !soft
    };
    let mut runs: Vec<BearingLayer> = vec![];
    let (mut at, mut open) = (0.0, false);
    for (i, l) in layers.iter().enumerate() {
        let is = carries(i);
        match runs.last_mut() {
            Some(r) if is && open && r.kind == kind(i) && (r.kind == MatKind::Concrete || r.material == l.material) => r.thickness += l.thickness,
            _ if is => runs.push(BearingLayer {
                material: l.material.clone(),
                kind: kind(i),
                skin: at,
                thickness: l.thickness,
                marked,
                doubtful: false,
            }),
            _ => {}
        }
        (at, open) = (at + l.thickness, is);
    }
    let most = runs.iter().map(|r| r.thickness).fold(0.0, f64::max);
    let mut top = runs.into_iter().filter(|r| r.thickness > most - 1e-6);
    let first = top.next();
    let more = top.next().is_some();
    Ok(first.map(|r| BearingLayer { doubtful: more, ..r }))
}

impl Model {
    /// The layer of a wall type that carries; None for a type of insulation and finishes alone.
    pub fn bearing_layer(&self, wtype: i64) -> Result<Option<BearingLayer>, Error> {
        bearing_in(self.sql(), wtype)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wall_types::{Align, TypeLayer};
    use crate::LayerSpec;

    fn wall_type(layers: &[(&str, f64)]) -> (Model, i64) {
        let mut m = Model::open(":memory:").unwrap();
        let l: Vec<LayerSpec> = layers.iter().map(|(n, t)| LayerSpec { material: (*n).into(), thickness: *t }).collect();
        let t = m.add_wall_type("W", &l).unwrap();
        (m, t)
    }

    fn of(layers: &[(&str, f64)]) -> BearingLayer {
        let (m, t) = wall_type(layers);
        m.bearing_layer(t).unwrap().unwrap()
    }

    #[test]
    fn insulation_thicker_than_the_concrete_does_not_carry() {
        let b = of(&[("Mineral wool", 0.2), ("Concrete", 0.18)]);
        assert_eq!((b.kind, b.marked, b.doubtful), (MatKind::Concrete, false, false));
        assert!((b.skin - 0.2).abs() < 1e-9 && (b.thickness - 0.18).abs() < 1e-9, "{b:?}");
    }

    #[test]
    fn of_two_concrete_leaves_the_thicker_carries() {
        let b = of(&[("Concrete", 0.06), ("Mineral wool", 0.14), ("Concrete", 0.18)]);
        assert!((b.skin - 0.2).abs() < 1e-9 && (b.thickness - 0.18).abs() < 1e-9 && !b.doubtful, "{b:?}");
        assert!(of(&[("Concrete", 0.1), ("Mineral wool", 0.14), ("Concrete", 0.1)]).doubtful);
    }

    #[test]
    fn insulation_named_in_another_language_leaves_the_concrete_to_carry() {
        let b = of(&[("Laine de verre", 0.2), ("B\u{e9}ton arm\u{e9}", 0.18)]);
        assert_eq!(b.kind, MatKind::Concrete, "{b:?}");
        let b = of(&[("Insulating board", 0.2), ("Concrete", 0.18)]);
        assert_eq!(b.kind, MatKind::Concrete, "{b:?}");
        assert!((b.skin - 0.2).abs() < 1e-9 && (b.thickness - 0.18).abs() < 1e-9 && !b.doubtful, "{b:?}");
    }

    #[test]
    fn a_type_of_light_layers_alone_has_nothing_that_carries() {
        let (m, t) = wall_type(&[("Gypsum plaster", 0.02), ("Mineral wool", 0.2), ("Paint", 0.001)]);
        assert_eq!(m.bearing_layer(t).unwrap(), None);
    }

    #[test]
    fn an_unknown_material_that_could_carry_is_named_as_unknown() {
        let b = of(&[("Mineral wool", 0.1), ("Zorbite", 0.2)]);
        assert_eq!((b.kind, b.material.as_str()), (MatKind::Unknown, "Zorbite"), "{b:?}");
        assert!((b.skin - 0.1).abs() < 1e-9 && (b.thickness - 0.2).abs() < 1e-9, "{b:?}");
    }

    #[test]
    fn neighbouring_concrete_layers_count_as_one() {
        let b = of(&[("Concrete C25/30", 0.1), ("Concrete C30/37", 0.12), ("Brick", 0.2)]);
        assert!(b.kind == MatKind::Concrete && b.skin == 0.0 && (b.thickness - 0.22).abs() < 1e-9, "{b:?}");
    }

    #[test]
    fn a_layer_marked_as_structure_carries_whatever_is_thicker() {
        let layers = [("Brick", 0.24), ("Concrete", 0.18)];
        assert_eq!(of(&layers).kind, MatKind::Masonry, "nothing marked: the thicker one");
        let (mut m, t) = wall_type(&layers);
        let chosen = [TypeLayer::new("Brick", 0.24, LayerFn::Finish1), TypeLayer::new("Concrete", 0.18, LayerFn::Structure)];
        m.edit_wall_type(t, "W", &chosen, Align::Core).unwrap();
        let b = m.bearing_layer(t).unwrap().unwrap();
        assert!(b.kind == MatKind::Concrete && b.marked, "{b:?}");
        assert!((b.skin - 0.24).abs() < 1e-9 && (b.thickness - 0.18).abs() < 1e-9, "{b:?}");
    }
}
