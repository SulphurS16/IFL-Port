//! The game's memory: two large blocks it divides itself (what the processor writes for the card, and what the card works with), what its
//! frames bring along, and its heap, which is the port's own allocator.
//!
//! The card reads the first block and the frames' memory where they lie. The second was the PS4's card's own: there the card here has
//! its own copies of what it needs, so the port keeps the list of what the game took in it, and it has memory only where something lies (`side`).

use crate::side;
use clib::heap;
use host::{for_game, ours, theirs};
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
/// The first block has memory from its beginning on, as far as the game has filled it (it takes some 65 MB of the 512): so much at first, and more by this. What the card reads where it lies can
/// never be put out of the PC's memory, used or not.
const NEAR_FIRST: usize = 80 << 20;
const NEAR_STEP: usize = 16 << 20;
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

/// What the processor and the card's programs write in turn: part of each frame's memory (three times what one takes), the particles' pool.
pub const FRAME_PART: usize = 3 * 0xF0_0000;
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
    draw::Layout { shared: vec![(near, near + NEAR), (frames, frames + FRAMES)], own: (card, card + CARD), targets: (targets, targets + TARGETS), both: BOTH, taken, side: draw::Side { there: side::there, needed: side::needed, sent: side::sent, missed: |_, _| _ = side::MISSED.fetch_add(1, Relaxed) }, frames: for_frames, time: crate::display::card_time, lost: || crate::stop(config::exit::CARD_LOST, Err("the graphics card doesn't answer any more")), folder: crate::places::own().to_path_buf(), programs: crate::places::made().join("programs"), moves: Some(MOVES), numbers: &crate::tiles::NUMBERS, looped: &LOOPED, known: crate::prepare::known() }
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
    /// Holes on both sides of these never become one: the card knows what lies there as two.
    walls: Vec<usize>,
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
        if let Some((a, n)) = self.free.range(..at).next_back().map(|(a, n)| (*a, *n)).filter(|(a, n)| a + n == from && !self.walls.contains(&from)) {
            self.free.remove(&a);
            (from, _) = (a, n);
        }
        if let Some(n) = Some(to).filter(|t| !self.walls.contains(t)).and_then(|t| self.free.remove(&t)) {
            to += n;
        }
        self.free.insert(from, to - from);
        Some(size)
    }
}
/// The near block's, the card's.
static PIECES: [Mutex<Pieces>; 2] = [const { Mutex::new(Pieces { free: BTreeMap::new(), taken: BTreeMap::new(), walls: Vec::new() }) }; 2];

/// What is made ready together for the card around an address of its block: the piece it was taken in, or of a slot what `side` says.
fn taken(address: usize) -> Option<(usize, usize)> {
    let p = PIECES[1].lock().unwrap();
    let (at, tag) = p.taken.range(..=address).next_back().map(|(at, (n, tag))| ((*at, at + n), *tag)).filter(|(r, _)| address < r.1)?;
    drop(p);
    Some(if tag == SLOTS { side::unit(address, at) } else { at })
}
/// The engine's numbers for the slots of packages, and for the cubes of the surroundings (and four small things).
const SLOTS: u32 = 0xc6;
const CUBES: u32 = 0x70;
/// Whether a piece of the card's block is only a place: memory comes with what lies there.
fn only_a_place(size: usize, tag: u32) -> bool {
    tag == SLOTS || tag == CUBES && size > 64 << 20
}
/// How far the first block is filled.
static NEAR_FILLED: AtomicUsize = AtomicUsize::new(0);
/// More of the first block, at least so much. (With its lock held.)
fn more_near(p: &mut Pieces, least: usize) -> bool {
    let have = NEAR_FILLED.load(Relaxed);
    let more = memory::pages(least).max(if have == 0 { NEAR_FIRST } else { NEAR_STEP }).next_multiple_of(1 << 20).min(NEAR - have);
    let at = room()[0] + have;
    if more < least || !memory::fill(at, more, Access::Write) {
        return false;
    }
    share(at, more);
    NEAR_FILLED.store(have + more, Relaxed);
    p.walls.push(at);
    p.free.insert(at, more);
    true
}

// (How many bytes a part of a package takes.)
theirs! {
    part_size: 0x6d13f0, fn(usize) -> i32;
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
        // (Filled with zeroes where it is first touched.)
        let at = room()[i * 2];
        if i == 0 {
            if !more_near(&mut PIECES[0].lock().unwrap(), 0) {
                crate::say!("there isn't enough memory for a block of {} MB", n >> 20);
                return false;
            }
        } else {
            side::start(at, n);
            PIECES[i].lock().unwrap().free.insert(at, n);
        }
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
        let take = || {
            let mut p = PIECES[i].lock().unwrap();
            let align = align.next_power_of_two();
            p.take(size, align, tag).or_else(|| (i == 0 && more_near(&mut p, size + align)).then(|| p.take(size, align, tag))?)
        };
        let at = take().or_else(|| crate::gives::make_room().then(take)?);
        match at {
            Some(at) if i == 1 && only_a_place(size, tag) => {
                if tag == CUBES {
                    side::gathers(at, at + size);
                }
            }
            Some(at) if i == 1 => side::lies(at, at + size),
            _ => {}
        }
        if at.is_none() {
            crate::say!("no {} KB left of the {} memory (for {tag:#x})", size >> 10, ["near", "card's"][i]);
        }
        at.unwrap_or(0)
    }
    fn card_give(divider: usize, at: usize) {
        if at == 0 {
            return;
        }
        if !crate::begins::gives_later(divider, at) {
            piece_back(divider, at);
        }
    }
    /// A part of a package gets its place: in a slot, in a heap of the packages' own, among the hero's clothes. (1: it has one.)
    fn part_place(o: usize, package: usize, part: usize) -> u64 {
        let r = own::part_place()(o, package, part);
        if r as u32 == 1 {
            // SAFETY: the engine's own part, which has its place now.
            let (at, kind) = unsafe { (*((part + 0x10) as *const usize), *((part + 1) as *const i8)) };
            let size = theirs::part_size()(part).max(0) as usize;
            side::part(at, size);
            if in_main(kind) {
                IN_MAIN[0].fetch_add(1, Relaxed);
            }
        }
        r
    }
    /// Places go back, once the card is through with what lay there (`gives.rs` has mostly seen to all that; the engine then only strikes them off).
    fn slot_back(o: usize, what: usize) {
        // SAFETY: the engine's own note of a place to give back.
        let (at, kind) = unsafe { (*((what + 0x10) as *const usize), *((what + 0xc) as *const i8)) };
        goes_now(Place::Slot(kind), at);
        own::slot_back()(o, what)
    }
    fn heap_back(heap: usize, at: usize) -> u64 {
        goes_now(Place::Heap, at);
        own::heap_back()(heap, at)
    }
    fn clothes_back(o: usize, what: usize) {
        // SAFETY: as above.
        goes_now(Place::Clothes, unsafe { *((what + 0x10) as *const usize) });
        own::clothes_back()(o, what)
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
/// Whether a place for a part of a package, by the engine's number for its kind, is one of the slots in the PC's own memory: 0x38a530 takes 451 of a megabyte at the start.
fn in_main(kind: i8) -> bool {
    kind >> 4 == 0 && kind & 15 < 3
}
/// Such slots given out, and back.
static IN_MAIN: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
/// Room in the first block, as the engine takes it there itself.
pub fn near(size: usize, align: usize, tag: u32) -> usize {
    card_take(host::at(0xf10f00), size, align, tag)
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
    crate::say!("{}; {} slots for packages in the PC's own memory in use; the first block has {} MB", side::told(), IN_MAIN[0].load(Relaxed) - IN_MAIN[1].load(Relaxed), NEAR_FILLED.load(Relaxed) >> 20);
    if let Some(k) = draw::card() {
        crate::say!("memory of the device: {}", k.g.memory_told());
    }
    #[cfg(feature = "counted")]
    crate::say!("{}", crate::counted::told());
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
/// What a place of a package is: a slot (its kind), of the packages' own heap, among the hero's clothes.
#[derive(Clone, Copy)]
pub enum Place {
    Slot(i8),
    Heap,
    Clothes,
}
fn goes_now(p: Place, at: usize) {
    if !crate::gives::is_empty(at) {
        crate::begins::gives_back();
        empties(p, at);
    }
}
/// Nobody of ours reads such a place any more, and what it held goes.
pub fn empties(p: Place, at: usize) {
    let Place::Slot(kind) = p else { return side::part_gone(at, 0) };
    // SAFETY: the engine's own sizes.
    let slot = if kind & 15 < 3 { unsafe { *((host::at(0xbd8340) + (kind & 15) as usize * 4) as *const i32) as usize } } else { 0 };
    side::part_gone(at, slot);
    // (One in the PC's own memory stays there, for another part some time: until then it needs none. The engine gives it back only when no frame looks there any more.)
    if in_main(kind) && at != 0 {
        let (from, to) = (at.next_multiple_of(memory::PAGE), (at + slot) & !(memory::PAGE - 1));
        if to > from {
            memory::forget(from, to - from);
        }
        IN_MAIN[1].fetch_add(1, Relaxed);
    }
}
/// A piece goes back to its pool. **Free for others last of all**: this runs on a thread of its own (`gives.rs`), and until what lay there is forgotten and its pages are empty nobody may put
/// something new there. (The other way round, for half an hour on 2026-12-25, the new things' pages were emptied now and then, and the card wrote to address 0, a test run.)
pub fn piece_back(divider: usize, at: usize) {
    // (A target's place of the largest size stays with it.)
    let i = which(divider);
    let known = PIECES[i].lock().unwrap().taken.get(&at).copied();
    if let (Some((n, tag)), Some(k)) = (known, draw::card()) {
        k.forget(at, at + n);
        if i == 1 && !only_a_place(n, tag) {
            side::left(at, at + n);
        }
    }
    PIECES[i].lock().unwrap().give(at);
}
ours! {
    take_block: 0x380dd0, fn(*mut Block, u64, u32, u32) -> bool, take_block;
    give_block_back: 0x380e60, fn(*mut Block), give_block_back;
    card_take: 0x61ee0, fn(usize, usize, usize, u32) -> usize, card_take;
    card_give: 0x62770, fn(usize, usize), card_give;
    part_place (also): 0x38ade0, fn(usize, usize, usize) -> u64, part_place;
    slot_back (also): 0x38b6c0, fn(usize, usize), slot_back;
    heap_back (also): 0x3863c0, fn(usize, usize) -> u64, heap_back;
    clothes_back (also): 0x468310, fn(usize, usize), clothes_back;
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
