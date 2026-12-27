//! Probe, never joins: time and SQL statements between the marks of one function.
use std::cell::{Cell, RefCell};
use web_time::Instant;

thread_local! {
    static SQL: Cell<i64> = const { Cell::new(0) };
    static ROWS: RefCell<Vec<(&'static str, f64, i64)>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn sql_total() -> i64 {
    SQL.with(|s| {
        s.set(s.get() + ddc_model::sql_count::take().statements);
        s.get()
    })
}

#[derive(Default)]
pub(crate) struct Lap(Option<(&'static str, Instant, i64)>);

impl Lap {
    pub(crate) fn at(&mut self, name: &'static str) {
        self.close();
        let q = sql_total();
        self.0 = Some((name, Instant::now(), q));
    }

    fn close(&mut self) {
        if let Some((name, t, q)) = self.0.take() {
            let ms = t.elapsed().as_secs_f64() * 1e3;
            let q = sql_total() - q;
            ROWS.with(|r| r.borrow_mut().push((name, ms, q)));
        }
    }
}

impl Drop for Lap {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
pub(crate) fn take() -> Vec<(&'static str, f64, i64)> {
    ROWS.with(RefCell::take)
}
