//! What a game tells the library, written down: how things stand (state, programs, what lies in which slot) and a list of what is to
//! be done. One context is one list of the game's, written by one thread at a time. What a draw or run needs of how things stand is
//! gathered by whoever draws (`Op::Draw::made`), while the game's own threads ask for it.
//!
//! Slots are numbered, as the game's programs name them. The library would turn them into places in memory its programs can follow;
//! here they stay slots, so that what a draw reads and writes is known without looking into memory.

use crate::arena::{Arena, Piece};
use crate::words::{Buffer, Color, Depth};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub enum Stage {
    Compute = 0,
    Pixel = 1,
    Vertex = 2,
}
impl Stage {
    /// By the library's number; None: a kind of program this has no place for.
    pub fn of(n: u32) -> Option<Stage> {
        [Stage::Compute, Stage::Pixel, Stage::Vertex].get(n as usize).copied()
    }
}

/// What one stage's programs find.
#[derive(Clone)]
pub struct Slots {
    /// The game's own record of the program (its registers and where its code lies), 0: none.
    pub program: usize,
    /// For a vertex program: the part that fetches vertices.
    pub fetch: usize,
    pub constants: [Buffer; 20],
    pub vertices: [Buffer; 32],
    /// Textures and buffers to read share these numbers.
    pub read: [[u32; 8]; 64],
    /// Textures and buffers to write.
    pub written: [[u32; 8]; 16],
    pub samplers: [[u32; 4]; 16],
    /// The card's counters a program adds to and takes from: first (bytes) << 16 | size.
    pub counters: u32,
}
impl Slots {
    pub const NONE: Slots = Slots { program: 0, fetch: 0, constants: [Buffer([0; 4]); 20], vertices: [Buffer([0; 4]); 32], read: [[0; 8]; 64], written: [[0; 8]; 16], samplers: [[0; 4]; 16], counters: 0 };
}

/// How things stand for a draw, in the console's words.
#[derive(Clone, PartialEq, Debug)]
pub struct State {
    pub colors: [Option<Color>; 8],
    pub depth: Option<Depth>,
    pub mask: u32,
    pub blend: [u32; 8],
    pub blend_color: [f32; 4],
    pub color_control: u32,
    pub depth_control: u32,
    pub depth_clear: f32,
    pub stencil_clear: u32,
    pub depth_bounds: [f32; 2],
    pub render_control: u32,
    pub stencil_ops: u32,
    /// Front and back: reference, what is compared, what is written.
    pub stencil_refs: [u32; 2],
    pub raster: u32,
    pub clip: u32,
    pub planes: [[f32; 4]; 6],
    /// Slope and constant, front and back.
    pub bias: [[f32; 2]; 2],
    /// Left, top, right, bottom; how depth is scaled and moved.
    pub view: [i32; 4],
    pub view_depth: [f32; 2],
    pub scissor: [i32; 4],
    pub scissor2: [i32; 4],
    pub primitive: u32,
    pub instances: u32,
    pub steps: [u32; 2],
    pub wide_indices: bool,
    pub indices: usize,
    pub index_count: u32,
    /// Where the numbers of indirect draws and runs begin.
    pub arguments: [usize; 2],
}
impl State {
    const FRESH: State = State {
        colors: [None; 8],
        depth: None,
        mask: !0,
        blend: [0; 8],
        blend_color: [0.0; 4],
        color_control: 0xCC_0010,
        depth_control: 0,
        depth_clear: 0.0,
        stencil_clear: 0,
        depth_bounds: [0.0, 1.0],
        render_control: 0,
        stencil_ops: 0,
        stencil_refs: [0; 2],
        raster: 0x240,
        clip: 0,
        planes: [[0.0; 4]; 6],
        bias: [[0.0; 2]; 2],
        view: [0; 4],
        view_depth: [1.0, 0.0],
        scissor: [0, 0, 0x4000, 0x4000],
        scissor2: [0, 0, 0x4000, 0x4000],
        primitive: 0,
        instances: 1,
        steps: [1; 2],
        wide_indices: false,
        indices: 0,
        index_count: 0,
        arguments: [0; 2],
    };
}

/// What a draw takes its vertices by.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    Count(u32),
    Indices { count: u32, at: usize },
    /// The numbers lie in memory.
    Indirect { at: usize, indexed: bool },
}
/// A place in memory, or in the card's own counters (both in bytes).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    Memory(usize),
    Counters(u32),
}
/// One thing of a list.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Op {
    /// `made`: its number among those gathered for it.
    Draw { made: u32 },
    Run { made: u32 },
    /// A run that a helper finds what it needs for: which of the lists beside this one it is in, and its number there.
    Later { list: u32, run: u32 },
    /// A number goes into memory once all before it is done: someone may be waiting for it.
    Mark { at: usize, value: u64, bytes: u8 },
    /// The card's time goes into memory once all before it is done.
    Time { at: usize },
    /// Nothing goes on until the number in memory fits.
    Wait { at: usize, mask: u32, how: u32, value: u32 },
    Copy { to: Place, from: Place, size: u32 },
    Fill { to: Place, value: u32, size: u32 },
    /// Things that programs of the card wrote brought together (`Gathering`): its table, how many parts, the two arrays they go into and how many places those have.
    Gather { table: usize, parts: u32, to: [usize; 2], places: u32, words: [u32; 2] },
    /// Two numbers out of each of `n` records of the card's, where the processor reads them quickly: a table of the records' addresses for the card, where the pairs go,
    /// which words of a record.
    Collect { table: usize, n: u32, to: usize, which: [u32; 2] },
    /// Pieces of textures become layers of others (`Piecework`): a table of `n` of them. (The console's card copied their bytes; here pixels don't stay in the game's memory.)
    Layers { table: usize, n: u32 },
    /// How many samples passed the depth test so far, at the beginning and at the end of what is counted.
    Seen { at: usize, end: bool },
    /// The motion blur's steps begin (`at`: numbers in the frame's memory for a step of the port's own in front of them, `draw::blur`) or are over (0).
    Blur { at: usize },
    /// Compute work: what comes after needs what came before (the engine says so where it does).
    Barrier,
    /// Drawing: what was drawn into these targets (bit 6 on: colour targets 0 to 7, bit 14 the depth target) within these bytes of
    /// memory must be finished, for what reads it after (the engine says so where it reads what it drew). `targets` all ones: all of
    /// it, for everything.
    Flush { at: usize, size: usize, targets: u32 },
}

/// One of `Op::Layers`: a piece of a texture, `side` pixels wide from `at` on in its first level, and its smaller levels: to be a layer of another texture of the same format, whose first level
/// is as large as the piece (a square, or a strip).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piecework {
    pub from: [u32; 8],
    pub to: [u32; 8],
    pub at: [u32; 2],
    pub side: u32,
    pub layer: u32,
    pub levels: u32,
}

/// One lot of things to be gathered: two arrays of records that go together, a longer and a shorter one, and where the card counted them, all by its own
/// addresses; how many there can be at most.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Lot {
    pub longer: u64,
    pub shorter: u64,
    pub count: u64,
    pub most: u32,
    pub none: u32,
}
/// The table of `Op::Gather`: an empty record of each kind, then the lots.
pub fn lots(table: usize, parts: u32, words: [u32; 2]) -> &'static [Lot] {
    // SAFETY: what `Context::gather` wrote, there until the card has done the frame.
    unsafe { std::slice::from_raw_parts((table + lots_at(words)) as *const Lot, parts as usize) }
}
pub fn lots_at(words: [u32; 2]) -> usize {
    ((words[0] + words[1]) as usize * 4).next_multiple_of(16)
}

/// What was told anew of a stage, or of the state.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum New {
    #[default]
    Nothing,
    /// Only which constant buffers lie in its slots. (Most draws of a pass differ from the one before by those of the thing drawn alone.)
    Constants,
    Anything,
}

pub struct Context {
    state: State,
    stages: [Slots; 3],
    /// Those not cleared yet since the last `reset`: whoever tells them something first does it, on its own thread (some 11 KB a context).
    stale: [bool; 3],
    /// What was told anew since this was last asked: the state, then each stage.
    pub told: [New; 4],
    /// Whether textures are put together in this list (`Op::Layers`).
    pub layered: bool,
    /// Whether the motion blur's steps are in this list, with a step of the port's own (`Op::Blur`).
    pub blurs: bool,
    pub ops: Vec<Op>,
    piece: Piece,
    arena: &'static Arena,
}

impl Context {
    pub fn new(arena: &'static Arena) -> Context {
        Context { state: State::FRESH, stages: [Slots::NONE, Slots::NONE, Slots::NONE], stale: [false; 3], told: [New::Anything; 4], layered: false, blurs: false, ops: Vec::new(), piece: Piece::default(), arena }
    }
    /// As if new, with its list empty; the list keeps its memory.
    pub fn reset(&mut self) {
        self.state = State::FRESH;
        self.stale = [true; 3];
        self.told = [New::Anything; 4];
        (self.layered, self.blurs) = (false, false);
        self.ops.clear();
    }
    /// Memory until the card has done this frame.
    #[inline]
    pub fn memory(&mut self, size: usize, align: usize) -> *mut u8 {
        self.arena.take(&mut self.piece, size, align)
    }
    /// To tell a stage something.
    #[inline]
    pub fn stage(&mut self, s: Stage) -> &mut Slots {
        self.told[1 + s as usize] = New::Anything;
        self.stage_as_it_is(s)
    }
    /// The same without saying that it is anything new: whoever puts something else into it says so (`new_for`).
    #[inline]
    pub fn stage_as_it_is(&mut self, s: Stage) -> &mut Slots {
        if self.stale[s as usize] {
            self.fresh(s);
        }
        &mut self.stages[s as usize]
    }
    #[inline]
    pub fn new_for(&mut self, s: Stage) {
        self.told[1 + s as usize] = New::Anything;
    }
    /// Only constant buffers were put there.
    #[inline]
    pub fn new_constants_for(&mut self, s: Stage) {
        let t = &mut self.told[1 + s as usize];
        *t = (*t).max(New::Constants);
    }
    #[cold]
    #[inline(never)]
    fn fresh(&mut self, s: Stage) {
        self.stages[s as usize] = Slots::NONE;
        self.stale[s as usize] = false;
    }
    /// To tell how things stand for draws.
    #[inline]
    pub fn state(&mut self) -> &mut State {
        self.told[0] = New::Anything;
        &mut self.state
    }
    /// To tell one thing of it that may be what it was: only another one is something new. (Else each draw would have all of it worked out again.)
    #[inline]
    pub fn tell<T: PartialEq>(&mut self, which: impl FnOnce(&mut State) -> &mut T, to: T) {
        let is = which(&mut self.state);
        if *is != to {
            *is = to;
            self.told[0] = New::Anything;
        }
    }
    /// A draw's own numbers, by which nothing stands otherwise: instances, indices, where its numbers lie.
    #[inline]
    pub fn numbers(&mut self) -> &mut State {
        &mut self.state
    }
    #[inline]
    pub fn now(&self) -> &State {
        &self.state
    }
    #[inline]
    pub fn slots(&self, s: Stage) -> &Slots {
        static NONE: Slots = Slots::NONE;
        if self.stale[s as usize] { &NONE } else { &self.stages[s as usize] }
    }

    /// `what`: 1 a number of 32 bits, 2 one of 64, 3 and 4 the card's time.
    pub fn mark(&mut self, at: usize, what: u32, value: u64) {
        match what {
            1 => self.ops.push(Op::Mark { at: at & !3, value: value as u32 as u64, bytes: 4 }),
            2 => self.ops.push(Op::Mark { at: at & !7, value, bytes: 8 }),
            3 | 4 => self.ops.push(Op::Time { at: at & !7 }),
            _ => {}
        }
    }
    pub fn wait(&mut self, at: usize, mask: u32, how: u32, value: u32) {
        self.ops.push(Op::Wait { at, mask, how, value });
    }
    pub fn copy(&mut self, to: Place, from: Place, size: u32) {
        if size > 0 {
            self.ops.push(Op::Copy { to, from, size });
        }
    }
    /// The things of all these lots one behind the other, as many of each as the card counted, into `places` places of two arrays; the places left get the empty
    /// records (of so many words as those have).
    pub fn gather(&mut self, lots: &[Lot], empty: [&[u32]; 2], to: [usize; 2], places: u32) {
        let words = empty.map(|e| e.len() as u32);
        let table = self.memory(lots_at(words) + size_of_val(lots), 16);
        if table.is_null() {
            return;
        }
        // SAFETY: memory just taken, of that size.
        unsafe {
            std::ptr::copy_nonoverlapping(empty[0].as_ptr(), table as *mut u32, empty[0].len());
            std::ptr::copy_nonoverlapping(empty[1].as_ptr(), (table as *mut u32).add(empty[0].len()), empty[1].len());
            std::ptr::copy_nonoverlapping(lots.as_ptr(), table.add(lots_at(words)) as *mut Lot, lots.len());
        }
        self.ops.push(Op::Gather { table: table as usize, parts: lots.len() as u32, to, places, words });
    }
    /// Two numbers (`which`: their places in words) out of each of these records, by the card's addresses, as pairs one behind the other.
    pub fn collect(&mut self, records: &[u64], which: [u32; 2], to: usize) {
        let table = self.memory(size_of_val(records), 16);
        if records.is_empty() || table.is_null() {
            return;
        }
        // SAFETY: memory just taken, of that size.
        unsafe { std::ptr::copy_nonoverlapping(records.as_ptr(), table as *mut u64, records.len()) };
        self.ops.push(Op::Collect { table: table as usize, n: records.len() as u32, to, which });
    }
    /// Pieces of textures as layers of others.
    pub fn layers(&mut self, l: &[Piecework]) {
        let table = self.memory(size_of_val(l), 16);
        if l.is_empty() || table.is_null() {
            return;
        }
        // SAFETY: memory just taken, of that size.
        unsafe { std::ptr::copy_nonoverlapping(l.as_ptr(), table as *mut Piecework, l.len()) };
        self.ops.push(Op::Layers { table: table as usize, n: l.len() as u32 });
        self.layered = true;
    }
    /// The motion blur's steps come now, up to `blur_over`, with a step of the port's own in front that works with `block`.
    pub fn blur<const N: usize>(&mut self, block: &[[f32; 4]; N]) {
        let at = self.memory(size_of_val(block), 16);
        if !at.is_null() {
            // SAFETY: memory just taken, of that size.
            unsafe { (at as *mut [[f32; 4]; N]).write_unaligned(*block) };
            self.ops.push(Op::Blur { at: at as usize });
            self.blurs = true;
        }
    }
    pub fn blur_over(&mut self) {
        self.ops.push(Op::Blur { at: 0 });
    }
    pub fn fill(&mut self, to: Place, value: u32, size: u32) {
        if size > 0 {
            self.ops.push(Op::Fill { to, value, size });
        }
    }
}

/// How a wait compares: the library's numbers.
pub fn fits(how: u32, is: u32, value: u32) -> bool {
    match how {
        1 => is < value,
        2 => is <= value,
        3 => is == value,
        4 => is != value,
        5 => is >= value,
        6 => is > value,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arena::Arena;

    static ARENA: Arena = Arena::new(|n| Some(Box::leak(vec![0u64; n / 8].into_boxed_slice()).as_ptr() as usize));

    #[test]
    fn only_what_is_another_than_before_is_new() {
        let mut c = Context::new(&ARENA);
        c.told = [New::Nothing; 4];
        let was = c.now().raster;
        c.tell(|s| &mut s.raster, was);
        assert_eq!(c.told, [New::Nothing; 4]);
        c.tell(|s| &mut s.raster, was ^ 1);
        assert_eq!((c.now().raster, c.told), (was ^ 1, [New::Anything, New::Nothing, New::Nothing, New::Nothing]));
        // (A draw's own numbers change nothing of how things stand.)
        c.told = [New::Nothing; 4];
        c.numbers().instances = 7;
        assert_eq!((c.now().instances, c.told), (7, [New::Nothing; 4]));
        // (Whoever puts something into a stage says whether it is new; `stage` always does.)
        c.stage_as_it_is(Stage::Pixel).program = 5;
        assert_eq!(c.told, [New::Nothing; 4]);
        c.new_for(Stage::Pixel);
        assert_eq!(c.told.iter().filter(|t| **t != New::Nothing).count(), 1);
        // (Constants alone are told apart, and never take away what else is new.)
        c.new_constants_for(Stage::Pixel);
        c.new_constants_for(Stage::Compute);
        assert_eq!((c.told[1 + Stage::Pixel as usize], c.told[1 + Stage::Compute as usize]), (New::Anything, New::Constants));
        c.told[1 + Stage::Compute as usize] = New::Nothing;
        c.stage(Stage::Vertex);
        assert_eq!(c.told.iter().filter(|t| **t != New::Nothing).count(), 2);
    }

    #[test]
    fn slots_are_cleared_by_whoever_uses_them_first() {
        let mut c = Context::new(&ARENA);
        c.stage(Stage::Vertex).program = 1;
        c.stage(Stage::Compute).samplers[3] = [9; 4];
        c.reset();
        // (Read before anybody told them anything: as if new.)
        assert_eq!((c.slots(Stage::Vertex).program, c.slots(Stage::Compute).samplers[3]), (0, [0; 4]));
        c.stage(Stage::Compute).program = 2;
        assert_eq!((c.slots(Stage::Compute).program, c.slots(Stage::Compute).samplers[3]), (2, [0; 4]));
        assert_eq!(c.slots(Stage::Vertex).program, 0);
        assert_eq!(c.told, [New::Anything; 4]);
    }
}
