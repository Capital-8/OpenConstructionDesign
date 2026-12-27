// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Of a closed box at most three faces can be seen, and which ones follows from where the eye is.
//! Copies that share one orientation share the answer, so a whole group is drawn with half the
//! triangles and the same picture.
use crate::scene::{Aabb, Vertex};
use glam::{Mat3, Mat4, Vec3};

/// Triangle corners of the three faces around one box corner.
pub const CORNER_INDICES: usize = 18;

/// The eye of a view: a point, or the direction towards it in a parallel projection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Eye {
    At(Vec3),
    Towards(Vec3),
}

impl Eye {
    pub fn of(vp: &Mat4, at: Vec3) -> Self {
        if vp.row(3).truncate().length() < 1e-6 {
            // reversed depth grows towards the eye
            Eye::Towards(vp.row(2).truncate())
        } else {
            Eye::At(at)
        }
    }
}

/// A mesh that is exactly a box, and the lists of its triangle corners to draw for each of its
/// eight corners (bit 0 the high x side, bit 1 y, bit 2 z).
#[derive(Clone, Debug)]
pub struct BoxFaces {
    pub b: Aabb,
    /// Positions in the triangle list, [`CORNER_INDICES`] for each corner.
    pub lists: Vec<u32>,
}

impl BoxFaces {
    /// `v`: three vertices a triangle. None unless the triangles are the six faces of their own box.
    pub fn of(v: &[Vertex]) -> Option<Self> {
        if v.len() != 36 {
            return None;
        }
        let b = crate::vpack::bounds(v);
        // triangles of each side: x low, x high, y low, ...
        let mut side: [Vec<u32>; 6] = Default::default();
        let mut area = [0.0f32; 6];
        for (t, c) in v.chunks_exact(3).enumerate() {
            let p = [0, 1, 2].map(|k| Vec3::from(c[k].pos));
            if p.iter().any(|p| (0..3).any(|a| p[a] != b.min[a] && p[a] != b.max[a])) {
                return None;
            }
            let ends = [b.min, b.max];
            let on: Vec<usize> = (0..6).filter(|s| p.iter().all(|p| p[s / 2] == ends[s % 2][s / 2])).collect();
            let [s] = on[..] else { return None };
            side[s].push(t as u32);
            area[s] += (p[1] - p[0]).cross(p[2] - p[0]).length();
        }
        let e = b.max - b.min;
        let full = [e.y * e.z, e.x * e.z, e.x * e.y];
        // two halves of the face, not the same half twice
        let whole = |s: usize| {
            let corner = |t: u32| [0, 1, 2].map(|k| v[t as usize * 3 + k].pos);
            let [t, u] = side[s][..] else { return false };
            (area[s] - 2.0 * full[s / 2]).abs() <= 1e-3 * full[s / 2] && corner(u).iter().any(|p| !corner(t).contains(p))
        };
        if !(0..6).all(whole) {
            return None;
        }
        let lists = (0..8)
            .flat_map(|k| (0..3).map(move |a| a * 2 + (k >> a & 1)))
            .flat_map(|s| side[s].iter().flat_map(|t| [t * 3, t * 3 + 1, t * 3 + 2]))
            .collect();
        Some(Self { b, lists })
    }
}

/// Placements of one orientation: the way into their own axes and the range of their origins there.
#[derive(Clone, Copy, Debug)]
pub struct Facing {
    inv: Mat3,
    lo: Vec3,
    hi: Vec3,
}

impl Facing {
    /// None when the placements are turned, scaled or mirrored differently.
    pub fn of(rows: &[[f32; 16]]) -> Option<Self> {
        let axes = |r: &[f32; 16]| [0, 4, 8].map(|k| Vec3::new(r[k], r[k + 1], r[k + 2]));
        let first = axes(rows.first()?);
        if rows.iter().any(|r| axes(r) != first) {
            return None;
        }
        let m = Mat3::from_cols(first[0], first[1], first[2]);
        let inv = m.inverse();
        if m.determinant() == 0.0 || !inv.is_finite() {
            return None;
        }
        let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for r in rows {
            let o = inv * Vec3::new(r[12], r[13], r[14]);
            (lo, hi) = (lo.min(o), hi.max(o));
        }
        (lo.is_finite() && hi.is_finite()).then_some(Self { inv, lo, hi })
    }

    /// The corner whose three faces are all that `eye` can see of the box `b` in every placement;
    /// None when they differ or the eye may be inside one of them.
    pub fn corner(&self, b: &Aabb, eye: Eye) -> Option<u8> {
        let (near, far) = match eye {
            Eye::Towards(d) => {
                let d = self.inv * d;
                return d.is_finite().then(|| (0..3).fold(0, |k, a| k | u8::from(d[a] >= 0.0) << a));
            }
            Eye::At(p) => (self.inv * p - self.hi, self.inv * p - self.lo),
        };
        let (mut k, mut outside) = (0, false);
        for a in 0..3 {
            outside |= near[a] > b.max[a] || far[a] < b.min[a];
            // between the two sides neither shows, so either will do
            if near[a] >= b.min[a] {
                k |= 1 << a;
            } else if far[a] > b.max[a] || !far[a].is_finite() {
                return None;
            }
        }
        outside.then_some(k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunks::{box_mesh, tri_vertices};
    use crate::scene::SceneMesh;

    fn flat(m: &SceneMesh) -> Vec<Vertex> {
        let mut v = vec![];
        tri_vertices(m, &mut v);
        v
    }

    fn a_box() -> Aabb {
        Aabb { min: Vec3::new(-0.2, 0.1, 0.0), max: Vec3::new(0.7, 0.4, 2.0) }
    }

    fn turned(turn: f32, scale: Vec3, at: Vec3) -> [f32; 16] {
        Mat4::from_scale_rotation_translation(scale, glam::Quat::from_euler(glam::EulerRot::ZYX, turn, 0.3, 0.1), at).to_cols_array()
    }

    /// Triangles of `v` that face the eye once placed by `r`, by their outward normal.
    fn seen(v: &[Vertex], r: &[f32; 16], eye: Eye) -> Vec<u32> {
        let m = Mat4::from_cols_array(r);
        let mid = m.transform_point3((a_box().min + a_box().max) * 0.5);
        (0..12)
            .filter(|&t| {
                let p = [0, 1, 2].map(|k| m.transform_point3(Vec3::from(v[t as usize * 3 + k].pos)));
                let n = (p[1] - p[0]).cross(p[2] - p[0]);
                let n = if n.dot(p[0] - mid) < 0.0 { -n } else { n };
                match eye {
                    Eye::At(e) => n.dot(e - p[0]) > 1e-3 * n.length(),
                    Eye::Towards(d) => n.dot(d) > 1e-3 * n.length(),
                }
            })
            .collect()
    }

    #[test]
    fn no_visible_face_of_any_copy_is_left_out() {
        let v = flat(&box_mesh(&a_box(), 0, 0));
        let f = BoxFaces::of(&v).expect("a box");
        assert_eq!(f.lists.len(), 8 * CORNER_INDICES);
        let (mut asked, mut answered) = (0, 0);
        for turn in 0..12 {
            for scale in [Vec3::ONE, Vec3::new(1.0, 2.0, 0.5), Vec3::new(-1.0, 1.0, 1.0)] {
                let rows: Vec<_> = (0..20)
                    .map(|i| turned(turn as f32 * 0.55, scale, Vec3::new(100.0 + (i % 5) as f32 * 1.5, (i / 5) as f32 * 2.0, 3.0)))
                    .collect();
                let g = Facing::of(&rows).expect("one orientation");
                for look in 0..60 {
                    let (s, c) = (look as f32 * 0.37).sin_cos();
                    let d = Vec3::new(c, s, (look as f32 * 0.9).sin());
                    for eye in [Eye::At(Vec3::new(103.0, 3.0, 4.0) + d * 40.0), Eye::At(Vec3::new(103.0, 3.0, 4.0) + d * 5.0), Eye::Towards(d)] {
                        asked += 1;
                        let Some(k) = g.corner(&f.b, eye) else { continue };
                        answered += 1;
                        let at = k as usize * CORNER_INDICES;
                        let drawn: Vec<u32> = f.lists[at..at + CORNER_INDICES].iter().step_by(3).map(|i| i / 3).collect();
                        for r in &rows {
                            for t in seen(&v, r, eye) {
                                assert!(drawn.contains(&t), "turn {turn} scale {scale} eye {eye:?}: triangle {t} shows and is not drawn");
                            }
                        }
                    }
                }
            }
        }
        assert!(answered * 2 > asked, "{answered} of {asked}");
    }

    #[test]
    fn copies_turned_differently_and_an_eye_inside_get_no_answer() {
        let at = |x: f32| Vec3::new(x, 0.0, 0.0);
        assert!(Facing::of(&[turned(0.0, Vec3::ONE, at(0.0)), turned(0.5, Vec3::ONE, at(3.0))]).is_none());
        assert!(Facing::of(&[]).is_none());
        let g = Facing::of(&[Mat4::IDENTITY.to_cols_array()]).expect("one copy");
        assert_eq!(g.corner(&a_box(), Eye::At(Vec3::new(0.0, 0.2, 1.0))), None);
        // the element number in w of the columns is not part of the orientation
        let mut r = Mat4::IDENTITY.to_cols_array();
        (r[3], r[7]) = (17.0, 2.0);
        assert!(Facing::of(&[r, Mat4::IDENTITY.to_cols_array()]).is_some());
    }

    #[test]
    fn only_a_whole_box_counts_as_one() {
        let whole = box_mesh(&a_box(), 0, 0);
        assert!(BoxFaces::of(&flat(&whole)).is_some());
        let mut open = whole.clone();
        open.triangles[3] = open.triangles[2];
        assert!(BoxFaces::of(&flat(&open)).is_none(), "one half twice leaves a hole");
        let mut bent = whole.clone();
        bent.positions[7][2] += 0.5;
        assert!(BoxFaces::of(&flat(&bent)).is_none());
        let sheet = box_mesh(&Aabb { min: Vec3::ZERO, max: Vec3::new(1.0, 1.0, 0.0) }, 0, 0);
        assert!(BoxFaces::of(&flat(&sheet)).is_none());
    }
}
