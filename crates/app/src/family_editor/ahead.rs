// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The shape of a value while it is being typed, and the value that broke the family. Both are
//! worked out off the UI thread; the document changes only when the value is entered.

use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

use ddc_geom::cancel::{scope, Token};
use ddc_geom::component::flex::{what_broke, Broke};
use ddc_geom::component::{Built, Family};

use super::{words, Eval};

/// Work on a thread of its own; dropping it cancels the work.
pub(super) struct Job<T> {
    rx: Receiver<T>,
    token: Token,
    /// How far the work is, in steps of its own.
    pub done: Arc<AtomicUsize>,
}

impl<T: Send + 'static> Job<T> {
    pub fn start(name: &str, work: impl FnOnce(&AtomicUsize) -> T + Send + 'static) -> Option<Self> {
        let (tx, rx) = channel();
        let (token, done) = (Token::new(), Arc::new(AtomicUsize::new(0)));
        let (own, count) = (token.clone(), done.clone());
        let run = move || {
            let _ = tx.send(scope(&own, || work(&count)));
        };
        // the browser has no worker threads
        if cfg!(target_arch = "wasm32") {
            run();
        } else {
            crate::jobs::spawn_guarded(name, run, |_| {}).ok()?;
        }
        Some(Self { rx, token, done })
    }

    /// The answer, `None` while it is worked on; `Err`: there will be none.
    pub fn take(&self) -> Result<Option<T>, ()> {
        match self.rx.try_recv() {
            Ok(x) => Ok(Some(x)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(()),
        }
    }
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.token.cancel();
    }
}

/// A text to look at: the definition with the typed value, the shown type, the definition it
/// was typed over.
pub(super) struct Typed {
    pub text: String,
    pub ty: Option<String>,
    pub was: String,
}

struct Seen {
    eval: Eval,
    broke: Option<Broke>,
}

fn look(t: &Typed) -> Seen {
    let eval = Eval::compute(&t.text, t.ty.as_deref());
    let was = Family::parse(&t.was).ok();
    let broke = was.zip(eval.family.as_ref()).and_then(|(was, now)| what_broke(&was, now, t.ty.as_deref()));
    Seen { eval, broke }
}

/// The preview of a typed value.
#[derive(Default)]
pub struct Ahead {
    key: Option<String>,
    since: f64,
    waiting: bool,
    job: Option<Job<Seen>>,
    seen: Option<Seen>,
}

impl Ahead {
    const REST_S: f64 = 0.15;

    /// Called each frame with what names the typed value, `None` when nothing is being typed.
    /// `text` is asked once the typing rests. True when another shape is to be drawn.
    pub(super) fn follow(&mut self, key: Option<String>, now: f64, text: impl FnOnce() -> Option<Typed>) -> bool {
        if self.key != key {
            self.job = None;
            self.waiting = key.is_some();
            self.key = key;
            self.since = now;
            if self.key.is_none() {
                return self.seen.take().is_some();
            }
        }
        let mut fresh = false;
        if let Some(job) = &self.job {
            match job.take() {
                Ok(None) => {}
                Ok(seen) => (self.seen, self.job, fresh) = (seen, None, true),
                Err(()) => (self.seen, self.job, fresh) = (None, None, true),
            }
        }
        if self.waiting && now - self.since >= Self::REST_S {
            self.waiting = false;
            match text() {
                Some(t) => self.job = Job::start("family-preview", move |_| look(&t)),
                None => fresh |= self.seen.take().is_some(),
            }
        }
        fresh
    }

    pub(super) fn busy(&self) -> bool {
        self.waiting || self.job.is_some()
    }

    /// The family with the typed value, when it has a shape to draw.
    pub(super) fn eval(&self) -> Option<&Eval> {
        self.seen.as_ref().map(|s| &s.eval).filter(|e| e.resolved.is_some() && e.built.is_some())
    }

    pub(super) fn built(&self) -> Option<&Built> {
        self.eval()?.built.as_ref()
    }

    /// Why the typed value does not work.
    pub(super) fn fault(&self) -> Option<String> {
        let s = self.seen.as_ref()?;
        match (&s.broke, s.eval.family.as_ref()) {
            (Some(b), Some(f)) => Some(words::broke(f, b)),
            _ => s.eval.error.clone(),
        }
    }
}

/// Which value broke the family after an edit, and the last one that works.
#[derive(Default)]
pub struct Why {
    key: (String, Option<String>),
    /// The latest text that stood.
    good: Option<String>,
    job: Option<Job<Option<Broke>>>,
    pub found: Option<Broke>,
}

impl Why {
    pub(super) fn poll(&mut self, eval: &Eval) {
        if self.key.0 != eval.text || self.key.1 != eval.ty {
            self.key = (eval.text.clone(), eval.ty.clone());
            (self.job, self.found) = (None, None);
            match (self.good.clone(), eval.family.clone()) {
                (Some(good), Some(now)) if good != eval.text => {
                    let ty = eval.ty.clone();
                    self.job = Job::start("family-why", move |_| what_broke(&Family::parse(&good).ok()?, &now, ty.as_deref()));
                }
                _ if eval.error.is_none() => self.good = Some(eval.text.clone()),
                _ => {}
            }
        }
        let Some(job) = &self.job else { return };
        match job.take() {
            Ok(None) => {}
            Ok(Some(found)) => {
                if found.is_none() && eval.error.is_none() {
                    self.good = Some(eval.text.clone());
                }
                (self.found, self.job) = (found, None);
            }
            Err(()) => self.job = None,
        }
    }

    pub(super) fn busy(&self) -> bool {
        self.job.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "family Table\nparam Width length type 1m\nparam Leg length type 50mm\n\
        ref L x = Leg\nref R x = Width - Leg\nextrude Rail rect(L, 0, R, 50mm) z(0, 50mm)\n";

    fn until(mut done: impl FnMut(f64) -> bool) {
        let start = web_time::Instant::now();
        while !done(1.0 + start.elapsed().as_secs_f64()) {
            assert!(start.elapsed().as_secs() < 60, "no answer");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn a_typed_value_is_shown_before_it_is_entered() {
        let mut a = Ahead::default();
        let typed = |w: &str| Some(Typed { text: TABLE.replace("type 1m", &format!("type {w}")), ty: None, was: TABLE.into() });
        let key = |w: &str| Some(w.to_string());
        assert!(!a.follow(key("2m"), 0.0, || panic!("the typing has not rested")) && a.busy());
        until(|t| a.follow(key("2m"), t, || typed("2m")));
        let b = a.built().unwrap().bbox;
        assert!((b[1].x - b[0].x - 1.9).abs() < 1e-9 && a.fault().is_none(), "{b:?}");
        // the last shape stays until the next one is there
        a.follow(key("80mm"), 100.0, || None);
        assert!(a.built().is_some());
        until(|t| a.follow(key("80mm"), 100.0 + t, || typed("80mm")));
        let said = a.fault().unwrap();
        assert!(said.contains("Width") && said.contains("80") && said.contains("10"), "{said}");
        assert!(a.follow(None, 200.0, || None) && a.built().is_none(), "nothing typed: the family itself");
    }

    #[test]
    fn the_value_that_broke_the_family_is_found_after_any_edit() {
        let mut w = Why::default();
        w.poll(&Eval::compute(TABLE, None));
        assert!(!w.busy() && w.found.is_none());
        let bad = Eval::compute(&TABLE.replace("50mm\nref", "700mm\nref"), None);
        until(|_| {
            w.poll(&bad);
            !w.busy()
        });
        let b = w.found.clone().unwrap();
        assert!(b.param == "Leg" && b.works > 0.49 && b.works <= 0.5, "{b:?}");
        w.poll(&Eval::compute(TABLE, None));
        assert!(w.found.is_none(), "undone: nothing is broken");
    }
}
