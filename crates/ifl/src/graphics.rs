//! The game's calls into Sony's graphics library, answered by `gnm`: descriptions, words of state, what lies in which slot, draws,
//! marks and waits. None of the library's own functions run. The engine's contexts keep their place in its memory; what is recorded
//! lies in a context of ours each of them points to.

use draw::List;
use gnm::record::{Place, Shape, Slots};
use gnm::words::{Color, Depth, TextureWish};
use gnm::{Arena, Buffer, Format, Stage, Texture, layout};
use host::{for_game, ours};
use std::sync::atomic::{AtomicI32, Ordering::SeqCst};

/// What the frames bring along.
pub static FRAMES: Arena = Arena::new(crate::memory::for_frames);

/// The library's command buffer, inside the engine's context. Ours hangs where the library kept how much it had handed over.
const OURS: usize = 0x30;
/// From a context's table of slots back to its command buffer.
const SLOTS: usize = 0x120;

/// Our list behind one of the game's contexts, by its command buffer.
#[inline]
pub fn of(commands: usize) -> &'static mut List {
    let p = (commands + OURS) as *mut *mut List;
    // SAFETY: the engine clears the memory of a context before it uses one; a context is used by one thread at a time.
    unsafe {
        if (*p).is_null() {
            first(p);
        }
        &mut **p
    }
}
/// (By itself: a list is made on the stack before it goes where it stays, and is 15 KB long. Until 2026-12-31 that stood in each of the many small functions the engine calls for every draw, and each call of each of
/// them had the system's `__chkstk` look at four pages of stack for a case that comes once.)
#[cold]
#[inline(never)]
unsafe fn first(p: *mut *mut List) {
    // SAFETY: as in `of`.
    unsafe { *p = Box::into_raw(Box::new(List::new(&FRAMES))) };
}
pub fn stage_of(stage: u32) -> Stage {
    Stage::of(stage).unwrap_or_else(|| crate::end(Err(&format!("it uses a program of kind {stage}"))))
}
/// Changes a stage's slots: `with` says whether anything is another than before. (What is put there again as it was is nothing new: the next draw needs nothing found
/// anew for that stage.)
#[inline]
fn slots(table: usize, stage: u32, with: impl FnOnce(&mut Slots) -> bool) {
    let (c, s) = (of(table - SLOTS), stage_of(stage));
    if with(c.stage_as_it_is(s)) {
        c.new_for(s);
    }
}
#[inline]
fn set<T: PartialEq>(is: &mut T, to: T) -> bool {
    let new = *is != to;
    *is = to;
    new
}
/// A stage's program. The engine looks itself where the library keeps which one it is.
pub fn use_program(table: usize, stage: u32, p: usize) {
    const KEPT: usize = 0xc0a0;
    // SAFETY: the library's own part of the context, which only we fill.
    unsafe { *((table + KEPT + stage as usize * 8) as *mut usize) = p };
    slots(table, stage, |s| set(&mut s.program, p));
}
/// The program that fetches a vertex program's corners.
pub fn fetch_program(table: usize, p: usize) {
    slots(table, 2, |s| set(&mut s.fetch, p));
}
/// Puts `n` descriptions into slots from `first` on; what is beyond the last slot is said. Whether any is another than before.
pub fn put<T: Copy + PartialEq, const N: usize>(into: &mut [T; N], first: u32, n: u32, from: *const T) -> bool {
    let mut new = false;
    for i in 0..n as usize {
        match into.get_mut(first as usize + i) {
            // SAFETY: the game's list of as many descriptions.
            Some(s) => new |= set(s, unsafe { from.add(i).read_unaligned() }),
            None => {
                crate::say!("a slot that isn't there: {}", first as usize + i);
                break;
            }
        }
    }
    new
}
/// Buffers share their slots with textures, which are twice as long.
pub fn put_buffers<const N: usize>(into: &mut [[u32; 8]; N], first: u32, n: u32, from: *const [u32; 4]) -> bool {
    let mut new = false;
    for i in 0..n as usize {
        match into.get_mut(first as usize + i) {
            Some(s) => {
                // SAFETY: as above.
                let [a, b, c, d] = unsafe { from.add(i).read_unaligned() };
                new |= set(s, [a, b, c, d, 0, 0, 0, 0]);
            }
            None => {
                crate::say!("a slot that isn't there: {}", first as usize + i);
                break;
            }
        }
    }
    new
}
/// Changes some bits of a word.
#[inline]
fn bits(w: *mut u32, which: u32, to: u32) {
    // SAFETY: one of the game's words of state.
    unsafe { *w = *w & !which | to & which }
}

// Words of state, as the library makes them.
for_game! {
    fn zero(w: *mut u32) {
        bits(w, !0, 0)
    }
    fn raster_new(w: *mut u32) {
        bits(w, !0, 0x240)
    }
    fn view_new(w: *mut u32) {
        bits(w, !0, 0x43F)
    }
    fn bit0(w: *mut u32, on: u32) { bits(w, 1, on & 1) }
    fn bit1(w: *mut u32, on: u32) { bits(w, 1 << 1, (on & 1) << 1) }
    fn bit2(w: *mut u32, on: u32) { bits(w, 1 << 2, (on & 1) << 2) }
    fn bit3(w: *mut u32, on: u32) { bits(w, 1 << 3, (on & 1) << 3) }
    fn bit5(w: *mut u32, on: u32) { bits(w, 1 << 5, (on & 1) << 5) }
    fn bit6(w: *mut u32, on: u32) { bits(w, 1 << 6, (on & 1) << 6) }
    fn bit17(w: *mut u32, on: u32) { bits(w, 1 << 17, (on & 1) << 17) }
    fn bit19(w: *mut u32, on: u32) { bits(w, 1 << 19, (on & 1) << 19) }
    fn bit24(w: *mut u32, on: u32) { bits(w, 1 << 24, (on & 1) << 24) }
    fn bit29(w: *mut u32, on: u32) { bits(w, 1 << 29, (on & 1) << 29) }
    fn bit30(w: *mut u32, on: u32) { bits(w, 1 << 30, (on & 1) << 30) }
    fn depth_writes_and_test(w: *mut u32, writes: u32, how: u32) { bits(w, 0x74, how << 4 & 0x70 | (writes & 1) << 2) }
    fn stencil_test(w: *mut u32, how: u32) { bits(w, 7 << 8, how << 8) }
    fn stencil_ops(w: *mut u32, fails: u32, passes: u32, hidden: u32) { bits(w, 0xFFF, fails & 15 | (passes & 15) << 4 | (hidden & 15) << 8) }
    fn cull(w: *mut u32, which: u32) { bits(w, 3, which) }
    fn bias_on(w: *mut u32, front: u32, back: u32) { bits(w, 3 << 11, (front & 1) << 11 | (back & 1) << 12) }
    fn blend_color_part(w: *mut u32, source: u32, how: u32, target: u32) { bits(w, 0x1FFF, source & 31 | (how & 7) << 5 | (target & 31) << 8) }
    fn blend_alpha_part(w: *mut u32, source: u32, how: u32, target: u32) { bits(w, 0x1FFF << 16, (source & 31) << 16 | (how & 7) << 21 | (target & 31) << 24) }
    fn clip_depth(w: *mut u32, near: u32, far: u32) { bits(w, 3 << 26, (near & 1) << 26 | (far & 1) << 27) }
    fn clip_planes(w: *mut u32, which: u32) { bits(w, 0x3F, which) }
    fn clip_mode(w: *mut u32, m: u32) { bits(w, 3 << 14, (m & 3) << 14) }
}

// Descriptions.
for_game! {
    fn format(data: u32, number: u32, x: u32, y: u32, z: u32, w: u32) -> Format {
        Format::new(data, number, [x, y, z, w])
    }
    fn format_bits(f: *const Format) -> u32 {
        unsafe { (*f).bits() }
    }
    fn format_bytes(f: *const Format) -> u32 {
        unsafe { (*f).bits() >> 3 }
    }
    fn format_is_block(f: *const Format) -> bool {
        unsafe { (*f).is_block() }
    }
    fn format_channel(f: *const Format, i: u32) -> u32 {
        unsafe { (*f).channel(i) }
    }
    fn format_plain(data: u64, number: u32) -> Format {
        Format::plain(data as u32, number)
    }
    fn format_of_depth(kind: u32) -> Format {
        Format::of_depth(kind)
    }
    fn buffer_of_pieces(b: *mut Buffer, at: u64, size: u32, count: u32) {
        unsafe { b.write_unaligned(Buffer::pieces(at, size, count)) }
    }
    fn buffer_of_elements(b: *mut Buffer, at: u64, f: Format, stride: u32, count: u32) {
        unsafe { b.write_unaligned(Buffer::elements(at, f, stride, count)) }
    }
    fn buffer_of_constants(b: *mut Buffer, at: u64, size: u32) {
        unsafe { b.write_unaligned(Buffer::constants(at, size)) }
    }
    fn buffer_of_bytes(b: *mut Buffer, at: u64, size: u32) {
        unsafe { b.write_unaligned(Buffer::bytes(at, size)) }
    }
    fn buffer_memory(b: *mut Buffer, m: u32) {
        unsafe { (*b).set_memory(m) }
    }
    fn buffer_format(b: *mut Buffer, f: Format) {
        unsafe { (*b).set_format(f) }
    }
    fn buffer_format_of(b: *const Buffer) -> Format {
        unsafe { (*b).format() }
    }
    fn texture_wish(w: *mut TextureWish) {
        unsafe { w.write_unaligned(TextureWish::default()) }
    }
    fn texture_new(t: *mut Texture, w: *const TextureWish) -> i32 {
        let w = unsafe { w.read_unaligned() };
        match Texture::new(&w) {
            Some(n) => {
                unsafe { t.write_unaligned(n) };
                0
            }
            None => {
                crate::say!("a texture that can't be: {w:?}");
                0x8EEE_00FFu32 as i32
            }
        }
    }
    /// The size below, the alignment above.
    fn texture_size(t: *const Texture) -> u64 {
        layout::size(unsafe { &*t }).map_or(0, |(n, a)| (a as u64) << 32 | if n >> 32 == 0 { n } else { 0 })
    }
    fn texture_format(t: *const Texture) -> Format {
        unsafe { (*t).format() }
    }
    /// (The game looks at all eight bytes of what this and the two below give back.)
    fn texture_address(t: *const Texture) -> u64 {
        unsafe { (*t).address() as u64 }
    }
    /// From here on it is a texture of the card's: its last word is our number for it.
    fn texture_put(t: *mut Texture, a: u32) {
        let t = unsafe { &mut *t };
        t.set_address(a);
        number(t);
    }
    fn texture_levels(t: *mut Texture, first: u32, last: u32) {
        unsafe { (*t).set_levels(first, last) }
    }
    fn texture_memory(t: *mut Texture, m: u32) {
        unsafe { (*t).set_memory(m) }
    }
    fn texture_place(at: *mut u64, size: *mut u64, t: *const Texture, level: u32, slice: u32) -> i32 {
        let Some((a, n)) = layout::place(unsafe { &*t }, level, slice) else { return 0x80D3_0000u32 as i32 };
        unsafe {
            if !at.is_null() {
                at.write(a);
            }
            if !size.is_null() {
                size.write(n);
            }
        }
        PUZZLE.with(|p| {
            if let Some(p) = p.borrow_mut().as_mut() {
                // SAFETY: as above.
                let t = unsafe { &*t };
                p.asks(t, level, slice, t.place() + a as usize, n as usize);
            }
        });
        0
    }
    /// What a level of a texture takes. The wish: mode, -, width, height, depth, samples, the first level's pitch, level, slice, flags
    /// (volume 0x20, powers of two 0x1000), bits of a texel, whether they lie in blocks.
    fn level_size(out: *mut [u32; 14], wish: *const [u32; 12]) -> i32 {
        let w = unsafe { wish.read_unaligned() };
        let data = match (w[11] & 0xFF != 0, w[10]) {
            (true, 4) => 35,
            (true, 8) => 37,
            (false, 8) => 1,
            (false, 16) => 2,
            (false, 32) => 4,
            (false, 64) => 11,
            (false, 96) => 13,
            (false, 128) => 14,
            _ => 0,
        };
        let asked = layout::Wish { mode: w[0], width: w[2], height: w[3], depth: w[4], samples: w[5], base_pitch: w[6], mip: w[7], format: Format(data), volume: w[9] & 0x20 != 0, whole: w[9] & 0x1000 != 0 };
        let Some(l) = layout::surface(&asked) else {
            crate::say!("a surface that can't be: {w:x?}");
            return 0x80D3_0000u32 as i32;
        };
        unsafe { out.write_unaligned([l.pitch, l.height, l.depth, 0, l.slice as u32, (l.slice >> 32) as u32, array(l.mode), l.align, 8, 8, 1, w[10], 0, l.mode]) };
        0
    }
    fn array_of_mode(out: *mut u32, mode: u32) -> i32 {
        unsafe { out.write(array(mode)) };
        0
    }
    /// The flags for a kind of surface, for `level_size`.
    fn level_flags(_larger: u32, flags: *mut u32, kind: u32, whole: u32) -> i32 {
        let whole = (whole == 1) as u32 * 0x1000;
        let f = match kind {
            1 | 2 => 0,
            4 => 2,
            5 => 4,
            6 => 0x40,
            7 | 10 => whole,
            8 | 11 => 0x20 | whole,
            9 | 12 => 0x10 | whole,
            _ => return 0x80D3_0000u32 as i32,
        };
        unsafe { flags.write_unaligned(f) };
        0
    }

    fn color_address(c: *const Color) -> u32 {
        unsafe { (*c).address() }
    }
    fn color_put(c: *mut Color, a: u32) {
        unsafe { (*c).0[0] = a }
    }
    fn color_format(c: *const Color) -> Format {
        unsafe { (*c).format() }
    }
    /// (The console's compressed forms of a target: ours have none.)
    fn no_color_mask(_c: *const Color) -> u64 {
        0
    }
    fn no_color_mask_put(_c: *mut Color, _a: u32) {}
    fn no_depth_tiles(_d: *const Depth) -> u64 {
        0
    }
    fn depth_address(d: *const Depth) -> u32 {
        unsafe { (*d).address() }
    }
    fn stencil_address(d: *const Depth) -> u64 {
        unsafe { (*d).stencil_address() as u64 }
    }
    fn stencil_size(d: *const Depth) -> u32 {
        let d = unsafe { &*d };
        if d.has_stencil() { (d.0[7] + 1) * 64 } else { 0 }
    }
    /// Whether this is the larger PS4.
    fn no_larger_model() -> u32 {
        0
    }
    /// Steps of the card's time in a second.
    fn card_time_steps() -> u64 {
        TIME_STEPS
    }
}
/// How the library counts the ways a surface lies in memory.
fn array(mode: u32) -> u32 {
    match mode {
        31 => 0,
        layout::ROWS => 1,
        5 | 9 | 13 => 2,
        _ => 4,
    }
}
pub const TIME_STEPS: u64 = 800_000_000;

/// Gives a texture's words its number.
pub fn number(t: &mut Texture) {
    if let Some(k) = draw::card() {
        t.0[7] = k.images.number(&t.0);
    }
}

// What the engine itself writes for the card into the card's memory.
for_game! {
    /// Lamps: `n` of them are added, how they shine and where. What comes back is the first one's number.
    fn lamps_add(o: usize, n: i32, shine: *const u8, place: *const u8) -> i32 {
        // SAFETY: the engine's object: how many there are, how many there can be, two lists.
        let (used, most, lists) = unsafe { (&*((o + 0x15c) as *const AtomicI32), *((o + 0x160) as *const i32), *((o + 0x338) as *const [usize; 2])) };
        let first = used.fetch_add(n, SeqCst);
        let n = (most - first).clamp(0, n.max(0)) as usize;
        for (to, from, size) in [(lists[0], shine, LAMP[0]), (lists[1], place, LAMP[1])] {
            let to = to + first.max(0) as usize * size;
            if n > 0 {
                unsafe { std::ptr::copy_nonoverlapping(from, to as *mut u8, n * size) };
                wrote(to, n * size);
            }
        }
        crate::between::lamps_added(first, n);
        first
    }
    /// All of a frame's lamps are there. The engine puts one behind them that shines nowhere: programs take it where they have no other.
    fn lamps_end(o: usize) {
        // SAFETY: as above, and whether the lists are open.
        let (open, used, most, lists) = unsafe { (*((o + 0x1d0) as *const bool), *((o + 0x15c) as *const i32), *((o + 0x160) as *const i32), *((o + 0x338) as *const [usize; 2])) };
        own::lamps_end()(o);
        if open {
            let last = used.min(most - 1).max(0) as usize;
            (0..2).for_each(|i| wrote(lists[i] + last * LAMP[i], LAMP[i]));
            crate::tiles::told_of(last);
            // (Pictures between frames need other planes for them, and take those on cars along.)
            crate::between::lamps(last, most.max(0) as usize, lists);
        }
    }
    /// The nets of light probes in use, put together in one piece of memory: all of it if there are others now, else how they shine.
    /// (A job of the engine's. What it goes by is set up before it starts.)
    fn probes_fill() {
        // (`switch share off`: by the engine's own, on this thread alone.)
        let ours = crate::jobs::SHARES.load(std::sync::atomic::Ordering::Relaxed);
        if !ours {
            own::probes_fill()();
        }
        fill_probes(ours);
    }
    /// The table of what the kinds of particles look like (52 bytes each, in the materials' order: how their picture is cut out and fades to the rim, over what depth, whether they are pieces
    /// of a ribbon, where the picture lies) is whole. The engine takes a new place for it whenever materials come or go (0x47ce70, in the main loop); one job writes the numbers (0x47d0e0), this
    /// one, behind it, where the pictures lie. A draw may have named the table before that: what the card got then was half of it, and stayed. (Until 2026-12-24: smoke in shards with
    /// straight edges, cut out as another kind is. Seen for what it is after another port of the author's, which never sent the table at all.)
    ///
    /// It also puts the pictures of those kinds together that aren't drawn into theirs: squares of 512, 256 or 128 pixels out of the packages' textures, each a layer of one of three
    /// large textures, whose bytes the console's card copied, tile by tile. Here no pixels stay in the game's memory once the card has them: the squares go from picture to picture.
    /// (Until 2026-12-24 the bytes were copied: into memory nobody made a picture from any more, or out of memory whose pixels had left.)
    fn looks_of_particles(o: usize, c: usize) {
        let (at, l) = Puzzle::of(|| crate::looks::run(o, || own::looks_of_particles()(o, c)));
        if let Some(k) = draw::card() {
            let mut places: Vec<usize> = l.iter().map(|x| Texture(x.to).place()).collect();
            places.sort_unstable();
            places.dedup();
            k.images.put_together(&places);
        }
        if at != 0 {
            of(at).layers(&l);
        }
        // SAFETY: the engine's object of particles.
        let (table, kinds) = unsafe { (*((o + 0x190) as *const usize), *((o + 0x188) as *const i32)) };
        if table != 0 {
            wrote(table, kinds.max(0) as usize * 0x34);
        }
    }
    /// Three large textures of 32 layers each that the lights' step reads: pictures of neon signs (256 pixels), a mask for each, and a strip of 512 for how they fade. The engine fills them from
    /// packages' textures, a whole one a layer, as they come and go; a layer with none of its own is copied from a piece of memory.
    fn layers_fill(o: usize, c: usize) {
        let (at, l) = Puzzle::of(|| own::layers_fill()(o, c));
        if at != 0 {
            of(at).layers(&l);
        }
    }
}
/// Textures the engine is about to put together out of others: it asks where a level of the one lies, then where that level of the other, and copies between the two.
#[derive(Default)]
struct Puzzle {
    /// The last two places asked for: of which texture, level and slice, where that is and how long.
    asked: [([u32; 8], u32, u32, usize, usize); 2],
    /// Nothing was copied since.
    fresh: bool,
    l: Vec<gnm::record::Piecework>,
    /// The command buffer it copies with.
    at: usize,
}
thread_local! {
    static PUZZLE: std::cell::RefCell<Option<Puzzle>> = const { std::cell::RefCell::new(None) };
}
impl Puzzle {
    /// What `f` puts together, and the command buffer it does that with (0: nothing).
    fn of(f: impl FnOnce()) -> (usize, Vec<gnm::record::Piecework>) {
        PUZZLE.with(|p| *p.borrow_mut() = Some(Puzzle::default()));
        f();
        let p = PUZZLE.with(|p| p.borrow_mut().take()).unwrap_or_default();
        (if p.l.is_empty() { 0 } else { p.at }, p.l)
    }
    fn asks(&mut self, t: &Texture, level: u32, slice: u32, place: usize, bytes: usize) {
        self.asked = [self.asked[1], (t.0, level, slice, place, bytes)];
        self.fresh = true;
    }
    /// The first of the copies between those two says which square of the texture it is (its bytes lie in tiles of 8x8 blocks, 1 KB each, one after the other); the others are more of it.
    /// False: it isn't a copy between them.
    fn copies(&mut self, commands: usize, onto: usize, from: usize) -> bool {
        let [(source, level, _, place, bytes), (to, _, layer, there, room)] = self.asked;
        if !(place..place + bytes).contains(&from) || !(there..there + room).contains(&onto) {
            return false;
        }
        self.at = commands;
        if !std::mem::take(&mut self.fresh) {
            return true;
        }
        if level == 0 {
            let (tile, across) = ((from - place) as u32 / 1024, (Texture(source).width() / 32).max(1));
            let side = Texture(to).width();
            self.l.push(gnm::record::Piecework { from: source, to, at: [tile % across * 32, tile / across * 32], side, layer, levels: 1 });
        } else if let Some(x) = self.l.last_mut().filter(|x| x.from == source && x.to == to && x.layer == layer) {
            x.levels = level + 1;
        }
        true
    }
}
/// Fills the table of all nets of light probes (`probes_fill`), if `ours`, and tells what of it is new. The same copies as the engine's own, on all threads that have nothing to do: where parts of
/// the city come or go the whole table is made anew, up to 10 MB, on one thread 4 ms, and the next frame waited for it. (After another port of the author's, `graphics/placement.rs`, `fill_standing`.)
fn fill_probes(ours: bool) {
    /// So many bytes are a piece.
    const PIECE: usize = 256 << 10;
    /// A probe's place, how it shines, a number of three for each of its parts.
    const PLACES: usize = 0x40;
    const LIGHT: usize = 0x38;
    const PARTS: usize = 0xc;
    // SAFETY: the engine's object of the nets: the table in use, whether all of it is new, the nets and how many. They stay as they are until this job is done, and each has its own part of the table.
    unsafe {
        let o = host::at(0x8066730);
        let word = |a: usize| *(a as *const usize);
        let count = |a: usize| (*(a as *const i32)).max(0) as usize;
        let (t, all) = (word(o + 0x408), *((o + 0x410) as *const bool));
        if t == 0 {
            return;
        }
        // From where (0: zeroes), to where, how much.
        // And what of the table is told of once it is there: `wrote` takes the bytes as they are at that moment. (Told of in front of the copying, nets whose light comes in after them, as many do,
        // kept their zeroes on the card: a street stood without any light but its lamps'. 2026-12-26, a test run, brought about on purpose in `lt1`.)
        let mut new: Vec<(usize, usize)> = Vec::new();
        let mut l: Vec<(usize, usize, usize)> = Vec::new();
        let mut put = |from: usize, to: usize, n: usize| l.extend((0..n.div_ceil(PIECE)).map(|k| (if from == 0 { 0 } else { from + k * PIECE }, to + k * PIECE, PIECE.min(n - k * PIECE))));
        for net in (0..count(o + 0x470)).map(|i| word(o + 0x418 + 8 * i)) {
            let d = word(net + 0x28);
            let (probes, parts, light, to) = (count(d + 0x98), count(d + 0xa8), word(net + 0x198), word(t + 0x30) + count(net + 0x1a4) * LIGHT);
            if !all {
                new.push((to, probes * LIGHT));
            } else {
                put(word(net + 0x170), word(t + 0x20) + count(net + 0x1ac) * PLACES, count(net + 0x178) * PLACES);
                let at = count(net + 0x1a8) * PARTS;
                put(word(d + 0x90), word(t + 0x40) + at, parts * PARTS);
                put(word(d + 0xa0), word(t + 0x50) + at, parts * PARTS);
            }
            if light != 0 {
                let known = probes.min(count(light + 0x20));
                put(word(light + 0x18), to, known * LIGHT);
                put(0, to + known * LIGHT, (probes - known) * LIGHT);
            } else if all {
                put(0, to, probes * LIGHT);
            }
        }
        if ours {
            let groups = in_pieces(&l, PIECE);
            crate::jobs::share(groups.len(), |g| {
                for &(from, to, n) in &l[groups[g].clone()] {
                    match from {
                        0 => std::ptr::write_bytes(to as *mut u8, 0, n),
                        _ => std::ptr::copy_nonoverlapping(from as *const u8, to as *mut u8, n),
                    }
                }
            });
        }
        if all {
            // (The nets' own rows stand in front, written by whoever asked for the job.)
            new.push((word(t), (word(t + 0x50) + count(t + 0x58) * PARTS).saturating_sub(word(t))));
        }
        new.into_iter().for_each(|(at, n)| wrote(at, n));
    }
}
/// Neighbours in a list of parts put together until they are worth a thread's while.
fn in_pieces(l: &[(usize, usize, usize)], size: usize) -> Vec<std::ops::Range<usize>> {
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    let mut has = size;
    for (i, x) in l.iter().enumerate() {
        match out.last_mut() {
            Some(r) if has + x.2 <= size => (r.end, has) = (i + 1, has + x.2),
            _ => {
                out.push(i..i + 1);
                has = x.2;
            }
        }
    }
    out
}
#[cfg(test)]
mod pieces_tests {
    #[test]
    fn neighbours_make_a_piece() {
        let l: Vec<(usize, usize, usize)> = [100, 60, 40, 100, 10, 0, 91, 5].map(|n| (1, 1, n)).to_vec();
        assert_eq!(super::in_pieces(&l, 100), [0..1, 1..3, 3..4, 4..6, 6..8]);
        assert!(super::in_pieces(&[], 100).is_empty());
    }
}

/// Bytes of a lamp in each of the two lists.
const LAMP: [usize; 2] = [0xb0, 0x50];
/// The game wrote there, for the card: told of behind the writing, for the bytes are taken as they are now.
fn wrote(at: usize, size: usize) {
    if let Some(k) = draw::card() {
        k.wrote(at, at + size);
    }
}

// What a context is told. `c`: its command buffer.
for_game! {
    fn depth_control(c: usize, w: u32) { of(c).tell(|s| &mut s.depth_control, w & 0xC070_07FF) }
    fn raster(c: usize, w: u32) { of(c).tell(|s| &mut s.raster, w & 0x39_3FFF) }
    fn target_mask(c: usize, w: u32) { of(c).tell(|s| &mut s.mask, w) }
    fn stencil_refs(c: usize, w: u32) { of(c).tell(|s| &mut s.stencil_refs, [w; 2]) }
    fn stencil_control(c: usize, w: u32) { of(c).tell(|s| &mut s.stencil_ops, w & 0xFF_FFFF) }
    fn clip(c: usize, w: u32) { of(c).tell(|s| &mut s.clip, w & 0xF7F_E03F) }
    fn render_control(c: usize, w: u32) { of(c).tell(|s| &mut s.render_control, w & 0x1FFF) }
    fn blend(c: usize, target: u32, w: u32) { of(c).tell(|s| &mut s.blend[target as usize & 7], w & 0xFFFF_1FFF) }
    fn blend_color(r: f32, g: f32, b: f32, a: f32, c: usize) { of(c).tell(|s| &mut s.blend_color, [r, g, b, a]) }
    fn color_control(c: usize, mode: u32, how: u32) { of(c).tell(|s| &mut s.color_control, (mode & 7) << 4 | (how & 0xFF) << 16) }
    fn primitive(c: usize, kind: u32) { of(c).tell(|s| &mut s.primitive, kind & 0x3F) }
    fn instances(c: usize, n: u32) { of(c).numbers().instances = n }
    fn instance_steps(c: usize, a: u32, b: u32) { of(c).numbers().steps = [a, b] }
    fn index_size(c: usize, wide: u32, _policy: u32) { of(c).numbers().wide_indices = wide & 1 != 0 }
    fn index_base(c: usize, at: usize) { of(c).numbers().indices = at & !1 }
    fn index_count(c: usize, n: u32) { of(c).numbers().index_count = n }
    fn depth_bounds(least: f32, most: f32, c: usize) { of(c).tell(|s| &mut s.depth_bounds, [least, most]) }
    fn depth_clear(to: f32, c: usize) { of(c).tell(|s| &mut s.depth_clear, to) }
    fn stencil_clear(c: usize, to: u32) { of(c).tell(|s| &mut s.stencil_clear, to & 0xFF) }
    fn bias_front(slope: f32, constant: f32, c: usize) { of(c).tell(|s| &mut s.bias[0], [slope, constant]) }
    fn bias_back(slope: f32, constant: f32, c: usize) { of(c).tell(|s| &mut s.bias[1], [slope, constant]) }
    fn plane(x: f32, y: f32, z: f32, w: f32, c: usize, i: u32) {
        if (i as usize) < of(c).now().planes.len() {
            of(c).tell(|s| &mut s.planes[i as usize], [x, y, z, w]);
        }
    }
    fn view(scale: f32, offset: f32, c: usize, left: i32, top: i32, right: i32, bottom: i32) {
        of(c).tell(|s| &mut s.view, [left, top, right, bottom]);
        of(c).tell(|s| &mut s.view_depth, [scale, offset]);
    }
    fn scissor(c: usize, left: i32, top: i32, right: i32, bottom: i32, _moves: i32) { of(c).tell(|s| &mut s.scissor, [left, top, right, bottom]) }
    fn scissor2(c: usize, left: i32, top: i32, right: i32, bottom: i32, _moves: i32) { of(c).tell(|s| &mut s.scissor2, [left, top, right, bottom]) }
    fn color(c: usize, slot: u32, t: *const Color) { of(c).tell(|s| &mut s.colors[slot as usize & 7], (!t.is_null()).then(|| unsafe { t.read_unaligned() })) }
    fn depth(c: usize, t: *const Depth) {
        of(c).tell(|s| &mut s.depth, (!t.is_null()).then(|| unsafe { t.read_unaligned() }).filter(|d| d.address() | d.stencil_address() != 0))
    }
    /// What the console's card needs to be told and ours doesn't: caches, how it splits its work, tiles of its own compression.
    fn nothing() {}

    fn vertex_program(t: usize, p: usize, _kind: u32, fetch: usize, _places: usize) {
        use_program(t, 2, p);
        fetch_program(t, fetch);
    }
    fn pixel_program(t: usize, p: usize, _places: usize) { use_program(t, 1, p) }
    fn compute_program(t: usize, p: usize, _places: usize) { use_program(t, 0, p) }
    fn put_constants(t: usize, stage: u32, first: u32, n: u32, d: *const Buffer) {
        let (c, s) = (of(t - SLOTS), stage_of(stage));
        if put(&mut c.stage_as_it_is(s).constants, first, n, d) {
            c.new_constants_for(s);
        }
    }
    fn put_vertices(t: usize, stage: u32, first: u32, n: u32, d: *const Buffer) { slots(t, stage, |s| put(&mut s.vertices, first, n, d)) }
    fn put_buffers_to_read(t: usize, stage: u32, first: u32, n: u32, d: *const [u32; 4]) { slots(t, stage, |s| put_buffers(&mut s.read, first, n, d)) }
    fn put_buffers_to_write(t: usize, stage: u32, first: u32, n: u32, d: *const [u32; 4]) { slots(t, stage, |s| put_buffers(&mut s.written, first, n, d)) }
    fn put_textures_to_read(t: usize, stage: u32, first: u32, n: u32, d: *const [u32; 8]) { slots(t, stage, |s| put(&mut s.read, first, n, d)) }
    fn put_textures_to_write(t: usize, stage: u32, first: u32, n: u32, d: *const [u32; 8]) { slots(t, stage, |s| put(&mut s.written, first, n, d)) }
    fn put_samplers(t: usize, stage: u32, first: u32, n: u32, d: *const [u32; 4]) { slots(t, stage, |s| put(&mut s.samplers, first, n, d)) }
    fn put_counters(t: usize, stage: u32, first: u32, size: u32) { slots(t, stage, |s| set(&mut s.counters, first << 16 | size)) }

    fn draw(c: usize, count: u32, _kind: u32) { of(c).draw(Shape::Count(count)) }
    fn draw_indexed(c: usize, count: u32, at: usize, _kind: u32) { of(c).draw(Shape::Indices { count, at }) }
    fn draw_indirect(c: usize, offset: u32) { of(c).draw_indirect(offset, false) }
    fn draw_indexed_indirect(c: usize, offset: u32) { of(c).draw_indirect(offset, true) }
    fn arguments(c: usize, compute: u32, at: usize) { of(c).numbers().arguments[compute as usize & 1] = at & !7 }
    fn run(c: usize, x: u32, y: u32, z: u32) { crate::tiles::run(of(c), [x, y, z]) }

    fn frame_memory(c: usize, size: u32, align: u32) -> *mut u8 { of(c).memory(size as usize, 1 << (align & 31)) }

    fn mark(c: usize, _event: u32, _caches: u32, at: usize, what: u32, value: u64) { of(c).mark(at, what, value) }
    fn mark_after_programs(c: usize, _event: u32, at: usize, value: u32) { of(c).mark(at, 1, value as u64) }
    fn wait(c: usize, at: usize, mask: u32, how: u32, value: u32) { of(c).wait(at & !3, mask, how & 7, value) }
    fn seen(c: usize, end: u32, at: usize) { of(c).ops.push(gnm::record::Op::Seen { at, end: end != 0 }) }
    /// What was drawn into these targets within these 256-byte blocks must be finished (size all ones: all memory).
    fn caches(c: usize, base: u32, size: u32, targets: u32, _caches: u32, _more: u32, _stall: i32) {
        let size = if size == u32::MAX { usize::MAX } else { (size as usize) << 8 };
        of(c).ops.push(gnm::record::Op::Flush { at: (base as usize) << 8, size, targets })
    }
    fn caches_and_wait(c: usize, _caches: u32, _more: u32, _stall: i32) { of(c).ops.push(gnm::record::Op::Flush { at: 0, size: usize::MAX, targets: u32::MAX }) }

    fn copy(c: usize, to: usize, from: usize, size: u32) {
        let puzzled = PUZZLE.with(|p| p.borrow_mut().as_mut().is_some_and(|p| p.copies(c, to, from)));
        if !puzzled {
            of(c).copy(Place::Memory(to), Place::Memory(from), size)
        }
    }
    fn fill_counters(c: usize, base: u32, first: u32, n: u32, value: u32) { of(c).fill(Place::Counters(base + first * 4), value, n * 4) }
    fn read_counters(c: usize, to: usize, base: u32, first: u32, n: u32) { of(c).copy(Place::Memory(to), Place::Counters(base + first * 4), n * 4) }
}

ours! {
    lamps_add: 0x192550, fn(usize, i32, *const u8, *const u8) -> i32, lamps_add;
    lamps_end (also): 0x1927c0, fn(usize), lamps_end;
    probes_fill (also): 0x5024b0, fn(), probes_fill;
    looks_of_particles (also): 0x47d250, fn(usize, usize), looks_of_particles;
    layers_fill (also): 0x4afb90, fn(usize, usize), layers_fill;

    // Words of state.
    depth_word: 0x7177d0, fn(*mut u32), zero;
    depth_word_writes_and_test: 0x7177e0, fn(*mut u32, u32, u32), depth_writes_and_test;
    depth_word_stencil: 0x717850, fn(*mut u32, u32), bit0;
    depth_word_on: 0x717840, fn(*mut u32, u32), bit1;
    depth_word_bounds: 0x717880, fn(*mut u32, u32), bit3;
    depth_word_stencil_test: 0x717800, fn(*mut u32, u32), stencil_test;
    stencil_word: 0x7179b0, fn(*mut u32), zero;
    stencil_word_ops: 0x7179c0, fn(*mut u32, u32, u32, u32), stencil_ops;
    blend_word: 0x716fc0, fn(*mut u32), zero;
    blend_word_on: 0x716fd0, fn(*mut u32, u32), bit30;
    blend_word_color: 0x716ff0, fn(*mut u32, u32, u32, u32), blend_color_part;
    blend_word_alpha: 0x717010, fn(*mut u32, u32, u32, u32), blend_alpha_part;
    blend_word_alpha_apart: 0x717040, fn(*mut u32, u32), bit29;
    raster_word: 0x7170e0, fn(*mut u32), raster_new;
    raster_word_cull: 0x7170f0, fn(*mut u32, u32), cull;
    raster_word_front: 0x717100, fn(*mut u32, u32), bit2;
    raster_word_bias: 0x717150, fn(*mut u32, u32, u32), bias_on;
    clip_word: 0x7173e0, fn(*mut u32), zero;
    clip_word_planes: 0x7173f0, fn(*mut u32, u32), clip_planes;
    clip_word_mode: 0x717420, fn(*mut u32, u32), clip_mode;
    clip_word_17: 0x717460, fn(*mut u32, u32), bit17;
    clip_word_space: 0x717480, fn(*mut u32, u32), bit19;
    clip_word_24: 0x7174e0, fn(*mut u32, u32), bit24;
    clip_word_depth: 0x717500, fn(*mut u32, u32, u32), clip_depth;
    render_word: 0x717260, fn(*mut u32), zero;
    render_word_clear_depth: 0x717270, fn(*mut u32, u32), bit0;
    render_word_clear_stencil: 0x717280, fn(*mut u32, u32), bit1;
    render_word_stencil_plain: 0x7172b0, fn(*mut u32, u32), bit6;
    render_word_depth_plain: 0x7172c0, fn(*mut u32, u32), bit5;
    view_word: 0x717600, fn(*mut u32), view_new;
    identity_word: 0x7185d0, fn(*mut u32), zero;
    identity_word_on: 0x7185e0, fn(*mut u32, u32), bit0;

    // Descriptions.
    format: 0x7011d0, fn(u32, u32, u32, u32, u32, u32) -> Format, format;
    format_plain: 0x7013e0, fn(u64, u32) -> Format, format_plain;
    format_of_depth: 0x701460, fn(u32) -> Format, format_of_depth;
    format_bits: 0x701590, fn(*const Format) -> u32, format_bits;
    format_bytes: 0x701620, fn(*const Format) -> u32, format_bytes;
    format_channel: 0x701900, fn(*const Format, u32) -> u32, format_channel;
    format_is_block: 0x701980, fn(*const Format) -> bool, format_is_block;
    buffer_of_elements: 0x6ffdd0, fn(*mut Buffer, u64, Format, u32, u32), buffer_of_elements;
    buffer_of_pieces: 0x700000, fn(*mut Buffer, u64, u32, u32), buffer_of_pieces;
    buffer_of_constants: 0x7000d0, fn(*mut Buffer, u64, u32), buffer_of_constants;
    buffer_of_bytes: 0x700100, fn(*mut Buffer, u64, u32), buffer_of_bytes;
    buffer_memory: 0x6ffe60, fn(*mut Buffer, u32), buffer_memory;
    buffer_format: 0x6ffea0, fn(*mut Buffer, Format), buffer_format;
    buffer_format_of: 0x700960, fn(*const Buffer) -> Format, buffer_format_of;
    texture_wish: 0x71b3a0, fn(*mut TextureWish), texture_wish;
    texture_new: 0x71b3c0, fn(*mut Texture, *const TextureWish) -> i32, texture_new;
    texture_size: 0x71b940, fn(*const Texture) -> u64, texture_size;
    texture_format: 0x71bad0, fn(*const Texture) -> Format, texture_format;
    texture_address: 0x71d180, fn(*const Texture) -> u64, texture_address;
    texture_put: 0x71c8c0, fn(*mut Texture, u32), texture_put;
    texture_levels: 0x71b8f0, fn(*mut Texture, u32, u32), texture_levels;
    texture_memory: 0x71d450, fn(*mut Texture, u32), texture_memory;
    texture_place: 0x88cb50, fn(*mut u64, *mut u64, *const Texture, u32, u32) -> i32, texture_place;
    level_size: 0x882910, fn(*mut [u32; 14], *const [u32; 12]) -> i32, level_size;
    level_flags: 0x881ef0, fn(u32, *mut u32, u32, u32) -> i32, level_flags;
    array_of_mode: 0x885010, fn(*mut u32, u32) -> i32, array_of_mode;
    color_address: 0x719990, fn(*const Color) -> u32, color_address;
    color_put: 0x719860, fn(*mut Color, u32), color_put;
    color_format: 0x719700, fn(*const Color) -> Format, color_format;
    color_mask: 0x719cd0, fn(*const Color) -> u64, no_color_mask;
    color_mask_put: 0x719bd0, fn(*mut Color, u32), no_color_mask_put;
    depth_address: 0x7031f0, fn(*const Depth) -> u32, depth_address;
    depth_address_to_write: 0x7034b0, fn(*const Depth) -> u32, depth_address;
    depth_stencil: 0x703780, fn(*const Depth) -> u64, stencil_address;
    depth_stencil_to_write: 0x703a80, fn(*const Depth) -> u64, stencil_address;
    depth_stencil_size: 0x703cf0, fn(*const Depth) -> u32, stencil_size;
    depth_tiles: 0x7023d0, fn(*const Depth) -> u64, no_depth_tiles;
    larger_model: 0x71d8f0, fn() -> u32, no_larger_model;
    card_time_steps: 0x71d940, fn() -> u64, card_time_steps;

    // State.
    depth_control: 0x704950, fn(usize, u32), depth_control;
    depth_bounds: 0x704ad0, fn(f32, f32, usize), depth_bounds;
    depth_clear: 0x704b40, fn(f32, usize), depth_clear;
    stencil_clear: 0x704ba0, fn(usize, u32), stencil_clear;
    stencil_refs: 0x704740, fn(usize, u32), stencil_refs;
    stencil_control: 0x7049b0, fn(usize, u32), stencil_control;
    render_control: 0x708a00, fn(usize, u32), render_control;
    raster: 0x708e80, fn(usize, u32), raster;
    clip: 0x708bb0, fn(usize, u32), clip;
    plane: 0x708c10, fn(f32, f32, f32, f32, usize, u32), plane;
    bias_front: 0x7090f0, fn(f32, f32, usize), bias_front;
    bias_back: 0x709160, fn(f32, f32, usize), bias_back;
    blend: 0x704640, fn(usize, u32, u32), blend;
    blend_color: 0x7046b0, fn(f32, f32, f32, f32, usize), blend_color;
    color_control: 0x7048d0, fn(usize, u32, u32), color_control;
    target_mask: 0x704580, fn(usize, u32), target_mask;
    color: 0x3f60, fn(usize, u32, *const Color), color;
    depth: 0x704e80, fn(usize, *const Depth), depth;
    view: 0x107e0, fn(f32, f32, usize, i32, i32, i32, i32), view;
    scissor: 0x7086c0, fn(usize, i32, i32, i32, i32, i32), scissor;
    scissor2: 0x708770, fn(usize, i32, i32, i32, i32, i32), scissor2;
    primitive: 0x7054e0, fn(usize, u32), primitive;
    instances: 0x706e50, fn(usize, u32), instances;
    instance_steps: 0x7069e0, fn(usize, u32, u32), instance_steps;
    index_size: 0x706d20, fn(usize, u32, u32), index_size;
    index_base: 0x706da0, fn(usize, usize), index_base;
    index_count: 0x706e00, fn(usize, u32), index_count;

    // Programs and slots.
    vertex_program: 0x15230, fn(usize, usize, u32, usize, usize), vertex_program;
    pixel_program: 0x15310, fn(usize, usize, usize), pixel_program;
    compute_program: 0x15400, fn(usize, usize, usize), compute_program;
    put_constants: 0x15650, fn(usize, u32, u32, u32, *const Buffer), put_constants;
    put_vertices: 0x15720, fn(usize, u32, u32, u32, *const Buffer), put_vertices;
    put_buffers_to_read: 0x157f0, fn(usize, u32, u32, u32, *const [u32; 4]), put_buffers_to_read;
    put_buffers_to_write: 0x158c0, fn(usize, u32, u32, u32, *const [u32; 4]), put_buffers_to_write;
    put_textures_to_read: 0x15990, fn(usize, u32, u32, u32, *const [u32; 8]), put_textures_to_read;
    put_textures_to_write: 0x15a60, fn(usize, u32, u32, u32, *const [u32; 8]), put_textures_to_write;
    put_samplers: 0x15b30, fn(usize, u32, u32, u32, *const [u32; 4]), put_samplers;
    put_counters: 0x155f0, fn(usize, u32, u32, u32), put_counters;

    // What is to be done.
    draw: 0x7057e0, fn(usize, u32, u32), draw;
    draw_indexed: 0x705a00, fn(usize, u32, usize, u32), draw_indexed;
    draw_indirect: 0x705d20, fn(usize, u32), draw_indirect;
    draw_indexed_indirect: 0x7060e0, fn(usize, u32), draw_indexed_indirect;
    arguments: 0x705910, fn(usize, u32, usize), arguments;
    run: 0x706830, fn(usize, u32, u32, u32), run;
    frame_memory: 0x707ef0, fn(usize, u32, u32) -> *mut u8, frame_memory;
    frame_memory_compute: 0x71e9a0, fn(usize, u32, u32) -> *mut u8, frame_memory;
    mark: 0x709840, fn(usize, u32, u32, usize, u32, u64), mark;
    mark_compute: 0x71f110, fn(usize, u32, u32, usize, u32, u64), mark;
    mark_after_programs: 0x70a2c0, fn(usize, u32, usize, u32), mark_after_programs;
    wait: 0x709aa0, fn(usize, usize, u32, u32, u32), wait;
    wait_compute: 0x71f760, fn(usize, usize, u32, u32, u32), wait;
    seen: 0x709540, fn(usize, u32, usize), seen;
    caches: 0x707c20, fn(usize, u32, u32, u32, u32, u32, i32), caches;
    caches_and_wait: 0x709eb0, fn(usize, u32, u32, i32), caches_and_wait;
    copy: 0x104e0, fn(usize, usize, usize, u32), copy;
    copy_compute: 0x10c40, fn(usize, usize, usize, u32), copy;
    fill_counters: 0x10a50, fn(usize, u32, u32, u32, u32), fill_counters;
    fill_counters_compute: 0x10da0, fn(usize, u32, u32, u32, u32), fill_counters;
    read_counters: 0x10af0, fn(usize, usize, u32, u32, u32), read_counters;
    read_counters_compute: 0x10e40, fn(usize, usize, u32, u32, u32), read_counters;

    // What only the console's card needs.
    context_new: 0x38e0, fn(), nothing;
    context_gone: 0x38f0, fn(), nothing;
    compute_context_new: 0x4210, fn(), nothing;
    compute_context_gone: 0x4220, fn(), nothing;
    slots_before_draw: 0x13750, fn(), nothing;
    slots_before_run: 0x12b40, fn(), nothing;
    caches_compute: 0x71f8d0, fn(), nothing;
    event: 0x707bb0, fn(), nothing;
    until_shown: 0x70a3e0, fn(), nothing;
    frames_done: 0x71d710, fn(), nothing;
    counting: 0x708b30, fn(), nothing;
    bias_kind: 0x709080, fn(), nothing;
    vertex_rounding: 0x708410, fn(), nothing;
    line_width: 0x708ee0, fn(), nothing;
    clip_rectangles: 0x708d60, fn(), nothing;
    samples_off: 0x7091d0, fn(), nothing;
    samples_mode: 0x708a60, fn(), nothing;
    samples_places: 0x7092c0, fn(), nothing;
    samples_number: 0x709240, fn(), nothing;
    samples_places_words: 0x717e70, fn(), nothing;
    samples_depth_word: 0x717a70, fn(*mut u32), zero;
    samples_depth_word_number: 0x717a90, fn(), nothing;
    samples_depth: 0x704a10, fn(), nothing;
    stripes: 0x706bb0, fn(), nothing;
    stripes_mask: 0x708ad0, fn(), nothing;
    stages_geometry: 0x707320, fn(), nothing;
    stages_used: 0x707e40, fn(), nothing;
    strips: 0x70a880, fn(), nothing;
    identities: 0x70a820, fn(), nothing;
    identities_on: 0x70a940, fn(), nothing;
}
