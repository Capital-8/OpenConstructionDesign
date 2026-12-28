// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Ends no panic hook sees: a fault in a driver, a full stack, memory the system refused. Such a
//! run puts one line in its own log before it goes; the next start reads it
//! (`shell::recover_win::record_silent_end`). Nothing here uses the heap or waits for a lock.

use std::alloc::{GlobalAlloc, Layout, System};
use std::fmt::Write as _;
use std::fs::File;
use std::io::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::OnceLock;

/// Starts the line of a run that ends by a fault.
pub const FAULT: &str = "unexpected end:";
/// Starts the line about memory the system refused; the program may live on after it.
pub const REFUSED: &str = "memory refused:";
/// Bytes one run may add to its log after the start.
pub const LOG_MAX: u64 = 256 * 1024;
/// Refused requests one run notes.
const REFUSED_MAX: u32 = 32;

/// The log of this run, open from the start: a later start moves the file to another name.
static LOG: OnceLock<File> = OnceLock::new();
static WRITTEN: AtomicU64 = AtomicU64::new(0);
static NOTED: AtomicU32 = AtomicU32::new(0);

/// A line built on the stack; what does not fit is cut.
struct Line {
    buf: [u8; 400],
    len: usize,
}

impl Line {
    fn new() -> Self {
        Self { buf: [0; 400], len: 0 }
    }

    fn bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }
}

impl std::fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let n = s.len().min(self.buf.len() - self.len);
        self.buf[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

/// From now on the end of this run is noted in `log`.
pub fn arm(log: &Path) {
    let Ok(f) = std::fs::OpenOptions::new().append(true).open(log) else { return };
    if LOG.set(f).is_ok() {
        #[cfg(windows)]
        fault::watch();
    }
}

/// Appends to the log of this run; `false` when it has none.
pub(crate) fn append(text: &str) -> bool {
    let Some(mut f) = LOG.get() else { return false };
    let n = text.len() as u64 + 1;
    if WRITTEN.fetch_add(n, Ordering::Relaxed) + n <= LOG_MAX {
        let _ = writeln!(f, "{text}");
    }
    true
}

fn put(l: &Line) {
    if let Some(mut f) = LOG.get() {
        let _ = f.write_all(l.bytes());
    }
}

fn refused_line(bytes: usize, held_mb: u64) -> Line {
    let mut l = Line::new();
    let _ = writeln!(l, "{REFUSED} {bytes} bytes asked for, {held_mb} MB held");
    l
}

#[cold]
fn refused(bytes: usize) {
    if NOTED.fetch_add(1, Ordering::Relaxed) < REFUSED_MAX {
        put(&refused_line(bytes, private_mb()));
    }
}

/// The system's allocator. A request it refuses is noted: the program mostly ends right after.
pub struct Noted;

// SAFETY: every call goes to `System` unchanged; the note neither allocates nor unwinds.
unsafe impl GlobalAlloc for Noted {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = System.alloc(l);
        if p.is_null() {
            refused(l.size());
        }
        p
    }

    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let p = System.alloc_zeroed(l);
        if p.is_null() {
            refused(l.size());
        }
        p
    }

    unsafe fn realloc(&self, at: *mut u8, l: Layout, size: usize) -> *mut u8 {
        let p = System.realloc(at, l, size);
        if p.is_null() {
            refused(size);
        }
        p
    }

    unsafe fn dealloc(&self, at: *mut u8, l: Layout) {
        System.dealloc(at, l);
    }
}

/// Memory only this process holds, MB; 0 where it is not known.
#[cfg(windows)]
pub fn private_mb() -> u64 {
    #[allow(dead_code)] // the layout is the system's
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        page_faults: u32,
        sizes: [usize; 8],
        private: usize,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(h: isize, c: *mut Counters, cb: u32) -> i32;
    }
    let mut c = Counters { cb: std::mem::size_of::<Counters>() as u32, ..Default::default() };
    // SAFETY: `c` is a writable PROCESS_MEMORY_COUNTERS_EX of the size given
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    if ok == 0 {
        0
    } else {
        c.private as u64 >> 20
    }
}

#[cfg(not(windows))]
pub fn private_mb() -> u64 {
    0
}

#[cfg(windows)]
mod fault {
    use super::{private_mb, put, Line, FAULT};
    use std::ffi::c_void;
    use std::fmt::Write as _;
    use std::sync::OnceLock;

    /// `EXCEPTION_RECORD`.
    #[allow(dead_code)] // the layout is the system's
    #[repr(C)]
    pub(super) struct Record {
        pub code: u32,
        pub flags: u32,
        pub next: *const Record,
        pub at: *const c_void,
        pub count: u32,
        pub info: [usize; 15],
    }

    #[allow(dead_code)] // the layout is the system's
    #[repr(C)]
    pub(super) struct Pointers {
        pub record: *const Record,
        pub context: *const c_void,
    }

    type Filter = unsafe extern "system" fn(*const Pointers) -> i32;

    #[link(name = "kernel32")]
    extern "system" {
        fn SetUnhandledExceptionFilter(f: Option<Filter>) -> Option<Filter>;
        fn GetModuleHandleExA(flags: u32, at: *const c_void, out: *mut isize) -> i32;
        fn GetModuleFileNameA(module: isize, buf: *mut u8, len: u32) -> u32;
    }

    static BEFORE: OnceLock<Option<Filter>> = OnceLock::new();

    pub(super) fn watch() {
        // SAFETY: `on_fault` has the signature asked for and lives as long as the program
        let before = unsafe { SetUnhandledExceptionFilter(Some(on_fault)) };
        let _ = BEFORE.set(before);
    }

    /// Notes the fault and lets the system go on with it.
    pub(super) unsafe extern "system" fn on_fault(p: *const Pointers) -> i32 {
        if let Some(r) = p.as_ref().and_then(|p| p.record.as_ref()) {
            let mut l = Line::new();
            let _ = writeln!(l, "{FAULT} code {:#010x} at {:#x}, {} MB held", r.code, r.at as usize, private_mb());
            // the name may cost the rest of a full stack: the line above is on disk by then
            put(&l);
            module_line(r.at);
        }
        match BEFORE.get() {
            Some(Some(f)) => f(p),
            _ => 0,
        }
    }

    /// The library the address lies in, by file name only, and the place in it.
    unsafe fn module_line(at: *const c_void) {
        let mut module = 0isize;
        // FROM_ADDRESS | UNCHANGED_REFCOUNT
        if GetModuleHandleExA(4 | 2, at, &mut module) == 0 {
            return;
        }
        let mut name = [0u8; 260];
        let n = (GetModuleFileNameA(module, name.as_mut_ptr(), name.len() as u32) as usize).min(name.len());
        let file = name[..n].rsplit(|b| *b == b'\\').next().unwrap_or_default();
        let mut l = Line::new();
        let _ = writeln!(
            l,
            "{FAULT} in {} + {:#x}",
            std::str::from_utf8(file).unwrap_or("?"),
            (at as usize).wrapping_sub(module as usize)
        );
        put(&l);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_longer_than_its_room_is_cut_without_a_panic() {
        let mut l = Line::new();
        for _ in 0..100 {
            let _ = write!(l, "0123456789");
        }
        assert_eq!(l.bytes().len(), 400);
        let l = refused_line(17_179_869_184, 912);
        assert_eq!(l.bytes(), b"memory refused: 17179869184 bytes asked for, 912 MB held\n");
    }

    #[test]
    fn the_allocator_answers_as_the_system_does() {
        let l = Layout::from_size_align(64, 8).unwrap();
        // SAFETY: the block is written within its size and freed with its own layout
        unsafe {
            let p = Noted.alloc_zeroed(l);
            assert!(!p.is_null() && *p == 0);
            *p = 7;
            let q = Noted.realloc(p, l, 128);
            assert!(!q.is_null() && *q == 7);
            Noted.dealloc(q, Layout::from_size_align(128, 8).unwrap());
            let huge = Layout::from_size_align(isize::MAX as usize - 7, 8).unwrap();
            assert!(Noted.alloc(huge).is_null(), "refused, not ended");
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_tells_how_much_memory_is_held() {
        assert!(private_mb() > 0);
    }
}
