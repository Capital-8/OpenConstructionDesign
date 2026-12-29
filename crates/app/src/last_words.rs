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
/// Starts the line of a run the system closes: a shutdown, a restart, a sign-out.
pub const CLOSED: &str = "closed by the system:";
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

/// The log tells that the system closed the run, and of no fault before that.
pub(crate) fn by_system(log: &str) -> bool {
    log.lines().any(|l| l.starts_with(CLOSED)) && !log.lines().any(|l| l.starts_with(FAULT))
}

/// From now on the end of this run is noted in `log`; for a window also that the system closes it.
pub fn arm(log: &Path, window: bool) {
    let Ok(f) = std::fs::OpenOptions::new().append(true).open(log) else { return };
    if LOG.set(f).is_ok() {
        #[cfg(windows)]
        fault::watch();
        if window {
            #[cfg(any(unix, windows))]
            closing::watch();
        }
    }
}

#[cfg(any(unix, windows))]
fn closed(how: &str) {
    let mut l = Line::new();
    let _ = writeln!(l, "{CLOSED} {how}");
    put(&l);
}

/// Windows tells every top-level window about the end of the session. A hidden one on its own
/// thread hears it even while the program's window is busy; the message never reaches winit's hook.
#[cfg(windows)]
mod closing {
    use super::closed;
    use std::ffi::c_void;

    pub(super) const END_SESSION: u32 = 0x0016;

    type Proc = unsafe extern "system" fn(isize, u32, usize, isize) -> isize;

    #[allow(dead_code)] // the layout is the system's
    #[repr(C)]
    struct Class {
        style: u32,
        proc_: Proc,
        class_extra: i32,
        window_extra: i32,
        instance: isize,
        icon: isize,
        cursor: isize,
        brush: isize,
        menu: *const u16,
        name: *const u16,
    }

    #[allow(dead_code)] // the layout is the system's
    #[repr(C)]
    struct Msg {
        window: isize,
        message: u32,
        w: usize,
        l: isize,
        time: u32,
        at: [i32; 2],
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(c: *const Class) -> u16;
        #[allow(clippy::too_many_arguments)]
        fn CreateWindowExW(
            ex: u32,
            class: *const u16,
            title: *const u16,
            style: u32,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: isize,
            menu: isize,
            instance: isize,
            param: *const c_void,
        ) -> isize;
        fn GetMessageW(m: *mut Msg, window: isize, from: u32, to: u32) -> i32;
        fn DispatchMessageW(m: *const Msg) -> isize;
        fn DefWindowProcW(window: isize, message: u32, w: usize, l: isize) -> isize;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> isize;
    }

    /// `w` is 0 when the shutdown was called off.
    pub(super) unsafe extern "system" fn hear(window: isize, message: u32, w: usize, l: isize) -> isize {
        if message == END_SESSION {
            if w != 0 {
                closed("end of the session");
            }
            return 0;
        }
        DefWindowProcW(window, message, w, l)
    }

    pub(super) fn watch() {
        let watch = || {
            let name: Vec<u16> = "ddc_session_end\0".encode_utf16().collect();
            // SAFETY: `name` and the structs outlive the calls; a window of this thread is served by its loop
            unsafe {
                let instance = GetModuleHandleW(std::ptr::null());
                let class = Class {
                    style: 0,
                    proc_: hear,
                    class_extra: 0,
                    window_extra: 0,
                    instance,
                    icon: 0,
                    cursor: 0,
                    brush: 0,
                    menu: std::ptr::null(),
                    name: name.as_ptr(),
                };
                if RegisterClassW(&class) == 0 {
                    return;
                }
                // never shown, but top-level: a message-only window gets no word of the session
                let (n, none) = (name.as_ptr(), std::ptr::null());
                if CreateWindowExW(0, n, n, 0, 0, 0, 0, 0, 0, 0, instance, none) == 0 {
                    return;
                }
                let mut m: Msg = std::mem::zeroed();
                while GetMessageW(&mut m, 0, 0, 0) > 0 {
                    DispatchMessageW(&m);
                }
            }
        };
        // a panic here goes to the log through the panic note; nothing waits for this thread
        let _ = crate::jobs::spawn_guarded("session end", watch, |_| ());
    }
}

/// A sign-out or a shutdown ends the program with a signal.
#[cfg(unix)]
mod closing {
    use super::closed;

    const HANGUP: i32 = 1;
    const TERMINATE: i32 = 15;
    const DEFAULT: usize = 0;
    const IGNORED: usize = 1;

    extern "C" {
        fn signal(sig: i32, handler: usize) -> usize;
        fn raise(sig: i32) -> i32;
    }

    /// Only `write` and the default action: both are allowed inside a signal.
    extern "C" fn hear(sig: i32) {
        closed("asked to end");
        // SAFETY: plain calls of the C library; the default action ends the program
        unsafe {
            signal(sig, DEFAULT);
            raise(sig);
        }
    }

    pub(super) fn watch() {
        for sig in [HANGUP, TERMINATE] {
            // SAFETY: `hear` has the signature of a handler and lives as long as the program
            unsafe {
                if signal(sig, hear as extern "C" fn(i32) as usize) == IGNORED {
                    signal(sig, IGNORED);
                }
            }
        }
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

#[cfg(test)]
thread_local! {
    /// Lines this thread put, with or without a log.
    static SAID: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn put(l: &Line) {
    #[cfg(test)]
    let _ = SAID.try_with(|s| s.borrow_mut().push(String::from_utf8_lossy(l.bytes()).into_owned()));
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
    fn a_shutdown_is_told_from_a_fault() {
        let closed = format!("run 1, version 1\n{CLOSED} end of the session\n");
        assert!(by_system(&closed));
        assert!(!by_system("run 1, version 1\n"));
        assert!(!by_system(&format!("{closed}{FAULT} code 0xc0000005\n")));
    }

    #[cfg(windows)]
    #[test]
    fn a_shutdown_that_was_called_off_writes_no_line_and_the_real_one_does() {
        // with one test thread the lines of other tests are here too
        SAID.with(|s| s.borrow_mut().clear());
        let said = || SAID.with(|s| s.borrow().clone());
        // SAFETY: the handler touches no window for this message
        let hear = |w| unsafe { closing::hear(0, closing::END_SESSION, w, 0) };
        assert_eq!(hear(0), 0);
        assert!(said().is_empty(), "called off: {:?}", said());
        assert_eq!(hear(1), 0);
        assert_eq!(said(), [format!("{CLOSED} end of the session\n")]);
        assert!(by_system(&said()[0]));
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
