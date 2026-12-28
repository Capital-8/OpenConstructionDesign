// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Saving an imported IFC in the browser. The edits go into the file the person opened, as on the
//! desktop, so what the model does not hold stays in it. The page keeps the browser's handle of
//! every chosen file for the session; without the original, or when the patch refuses, the person
//! is asked before a new file is written.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use ddc_io::ifc::patch::{PatchError, DOUBT_SOURCE};
use ddc_io::ifc::IfcSchema;
use ddc_model::source::file::SourceFile;
use ddc_model::Model;

use super::job::{Backups, WritePlan};
use super::report::{self, SaveReport, Strip};
use super::{patch, status, FORMAT};
use crate::jobs::{Progress, CANCELLED};
use crate::project::SaveMark;
use crate::shell::EditorApp;
use crate::ui_kit as kit;
use crate::web_files::{self, Data, Done, Step};

/// Why the original does not get the edits.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Why {
    /// The page has no file to patch: a reloaded page, an opened `.ddc`, a host's project.
    Missing,
    /// The file is not the one the model came from.
    Other,
    /// The patch cannot carry these edits.
    Cannot,
    /// A reason already in words.
    Said(String),
}

/// The question before a new file is written.
pub(crate) struct Ask {
    pub(crate) name: String,
    pub(crate) why: Why,
    mark: SaveMark,
}

/// The patched file on `ddc_model::fs`, or the doubt of the patch.
pub(crate) enum Made {
    File(PathBuf, SaveReport),
    Doubt(String),
}

/// [`Made`] with the bytes on the page's side.
pub(crate) enum Patched {
    File(Data, SaveReport),
    Doubt(String),
}

/// Patches `src` with the edits of the project `model`; `name` is the download's name.
pub(crate) fn make(model: &[u8], key: &str, src: &Path, name: &str, c: &Arc<Progress>) -> Result<Made, String> {
    let m = Model::from_bytes(model).map_err(|e| e.to_string())?;
    let out = ddc_model::temp_path("ddc-web-patch", ".ifc", ddc_model::clock_nanos());
    let t = web_time::Instant::now();
    match patch::patch_checked(&m, key, src, &out, c) {
        Ok(mut p) => {
            let plan = WritePlan { will_not: patch::denied(&mut p), ..Default::default() };
            let secs = t.elapsed().as_secs_f64();
            let none = Backups::default();
            Ok(Made::File(out, SaveReport::of(Path::new(name), "patch", secs, None, &plan, &p.stats, false, &none)))
        }
        Err(e) => {
            let _ = ddc_model::fs::remove_file(&out);
            match e {
                PatchError::Doubt { key, detail } => {
                    eprintln!("IFC: the original is not patched: {detail}");
                    Ok(Made::Doubt(key.to_string()))
                }
                PatchError::Failed(e) => Err(e),
            }
        }
    }
}

/// The bytes of `made`; the temporary file goes.
pub(crate) fn taken(made: Made) -> Result<Patched, String> {
    match made {
        Made::Doubt(key) => Ok(Patched::Doubt(key)),
        Made::File(out, report) => {
            let bytes = ddc_model::fs::read(&out).map_err(|e| e.to_string());
            let _ = ddc_model::fs::remove_file(&out);
            Ok(Patched::File(Data::from(&bytes?[..]), report))
        }
    }
}

#[cfg(target_arch = "wasm32")]
use crate::web_worker::patch as begin;

/// Tests that play the page patch at once.
#[cfg(not(target_arch = "wasm32"))]
struct Run(Option<Result<Patched, String>>);

#[cfg(not(target_arch = "wasm32"))]
impl Run {
    fn poll(&mut self, _: &Progress) -> Option<Result<Patched, String>> {
        self.0.take()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn begin(_: &mut EditorApp, model: Vec<u8>, key: &str, src: &Path, name: &str) -> Run {
    Run(Some(make(&model, key, src, name, &Progress::new()).and_then(taken)))
}

fn name_of(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or_default().to_string()
}

fn source(m: &Model) -> Result<Option<SourceFile>, String> {
    let all = m.source_files().map_err(|e| e.to_string())?;
    Ok(all.into_iter().find(|s| s.format.eq_ignore_ascii_case(FORMAT)))
}

fn failed(a: &mut EditorApp, e: &str) {
    a.ed.status = Some(a.sh.cat.tf("mx.failed", &[("fmt", "IFC"), ("error", e)]));
}

/// Save to IFC, Save as and Export IFC in the page.
pub(super) fn save(a: &mut EditorApp) {
    if web_files::saving() {
        return status(a, "job.busy");
    }
    let s = match source(&a.ed.model) {
        Ok(Some(s)) => s,
        Ok(None) => return fresh(a),
        Err(e) => return failed(a, &e),
    };
    match crate::web_io::original(&s) {
        Some(file) => from(a, &s.source, &file),
        None => {
            let name = Some(name_of(&s.path)).filter(|n| !n.is_empty());
            let name = name.unwrap_or_else(|| web_files::file_name(a, FORMAT));
            a.save.web_ask = Some(Ask { name, why: Why::Missing, mark: a.ed.save_mark() });
        }
    }
}

fn fresh(a: &mut EditorApp) {
    web_files::ifc(a, IfcSchema::Ifc4x3);
}

/// How a patch in the page ended.
enum End {
    Got(Data, SaveReport),
    Saved(SaveReport),
    Ask(Why),
}

fn why(doubt: &str) -> Why {
    if doubt == DOUBT_SOURCE {
        Why::Other
    } else {
        Why::Cannot
    }
}

/// Patches the original `src` of the source `key` and downloads the result.
pub(crate) fn from(a: &mut EditorApp, key: &str, src: &Path) {
    let mark = a.ed.save_mark();
    let name = name_of(&src.to_string_lossy());
    let size = ddc_model::fs::metadata(src).map_or(0, |m| m.len());
    if size > crate::web_io::MAX_READ {
        let why = Why::Said(crate::web_io::too_big_text(a, src, size, crate::web_io::MAX_READ));
        a.save.web_ask = Some(Ask { name, why, mark });
        return;
    }
    let out = super::default_target(None, Some(src)).map_or_else(
        || web_files::file_name(a, FORMAT),
        |p| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
    );
    let end: Rc<RefCell<Option<End>>> = Rc::default();
    let (e1, e2) = (end.clone(), end.clone());
    let (key, src, out1, out2, out3) = (key.to_string(), src.to_path_buf(), out.clone(), out.clone(), out.clone());
    let mut run = None;
    let steps: Vec<Step> = vec![
        Box::new(move |a: &mut EditorApp, c: &Progress| {
            if run.is_none() {
                // another project was opened before the patch began
                if !a.ed.is_same_model(mark) {
                    return Err(CANCELLED.into());
                }
                let model = a.ed.model.to_bytes().map_err(|e| e.to_string())?;
                run = Some(begin(a, model, &key, &src, &out1));
            }
            let Some(r) = run.as_mut().and_then(|r| r.poll(c)) else {
                return Ok(false);
            };
            *e1.borrow_mut() = Some(match r {
                Ok(Patched::File(data, report)) => End::Got(data, report),
                Ok(Patched::Doubt(key)) => End::Ask(why(&key)),
                Err(e) if e == CANCELLED => return Err(e),
                Err(e) => End::Ask(Why::Said(e)),
            });
            Ok(true)
        }),
        Box::new(move |_: &mut EditorApp, _: &Progress| {
            let got = e2.borrow_mut().take();
            let next = match got {
                Some(End::Got(data, report)) => {
                    web_files::hand(&out2, data)?;
                    Some(End::Saved(report))
                }
                other => other,
            };
            *e2.borrow_mut() = next;
            Ok(true)
        }),
    ];
    let done: Done = Box::new(move |a: &mut EditorApp, r: Result<(), String>| {
        let got = end.borrow_mut().take();
        match (r, got) {
            (Err(e), _) if e == CANCELLED => status(a, "job.cancelled"),
            (Err(e), _) => failed(a, &e),
            // the file is the one asked for; its report has no place in another project
            (Ok(()), Some(End::Saved(_))) if !a.ed.is_same_model(mark) => {
                a.ed.status = Some(a.sh.cat.tf("data_export.web.saved", &[("file", &out3)]));
            }
            (Ok(()), Some(End::Ask(_))) if !a.ed.is_same_model(mark) => status(a, "job.cancelled"),
            (Ok(()), Some(End::Saved(rep))) => saved(a, rep, &out3),
            (Ok(()), Some(End::Ask(why))) => a.save.web_ask = Some(Ask { name, why, mark }),
            (Ok(()), _) => {}
        }
    });
    web_files::run_steps(a, "save.job.save", web_files::SAVE_STAGES, out, steps, done);
}

fn saved(a: &mut EditorApp, rep: SaveReport, file: &str) {
    crate::help::tutorial::note_wrote(crate::help::tutorial::Wrote::Ifc);
    a.ed.status = Some(a.sh.cat.tf("data_export.web.saved", &[("file", file)]));
    let mut strip = Strip::new(rep.line(&a.sh.cat), rep.not_written_total > 0, None);
    strip.has_report = true;
    report::show(a, strip);
    a.save.report = Some(rep);
}

/// The person picks the original again; the patch compares its hash with the imported file's.
fn choose(a: &mut EditorApp, mark: SaveMark) {
    crate::web_io::choose(a, &[FORMAT.to_string()], false, true, move |a, files| {
        // a closed file dialog leaves the question open
        let Some(file) = files.and_then(|f| f.into_iter().next()) else {
            return;
        };
        chosen(a, mark, &file);
    });
}

/// The picked original goes to the project that asked for it, never to one opened meanwhile.
fn chosen(a: &mut EditorApp, mark: SaveMark, file: &Path) {
    if !a.ed.is_same_model(mark) {
        return;
    }
    a.save.web_ask = None;
    match source(&a.ed.model) {
        Ok(Some(s)) => from(a, &s.source, file),
        Ok(None) => {}
        Err(e) => failed(a, &e),
    }
}

/// The question whether to write a new file: shown before anything is downloaded.
pub(super) fn window(a: &mut EditorApp, ctx: &egui::Context) {
    let Some(ask) = &a.save.web_ask else {
        return;
    };
    // another project was opened meanwhile
    if !a.ed.is_same_model(ask.mark) {
        a.save.web_ask = None;
        return;
    }
    let mark = ask.mark;
    let c = &a.sh.cat;
    let name = [("name", ask.name.as_str())];
    let reason = match &ask.why {
        Why::Missing => c.tf("web_files.original.missing", &name),
        Why::Other => c.tf("web_files.original.other", &name),
        Why::Cannot => c.tf("web_files.original.cannot", &name),
        Why::Said(s) => s.clone(),
    };
    let again = matches!(ask.why, Why::Missing | Why::Other);
    let (mut open, mut write, mut pick, mut cancel) = (true, false, false, false);
    kit::Dialog::new("save.web_new", c.t("web_files.original.write"), kit::DialogSize::Confirm)
        .open(&mut open)
        .show(ctx, |ui| {
            ui.add(egui::Label::new(reason).wrap());
            ui.add(egui::Label::new(c.t("web_files.original.new")).wrap());
            kit::dialog_footer(ui, |ui| {
                if again {
                    pick = kit::primary_click(ui, c.t("web_files.original.choose"), None);
                }
                cancel = kit::cancel_button(ui, c.t("dlg.cancel")).clicked();
                write = kit::secondary_button(ui, c.t("web_files.original.write")).clicked();
            });
        });
    if write {
        a.save.web_ask = None;
        fresh(a);
    } else if pick {
        choose(a, mark);
    } else if cancel || !open {
        a.save.web_ask = None;
    }
}

/// Layout probe seam: the question; `why` starts it. True while it is still shown.
#[cfg(test)]
pub(crate) fn layout_ask(a: &mut EditorApp, ctx: &egui::Context, why: Option<Why>) -> bool {
    if let Some(why) = why {
        a.save.web_ask = Some(Ask { name: "House.ifc".into(), why, mark: a.ed.save_mark() });
    }
    window(a, ctx);
    a.save.web_ask.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web_files::{downloaded, play, pump, saving};
    use ddc_model::{LayerSpec, WallSpec};

    /// A line our model has no place for.
    const THEIRS: &str = "#900001=IFCPERSON($,'Kept by the save',$,$,$,$,$,$);";
    const COMMANDS: [&str; 3] = ["file.save_ifc", "file.save_ifc_as", "data.export_ifc"];

    /// The page with an imported IFC of two walls and [`THEIRS`], one wall deleted since.
    fn page(tag: &str, f: impl FnOnce(&mut EditorApp, &Path)) {
        let d = std::env::temp_dir().join(format!("ddc-web-ifc-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let mut m = Model::open(":memory:").unwrap();
        let level = m.add_level("L1", 0.0).unwrap();
        let wall_type = m.add_wall_type("W", &[LayerSpec { material: "concrete".into(), thickness: 0.2 }]).unwrap();
        for y in [0.0, 4.0] {
            let (a, b) = ((0.0, y), (6.0, y));
            m.add_wall(&WallSpec { a, b, level, base_offset: 0.0, height: 3.0, wall_type, offset0: None }).unwrap();
        }
        let text = ddc_io::ifc::export_ifc(&m).unwrap();
        let end = text.rfind("ENDSEC;").unwrap();
        let src = d.join("House.ifc");
        std::fs::write(&src, format!("{}{THEIRS}\n{}", &text[..end], &text[end..])).unwrap();
        let mut ed = crate::editor::Editor::new_in_memory().unwrap();
        // opened as the page opens it, not only imported
        let built = crate::open::build::build_ifc(src.clone(), Arc::default(), &Progress::new()).unwrap();
        ed.model = Model::from_bytes(&built.model.to_bytes().unwrap()).unwrap();
        drop(built);
        ed.level = ed.model.sql().query_row("SELECT min(id) FROM level", [], |r| r.get(0)).unwrap();
        let wall = ed.model.sql().query_row("SELECT min(id) FROM wall", [], |r| r.get(0)).unwrap();
        ed.model.delete_wall(wall).unwrap();
        ed.reload().unwrap();
        let mut a = EditorApp::new(ed, None, "test".into());
        play(true);
        let _ = downloaded();
        f(&mut a, &src);
        play(false);
        let _ = std::fs::remove_dir_all(&d);
    }

    fn settle(a: &mut EditorApp) {
        for _ in 0..10 {
            if !saving() {
                return;
            }
            pump(a);
        }
        panic!("the save never ended");
    }

    fn asked(a: &EditorApp) -> Option<Why> {
        a.save.web_ask.as_ref().map(|x| x.why.clone())
    }

    #[test]
    fn the_page_patches_the_opened_ifc_as_the_desktop_does() {
        for id in COMMANDS {
            page(&id.replace('.', "-"), |a, src| {
                let key = source(&a.ed.model).unwrap().unwrap().source;
                let desk = src.with_file_name("desk.ifc");
                patch::patch_checked(&a.ed.model, &key, src, &desk, &Progress::new()).unwrap();
                let was = std::fs::read(src).unwrap();
                assert!(a.run(id), "{id}");
                settle(a);
                assert_eq!(asked(a), None, "{id}");
                let got = downloaded();
                assert_eq!(got.len(), 1, "{id}: {:?}", a.ed.status);
                assert_eq!(got[0].0, "House-edited.ifc", "{id}");
                assert!(got[0].1 == std::fs::read(&desk).unwrap(), "{id}: the desktop patch gives other bytes");
                let text = String::from_utf8(got[0].1.clone()).unwrap();
                assert!(text.contains(THEIRS), "{id}: a line the model does not hold is lost");
                let walls = |b: &[u8]| String::from_utf8_lossy(b).matches("IFCWALL(").count();
                assert_eq!((walls(&was), walls(&got[0].1)), (2, 1), "{id}: the deleted wall");
                assert_eq!(std::fs::read(src).unwrap(), was, "{id}: the original is not touched");
                assert!(a.save.report.is_some(), "{id}: no report");
            });
        }
    }

    #[test]
    fn without_the_original_nothing_is_written_until_the_person_agrees() {
        page("missing", |a, src| {
            std::fs::remove_file(src).unwrap();
            assert!(a.run("file.save_ifc"));
            settle(a);
            assert_eq!(asked(a), Some(Why::Missing));
            assert!(downloaded().is_empty(), "written before the answer");
            a.save.web_ask = None;
            fresh(a);
            settle(a);
            let got = downloaded();
            assert_eq!(got.len(), 1);
            assert!(!String::from_utf8_lossy(&got[0].1).contains(THEIRS), "the fixture proves nothing");
        });
    }

    #[test]
    fn a_file_that_is_not_the_original_is_refused_and_the_question_comes() {
        page("other", |a, src| {
            let key = source(&a.ed.model).unwrap().unwrap().source;
            let text = std::fs::read_to_string(src).unwrap();
            std::fs::write(src, text.replace("Kept by the save", "Someone else")).unwrap();
            from(a, &key, src);
            settle(a);
            assert_eq!(asked(a), Some(Why::Other));
            assert!(downloaded().is_empty());
        });
    }

    /// Without the record of levels, types and materials the patch refuses: said before a download.
    #[test]
    fn edits_the_patch_cannot_carry_are_said_before_the_download() {
        page("cannot", |a, _| {
            a.ed.model.sql().execute("DELETE FROM meta WHERE key LIKE 'src_shared_hash:%'", []).unwrap();
            assert!(a.run("file.save_ifc"));
            settle(a);
            assert_eq!(asked(a), Some(Why::Cannot));
            assert!(downloaded().is_empty());
        });
    }

    #[test]
    fn a_cancelled_patch_downloads_nothing_and_asks_nothing() {
        page("cancel", |a, _| {
            assert!(a.run("file.save_ifc"));
            pump(a);
            web_files::save_cancel(a);
            settle(a);
            assert!(downloaded().is_empty());
            assert_eq!(asked(a), None);
            assert_eq!(a.ed.status, Some(a.sh.cat.t("job.cancelled")));
        });
    }

    /// The commands that name a schema write that schema, whatever the original is.
    #[test]
    fn an_export_in_a_named_schema_stays_a_new_file() {
        page("schema", |a, _| {
            assert!(a.run("data.export_ifc2x3"));
            settle(a);
            assert_eq!(asked(a), None);
            let got = downloaded();
            assert!(String::from_utf8_lossy(&got[0].1).contains("IFC2X3"));
        });
    }

    #[test]
    fn the_question_goes_with_its_project() {
        page("gone", |a, _| {
            a.save.web_ask = Some(Ask { name: "a.ifc".into(), why: Why::Missing, mark: a.ed.save_mark() });
            a.ed.new_project().unwrap();
            let _ = egui::Context::default().run(egui::RawInput::default(), |c| window(a, c));
            assert_eq!(asked(a), None);
        });
    }

    #[test]
    fn a_patch_that_ends_in_another_project_leaves_no_report_there() {
        page("switched", |a, _| {
            assert!(a.run("file.save_ifc"));
            pump(a);
            pump(a);
            a.ed.new_project().unwrap();
            settle(a);
            assert_eq!(downloaded().len(), 1, "the file asked for is lost");
            assert!(a.save.report.is_none(), "the report of the other project");
        });
    }

    #[test]
    fn a_project_opened_before_the_patch_began_is_not_saved_instead() {
        page("early", |a, src| {
            let mark = a.ed.save_mark();
            assert!(a.run("file.save_ifc"));
            a.ed.new_project().unwrap();
            settle(a);
            assert!(downloaded().is_empty());
            chosen(a, mark, src);
            assert!(!saving(), "the picked file starts a save in another project");
        });
    }

    #[test]
    fn a_source_list_that_cannot_be_read_is_an_error_and_not_a_new_file() {
        page("unread", |a, _| {
            a.ed.model.sql().execute_batch("PRAGMA foreign_keys=OFF; DROP TABLE src_file").unwrap();
            assert!(a.run("file.save_ifc"));
            settle(a);
            assert!(downloaded().is_empty());
            assert_eq!(asked(a), None);
        });
    }
}
