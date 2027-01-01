// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The thing clicked on the drawing, a body or a dimension, and its panel.

use ddc_geom::component::doc::{self, Stmt};
use ddc_geom::component::ext::Cons;
use ddc_geom::component::{Built, Family, Value};
use ddc_geom::V3;
use ddc_ui::theme::Role;
use ddc_ui::widgets::field::NumberFormat;
use ddc_ui::widgets::{self, Button, TextField};
use ddc_ui::{Catalog, Theme};
use egui::{self, RichText};

use super::tabs::{menu_rows, num_parts, part_color, plain_dim, trial_value, unit_of};
use super::{Project, Session, Tab};

#[derive(Default)]
pub struct Form {
    /// Text, thing, type, units and language the fields were filled from.
    from: String,
    name: String,
    vals: Vec<String>,
}

const WIDTH: f32 = 180.0;

/// The body under the plan point; another one under the same point when `now` is already there,
/// so that a leg below a table top is reached by a second click.
pub(super) fn at(built: &Built, origin: V3, p: [f64; 2], now: Option<&str>) -> Option<String> {
    let mesh = &built.mesh;
    let mut hit: Vec<(usize, f64)> = vec![];
    for (t, tri) in mesh.triangles.iter().enumerate() {
        let q: Vec<V3> = tri.iter().filter_map(|i| mesh.positions.get(*i as usize).copied()).collect();
        let (Some(part), [a, b, c]) = (mesh.face_of.get(t).map(|f| *f as usize), &q[..]) else { continue };
        let side = |u: &V3, v: &V3| (v.x - u.x) * (p[1] - u.y - origin.y) - (v.y - u.y) * (p[0] - u.x - origin.x);
        let (d1, d2, d3) = (side(a, b), side(b, c), side(c, a));
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        let inside = (d1 >= 0.0 && d2 >= 0.0 && d3 >= 0.0) || (d1 <= 0.0 && d2 <= 0.0 && d3 <= 0.0);
        if area.abs() < 1e-12 || !inside {
            continue;
        }
        let top = a.z.max(b.z).max(c.z);
        match hit.iter_mut().find(|h| h.0 == part) {
            Some(h) => h.1 = h.1.max(top),
            None => hit.push((part, top)),
        }
    }
    let volume = |i: usize| built.parts.get(i).map_or(0.0, |x| x.volume);
    hit.sort_by(|a, b| b.1.total_cmp(&a.1).then(volume(a.0).total_cmp(&volume(b.0))));
    let names: Vec<&str> = hit.iter().filter_map(|h| built.parts.get(h.0).map(|x| x.name.as_str())).collect();
    let next = now.and_then(|n| names.iter().position(|x| *x == n)).map_or(0, |i| (i + 1) % names.len());
    names.get(next).map(|s| s.to_string())
}

/// Plan rectangle of the body: least x, least y, greatest x, greatest y.
pub(super) fn bounds(built: &Built, origin: V3, name: &str) -> Option<[f64; 4]> {
    let part = built.parts.iter().position(|p| p.name == name)?;
    let mesh = &built.mesh;
    let mut b: Option<[f64; 4]> = None;
    for (t, tri) in mesh.triangles.iter().enumerate() {
        if mesh.face_of.get(t).is_none_or(|f| *f as usize != part) {
            continue;
        }
        for q in tri.iter().filter_map(|i| mesh.positions.get(*i as usize)) {
            let (x, y) = (q.x + origin.x, q.y + origin.y);
            let r = b.get_or_insert([x, y, x, y]);
            *r = [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)];
        }
    }
    b
}

fn edge_key(clause: &str, arg: usize) -> Option<&'static str> {
    let keys: &[&str] = match clause {
        "rect" => &["fe.pick.left", "fe.pick.front", "fe.pick.right", "fe.pick.back"],
        "circle" => &["fe.pick.centre_x", "fe.pick.centre_y", "fe.pick.radius"],
        "z" => &["fe.solid.z0", "fe.solid.z1"],
        _ => &[],
    };
    keys.get(arg).copied()
}

/// One labelled field; true when its text was entered and differs from `was`.
fn field(ui: &mut egui::Ui, th: &Theme, salt: (&str, usize), label: &str, text: &mut String, unit: &str, was: &str) -> bool {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).color(th.c("text.secondary")));
        TextField::new(text)
            .id_salt(salt)
            .labelled_by(egui::Id::new(("g11.fe.pick.lbl", salt)), label)
            .unit(unit)
            .width(WIDTH)
            .show(ui, th)
            .committed
    })
    .inner
        && text.trim() != was.trim()
}

/// The edge is a guide line, fixed or free.
fn on_guide(f: &Family, edge: &str) -> bool {
    let edge = edge.trim();
    f.refs.iter().any(|r| r.name == edge) || f.ext.free_refs.iter().any(|r| r.name == edge)
}

/// A number with or without its unit, not a formula; a bare zero is a place, not a size.
fn plain_number(text: &str) -> bool {
    let t = text.trim();
    let digits = t.trim_end_matches(|c: char| c.is_alphabetic() || c == ' ');
    t != "0" && !digits.is_empty() && digits.parse::<f64>().is_ok()
}

/// Title and the close button; true when closed.
fn head(ui: &mut egui::Ui, th: &Theme, cat: &Catalog, title: &str) -> bool {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).font(th.font(Role::Title)));
        widgets::close_button(ui, &cat.t("fe.pick.close")).clicked()
    })
    .inner
}

/// The panel of the picked thing; false when nothing is picked and the tabs are shown.
pub(super) fn panel(ui: &mut egui::Ui, th: &Theme, cat: &Catalog, s: &mut Session, project: &Project) -> bool {
    let Some(f) = s.eval.family.clone() else { return false };
    let key = |thing: &str, s: &Session| format!("{thing}\n{}\n{:?}\n{}\n{:?}", s.doc.text(), s.ty, project.imperial, cat.lang);
    if let Some(name) = s.view.body.clone() {
        if f.solids.iter().any(|x| x.name == name) {
            let k = key(&name, s);
            body(ui, th, cat, s, &f, project, &name, k);
            return true;
        }
        s.view.body = None;
    }
    if let Some(i) = s.view.dim {
        if let Some(Cons::Dim { a, b, .. }) = f.ext.cons.get(i) {
            let (a, b) = (a.clone(), b.clone());
            let k = key(&format!("{a} {b}"), s);
            dimension(ui, th, cat, s, &f, project.imperial, &a, &b, k);
            return true;
        }
        s.view.dim = None;
    }
    false
}

fn problem(ui: &mut egui::Ui, s: &Session) {
    if let Some((true, why)) = &s.msg {
        crate::ui_kit::error_note(ui, why);
    }
}

#[allow(clippy::too_many_arguments)]
fn body(ui: &mut egui::Ui, th: &Theme, cat: &Catalog, s: &mut Session, f: &Family, project: &Project, name: &str, key: String) {
    let label = f.label(name).to_string();
    if head(ui, th, cat, &label) {
        s.view.body = None;
        return;
    }
    let clauses = s.doc.solid_clauses(name).unwrap_or_default();
    let mat = clauses
        .iter()
        .find(|c| c.0 == "mat")
        .and_then(|c| c.1.first())
        .map_or(String::new(), |m| m.trim().trim_matches('"').to_string());
    let sizes: Vec<(&str, usize, &str, &str)> = clauses
        .iter()
        .flat_map(|(c, args)| args.iter().enumerate().filter_map(move |(i, v)| edge_key(c, i).map(|k| (c.as_str(), i, k, v.as_str()))))
        .collect();
    // the name, the material, then the sizes
    if s.f.pick.from != key {
        s.f.pick.name = label.clone();
        s.f.pick.vals = std::iter::once(mat.clone()).chain(sizes.iter().map(|x| x.3.to_string())).collect();
        s.f.pick.from = key;
    }
    let renamed = field(ui, th, ("g11.fe.pick.name", 0), &cat.t("fe.col.name"), &mut s.f.pick.name, "", &label);
    let (mut size, mut make) = (None, None);
    for (n, (clause, i, k, was)) in sizes.iter().enumerate() {
        // an edge on a guide line moves with its dimension: typing a number would cut it loose
        if on_guide(f, was) {
            super::tabs::hint_text(ui, th, &cat.tf("fe.pick.by_dims", &[("edge", &cat.t(k))]));
            continue;
        }
        let Some(text) = s.f.pick.vals.get_mut(n + 1) else { break };
        if field(ui, th, ("g11.fe.pick.size", n), &cat.t(k), text, "", was) {
            size = Some((clause.to_string(), *i, text.clone()));
        }
        if plain_number(was) && Button::quiet(&cat.t("fe.pick.make_size")).show(ui, th).clicked() {
            make = Some((clause.to_string(), *i, format!("{label} {}", cat.t(k))));
        }
    }
    if !clauses.iter().any(|c| matches!(c.0.as_str(), "rect" | "circle")) {
        super::tabs::hint(ui, th, cat, "fe.pick.sketched");
    }
    let mut material = None;
    ui.horizontal(|ui| {
        let Some(text) = s.f.pick.vals.first_mut() else { return };
        if field(ui, th, ("g11.fe.pick.mat", 0), &cat.t("fe.col.material"), text, "", &mat) {
            material = Some(text.clone());
        }
        if !project.materials.is_empty() {
            let r = Button::quiet(&cat.t("fe.pick.choose")).show(ui, th);
            if let Some(m) = menu_rows(&r, th, &project.materials).and_then(|i| project.materials.get(i)) {
                material = Some(m.clone());
            }
        }
    });
    part_color(ui, th, cat, s, name);
    super::copies::show(ui, th, cat, s, name);
    super::connect::add(ui, th, cat, s, f, Some(name));
    if renamed {
        let text = s.f.pick.name.clone();
        let r = s.doc.set_label(name, &text);
        s.apply(cat, r);
    } else if let Some((clause, i, title)) = make {
        let r = s.doc.add_arg_param(name, &clause, i, &title).map(drop);
        s.apply(cat, r);
    } else if let Some((clause, i, v)) = size {
        let r = s.doc.set_solid_arg(name, &clause, i, &v);
        s.apply(cat, r);
    } else if let Some(m) = material {
        let r = s.doc.set_solid_mat(name, Some(&m));
        s.apply(cat, r);
    }
    if Button::danger(&cat.t("fe.remove")).show(ui, th).clicked() {
        let stmt = s.doc.stmts().into_iter().find(|t| t.name == name && matches!(t.head.as_str(), "extrude" | "revolve" | "sweep" | "blend"));
        if let Some(t) = stmt {
            let r = s.doc.remove_stmt(&t);
            if r.is_ok() {
                s.view.body = None;
            }
            s.apply(cat, r);
        }
    }
    problem(ui, s);
}

/// The dimension statement between the planes `a` and `b`, and what it says the size is.
fn stated(s: &Session, a: &str, b: &str) -> Option<(Stmt, String)> {
    s.doc.stmts().into_iter().filter(|t| t.head == "dim").find_map(|t| {
        let w: Vec<&str> = t.text.split_whitespace().collect();
        let [_, value @ .., x, y] = &w[..] else { return None };
        (*x == a && *y == b).then(|| value.join(" ")).map(|v| (t.clone(), v))
    })
}

#[allow(clippy::too_many_arguments)]
fn dimension(ui: &mut egui::Ui, th: &Theme, cat: &Catalog, s: &mut Session, f: &Family, imperial: bool, a: &str, b: &str, key: String) {
    let Some((stmt, value)) = stated(s, a, b) else {
        s.view.dim = None;
        return;
    };
    let nf = NumberFormat::for_lang(cat.lang);
    let param = f.param(&value);
    let title = match param {
        Some(p) => f.label(&p.name).to_string(),
        None => format!("{} – {}", f.label(a), f.label(b)),
    };
    if head(ui, th, cat, &title) {
        s.view.dim = None;
        return;
    }
    let kind = param.map_or(ddc_geom::component::Kind::Length, |p| p.kind);
    // a formula of the parameter is the way the size is set, not a value to type over
    let formula = s
        .doc
        .stmts()
        .into_iter()
        .find(|t| t.head == "param" && t.name == value)
        .and_then(|t| t.text.split_once('=').map(|x| x.1.trim().to_string()));
    let literal = plain_dim(&stmt);
    let now = s.eval.resolved.as_ref().and_then(|r| r.num(&value)).or(literal);
    let shown = now.map(|v| num_parts(kind, &Value::Num(v), imperial, NumberFormat { group: None, ..nf }).0);
    let was = match (param, literal) {
        (None, None) => value.clone(),
        _ => shown.unwrap_or_default(),
    };
    let expression = param.is_none() && literal.is_none();
    if s.f.pick.from != key {
        s.f.pick.name = param.map_or(String::new(), |p| f.label(&p.name).to_string());
        s.f.pick.vals = vec![was.clone()];
        s.f.pick.from = key;
    }
    let mut entered = None;
    if let Some(text) = &formula {
        super::tabs::hint_text(ui, th, &cat.tf("fe.pick.by_formula", &[("formula", text)]));
        if Button::secondary(&cat.t("fe.tab.params")).show(ui, th).clicked() {
            s.tab = Tab::Params;
            s.view.dim = None;
        }
    } else if let Some(text) = s.f.pick.vals.first_mut() {
        let unit = if expression { "" } else { unit_of(kind, imperial) };
        if field(ui, th, ("g11.fe.pick.dim", 0), &cat.t("fe.col.value"), text, unit, &was) {
            entered = Some(text.clone());
        }
    }
    let renamed = field(ui, th, ("g11.fe.pick.dimname", 0), &cat.t("fe.col.name"), &mut s.f.pick.name, "", param.map_or("", |p| f.label(&p.name)));
    if param.is_none() {
        super::tabs::hint(ui, th, cat, "fe.pick.name_it");
    }
    let name = s.f.pick.name.trim().to_string();
    if let Some(text) = entered {
        match param {
            Some(p) => match trial_value(p.kind, &text, nf, imperial) {
                Ok(Some(Value::Num(v))) => s.write_value(cat, &p.name, v),
                _ => s.msg = Some((true, cat.t("fe.flex.trial_bad"))),
            },
            None => {
                // a number keeps project units, anything else is a formula as typed
                let v = match trial_value(kind, &text, nf, imperial) {
                    Ok(Some(Value::Num(v))) => doc::mm(v),
                    _ => text,
                };
                let r = s.doc.replace_stmt(&stmt, &format!("dim {v} {a} {b}"));
                s.apply(cat, r);
            }
        }
    } else if renamed && !name.is_empty() {
        match (param, literal) {
            (Some(p), _) => {
                let r = s.doc.set_label(&p.name, &name);
                s.apply(cat, r);
            }
            (None, Some(at)) => {
                let r = s.doc.add_dim_param(&name, at, Ok(&stmt));
                s.apply(cat, r);
            }
            (None, None) => {}
        }
    }
    problem(ui, s);
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::start::{new_doc, Form as Start, Shape};
    use ddc_geom::component::doc::FamDoc;

    fn built(d: &FamDoc) -> Built {
        super::super::Eval::compute(d.text(), None).built.expect("built")
    }

    #[test]
    fn a_click_picks_a_body_and_a_second_one_the_body_under_it() {
        let mut d = new_doc(&Start::default(), "T", Shape::Box);
        d.add_stmt("extrude Leg rect(0, 0, 100mm, 100mm) z(-300mm, 0)").unwrap();
        let b = built(&d);
        let o = V3::default();
        let p = [0.05, 0.05];
        let first = at(&b, o, p, None).unwrap();
        assert_eq!(first, "Body");
        assert_eq!(at(&b, o, p, Some(&first)).unwrap(), "Leg");
        assert_eq!(at(&b, o, p, Some("Leg")).unwrap(), "Body");
        assert!(at(&b, o, [5.0, 5.0], None).is_none());
        let r = bounds(&b, o, "Leg").unwrap();
        assert!((r[2] - r[0] - 0.1).abs() < 1e-6, "{r:?}");
    }

    #[test]
    fn no_edge_of_a_started_box_is_typed_over() {
        let d = new_doc(&Start::default(), "T", Shape::Box);
        let f = Family::parse(d.text()).unwrap();
        let clauses = d.solid_clauses("Body").unwrap();
        let rect = clauses.iter().find(|c| c.0 == "rect").unwrap();
        assert!(rect.1.iter().all(|e| on_guide(&f, e)), "{:?}", rect.1);
        assert!(!on_guide(&f, "100mm"));
    }

    #[test]
    fn a_dimension_finds_its_statement() {
        let s = Session::new(new_doc(&Start::default(), "T", Shape::Box), None);
        assert_eq!(stated(&s, "Left", "Right").map(|x| x.1), Some("Width".to_string()));
        assert!(stated(&s, "Left", "Back").is_none());
    }
}
