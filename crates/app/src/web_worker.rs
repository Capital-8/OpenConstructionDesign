// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Model files opened in the browser are read in a Web Worker: a second copy of this program with
//! its own memory takes the file and gives back a finished `.ddc`. The page keeps drawing, Cancel
//! ends the worker at once, and a file too big for it costs only the worker. An IFC save works the
//! same way: the worker gets the original and the project and gives back the patched original.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::Arc;

use js_sys::{Array, Function, Object, Reflect, Uint8Array};
use wasm_bindgen::{closure::Closure, prelude::wasm_bindgen, JsCast, JsValue};

use crate::jobs::{Job, Progress, CANCELLED};
use crate::open::build::{self, Built};
use crate::save::report::SaveReport;
use crate::save::web::{make, taken, Made, Patched};
use crate::shell::EditorApp;

type Answer = Sender<Result<Built, String>>;

const CODE: &str = r#"self.onmessage = async (e) => {
  const { glue, module, file, patch } = e.data;
  try {
    const m = await import(glue);
    await m.default({ module_or_path: module });
    const on = (...p) => self.postMessage({ p });
    let buf;
    try {
      buf = new Uint8Array(await file.arrayBuffer());
    } catch (x) {
      // moved, deleted or written since it was chosen
      if (!patch || !["NotReadableError", "NotFoundError"].includes(x && x.name)) throw x;
      self.postMessage({ r: [null, null, patch.gone] });
      return;
    }
    if (patch) {
      const r = m.patch_in_worker(file.name, buf, file.lastModified, patch.model, patch.key, patch.name, on);
      self.postMessage({ r }, r[0] ? [r[0].buffer] : []);
      return;
    }
    const out = m.import_in_worker(file.name, buf, file.lastModified, on);
    self.postMessage({ out }, [out.buffer]);
  } catch (x) {
    self.postMessage({ bad: String((x && x.message) || x) });
  }
};"#;

thread_local! {
    static RUNNING: RefCell<Option<(web_sys::Worker, Answer)>> = const { RefCell::new(None) };
    /// The number of the running patch, and its answer.
    static PATCH: Cell<u64> = const { Cell::new(0) };
    static PATCHED: RefCell<Option<Result<Patched, String>>> = const { RefCell::new(None) };
    static GLUE: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Address of this program's JavaScript module, for a page where the list of loaded files does not
/// show it.
pub fn set_glue(url: &str) {
    GLUE.with(|g| *g.borrow_mut() = Some(url.to_owned()));
}

fn glue() -> Option<String> {
    GLUE.with(|g| g.borrow().clone()).or_else(|| {
        let p: JsValue = web_sys::window()?.performance()?.into();
        let f: Function = Reflect::get(&p, &"getEntriesByType".into()).ok()?.dyn_into().ok()?;
        let all: Array = f.call1(&p, &"resource".into()).ok()?.dyn_into().ok()?;
        all.iter().find_map(|e| {
            let n = Reflect::get(&e, &"name".into()).ok()?.as_string()?;
            n.split(['?', '#']).next().is_some_and(|u| u.ends_with("/ddc_web_editor.js")).then_some(n)
        })
    })
}

fn stop() -> Option<Answer> {
    let (w, tx) = RUNNING.with(|r| r.borrow_mut().take())?;
    w.terminate();
    Some(tx)
}

/// Ends the running import, its job reports the cancel.
pub fn cancel() {
    if let Some(tx) = stop() {
        let _ = tx.send(Err(CANCELLED.into()));
    }
}

/// `patch`: the project and the names for a patch of `file`; none for an import.
fn begin(file: &web_sys::File, patch: Option<&Object>) -> Result<web_sys::Worker, JsValue> {
    let glue = glue().ok_or_else(|| JsValue::from_str("the editor's own address is unknown"))?;
    let kind = web_sys::BlobPropertyBag::new();
    kind.set_type("text/javascript");
    let blob = web_sys::Blob::new_with_str_sequence_and_options(&Array::of1(&CODE.into()), &kind)?;
    let url = web_sys::Url::create_object_url_with_blob(&blob)?;
    let opts = web_sys::WorkerOptions::new();
    opts.set_type(web_sys::WorkerType::Module);
    let w = web_sys::Worker::new_with_options(&url, &opts)?;
    let msg = Object::new();
    for (k, v) in [("glue", JsValue::from(glue)), ("module", wasm_bindgen::module()), ("file", file.clone().into())] {
        Reflect::set(&msg, &k.into(), &v)?;
    }
    if let Some(p) = patch {
        Reflect::set(&msg, &"patch".into(), p)?;
    }
    w.post_message(&msg)?;
    Ok(w)
}

/// The stage `key` as the static text the cards compare with.
fn stage(key: &str) -> &'static str {
    let mut known = build::STAGES_IFC.iter().chain(build::STAGES_MESH).copied();
    known.find(|s| *s == key).unwrap_or("job.stage.read")
}

fn get(data: &JsValue, k: &str) -> JsValue {
    Reflect::get(data, &k.into()).unwrap_or(JsValue::UNDEFINED)
}

fn heard(data: &JsValue, ctl: &Progress, tx: &Answer, source: &Path) {
    let get = |k: &str| get(data, k);
    if let Ok(p) = get("p").dyn_into::<Array>() {
        let key = stage(&p.get(0).as_string().unwrap_or_default());
        if ctl.stage() != key {
            let num = |i: u32| p.get(i).as_f64().unwrap_or(0.0);
            ctl.phase(key, num(1) as f32, num(2) as f32);
        }
        counted(&p, ctl);
        ctl.set_detail(&p.get(6).as_string().unwrap_or_default());
        return;
    }
    stop();
    let r = match get("out").dyn_into::<Uint8Array>() {
        Ok(b) => ddc_model::Model::from_bytes(&b.to_vec())
            .map(|m| Built::in_memory(m, source.to_path_buf()))
            .map_err(|e| e.to_string()),
        Err(_) => Err(reason(get("bad").as_string().unwrap_or_default())),
    };
    let _ = tx.send(r);
}

fn counted(p: &Array, ctl: &Progress) {
    let num = |i: u32| p.get(i).as_f64().unwrap_or(0.0);
    ctl.set_bytes(num(5) > 0.0);
    ctl.set_total(num(4) as u64);
    ctl.set(num(3) as u64);
}

/// A worker that ran out of memory stops with an engine text nobody can act on.
fn reason(e: String) -> String {
    let dead = ["unreachable", "memory", "allocation", "out of bounds", "Out of"];
    if e.is_empty() || (e != CANCELLED && dead.iter().any(|d| e.contains(d))) {
        return crate::tr("web_files.worker_failed", &[]);
    }
    e
}

/// The same build in the page, where the browser refuses a worker: the page holds still for it.
fn in_page(path: PathBuf, tx: Answer) {
    crate::file_pick::later_on_ui(move |a| {
        let p = path.clone();
        crate::web_io::read_then(a, vec![path], move |_, ok| {
            let r = if ok { build::in_memory(&p, &Progress::new()) } else { Err(CANCELLED.into()) };
            let _ = tx.send(r.map(|m| Built::in_memory(m, p)));
        });
    });
}

/// The file behind `path` as a new project.
pub fn start(path: PathBuf) -> Job<Built> {
    let (job, tx) = Job::outside("job.title.import");
    job.ctl.phase("job.stage.read", 0.0, 0.1);
    cancel();
    let w = match crate::web_io::file_of(&path).ok_or(JsValue::NULL).and_then(|f| begin(&f, None)) {
        Ok(w) => w,
        Err(_) => {
            in_page(path, tx);
            return job;
        }
    };
    let (ctl, done, held) = (job.ctl.clone(), tx.clone(), tx.clone());
    let on = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
        heard(&e.data(), &ctl, &done, &path);
        crate::file_pick::wake();
    });
    w.set_onmessage(Some(on.as_ref().unchecked_ref()));
    on.forget();
    let bad = Closure::<dyn FnMut(web_sys::Event)>::new(move |e: web_sys::Event| {
        stop();
        let m = Reflect::get(&e, &"message".into()).ok().and_then(|m| m.as_string()).unwrap_or_default();
        let _ = tx.send(Err(reason(m)));
        crate::file_pick::wake();
    });
    w.set_onerror(Some(bad.as_ref().unchecked_ref()));
    bad.forget();
    RUNNING.with(|r| *r.borrow_mut() = Some((w, held)));
    job
}

/// Runs in the worker: the file `name` as the bytes of a new project. `on(stage, from, to, done,
/// total, bytes, detail)` hears the progress.
#[wasm_bindgen]
pub fn import_in_worker(name: &str, bytes: Vec<u8>, modified: f64, on: Function) -> Result<Vec<u8>, JsValue> {
    let path = moved_in(name, bytes, modified, on);
    let m = build::in_memory(&path, &Progress::new()).map_err(|e| JsValue::from_str(&e))?;
    m.to_bytes().map_err(|e| JsValue::from_str(&e.to_string()))
}

/// The worker's start: the file as a path of its store, and `on` hears the progress.
fn moved_in(name: &str, bytes: Vec<u8>, modified: f64, on: Function) -> PathBuf {
    crate::start::link_all();
    let path = PathBuf::from("/files").join(name.replace(['/', '\\'], "_"));
    ddc_model::webfs::announce(&path, bytes.len() as u64, modified.max(0.0) as u64);
    ddc_model::webfs::fill(&path, bytes);
    ddc_io::job::watch(move |c| {
        let ((lo, hi), (done, total)) = (c.span(), c.counts());
        let row = Array::new();
        row.push(&c.stage().into());
        for n in [f64::from(lo), f64::from(hi), done as f64, total as f64, f64::from(u8::from(c.is_bytes()))] {
            row.push(&n.into());
        }
        row.push(&c.detail().into());
        let _ = on.apply(&JsValue::NULL, &row);
    });
    path
}

/// Runs in the worker: the original `name` with the edits of the project `model`, as
/// `[bytes, report, null]`, or `[null, null, doubt]` when the patch refuses.
#[wasm_bindgen]
pub fn patch_in_worker(
    name: &str,
    bytes: Vec<u8>,
    modified: f64,
    model: Vec<u8>,
    key: &str,
    save_as: &str,
    on: Function,
) -> Result<Array, JsValue> {
    let path = moved_in(name, bytes, modified, on);
    let made = make(&model, key, &path, save_as, &Progress::new());
    drop(model);
    if !matches!(made, Ok(Made::Doubt(_))) {
        ddc_model::webfs::release(&path);
    }
    Ok(match made.and_then(taken).map_err(|e| JsValue::from_str(&e))? {
        Patched::File(data, report) => Array::of3(&data, &report.to_json().into(), &JsValue::NULL),
        Patched::Doubt(key) => Array::of3(&JsValue::NULL, &JsValue::NULL, &key.into()),
    })
}

fn patched(data: &JsValue) -> Result<Patched, String> {
    let Ok(r) = get(data, "r").dyn_into::<Array>() else {
        return Err(reason(get(data, "bad").as_string().unwrap_or_default()));
    };
    if let Some(key) = r.get(2).as_string() {
        return Ok(Patched::Doubt(key));
    }
    let bytes = r.get(0).dyn_into::<Uint8Array>().map_err(|_| reason(String::new()))?;
    let report = SaveReport::from_json(&r.get(1).as_string().unwrap_or_default());
    Ok(Patched::File(bytes, report.unwrap_or_default()))
}

/// A running patch; dropped, it ends its worker and its answer is not heard.
pub(crate) struct PatchRun {
    worker: Option<web_sys::Worker>,
    ctl: Arc<Progress>,
}

impl Drop for PatchRun {
    fn drop(&mut self) {
        if let Some(w) = &self.worker {
            w.terminate();
        }
        PATCH.set(PATCH.get() + 1);
        PATCHED.with(|p| *p.borrow_mut() = None);
    }
}

impl PatchRun {
    /// The answer once it is there; until then `to` shows how far the worker is.
    pub(crate) fn poll(&mut self, to: &Progress) -> Option<Result<Patched, String>> {
        let (done, total) = self.ctl.counts();
        to.set_bytes(self.ctl.is_bytes());
        to.set_total(total);
        to.set(done);
        PATCHED.with(|p| p.borrow_mut().take())
    }
}

fn answer(id: u64, r: Result<Patched, String>) {
    if PATCH.get() == id {
        PATCHED.with(|p| *p.borrow_mut() = Some(r));
    }
}

/// Patches the chosen file `src` with the edits of the project `model` in a worker of its own; in
/// the page, which holds still for it, where the browser refuses a worker.
pub(crate) fn patch(a: &mut EditorApp, model: Vec<u8>, key: &str, src: &Path, name: &str) -> PatchRun {
    let id = PATCH.get() + 1;
    PATCH.set(id);
    let ctl = Progress::new();
    let extra = Object::new();
    for (k, v) in [
        ("model", JsValue::from(Uint8Array::from(&model[..]))),
        ("key", key.into()),
        ("name", name.into()),
        ("gone", ddc_io::ifc::patch::DOUBT_SOURCE.into()),
    ] {
        let _ = Reflect::set(&extra, &k.into(), &v);
    }
    let w = match crate::web_io::file_of(src).ok_or(JsValue::NULL).and_then(|f| begin(&f, Some(&extra))) {
        Ok(w) => w,
        Err(_) => {
            let (key, src, name) = (key.to_owned(), src.to_path_buf(), name.to_owned());
            crate::web_io::read_then(a, vec![src.clone()], move |_, ok| {
                if PATCH.get() == id {
                    let made = if ok { make(&model, &key, &src, &name, &Progress::new()) } else { Err(CANCELLED.into()) };
                    answer(id, made.and_then(taken));
                }
            });
            return PatchRun { worker: None, ctl };
        }
    };
    let heard = ctl.clone();
    let on = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
        match get(&e.data(), "p").dyn_into::<Array>() {
            Ok(p) => counted(&p, &heard),
            Err(_) => answer(id, patched(&e.data())),
        }
        crate::file_pick::wake();
    });
    w.set_onmessage(Some(on.as_ref().unchecked_ref()));
    on.forget();
    let bad = Closure::<dyn FnMut(web_sys::Event)>::new(move |e: web_sys::Event| {
        answer(id, Err(reason(get(&e, "message").as_string().unwrap_or_default())));
        crate::file_pick::wake();
    });
    w.set_onerror(Some(bad.as_ref().unchecked_ref()));
    bad.forget();
    PatchRun { worker: Some(w), ctl }
}
