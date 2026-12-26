// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Glue between typed solids and 3D edits (`edit3d`: scene and handle providers, work plane).
//! Wired in as `solid_edit3d` (`lib.rs`), `install()` runs from `edit3d::register`. The logic
//! and its tests live in `solid_scene`.

use crate::scene_origin::SceneOrigin;
use std::sync::Arc;

use crate::edit3d::grips::{self, Axis3, Grip3, Provider, Role3};
use crate::edit3d::pick::{Cat, Target};
use crate::edit3d::plane::WorkPlane;
use crate::edit3d::scene3d::{self, InstPart, Part, SceneProvider};
use crate::editor::Editor;
use crate::solid_scene::{self as ss, Axis, Handle};
use ddc_geom::{v3, V3};
use ddc_model::{Error, Model, SolidFrame};
use ddc_render::glam::{Mat4, Vec3, Vec4};
use ddc_render::SceneMesh;

/// Solid selection category: `Cat::Ext(CAT)`, target id is the solid id.
pub const CAT: u16 = crate::scene_ids::EXT_SOLID;

fn g(v: V3) -> Vec3 {
    Vec3::new(v.x as f32, v.y as f32, v.z as f32)
}

fn d(v: Vec3) -> V3 {
    v3(v.x as f64, v.y as f64, v.z as f64)
}

/// A solid's frame (level elevation in) as a scene placement, z from the scene's `z0`.
fn placement(fr: &SolidFrame, origin: SceneOrigin) -> Mat4 {
    let c = |v: V3, w: f32| Vec4::new(v.x as f32, v.y as f32, v.z as f32, w);
    let o = origin.to_scene([fr.o.x, fr.o.y, fr.o.z]).extend(1.0);
    Mat4::from_cols(c(fr.x, 0.0), c(fr.y, 0.0), c(fr.z, 0.0), o)
}

struct Solids;

impl SceneProvider for Solids {
    fn key(&self) -> &'static str {
        "solid"
    }

    fn parts(&self, ed: &Editor, level: i64) -> Vec<Part> {
        let (parts, _) = ss::parts(&ed.model, Some(level), ed.scene_origin());
        parts
            .into_iter()
            .map(|p| {
                let mut q = Part::new(Target::new(Cat::Ext(CAT), p.id), p.tag);
                q.pos = p.pos.iter().map(|a| Vec3::from_array(*a)).collect();
                q.tris = p.tris;
                q
            })
            .collect()
    }

    /// Solids of one form (the bolts and plates of many connections) share one mesh.
    fn parts_inst(&self, ed: &Editor, level: i64) -> (Vec<Part>, Vec<InstPart>) {
        let Ok(groups) = ed.model.solid_groups(Some(level)) else {
            return (vec![], vec![]);
        };
        let o = ed.scene_origin();
        let (mut plain, mut inst) = (vec![], vec![]);
        for grp in groups {
            let Ok(mesh) = &grp.mesh else { continue };
            let repeated = grp.items.iter().filter(|i| !i.2).count() >= 2;
            let proto = repeated.then(|| {
                Arc::new(SceneMesh {
                    element: 0,
                    tag: ss::TAG_SOLID,
                    positions: mesh.positions.iter().map(|p| [p.x as f32, p.y as f32, p.z as f32]).collect(),
                    triangles: mesh.triangles.clone(),
                })
            });
            for &(id, fr, void) in &grp.items {
                let target = Target::new(Cat::Ext(CAT), id);
                match &proto {
                    Some(pr) if !void => inst.push(InstPart {
                        target,
                        tag: ss::TAG_SOLID,
                        key: grp.key,
                        proto: pr.clone(),
                        m: placement(&fr, o),
                    }),
                    _ => {
                        let mut q = Part::new(target, if void { ss::TAG_VOID } else { ss::TAG_SOLID });
                        q.pos = mesh
                            .positions
                            .iter()
                            .map(|&p| {
                                let w = fr.at(p);
                                o.to_scene([w.x, w.y, w.z])
                            })
                            .collect();
                        q.tris = mesh.triangles.clone();
                        plain.push(q);
                    }
                }
            }
        }
        (plain, inst)
    }

    fn tables(&self) -> &'static [&'static str] {
        &["solid", "solid_host", "solid_cut", "level"]
    }

    fn main_table(&self) -> Option<&'static str> {
        Some("solid")
    }
}

fn level_dz(m: &Model, level: i64, z0: f64) -> Result<f64, Error> {
    let lv = m.level_list()?;
    let e = lv.iter().find(|l| l.0 == level).map_or(0.0, |l| l.2);
    Ok(e - z0)
}

/// Handles of solid `id`. A part of a connection is rebuilt with it, so a size written into the
/// part would be lost: only the plate whose thickness the connection keeps has a handle.
fn handles(m: &Model, id: i64, s: &ddc_model::SolidSpec, dz: f64) -> Result<Vec<ss::Grip>, Error> {
    if m.steel_conn_of_part(id)?.is_none() {
        return Ok(ss::grips3(s, dz));
    }
    Ok(match m.steel_conn_plate(id)? {
        Some(_) => ss::plate_grip(s, dz).into_iter().collect(),
        None => vec![],
    })
}

fn stale<T>(v: Option<T>) -> Result<T, Error> {
    v.ok_or_else(|| Error::Invalid("stale grip".into()))
}

fn bad_size() -> Error {
    Error::Invalid("solid: invalid size or path".into())
}

/// Plate thickness at `to`, in whole millimetres.
fn plate_size(k: &ss::Grip, to: V3) -> Result<f64, Error> {
    let t = (ss::value(k, to) * 1000.0).round() / 1000.0;
    if t >= 0.001 { Ok(t) } else { Err(bad_size()) }
}

struct SolidGrips;

impl Provider for SolidGrips {
    fn owns(&self, t: Target) -> bool {
        t.cat == Cat::Ext(CAT)
    }

    fn grips(&self, m: &Model, o: SceneOrigin, t: Target) -> Result<Vec<Grip3>, Error> {
        let s = m.solid(t.id)?;
        let dz = level_dz(m, s.level, o.z)?;
        let plan = v3(o.x, o.y, 0.0);
        Ok(handles(m, t.id, &s, dz)?
            .into_iter()
            .map(|k| Grip3 {
                target: t,
                role: Role3::Ext(k.handle.code()),
                pos: g(k.pos - plan),
                axis: match k.axis {
                    Axis::Line(v) => Axis3::Line(g(v)),
                    Axis::Point => Axis3::Plane(Vec3::Z),
                    Axis::Ring { center, axis, zero } => Axis3::Ring {
                        center: g(center - plan),
                        axis: g(axis),
                        zero: g(zero),
                    },
                },
                anchor: g(k.anchor - plan),
            })
            .collect())
    }

    fn apply(&self, m: &mut Model, o: SceneOrigin, gr: &Grip3, to: Vec3) -> Result<(), Error> {
        let Role3::Ext(code) = gr.role else {
            return Err(Error::Invalid("foreign grip".into()));
        };
        let h = Handle::from_code(code).ok_or_else(|| Error::Invalid("foreign grip".into()))?;
        let s = m.solid(gr.target.id)?;
        let dz = level_dz(m, s.level, o.z)?;
        let k = stale(handles(m, gr.target.id, &s, dz)?.into_iter().find(|k| k.handle == h))?;
        let to = d(to) + v3(o.x, o.y, 0.0);
        if h == Handle::Plate {
            let (conn, mut spec) = stale(m.steel_conn_plate(gr.target.id)?)?;
            spec.params.plate = Some(plate_size(&k, to)?);
            return m.update_steel_conn(conn, &spec);
        }
        m.update_solid(gr.target.id, &ss::apply_at(&s, &k, to, dz).ok_or_else(bad_size)?)
    }

    fn preview(&self, m: &Model, o: SceneOrigin, gr: &Grip3, to: Vec3) -> Result<Vec<Vec<Vec3>>, Error> {
        let plan = v3(o.x, o.y, 0.0);
        let s = m.solid(gr.target.id)?;
        let dz = level_dz(m, s.level, o.z)?;
        let h = match gr.role {
            Role3::Ext(code) => Handle::from_code(code),
            _ => None,
        };
        let all = if h == Some(Handle::Plate) { ss::plate_grip(&s, dz).into_iter().collect() } else { ss::grips3(&s, dz) };
        let k = stale(all.into_iter().find(|k| Some(k.handle) == h))?;
        let at = d(to) + plan;
        let next = if k.handle == Handle::Plate {
            // the connection may take it to both sides of its plane; the size is what is shown
            plate_size(&k, at)?;
            None
        } else {
            Some(ss::apply_at(&s, &k, at, dz).ok_or_else(bad_size)?)
        };
        let mut out: Vec<Vec<Vec3>> = next
            .map(|n| ss::outlines(&n, dz))
            .unwrap_or_default()
            .into_iter()
            .map(|l| l.into_iter().map(|p| g(p - plan)).collect())
            .collect();
        out.push(vec![gr.pos, to]);
        Ok(out)
    }
}

/// Sketch work plane for solids from a 3D plane (face, reference plane, level).
pub fn work_plane(p: &WorkPlane) -> Option<SolidFrame> {
    ss::frame_from_face(d(p.origin), d(p.n), d(p.u))
}

/// Hook solids into the 3D scene and handles.
pub fn install() {
    scene3d::register(Arc::new(Solids));
    grips::register(Arc::new(SolidGrips));
}
