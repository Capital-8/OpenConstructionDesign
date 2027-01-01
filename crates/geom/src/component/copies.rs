// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Repeating and mirroring a body in the family editor: one body with one size stands at many
//! places. The copies are clauses of its own line (`repeat.rs`), so counts and distances take
//! formulas, and pulling any copy changes them all.

use super::doc::{FamDoc, Stmt};
use super::{axis, axis_last, repeat, split_top, Axis, FamilyError};

/// One clause that makes copies; counts, distances and angles are formulas.
#[derive(Clone, Debug, PartialEq)]
pub enum Copies {
    Row { count: String, step: [String; 3] },
    Grid { count: [String; 2], step: [String; 2] },
    /// `count` round an axis through `centre`; `sweep` empty: the whole circle, evenly.
    Circle { count: String, centre: [String; 2], sweep: Option<String>, axis: Axis },
    /// The body and its image across the plane at `at` on the axis.
    Mirror { axis: Axis, at: String },
}

fn letter(a: Axis) -> &'static str {
    match a {
        Axis::X => "x",
        Axis::Y => "y",
        Axis::Z => "z",
    }
}

impl Copies {
    /// As the line of the body says it.
    pub fn clause(&self) -> String {
        match self {
            Copies::Row { count, step: [x, y, z] } => format!("array({count}, {x}, {y}, {z})"),
            Copies::Grid { count: [nx, ny], step: [dx, dy] } => format!("grid({nx}, {ny}, {dx}, {dy})"),
            Copies::Circle { count, centre: [a, b], sweep, axis } => {
                let sweep = sweep.as_ref().map_or(String::new(), |s| format!(", {s}"));
                let axis = if *axis == Axis::Z { String::new() } else { format!(", {}", letter(*axis)) };
                format!("polar({count}, {a}, {b}{sweep}{axis})")
            }
            Copies::Mirror { axis, at } => format!("mirror({}, {at})", letter(*axis)),
        }
    }

    fn read(word: &str, args: &str) -> Option<Copies> {
        let v = split_top(args);
        Some(match word {
            "array" => {
                let [count, x, y, z] = v.try_into().ok()?;
                Copies::Row { count, step: [x, y, z] }
            }
            "grid" => {
                let [nx, ny, dx, dy] = v.try_into().ok()?;
                Copies::Grid { count: [nx, ny], step: [dx, dy] }
            }
            "polar" => {
                let (v, axis) = axis_last(v, &[4, 5]);
                let mut v = v.into_iter();
                let (count, a, b) = (v.next()?, v.next()?, v.next()?);
                Copies::Circle { count, centre: [a, b], sweep: v.next(), axis }
            }
            "mirror" => Copies::Mirror { axis: axis(&v.first()?.to_lowercase()).ok()?, at: v.get(1).cloned().unwrap_or_else(|| "0mm".into()) },
            _ => return None,
        })
    }
}

impl FamDoc {
    pub(super) fn copied(&self, body: &str) -> Result<Stmt, FamilyError> {
        let heads = ["extrude", "revolve", "sweep", "blend", "loft", "mesh"];
        let s = self.stmts().into_iter().find(|s| heads.contains(&s.head.as_str()) && s.name == body);
        s.ok_or_else(|| FamilyError::Param { name: body.into(), msg: "no such solid".into() })
    }

    /// The copies of a body, in the order they are made: each clause repeats all before it.
    pub fn copies(&self, body: &str) -> Result<Vec<Copies>, FamilyError> {
        let s = self.copied(body)?;
        let rest = s.text.split_once(char::is_whitespace).map_or("", |x| x.1);
        let it = super::items(rest).map_err(|msg| FamilyError::Param { name: body.into(), msg })?;
        Ok(it.iter().filter_map(|(w, a)| Copies::read(w, a.as_deref()?)).collect())
    }

    /// Repeats a body, with the copies it has already, after all that places it. One undo step.
    pub fn add_copies(&mut self, body: &str, c: &Copies) -> Result<(), FamilyError> {
        let s = self.copied(body)?;
        self.checked(body, c)?;
        self.replace_stmt(&s, &format!("{} {}", s.text.trim_end(), c.clause()))
    }

    /// Changes the `k`-th of [`Self::copies`], or takes it away. One undo step.
    pub fn set_copies(&mut self, body: &str, k: usize, c: Option<&Copies>) -> Result<(), FamilyError> {
        let s = self.copied(body)?;
        let bad = |msg: String| FamilyError::Param { name: body.into(), msg };
        if let Some(c) = c {
            self.checked(body, c)?;
        }
        let (head, rest) = s.text.split_once(char::is_whitespace).unwrap_or((s.text.as_str(), ""));
        let (mut out, mut n, mut done) = (vec![head.to_string()], 0, false);
        for (w, a) in super::items(rest).map_err(bad)? {
            if a.as_deref().is_some_and(|a| Copies::read(&w, a).is_some()) {
                n += 1;
                if n == k + 1 {
                    out.extend(c.map(Copies::clause));
                    done = true;
                    continue;
                }
            }
            out.push(a.map_or(w.clone(), |a| format!("{w}({a})")));
        }
        if !done {
            return Err(bad(format!("no copies {}", k + 1)));
        }
        self.replace_stmt(&s, &out.join(" "))
    }

    /// Typed text stays one clause: it may not end it and begin another.
    fn checked(&self, body: &str, c: &Copies) -> Result<(), FamilyError> {
        let bad = |msg: String| FamilyError::Param { name: body.into(), msg };
        let text = c.clause();
        let it = super::items(&text).map_err(bad)?;
        let same = matches!(it.as_slice(), [(w, Some(a))] if Copies::read(w, a).as_ref() == Some(c));
        if !same {
            return Err(bad(format!("'{text}' is not a whole formula in each place")));
        }
        repeat::clauses(&text).map(drop).map_err(bad)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component::{drag, gen, grab, parts, Built, Lod};

    const TABLE: &str = "family Table\nparam W length type 1.2m\nparam D length type 800mm\nparam S length type 60mm\n\
        extrude Top rect(0, 0, W, D) z(720mm, 750mm)\nextrude Leg rect(0, 0, S, S) z(0, 720mm) mat(\"Oak\")   # one leg\n";

    fn t(s: &str) -> String {
        s.to_string()
    }

    fn built(d: &FamDoc) -> Built {
        drag::shape(&d.family().unwrap(), &[], &[], Lod::Medium).unwrap()
    }

    /// Lower corners of the copies of a body, in millimetres.
    fn corners(b: &Built, name: &str) -> Vec<[i64; 2]> {
        let mut out = vec![];
        for k in (0..b.parts.len()).filter(|&k| b.parts[k].name == name) {
            let of = b.mesh.triangles.iter().zip(&b.mesh.face_of).filter(|x| *x.1 as usize == k).flat_map(|x| *x.0);
            let at = of.fold([f64::MAX; 2], |a, i| {
                let p = b.mesh.positions[i as usize];
                [a[0].min(p.x), a[1].min(p.y)]
            });
            out.push(at.map(|v| (v * 1000.0).round() as i64));
        }
        out.sort();
        out
    }

    #[test]
    fn four_legs_are_one_body_with_one_size() {
        let mut d = FamDoc::new(TABLE);
        d.add_copies("Leg", &Copies::Mirror { axis: Axis::X, at: t("W / 2") }).unwrap();
        d.add_copies("Leg", &Copies::Mirror { axis: Axis::Y, at: t("D / 2") }).unwrap();
        let b = built(&d);
        assert_eq!(corners(&b, "Leg"), [[0, 0], [0, 740], [1140, 0], [1140, 740]]);
        // the inner side of the far leg, in plan from below the top: pulled inwards, all grow
        let f = d.family().unwrap();
        let m = grab::Moves::find(&f, &[], &[], Lod::Medium).unwrap();
        let (from, to) = (grab::Ray::front(1.141, 0.3), grab::Ray::front(1.121, 0.3));
        let (face, pulls) = m.under(&from, grab::Reach::flat(0.005)).unwrap();
        assert!(face.name == "Leg", "{face:?}");
        let p = pulls.iter().find(|p| p.what == grab::What::Param(t("S"))).unwrap().clone().held_by(&from);
        let (v, _) = p.aim(&f, &to, 0.01).unwrap();
        d.set_pulled(None, &p.what, v).unwrap();
        assert_eq!(corners(&built(&d), "Leg"), [[0, 0], [0, 720], [1120, 0], [1120, 720]]);
        for _ in 0..3 {
            d.undo();
        }
        assert_eq!(d.text(), TABLE, "one step each");
    }

    #[test]
    fn a_body_is_repeated_in_a_row_a_grid_and_a_circle() {
        let mut d = FamDoc::new(TABLE);
        let row = |n: &str| Copies::Row { count: t(n), step: [t("300mm"), t("0mm"), t("0mm")] };
        // the count follows the width
        d.add_copies("Leg", &row("floor((W - S) / 300mm) + 1")).unwrap();
        assert_eq!(corners(&built(&d), "Leg").len(), 4);
        d.set_param("W", crate::component::Kind::Length, false, "1.6m").unwrap();
        assert_eq!(corners(&built(&d), "Leg"), [[0, 0], [300, 0], [600, 0], [900, 0], [1200, 0], [1500, 0]]);
        let grid = Copies::Grid { count: [t("2"), t("3")], step: [t("W - S"), t("200mm")] };
        d.set_copies("Leg", 0, Some(&grid)).unwrap();
        assert_eq!(d.copies("Leg").unwrap(), [grid]);
        assert_eq!(corners(&built(&d), "Leg").len(), 6);
        let circle = Copies::Circle { count: t("4"), centre: [t("1m"), t("0mm")], sweep: None, axis: Axis::Z };
        d.set_copies("Leg", 0, Some(&circle)).unwrap();
        assert_eq!(corners(&built(&d), "Leg"), [[0, 0], [940, -1000], [1000, 940], [1940, -60]]);
        let half = Copies::Circle { count: t("3"), centre: [t("1m"), t("0mm")], sweep: Some(t("180deg")), axis: Axis::Y };
        d.add_copies("Leg", &half).unwrap();
        assert_eq!(d.copies("Leg").unwrap(), [circle, half], "one after the other");
        d.set_copies("Leg", 1, None).unwrap();
        d.set_copies("Leg", 0, None).unwrap();
        assert!(d.copies("Leg").unwrap().is_empty() && d.text().contains("z(0, 720mm) mat(\"Oak\")\n"), "{}", d.text());
        assert!(d.set_copies("Leg", 0, None).is_err() && d.copies("Nobody").is_err());
    }

    #[test]
    fn copies_take_whole_formulas_only() {
        let mut d = FamDoc::new(TABLE);
        for n in ["2) void array(2", "2, 3", "", "(2"] {
            let c = Copies::Row { count: t(n), step: [t("0mm"), t("1m"), t("0mm")] };
            assert!(d.add_copies("Leg", &c).is_err(), "{n}");
        }
        assert!(d.add_copies("Leg", &Copies::Mirror { axis: Axis::X, at: t("Nothing") }).is_err());
        assert_eq!(d.text(), TABLE);
    }

    #[test]
    fn copies_of_older_families_are_read_and_written_as_they_are() {
        let own = "family Old\nextrude A rect(0, 0, 1m, 1m) z(0, 1m) turn(10deg) array(2, 2m, 0, 0) move(1m, 0, 0) mirror(y) polar(3, 0, 9m, x)\n\
                   extrude B rect(0, 0, 1m, 1m) z(0, 1m) polar(3, 0, 9m, 90deg) each(i, 2) move(0, 0, i * 2m) flip(x, 1m) grid(2, 2, 3m, 3m)\n";
        let mut seen = 0;
        for text in gen::catalog().into_iter().chain(parts::sources().into_iter().map(|s| t(s.1))).chain([t(own)]) {
            let mut d = FamDoc::new(text);
            let was = d.family().unwrap();
            for s in &was.solids {
                // a body made from a hole or a nested block has no line of its own
                let Ok(all) = d.copies(&s.name) else { continue };
                for (k, c) in all.iter().enumerate() {
                    d.set_copies(&s.name, k, Some(c)).unwrap();
                    seen += 1;
                }
                assert_eq!(d.copies(&s.name).unwrap(), all);
            }
            assert!(d.family().unwrap().solids == was.solids, "{}", was.name);
        }
        assert!(seen >= 5, "{seen}");
    }
}
