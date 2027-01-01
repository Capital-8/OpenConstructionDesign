// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! 3D handles of a reinforcement set: spacing, end zone, covers and the ends of a free bar.
//! A drag shows the bars it would give and is written as one undo step.

use ddc_model::{Error, Model, RebarHandle, RebarPull};
use ddc_render::glam::Vec3;

use super::grips::{Axis3, Grip3, Provider, Role3};
use super::pick::{Cat, Target};
use crate::tr;
use crate::scene_ids::EXT_REBAR;
use crate::scene_origin::SceneOrigin;

/// A pointer drag steps by this, m; a typed value is kept as typed.
const STEP: f64 = 0.005;

pub struct RebarGrips;

/// What the handle changes, in the words of the properties table.
fn key(p: RebarPull) -> &'static str {
    match p {
        RebarPull::Spacing => "elem.rebar.field.spacing",
        RebarPull::MinorSpacing => "elem.rebar.field.minor_spacing",
        RebarPull::EndZone => "elem.rebar.field.zone_end",
        RebarPull::Cover(_) => "geom.rebar_cover",
        RebarPull::FreeStart | RebarPull::FreeEnd => "elem.rebar.length",
    }
}

fn handle(m: &Model, g: &Grip3) -> Result<RebarHandle, Error> {
    let Role3::Ext(n) = g.role else {
        return Err(Error::Invalid("e3d.err.unsupported".into()));
    };
    m.rebar_handles(g.target.id)?
        .into_iter()
        .nth(n as usize)
        .ok_or_else(|| Error::Invalid("e3d.err.unsupported".into()))
}

/// The hover text of a handle of this provider: what it is and its value.
pub fn hint(m: &Model, g: &Grip3, units: crate::units::Units) -> Option<String> {
    if g.target.cat != Cat::Ext(EXT_REBAR) {
        return None;
    }
    let h = handle(m, g).ok()?;
    let v = crate::units::display_length(h.value, units);
    let name = tr(key(h.pull), &[]);
    Some(match h.pull {
        // which face: the same word as in the reinforcement form
        RebarPull::Cover(face) => {
            format!("{name}, {}: {v}", tr(&format!("rebar.face.{face}"), &[]))
        }
        _ => format!("{name}: {v}"),
    })
}

impl Provider for RebarGrips {
    fn key(&self) -> &'static str {
        "rebar"
    }

    fn owns(&self, t: Target) -> bool {
        t.cat == Cat::Ext(EXT_REBAR)
    }

    fn grips(&self, m: &Model, o: SceneOrigin, t: Target) -> Result<Vec<Grip3>, Error> {
        Ok(m.rebar_handles(t.id)?
            .into_iter()
            .enumerate()
            .map(|(n, h)| {
                let pos = o.at(h.at.x, h.at.y, (h.at.z - o.z) as f32);
                let dir = Vec3::from_array([h.dir.x, h.dir.y, h.dir.z].map(|v| v as f32));
                Grip3 {
                    target: t,
                    role: Role3::Ext(n as u32),
                    pos,
                    axis: Axis3::Line(dir),
                    anchor: pos - dir * h.value as f32,
                }
            })
            .collect())
    }

    fn snapped(&self, _m: &Model, _o: SceneOrigin, g: &Grip3, to: Vec3, _r: f32) -> Vec3 {
        let v = (f64::from(g.value(to)) / STEP).round() * STEP;
        g.typed(v as f32, to)
    }

    fn apply(&self, m: &mut Model, _o: SceneOrigin, g: &Grip3, to: Vec3) -> Result<(), Error> {
        let pull = handle(m, g)?.pull;
        m.rebar_pull(g.target.id, pull, f64::from(g.value(to)))
    }

    fn preview(
        &self,
        m: &Model,
        o: SceneOrigin,
        g: &Grip3,
        to: Vec3,
    ) -> Result<Vec<Vec<Vec3>>, Error> {
        let pull = handle(m, g)?.pull;
        Ok(m.rebar_pull_preview(g.target.id, pull, f64::from(g.value(to)))?
            .into_iter()
            .map(|line| {
                line.into_iter()
                    .map(|p| o.at(p.x, p.y, (p.z - o.z) as f32))
                    .collect()
            })
            .collect())
    }
}
