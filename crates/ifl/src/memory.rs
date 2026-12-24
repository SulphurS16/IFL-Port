//! The game's memory: two large blocks it divides itself (what the processor writes for the card, and what the card works with), what its
//! frames bring along, and its heap, which is the port's own allocator.
//!
//! The card reads the first block and the frames' memory where they lie. The second was the PS4's card's own: there the card here has
//! its own copies of what it needs, so the port keeps the list of what the game took in it.

use clib::heap;
use host::{for_game, ours};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use sys::{Access, memory};

/// What the game is told there is. The card's block takes what is left beside the first block and the heap.
const ALL: u64 = 5056 << 20;
/// Room for the game's blocks and the frames' memory, at addresses the card's descriptions can hold (40 bits), where nothing of the
/// system's lies.
const NEAR: usize = 512 << 20;
const FRAMES: usize = 1 << 30;
/// (The engine takes 3,391 MB.)
const CARD: usize = 3456 << 20;
/// Addresses for the targets of the engine's own sizes, each with room for the largest picture (`display::MOST`), so that the sizes can change while the game
/// runs. The card has these to itself; what the processor clears when the game starts gets memory (`target_memory`), all else is addresses alone.
const TARGETS: usize = 128 << 30;
const PLACES: [[usize; 4]; 3] = [
    [0x20_0000_0000, 0x28_0000_0000, 0x30_0000_0000, 0x38_0000_0000],
    [0x40_0000_0000, 0x48_0000_0000, 0x50_0000_0000, 0xC0_0000_0000],
    [0x80_0000_0000, 0x88_0000_0000, 0x90_0000_0000, 0xA0_0000_0000],
];

/// What the processor and the card's programs write in turn: part of each frame's memory (twice what one takes), the particles' pool.
pub const FRAME_PART: usize = 2 * 0xF0_0000;
const PARTICLES: usize = 0x3C0_0000;
const BOTH: usize = FRAME_PART + PARTICLES;

/// Where they lie: near, frames, the card's, the targets'.
static ROOM: OnceLock<[usize; 4]> = OnceLock::new();
fn room() -> [usize; 4] {
    *ROOM.get_or_init(|| {
        let sizes = [NEAR, FRAMES, CARD, TARGETS];
        for p in PLACES {
            let got: Vec<_> = p.iter().zip(sizes).map(|(at, n)| (memory::take(*at, n), *at, n)).collect();
            if got.iter().all(|g| g.0 == Some(g.1)) {
                return p;
            }
            got.iter().filter_map(|g| g.0.map(|at| (at, g.2))).for_each(|(at, n)| {
                memory::give_back(at, n);
            });
        }
        crate::end(Err("there is no room for its memory"))
    })
}
/// The game's two blocks and the frames' memory: where, how long (test runs leave them out when they look through the game's memory).
pub fn blocks() -> [(usize, usize); 3] {
    let [near, frames, card, _] = room();
    [(near, NEAR), (frames, FRAMES), (card, CARD)]
}
/// The programs that move particles (0x483950 and 0x482d70 fill their slots): they read them as the frame before left them in slot 1, write
/// them to written slot 1 and append the records they are drawn from to written slot 2.
pub const MOVES: draw::Moves = draw::Moves { before: 1, now: 1, into: 2 };

/// The targets the game's draws read while they draw to them (decals the surfaces, see-through things the depth): four formats, of four channels with 16 and with 8
/// bits, and depth with stencil and without. Found by the renderer itself, which tells of others (`Images::found_looped`).
const LOOPED: [gpu::Format; 4] = [gpu::Format(9), gpu::Format(27), gpu::Format(20), gpu::Format::D32F];
/// What the card needs to know of it.
pub fn layout() -> draw::Layout {
    let [near, frames, card, targets] = room();
    draw::Layout { shared: vec![(near, near + NEAR), (frames, frames + FRAMES)], own: (card, card + CARD), targets: (targets, targets + TARGETS), both: BOTH, taken, frames: for_frames, time: crate::display::card_time, lost: || crate::stop(config::exit::CARD_LOST, Err("the graphics card doesn't answer any more")), folder: crate::places::own().to_path_buf(), programs: crate::places::made().join("programs"), moves: Some(MOVES), numbers: &crate::tiles::NUMBERS, looped: &LOOPED, known: crate::prepare::known() }
}
fn share(at: usize, size: usize) {
    if let Some(k) = draw::card() {
        // SAFETY: filled just now, never given back, and nobody has it yet.
        if let Err(e) = unsafe { k.space.share(at, size) } {
            crate::end(Err(&format!("the card can't read the game's memory: {e}")));
        }
    }
}
/// More memory for what frames bring along.
pub fn for_frames(size: usize) -> Option<usize> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let size = memory::pages(size);
    let at = NEXT.fetch_add(size, Relaxed);
    if at + size > FRAMES {
        return None;
    }
    let at = room()[1] + at;
    memory::fill(at, size, Access::Write).then(|| share(at, size)).map(|_| at)
}

/// Addresses for a target the card has to itself, with room for so much; for good.
pub fn for_target(size: usize) -> Option<usize> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let at = NEXT.fetch_add(size.next_multiple_of(PAGE), Relaxed);
    (at + size <= TARGETS).then(|| room()[3] + at)
}
/// What is at a target's place now: so much of it gets memory. (The engine clears four of them itself as the game starts.)
pub fn target_memory(at: usize, size: usize) {
    static HAVE: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());
    let from = room()[3];
    if !(from..from + TARGETS).contains(&at) {
        return;
    }
    let mut l = HAVE.lock().unwrap();
    let have = l.entry(at).or_default();
    // (It clears whole tiles: up to seven rows more than there are.)
    let size = memory::pages(size + size / 16 + (64 << 10));
    if size > *have && memory::fill(at, size, Access::Write) {
        *have = size;
    }
}

// --- What the game takes of its two blocks ----------------------------------------------------------------------------------------

/// Steps the card's block is given out in: no two things share a page, so each can have its own copy on the card.
const PAGE: usize = draw::space::PAGE;

#[derive(Default)]
struct Pieces {
    /// By where they begin: sizes.
    free: BTreeMap<usize, usize>,
    /// With the engine's number for what it is for.
    taken: BTreeMap<usize, (usize, u32)>,
}
impl Pieces {
    /// The smallest hole it fits in.
    fn take(&mut self, size: usize, align: usize, tag: u32) -> Option<usize> {
        let fits = |(at, n): (&usize, &usize)| {
            let from = at.next_multiple_of(align);
            (from + size <= at + n).then_some((*n, *at, from))
        };
        let (n, at, from) = self.free.iter().filter_map(fits).min()?;
        self.free.remove(&at);
        if from > at {
            self.free.insert(at, from - at);
        }
        if from + size < at + n {
            self.free.insert(from + size, at + n - from - size);
        }
        self.taken.insert(from, (size, tag));
        Some(from)
    }
    fn give(&mut self, at: usize) -> Option<usize> {
        let (size, _) = self.taken.remove(&at)?;
        let (mut from, mut to) = (at, at + size);
        if let Some((a, n)) = self.free.range(..at).next_back().map(|(a, n)| (*a, *n)).filter(|(a, n)| a + n == from) {
            self.free.remove(&a);
            (from, _) = (a, n);
        }
        if let Some(n) = self.free.remove(&to) {
            to += n;
        }
        self.free.insert(from, to - from);
        Some(size)
    }
}
/// The near block's, the card's.
static PIECES: [Mutex<Pieces>; 2] = [const { Mutex::new(Pieces { free: BTreeMap::new(), taken: BTreeMap::new() }) }; 2];

/// What something in the card's block was taken in.
fn taken(address: usize) -> Option<(usize, usize)> {
    let p = PIECES[1].lock().unwrap();
    p.taken.range(..=address).next_back().map(|(at, (n, _))| (*at, at + n)).filter(|r| address < r.1)
}

/// One of the engine's blocks: size, a number of the PS4's, where it lies.
#[repr(C)]
struct Block {
    size: u64,
    number: u64,
    at: u64,
}
/// Which of the engine's two dividers of blocks it is.
fn which(divider: usize) -> usize {
    (divider != host::at(0xf10f00)) as usize
}

// SAFETY, for all of these: the engine's own objects and pieces.
for_game! {
    /// `kind`: 0 is the block the processor writes and the card reads, 3 the card's.
    fn take_block(b: *mut Block, size: u64, kind: u32, _access: u32) -> bool {
        let b = unsafe { &mut *b };
        if b.at != 0 {
            return true;
        }
        let (n, i) = (memory::pages(size as usize), (kind != 0) as usize);
        if n > [NEAR, CARD][i] {
            return false;
        }
        // (Filled with zeroes where it is first touched: what the game never uses costs nothing.)
        let at = room()[i * 2];
        if !memory::fill(at, n, Access::Write) {
            crate::say!("there isn't enough memory for a block of {} MB", n >> 20);
            return false;
        }
        if i == 0 {
            share(at, n);
        }
        PIECES[i].lock().unwrap().free.insert(at, n);
        crate::say!("a block of {} MB at {at:#x}", n >> 20);
        *b = Block { size: n as u64, number: 0, at: at as u64 };
        true
    }
    fn give_block_back(b: *mut Block) {
        // (Only at the very end.)
        unsafe { *b = Block { size: 0, number: 0, at: 0 } };
    }
    fn card_take(divider: usize, size: usize, align: usize, tag: u32) -> usize {
        let i = which(divider);
        if (i, size, tag) == (1, PARTICLES, 0x25) && let Some(k) = draw::card() {
            return k.both + FRAME_PART;
        }
        let (size, align) = match i {
            0 => (size.max(1).next_multiple_of(16), align.max(16)),
            _ => (size.max(1).next_multiple_of(PAGE), align.max(PAGE)),
        };
        let at = PIECES[i].lock().unwrap().take(size, align.next_power_of_two(), tag);
        if at.is_none() {
            crate::say!("no {} KB left of the {} memory (for {tag:#x})", size >> 10, ["near", "card's"][i]);
        }
        at.unwrap_or(0)
    }
    fn card_give(divider: usize, at: usize) {
        if at == 0 {
            return;
        }
        // (A target's place of the largest size stays with it.)
        let size = PIECES[which(divider)].lock().unwrap().give(at);
        if let (Some(n), Some(k)) = (size, draw::card()) {
            k.forget(at, at + n);
        }
    }
    fn the_heap() -> usize {
        host::at(0x1f6e250)
    }
    fn heap_take(_heap: usize, size: usize, align: usize) -> *mut u8 {
        heap::take(size, align)
    }
    fn heap_resize(_heap: usize, piece: *mut u8, size: usize, align: usize) -> *mut u8 {
        unsafe { heap::resize(piece, size, align) }
    }
    fn heap_give(_heap: usize, piece: *mut u8) {
        unsafe { heap::give(piece) }
    }
    fn sceKernelGetDirectMemorySize() -> u64 {
        ALL
    }
}
/// Says what the processor wrote into memory the card has copies of, without the port knowing (for development).
pub fn check() {
    let Some(k) = draw::card().filter(|k| k.work.check.on.load(Relaxed)) else { return };
    for (from, to) in k.work.check.changed().into_iter().take(24) {
        let p = PIECES[1].lock().unwrap();
        let of = p.taken.range(..=from).next_back().map_or(String::new(), |(at, (n, tag))| format!(", {:#x} into {} KB taken for {tag:#x}", from - at, n >> 10));
        crate::say!("the processor wrote {from:#x} to {to:#x}{of}");
        drop(p);
        sys::fault::who_writes(from, to, |code, at, sp| crate::say!("  {at:#x} is written by {}, called from {}", crate::report::place(code), crate::report::callers(sp, 5).iter().map(|a| format!("{a:x}")).collect::<Vec<_>>().join(" ")));
    }
}
/// What is taken of each block, by the engine's numbers for it: pieces and bytes (for development).
pub fn tell() {
    for (p, name) in PIECES.iter().zip(["near", "the card's"]) {
        let p = p.lock().unwrap();
        let mut by: BTreeMap<u32, (usize, usize)> = BTreeMap::new();
        p.taken.values().for_each(|(n, tag)| {
            let x = by.entry(*tag).or_default();
            (x.0, x.1) = (x.0 + 1, x.1 + n);
        });
        let l: Vec<_> = by.iter().map(|(t, (n, b))| format!("{t:#x}: {n} x, {} KB", b >> 10)).collect();
        crate::say!("{name} memory: {} MB free; {}", p.free.values().sum::<usize>() >> 20, l.join("; "));
    }
}
ours! {
    take_block: 0x380dd0, fn(*mut Block, u64, u32, u32) -> bool, take_block;
    give_block_back: 0x380e60, fn(*mut Block), give_block_back;
    card_take: 0x61ee0, fn(usize, usize, usize, u32) -> usize, card_take;
    card_give: 0x62770, fn(usize, usize), card_give;
    the_heap: 0x381000, fn() -> usize, the_heap;
    heap_take: 0x380fb0, fn(usize, usize, usize) -> *mut u8, heap_take;
    heap_resize: 0x380fd0, fn(usize, *mut u8, usize, usize) -> *mut u8, heap_resize;
    heap_give: 0x380ff0, fn(usize, *mut u8), heap_give;
}
crate::system! {
    sceKernelGetDirectMemorySize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_come_back_whole() {
        let mut p = Pieces::default();
        p.free.insert(0x1000, 0x10000);
        let a = p.take(0x100, 0x100, 1).unwrap();
        let b = p.take(0x2000, 0x2000, 2).unwrap();
        let c = p.take(0x30, 16, 3).unwrap();
        assert!(b.is_multiple_of(0x2000) && p.taken.len() == 3);
        for (x, n) in [(b, 0x2000), (a, 0x100), (c, 0x30)] {
            assert_eq!(p.give(x), Some(n));
        }
        assert_eq!(p.give(a), None);
        assert_eq!(p.free.iter().collect::<Vec<_>>(), [(&0x1000, &0x10000)]);
        assert_eq!(p.take(0x20000, 16, 1), None);
    }
}
