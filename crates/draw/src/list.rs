//! Turns what the game asks for into what a card needs, on the game's own threads, while they ask: programs are found, each stage's
//! record is written into the frame's memory, textures and buffers get their places on the card, state becomes ours. What is handed over
//! in the end (`Made`) stands for itself: making commands of it needs nothing else of the game's.

use crate::images::{Held, Target};
use crate::programs::{Key, Planned, Program};
use crate::space::Piece;
use crate::{Card, formats};
use gnm::record::{New, Op, Shape};
use gnm::{Arena, Context, Stage};
use gpu::{Format, Pipeline, RasterState, Rect, Topology, Viewport};
use shaders::{Kind, slots};
use std::ops::{Deref, DerefMut};

pub const NONE: u32 = u32::MAX;

/// How things stand for draws.
#[derive(Clone)]
pub struct Stand {
    pub colors: [Option<&'static Target>; 8],
    pub depth: Option<&'static Target>,
    pub raster: RasterState,
    pub view: (Viewport, Rect),
    pub topology: Topology,
    pub quads: bool,
    pub blend_color: [f32; 4],
    /// What lies before the near plane or behind the far one is drawn at that depth (the engine wants that for shadow maps and the sky), else cut away. (The
    /// console has the choice for each of the two planes, a PC's card one for both.)
    pub clamp: bool,
    /// Draws only leave this depth and stencil where they fall.
    pub clears: (Option<f32>, Option<u8>),
    key: Key,
}
/// What one stage finds: its uniform buffers, what it looks at and what it writes.
#[derive(Clone, Copy, Default)]
pub struct Set {
    /// The stage's program.
    pub program: Option<&'static Program>,
    pub uniforms: (u32, u32),
    pub images: (u32, u32),
    pub buffers: (u32, u32),
}
#[derive(Clone, Copy)]
pub struct Uniform {
    pub piece: &'static Piece,
    pub at: u64,
    pub size: u64,
}
#[derive(Clone, Copy)]
pub struct ImageUse {
    pub held: &'static Held,
    pub writes: bool,
    /// Which word of the stage's record names it (its first uniform buffer).
    pub word: u32,
}
/// A stretch of memory by the card's addresses.
#[derive(Clone, Copy)]
pub struct BufferUse {
    pub from: u64,
    pub to: u64,
    pub writes: bool,
    /// Several such uses need no order among themselves.
    pub loose: bool,
    /// Bytes from one of its records to the next, as its description says (0: it has none).
    pub stride: u16,
}
#[derive(Clone, Copy)]
pub enum Corners {
    Count(u32),
    Indices { piece: &'static Piece, at: u64, count: u32, wide: bool },
    Indirect { piece: &'static Piece, at: u64, indices: Option<(&'static Piece, u64, bool)> },
}
#[derive(Clone, Copy)]
pub struct Draw {
    pub pipeline: &'static Planned,
    /// Of flat particles drawn with the port's own programs: the pipeline for a pass in which their large squares are worked out by blocks of points (`blocks`), once it is made.
    pub blocks: Option<&'static Planned>,
    pub stand: u32,
    pub vertex: u32,
    pub pixel: u32,
    pub corners: Corners,
    pub instances: u32,
}
#[derive(Clone, Copy)]
pub enum Groups {
    Count([u32; 3]),
    Indirect(&'static Piece, u64),
}
#[derive(Clone, Copy)]
pub struct Run {
    pub program: &'static Program,
    pub pipeline: &'static Pipeline,
    pub set: u32,
    pub groups: Groups,
}

/// What a list hands over.
#[derive(Default)]
pub struct Made {
    /// Whether textures are put together in it (`Op::Layers`), and the pictures each such step names, from and into, as they were when the list was handed over (by where its table lies).
    pub layered: bool,
    /// Whether the motion blur's steps are in it, with a step of the port's own (`Op::Blur`).
    pub blurs: bool,
    pub pieces: Vec<(usize, Vec<[Option<&'static Held>; 2]>)>,
    /// What helpers found for some of its runs (`Op::Later`): each a list of runs alone, one step for each.
    pub later: Vec<Made>,
    pub ops: Vec<Op>,
    pub draws: Vec<Draw>,
    pub runs: Vec<Run>,
    pub stands: Vec<Stand>,
    pub sets: Vec<Set>,
    pub uniforms: Vec<Uniform>,
    pub images: Vec<ImageUse>,
    pub buffers: Vec<BufferUse>,
    /// What each set holds, in words: only while the trail is wanted.
    pub notes: Vec<String>,
    /// Bytes its draws and runs read where the card reads across the bus (indices, vertices, buffers, constants), and bytes carried
    /// along instead (`carry`).
    pub across: [u64; 5],
    /// What was carried along: from where in the game's memory, to where in the frame's records, how many bytes, and whether it is of a kind the card never writes.
    pub carried: Vec<(usize, usize, usize, bool)>,
    /// Stretches of records as they are to stand in the frame's (`Along::write`), and memory for more of them.
    pub records: Vec<Stretch>,
    spare: Vec<Stretch>,
}
/// Records written down in memory of the processor's own: where they are to stand, how many bytes. Whoever makes the commands copies each in one go.
#[derive(Default)]
pub struct Stretch {
    pub to: usize,
    pub used: usize,
    pub bytes: Vec<u8>,
}
impl Made {
    /// This one and those beside it.
    pub fn all(&self) -> impl Iterator<Item = &Made> {
        std::iter::once(self).chain(&self.later)
    }
    pub fn clear(&mut self) {
        self.later.clear();
        self.ops.clear();
        self.draws.clear();
        self.runs.clear();
        self.stands.clear();
        self.sets.clear();
        self.uniforms.clear();
        self.images.clear();
        self.buffers.clear();
        self.notes.clear();
        self.carried.clear();
        self.spare.append(&mut self.records);
        self.across = [0; 5];
        (self.layered, self.blurs) = (false, false);
        self.pieces.clear();
    }
}

/// What goes along with a list's draws and runs in the frame's records (`crate::RECORDS`): the records, constants put at round
/// places, and what is carried (`carry`).
#[derive(Default)]
struct Along {
    /// For what is carried along, and for the records.
    copied_to: gnm::arena::Piece,
    records: gnm::arena::Piece,
    /// The records under way. They are written here first: in the card's memory, where they go, each little write stands alone and holds the thread up until it is on its way (6 % of what the
    /// threads that write draws down did, 2026-12-25).
    now: Stretch,
    /// Where the arena's piece ends that it lies in.
    now_end: usize,
    /// Stretches carried since the list was last handed over, by where they lie and how long: their copies.
    carried: crate::quick::QuickMap<(usize, usize), usize>,
    /// The same for constants, the last ones only, each at one place by where it lies: a thing's constants go to both stages of its draws, right behind each other. (One that was carried
    /// before and isn't found here any more is carried once more, which costs its bytes; a table of all of them cost each draw more.)
    constants: Vec<Carried>,
    age: u32,
    /// The pieces of memory the last constants lay in, and the last buffers: most lie where the one before lay.
    near: [Option<&'static Piece>; 2],
    /// The constants each stage's slots had last, found without a look into that: where they lie, how long, their copy. (Most draws have the same ones as the draw
    /// before at most slots.)
    at_slots: [[(usize, usize, usize); 20]; 3],
    /// Copies to make when the list is handed over: from, to, bytes.
    copies: Vec<(usize, usize, usize, bool)>,
    copied: u64,
    frame: u64,
}
#[derive(Clone, Copy, Default)]
struct Carried {
    from: usize,
    bytes: u32,
    age: u32,
    to: usize,
}
const CONSTANTS_KEPT: usize = 256;
impl Along {
    /// Where to write a record of `size` bytes that is to stand at `at`, in a piece of the arena's that ends at `end`.
    ///
    /// All of a stretch is copied at once, what lies between two of its records too: so it keeps to one of the arena's pieces, which is this list's alone. (Until 2026-12-27 it went on as far as its own
    /// memory reached, and that may once have held a long record: then another list's pieces lay between, and old bytes went over that one's records.)
    fn write_at(&mut self, made: &mut Made, at: usize, end: usize, size: usize) -> *mut u8 {
        let same = std::mem::replace(&mut self.now_end, end) == end;
        let n = &mut self.now;
        if !same || at < n.to + n.used || at + size > n.to + n.bytes.len() {
            let mut next = made.spare.pop().unwrap_or_default();
            (next.to, next.used) = (at, 0);
            if next.bytes.len() < size.max(STRETCH) {
                next.bytes.resize(size.max(STRETCH), 0);
            }
            let full = std::mem::replace(n, next);
            if full.used > 0 {
                made.records.push(full);
            } else if !full.bytes.is_empty() {
                made.spare.push(full);
            }
        }
        let from = at - n.to;
        n.used = from + size;
        // SAFETY: within the stretch, which was made large enough.
        unsafe { n.bytes.as_mut_ptr().add(from) }
    }
    /// What was taken is given up: nothing of it is copied any more, and its memory is for others.
    ///
    /// (Until 2026-12-27 it stayed where a list was begun anew without having been handed over, as one is that has no command: a draw of nothing had bound its programs all the same. With the list's
    /// next use, frames later, its copies went where they had been meant to go: by then that was other lists' memory. The game's numbers stood in one of their records, a program took two of
    /// them for an address, and the card was lost. That fits both times it happened, a test run.)
    fn let_go(&mut self, made: &mut Made) {
        self.copies.clear();
        self.copied = 0;
        let now = std::mem::take(&mut self.now);
        if !now.bytes.is_empty() {
            made.spare.push(now);
        }
        self.start();
    }
    /// Nothing is carried yet.
    fn start(&mut self) {
        self.carried.clear();
        self.age = self.age.wrapping_add(1).max(1);
        self.at_slots = Default::default();
    }
}
/// The colour and depth targets a list found last, by their words (depth ones marked), while the table of images stays as it was
/// (`Images::changes`): so that draws onto the same targets don't all ask the table, which every thread shares.
struct Targets {
    kept: [([u32; 17], Option<&'static Target>); TARGETS_KEPT],
    seen: u64,
    next: usize,
}
const TARGETS_KEPT: usize = 8;
impl Targets {
    /// A colour or depth target by its words: as found last, else from the table of images.
    fn get(&mut self, k: &'static Card, words: &[u32], depth: bool) -> Result<&'static Target, String> {
        let now = k.images.changes.load(std::sync::atomic::Ordering::Acquire);
        if now != self.seen {
            self.kept.iter_mut().for_each(|t| t.0 = [u32::MAX; 17]);
            self.seen = now;
        }
        let mut key = [0u32; 17];
        key[..words.len()].copy_from_slice(words);
        key[16] = depth as u32;
        if let Some(t) = self.kept.iter().find(|t| t.0 == key).and_then(|t| t.1) {
            return Ok(t);
        }
        let t = if depth { k.images.depth(&gnm::Depth(words.try_into().unwrap()), &k.work) } else { k.images.color(&gnm::Color(words.try_into().unwrap()), &k.work) }?;
        // (What changed in the table meanwhile could have made this one: kept only if nothing did.)
        if k.images.changes.load(std::sync::atomic::Ordering::Acquire) == now {
            self.kept[self.next] = (key, Some(t));
            self.next = (self.next + 1) % TARGETS_KEPT;
        }
        Ok(t)
    }
}
/// For development: what lists name that the card reads where the game has it, while this is on: where, how many bytes, what (indices, vertices, buffers, constants; 9: it writes there).
pub static READ: crate::Mutex<Vec<(usize, usize, u8)>> = crate::Mutex::new(Vec::new());
pub static READ_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// A bone for the card: three rows of four numbers.
const BONE: u32 = 48;
/// What is carried along with draws at most, of one stretch.
const CARRIED_MOST: usize = 64 << 10;

/// Memory for a record, until the card has done the frame.
/// First where it will stand for the card, then where it is to be written.
fn record_memory(c: &mut Context, along: &mut Along, made: &mut Made, k: &'static Card, size: usize) -> (usize, *mut u8) {
    if !k.records_on.load(std::sync::atomic::Ordering::Relaxed) {
        let at = c.memory(size, k.uniform_align);
        return (at as usize, at);
    }
    let at = crate::RECORDS.take(&mut along.records, size, k.uniform_align) as usize;
    let end = along.records.end();
    (at, along.write_at(made, at, end, size))
}
/// As much of the frame's records as a list takes at once.
const STRETCH: usize = 16 << 10;
/// Bytes a draw or run only reads, where the card finds them. What lies in memory the card reads across the bus (the game's block for
/// what the processor writes, the frames' memory) would be fetched from there again and again, by every one of its programs at work:
/// where it is little and no program of the card's ever wrote there, a copy goes along in the frame's records instead, made from the
/// game's memory when the list is handed over (so as the game left it for the card, as the console's card would have read it).
/// `constants`: for a uniform buffer (at a round place; else the copy lies as the original does within 256 bytes). None: nothing is
/// carried, the card reads them where they are.
///
/// What the card's programs wrote themselves isn't: the copy would be made of what the game had there (`Space::card_wrote`). `sure`: this is of a kind they never write.
fn carry(k: &'static Card, along: &mut Along, x: &'static Piece, a: usize, n: usize, constants: bool, sure: bool) -> Option<usize> {
    use std::sync::atomic::Ordering::Relaxed;
    if x.twin || n > CARRIED_MOST || x.from == k.records.from || x.from == k.both || !k.carry_on.load(Relaxed) || !k.records_on.load(Relaxed) || !sure && k.space.card_wrote(a, a + n) {
        return None;
    }
    let frame = crate::RECORDS.frame();
    if along.frame != frame {
        if !along.copies.is_empty() && crate::again::ROWS_CHECKED.load(Relaxed) {
            static TOLD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = TOLD.fetch_add(1, Relaxed) + 1;
            if n <= 40 || n.is_multiple_of(500) {
                let c = along.copies[0];
                gpu::say(2, &format!("list {n} with {} copies left over from {} frames ago, the first {} bytes from {:#x} to {:#x}", along.copies.len(), frame - along.frame, c.2, c.0, c.1));
            }
        }
        along.start();
        along.frame = frame;
    }
    let Along { copied_to: records, carried, copies, copied, constants: kept, age, .. } = along;
    if constants {
        if kept.is_empty() {
            kept.resize(CONSTANTS_KEPT, Carried::default());
        }
        let c = &mut kept[(a as u64 >> 4).wrapping_mul(0x9E37_79B9_7F4A_7C15) as usize >> (usize::BITS - CONSTANTS_KEPT.ilog2())];
        if c.age == *age && c.from == a && c.bytes as usize == n {
            return Some(c.to);
        }
        let to = crate::RECORDS.take(records, n, k.uniform_align) as usize;
        copies.push((a, to, n, sure));
        *copied += n as u64;
        *c = Carried { from: a, bytes: n as u32, age: *age, to };
        return Some(to);
    }
    Some(*carried.entry((a, n)).or_insert_with(|| {
        let to = crate::RECORDS.take(records, n + 256, 256) as usize + a % 256;
        copies.push((a, to, n, sure));
        *copied += n as u64;
        to
    }))
}
/// The piece all these bytes lie in, made ready where they aren't yet. `near`: where the last ones lay; pieces the card reads where they are stay for good.
#[inline]
fn piece_of(k: &'static Card, near: &mut Option<&'static Piece>, a: usize, n: usize) -> Option<&'static Piece> {
    if let Some(p) = *near
        && a >= p.from
        && a + n <= p.to
    {
        return Some(p);
    }
    let p = k.space.find_all(a, n, &k.work)?;
    if !p.twin && p.from != k.both {
        *near = Some(p);
    }
    Some(p)
}
/// A uniform buffer that lies there.
#[inline]
fn uniform(k: &'static Card, a: usize, n: u64) -> Option<Uniform> {
    let p = if (k.records.from..k.records.to).contains(&a) { k.records_now() } else { k.space.find(a, &k.work)? };
    Some(Uniform { piece: p, at: (a - p.from) as u64, size: n })
}
/// Memory that will be written soon: the core that read it last gives it up meanwhile.
#[inline(always)]
fn soon(at: usize) {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: a hint: nothing is read or written, whatever lies there.
    unsafe {
        std::arch::x86_64::_mm_prefetch(at as *const i8, std::arch::x86_64::_MM_HINT_ET0);
    }
    #[cfg(not(target_arch = "x86_64"))]
    let _ = at;
}
/// Off (`switch asks_ahead off` in a list of steps): to compare.
pub static ASKS_AHEAD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// Where a list writes on, some draws further. What it hands over is some ten small pieces a draw, in as many places, and all of that memory was last read by the threads that make the commands, by the processor's other
/// half: each new line of it was a wait of its own, more than everything else a draw costs.
#[inline]
fn ask_ahead(m: &Made, along: &Along) {
    #[inline(always)]
    fn behind<T>(v: &Vec<T>, lines: [usize; 2]) {
        let at = v.as_ptr() as usize + std::mem::size_of_val(v.as_slice());
        (lines[0]..lines[1]).for_each(|i| soon(at + i * 64));
    }
    if !ASKS_AHEAD.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    behind(&m.draws, [3, 5]);
    behind(&m.buffers, [4, 7]);
    behind(&m.uniforms, [3, 5]);
    behind(&m.sets, [3, 5]);
    behind(&along.copies, [2, 3]);
    let at = along.now.bytes.as_ptr() as usize + along.now.used;
    (4..8).for_each(|i| soon(at + i * 64));
}
/// The constants a program reads, as uniform buffers behind its record.
fn constants(k: &'static Card, c: &mut Context, along: &mut Along, m: &mut Made, slots: &gnm::record::Slots, shader: &shaders::Shader, s: Stage) {
    // (Memory the card reads across the bus: the game's, but not the card's own, the frame's records nor what both write.)
    let across = |x: &Piece| !x.twin && x.from != k.records.from && x.from != k.both;
    for d in shader.constants.iter().map(|x| (x.slot as usize, &slots.constants[x.slot as usize & 15 | x.slot as usize & 16])) {
        let (slot, d) = d;
        let (a, n) = (d.address(), d.size().min(shaders::CONSTANT_BYTES as u64));
        let x = if a == 0 || n == 0 {
            Uniform { piece: k.zeros, at: 0, size: k.zeros.buffer.size }
        } else {
            let to = match piece_of(k, &mut along.near[0], a, n as usize) {
                // Memory the card doesn't know: what the program needs of it goes along with the frame, as it is now.
                None => {
                    let (at, to) = record_memory(c, along, m, k, n as usize);
                    // SAFETY: the game's constants, as large as they say.
                    unsafe { std::ptr::copy_nonoverlapping(a as *const u8, to, n as usize) };
                    at
                }
                Some(x) => match carry_at(k, along, x, a, n as usize, (s as usize, slot)) {
                    Some(to) => to,
                    None if a % k.uniform_align != 0 => {
                        // (The card wants them at round places. A number the processor wrote into the card's memory isn't read there again: some 900 draws a frame of things that fly about take one,
                        // and that was a tenth of what all draws cost the processor until 2026-12-31.)
                        let (at, to) = record_memory(c, along, m, k, n as usize);
                        let known = if n == 16 { k.number_there(a) } else { None };
                        // SAFETY: as above.
                        match known {
                            Some(number) => unsafe { (to as *mut [u32; 4]).write_unaligned([number, 0, 0, 0]) },
                            None => unsafe { std::ptr::copy_nonoverlapping(a as *const u8, to, n as usize) },
                        }
                        at
                    }
                    None => {
                        if across(x) {
                            m.across[3] += n;
                        }
                        if !x.twin && x.from != k.records.from && READ_ON.load(std::sync::atomic::Ordering::Relaxed) {
                            READ.lock().push((a, n as usize, 3));
                        }
                        a
                    }
                },
            };
            match uniform(k, to, n) {
                Some(x) => x,
                None => continue,
            }
        };
        m.uniforms.push(x);
    }
}

/// The same for constants, `at`: the stage and its slot.
#[inline]
fn carry_at(k: &'static Card, along: &mut Along, x: &'static Piece, a: usize, n: usize, at: (usize, usize)) -> Option<usize> {
    if along.frame == crate::RECORDS.frame()
        && let Some(&(from, bytes, to)) = along.at_slots[at.0].get(at.1)
        && (from, bytes) == (a, n)
        && to != 0
    {
        return Some(to);
    }
    let to = carry(k, along, x, a, n, true, false)?;
    if let Some(s) = along.at_slots[at.0].get_mut(at.1) {
        *s = (a, n, to);
    }
    Some(to)
}

/// One of the game's contexts with what was made of it.
pub struct List {
    c: Context,
    made: Made,
    /// What was handed over by whoever wrote it, until it is asked for (`ifl`, `display.rs`).
    pub done: Option<Made>,
    /// What was found last for each stage, and the state: valid while nothing was told anew.
    bound: [Option<(&'static Program, u32)>; 3],
    /// For each stage the number of the format words its program reads buffers by, as its record has them (`Programs::formats_of`).
    formats: [u32; 3],
    stand: u32,
    pipeline: Option<(Key, &'static Planned)>,
    lost: u32,
    /// The plane that cuts the triangles of the vertex program bound last (`Programs::cut`), if one does.
    cut: Option<[u32; 4]>,
    /// What goes along with it in the frame's records, and a record being made.
    along: Along,
    record: Vec<u32>,
    /// The targets it found last.
    targets: Targets,
    /// How often programs and images had changed when anything was last found (`still`).
    found_at: (u64, u64),
    /// For each stage the program found last by its place, and the fetch program, while programs stay the same
    /// (`Programs::changes`); for each stage the number of the format words found last.
    known: Known,
}
/// What a list found last (each lookup in the card's tables takes a lock all the game's threads share).
struct Known {
    programs: [(usize, Option<&'static Program>); 3],
    fetch: (usize, Option<&'static crate::programs::Fetch>),
    seen: u64,
    formats: [([u32; 16], usize, u32); 3],
}
impl Deref for List {
    type Target = Context;
    fn deref(&self) -> &Context {
        &self.c
    }
}
impl DerefMut for List {
    fn deref_mut(&mut self) -> &mut Context {
        &mut self.c
    }
}

// SAFETY: a list is used by one thread at a time; what it names lives long enough (see `Work::retire`).
unsafe impl Send for Made {}

impl List {
    pub fn new(arena: &'static Arena) -> List {
        List { c: Context::new(arena), made: Made::default(), done: None, bound: [None; 3], formats: [0; 3], stand: NONE, pipeline: None, lost: 0, cut: None, along: Along::default(), record: Vec::new(), found_at: (0, 0), targets: Targets { kept: [([u32::MAX; 17], None); TARGETS_KEPT], seen: u64::MAX, next: 0 }, known: Known { programs: [(0, None); 3], fetch: (0, None), seen: u64::MAX, formats: [([0; 16], usize::MAX, 0); 3] } }
    }
    /// As if new.
    pub fn reset(&mut self) {
        self.c.reset();
        self.done = None;
        self.let_go();
    }
    /// Nothing it found or took goes anywhere; how things stand stays.
    pub fn let_go(&mut self) {
        self.made.clear();
        self.along.let_go(&mut self.made);
        self.forget();
    }
    /// For development: what it has for later though it has no command: copies to make, bytes of records.
    pub fn leaves(&self) -> (usize, usize) {
        (self.along.copies.len(), self.along.now.used)
    }
    fn forget(&mut self) {
        (self.bound, self.stand, self.pipeline) = ([None; 3], NONE, None);
        self.c.told = [New::Anything; 4];
    }
    /// What was written down; the list goes on as things stand. `empty`: memory for what comes next.
    pub fn hand_over(&mut self, mut empty: Made) -> Made {
        // (What goes along is copied by whoever makes the commands: `Card::bring_along`.)
        self.made.carried.append(&mut self.along.copies);
        if self.along.now.used > 0 {
            self.made.records.push(std::mem::take(&mut self.along.now));
        }
        self.along.start();
        empty.clear();
        let mut m = std::mem::replace(&mut self.made, empty);
        m.layered = std::mem::take(&mut self.c.layered);
        m.blurs = std::mem::take(&mut self.c.blurs);
        m.across[4] += std::mem::take(&mut self.along.copied);
        m.ops = std::mem::replace(&mut self.c.ops, std::mem::take(&mut self.made.ops));
        self.forget();
        m
    }
    /// These lists go with it, for the runs it names in them.
    pub fn beside(&mut self, later: impl Iterator<Item = Made>) {
        self.made.later.extend(later);
    }
    fn lose(&mut self, what: &str, why: &str) {
        self.lost += 1;
        if self.lost <= 4 {
            gpu::say(1, &format!("{what} is left out: {why}"));
        }
    }

    /// What was found for the stages and targets holds only while the tables of programs and textures stay as they were: something else may lie at the same place.
    #[inline]
    fn still(&mut self, k: &'static Card) {
        use std::sync::atomic::Ordering::Acquire;
        let now = (k.programs.changes.load(Acquire), k.images.changes.load(Acquire));
        if now != self.found_at {
            self.found_at = now;
            self.c.told = [New::Anything; 4];
        }
    }
    /// Finds what a stage needs. None: it has no program, or one that can't be had.
    fn bind(&mut self, k: &'static Card, s: Stage) -> Option<(&'static Program, u32)> {
        // (The first of the console's six planes that cut triangles, the only one the game uses: in the mirror image on wet ground, for what is below it.)
        let state = self.c.now();
        let (cut, plane) = (s == Stage::Vertex && state.clip & 1 != 0, state.planes[0]);
        if s == Stage::Vertex {
            // (The plane goes into the program's record.)
            let by = cut.then(|| plane.map(f32::to_bits));
            if std::mem::replace(&mut self.cut, by) != by {
                self.c.told[1 + s as usize] = New::Anything;
            }
        }
        match std::mem::take(&mut self.c.told[1 + s as usize]) {
            New::Nothing => return self.bound[s as usize],
            New::Constants if !k.trail.load(std::sync::atomic::Ordering::Relaxed) => {
                let (p, set) = self.bound[s as usize]?;
                if let Some(shader) = k.programs.translated(p).filter(|x| x.record.iter().all(|e| e.kind != Kind::Constants)) {
                    return self.other_constants(k, s, p, set, shader);
                }
            }
            _ => {}
        }
        self.bound[s as usize] = None;
        // (They are read while the frame's memory is taken: both are the context's.)
        // SAFETY: nothing here changes the slots, and nobody else has the list.
        let slots: &gnm::record::Slots = unsafe { &*(self.c.slots(s) as *const _) };
        if slots.program == 0 {
            return None;
        }
        // (What was found before holds while the programs stay the same.)
        let changes = k.programs.changes.load(std::sync::atomic::Ordering::Acquire);
        if self.known.seen != changes {
            self.known.programs = [(0, None); 3];
            self.known.fetch = (0, None);
            self.known.seen = changes;
        }
        let mut p = match self.known.programs[s as usize] {
            (at, Some(p)) if at == slots.program => p,
            _ => {
                // SAFETY: the game's records of programs.
                let p = unsafe { k.programs.of(slots.program) }?;
                self.known.programs[s as usize] = (slots.program, Some(p));
                p
            }
        };
        if cut {
            p = k.programs.cut(p);
        }
        let mut shader = k.programs.translated(p)?;
        // Images that are something else than the program suggests.
        let look = |slot: u8, storage: bool| if storage { slots.written.get(slot as usize) } else { slots.read.get(slot as usize) }.map(|w| k.images.look(w, &k.work));
        let wrong = |(slot, u): &(u8, shaders::ImageUse)| {
            let l = look(*slot, u.storage)?;
            l.held?;
            let is = l.suits(u.shape, u.storage);
            (is != (u.shape, u.class)).then_some((u.resource, is.0, is.1))
        };
        if shader.images.iter().any(|x| wrong(x).is_some()) {
            let l: Vec<_> = shader.images.iter().map(|x| wrong(x).unwrap_or((x.1.resource, x.1.shape, x.1.class))).collect();
            p = k.programs.with_images(p, &l);
            shader = k.programs.translated(p)?;
        }
        let m = &mut self.made;
        let mut set = Set { program: Some(p), uniforms: (m.uniforms.len() as u32, 0), images: (m.images.len() as u32, 0), buffers: (m.buffers.len() as u32, 0) };
        // The record.
        let words = shader.record_words.next_multiple_of(4) as usize;
        let mut record = std::mem::take(&mut self.record);
        record.clear();
        record.resize(words, 0);
        record[..4].copy_from_slice(&k.head);
        let fetch = if s != Stage::Vertex {
            None
        } else if self.known.fetch.0 == slots.fetch && slots.fetch != 0 {
            self.known.fetch.1
        } else {
            // SAFETY: as for the program.
            let f = unsafe { k.programs.fetch(slots.fetch) };
            self.known.fetch = (slots.fetch, f);
            f
        };
        // (Memory the card reads across the bus: the game's, but not the card's own, the frame's records nor what both write.)
        let across = |x: &Piece| !x.twin && x.from != k.records.from && x.from != k.both;
        let buffer = |m: &mut Made, along: &mut Along, d: &gnm::Buffer, writes: bool, loose: bool, what: usize| -> [u32; 4] {
            let (a, n) = (d.address(), d.size());
            let none = [k.head[0], k.head[1] | d.0[1] & 0x3FFF_0000, 0, d.0[3]];
            if a == 0 || n == 0 {
                return none;
            }
            let Some(x) = piece_of(k, &mut along.near[1], a, n as usize) else {
                k.strange(a, "a buffer");
                return none;
            };
            if writes && across(x) && k.space.card_writes(a, a + n as usize) {
                static TOLD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                if TOLD.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 12 {
                    gpu::say(1, &format!("a program writes memory the card reads where it lies ({a:#x}, {n} bytes): it isn't carried along"));
                }
            }
            // (People's bones: pictures between two frames change them, and find them by their copies. Once a few counters lay beside them, on 2026-12-24, everybody stood still in such pictures
            // for the length of a scene.)
            let bones = d.stride() == BONE;
            if writes && bones && across(x) && !k.space.writes_bones.swap(true, std::sync::atomic::Ordering::Relaxed) {
                gpu::say(1, &format!("a program writes bones where the game has its own ({a:#x}, {n} bytes): they are carried along only from pages nothing was written to"));
            }
            let sure = bones && !k.space.writes_bones.load(std::sync::atomic::Ordering::Relaxed);
            let carried = if writes { None } else { carry(k, along, x, a, n as usize, false, sure).and_then(|to| k.space.find(to, &k.work).map(|y| y.card(to))) };
            if carried.is_none() && across(x) {
                m.across[what] += n;
            }
            if carried.is_none() && !x.twin && x.from != k.records.from && READ_ON.load(std::sync::atomic::Ordering::Relaxed) {
                READ.lock().push((a, n as usize, if writes { 9 } else { what as u8 }));
            }
            let card = carried.unwrap_or_else(|| x.card(a));
            m.buffers.push(BufferUse { from: card, to: card + n, writes, loose, stride: d.stride() as u16 });
            slots::description(d.0, card)
        };
        for e in &shader.record {
            let (i, at) = (e.slot as usize, e.at as usize);
            match e.kind {
                Kind::Buffer => {
                    let d = gnm::Buffer(slots.read[i][..4].try_into().unwrap());
                    record[at..at + 4].copy_from_slice(&buffer(m, &mut self.along, &d, false, false, 2));
                }
                Kind::WrittenBuffer => {
                    let d = gnm::Buffer(slots.written[i][..4].try_into().unwrap());
                    record[at..at + 4].copy_from_slice(&buffer(m, &mut self.along, &d, true, e.loose, 2));
                }
                Kind::Constants => record[at..at + 4].copy_from_slice(&buffer(m, &mut self.along, &slots.constants[i], false, false, 3)),
                Kind::Vertices => {
                    let input = p.source.vertex_inputs.iter().find(|v| v.semantic == e.slot);
                    let f = input.and_then(|v| fetch?.of(v.vgpr)).copied();
                    let (slot, by_instance) = f.map_or((i, false), |f| (f.slot as usize, f.by_instance));
                    let d = slots.vertices.get(slot).copied().unwrap_or_default();
                    let w = buffer(m, &mut self.along, &d, false, false, 1);
                    record[at..at + 4].copy_from_slice(&slots::vertices(w, by_instance));
                }
                Kind::Image | Kind::WrittenImage => {
                    let writes = e.kind == Kind::WrittenImage;
                    let Some(l) = look(e.slot, writes) else { continue };
                    record[at] = l.entry;
                    if let Some(h) = l.held.filter(|h| writes || h.drawn) {
                        m.images.push(ImageUse { held: h, writes, word: at as u32 });
                    }
                }
                Kind::Sampler => record[at] = k.sampler(&slots.samplers[i]),
                Kind::Plane => record[at..at + 4].copy_from_slice(&plane.map(f32::to_bits)),
                Kind::Moves => {
                    // (Beside the records it appends to. Without any it writes nothing.)
                    let d = gnm::Buffer(slots.written[i][..4].try_into().unwrap());
                    let to = if d.address() == 0 || d.size() == 0 { None } else { k.space.find(d.address(), &k.work).map(|x| x.card(d.address())) };
                    if let Some(to) = to {
                        let Some((a, step)) = k.beside(to, d.stride(), (d.size() / d.stride().max(1) as u64) as u32) else {
                            self.lose("a run", "no memory beside its records");
                            return None;
                        };
                        record[at..at + 3].copy_from_slice(&[a as u32, (a >> 32) as u32, step]);
                    }
                }
                Kind::Counter => {
                    let a = k.counters.address;
                    record[at..at + 3].copy_from_slice(&[slots.counters, a as u32, (a >> 32) as u32]);
                    let (first, n) = ((slots.counters >> 16) as u64, (slots.counters & 0xFFFF) as u64);
                    m.buffers.push(BufferUse { from: a + first, to: a + first + n, writes: true, loose: true, stride: 0 });
                }
            }
        }
        // (Pipelines may be made for the format words the program reads its buffers by: from the record as it is now.)
        self.formats[s as usize] = match shader.formats.len() {
            0 => 0,
            n if n <= 16 => {
                let mut w = [0u32; 16];
                w.iter_mut().zip(&shader.formats).for_each(|(w, &i)| *w = record.get(i as usize).copied().unwrap_or(0));
                // (The table of format words only grows: what was found for these words holds.)
                match &self.known.formats[s as usize] {
                    (words, len, f) if *len == n && *words == w => *f,
                    _ => {
                        let f = k.programs.formats_of(&w[..n]);
                        self.known.formats[s as usize] = (w, n, f);
                        f
                    }
                }
            }
            _ => k.programs.formats_of(&shader.formats.iter().map(|&i| record.get(i as usize).copied().unwrap_or(0)).collect::<Vec<_>>()),
        };
        // Uniform buffers: the record, then the constants.
        let (at, to) = record_memory(&mut self.c, &mut self.along, m, k, words * 4);
        // SAFETY: new memory for it, as large; never read here.
        unsafe { std::ptr::copy_nonoverlapping(record.as_ptr(), to as *mut u32, words) };
        let Some(r) = uniform(k, at, words as u64 * 4) else {
            self.lose("a draw or run", "the card can't reach the frame's memory");
            return None;
        };
        m.uniforms.push(r);
        constants(k, &mut self.c, &mut self.along, m, slots, shader, s);
        set.uniforms.1 = m.uniforms.len() as u32;
        set.images.1 = m.images.len() as u32;
        set.buffers.1 = m.buffers.len() as u32;
        m.sets.push(set);
        if k.trail.load(std::sync::atomic::Ordering::Relaxed) {
            let mut l = Vec::new();
            for e in &shader.record {
                let i = e.slot as usize;
                match e.kind {
                    Kind::Image | Kind::WrittenImage => {
                        let w = e.kind == Kind::WrittenImage;
                        let t = gnm::Texture(if w { slots.written[i] } else { slots.read[i] });
                        let h = k.images.look(&t.0, &k.work).held;
                        let f = t.format();
                        l.push(format!("{}t{i}: {}x{}x{} levels {}-{} format {}/{} channels {}{}{}{} tiles {} kind {} {:#x}{}", if w { "writes " } else { "" }, t.width(), t.height(), t.slices().max(t.depth()), t.first_level(), t.mips(), f.data(), f.number(), f.channel(0), f.channel(1), f.channel(2), f.channel(3), t.mode(), t.kind(), t.place(), h.map_or(" nothing".into(), |h| format!(" image {}{}", h.number, if h.drawn { " (drawn)" } else { "" }))));
                    }
                    Kind::Buffer | Kind::WrittenBuffer => {
                        let w = e.kind == Kind::WrittenBuffer;
                        let d = gnm::Buffer((if w { slots.written[i] } else { slots.read[i] })[..4].try_into().unwrap());
                        l.push(format!("{}b{i}: {:#x} {} x {}", if w { "writes " } else { "" }, d.address(), d.0[2], d.stride()));
                    }
                    Kind::Vertices => l.push(format!("v{i}: {:x?}", &record[e.at as usize..e.at as usize + 4])),
                    Kind::Sampler => l.push(format!("s{i}: {:08x?}", slots.samplers[i])),
                    _ => {}
                }
            }
            for c in &shader.constants {
                let d = &slots.constants[c.slot as usize];
                // SAFETY: the game's constants.
                let w: Vec<f32> = if d.address() == 0 { vec![] } else { (0..(d.size() as usize / 4).min(64)).map(|i| unsafe { (d.address() as *const f32).add(i).read_unaligned() }).collect() };
                l.push(format!("c{}: {:#x} {} bytes {w:?}", c.slot, d.address(), d.size()));
            }
            m.notes.push(l.join("\n      "));
        }
        self.record = record;
        self.bound[s as usize] = Some((p, m.sets.len() as u32 - 1));
        self.bound[s as usize]
    }

    /// The same program as last for the stage, with the same buffers and pictures: only its constants lie elsewhere. (Those of a thing: most draws of a pass.)
    fn other_constants(&mut self, k: &'static Card, s: Stage, p: &'static Program, set: u32, shader: &'static shaders::Shader) -> Option<(&'static Program, u32)> {
        // SAFETY: as in `bind`.
        let slots: &gnm::record::Slots = unsafe { &*(self.c.slots(s) as *const _) };
        let m = &mut self.made;
        let was = m.sets[set as usize];
        let from = m.uniforms.len() as u32;
        // (The record stands in front.)
        m.uniforms.push(m.uniforms[was.uniforms.0 as usize]);
        constants(k, &mut self.c, &mut self.along, m, slots, shader, s);
        let same = |a: &Uniform, b: &Uniform| std::ptr::eq(a.piece, b.piece) && (a.at, a.size) == (b.at, b.size);
        let (old, new) = m.uniforms.split_at(from as usize);
        let old = &old[was.uniforms.0 as usize..was.uniforms.1 as usize];
        if old.len() == new.len() && old.iter().zip(new).all(|(a, b)| same(a, b)) {
            // (None that this program reads.)
            m.uniforms.truncate(from as usize);
            return self.bound[s as usize];
        }
        m.sets.push(Set { uniforms: (from, m.uniforms.len() as u32), ..was });
        self.bound[s as usize] = Some((p, m.sets.len() as u32 - 1));
        self.bound[s as usize]
    }

    /// The state in our words. False: nothing can be drawn with it.
    fn restate(&mut self, k: &'static Card) -> bool {
        if std::mem::take(&mut self.c.told[0]) == New::Nothing {
            return self.stand != NONE;
        }
        let s = self.c.now();
        let Some((topology, quads)) = formats::topology(s.primitive) else {
            let what = format!("corners of kind {}", s.primitive);
            self.stand = NONE;
            self.lose("a draw", &what);
            return false;
        };
        let mut x = Stand {
            colors: [None; 8],
            depth: None,
            raster: formats::raster(s),
            view: formats::view(s),
            topology,
            quads,
            blend_color: s.blend_color,
            clamp: s.clip >> 26 & 3 != 0,
            clears: (None, None),
            key: Key { vertex: 0, pixel: 0, blend: s.blend, mask: 0, colors: [Format::NONE; 8], depth: Format::NONE, topology, lines: s.raster >> 3 & 3 == 1 && s.raster >> 5 & 7 == 1, formats: [0; 2] },
        };
        // (Other ways than plain drawing only serve the console's compression.)
        let mode = s.color_control >> 4 & 7;
        let mut mask = if mode == 1 { s.mask } else { 0 };
        for i in 0..8 {
            let Some(c) = &s.colors[i] else {
                mask &= !(15 << (4 * i));
                continue;
            };
            match self.targets.get(k, &c.0, false) {
                Ok(t) => {
                    x.colors[i] = Some(t);
                    x.key.colors[i] = t.format;
                }
                Err(e) => k.strange((c.address() as usize) << 8, &format!("a colour target ({e})")),
            }
        }
        if let Some(d) = &s.depth {
            match self.targets.get(k, &d.0, true) {
                Ok(t) => {
                    x.depth = Some(t);
                    x.key.depth = t.format;
                }
                Err(e) => k.strange((d.address() as usize) << 8, &format!("a depth target ({e})")),
            }
        }
        // (A smaller one left over from the pass before, which nothing of this draw looks at or changes, would cut the pass to its size.)
        let least = x.colors.iter().flatten().map(|t| (t.width, t.height)).reduce(|a, b| (a.0.min(b.0), a.1.min(b.1)));
        if let (Some(d), Some((w, h))) = (x.depth, least)
            && (d.width < w || d.height < h)
            && !(x.raster.depth_test || x.raster.stencil || x.raster.depth_bounds.is_some() || s.render_control & 3 != 0)
        {
            (x.depth, x.key.depth) = (None, Format::NONE);
        }
        let has = x.key.depth.0;
        x.raster.depth_test &= has != 0;
        x.raster.stencil &= has == 20;
        if has != 0 && s.render_control & 3 != 0 {
            x.clears = ((s.render_control & 1 != 0).then_some(s.depth_clear), (s.render_control & 2 != 0 && has == 20).then_some(s.stencil_clear as u8));
        }
        x.key.mask = mask;
        (0..8).filter(|i| x.key.colors[*i] == Format::NONE || mask >> (4 * i) & 15 == 0).for_each(|i| x.key.blend[i] = 0);
        self.made.stands.push(x);
        self.stand = self.made.stands.len() as u32 - 1;
        true
    }

    pub fn draw(&mut self, shape: Shape) {
        // (Nothing to draw: nothing is looked for either.)
        if matches!(shape, Shape::Count(0) | Shape::Indices { count: 0, .. }) {
            return;
        }
        let Some(k) = crate::card() else {
            self.c.ops.push(Op::Draw { made: NONE });
            return;
        };
        self.still(k);
        let Some((vertex, vs)) = self.bind(k, Stage::Vertex) else { return self.lose("a draw", "no vertex program") };
        let pixel = self.bind(k, Stage::Pixel);
        if !self.restate(k) {
            return;
        }
        let (now, stand) = (self.c.now(), &self.made.stands[self.stand as usize]);
        let find = |a: usize| k.space.find(a, &k.work).map(|p| (p, (a - p.from) as u64));
        let corners = match shape {
            Shape::Count(n) => Some(Corners::Count(n)),
            Shape::Indices { count, at } => k.space.find_all(at, count as usize * if now.wide_indices { 4 } else { 2 }, &k.work).map(|p| (p, (at - p.from) as u64)).map(|(piece, at)| {
                if !piece.twin && piece.from != k.records.from && piece.from != k.both {
                    self.made.across[0] += count as u64 * if now.wide_indices { 4 } else { 2 } * now.instances.max(1) as u64;
                }
                if !piece.twin && piece.from != k.records.from && READ_ON.load(std::sync::atomic::Ordering::Relaxed) {
                    READ.lock().push((piece.from + at as usize, count as usize * if now.wide_indices { 4 } else { 2 }, 0));
                }
                Corners::Indices { piece, at, count, wide: now.wide_indices }
            }),
            Shape::Indirect { at, indexed } => find(at).and_then(|(piece, at)| {
                let indices = if indexed { Some(find(now.indices).map(|x| (x.0, x.1, now.wide_indices))?) } else { None };
                Some(Corners::Indirect { piece, at, indices })
            }),
        };
        let Some(corners) = corners else { return self.lose("a draw", "the card can't reach its numbers") };
        // (Flat particles: programs of the port's own, and the card tests a depth that throws away nothing but what has faded out. The state is as the game has it again behind them.)
        let flat = matches!(corners, Corners::Indirect { indices: None, .. }) && stand.quads && !stand.raster.depth_test && !stand.clamp && stand.depth.is_some() && self.cut.is_none() && crate::programs::HANDS.load(std::sync::atomic::Ordering::Relaxed);
        let ours = pixel.filter(|_| flat).and_then(|p| Some((k.programs.by_hand(vertex)?, k.programs.by_hand(p.0)?)));
        let mut key = stand.key;
        key.vertex = vertex as *const Program as usize;
        key.pixel = pixel.map_or(0, |p| p.0 as *const Program as usize);
        key.formats = [self.formats[Stage::Vertex as usize], if pixel.is_some() { self.formats[Stage::Pixel as usize] } else { 0 }];
        let instances = now.instances;
        // (As long as the pipeline of ours isn't there, the game's is drawn with: nobody waits.)
        let ours = ours.and_then(|(v, p)| {
            let pipeline = k.programs.graphics(&Key { vertex: v as *const Program as usize, pixel: p as *const Program as usize, ..key });
            let blocks = k.programs.by_blocks(vertex).map(|v| k.programs.graphics(&Key { vertex: v as *const Program as usize, pixel: p as *const Program as usize, formats: [0; 2], ..key })).filter(|x| x.is_made());
            pipeline.is_made().then(|| {
                let mut s = stand.clone();
                (s.raster.depth_test, s.raster.depth_write, s.raster.depth_compare) = (true, false, gpu::Compare::GreaterEqual);
                // (Cut by the program's own word instead: `nearer.rs`.)
                s.clamp = true;
                (pipeline, blocks, s)
            })
        });
        if let Some((pipeline, blocks, s)) = ours {
            if crate::programs::BOTH.load(std::sync::atomic::Ordering::Relaxed) {
                self.made.draws.push(Draw { pipeline: k.programs.graphics(&key), blocks: None, stand: self.stand, vertex: vs, pixel: pixel.map_or(NONE, |p| p.1), corners, instances });
                self.c.ops.push(Op::Draw { made: self.made.draws.len() as u32 - 1 });
            }
            let at = self.made.stands.len() as u32;
            self.made.stands.push(s);
            self.made.draws.push(Draw { pipeline, blocks, stand: at, vertex: vs, pixel: pixel.map_or(NONE, |p| p.1), corners, instances });
            return self.c.ops.push(Op::Draw { made: self.made.draws.len() as u32 - 1 });
        }
        let pipeline = match self.pipeline {
            Some((of, p)) if of == key => p,
            _ => {
                let p = k.programs.graphics(&key);
                self.pipeline = Some((key, p));
                p
            }
        };
        self.made.draws.push(Draw { pipeline, blocks: None, stand: self.stand, vertex: vs, pixel: pixel.map_or(NONE, |p| p.1), corners, instances });
        self.c.ops.push(Op::Draw { made: self.made.draws.len() as u32 - 1 });
        soon(self.c.ops.as_ptr() as usize + self.c.ops.len() * size_of::<Op>() + 192);
        ask_ahead(&self.made, &self.along);
    }
    /// With numbers the memory holds, at an offset from where the state says.
    pub fn draw_indirect(&mut self, offset: u32, indexed: bool) {
        self.draw(Shape::Indirect { at: self.c.now().arguments[0] + offset as usize, indexed });
    }
    pub fn run(&mut self, groups: [u32; 3]) {
        if groups.contains(&0) {
            return;
        }
        let Some(k) = crate::card() else { return self.c.ops.push(Op::Run { made: NONE }) };
        self.run_made(k, Groups::Count(groups));
    }
    pub fn run_indirect(&mut self, offset: u32) {
        let Some(k) = crate::card() else { return self.c.ops.push(Op::Run { made: NONE }) };
        let a = self.c.now().arguments[1] + offset as usize;
        match k.space.find(a, &k.work) {
            Some(p) => self.run_made(k, Groups::Indirect(p, (a - p.from) as u64)),
            None => self.lose("a run", "the card can't reach its numbers"),
        }
    }
    fn run_made(&mut self, k: &'static Card, groups: Groups) {
        self.still(k);
        let Some((program, set)) = self.bind(k, Stage::Compute) else { return self.lose("a run", "no program") };
        let Some(pipeline) = k.programs.runs(program) else { return self.lose("a run", "no pipeline") };
        self.made.runs.push(Run { program, pipeline, set, groups });
        self.c.ops.push(Op::Run { made: self.made.runs.len() as u32 - 1 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gnm::arena::{Arena, Piece};

    /// A list that took memory and has no command isn't handed over. Begun anew it copies nothing there any more: by then it is others'.
    #[test]
    fn a_list_begun_anew_owes_no_copies() {
        static A: Arena = Arena::new(|n| Some(Box::leak(vec![0u64; n / 8].into_boxed_slice()).as_ptr() as usize));
        let (mut l, mut piece) = (List::new(&A), Piece::default());
        let at = A.take(&mut piece, 512, 256) as usize;
        l.along.write_at(&mut l.made, at, piece.end(), 512);
        l.along.copies.push((0x1000, at + 512, 64, false));
        assert_eq!(l.leaves(), (1, 512));
        l.reset();
        assert_eq!(l.leaves(), (0, 0));
        let m = l.hand_over(Made::default());
        assert!(m.records.is_empty() && m.carried.is_empty());
        // (The memory for its records is kept for the next.)
        assert_eq!(m.spare.len(), 1);
    }
    /// Two lists take turns, and one of them once held a long record: what it copies never reaches over the other's.
    #[test]
    fn a_list_copies_nothing_over_anothers_records() {
        static A: Arena = Arena::new(|n| Some(Box::leak(vec![0u64; n / 8].into_boxed_slice()).as_ptr() as usize));
        let mut lists: [(Along, Made, Piece, Vec<(usize, usize)>); 2] = Default::default();
        for frame in 0..6 {
            A.next();
            for turn in 0..400 {
                for (i, (along, made, piece, records)) in lists.iter_mut().enumerate() {
                    let size = if i == 0 && turn == 390 && frame == 0 { 60 << 10 } else { 256 + (turn * 97 + i * 31) % 900 };
                    let at = A.take(piece, size, 256) as usize;
                    along.write_at(made, at, piece.end(), size);
                    records.push((at, at + size));
                }
            }
            for i in 0..2 {
                let (along, made, ..) = &mut lists[i];
                made.records.push(std::mem::take(&mut along.now));
                for r in &lists[i].1.records {
                    let others = &lists[1 - i].3;
                    assert!(!others.iter().any(|o| o.0 < r.to + r.used && r.to < o.1), "list {i}'s stretch at {:#x}, {} bytes, lies over the other's records in frame {frame}", r.to, r.used);
                }
                // (Each of its own is in one.)
                assert!(lists[i].3.iter().all(|o| lists[i].1.records.iter().any(|r| r.to <= o.0 && o.1 <= r.to + r.used)));
            }
            for (_, made, _, records) in &mut lists {
                made.clear();
                records.clear();
            }
        }
    }
}
