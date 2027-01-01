// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The analytical energy model as a file: `data.export_gbxml` (gbXML 7.03) and `data.export_idf`
//! (EnergyPlus 24.2) in File > Export and the palette; `ddc open --export gbxml|idf` and the
//! assistant's `export_energy` tool write the same text (`ddc_io::energy`). The model is built on
//! a worker from a copy of the project, so the window stays live. The commands first show the
//! model: its surfaces, what is missing and what is left out. The task card shows the stage
//! and Cancel, and nothing is written when the export is cancelled or fails. The browser build
//! greys the rows (`web_files::OFF`): the file is written to a path.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ddc_io::energy::{Boundary, EnergyModel, P3};

use crate::editor::Editor;
use crate::jobs::{Progress, CANCELLED};
use crate::shell::EditorApp;
use crate::ui_kit as kit;

pub const GBXML: &str = "data.export_gbxml";
pub const IDF: &str = "data.export_idf";

/// Stages in the task card: the copy, the model, the file.
pub const STAGES: &[&str] = &["save.stage.snapshot", "energy.stage.build", "save.stage.write"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Gbxml,
    Idf,
}

impl Kind {
    pub fn of_command(id: &str) -> Option<Kind> {
        match id {
            GBXML => Some(Kind::Gbxml),
            IDF => Some(Kind::Idf),
            _ => None,
        }
    }

    pub fn command(self) -> &'static str {
        match self {
            Kind::Gbxml => GBXML,
            Kind::Idf => IDF,
        }
    }

    /// The extension a new file gets.
    pub fn ext(self) -> &'static str {
        match self {
            Kind::Gbxml => "gbxml",
            Kind::Idf => "idf",
        }
    }

    fn exts(self) -> &'static [&'static str] {
        match self {
            Kind::Gbxml => &["gbxml", "xml"],
            Kind::Idf => &["idf"],
        }
    }

    fn filter(self) -> &'static str {
        match self {
            Kind::Gbxml => "gbXML",
            Kind::Idf => "EnergyPlus IDF",
        }
    }

    /// The file's text and the model behind it.
    pub fn text(self, m: &ddc_model::Model) -> Result<(String, ddc_io::energy::EnergyModel), String> {
        match self {
            Kind::Gbxml => ddc_io::energy::export_gbxml(m),
            Kind::Idf => ddc_io::energy::export_idf(m),
        }
    }
}

pub fn register(a: &mut EditorApp) {
    a.register_command(GBXML, |a| look(a, Kind::Gbxml));
    a.register_command(IDF, |a| look(a, Kind::Idf));
}

/// How a surface is drawn in the preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shade {
    Outside,
    Ground,
    Between,
    /// Nothing behind it, or of a room the notes are about.
    Attention,
}

impl Shade {
    const ALL: [Shade; 4] = [Shade::Outside, Shade::Ground, Shade::Between, Shade::Attention];

    fn key(self) -> &'static str {
        match self {
            Shade::Outside => "energy.preview.outside",
            Shade::Ground => "energy.preview.ground",
            Shade::Between => "energy.preview.between",
            Shade::Attention => "energy.preview.attention",
        }
    }

    fn color(self) -> egui::Color32 {
        match self {
            Shade::Outside => egui::Color32::from_rgb(70, 130, 215),
            Shade::Ground => egui::Color32::from_rgb(160, 115, 65),
            Shade::Between => egui::Color32::from_rgb(135, 135, 135),
            Shade::Attention => egui::Color32::from_rgb(215, 65, 55),
        }
    }
}

/// The energy model as the window shows it before a file is written.
#[derive(Clone, Debug)]
pub struct Preview {
    pub kind: Kind,
    /// Counts of the model, one line.
    pub what: String,
    /// What is left out or assumed.
    pub notes: Vec<String>,
    /// What stops the file from being written.
    pub missing: Vec<String>,
    /// Rooms the notes are about.
    pub rooms: Vec<i64>,
    pub faces: Vec<(Shade, Vec<P3>)>,
    yaw: f32,
}

const YAW: f32 = -0.6;

fn faces(e: &EnergyModel) -> Vec<(Shade, Vec<P3>)> {
    let mut out = vec![];
    for s in &e.surfaces {
        let flagged = e.spaces.get(s.space).is_some_and(|x| e.problem_rooms.contains(&x.room));
        let shade = match s.boundary {
            _ if flagged => Shade::Attention,
            Boundary::Adiabatic => Shade::Attention,
            Boundary::Outdoors => Shade::Outside,
            Boundary::Ground => Shade::Ground,
            Boundary::Space(_) => Shade::Between,
        };
        out.push((shade, s.poly.clone()));
        out.extend(s.openings.iter().map(|o| (shade, o.poly.clone())));
    }
    out
}

fn previewed(m: &ddc_model::Model, kind: Kind) -> Result<Preview, String> {
    let e = ddc_io::energy::build(m)?;
    // gbXML takes a model with gaps; EnergyPlus does not
    let missing = match kind {
        Kind::Gbxml => vec![],
        Kind::Idf => ddc_io::energy::missing_data(&e).iter().map(|g| format!("{}: {}", g.what, g.how)).collect(),
    };
    Ok(Preview {
        kind,
        what: ddc_io::energy::describe(&e),
        missing,
        faces: faces(&e),
        notes: e.warnings,
        rooms: e.problem_rooms,
        yaw: YAW,
    })
}

/// The faces seen from above, turned by `yaw`, far ones first, fitted into `size`.
fn project(faces: &[(Shade, Vec<P3>)], yaw: f32, size: egui::Vec2) -> Vec<(Shade, Vec<egui::Pos2>)> {
    let (sy, cy) = (yaw as f64).sin_cos();
    let (sp, cp) = 35f64.to_radians().sin_cos();
    // (right, up, away)
    let view = |p: &P3| {
        let (x, y) = (p[0] * cy - p[1] * sy, p[0] * sy + p[1] * cy);
        [x, p[2] * cp + y * sp, y * cp - p[2] * sp]
    };
    let mut seen: Vec<(Shade, f64, Vec<[f64; 3]>)> = faces
        .iter()
        .filter(|f| !f.1.is_empty())
        .map(|(shade, poly)| {
            let v: Vec<[f64; 3]> = poly.iter().map(view).collect();
            (*shade, v.iter().map(|p| p[2]).sum::<f64>() / v.len() as f64, v)
        })
        .collect();
    seen.sort_by(|a, b| b.1.total_cmp(&a.1));
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in seen.iter().flat_map(|f| &f.2) {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let room = |k: usize, have: f32| (have as f64 - 12.0) / (hi[k] - lo[k]).max(1e-6);
    let s = room(0, size.x).min(room(1, size.y));
    let at = |p: &[f64; 3]| {
        let x = size.x as f64 / 2.0 + (p[0] - (lo[0] + hi[0]) / 2.0) * s;
        let y = size.y as f64 / 2.0 - (p[1] - (lo[1] + hi[1]) / 2.0) * s;
        egui::pos2(x as f32, y as f32)
    };
    seen.iter().map(|f| (f.0, f.2.iter().map(at).collect())).collect()
}

fn draw(ui: &mut egui::Ui, p: &mut Preview, hint: &str) {
    let size = egui::vec2(ui.available_width(), 260.0);
    let (r, painter) = ui.allocate_painter(size, egui::Sense::click_and_drag());
    p.yaw += r.drag_delta().x * 0.01;
    if r.double_clicked() {
        p.yaw = YAW;
    }
    for (shade, points) in project(&p.faces, p.yaw, r.rect.size()) {
        let points: Vec<egui::Pos2> = points.into_iter().map(|q| r.rect.min + q.to_vec2()).collect();
        let c = shade.color();
        // walls and openings are four-cornered and convex; floors of any outline stay lines
        if points.len() <= 4 {
            let fill = egui::Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 60);
            painter.add(egui::Shape::convex_polygon(points, fill, egui::Stroke::new(1.0, c)));
        } else {
            painter.add(egui::Shape::closed_line(points, egui::Stroke::new(1.0, c)));
        }
    }
    r.on_hover_text(hint);
}

/// The preview: the surfaces, what is missing and left out, then the file.
pub fn window(a: &mut EditorApp, ctx: &egui::Context) {
    let Some(mut p) = a.data.energy.take() else { return };
    let (mut open, mut go, mut show, mut cancel) = (true, false, false, false);
    {
        let (c, th) = (&a.sh.cat, &a.sh.theme);
        kit::Dialog::new("energy_preview", c.t(&format!("cmd.{}", p.kind.command())), kit::DialogSize::Form)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.add(egui::Label::new(&p.what).wrap());
                draw(ui, &mut p, &c.t("complib.card.turn_hint"));
                ui.horizontal_wrapped(|ui| {
                    for shade in Shade::ALL.into_iter().filter(|s| p.faces.iter().any(|f| f.0 == *s)) {
                        let (r, painter) = ui.allocate_painter(egui::Vec2::splat(10.0), egui::Sense::hover());
                        painter.rect_filled(r.rect, 2.0, shade.color());
                        ui.label(c.t(shade.key()));
                    }
                });
                egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                    for (key, lines) in [("energy.preview.missing", &p.missing), ("energy.preview.notes", &p.notes)] {
                        if !lines.is_empty() {
                            ui.separator();
                            ui.label(egui::RichText::new(c.t(key)).strong());
                            for l in lines {
                                let l = egui::RichText::new(ddc_ui::rtl::display(l).into_owned());
                                ui.add(egui::Label::new(l.color(th.sem().text_secondary)).wrap());
                            }
                        }
                    }
                });
                kit::dialog_footer(ui, |ui| {
                    if p.missing.is_empty() {
                        go = kit::primary_click(ui, c.t("mx.export"), None);
                    }
                    if !p.rooms.is_empty() {
                        show = kit::secondary_button(ui, c.t("schv.show")).clicked();
                    }
                    cancel = kit::secondary_button(ui, c.t("dlg.cancel")).clicked();
                });
            });
    }
    if show {
        select(a, &p.rooms);
    } else if go {
        ask(a, p.kind);
    } else if open && !cancel {
        a.data.energy = Some(p);
    }
}

fn select(a: &mut EditorApp, rooms: &[i64]) {
    if !rooms.is_empty() {
        crate::query::select(a, rooms.iter().map(|&r| crate::editor::Sel::Room(r)).collect());
    }
}

/// Builds the model on a worker and opens the preview.
fn look(a: &mut EditorApp, kind: Kind) {
    crate::export_job::start_copy(
        a,
        "job.title.export",
        STAGES,
        None,
        move |ed: &mut Editor, c: &Arc<Progress>| {
            c.phase("energy.stage.build", 0.1, 1.0);
            previewed(&ed.model, kind)
        },
        |a, done| match done {
            Ok(p) => a.data.energy = Some(p),
            Err(e) if e == CANCELLED => a.ed.status = Some(a.sh.cat.t("energy.cancelled")),
            Err(e) => a.ed.status = Some(a.sh.cat.tf("energy.failed", &[("error", &e)])),
        },
    );
}

/// `p` with the format's extension unless it has one the format takes.
fn with_ext(p: PathBuf, kind: Kind) -> PathBuf {
    if p.extension().is_some_and(|e| kind.exts().iter().any(|x| e.eq_ignore_ascii_case(x))) {
        return p;
    }
    let mut s = p.into_os_string();
    s.push(".");
    s.push(kind.ext());
    s.into()
}

fn ask(a: &mut EditorApp, kind: Kind) {
    let name = a.ed.model.project_info().map(|p| p.name).unwrap_or_default();
    let stem = crate::data_ui::safe_stem(&name);
    let Some(path) = crate::file_pick::Dlg::new()
        .set_title(a.sh.cat.t(&format!("cmd.{}", kind.command())))
        .add_filter(kind.filter(), kind.exts())
        .set_file_name(format!("{stem}.{}", kind.ext()))
        .save_file()
    else {
        return;
    };
    start(a, kind, with_ext(path, kind));
}

/// What a finished export wrote.
pub struct Done {
    pub path: PathBuf,
    /// Counts of the model, one line.
    pub what: String,
    /// What was left out or assumed.
    pub notes: Vec<String>,
    /// Rooms the notes are about, selected in the model.
    pub rooms: Vec<i64>,
}

/// Writes `kind` of the project to `path` on a worker; false when another export runs.
pub fn start(a: &mut EditorApp, kind: Kind, path: PathBuf) -> bool {
    let file = path.file_name().map(|n| n.to_string_lossy().into_owned());
    let shown = path.clone();
    crate::export_job::start_copy(
        a,
        "job.title.export",
        STAGES,
        file,
        move |ed: &mut Editor, c: &Arc<Progress>| write(ed, kind, &shown, c),
        move |a, done| finish(a, done),
    )
}

fn write(ed: &mut Editor, kind: Kind, path: &Path, c: &Progress) -> Result<Done, String> {
    let (text, model) = kind.text(&ed.model)?;
    if c.is_cancelled() {
        return Err(CANCELLED.to_string());
    }
    c.phase("save.stage.write", 0.85, 1.0);
    ddc_io::fsutil::replace_durably_bytes(path, text.as_bytes())?;
    Ok(Done { path: path.to_path_buf(), what: ddc_io::energy::describe(&model), notes: model.warnings, rooms: model.problem_rooms })
}

fn finish(a: &mut EditorApp, done: Result<Done, String>) {
    if let Ok(d) = &done {
        select(a, &d.rooms);
    }
    let status = match done {
        Ok(d) => {
            let shown = d.path.display().to_string();
            for n in &d.notes {
                eprintln!("energy export: {n}");
            }
            match d.notes.first() {
                None => a.sh.cat.tf("energy.saved", &[("path", &shown), ("what", &d.what)]),
                Some(first) => a.sh.cat.tf(
                    "energy.saved_notes",
                    &[("path", &shown), ("what", &d.what), ("n", &d.notes.len().to_string()), ("first", first)],
                ),
            }
        }
        Err(e) if e == CANCELLED => a.sh.cat.t("energy.cancelled"),
        Err(e) => a.sh.cat.tf("energy.failed", &[("error", &e)]),
    };
    a.ed.status = Some(status);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_without_the_extension_gets_it() {
        assert_eq!(with_ext(PathBuf::from("a/House"), Kind::Gbxml), PathBuf::from("a/House.gbxml"));
        assert_eq!(with_ext(PathBuf::from("a/Haus 7.2"), Kind::Idf), PathBuf::from("a/Haus 7.2.idf"));
        assert_eq!(with_ext(PathBuf::from("a/House.XML"), Kind::Gbxml), PathBuf::from("a/House.XML"));
        assert_eq!(with_ext(PathBuf::from("a/House.idf"), Kind::Gbxml), PathBuf::from("a/House.idf.gbxml"));
    }

    #[test]
    fn the_rooms_an_export_complains_about_are_selected() {
        crate::shot_press::set_screenshot_mode(true);
        let mut a = EditorApp::new(Editor::new_in_memory().unwrap(), None, "test".into());
        a.prefs.path = None;
        let done = Done { path: "a.gbxml".into(), what: String::new(), notes: vec!["n".into()], rooms: vec![7] };
        finish(&mut a, Ok(done));
        assert_eq!(a.ed.selection, vec![crate::editor::Sel::Room(7)]);
        assert!(a.ed.status.as_deref().is_some_and(|s| s.contains("a.gbxml")));
    }

    #[test]
    fn an_open_room_shows_in_the_preview_as_one_to_look_at() {
        use ddc_model::{LayerSpec, MaterialSpec, Model, RoomSpec, SepSpec, WallSpec};
        let mut m = Model::open(":memory:").unwrap();
        let mat = MaterialSpec {
            name: "Board".into(),
            color: None,
            hatch: "none".into(),
            density: None,
            conductivity: None,
            specific_heat: None,
            note: String::new(),
        };
        m.add_material(&mat).unwrap();
        let level = m.add_level("EG", 0.0).unwrap();
        let ty = m.add_wall_type("p", &[LayerSpec { material: "Board".into(), thickness: 0.1 }]).unwrap();
        for (a, b) in [((0.0, 0.0), (6.0, 0.0)), ((6.0, 0.0), (6.0, 4.0)), ((6.0, 4.0), (0.0, 4.0))] {
            m.add_wall(&WallSpec { a, b, level, base_offset: 0.0, height: 3.0, wall_type: ty, offset0: None }).unwrap();
        }
        m.add_room_sep(&SepSpec { level, a: (0.0, 4.0), b: (0.0, 0.0) }).unwrap();
        let id = m.add_room(&RoomSpec { level, name: "Hall".into(), number: "1".into(), point: (3.0, 2.0), height: 3.0 }).unwrap();
        let p = previewed(&m, Kind::Gbxml).unwrap();
        assert_eq!(p.rooms, vec![id]);
        assert!(p.missing.is_empty() && p.faces.iter().any(|f| f.0 == Shade::Attention));
        // EnergyPlus cannot take a material without numbers
        assert!(!previewed(&m, Kind::Idf).unwrap().missing.is_empty());
        let size = egui::vec2(400.0, 260.0);
        let drawn = project(&p.faces, YAW, size);
        assert_eq!(drawn.len(), p.faces.len());
        let inside = |q: &egui::Pos2| (0.0..=size.x).contains(&q.x) && (0.0..=size.y).contains(&q.y);
        assert!(drawn.iter().all(|f| f.1.iter().all(inside)));
    }

    #[test]
    fn the_commands_are_the_formats() {
        for k in [Kind::Gbxml, Kind::Idf] {
            assert_eq!(Kind::of_command(k.command()), Some(k));
        }
        assert_eq!(Kind::of_command("data.export_ifc4"), None);
    }

    #[test]
    fn an_empty_project_is_refused_in_words_and_writes_nothing() {
        let mut ed = Editor::new_in_memory().unwrap();
        let p = std::env::temp_dir().join(format!("ddc_energy_empty_{}.gbxml", std::process::id()));
        let c = Progress::new();
        let e = write(&mut ed, Kind::Gbxml, &p, &c).err().expect("refused");
        assert!(e.contains("no room"), "{e}");
        assert!(!p.exists());
    }
}
