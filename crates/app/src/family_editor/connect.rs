// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Connection points: where pipes, ducts, trays and conduits join the family.

use ddc_geom::component::doc::{Connection, FamDoc};
use ddc_geom::component::Family;
use ddc_geom::mep::{Domain, SystemKind};

use ddc_ui::theme::{space, Role};
use ddc_ui::widgets::{self, Button, TextField};
use ddc_ui::{Catalog, Theme};
use egui::{self, RichText};

use super::tabs::menu_rows;
use super::Session;

#[derive(Default)]
pub struct Form {
    /// Text the fields were filled from.
    from: String,
    rows: Vec<Connection>,
}

/// The faces a connection can sit on, with the way it then points.
const FACES: [(&str, [i8; 3]); 6] = [
    ("fe.conn.left", [-1, 0, 0]),
    ("fe.conn.right", [1, 0, 0]),
    ("fe.conn.front", [0, -1, 0]),
    ("fe.conn.back", [0, 1, 0]),
    ("fe.conn.top", [0, 0, 1]),
    ("fe.conn.bottom", [0, 0, -1]),
];

fn face_of(dir: &[String; 3]) -> Option<usize> {
    let v: Vec<i8> = dir.iter().filter_map(|x| x.trim().parse().ok()).collect();
    FACES.iter().position(|f| v == f.1)
}

fn between(a: &str, b: &str) -> String {
    format!("(({a}) + ({b})) / 2")
}

/// The middle of a face of the body, as formulas of its edges so the point stays on the face.
fn on_face(doc: &FamDoc, body: Option<&str>, face: usize) -> [String; 3] {
    let zero = || "0mm".to_string();
    let clauses = body.and_then(|b| doc.solid_clauses(b).ok()).unwrap_or_default();
    let of = |word: &str| clauses.iter().find(|c| c.0 == word).map(|c| c.1.as_slice());
    let (x0, x1, y0, y1) = match (of("rect"), of("circle")) {
        (Some([a, b, c, d]), _) => (a.clone(), c.clone(), b.clone(), d.clone()),
        (_, Some([cx, cy, r])) => (
            format!("({cx}) - ({r})"),
            format!("({cx}) + ({r})"),
            format!("({cy}) - ({r})"),
            format!("({cy}) + ({r})"),
        ),
        _ => (zero(), zero(), zero(), zero()),
    };
    let (z0, z1) = match of("z") {
        Some([a, b]) => (a.clone(), b.clone()),
        _ => (zero(), zero()),
    };
    let mut at = [between(&x0, &x1), between(&y0, &y1), between(&z0, &z1)];
    match face {
        0 => at[0] = x0,
        1 => at[0] = x1,
        2 => at[1] = y0,
        3 => at[1] = y1,
        4 => at[2] = z1,
        _ => at[2] = z0,
    }
    at
}

/// A new pipe connection on that face, under the first free name.
pub(super) fn new_on(doc: &FamDoc, f: &Family, body: Option<&str>, face: usize) -> Connection {
    let taken = |n: &str| f.connectors.iter().any(|c| c.name == n);
    let n = (1..).find(|n| !taken(&format!("C{n}"))).unwrap_or(1);
    let dir = FACES.get(face).map_or([0, 0, 1], |x| x.1);
    Connection {
        name: format!("C{n}"),
        domain: Domain::Pipe.name().into(),
        system: None,
        side: None,
        at: on_face(doc, body, face),
        dir: dir.map(|v| v.to_string()),
        size: vec!["50mm".into()],
    }
}

/// The button that adds a connection on a chosen face of `body`.
pub(super) fn add(ui: &mut egui::Ui, th: &Theme, cat: &Catalog, s: &mut Session, f: &Family, body: Option<&str>) {
    let r = Button::secondary(&cat.t("fe.conn.add")).show(ui, th);
    let faces: Vec<String> = FACES.iter().map(|x| cat.t(x.0)).collect();
    if let Some(face) = menu_rows(&r, th, &faces) {
        let c = new_on(&s.doc, f, body, face);
        let res = s.doc.set_connection(&c);
        s.apply(cat, res);
    }
}

/// A button showing the choice; the place of the one picked.
fn choose(ui: &mut egui::Ui, th: &Theme, label: &str, now: &str, options: &[String]) -> Option<usize> {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).color(th.c("text.secondary")));
        let r = Button::quiet(now).show(ui, th);
        menu_rows(&r, th, options)
    })
    .inner
}

fn field(ui: &mut egui::Ui, th: &Theme, salt: (usize, usize), label: &str, text: &mut String) -> bool {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).color(th.c("text.secondary")));
        TextField::new(text)
            .id_salt(("g11.fe.conn", salt))
            .labelled_by(egui::Id::new(("g11.fe.conn.lbl", salt)), label)
            .width(180.0)
            .show(ui, th)
            .committed
    })
    .inner
}

pub(super) fn show(ui: &mut egui::Ui, th: &Theme, cat: &Catalog, s: &mut Session, f: &Family) {
    if s.f.conn.from != s.doc.text() {
        s.f.conn.rows = f.connectors.iter().filter_map(|c| s.doc.connection(&c.name).ok()).collect();
        s.f.conn.from = s.doc.text().to_string();
    }
    if s.f.conn.rows.is_empty() {
        super::tabs::hint(ui, th, cat, "fe.conn.none");
    }
    let domains: Vec<String> = Domain::ALL.iter().map(|d| cat.t(&format!("sch.val.{}", d.name()))).collect();
    let systems: Vec<String> = std::iter::once(cat.t("fe.conn.unstated"))
        .chain(SystemKind::ALL.iter().map(|k| cat.t(&format!("mep.kind.{}", k.name()))))
        .collect();
    let flows = [cat.t("fe.conn.unstated"), cat.t("fe.conn.inlet"), cat.t("fe.conn.outlet")];
    let shapes = [cat.t("fe.start.round"), cat.t("fe.conn.rectangular")];
    let faces: Vec<String> = FACES.iter().map(|x| cat.t(x.0)).collect();
    let (mut write, mut remove) = (None, None);
    for (i, row) in s.f.conn.rows.iter_mut().enumerate() {
        let before = row.clone();
        ui.add_space(space::SM);
        ui.horizontal(|ui| {
            ui.label(RichText::new(f.label(&row.name)).font(th.font(Role::Title)));
            if widgets::close_button(ui, &cat.t("fe.remove")).clicked() {
                remove = Some(row.name.clone());
            }
        });
        let mut entered = false;
        let now = Domain::parse(&row.domain).and_then(|d| Domain::ALL.iter().position(|x| *x == d));
        if let Some(d) = choose(ui, th, &cat.t("fe.conn.carries"), now.and_then(|n| domains.get(n)).map_or("", String::as_str), &domains) {
            row.domain = Domain::ALL.get(d).map_or(row.domain.clone(), |d| d.name().into());
            entered = true;
        }
        let now = row.system.as_deref().and_then(SystemKind::parse).and_then(|k| SystemKind::ALL.iter().position(|x| *x == k));
        if let Some(k) = choose(ui, th, &cat.t("fe.conn.system"), &systems[now.map_or(0, |n| n + 1)], &systems) {
            row.system = k.checked_sub(1).and_then(|k| SystemKind::ALL.get(k)).map(|k| k.name().into());
            entered = true;
        }
        let now = match row.side.as_deref() {
            Some("inlet") => 1,
            Some("outlet") => 2,
            _ => 0,
        };
        if let Some(k) = choose(ui, th, &cat.t("fe.conn.flow"), &flows[now], &flows) {
            row.side = [None, Some("inlet"), Some("outlet")][k.min(2)].map(str::to_string);
            entered = true;
        }
        let face = face_of(&row.dir).and_then(|n| faces.get(n)).cloned().unwrap_or_else(|| row.dir.join(", "));
        if let Some(n) = choose(ui, th, &cat.t("fe.conn.points"), &face, &faces) {
            row.dir = FACES.get(n).map_or_else(|| row.dir.clone(), |x| x.1.map(|v| v.to_string()));
            entered = true;
        }
        let rect = row.size.len() == 2;
        if let Some(k) = choose(ui, th, &cat.t("fe.conn.shape"), &shapes[usize::from(rect)], &shapes) {
            let first = row.size.first().cloned().unwrap_or_default();
            row.size = vec![first; k.min(1) + 1];
            entered = true;
        }
        let two = row.size.len() == 2;
        for (n, value) in row.size.iter_mut().enumerate() {
            let key = match (two, n) {
                (false, _) => "fe.conn.diameter",
                (true, 0) => "fe.conn.width",
                _ => "fe.conn.height",
            };
            entered |= field(ui, th, (i, n), &cat.t(key), value);
        }
        for (n, (axis, value)) in ["X", "Y", "Z"].into_iter().zip(row.at.iter_mut()).enumerate() {
            entered |= field(ui, th, (i, n + 2), axis, value);
        }
        if entered && *row != before {
            write = Some(row.clone());
        }
    }
    ui.add_space(space::SM);
    let body = s.view.body.clone().or_else(|| f.solids.first().map(|x| x.name.clone()));
    add(ui, th, cat, s, f, body.as_deref());
    if let Some(name) = remove {
        if let Some(t) = s.doc.stmts().into_iter().find(|t| t.head == "connector" && t.name == name) {
            let r = s.doc.remove_stmt(&t);
            s.apply(cat, r);
        }
    } else if let Some(c) = write {
        let r = s.doc.set_connection(&c);
        s.apply(cat, r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::start::{new_doc, Form as Start, Shape};

    #[test]
    fn a_connection_stays_on_its_face_when_the_size_changes() {
        let mut d = new_doc(&Start::default(), "Pump", Shape::Box);
        let f = Family::parse(d.text()).unwrap();
        let c = new_on(&d, &f, Some("Body"), 1);
        d.set_connection(&c).unwrap();
        assert_eq!(d.connection("C1").unwrap(), c);
        assert_eq!(face_of(&c.dir), Some(1));
        let x = |d: &FamDoc| {
            let r = super::super::Eval::compute(d.text(), None);
            r.family.unwrap().ports(&r.resolved.unwrap()).unwrap()[0].at.x
        };
        let was = x(&d);
        let line = d.text().replace("param Width length type 600mm", "param Width length type 900mm");
        d.set_text(line).unwrap();
        assert!(x(&d) > was, "{}", d.text());
        d.undo();
        d.undo();
        assert!(Family::parse(d.text()).unwrap().connectors.is_empty(), "one step");
    }
}
