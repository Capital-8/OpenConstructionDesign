// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Handles of a reinforcement set: the places where its spacing, end zone, covers and free ends
//! can be pulled, the bars a pull would give, and the pull itself as one operation.

use super::*;

/// The number a handle changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RebarPull {
    Spacing,
    MinorSpacing,
    EndZone,
    /// A cover face of the host, named as in [`default_covers`].
    Cover(&'static str),
    FreeStart,
    FreeEnd,
}

/// A handle in world coordinates: `value` is the distance from `at - dir * value` to `at`.
#[derive(Clone, Copy, Debug)]
pub struct RebarHandle {
    pub pull: RebarPull,
    pub at: V3,
    pub dir: V3,
    pub value: f64,
}

/// Closer than this, transverse bars are a typing slip.
const MIN_SPACING: f64 = 0.02;

enum Change {
    Set(RebarSetSpec),
    Cover(&'static str, f64),
}

fn pulled(s: &RebarSetSpec, pull: RebarPull, value: f64) -> Result<Change, Error> {
    let v = (value * 1000.0).round() / 1000.0;
    let bad = |m: &str| Err(Error::Invalid(m.into()));
    if !v.is_finite() {
        return bad("rebar: not a number");
    }
    let mut n = s.clone();
    match (pull, &mut n.layout) {
        (RebarPull::Cover(face), _) => return Ok(Change::Cover(face, v)),
        (RebarPull::Spacing, RebarLayout::Stirrup { rule, .. }) => {
            if v < MIN_SPACING {
                return bad("stirrups: spacing must be ≥ 20 mm");
            }
            match rule {
                PathLayout::MaxSpacing(x) | PathLayout::Spacing(x) => *x = v,
                PathLayout::Zones { mid_s, .. } => *mid_s = v,
                PathLayout::Fixed(_) => return bad("rebar: this set has a count, not a spacing"),
            }
        }
        (RebarPull::EndZone, RebarLayout::Stirrup { rule: PathLayout::Zones { end, .. }, .. }) => {
            *end = v
        }
        (RebarPull::Spacing, RebarLayout::Area { spacing, .. }) => *spacing = v,
        (RebarPull::MinorSpacing, RebarLayout::Area { minor_spacing, .. }) => *minor_spacing = v,
        (RebarPull::FreeStart | RebarPull::FreeEnd, RebarLayout::Free { a, b, .. }) => {
            let (p, q) = (v3(a.0, a.1, a.2), v3(b.0, b.1, b.2));
            let l = (q - p).len();
            if v < rb::MIN_BAR || l < rb::MIN_BAR {
                return bad("free bar: ends must differ");
            }
            let u = (q - p) * (1.0 / l);
            if pull == RebarPull::FreeEnd {
                let e = p + u * v;
                *b = (e.x, e.y, e.z);
            } else {
                let e = q - u * v;
                *a = (e.x, e.y, e.z);
            }
        }
        _ => return bad("rebar: this set has no such handle"),
    }
    Ok(Change::Set(n))
}

/// All sets of the host of `s`, with set `id` replaced by `s`: stirrups push the other bars in.
fn host_sets(
    db: &Connection,
    id: i64,
    s: &RebarSetSpec,
) -> Result<Vec<(i64, RebarSetSpec)>, Error> {
    let mut sets = all_sets(db)?;
    sets.retain(|(_, x)| x.host_kind == s.host_kind && x.host == s.host);
    for x in sets.iter_mut().filter(|x| x.0 == id) {
        x.1 = s.clone();
    }
    Ok(sets)
}

/// Where a cover face of the host is pulled: (point at the cover, direction into the concrete),
/// in the host's axes. `near` is a plan point of a plate's own bars.
fn face_at(h: &Host, face: &str, c: f64, near: Option<V2>) -> Option<(V3, V3)> {
    let (ex, ey, ez) = (v3(1.0, 0.0, 0.0), v3(0.0, 1.0, 0.0), v3(0.0, 0.0, 1.0));
    match &h.geo {
        Geo::Linear { len, sect, column } => {
            let (xm, yc, zc, y_low, z_low, z_high) = match *sect {
                Sect::Rect { y0, y1, z0, z1 } => {
                    (len / 2.0, (y0 + y1) / 2.0, (z0 + z1) / 2.0, y0, z0, z1)
                }
                Sect::Circle { cy, cz, r } => (len / 2.0, cy, cz, cy - r, cz - r, cz + r),
            };
            Some(match (face, *column) {
                ("side", _) => (v3(xm, y_low + c, zc), ey),
                ("end", _) | ("bottom", true) => (v3(c, yc, zc), ex),
                ("top", true) => (v3(len - c, yc, zc), ex * -1.0),
                ("bottom", false) => (v3(xm, yc, z_low + c), ez),
                ("top", false) => (v3(xm, yc, z_high - c), ez * -1.0),
                _ => return None,
            })
        }
        Geo::Plate { rings, t } => {
            let outer = rings.first()?;
            if face == "edge" {
                // the longest edge: the handle stays clear of the corners
                let n = outer.len();
                let (p, q) = (0..n)
                    .map(|i| (outer[i], outer[(i + 1) % n]))
                    .max_by(|a, b| (a.1 - a.0).len().total_cmp(&(b.1 - b.0).len()))?;
                let l = (q - p).len();
                if l < 1e-9 {
                    return None;
                }
                let mid = (p + q) * 0.5;
                let mut into = v2(-(q - p).y / l, (q - p).x / l);
                if !rb::inside_region(mid + into * 0.01, rings, 0.0) {
                    into = into * -1.0;
                }
                let at = mid + into * c;
                return Some((v3(at.x, at.y, t / 2.0), v3(into.x, into.y, 0.0)));
            }
            let m = near.or_else(|| {
                let sum = outer.iter().fold(v2(0.0, 0.0), |a, b| a + *b);
                (!outer.is_empty()).then(|| sum * (1.0 / outer.len() as f64))
            })?;
            Some(match face {
                "bottom" | "face" => (v3(m.x, m.y, c), ez),
                "top" => (v3(m.x, m.y, t - c), ez * -1.0),
                _ => return None,
            })
        }
    }
}

impl Model {
    /// The handles of set `id`; none when its host gives no bars.
    pub fn rebar_handles(&self, id: i64) -> Result<Vec<RebarHandle>, Error> {
        let Some(s) = self.rebar_set(id)? else {
            return Ok(vec![]);
        };
        let Some((kind, _)) = host_table(&s.host_kind) else {
            return Ok(vec![]);
        };
        let (built, hosts) = assemble(&self.db, &host_sets(&self.db, id, &s)?, Some(&[]))?;
        let Some(Ok(h)) = hosts.get(&(kind, s.host)) else {
            return Ok(vec![]);
        };
        let own: Vec<&RebarBar> = built.bars.iter().filter(|b| b.set == id).collect();
        let mut out = vec![];
        let mut put = |pull, at: V3, dir: V3, value: f64| {
            out.push(RebarHandle { pull, at, dir, value })
        };
        match &s.layout {
            RebarLayout::Free { a, b, .. } => {
                let (a, b) = (v3(a.0, a.1, a.2), v3(b.0, b.1, b.2));
                let l = (b - a).len();
                if l > 1e-9 {
                    let u = h.f.dir((b - a) * (1.0 / l));
                    put(RebarPull::FreeEnd, h.f.at(b), u, l);
                    put(RebarPull::FreeStart, h.f.at(a), u * -1.0, l);
                }
                return Ok(out);
            }
            RebarLayout::Stirrup { rule, .. } => {
                if let Some(o) = own.first().map(|b| b.bar.o) {
                    let ex = h.f.ex;
                    match *rule {
                        PathLayout::MaxSpacing(v) | PathLayout::Spacing(v) => {
                            put(RebarPull::Spacing, o + ex * v, ex, v)
                        }
                        PathLayout::Zones { end, mid_s, .. } => {
                            put(RebarPull::EndZone, o + ex * end, ex, end);
                            put(RebarPull::Spacing, o + ex * (end + mid_s), ex, mid_s);
                        }
                        PathLayout::Fixed(_) => {}
                    }
                }
            }
            RebarLayout::Area {
                angle,
                spacing,
                minor_spacing,
                ..
            } => {
                let (sn, cs) = angle.sin_cos();
                let along = h.f.dir(v3(cs, sn, 0.0));
                let across = h.f.dir(v3(-sn, cs, 0.0));
                let mid = |b: &RebarBar| b.bar.o + b.bar.u * (b.length / 2.0);
                for (pull, run, step, v) in [
                    (RebarPull::Spacing, along, across, *spacing),
                    (RebarPull::MinorSpacing, across, along, *minor_spacing),
                ] {
                    let mut layer = own.iter().filter(|b| b.bar.u.dot(run).abs() > 0.9);
                    let Some(first) = layer.next() else {
                        continue;
                    };
                    let from = mid(first);
                    // the next bar of the layer shows which way the spacing runs
                    let side = match layer.next() {
                        Some(n) if (mid(n) - from).dot(step) < 0.0 => -1.0,
                        _ => 1.0,
                    };
                    put(pull, from + step * (side * v), step * side, v);
                }
            }
            RebarLayout::Long { .. } => {}
        }
        let near = own.first().map(|b| {
            let q = b.bar.o + b.bar.u * (b.length / 2.0) - h.f.o;
            v2(q.dot(h.f.ex), q.dot(h.f.ey))
        });
        for (face, _) in default_covers(kind) {
            let c = h.cover(face);
            if let Some((at, dir)) = face_at(h, face, c, near) {
                put(RebarPull::Cover(face), h.f.at(at), h.f.dir(dir), c);
            }
        }
        Ok(out)
    }

    /// The bars as they would lie after the pull, as polylines; nothing is stored. A cover moves
    /// every set of the host, the other numbers only their own set.
    pub fn rebar_pull_preview(
        &self,
        id: i64,
        pull: RebarPull,
        value: f64,
    ) -> Result<Vec<Vec<V3>>, Error> {
        let s = self
            .rebar_set(id)?
            .ok_or_else(|| Error::Invalid(format!("rebar set {id} not found")))?;
        let (next, covers) = match pulled(&s, pull, value)? {
            Change::Set(n) => (n, vec![]),
            Change::Cover(f, v) => {
                if !(0.0..=0.5).contains(&v) {
                    return Err(Error::Invalid("cover must be 0…500 mm".into()));
                }
                (s.clone(), vec![(f.to_string(), v)])
            }
        };
        check(&self.db, &next)?;
        let sets = host_sets(&self.db, id, &next)?;
        let (built, _) = assemble(&self.db, &sets, Some(&covers))?;
        if !built.bars.iter().any(|b| b.set == id) {
            return Err(Error::Invalid("rebar: no bar would be left".into()));
        }
        Ok(built
            .bars
            .iter()
            .filter(|b| !covers.is_empty() || b.set == id)
            .map(|b| b.bar.points(b.d))
            .collect())
    }

    /// Writes the pull as one undo step.
    pub fn rebar_pull(&mut self, id: i64, pull: RebarPull, value: f64) -> Result<(), Error> {
        let s = self
            .rebar_set(id)?
            .ok_or_else(|| Error::Invalid(format!("rebar set {id} not found")))?;
        match pulled(&s, pull, value)? {
            Change::Set(n) => self.update_rebar_set(id, &n),
            Change::Cover(f, v) => self.set_rebar_covers(
                &[(s.host_kind.clone(), s.host)],
                &[(f.to_string(), v)],
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BeamJoin, BeamSpec, Just};

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} vs {b}");
    }

    /// A 300x500 beam, 6 m along x.
    fn beam() -> (Model, i64) {
        let mut m = Model::open(":memory:").unwrap();
        let level = m.add_level("L0", 0.0).unwrap();
        let t = m
            .add_member_type("RC 300x500", &Shape::Rect { b: 0.3, h: 0.5 }, "Concrete")
            .unwrap();
        let id = m
            .add_beam(&BeamSpec {
                top_level: None,
                level,
                member_type: t,
                a: (0.0, 0.0, 3.0),
                b: (6.0, 0.0, 3.0),
                bulge: 0.0,
                yjust: Just::Center,
                zjust: Just::Center,
                rotation: 0.0,
                start_ext: 0.0,
                end_ext: 0.0,
                join_start: BeamJoin::Auto,
                join_end: BeamJoin::Auto,
            })
            .unwrap();
        (m, id)
    }

    fn add(m: &mut Model, beam: i64, layout: RebarLayout) -> i64 {
        let rtype = m
            .rebar_types()
            .unwrap()
            .into_iter()
            .find(|t| (t.d * 1000.0).round() as i64 == 8)
            .unwrap()
            .id;
        m.add_rebar_sets(&[RebarSetSpec {
            host_kind: "beam".into(),
            host: beam,
            rtype,
            layout,
            mark: None,
        }])
        .unwrap()[0]
    }

    #[test]
    fn pulling_spacing_and_end_cover_shows_and_writes_the_same_bars() {
        let (mut m, b) = beam();
        let set = add(
            &mut m,
            b,
            RebarLayout::Stirrup {
                rule: PathLayout::MaxSpacing(0.2),
                hook: Hook::H135,
            },
        );
        let hs = m.rebar_handles(set).unwrap();
        let by = |p| *hs.iter().find(|h| h.pull == p).unwrap();
        // first stirrup at 30 mm cover + half of 8 mm
        close(by(RebarPull::Spacing).at.x, 0.034 + 0.2);
        close(by(RebarPull::Spacing).value, 0.2);
        close(by(RebarPull::Cover("end")).at.x, 0.03);
        close(by(RebarPull::Cover("end")).dir.x, 1.0);
        // 5932 mm at most 300 apart: 20 spaces
        let head = m.change_head();
        assert_eq!(m.rebar_pull_preview(set, RebarPull::Spacing, 0.3).unwrap().len(), 21);
        assert_eq!(m.change_head(), head);
        m.rebar_pull(set, RebarPull::Spacing, 0.3).unwrap();
        assert_eq!(m.rebar_bars(None).unwrap().len(), 21);
        m.undo().unwrap();
        assert_eq!(m.rebar_bars(None).unwrap().len(), 31);
        // 5592 mm at most 200 apart: 28 spaces
        let end = RebarPull::Cover("end");
        assert_eq!(m.rebar_pull_preview(set, end, 0.2).unwrap().len(), 29);
        m.rebar_pull(set, end, 0.2).unwrap();
        assert_eq!(m.rebar_bars(None).unwrap().len(), 29);
        assert!(m.rebar_pull(set, RebarPull::Spacing, 0.005).is_err());
        assert!(m.rebar_pull_preview(set, RebarPull::MinorSpacing, 0.2).is_err());
    }

    #[test]
    fn pulling_an_end_of_a_free_bar_changes_its_length_only() {
        let (mut m, b) = beam();
        let set = add(
            &mut m,
            b,
            RebarLayout::Free {
                a: (1.0, 0.0, 0.0),
                b: (3.0, 0.0, 0.0),
                hooks: (Hook::None, Hook::None),
            },
        );
        m.rebar_pull(set, RebarPull::FreeEnd, 3.0).unwrap();
        let bar = m.rebar_bars(None).unwrap().remove(0);
        close(bar.length, 3.0);
        close(bar.bar.o.x, 1.0);
        m.rebar_pull(set, RebarPull::FreeStart, 2.5).unwrap();
        let bar = m.rebar_bars(None).unwrap().remove(0);
        close(bar.length, 2.5);
        close(bar.bar.o.x, 1.5);
    }
}
