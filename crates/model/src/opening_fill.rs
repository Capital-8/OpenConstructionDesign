// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Leaves, frames and panes of plain door and window openings (no family in them) as bodies in
//! world coordinates, from the same prototypes the 3D view draws.

use ddc_geom::detail::opening::{DoorType, OpeningType, Placement, WindowType};
use ddc_geom::detail::rules::DetailRules;
use ddc_geom::detail::{cache, Lod};
use ddc_geom::mesh::Mesh;
use ddc_geom::{v2, v3, wall_lean};

use crate::{Error, Model};

/// The body in one plain opening.
pub struct OpeningFill {
    pub opening: i64,
    pub door: bool,
    pub mesh: Mesh,
}

impl Model {
    /// Detail rules the last generated project of the file carries over the built-in ones.
    pub fn detail_rules(&self) -> Result<DetailRules, Error> {
        let sql = "SELECT key, CAST(value AS TEXT) FROM prop WHERE kind='gen_project' AND ref=0 AND key LIKE '%|spec'";
        let mut st = self.db.prepare(sql)?;
        let rows = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        let number = |k: &str| k.trim_start_matches('P').trim_end_matches("|spec").parse::<u64>().unwrap_or(0);
        let last = rows.into_iter().max_by_key(|r| number(&r.0)).and_then(|r| r.1);
        let spec: serde_json::Value = last.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let rules = &spec["input"]["rules"];
        Ok(DetailRules::from_lookup(|id| {
            let v = &rules[id];
            v.as_f64().or_else(|| v["value"].as_f64())
        }))
    }

    /// Bodies of the plain doors and windows of all walls. An opening whose wall has no thickness
    /// to hold a frame has none.
    pub fn plain_opening_fills(&self, lod: Lod) -> Result<Vec<OpeningFill>, Error> {
        type Row = (i64, i64, [f64; 4], String, bool, bool);
        let rows: Vec<Row> = {
            let mut st = self.db.prepare(
                "SELECT id,wall,along,width,sill,height,kind,swing_side,swing_hinge FROM opening \
                 WHERE kind<>'void' AND id NOT IN (SELECT opening FROM opening_comp) ORDER BY wall,id",
            )?;
            let it = st.query_map([], |r| {
                let f = [r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?];
                Ok((r.get(0)?, r.get(1)?, f, r.get(6)?, r.get(7)?, r.get(8)?))
            })?;
            it.collect::<Result<_, _>>()?
        };
        let rules = self.detail_rules()?;
        let mut out = Vec::with_capacity(rows.len());
        let mut host = None;
        for (id, wall, [along, width, sill, height], kind, swing_flip, hinge_flip) in rows {
            if host.as_ref().is_none_or(|h: &(i64, _, _, _)| h.0 != wall) {
                let (strip, bulge) = crate::walls::wall_strip_by_id(&self.db, wall)?;
                host = Some((wall, strip, bulge, self.wall_lean(wall)?));
            }
            let Some((_, strip, bulge, lean)) = &host else { continue };
            let wall_t: f64 = strip.layers.iter().map(|l| l.thickness).sum();
            let door = kind == "door";
            let t = match door {
                true => OpeningType::Door(DoorType::for_width(width, &rules)),
                false => OpeningType::Window(WindowType::standard(&rules)),
            };
            let flat = wall_lean::flat_strip(strip, *bulge, along, width);
            let len = (flat.b - flat.a).len();
            if wall_t <= 0.02 || len < 1e-9 {
                continue;
            }
            let dir = (flat.b - flat.a) * (1.0 / len);
            let normal = v2(-dir.y, dir.x);
            let mid = strip.offset0 + wall_t / 2.0;
            let p = Placement { width, height, wall_t, swing_flip, hinge_flip };
            let mut mesh = Mesh { positions: vec![], triangles: vec![], face_of: vec![] };
            for (_, m) in &cache::opening(&t, &p, lod, &rules).parts {
                let base = mesh.positions.len() as u32;
                mesh.positions.extend(m.positions.iter().map(|q| {
                    let a = flat.a + dir * (along + q.x) + normal * (mid + q.y);
                    let at = v3(a.x, a.y, strip.base + sill + q.z);
                    // in a leaning wall the fill turns about its sill line, as the hole does
                    if lean.is_plain() { at } else { wall_lean::tilt(&flat, 0.0, lean, at, sill) }
                }));
                mesh.triangles.extend(m.triangles.iter().map(|t| t.map(|k| k + base)));
            }
            out.push(OpeningFill { opening: id, door, mesh });
        }
        Ok(out)
    }
}
