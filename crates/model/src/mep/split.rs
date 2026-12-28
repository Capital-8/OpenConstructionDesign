// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Inserting a transition into a run: the run is cut at a point of its axis, the part after the
//! cut gets another size and the network puts a transition where the two parts meet. One journal
//! record; a cut the network cannot fit a fitting into is rolled back whole.

use ddc_geom::math::V3;
use ddc_geom::mep::{Domain, Shape};
use rusqlite::{params, OptionalExtension};

use super::edit::with_dn;
use super::{invalid, p3, read_run, without_open_end, RunSpec, OPEN_JOINT, TOL};
use crate::ops::Inv;
use crate::{Error, Model};

/// Size of the part after the cut: a catalog DN for pipes, a section shape for the rest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NewSize {
    Dn(u32),
    Shape(Shape),
}

/// Axis length of a run, m (the stored points carry the slope).
pub fn run_axis_length(s: &RunSpec) -> f64 {
    let p = s.pts();
    p.windows(2).map(|w| (w[1] - w[0]).len()).sum()
}

/// The point `at` metres along the axis: (segment index, point). None past either end.
fn point_along(pts: &[V3], at: f64) -> Option<(usize, V3)> {
    let mut run = 0.0;
    for (k, w) in pts.windows(2).enumerate() {
        let l = (w[1] - w[0]).len();
        if at <= run + l && l > 0.0 {
            return Some((k, w[0] + (w[1] - w[0]) * ((at - run) / l)));
        }
        run += l;
    }
    None
}

/// Both parts of a cut at `at`: the first keeps the start cap, the second the end cap.
fn halves(s: &RunSpec, at: f64) -> Result<(RunSpec, RunSpec), Error> {
    let pts = s.pts();
    let (k, p) = point_along(&pts, at).ok_or_else(|| Error::Invalid("mep.err.cut_ends".into()))?;
    // a cut on a bend has no straight joint for the transition
    if pts.iter().any(|q| (*q - p).len() < s.min_leg().max(TOL)) {
        return invalid("mep.err.cut_ends");
    }
    let mut a: Vec<V3> = pts[..=k].to_vec();
    a.push(p);
    let mut b = vec![p];
    b.extend_from_slice(&pts[k + 1..]);
    let part = |v: Vec<V3>, caps| RunSpec {
        roll: s.roll.map(|r| ddc_geom::mep::part_roll(&pts, r, &v)),
        points: v.into_iter().map(p3).collect(),
        slope: 0.0,
        caps,
        ..s.clone()
    };
    Ok((part(a, (s.caps.0, false)), part(b, (false, s.caps.1))))
}

pub(super) fn resized(s: &RunSpec, size: NewSize) -> Result<RunSpec, Error> {
    match (s.section.domain, size) {
        (Domain::Pipe, NewSize::Dn(dn)) => with_dn(s, dn),
        (Domain::Pipe, NewSize::Shape(_)) | (_, NewSize::Dn(_)) => invalid("mep.err.no_size"),
        (_, NewSize::Shape(sh)) => {
            let (w, h) = sh.wh();
            if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
                return invalid("mep.err.no_size");
            }
            let mut r = s.clone();
            r.section.shape = sh;
            r.dn = None;
            Ok(r)
        }
    }
}

impl Model {
    /// Cut run `run` at `at` metres along its axis and give the part after the cut `size`: a
    /// transition appears at the cut. The run keeps its id for the first part; returns the id of
    /// the second. Refused for a device connection route, at a bend or end, for the same size,
    /// and when the network has no room for the fitting.
    pub fn mep_insert_transition(
        &mut self,
        run: i64,
        at: f64,
        size: NewSize,
    ) -> Result<i64, Error> {
        let s = read_run(&self.db, run)?;
        // a run that is a device's connection route belongs to that device's port
        let route_of: Option<i64> = self
            .db
            .query_row("SELECT id FROM mep_port WHERE stub=?1 LIMIT 1", [run], |r| r.get(0))
            .optional()?;
        if route_of.is_some() {
            return invalid("mep.err.cut_device");
        }
        if !at.is_finite() || at <= 0.0 {
            return invalid("mep.err.cut_ends");
        }
        let (a, b0) = halves(&s, at)?;
        let b = resized(&b0, size)?;
        if b.section.shape == s.section.shape && b.dn == s.dn {
            return invalid("mep.err.same_size");
        }
        self.mep_group("mep_transition", |m| {
            let was_ok = m.net_builds(s.system);
            m.update_mep_run(run, &a)?;
            let id = m.add_mep_run(&b)?;
            m.share_props(run, id)?;
            m.mep_valid(s.system, was_ok).map_err(|_| Error::Invalid("mep.err.no_room".into()))?;
            Ok(id)
        })
    }
}

/// Takes the open joint of end `gone` off run `run`.
fn drop_open_end(db: &rusqlite::Connection, run: i64, gone: u8) -> Result<(), Error> {
    let words: Option<String> = db
        .query_row(
            "SELECT CAST(value AS TEXT) FROM prop WHERE kind='mep_run' AND ref=?1 AND key=?2",
            params![run, OPEN_JOINT],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(w) = words {
        db.execute(
            "UPDATE prop SET value=?3 WHERE kind='mep_run' AND ref=?1 AND key=?2",
            params![run, OPEN_JOINT, without_open_end(&w, gone)],
        )?;
    }
    Ok(())
}

impl Model {
    /// The part `new` cut off the end of `run` gets its properties; the cut itself is joined.
    fn share_props(&mut self, run: i64, new: i64) -> Result<(), Error> {
        self.op("mep_run_props", |db| {
            let inv = Inv::default().restore_where(db, "prop", "kind='mep_run' AND ref=?1", &[run.into()])?;
            db.execute(
                "INSERT OR IGNORE INTO prop(kind,ref,key,value,unit) SELECT kind,?2,key,value,unit FROM prop \
                 WHERE kind='mep_run' AND ref=?1 AND key NOT IN (?3,?4)",
                params![run, new, crate::keys::KEY_PROP, crate::keys::MINTED_PROP],
            )?;
            drop_open_end(db, run, 1)?;
            drop_open_end(db, new, 0)?;
            Ok(((), run, inv.sql("DELETE FROM prop WHERE kind='mep_run' AND ref=?1", vec![new.into()])))
        })
    }

    /// End `end` of the run joins what it meets from now on.
    pub(super) fn close_joint(&mut self, run: i64, end: u8) -> Result<(), Error> {
        self.op("mep_run_props", |db| {
            let inv = Inv::default().restore_where(db, "prop", "kind='mep_run' AND ref=?1", &[run.into()])?;
            drop_open_end(db, run, end)?;
            Ok(((), run, inv))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddc_geom::mep::{FittingKind, PipeMaterial, Section, SystemKind};

    fn duct(m: &mut Model, pts: Vec<(f64, f64, f64)>) -> (i64, i64) {
        let l = m.add_level("L1", 0.0).unwrap();
        let sa = m.add_mep_system("SA", SystemKind::SupplyAir).unwrap();
        let sec = Section::new(Domain::Duct, Shape::Round { d: 0.4 });
        let r = m.add_mep_run(&RunSpec::new(sa, l, sec, pts)).unwrap();
        (sa, r)
    }

    #[test]
    fn transition_cuts_the_run_and_undoes_in_one_step() {
        let mut m = Model::open(":memory:").unwrap();
        let (sa, r) = duct(&mut m, vec![(0.0, 0.0, 3.0), (8.0, 0.0, 3.0)]);
        let ops = m.op_top().unwrap();
        let b = m
            .mep_insert_transition(r, 5.0, NewSize::Shape(Shape::Round { d: 0.25 }))
            .unwrap();
        assert_eq!(m.op_top().unwrap(), ops + 1, "one journal record");
        let (ra, rb) = (m.mep_run(r).unwrap(), m.mep_run(b).unwrap());
        assert_eq!(ra.points.last().unwrap().0, 5.0);
        assert_eq!(rb.points[0].0, 5.0);
        assert_eq!(rb.section.shape, Shape::Round { d: 0.25 });
        let net = m.mep_network(Some(sa)).unwrap();
        assert_eq!(net.count(FittingKind::Transition), 1);
        m.undo().unwrap();
        assert_eq!(m.mep_runs(Some(sa)).unwrap(), vec![r]);
        assert_eq!(m.mep_run(r).unwrap().points.len(), 2);
        assert_eq!(m.mep_network(Some(sa)).unwrap().count(FittingKind::Transition), 0);
    }

    #[test]
    fn a_run_with_an_open_end_gets_its_transition_and_both_parts_the_properties() {
        let mut m = Model::open(":memory:").unwrap();
        let (sa, r) = duct(&mut m, vec![(0.0, 0.0, 3.0), (8.0, 0.0, 3.0)]);
        for (key, value) in [(OPEN_JOINT, "end"), ("Mark", "A1")] {
            m.sql()
                .execute("INSERT INTO prop(kind,ref,key,value,unit) VALUES ('mep_run',?1,?2,?3,'')", params![r, key, value])
                .unwrap();
        }
        let read = |m: &Model, id: i64, key: &str| -> Option<String> {
            m.sql()
                .query_row("SELECT value FROM prop WHERE kind='mep_run' AND ref=?1 AND key=?2", params![id, key], |x| x.get(0))
                .optional()
                .unwrap()
        };
        let b = m.mep_insert_transition(r, 5.0, NewSize::Shape(Shape::Round { d: 0.25 })).unwrap();
        assert_eq!(m.mep_network(Some(sa)).unwrap().count(FittingKind::Transition), 1);
        assert_eq!(read(&m, r, OPEN_JOINT).as_deref(), Some(""));
        assert_eq!(read(&m, b, OPEN_JOINT).as_deref(), Some("end"));
        assert_eq!(read(&m, b, "Mark").as_deref(), Some("A1"));
        m.undo().unwrap();
        assert_eq!(read(&m, r, OPEN_JOINT).as_deref(), Some("end"));
        assert_eq!(read(&m, b, "Mark"), None);
    }

    #[test]
    fn an_open_end_that_is_connected_joins_the_other_run() {
        let mut m = Model::open(":memory:").unwrap();
        let (sa, main) = duct(&mut m, vec![(0.0, 0.0, 3.0), (8.0, 0.0, 3.0)]);
        let mut s = m.mep_run(main).unwrap();
        s.points = vec![(4.0, 5.0, 3.0), (4.0, 2.0, 3.0)];
        let branch = m.add_mep_run(&s).unwrap();
        for (id, value) in [(main, ""), (branch, "end")] {
            m.sql()
                .execute("INSERT INTO prop(kind,ref,key,value,unit) VALUES ('mep_run',?1,?2,?3,'')", params![id, OPEN_JOINT, value])
                .unwrap();
        }
        m.mep_connect_end(branch, 1, Some(main)).unwrap();
        assert_eq!(m.mep_network(Some(sa)).unwrap().count(FittingKind::Tee), 1);
    }

    #[test]
    fn caps_stay_on_their_ends() {
        let mut m = Model::open(":memory:").unwrap();
        let (_, r) = duct(&mut m, vec![(0.0, 0.0, 3.0), (8.0, 0.0, 3.0)]);
        m.mep_cap_end(r, 1, true).unwrap();
        let b = m
            .mep_insert_transition(r, 4.0, NewSize::Shape(Shape::Rect { w: 0.3, h: 0.2 }))
            .unwrap();
        assert_eq!(m.mep_run(r).unwrap().caps, (false, false));
        assert_eq!(m.mep_run(b).unwrap().caps, (false, true));
    }

    #[test]
    fn cuts_at_an_end_a_bend_or_to_the_same_size_are_refused() {
        let mut m = Model::open(":memory:").unwrap();
        let (_, r) = duct(&mut m, vec![(0.0, 0.0, 3.0), (6.0, 0.0, 3.0), (6.0, 6.0, 3.0)]);
        let small = NewSize::Shape(Shape::Round { d: 0.2 });
        let ops = m.op_top().unwrap();
        for at in [-1.0, 0.05, 6.0, 11.95, 40.0, f64::NAN] {
            let e = m.mep_insert_transition(r, at, small).unwrap_err();
            assert!(e.to_string().contains("mep.err.cut_ends"), "{at}: {e}");
        }
        let same = NewSize::Shape(Shape::Round { d: 0.4 });
        let e = m.mep_insert_transition(r, 3.0, same).unwrap_err();
        assert!(e.to_string().contains("mep.err.same_size"), "{e}");
        let e = m.mep_insert_transition(r, 3.0, NewSize::Dn(50)).unwrap_err();
        assert!(e.to_string().contains("mep.err.no_size"), "{e}");
        assert_eq!(m.op_top().unwrap(), ops, "nothing written");
    }

    #[test]
    fn pipe_takes_a_catalog_size() {
        let mut m = Model::open(":memory:").unwrap();
        let l = m.add_level("L1", 0.0).unwrap();
        let hw = m.add_mep_system("HW", SystemKind::Heating).unwrap();
        let s = RunSpec::pipe(hw, l, PipeMaterial::Steel, 100, vec![
            (0.0, 0.0, 3.0),
            (6.0, 0.0, 3.0),
        ])
        .unwrap();
        let r = m.add_mep_run(&s).unwrap();
        let b = m.mep_insert_transition(r, 3.0, NewSize::Dn(50)).unwrap();
        let rb = m.mep_run(b).unwrap();
        assert_eq!(rb.dn, Some(50));
        assert_eq!(rb.section.shape, Shape::Round { d: PipeMaterial::Steel.by_dn(50).unwrap().od });
        assert!(m.mep_insert_transition(r, 1.0, NewSize::Dn(7)).is_err());
    }
}
