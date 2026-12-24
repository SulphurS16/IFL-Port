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
    const NONE: Slots = Slots { program: 0, fetch: 0, constants: [Buffer([0; 4]); 20], vertices: [Buffer([0; 4]); 32], read: [[0; 8]; 64], written: [[0; 8]; 16], samplers: [[0; 4]; 16], counters: 0 };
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
    /// How many samples passed the depth test so far, at the beginning and at the end of what is counted.
    Seen { at: usize, end: bool },
    /// Compute work: what comes after needs what came before (the engine says so where it does).
    Barrier,
    /// Drawing: what was drawn into these targets (bit 6 on: colour targets 0 to 7, bit 14 the depth target) within these bytes of
    /// memory must be finished, for what reads it after (the engine says so where it reads what it drew). `targets` all ones: all of
    /// it, for everything.
    Flush { at: usize, size: usize, targets: u32 },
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

pub struct Context {
    state: State,
    stages: [Slots; 3],
    /// What was told anew since this was last asked: the state, then each stage.
    pub told: [bool; 4],
    pub ops: Vec<Op>,
    piece: Piece,
    arena: &'static Arena,
}

impl Context {
    pub fn new(arena: &'static Arena) -> Context {
        Context { state: State::FRESH, stages: [Slots::NONE, Slots::NONE, Slots::NONE], told: [true; 4], ops: Vec::new(), piece: Piece::default(), arena }
    }
    /// As if new, with its list empty; the list keeps its memory.
    pub fn reset(&mut self) {
        self.state = State::FRESH;
        self.stages = [Slots::NONE, Slots::NONE, Slots::NONE];
        self.told = [true; 4];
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
        self.told[1 + s as usize] = true;
        &mut self.stages[s as usize]
    }
    /// To tell how things stand for draws.
    #[inline]
    pub fn state(&mut self) -> &mut State {
        self.told[0] = true;
        &mut self.state
    }
    #[inline]
    pub fn now(&self) -> &State {
        &self.state
    }
    #[inline]
    pub fn slots(&self, s: Stage) -> &Slots {
        &self.stages[s as usize]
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
