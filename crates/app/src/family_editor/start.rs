// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The ways to start a family: draw a shape, copy one, describe it, or take the selection.

use std::collections::HashMap;

use ddc_geom::component::doc::FamDoc;
use ddc_geom::component::{thumb, Category, Family, Hosting};
use ddc_ui::theme::{space, Role};
use ddc_ui::widgets::{Button, TextField};
use ddc_ui::{Catalog, Theme};
use egui::{self, RichText};

use super::tabs::pick_idx;
use super::{Action, Project, HOSTS};
use crate::off_why::Why as _;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    Empty,
    Box,
    Round,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Project(i64),
    Library(&'static str),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Begin {
    Draw(Shape),
    Sketch,
    Copy(Source),
    Describe(String),
    Selection,
}

#[derive(Default)]
pub struct Form {
    pub name: String,
    /// None: generic.
    pub category: Option<Category>,
    /// None: stands free.
    pub host: Option<Hosting>,
    describe: String,
    search: String,
    library: Option<Vec<(String, &'static str)>>,
    pictures: HashMap<String, Option<egui::TextureHandle>>,
}

impl Form {
    /// The typed name as a family name (spaces become `_`), else `fallback`.
    pub fn family_name(&self, fallback: &str) -> String {
        let n = self.name.trim();
        let n = if n.is_empty() { fallback.trim() } else { n };
        n.replace(char::is_whitespace, "_")
    }

    pub fn blank(&self, name: &str) -> FamDoc {
        FamDoc::blank(name, self.category.unwrap_or(Category::Generic), self.host.unwrap_or(Hosting::None))
    }
}

/// A new family with the first body already sized by named sizes, so that it resizes at once.
pub fn new_doc(form: &Form, name: &str, shape: Shape) -> FamDoc {
    let blank = form.blank(name);
    // below the ceiling the body hangs down
    let z = if form.host == Some(Hosting::Ceiling) { "z(-Height, 0)" } else { "z(0, Height)" };
    let planes = |w: &str, d: &str, half: &str| {
        format!(
            "ref Left x ~ -{half}\nref Right x ~ {half}\nref Front y ~ -{half}\nref Back y ~ {half}\n\
             eq Left CenterLR Right\neq Front CenterFB Back\ndim {w} Left Right\ndim {d} Front Back\n"
        )
    };
    let body = match shape {
        Shape::Empty => return blank,
        Shape::Box => format!(
            "param Width length type 600mm\nparam Depth length type 600mm\nparam Height length type 600mm\n{}\
             extrude Body rect(Left, Front, Right, Back) {z}\n",
            planes("Width", "Depth", "300mm")
        ),
        Shape::Round => format!(
            "param Diameter length type 400mm\nparam Height length type 600mm\n{}\
             extrude Body circle(0, 0, Diameter / 2) {z}\n",
            planes("Diameter", "Diameter", "200mm")
        ),
    };
    FamDoc::new(format!("{}{body}", blank.text()))
}

/// The text of `source` under another name; the original stays as it is.
pub fn copy_text(source: &str, name: &str) -> String {
    let mut lines: Vec<String> = source.lines().map(str::to_string).collect();
    let doc = FamDoc::new(source);
    if let Some(s) = doc.stmts().into_iter().find(|s| s.head == "family") {
        if s.first < lines.len() {
            lines[s.first] = format!("family {name}");
        }
    }
    lines.join("\n") + "\n"
}

fn library() -> Vec<(String, &'static str)> {
    ddc_model::library_sources()
        .into_iter()
        .filter_map(|s| Family::parse(s).ok().map(|f| (f.name, s)))
        .collect()
}

const PICTURE: f32 = 40.0;
const ROWS: usize = 6;

/// A small drawing of `text`; at most one new one is made a frame.
fn picture(ui: &mut egui::Ui, pictures: &mut HashMap<String, Option<egui::TextureHandle>>, made: &mut bool, key: &str, text: impl FnOnce() -> Option<String>) {
    if !pictures.contains_key(key) {
        if *made {
            ui.ctx().request_repaint();
        } else {
            *made = true;
            let n = thumb::SIZE;
            let tex = text()
                .and_then(|t| Family::parse(&t).ok())
                .and_then(|f| thumb::thumbnail(&f, n).ok())
                .map(|rgba| {
                    let img = egui::ColorImage::from_rgba_unmultiplied([n as usize, n as usize], &rgba);
                    ui.ctx().load_texture(format!("g11.start.{key}"), img, egui::TextureOptions::LINEAR)
                });
            pictures.insert(key.to_string(), tex);
        }
    }
    match pictures.get(key).and_then(Option::as_ref) {
        Some(t) => {
            ui.image((t.id(), egui::vec2(PICTURE, PICTURE)));
        }
        None => {
            ui.allocate_space(egui::vec2(PICTURE, PICTURE));
        }
    }
}

/// What it is and where it sits: both can be changed later in the header.
pub fn what_and_where(ui: &mut egui::Ui, th: &Theme, cat: &Catalog, form: &mut Form) {
    let cats: Vec<String> = Category::ALL
        .iter()
        .map(|k| crate::shell::panels::library_win::category_label(cat, k.name()))
        .collect();
    let now = form.category.unwrap_or(Category::Generic);
    let mut i = Category::ALL.iter().position(|k| *k == now).unwrap_or(0);
    ui.horizontal(|ui| {
        let l = cat.t("fe.start.what");
        ui.label(RichText::new(&l).color(th.c("text.secondary")));
        ddc_ui::widgets::field::in_row_named(&l, || pick_idx(ui, th, "g11.fe.start.cat", &mut i, &cats));
    });
    form.category = Category::ALL.get(i).copied();
    let hosts: Vec<String> = HOSTS.iter().map(|k| cat.t(&format!("fe.host.{}", k.name()))).collect();
    let now = form.host.unwrap_or(Hosting::None);
    let mut h = HOSTS.iter().position(|k| *k == now).unwrap_or(0);
    ui.horizontal(|ui| {
        let l = cat.t("fe.start.where");
        ui.label(RichText::new(&l).color(th.c("text.secondary")));
        ddc_ui::widgets::field::in_row_named(&l, || pick_idx(ui, th, "g11.fe.start.host", &mut h, &hosts));
    });
    form.host = HOSTS.get(h).copied();
}

fn title(ui: &mut egui::Ui, th: &Theme, cat: &Catalog, key: &str) {
    ui.label(RichText::new(cat.t(key)).font(th.font(Role::Title)));
}

pub fn show(ui: &mut egui::Ui, th: &Theme, cat: &Catalog, form: &mut Form, project: &Project, acts: &mut Vec<Action>) {
    let mut made = false;
    ui.add_space(space::SM);
    title(ui, th, cat, "fe.start.new_title");
    let name_l = cat.t("fe.name.label");
    TextField::new(&mut form.name)
        .id_salt("g11.fe.start.name")
        .labelled_by(egui::Id::new("g11.fe.start.name.lbl"), &name_l)
        .hint(&name_l)
        .width(280.0)
        .show(ui, th);
    what_and_where(ui, th, cat, form);
    ui.add_space(space::SM);
    crate::ui_kit::columns(ui, 4, |cols| {
        let ui = &mut cols[0];
        title(ui, th, cat, "fe.start.draw");
        for (shape, key) in [(Shape::Box, "fe.start.box"), (Shape::Round, "fe.start.round")] {
            ui.horizontal(|ui| {
                picture(ui, &mut form.pictures, &mut made, key, || {
                    Some(new_doc(&Form::default(), "Shape", shape).text().to_string())
                });
                if Button::secondary(&cat.t(key)).show(ui, th).clicked() {
                    acts.push(Action::Begin(Begin::Draw(shape)));
                }
            });
        }
        if Button::secondary(&cat.t("fe.start.sketch")).show(ui, th).clicked() {
            acts.push(Action::Begin(Begin::Sketch));
        }

        let ui = &mut cols[1];
        title(ui, th, cat, "fe.start.copy");
        let find = cat.t("family_editor.search");
        TextField::new(&mut form.search)
            .id_salt("g11.fe.start.search")
            .labelled_by(egui::Id::new("g11.fe.start.search.lbl"), &find)
            .hint(&find)
            .show(ui, th);
        let q = form.search.trim().to_lowercase();
        let lib = form.library.get_or_insert_with(library);
        let own = project.families.iter().rev().map(|(id, n)| (Source::Project(*id), n.clone()));
        let built_in = lib
            .iter()
            .filter(|(n, _)| !project.families.iter().any(|f| f.1 == *n))
            .map(|(n, s)| (Source::Library(*s), n.clone()));
        let rows: Vec<(Source, String)> = own
            .chain(built_in)
            .filter(|(_, n)| n.to_lowercase().contains(&q))
            .take(ROWS)
            .collect();
        for (source, name) in rows {
            ui.horizontal(|ui| {
                // a project family's text is read only when it is copied
                if let Source::Library(s) = &source {
                    picture(ui, &mut form.pictures, &mut made, &name, || Some(s.to_string()));
                }
                if Button::quiet(&name.replace('_', " ")).show(ui, th).clicked() {
                    acts.push(Action::Begin(Begin::Copy(source.clone())));
                }
            });
        }

        let ui = &mut cols[2];
        title(ui, th, cat, "fe.start.describe");
        let hint = cat.t("fe.start.describe_hint");
        let r = ui.add(
            egui::TextEdit::multiline(&mut form.describe)
                .hint_text(hint.clone())
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        );
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, &hint));
        let text = form.describe.trim().to_string();
        let r = ui
            .add_enabled_ui(!text.is_empty(), |ui| Button::primary(&cat.t("fe.name.create")).show(ui, th))
            .inner;
        if r.why_hover(cat.t("fe.start.describe_hint")).clicked() {
            acts.push(Action::Begin(Begin::Describe(text)));
        }

        let ui = &mut cols[3];
        title(ui, th, cat, "fe.start.selection");
        ui.label(RichText::new(cat.t("fe.start.selection_note")).color(th.c("text.secondary")));
        let none = cat.t("fe.start.selection_none");
        let r = ui
            .add_enabled_ui(project.selected > 0, |ui| {
                Button::secondary(&cat.t("fe.start.selection")).show(ui, th)
            })
            .inner;
        if r.why_hover(none.clone()).clicked() {
            acts.push(Action::Begin(Begin::Selection));
        }
        if project.selected == 0 {
            ui.label(RichText::new(none).color(th.c("text.secondary")));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(d: &FamDoc) -> [f64; 3] {
        let e = super::super::Eval::compute(d.text(), None);
        assert!(e.error.is_none(), "{:?}\n{}", e.error, d.text());
        let b = e.built.expect("built").bbox;
        let s = b[1] - b[0];
        [s.x, s.y, s.z]
    }

    #[test]
    fn a_started_shape_resizes_by_its_named_sizes() {
        let form = Form::default();
        let mut d = new_doc(&form, "T", Shape::Box);
        assert!((size(&d)[0] - 0.6).abs() < 1e-6);
        d.set_text(d.text().replace("param Width length type 600mm", "param Width length type 900mm")).unwrap();
        let s = size(&d);
        assert!((s[0] - 0.9).abs() < 1e-6 && (s[1] - 0.6).abs() < 1e-6, "{s:?}");
        let r = size(&new_doc(&form, "R", Shape::Round));
        assert!((r[0] - 0.4).abs() < 1e-2 && (r[2] - 0.6).abs() < 1e-6, "{r:?}");
    }

    #[test]
    fn what_it_is_and_where_it_sits_go_into_the_family() {
        let form = Form { category: Some(Category::Furniture), host: Some(Hosting::Ceiling), ..Default::default() };
        let d = new_doc(&form, "Lamp", Shape::Box);
        let f = d.family().unwrap();
        assert_eq!((f.category, f.hosting), (Category::Furniture, Hosting::Ceiling));
        assert!(d.text().contains("z(-Height, 0)"), "{}", d.text());
    }

    #[test]
    fn a_copy_has_the_new_name_and_the_same_sizes() {
        let src = new_doc(&Form::default(), "Old", Shape::Box);
        let d = FamDoc::new(copy_text(src.text(), "New_one"));
        assert_eq!(d.family().unwrap().name, "New_one");
        assert_eq!(size(&d), size(&src));
        for s in ddc_model::library_sources() {
            assert_eq!(FamDoc::new(copy_text(s, "Copy_of")).family().unwrap().name, "Copy_of");
        }
    }
}
