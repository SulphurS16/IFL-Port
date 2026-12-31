//! What the port asks of the PC's memory. The standard library ends a program without a word where there is none; here it is asked again for a moment, as the system may just be
//! making its page file larger, and then the player is told. (After another port of the author's, `mem.rs`.) Small pieces come from a store of the port's own (`sys::pieces`).

use std::alloc::{GlobalAlloc, Layout};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

struct Asked;
#[cfg(not(feature = "counted"))]
#[global_allocator]
static HEAP: Asked = Asked;

/// The last words take some, too.
static SPARE: Mutex<Option<Vec<u8>>> = Mutex::new(None);
/// At the start.
pub fn begin() {
    if let Ok(mut s) = SPARE.lock() {
        *s = Some(vec![1; 4 << 20]);
    }
    let _ = clib::heap::NONE_LEFT.set(none_left);
}
fn none_left() -> ! {
    let _ = SPARE.lock().map(|mut s| s.take());
    crate::stop(config::exit::NO_MEMORY, Err("the PC has no memory left"))
}
#[cold]
fn again(size: usize, ask: impl Fn() -> *mut u8) -> *mut u8 {
    static ENDS: AtomicBool = AtomicBool::new(false);
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(100));
        let p = ask();
        if !p.is_null() {
            return p;
        }
    }
    // (Nobody means as much as that: a wrong number, which whoever asks has to answer for.)
    if size > 1 << 32 || ENDS.swap(true, Relaxed) {
        return std::ptr::null_mut();
    }
    none_left()
}
static PIECES: sys::pieces::Pieces = sys::pieces::Pieces;
// SAFETY: that store, and the system's own allocator behind it, asked more than once.
unsafe impl GlobalAlloc for Asked {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { PIECES.alloc(l) };
        if p.is_null() { again(l.size(), || unsafe { PIECES.alloc(l) }) } else { p }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let p = unsafe { PIECES.alloc_zeroed(l) };
        if p.is_null() { again(l.size(), || unsafe { PIECES.alloc_zeroed(l) }) } else { p }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { PIECES.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        let q = unsafe { PIECES.realloc(p, l, size) };
        if q.is_null() { again(size, || unsafe { PIECES.realloc(p, l, size) }) } else { q }
    }
}
