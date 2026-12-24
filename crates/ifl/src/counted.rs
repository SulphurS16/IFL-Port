//! What the port itself holds of the heap, by the size of the pieces (development: `--features counted`). The game's own pieces are counted by
//! `clib::heap`; what the heap has given out beyond these two is the graphics driver's and the system's.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// By powers of two: bytes held now, pieces held now.
static HELD: [[AtomicUsize; 2]; 48] = [const { [const { AtomicUsize::new(0) }; 2] }; 48];
/// Taken so far, in all.
static TAKEN: AtomicUsize = AtomicUsize::new(0);

fn of(size: usize) -> usize {
    size.max(1).ilog2() as usize
}

struct Counted;
// SAFETY: the system's own allocator does it all.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        note(l.size(), true);
        unsafe { System.alloc(l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        note(l.size(), true);
        unsafe { System.alloc_zeroed(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        note(l.size(), false);
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        note(l.size(), false);
        note(new, true);
        unsafe { System.realloc(p, l, new) }
    }
}
fn note(size: usize, taken: bool) {
    let [b, n] = &HELD[of(size)];
    if taken {
        (b.fetch_add(size, Relaxed), n.fetch_add(1, Relaxed));
        TAKEN.fetch_add(1, Relaxed);
    } else {
        (b.fetch_sub(size, Relaxed), n.fetch_sub(1, Relaxed));
    }
}
#[global_allocator]
static HEAP: Counted = Counted;

/// Has the game's large pieces told, each way to them the first time and its count and bytes with `told`.
pub fn large() {
    let _ = clib::heap::LARGE.set((512 << 10, |size| {
        let here = 0u64;
        let l = crate::report::callers(&raw const here as u64, 8);
        let mut w = WAYS.lock().unwrap();
        let x = w.entry(l.iter().map(|a| *a as u32).collect()).or_default();
        (x.0, x.1) = (x.0 + 1, x.1 + size);
    }));
}
/// By the places in the game's code on the way there: pieces taken so far, bytes.
static WAYS: std::sync::Mutex<std::collections::BTreeMap<Vec<u32>, (usize, usize)>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// The heap's pieces: the whole, the game's, the port's, and the port's by size.
pub fn told() -> String {
    let (all, there) = sys::memory::heap().unwrap_or_default();
    // (The large ones of the game's have pages of their own, beside the heap.)
    let large = clib::heap::given_out_alone();
    let game = clib::heap::given_out() - large;
    let l: Vec<(usize, usize, usize)> = HELD.iter().enumerate().map(|(i, [b, n])| (i, b.load(Relaxed), n.load(Relaxed))).collect();
    // (The game's pieces come through this allocator too.)
    let port = l.iter().map(|x| x.1).sum::<usize>().saturating_sub(game);
    let ways = WAYS.lock().unwrap();
    let mut w: Vec<_> = ways.iter().collect();
    w.sort_by_key(|x| std::cmp::Reverse(x.1.1));
    let w: Vec<_> = w.iter().take(14).map(|(w, (n, b))| format!("{n} of {} MB by {w:x?}", b >> 20)).collect();
    let by: Vec<_> = l.iter().filter(|x| x.1 >> 20 > 0).map(|(i, b, n)| format!("{} KB on: {} MB in {n}", (1usize << i) as f64 / 1024.0, b >> 20)).collect();
    format!(
        "beside the heap the game has {} MB in large pieces; the heap has given out {} MB and takes {} MB for that: the game's {} MB, the port's own {} MB, others' {} MB; {} pieces taken so far; the game's and the port's by size: {}; the game's large ones so far: {}",
        large >> 20,
        all >> 20,
        there >> 20,
        game >> 20,
        port >> 20,
        all.saturating_sub(game + port) >> 20,
        TAKEN.load(Relaxed),
        by.join(", "),
        w.join("; ")
    )
}
