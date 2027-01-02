//! Draws on a card of today what a game told the PS4's graphics library. Knows no certain game.
//!
//! The game's threads write lists (`list`): while they ask for a draw, everything it needs is found and noted. A thread of ours makes
//! commands of the lists in their order (`play`) and hands them to the card; another tells the processor what the card has finished.

pub mod again;
pub mod blocks;
pub mod blur;
pub mod ahead;
pub mod crew;
pub mod formats;
pub mod images;
pub mod flat;
pub mod instead;
pub mod list;
mod nearer;
pub mod picture;
mod places;
pub mod play;
pub mod programs;
pub mod rays;
pub mod quick;
pub mod space;
pub mod speed;
pub mod steady;
pub mod store;
pub mod tell;
pub mod work;

use crate::images::Images;
use crate::picture::Picture;
use crate::play::{Counts, Mark, Player};
use crate::programs::Programs;
use crate::space::{Piece, Space};
use crate::work::Work;
use gpu::{Buffer, Gpu};
pub use list::{List, Made};
use list::BufferUse;
pub use programs::Number;
use parking_lot::{Condvar, Mutex, RwLock};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{LazyLock, OnceLock};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64};

/// How many shapes of four corners without indices a draw can have (as many as the game's particles have records: 0x20000).
pub const QUADS: u32 = 1 << 17;
pub use shaders::{Kind as SlotKind, Moves};

/// The card with all that is known about the game's things on it.
pub struct Card {
    pub g: &'static Gpu,
    pub programs: &'static Programs,
    pub space: Space,
    pub images: Images,
    pub work: Work,
    /// Textures of files just loaded.
    pub ahead: ahead::Ahead,
    pub side: Side,
    /// The first words of every record.
    pub head: [u32; 4],
    pub uniform_align: usize,
    /// Memory for small numbers the card has for the processor, which reads it quickly (`ANSWERS` bytes).
    pub answers: &'static Piece,
    /// What the card brings over whole for the processor to go through: the particles that may hit something (`ifl`, `compute.rs`).
    pub hits: &'static Piece,
    /// Where the memory lies that both write (`Layout::both`), and how long it is where that is the card's own: the processor reads it at a crawl.
    pub both: usize,
    pub far: Option<(usize, usize)>,
    /// Numbers the processor wrote there that draws take as constants, one for every 256 bytes and one more than each is (0: none).
    numbers_there: Box<[AtomicU32]>,
    /// Memory for the records of draws and runs (`RECORDS`), and how much of it was given out.
    pub records: &'static Piece,
    /// The same where the processor writes it, in the PC's memory, if it is copied over from there: before what reads it goes to the card (`send_due`, `apart`). None: the processor writes `records` itself.
    near: Option<&'static Piece>,
    /// (To compare, `records near` in a list of steps: the card reads it there, across the bus, as wherever the processor can't write the card's memory and nobody copies.)
    records_near: AtomicBool,
    /// Stretches of it written for drawing's queue that aren't on their way yet.
    due: Mutex<Vec<(u64, u64)>>,
    records_next: std::sync::atomic::AtomicUsize,
    /// Whether records go to `RECORDS` (else to the frames' memory, as before 2026-12-22: for comparing, `records` in a list of steps).
    pub records_on: AtomicBool,
    /// Whether what draws only read of memory the card reads across the bus goes along with them, when it is little (`list::carry`;
    /// for comparing: `carry` in a list of steps, IFL_NO_CARRY=1).
    pub carry_on: AtomicBool,
    /// Every frame made on one thread (for comparisons: IFL_ONE_MAKER=1, `makers` in a list of steps).
    pub one_maker: AtomicBool,
    /// Whether the card writes the marks of lists apart itself, where it reaches them (`play.rs` `mark`), else the marks' thread (for
    /// comparing: `marks card|thread` in a list of steps, `IFL_THREAD_MARKS=1` from the start).
    pub card_marks: AtomicBool,
    /// More of the frames' memory, when that runs out (`Layout::frames`).
    more_frames: fn(usize) -> Option<usize>,
    /// Zeros, for what isn't there.
    pub zeros: &'static Piece,
    /// The console's card's own counters.
    pub counters: &'static Buffer,
    quads: &'static Buffer,
    /// Numbers of draws the card counted, as our lists of indices need them: used in turn.
    counted: &'static Buffer,
    /// What lies beside records things are drawn from (`again`).
    beside: Mutex<again::Besides>,
    counted_next: AtomicU64,
    own: Own,
    samplers: RwLock<quick::QuickMap<[u32; 4], u32>>,
    /// How often they were all forgotten.
    samplers_gone: AtomicU64,
    /// How much finer levels of surfaces' textures are taken than their size asks for (a float, 0 or less), set before anything is drawn.
    lod_bias: std::sync::atomic::AtomicU32,
    anisotropy: std::sync::atomic::AtomicU32,
    strange: Mutex<HashSet<(usize, String)>>,
    jobs: Mutex<VecDeque<Job>>,
    more: Condvar,
    /// The threads that make big frames with the card's thread, waiting between frames.
    crew: crew::Crew,
    /// Lists apart from the frames (the engine's compute queue), on the device's second queue where it has one: they don't wait
    /// behind the frames, as on the console. How many were handed over.
    /// The programs of the last submissions apart, for the log when the card stops answering.
    apart_ran: Mutex<std::collections::VecDeque<(u64, Vec<&'static programs::Program>)>>,
    apart_jobs: Mutex<VecDeque<Job>>,
    apart_more: Condvar,
    apart_handed: AtomicU64,
    /// Up to which of them the marks are written, and which list of the main queue was the last that belonged here but had to go there (it makes a new depth
    /// image ready). The console did them one after the other: so do the marks and the work of what comes before and after such a one.
    apart_marked: AtomicU64,
    apart_over: AtomicU64,
    apart_watched: Mutex<VecDeque<Watched>>,
    apart_watch: Condvar,
    /// Held by each of the threads apart while it makes a list (`apart_makers`); taken whole when the program ends. How they share the
    /// lists (`APART_ALL` and the others; to compare them, `apart all|one|batch|hold` in a list of steps).
    apart_going: RwLock<()>,
    pub apart_mode: std::sync::atomic::AtomicU8,
    /// How many lists apart have been submitted: a frame is submitted only after those it waits for (the card would wait as
    /// well, but this way every submission's waits name submissions that are made already).
    apart_sent: Mutex<u64>,
    apart_sent_now: Condvar,
    apart_turns: Mutex<Turns>,
    /// Lists on the main queue: how many were handed over; which submission each became (dropped once finished); the last one
    /// the card has done.
    main_handed: AtomicU64,
    /// The submission that made the card's own things ready at the start: work apart waits for it too.
    opening: u64,
    /// Held while lists are handed over (by any of the game's threads): what each takes, and what it waits for, follow one order.
    handing: Mutex<()>,
    main_sent: Mutex<VecDeque<(u64, u64)>>,
    main_sent_now: Condvar,
    main_done: AtomicU64,
    /// Lists that were played: their memory is used again.
    empty: Mutex<Vec<Made>>,
    watched: Mutex<VecDeque<Watched>>,
    watch: Condvar,
    frames: Mutex<u64>,
    /// How many draws the last frame handed over had.
    pub last_draws: std::sync::atomic::AtomicU32,
    frame_done: Condvar,
    pub counts: Mutex<Counts>,
    /// The card's time so far, in nanoseconds: on frames, on pictures between them; and how many of each there were.
    pub worked: [AtomicU64; 4],
    /// What the main queue's work of the last frames took, for whoever decides when frames begin (who takes it from here).
    pub passed: Mutex<Vec<latency::Passed>>,
    /// When each of the last frames was given to the card, by its number (on the system's steady clock).
    given: [AtomicU64; 8],
    time: fn() -> u64,
    /// Programs whose draws and runs are left out, by their names (for development).
    pub skip: Mutex<Vec<String>>,
    /// For measuring (development): 1, draws keep all their commands but give no pixels; 2, nor any corners (`play.rs`).
    pub bare: std::sync::atomic::AtomicU8,
    /// One frame's draws with a program are looked at one by one (for development).
    pub look: Mutex<Option<LookAt>>,
    look_points: Mutex<Vec<(u32, u32)>>,
    /// What a point held after each draw of a frame, until the card has done it.
    picked: Mutex<Option<picture::Picked>>,
    /// Whether each step's time on the card is noted (for development).
    pub trail: AtomicBool,
    /// For the log: a frame's passes and runs are timed on the card, each as a whole (1), or those of the passes in `split` by what they are drawn with too (2). 0: nothing is.
    pub parted: std::sync::atomic::AtomicU8,
    pub split: Mutex<HashSet<String>>,
    /// What came of it, by frames.
    pub parts: Mutex<Vec<Parts>>,
    /// The card's time and the system's steady clock at one moment, and when that was taken (`host_ticks`).
    calibration: Mutex<(u64, u64, u64)>,
    /// What to do when the card doesn't answer any more.
    lost: fn() -> !,
    own_folder: PathBuf,
    /// For development (`trace on` in a list of steps): every list apart and every frame, when handed over, and the list's way to the card
    /// and back, in microseconds on the steady clock (`apart-trace.txt`).
    pub tracing: AtomicBool,
    apart_trace: Mutex<Option<std::io::BufWriter<std::fs::File>>>,
    /// The window, where there is one.
    pub window: Mutex<Option<Box<dyn Show>>>,
    /// Who looks at the pictures that are shown (test runs).
    pub eye: Mutex<Option<Box<dyn Eye>>>,
    /// Pictures between the game's frames: whether frames are made so that they can be run again, who says what changes, what the
    /// pictures keep.
    pub between_on: AtomicBool,
    /// For tests: so many milliseconds pass before a picture between is handed to the card.
    pub late: std::sync::atomic::AtomicU32,
    /// For tests: lists apart take everything that waits (`work::Work::take_apart`).
    pub take_all: AtomicBool,
    /// (To compare, `switch waits_name_all on|off` in a list of steps: every wait names everything, the numbers draws read from memory too.)
    /// For development: a program whose runs are timed again and again in a pictured frame, and parts of its code that are left out to see what each costs (`play.rs`).
    pub bench: Mutex<(String, Vec<(u32, u32)>)>,
    pub names_all: AtomicBool,
    pub follow: Mutex<Option<Box<dyn again::Follow>>>,
    histories: Mutex<again::Histories>,
    /// Pictures on their way into files.
    written: picture::Writer,
    /// A step of the port's own in the place of some of the frame's (`instead`).
    pub instead_on: AtomicBool,
    instead: Mutex<Option<(instead::Places, Box<dyn instead::Instead>)>>,
    instead_next: Mutex<Option<instead::Next>>,
    /// What the motion blur looks at in the place of the engine's motion (`blur`).
    moves: Mutex<Option<Arc<blur::Ours>>>,
    /// Smoke's large squares by blocks of points.
    blocks: blocks::Blocks,
    /// How often that was worked out, and how often it couldn't be.
    pub blurred: [AtomicU64; 2],
    /// Rays in the place of one of the frame's steps, and what the frame under way has for them (`rays`).
    rays_on: AtomicBool,
    rays: Mutex<Option<rays::Rays>>,
    casts: Mutex<Option<Arc<rays::Casts>>>,
    /// Held by the card's thread while it makes commands and hands them over; taken for good when the program ends.
    going: Mutex<()>,
    ending: AtomicBool,
}

/// The port's own programs (`src/own`, compiled by tools/own-programs.sh).
struct Own {
    quads: gpu::Pipeline,
    rows: gpu::Pipeline,
    ways: gpu::Pipeline,
    gather: gpu::Pipeline,
    collect: gpu::Pipeline,
    copies: gpu::Pipeline,
    strands: gpu::Pipeline,
    blur: gpu::Pipeline,
}
impl Own {
    fn new(g: &'static Gpu) -> Result<Own, String> {
        let words = |b: &[u8]| b.chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect::<Vec<_>>();
        let one = |b: &[u8]| g.compute(&g.module(&words(b))?, 0);
        Ok(Own { quads: one(include_bytes!("own/quads.comp.spv"))?, rows: one(include_bytes!("own/rows.comp.spv"))?, ways: one(include_bytes!("own/ways.comp.spv"))?, gather: one(include_bytes!("own/gather.comp.spv"))?, collect: one(include_bytes!("own/collect.comp.spv"))?, copies: one(include_bytes!("own/copies.comp.spv"))?, strands: one(include_bytes!("own/strands.comp.spv"))?, blur: one(include_bytes!("own/blur.comp.spv"))? })
    }
}

/// Whoever wants to know when a frame's commands go to the card, and have gone (`begins`).
pub static TELLS: std::sync::OnceLock<fn(u64, gpu::Mark)> = std::sync::OnceLock::new();

struct Job {
    lists: Vec<Made>,
    handed: std::time::Instant,
    /// The same on the system's steady clock (`sys::time`).
    ticks: u64,
    /// On the main queue: how many lists apart from the frames were handed over before (their submissions are waited for). Apart: how
    /// many lists of the main queue were.
    apart_before: u64,
    /// Apart: the list of this queue's that had to go over the main one last (its number there): this one comes after it.
    follows: u64,
    /// What waited to be sent when it was handed over; apart, also what was then still on its way in submissions on the main queue.
    taken: Option<(work::Waiting, Vec<work::Flying>)>,
    /// Its number, counted as they were handed over (on each queue: apart, the submission it becomes).
    id: u64,
    /// The frame these end, and what is done with it.
    frame: Option<Frame>,
}
/// The recording of a list apart, made, waiting for its turn to be submitted (`Card::offer`).
struct Unit {
    /// The list's number, and how many lists of the main queue were handed over before it.
    number: u64,
    main_before: u64,
    commands: Vec<gpu::Submission>,
    marks: Vec<Mark>,
    /// The main queue's submission it waits for (0: none).
    after: u64,
    times: Option<(u32, u32)>,
    trail: Vec<(u32, String)>,
    /// When it was handed over and taken, on the steady clock; when it was handed over, as an `Instant`.
    list: (u64, u64),
    handed: std::time::Instant,
    made: Vec<Made>,
    making_us: u64,
}
/// Recordings apart that are ready, by their list's number; the number whose turn is next; whether a thread is submitting.
struct Turns {
    next: u64,
    ready: std::collections::BTreeMap<u64, Unit>,
    submitting: bool,
}
/// Where finished frames are shown: called by the card's thread when all of a frame is handed to the card.
pub trait Show: Send {
    /// `of`: the frame's number, and which of the pictures between it and the next (1 and so on; 0: the frame itself), to be shown so long `after` it.
    fn show(&mut self, k: &'static Card, picture: &'static images::Held, of: (u64, u32), after: std::time::Duration);
    /// Shown since this was last asked: frames, pictures between them, how many of these late; how uneven the steps were (microseconds).
    fn shown(&self) -> (u64, u64, u64, u64);
}
/// Looks at the pictures as they are shown, whether there is a window or not: called by the card's thread when all of a picture's work is
/// handed to the card, before anything that comes after it.
pub trait Eye: Send {
    /// `after`: a picture between this frame and the next, so long after it.
    fn see(&mut self, k: &'static Card, picture: &'static images::Held, frame: &Frame, after: Option<std::time::Duration>);
}
/// Pictures of what the draws with a program draw to, before and after each; and what some points hold then. With `*` for the program: every draw of the
/// frame that changes the first of the points, as a list.
#[derive(Clone, Default)]
pub struct LookAt {
    pub program: String,
    /// The files' names begin with it.
    pub name: PathBuf,
    pub bright: f32,
    pub points: Vec<(u32, u32)>,
}
/// A picture to be made of an image: where it lies in the game's memory, the layer, the file, how bright, how many pixels each way
/// become one (1: all of them).
pub type Wanted = (usize, u32, PathBuf, f32, u32);
/// The end of a frame.
#[derive(Default)]
pub struct Frame {
    pub number: u64,
    /// Where the picture that is to be shown lies in the game's memory.
    pub shown: Option<usize>,
    pub pictures: Vec<Wanted>,
    /// A file for the list of all its steps (while the trail is wanted).
    pub steps: Option<PathBuf>,
    /// Files for everything its draws and runs were given (`tell.rs`).
    pub tell: Option<PathBuf>,
    /// What whoever knows the game wants to know of the frame when pictures after it are made (`again::Follow`).
    pub notes: Vec<u8>,
}
struct Watched {
    submission: u64,
    /// A frame's: the card's times at its beginning and end (questions to be answered).
    times: Option<(u32, u32)>,
    /// On the main queue: the list's number.
    job: u64,
    handed: std::time::Instant,
    marks: Vec<Mark>,
    frame: Option<u64>,
    /// A picture between two frames.
    between: bool,
    pictures: Vec<(Picture, PathBuf, f32, u32)>,
    trail: Vec<(u32, String)>,
    /// Questions to be given back.
    asked: Vec<u32>,
    steps: Option<PathBuf>,
    /// Apart: its recordings, each with its times on the card, its list's number, when that was handed over and when its thread took it
    /// (on the system's steady clock); and when they were submitted.
    parts: Vec<(Option<(u32, u32)>, u64, u64, u64)>,
    submitted: u64,
    /// The frame it belongs to (0: none).
    number: u64,
    /// Of a list that belongs to the other queue: its marks come after those of so many lists there.
    after_apart: u64,
}

static CARD: OnceLock<&'static Card> = OnceLock::new();
#[inline]
pub fn card() -> Option<&'static Card> {
    CARD.get().copied()
}

/// The records of draws and runs, and constants copied for them, until the card has done the frame (`Card::records`). The processor
/// only writes them, each at once: lists build a record apart and copy it in.
pub static RECORDS: gnm::arena::Arena = gnm::arena::Arena::new(records_block);
/// What `RECORDS` has of memory of its own: the busy city takes some 4 MB a frame for records and a few for what is carried along,
/// kept for `gnm::arena::KEPT` frames.
const RECORDS_ROOM: usize = 64 << 20;
/// Bytes of `Card::answers`, and of `Card::hits`.
pub const ANSWERS: usize = 256 << 10;
pub const HITS: usize = 4 << 20;
/// For development: whether what lists bring along keeps to memory of its own (`IFL_ROWS=check`).
fn check_apart(lists: &[Made]) {
    use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
    static TOLD: AtomicU32 = AtomicU32::new(0);
    static LOOKED: AtomicU64 = AtomicU64::new(0);
    let mut l: Vec<(usize, usize, usize, bool)> = Vec::new();
    for (i, m) in lists.iter().flat_map(Made::all).enumerate() {
        l.extend(m.records.iter().map(|r| (r.to, r.to + r.used, i, true)));
        l.extend(m.carried.iter().map(|c| (c.1, c.1 + c.2, i, false)));
    }
    l.sort_unstable();
    let mut far = (0, 0, 0, false);
    for x in l {
        if x.0 < far.1 && TOLD.fetch_add(1, Relaxed) < 40 {
            let what = |r: bool| if r { "records" } else { "a copy" };
            gpu::say(2, &format!("list {}'s {} at {:#x} to {:#x} lie within list {}'s {} at {:#x} to {:#x}", x.2, what(x.3), x.0, x.1, far.2, what(far.3), far.0, far.1));
        }
        if x.1 > far.1 {
            far = x;
        }
    }
    let n = LOOKED.fetch_add(1, Relaxed) + 1;
    if n.is_multiple_of(4000) {
        gpu::say(0, &format!("{n} hand-overs looked at, {} overlaps", TOLD.load(Relaxed)));
    }
}
fn records_block(size: usize) -> Option<usize> {
    let k = card()?;
    let at = k.records_next.fetch_add(size, std::sync::atomic::Ordering::Relaxed);
    if at + size <= k.records.to - k.records.from { Some(k.records.from + at) } else { (k.more_frames)(size) }
}

/// What the port says of the game's memory.
/// What stands on the processor's side of the card's own memory, which whoever knows the game keeps (`Layout::side`).
#[derive(Clone, Copy)]
pub struct Side {
    /// Hands on those stretches between two addresses that have something; nobody takes memory away there meanwhile.
    pub there: fn(usize, usize, &mut dyn FnMut(usize, usize)),
    /// The processor is about to write there.
    pub needed: fn(usize, usize),
    /// The card has the pixels that lay there.
    pub sent: fn(usize, usize),
    /// Pixels were wanted again that aren't there any more.
    pub missed: fn(usize, usize),
}
pub struct Layout {
    /// Addresses the card will read where they are.
    pub shared: Vec<(usize, usize)>,
    /// Addresses of what was the card's own.
    pub own: (usize, usize),
    /// Addresses of targets, without memory: nothing is read there.
    pub targets: (usize, usize),
    /// The formats of targets that draws read while they draw to them (as `Images::targets` makes them).
    pub looped: &'static [gpu::Format],
    /// Bytes of memory that both write all the time: the card's own where the processor can write it (`Card::both`).
    pub both: usize,
    /// What is made ready for the card together around an address of its own memory: whole pages of `space::PAGE`. None: the game took nothing there.
    pub taken: fn(usize) -> Option<(usize, usize)>,
    pub side: Side,
    /// Blocks of the frames' memory, which the card reads where they lie (for records when `RECORDS`' own memory runs out).
    pub frames: fn(usize) -> Option<usize>,
    /// The card's time, as the game counts it.
    pub time: fn() -> u64,
    /// Ends everything: the card doesn't answer any more.
    pub lost: fn() -> !,
    /// A folder for what is written down for development.
    pub folder: PathBuf,
    /// Where what the driver makes of programs is kept.
    pub programs: PathBuf,
    /// The game's programs that move things (its particles), by their slots.
    pub moves: Option<shaders::Moves>,
    /// Numbers in the game's programs that are others here.
    pub numbers: &'static [Number],
    /// What of the game's programs play is known to use.
    pub known: programs::Known,
}

/// Submissions apart whose programs are remembered.
const RAN: usize = 64;
/// Frames with at least so many ops are made on several threads.
const BIG: usize = 2000;
/// How many threads make a frame: one for each four of the processor's threads, four at most (the game's own threads need the
/// rest; with four or fewer, one).
fn makers() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| (sys::cores::count() / 4).clamp(1, 4))
}

/// The slots (`play::SLOTS`) of a frame's stretches made at once.
const STRETCHES: [usize; 5] = [0, 2, 3, 4, 5];

/// How many threads make lists apart from the frames: the game hands over many at once (the particles', some 27 a frame in the busy
/// city) and waits for all of them soon after. As many as make a frame, three at most.
fn apart_makers() -> usize {
    makers().min(3)
}
/// How lists apart go to the card: made by whichever of the threads apart is free (`apart_makers`), recordings ready at once in one submission
/// (the default); each in a submission of its own; made by the first thread alone; or as the default, but while the card hasn't done the
/// last submission of ours what is ready waits (for comparing: `apart batch|all|one|hold` in a list of steps). On 2026-12-22 several
/// recordings in one submission seemed to make the card itself slower where nothing else drew (a test run); measured again in turns of
/// ten seconds on the 23rd (a test run) they didn't, and frames came 0.57 ms sooner (the median of six rounds, quicker in five).
pub const APART_ALL: u8 = 0;
pub const APART_ONE: u8 = 1;
pub const APART_BATCH: u8 = 2;
pub const APART_HOLD: u8 = 3;
/// None goes there: all on the main queue.
pub const APART_NONE: u8 = 4;

/// A frame on the card by its parts (`Card::parted`): from when to when the card was at it, by its own clock, and for how long at each part (milliseconds), in order.
pub struct Parts {
    pub frame: u64,
    pub begun: u64,
    pub ended: u64,
    pub each: Vec<(f64, String)>,
}
/// Opens the card; from now on lists are drawn.
pub fn open(g: &'static Gpu, l: &Layout, helpers: usize) -> Result<&'static Card, String> {
    let leak = |b: Buffer| -> &'static Buffer { Box::leak(Box::new(b)) };
    let zeros: &'static Piece = Box::leak(Box::new(Piece { from: 0, to: 0, buffer: g.buffer(64 << 10)?, twin: true }));
    let counters = leak(g.buffer(64 << 10)?);
    let quads = leak(g.buffer(QUADS as u64 * 24)?);
    let from = g.staging_buffer(quads.size)?;
    for q in 0..QUADS {
        for (i, c) in [0, 1, 2, 0, 2, 3].into_iter().enumerate() {
            // SAFETY: mapped, and large enough.
            unsafe { (from.ptr() as *mut u32).add((q * 6) as usize + i).write(q * 4 + c) };
        }
    }
    let mut c = g.commands()?;
    c.fill_buffer(&zeros.buffer, 0, zeros.buffer.size, 0);
    c.fill_buffer(counters, 0, counters.size, 0);
    c.copy_buffer(&from, 0, quads, 0, quads.size);
    c.buffers(gpu::Access::CopyTo, gpu::Access::All);
    let opening = g.submit(vec![c.finish()], &[], None)?;
    let images = Images::new(g, l.targets, l.looped, l.side);
    let both: &'static Piece = {
        let b = g.upload_buffer(l.both as u64)?;
        let at = b.ptr() as usize;
        Box::leak(Box::new(Piece { from: at, to: at + l.both, buffer: b, twin: false }))
    };
    // The records of draws and runs and the constants copied for them: written only by the processor, once, and read only by the card,
    // by every one of its programs at work. In memory the card has itself and the processor writes directly where there is some (it
    // is read across the bus otherwise, again and again: on 2026-12-22 a quarter of the busy city's frame went into waiting for it).
    // Where there is none (many PCs have a window of 256 MB for all programs together), a queue of the card's that does nothing else copies it over. (`IFL_RECORDS=card|copied|near`, to compare.)
    let (records, near): (&'static Piece, Option<&'static Piece>) = {
        let b = g.upload_buffer(RECORDS_ROOM as u64)?;
        let wish = std::env::var("IFL_RECORDS").unwrap_or_default();
        let place = |b: &Buffer| if b.direct() { "in the card's memory" } else { "in the processor's memory, read across the bus" };
        let piece = |at: usize, buffer: Buffer| -> &'static Piece { Box::leak(Box::new(Piece { from: at, to: at + RECORDS_ROOM, buffer, twin: false })) };
        let copied = (g.copies_apart() && wish != "card" && wish != "near" && (!b.direct() || wish == "copied")).then(|| g.copied_buffers(RECORDS_ROOM as u64).inspect_err(|e| gpu::say(1, &format!("records of draws can't be copied over: {e}"))).ok()).flatten();
        gpu::say(0, &format!("records of draws: {} MiB {}; what both write: {} MiB {}", RECORDS_ROOM >> 20, if copied.is_some() { "in the card's memory, copied over beside drawing" } else { place(&b) }, both.buffer.size >> 20, place(&both.buffer)));
        match copied {
            Some((from, to)) => {
                let at = from.ptr() as usize;
                (piece(at, to), Some(piece(at, from)))
            }
            None => (piece(b.ptr() as usize, b), None),
        }
    };
    let read = |size: usize| -> Result<&'static Piece, String> {
        let b = g.readback_buffer(size as u64)?;
        let at = b.ptr() as usize;
        Ok(Box::leak(Box::new(Piece { from: at, to: at + size, buffer: b, twin: false })))
    };
    let (answers, hits) = (read(ANSWERS)?, read(HITS)?);
    let shared: Vec<_> = l.shared.iter().copied().chain([both, records, answers, hits].map(|p| (p.from, p.to))).collect();
    let a = zeros.buffer.address;
    let k: &'static Card = Box::leak(Box::new(Card {
        g,
        programs: Programs::new(g, helpers, Some(&l.programs), l.moves, l.numbers, l.known.clone()),
        beside: Mutex::default(),
        space: Space::new(g, &shared, l.own, l.taken, l.side)?,
        side: l.side,
        images,
        work: Work::default(),
        ahead: Default::default(),
        head: [a as u32, (a >> 32) as u32, g.table_size() - 1, 0],
        uniform_align: g.caps.uniform_align as usize,
        both: both.from,
        far: both.buffer.direct().then_some((both.from, both.to - both.from)),
        numbers_there: (0..l.both.div_ceil(256)).map(|_| AtomicU32::new(0)).collect(),
        records,
        near,
        records_near: AtomicBool::new(false),
        due: Mutex::default(),
        answers,
        hits,
        records_next: std::sync::atomic::AtomicUsize::new(0),
        records_on: AtomicBool::new(true),
        carry_on: AtomicBool::new(std::env::var_os("IFL_NO_CARRY").is_none()),
        one_maker: AtomicBool::new(std::env::var_os("IFL_ONE_MAKER").is_some()),
        card_marks: AtomicBool::new(std::env::var_os("IFL_THREAD_MARKS").is_none()),
        more_frames: l.frames,
        zeros,
        counters,
        quads,
        counted: leak(g.buffer(256 << 10)?),
        counted_next: AtomicU64::new(0),
        own: Own::new(g)?,
        samplers: RwLock::default(),
        samplers_gone: AtomicU64::new(0),
        lod_bias: std::sync::atomic::AtomicU32::new(0),
        anisotropy: std::sync::atomic::AtomicU32::new(1),
        strange: Mutex::default(),
        jobs: Mutex::default(),
        more: Condvar::new(),
        crew: crew::Crew::new("card's helper", makers() - 1),
        apart_ran: Mutex::default(),
        apart_jobs: Mutex::default(),
        apart_more: Condvar::new(),
        apart_handed: AtomicU64::new(0),
        apart_marked: AtomicU64::new(0),
        apart_over: AtomicU64::new(0),
        apart_watched: Mutex::default(),
        apart_watch: Condvar::new(),
        apart_going: RwLock::default(),
        apart_mode: std::sync::atomic::AtomicU8::new(match std::env::var("IFL_APART").as_deref() { Ok("one") => APART_ONE, Ok("none") => APART_NONE, Ok("all") => APART_ALL, Ok("hold") => APART_HOLD, _ => APART_BATCH }),
        apart_sent: Mutex::new(0),
        apart_sent_now: Condvar::new(),
        apart_turns: Mutex::new(Turns { next: 1, ready: std::collections::BTreeMap::new(), submitting: false }),
        main_handed: AtomicU64::new(0),
        opening,
        handing: Mutex::new(()),
        main_sent: Mutex::default(),
        main_sent_now: Condvar::new(),
        main_done: AtomicU64::new(0),
        empty: Mutex::default(),
        watched: Mutex::default(),
        watch: Condvar::new(),
        frames: Mutex::new(0),
        last_draws: std::sync::atomic::AtomicU32::new(0),
        frame_done: Condvar::new(),
        counts: Mutex::default(),
        worked: Default::default(),
        passed: Mutex::default(),
        given: Default::default(),
        time: l.time,
        skip: Mutex::default(),
        bare: std::sync::atomic::AtomicU8::new(0),
        look: Mutex::default(),
        look_points: Mutex::default(),
        picked: Mutex::default(),
        trail: AtomicBool::new(false),
        parted: std::sync::atomic::AtomicU8::new(0),
        split: Default::default(),
        parts: Default::default(),
        calibration: Mutex::new((0, 0, 0)),
        lost: l.lost,
        own_folder: l.folder.clone(),
        tracing: AtomicBool::new(false),
        apart_trace: Mutex::new(None),
        window: Mutex::default(),
        eye: Mutex::default(),
        between_on: AtomicBool::new(false),
        late: std::sync::atomic::AtomicU32::new(0),
        take_all: AtomicBool::new(false),
        bench: Mutex::default(),
        names_all: AtomicBool::new(false),
        follow: Mutex::default(),
        histories: Mutex::default(),
        written: picture::Writer::default(),
        rays_on: AtomicBool::new(false),
        rays: Mutex::new(None),
        casts: Mutex::new(None),
        instead_on: AtomicBool::new(false),
        instead: Mutex::default(),
        instead_next: Mutex::default(),
        moves: Mutex::default(), blocks: Default::default(), blurred: Default::default(),
        going: Mutex::default(),
        ending: AtomicBool::new(false),
    }));
    k.space.add(both);
    k.space.add(records);
    k.space.add(answers);
    k.space.add(hits);
    g.when_lost(|| {
        if let Some(k) = card() {
            // (Before anything else: what is being compiled right now had no part in it, and would be left out for good after a second time. 0.1.0 did that. After another port of the author's.)
            k.g.ended();
            (k.lost)()
        }
    });
    let start = |name: &str, f: fn(&'static Card)| std::thread::Builder::new().name(name.into()).stack_size(16 << 20).spawn(move || f(k)).map(|_| ()).map_err(|e| e.to_string());
    // (The game waits for the frames made here and for their marks: these come first, as the game's own threads do.)
    start("card", |k| {
        sys::thread::set_rank(sys::thread::Rank::First);
        sys::cores::mine(sys::cores::Side::Beside);
        k.player()
    })?;
    start("card's marks", |k| {
        sys::thread::set_rank(sys::thread::Rank::First);
        sys::cores::mine(sys::cores::Side::Beside);
        k.watcher(gpu::Lane::Main)
    })?;
    gpu::say(0, &format!("big frames made on {} threads", makers()));
    if g.has_apart() {
        // (The game's main thread waits for this work within its frame: these come first.)
        for i in 0..apart_makers() {
            start(&format!("card apart {i}"), |k| {
                sys::thread::set_rank(sys::thread::Rank::First);
                sys::cores::mine(sys::cores::Side::Beside);
                k.apart()
            })?;
        }
        start("card's marks apart", |k| {
            sys::thread::set_rank(sys::thread::Rank::First);
            sys::cores::mine(sys::cores::Side::Beside);
            k.watcher(gpu::Lane::Apart)
        })?;
    }
    for i in 0..2 {
        start(&format!("textures {i}"), |k| {
            sys::cores::mine(sys::cores::Side::Away);
            k.ahead.run(k)
        })?;
    }
    CARD.set(k).map_err(|_| "the card is open already")?;
    Ok(k)
}

/// Microseconds on the steady clock.
fn us(ticks: u64) -> u64 {
    (ticks as u128 * 1_000_000 / sys::time::per_second() as u128) as u64
}

/// What the processor can read now of the places a step's text names as `peek <address> <words>` (for development).
fn peek(text: &str) -> String {
    let mut out = String::new();
    for p in text.split("peek ").skip(1) {
        let mut w = p.split_whitespace();
        let (Some(a), Some(n)) = (w.next().and_then(|a| usize::from_str_radix(a.trim_start_matches("0x"), 16).ok()), w.next().and_then(|n| n.parse::<usize>().ok())) else { continue };
        // SAFETY: the port's own words about the game's memory.
        let l: Vec<u32> = (0..n).map(|i| unsafe { (a as *const u32).add(i).read_unaligned() }).collect();
        out += &format!("\n      at {a:#x}: {l:x?} {:?}", l.iter().map(|w| f32::from_bits(*w)).collect::<Vec<_>>());
    }
    out
}

impl Card {
    /// Says once that something isn't as expected.
    pub(crate) fn strange(&self, at: usize, what: &str) {
        let mut l = self.strange.lock();
        if l.len() < 200 && l.insert((at >> 16, what.to_string())) {
            gpu::say(1, &format!("{what} at {at:#x} isn't known to the card"));
        }
    }
    /// How surfaces are read from now on: by how many levels' share finer (for a scene drawn smaller than shown), with how many looks along their slant at least.
    pub fn read_surfaces(&self, bias: Option<f32>, anisotropy: Option<u32>) {
        use std::sync::atomic::Ordering::Relaxed;
        // (In sixteenths: a window pulled to all sizes doesn't ask for new samplers each time.)
        bias.into_iter().for_each(|b| self.lod_bias.store(((b * 16.0).round() / 16.0).to_bits(), Relaxed));
        anisotropy.into_iter().for_each(|a| self.anisotropy.store(a, Relaxed));
        // (Found again by what they are then; the device keeps those it has made.)
        self.samplers.write().clear();
        self.samplers_gone.fetch_add(1, std::sync::atomic::Ordering::Release);
    }
    /// The number of a sampler, with its wish to have sRGB's curve taken off.
    #[inline]
    pub fn sampler(&self, w: &[u32; 4]) -> u32 {
        thread_local! {
            static SAMPLERS: std::cell::UnsafeCell<quick::Lately<[u32; 4], u32, 64>> = const { std::cell::UnsafeCell::new(quick::Lately::new()) };
        }
        // SAFETY: this thread's own, and nothing called here comes back to it.
        SAMPLERS.with(|l| unsafe { (*l.get()).get(w, self.samplers_gone.load(std::sync::atomic::Ordering::Acquire), || Some(self.sampler_numbered(w))) }).unwrap_or(0)
    }
    fn sampler_numbered(&self, w: &[u32; 4]) -> u32 {
        if let Some(n) = self.samplers.read().get(w) {
            return *n;
        }
        let mut d = formats::sampler(w);
        // (The player may want surfaces sharper that are seen at a slant: what repeats and has levels to go through smoothly.)
        let linear = gpu::Filter::Linear;
        if d.compare.is_none() && (d.min, d.mip) == (linear, linear) && d.wrap[..2].iter().all(|w| matches!(w, gpu::Wrap::Repeat | gpu::Wrap::Mirror)) {
            let least = (self.anisotropy.load(std::sync::atomic::Ordering::Relaxed) as u8).min(self.g.caps.anisotropy as u8);
            d.anisotropy = d.anisotropy.max(least);
        }
        // (Where the scene is drawn smaller than shown, surfaces keep the detail they have at the size shown: those are the ones read with several
        // looks along their slant.)
        // (Not where a program says the level itself: that one is another sampler.)
        let number = |d: &gpu::SamplerDesc| {
            self.g.sampler(d).unwrap_or_else(|e| {
                gpu::say(2, &e);
                0
            })
        };
        let plain = number(&d);
        if d.anisotropy > 1 {
            d.bias = (f32::from_bits(d.bias) + f32::from_bits(self.lod_bias.load(std::sync::atomic::Ordering::Relaxed))).to_bits();
        }
        let n = plain | number(&d) << shaders::SAMPLER_BITS | if w[0] & 1 << 20 != 0 { shaders::DEGAMMA } else { 0 };
        self.samplers.write().insert(*w, n);
        n
    }

    /// Memory for a list's next things.
    pub fn empty(&self) -> Made {
        self.empty.lock().pop().unwrap_or_default()
    }
    /// Lists that are done with, and those beside them, for others to be written into.
    fn give_back(&self, lists: impl Iterator<Item = Made>) {
        let mut l = self.empty.lock();
        for mut m in lists {
            l.append(&mut m.later);
            // (Contexts nobody wrote into go along as lists that never were any: they didn't come from here. Kept, they were hundreds more in every frame, and as the last ones are taken first, each
            // list got its memory anew: a megabyte or more a frame, 6 GB in a minute at worst. 2026-12-26, a few hours long.)
            if m.ops.capacity() > 0 {
                l.push(m);
            }
        }
    }
    /// What the runs and copies of these lists touch, where that may meet what waits. None: nothing waits.
    fn needs(&self, lists: &[Made]) -> Option<work::Needs> {
        use gnm::record::{Op, Place};
        /// (Some programs are given descriptions of all there is: nobody knows what they read.)
        const WHOLE: u64 = 64 << 20;
        // (Looked up before what waits is: memory the card has never had is sent for it now.)
        let mut copied = Vec::new();
        for op in lists.iter().flat_map(|m| &m.ops) {
            let l = match *op {
                Op::Copy { to, from, size } => [Some((to, size)), Some((from, size))],
                Op::Fill { to, size, .. } => [Some((to, size)), None],
                Op::Collect { table, n, .. } => {
                    copied.extend(self.address(table).map(|t| (t, t + n as u64 * 8)));
                    continue;
                }
                Op::Gather { table, parts, to, places, words } => {
                    copied.extend(self.gathers(table, parts, to, places, words).iter().map(|x| (x.from, x.to)));
                    continue;
                }
                _ => continue,
            };
            for (p, size) in l.into_iter().flatten() {
                if let Place::Memory(a) = p
                    && let Some(x) = self.space.find(a, &self.work)
                {
                    copied.push((x.card(a), x.card(a) + size as u64));
                }
            }
        }
        let waits = self.work.waits()?;
        let mut n = work::Needs::default();
        let mut whole = false;
        let mut touched = |from: u64, to: u64| {
            whole |= to - from >= WHOLE;
            if waits.meet(from, to) {
                n.bytes.push((from, to));
            }
        };
        copied.into_iter().for_each(|x| touched(x.0, x.1));
        for m in lists.iter().flat_map(Made::all) {
            if waits.images {
                n.images.extend(m.images.iter().map(|i| i.held.image as *const gpu::Image as usize));
            }
            m.buffers.iter().for_each(|b| touched(b.from, b.to));
            for u in &m.uniforms {
                let a = u.piece.buffer.address + u.at;
                touched(a, a + u.size);
            }
            for r in &m.runs {
                if let list::Groups::Indirect(p, at) = r.groups {
                    touched(p.buffer.address + at, p.buffer.address + at + 12);
                }
            }
        }
        if whole {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| gpu::say(1, "a list apart may reach for any memory: all that waits goes with it"));
        }
        n.all = whole || self.take_all.load(std::sync::atomic::Ordering::Relaxed);
        Some(n)
    }
    /// For development: whether every record a draw or run of these lists is given was written, and whether each address in it is one the card knows (`IFL_ROWS=check`). Read from where the card reads it.
    fn check_addresses(&self, lists: &[Made]) {
        use shaders::slots::Kind;
        use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
        static TOLD: AtomicU32 = AtomicU32::new(0);
        static LOOKED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
        let mut written: Vec<(usize, usize)> = lists.iter().flat_map(Made::all).flat_map(|m| &m.records).map(|r| (r.to, r.to + r.used)).collect();
        written.sort_unstable();
        let mut known: Vec<(u64, u64)> = self.space.all().into_iter().map(|p| (p.buffer.address, p.buffer.address + p.buffer.size)).collect();
        known.extend([&self.counters, &self.zeros.buffer, &self.records.buffer].map(|b| (b.address, b.address + b.size)));
        known.sort_unstable();
        fn within<T: Copy + PartialOrd>(l: &[(T, T)], a: T, b: T) -> bool {
            l.partition_point(|x| x.0 <= a).checked_sub(1).is_some_and(|i| b <= l[i].1)
        }
        let (mut sets, mut largest) = (0, 0);
        for (i, m) in lists.iter().flat_map(Made::all).enumerate() {
            largest = m.records.iter().map(|r| r.bytes.len()).fold(largest, usize::max);
            for (n, s) in m.sets.iter().enumerate() {
                let (Some(p), Some(u)) = (s.program, m.uniforms.get(s.uniforms.0 as usize)) else { continue };
                let Some(x) = self.programs.translated(p) else { continue };
                sets += 1;
                let (at, words) = (u.piece.from + u.at as usize, u.size as usize / 4);
                if !within(&written, at, at + words * 4) && TOLD.fetch_add(1, Relaxed) < 60 {
                    gpu::say(2, &format!("list {i} of {}, set {n} of {}, {} ({:?}): its record at {at:#x} ({words} words) was never written; frame {}", lists.len(), m.sets.len(), p.name, p.source.stage, RECORDS.frame()));
                }
                // SAFETY: the frame's records, as large.
                let w = |k: usize| unsafe { (at as *const u32).add(k).read_volatile() };
                for e in x.record.iter().filter(|e| matches!(e.kind, Kind::Buffer | Kind::WrittenBuffer | Kind::Constants | Kind::Vertices)) {
                    let (lo, hi) = (w(e.at as usize), w(e.at as usize + 1));
                    let a = lo as u64 | (hi as u64 & 0xffff) << 32;
                    if a == 0 || within(&known, a, a + 1) {
                        continue;
                    }
                    let n_told = TOLD.fetch_add(1, Relaxed);
                    if n_told < 60 {
                        let all: Vec<String> = (0..words.min(64)).map(|k| format!("{:08x}", w(k))).collect();
                        gpu::say(2, &format!("list {i} of {}, set {n} of {}, {} ({:?}): {:?} {} at word {} says {a:#x}, which is nowhere; the record at {at:#x}: {}", lists.len(), m.sets.len(), p.name, p.source.stage, e.kind, e.slot, e.at, all.join(" ")));
                    }
                    // (Nothing at all instead: the card would be lost.)
                    let none = [self.head[0], self.head[1] | hi & 0x3FFF_0000, 0];
                    // SAFETY: as above.
                    none.iter().enumerate().for_each(|(k, v)| unsafe { (at as *mut u32).add(e.at as usize + k).write_volatile(*v) });
                }
            }
        }
        let c = LOOKED[0].fetch_add(1, Relaxed) + 1;
        let all = LOOKED[1].fetch_add(sets, Relaxed) + sets;
        LOOKED[2].fetch_max(largest as u64, Relaxed);
        if c.is_multiple_of(2000) {
            gpu::say(0, &format!("{c} hand-overs with {all} sets looked at, {} of them wrong; the largest stretch {} KB", TOLD.load(Relaxed), LOOKED[2].load(Relaxed) >> 10));
        }
    }
    /// What goes along with these lists, copied from the game's memory into the frame's records, where their draws and runs look for it: as the game left it for the
    /// card, which it keeps as it is until the card says it is done. (Until 2026-12-24 the game's own threads did that as they handed a list over: 1.8 MB a frame.)
    fn bring_along(&self, lists: &[Made], together: bool) {
        /// Bytes for which it pays to wake the helpers, and how many pieces a thread takes at once.
        const BIG: usize = 128 << 10;
        const AT_ONCE: usize = 64;
        if again::ROWS_CHECKED.load(std::sync::atomic::Ordering::Relaxed) {
            check_apart(lists);
        }
        // (The records first: what is carried stands apart from them.)
        let records: Vec<&list::Stretch> = lists.iter().flat_map(Made::all).flat_map(|l| &l.records).collect();
        // SAFETY: new memory of the frame's records, taken for as many bytes; only written here.
        let write = |r: &list::Stretch| unsafe { std::ptr::copy_nonoverlapping(r.bytes.as_ptr(), r.to as *mut u8, r.used) };
        if together && records.iter().map(|r| r.used).sum::<usize>() >= BIG {
            let parts: Vec<_> = records.chunks(4).collect();
            self.crew.run(parts.len(), &|i| parts[i].iter().for_each(|r| write(r)));
        } else {
            records.iter().for_each(|r| write(r));
        }
        if again::ROWS_CHECKED.load(std::sync::atomic::Ordering::Relaxed) {
            self.check_addresses(lists);
        }
        let all: Vec<&(usize, usize, usize, bool)> = lists.iter().flat_map(Made::all).flat_map(|l| &l.carried).collect();
        let one = |l: &[&(usize, usize, usize, bool)]| {
            for &&(from, to, n, sure) in l {
                // (Bytes a program of the card's writes are never carried once that is known; were a copy made of them before, here it shows. People's bones may lie where a counter lay in some
                // frame before.)
                if !sure && self.space.card_wrote(from, from + n) {
                    static TOLD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                    if TOLD.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 20 {
                        gpu::say(2, &format!("bytes carried along with draws that a program writes: {from:#x}, {n} bytes"));
                    }
                }
                // SAFETY: the game's memory that draws read, as long as they say; new memory of the frame's records, as large.
                unsafe { std::ptr::copy_nonoverlapping(from as *const u8, to as *mut u8, n) };
            }
        };
        if together && all.iter().map(|x| x.2).sum::<usize>() >= BIG {
            let parts: Vec<_> = all.chunks(AT_ONCE).collect();
            self.crew.run(parts.len(), &|i| one(parts[i]));
        } else {
            one(&all);
        }
    }
    /// The processor wrote a number into what both write, 8 bytes behind a round place, that draws will take from there as constants. Kept here as well: there it can only be read again across the bus.
    pub fn wrote_number(&self, at: usize, number: u32) {
        if at % 256 == 8
            && let Some(n) = self.numbers_there.get(at.wrapping_sub(self.both) / 256)
        {
            n.store(number.wrapping_add(1), std::sync::atomic::Ordering::Relaxed);
        }
    }
    #[inline]
    pub(crate) fn number_there(&self, at: usize) -> Option<u32> {
        let n = if at % 256 == 8 { self.numbers_there.get(at.wrapping_sub(self.both) / 256)?.load(std::sync::atomic::Ordering::Relaxed) } else { 0 };
        n.checked_sub(1)
    }
    /// The memory of records as the card reads it.
    #[inline]
    pub(crate) fn records_now(&self) -> &'static Piece {
        match self.near {
            Some(n) if self.records_near.load(std::sync::atomic::Ordering::Relaxed) => n,
            _ => self.records,
        }
    }
    /// For comparing: whether the card reads the records where the processor writes them, though they are copied over. False: nobody copies here.
    pub fn read_near(&self, on: bool) -> bool {
        let Some(n) = self.near else { return false };
        self.records_near.store(on, std::sync::atomic::Ordering::Relaxed);
        self.space.add(if on { n } else { self.records });
        true
    }
    /// For the log: how many frames drew flat particles since this was last asked, how many of them by blocks of points, what that takes the card lately, and the look for outlines (milliseconds).
    pub fn smoke(&self) -> (u32, u32, f64, f64) {
        let [all, by] = blocks::DRAWN.each_ref().map(|n| n.swap(0, std::sync::atomic::Ordering::Relaxed));
        let (drawn, looked) = self.blocks.costs.lock().now();
        (all, by, drawn, looked)
    }
    /// Whether what is read again and again of a frame's records lies in the card's own memory.
    pub(crate) fn records_at_hand(&self) -> bool {
        self.near.is_some() || self.records.buffer.direct()
    }
    /// Stretches of the records' memory, as far as they lie in it and are copied over from there.
    pub(crate) fn to_copy(&self, l: impl Iterator<Item = (usize, usize)>) -> Vec<(u64, u64)> {
        let Some(n) = self.near else { return Vec::new() };
        l.filter(|x| x.0 >= n.from && x.1 <= n.to).map(|x| ((x.0 - n.from) as u64, (x.1 - n.from) as u64)).collect()
    }
    /// All that these lists have there.
    fn written_for(&self, lists: &[Made]) -> Vec<(u64, u64)> {
        if self.near.is_none() {
            return Vec::new();
        }
        let of = |l: &Made| l.records.iter().map(|r| (r.to, r.to + r.used)).chain(l.carried.iter().map(|c| (c.1, c.1 + c.2))).collect::<Vec<_>>();
        self.to_copy(lists.iter().flat_map(Made::all).flat_map(of))
    }
    /// Something was written there for drawing's queue: it goes over with what is due next.
    pub(crate) fn is_due(&self, from: usize, to: usize) {
        if self.near.is_some() {
            let l = self.to_copy(std::iter::once((from, to)));
            self.due.lock().extend(l);
        }
    }
    /// What was written for drawing's queue goes over to the card, before what reads it goes there. False: it can't (it is still due then), and none of that may go.
    pub(crate) fn send_due(&'static self) -> bool {
        let Some(n) = self.near else { return true };
        let mut l = std::mem::take(&mut *self.due.lock());
        if l.is_empty() {
            return true;
        }
        gpu::joined_stretches(&mut l, 1 << 10);
        if let Err(e) = self.g.copy_beside(&n.buffer, &self.records.buffer, &l) {
            gpu::say(2, &e);
            // (Drawing's own queue then.)
            let went = self.copies_first(gpu::Lane::Main, &l).is_some_and(|c| !gpu::broken(std::slice::from_ref(&c)) && self.g.submit(vec![c], &[], None).inspect_err(|e| gpu::say(2, e)).is_ok());
            if !went {
                self.due.lock().extend(l);
            }
            return went;
        }
        true
    }
    /// A recording that does so, for what comes behind it on that queue.
    fn copies_first(&'static self, lane: gpu::Lane, l: &[(u64, u64)]) -> Option<gpu::Submission> {
        let n = self.near?;
        let mut c = self.g.commands_on(lane).inspect_err(|e| gpu::say(2, e)).ok()?;
        c.copy_places(&n.buffer, l.iter().map(|x| (&self.records.buffer, x.0, x.0, x.1 - x.0)));
        c.buffers(gpu::Access::CopyTo, gpu::Access::All);
        c.barriers();
        Some(c.finish())
    }
    /// What bringing things together touches (`Op::Gather`).
    pub(crate) fn gathers(&self, table: usize, parts: u32, to: [usize; 2], places: u32, words: [u32; 2]) -> Vec<BufferUse> {
        let one = |from: u64, n: u64, writes: bool| BufferUse { from, to: from + n, writes, loose: false, stride: 0 };
        let size = |things: u32, k: usize| things as u64 * words[k] as u64 * 4;
        let mut l: Vec<BufferUse> = (0..2).filter_map(|k| Some(one(self.address(to[k])?, size(places, k), true))).collect();
        l.extend(self.address(table).map(|t| one(t, (gnm::record::lots_at(words) + parts as usize * size_of::<gnm::record::Lot>()) as u64, false)));
        for x in gnm::record::lots(table, parts, words) {
            l.extend([one(x.longer, size(x.most, 0), false), one(x.shorter, size(x.most, 1), false), one(x.count, 4, false)]);
        }
        l
    }
    /// Lists to be drawn, after all before them. A frame takes what waits to be sent to the card as it is handed over, a list apart what it needs of that: what
    /// the game wrote before is seen by it, and by all handed over later, on either queue.
    pub fn hand_over(&self, lists: Vec<Made>, frame: Option<Frame>) {
        let (draws, layered) = (lists.iter().map(|l| l.draws.len() as u32).sum(), lists.iter().any(|l| l.layered));
        self.hand_over_known(lists, frame, draws, layered);
    }
    /// The same for whoever knows how many draws there are and whether textures are put together.
    pub fn hand_over_known(&self, lists: Vec<Made>, frame: Option<Frame>, draws: u32, layered: bool) {
        use std::sync::atomic::Ordering::Relaxed;
        let (handed, ticks) = (std::time::Instant::now(), sys::time::ticks());
        let _one_at_a_time = self.handing.lock();
        if frame.is_none() && self.g.has_apart() && self.apart_mode.load(Relaxed) != APART_NONE {
            let _s = sys::spans::span("hands apart over", 0);
            let needs = self.needs(&lists);
            let mut q = self.apart_jobs.lock();
            if let Some(taken) = self.work.take_apart(self.main_done.load(Relaxed), self.g.apart_compute_only(), needs) {
                let n = self.apart_handed.fetch_add(1, Relaxed) + 1;
                if let (true, bytes) = taken.0.has() {
                    let mut c = self.counts.lock();
                    c.apart_took = (c.apart_took.0 + 1, c.apart_took.1 + bytes);
                }
                self.trace(|| format!("h {n} {} {} {}", us(ticks), lists.iter().map(|l| l.ops.len()).sum::<usize>(), std::thread::current().name().unwrap_or("?")));
                // (Its `apart_before`: how many lists of the main queue were handed over before it.)
                q.push_back(Job { lists, frame, handed, ticks, apart_before: self.main_handed.load(Relaxed), follows: self.apart_over.load(Relaxed), taken: Some(taken), id: n });
                drop(q);
                if self.apart_mode.load(Relaxed) == APART_ONE {
                    self.apart_more.notify_all();
                } else {
                    self.apart_more.notify_one();
                }
                return;
            }
        }
        if let Some(f) = &frame {
            self.last_draws.store(draws, Relaxed);
            self.trace(|| format!("f {} {}", f.number, us(ticks)));
        }
        // Pictures that textures are put together from, and into, are settled now, as those of draws are. (Until 2026-12-25 the thread that makes the commands looked them up. While the game loads,
        // the engine makes such a texture anew twice in quick succession, at the same place: a frame behind, the thread found the newer one, whose first steps come with the next list.)
        let mut lists = lists;
        for m in lists.iter_mut().filter(|m| layered && m.layered) {
            for op in &m.ops {
                if let gnm::record::Op::Layers { table, n } = *op {
                    // SAFETY: what `Context::layers` wrote, there until the card has done the frame.
                    let l = unsafe { std::slice::from_raw_parts(table as *const gnm::record::Piecework, n as usize) };
                    m.pieces.push((table, l.iter().map(|p| [&p.from, &p.to].map(|w| self.images.look(w, &self.work).held)).collect()));
                }
            }
        }
        let mut q = self.jobs.lock();
        let id = self.main_handed.fetch_add(1, Relaxed) + 1;
        let w = self.work.take_on_main(id);
        let apart_before = self.apart_handed.load(Relaxed);
        if frame.is_none() && self.g.has_apart() {
            self.apart_over.store(id, Relaxed);
        }
        q.push_back(Job { lists, frame, handed, ticks, apart_before, follows: 0, taken: Some((w, Vec::new())), id });
        drop(q);
        self.more.notify_one();
    }
    /// A line for the trace of the lists apart, where it is wanted.
    fn trace(&self, line: impl FnOnce() -> String) {
        if self.tracing.load(std::sync::atomic::Ordering::Relaxed) {
            use std::io::Write;
            let mut t = self.apart_trace.lock();
            if t.is_none() {
                *t = std::fs::File::create(self.own_folder.join("apart-trace.txt")).ok().map(std::io::BufWriter::new);
            }
            if let Some(f) = &mut *t {
                let _ = writeln!(f, "{}", line());
            }
        }
    }
    /// Ends the trace (written out).
    pub fn trace_off(&self) {
        use std::io::Write;
        self.tracing.store(false, std::sync::atomic::Ordering::Relaxed);
        if let Some(f) = &mut *self.apart_trace.lock() {
            let _ = f.flush();
        }
    }
    /// The next frame's draws with a program are looked at.
    pub fn look_at(&self, l: LookAt) {
        *self.look_points.lock() = l.points.clone();
        *self.look.lock() = Some(l);
    }
    /// Whether a frame is drawn.
    pub fn drawn(&self, frame: u64) -> bool {
        *self.frames.lock() >= frame
    }
    /// When a frame, one of the last few, was given to the card (0: not yet).
    pub fn given(&self, frame: u64) -> u64 {
        self.given[frame as usize % 8].load(std::sync::atomic::Ordering::Relaxed)
    }
    /// Waits until a frame is drawn. False: the card doesn't answer: for 15 s it finished nothing at all, and nobody waited for the driver to make a draw's program or pipeline (some take that longer than
    /// 15 s where the card lacks what makes them short and the processor is busy). Until 2026-12-26 it had 15 s for the whole frame, and a card with more to hold than it has room for, or a driver at
    /// work, ended the game as if it were lost (a test run). Five minutes are too long for a frame all the same.
    pub fn wait_for(&self, frame: u64) -> bool {
        use std::time::{Duration, Instant};
        let done = || (self.g.finished(), self.g.finished_on(gpu::Lane::Apart));
        let (from, mut quiet, mut seen) = (Instant::now(), Instant::now(), (u64::MAX, u64::MAX));
        let mut f = self.frames.lock();
        while *f < frame {
            if !self.frame_done.wait_for(&mut f, Duration::from_secs(1)).timed_out() {
                continue;
            }
            let now = done();
            if (now != seen || self.programs.are_waited_for()) && from.elapsed().as_secs() < 300 {
                (quiet, seen) = (Instant::now(), now);
            }
            if quiet.elapsed().as_secs() >= 15 {
                return false;
            }
        }
        true
    }

    /// Waits until all that was handed over is through, the pictures after a frame too: for changes nothing on its way may see. False: it takes too long.
    pub fn all_through(&self) -> bool {
        use std::sync::atomic::Ordering::Relaxed;
        let (until, handed) = (std::time::Instant::now() + std::time::Duration::from_secs(5), self.main_handed.load(Relaxed));
        while self.main_done.load(Relaxed) < handed {
            if std::time::Instant::now() > until {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        // (The pictures after a frame are the same job's, which holds this until it is at its end.)
        drop(self.going.lock());
        true
    }
    /// For development: what the card has where the game has these bytes, read back from the copy it works with (None: it has no copy there, or it can't be read).
    pub fn copy_there(&self, at: usize, bytes: usize) -> Option<Vec<u8>> {
        let p = self.space.all().into_iter().find(|p| p.twin && p.from <= at && at + bytes <= p.to)?;
        let b = self.g.readback_buffer(bytes as u64).ok()?;
        let mut c = self.g.commands().ok()?;
        c.buffers(gpu::Access::All, gpu::Access::CopyFrom);
        c.barriers();
        c.copy_buffer(&p.buffer, (at - p.from) as u64, &b, 0, bytes as u64);
        let n = self.g.submit(vec![c.finish()], &[], None).ok()?;
        // SAFETY: mapped, as large, and the card is done with it.
        self.g.wait(n).then(|| unsafe { std::slice::from_raw_parts(b.ptr(), bytes) }.to_vec())
    }
    /// For development: the first level of a layer of each picture made of the texture that begins there, as the card has it: its size, its format, its rows (or blocks).
    pub fn layer(&self, at: usize, layer: u32) -> Vec<([u32; 2], gpu::Format, Vec<u8>)> {
        let mut out = Vec::new();
        for h in self.images.over(at, at + 1) {
            let d = h.image.desc;
            if h.from != at || layer >= d.layers {
                continue;
            }
            let blocks = if d.format.is_block() { (d.width.div_ceil(4), d.height.div_ceil(4)) } else { (d.width, d.height) };
            let bytes = blocks.0 as usize * blocks.1 as usize * d.format.bytes() as usize;
            let one = || -> Result<Vec<u8>, String> {
                let b = self.g.readback_buffer(bytes as u64)?;
                let mut c = self.g.commands()?;
                c.buffers(gpu::Access::All, gpu::Access::CopyFrom);
                c.barriers();
                c.copy_from_image(h.image, &gpu::Region { mip: 0, layer, layers: 1, offset: [0; 3], size: [d.width, d.height, 1] }, &b, 0, false);
                let n = self.g.submit(vec![c.finish()], &[], None)?;
                self.g.wait(n);
                // SAFETY: mapped, as large, and the card is done with it.
                Ok(unsafe { std::slice::from_raw_parts(b.ptr(), bytes) }.to_vec())
            };
            match one() {
                Ok(b) => out.push(([d.width, d.height], d.format, b)),
                Err(e) => gpu::say(1, &e),
            }
        }
        out
    }
    /// The bytes there are others now: nothing found there before holds.
    pub fn forget(&self, from: usize, to: usize) {
        self.programs.changed(from, to);
        self.work.check.forget(from, to);
        self.ahead.forget(from, to);
        self.images.forget(from, to, &self.work);
        if self.space.own(from) {
            self.space.forget(from, to);
        }
    }
    /// What lay there has left for good (`Space::leave`).
    pub fn left(&'static self, from: usize, to: usize) {
        self.forget(from, to);
        if self.space.own(from) {
            self.space.leave(from, to);
        }
    }
    /// Textures that lie there have other pixels now, all of them (a movie's next picture): they stay what they are.
    pub fn new_pixels(&self, from: usize, to: usize) {
        self.images.over(from, to).into_iter().for_each(|x| self.images.renew(x, &self.work, None));
    }
    /// The processor wrote there.
    pub fn wrote(&self, from: usize, to: usize) {
        if self.space.own(from) {
            self.space.wrote(from, to, &self.work);
        }
        self.images.over(from, to).into_iter().for_each(|x| self.images.renew(x, &self.work, None));
    }

    /// The program is about to end.
    pub(crate) fn ending(&self) -> bool {
        self.ending.load(std::sync::atomic::Ordering::Relaxed)
    }
    /// Before the program ends: the driver gets nothing more to do, finishes what it is at, and the card comes to rest. (A program that
    /// ends in the middle of all that leaves it to the system to clean up everything at once.) False: the driver is still at some program.
    pub fn close(&self) -> bool {
        let most = std::time::Duration::from_secs(3);
        self.ending.store(true, std::sync::atomic::Ordering::Relaxed);
        self.g.ended();
        let quiet = self.programs.stop(most);
        self.written.done(std::time::Duration::from_secs(10));
        match self.going.try_lock_for(most).zip(self.apart_going.try_write_for(most)) {
            Some(g) => {
                std::mem::forget(g);
                self.g.idle();
            }
            None => gpu::say(1, "the card's thread doesn't come to rest"),
        }
        if !quiet {
            gpu::say(1, "programs were still being made at the end");
        }
        quiet
    }

    fn player(&'static self) {
        let mut nows = [0u32; play::SLOTS];
        loop {
            let mut j = {
                let mut q = self.jobs.lock();
                loop {
                    match q.pop_front() {
                        Some(j) => break j,
                        None => self.more.wait(&mut q),
                    }
                }
            };
            let _going = self.going.lock();
            let _s = sys::spans::span("a frame's commands", j.id);
            self.bring_along(&j.lists, makers() > 1);
            // (On their way while the commands are made. Whether that can't be is seen by whoever sends those.)
            let l = self.written_for(&j.lists);
            self.due.lock().extend(l);
            self.send_due();
            if let Some(to) = j.frame.as_mut().and_then(|f| f.tell.take()) {
                match tell::frame(self, &j.lists, &to) {
                    Ok(()) => gpu::say(0, &format!("the frame is written down in {}", to.display())),
                    Err(e) => gpu::say(1, &format!("{}: {e}", to.display())),
                }
            }
            let t = std::time::Instant::now();
            // Big frames are made on several threads, each a stretch of the lists into a recording of its own, all submitted as one.
            // (Each begins with a full wait, so it follows all before it; frames whose steps' times are noted are made on one.)
            let ops: usize = j.lists.iter().map(|l| l.ops.len()).sum();
            let several = j.frame.as_ref().is_some_and(|f| f.steps.is_none()) && ops >= BIG && makers() > 1 && !self.one_maker.load(std::sync::atomic::Ordering::Relaxed) && !self.trail.load(std::sync::atomic::Ordering::Relaxed) && self.look.lock().is_none();
            let times = j.frame.as_ref().and_then(|_| self.g.query(gpu::Query::Time).zip(self.g.query(gpu::Query::Time)));
            // (What a step of the port's own finds in the frame, and where it comes.)
            let found = j.frame.as_ref().and_then(|f| self.instead_in(&j.lists, &f.notes)).map(|(f, k)| (f, Arc::new(k)));
            self.cast(j.frame.as_ref().map(|_| &j.lists[..]));
            let known = found.as_ref().map(|f| &f.1);
            let whole = j.frame.as_ref().is_some_and(|f| f.steps.is_none()) && !self.trail.load(std::sync::atomic::Ordering::Relaxed) && self.look.lock().is_none() && self.parted.load(std::sync::atomic::Ordering::Relaxed) == 0;
            if whole
                && self.between_on.load(std::sync::atomic::Ordering::Relaxed)
                && let Some(kept) = self.make_kept(&mut j, &mut nows, times, known)
            {
                self.counts.lock().making += t.elapsed().as_micros() as u32;
                self.play_with_pictures(j, kept, times, found.as_ref().map(|f| f.0.clone()));
                self.instead_changes(false);
                continue;
            }
            let made = if several { self.make_several(&mut j, &mut nows, times, known) } else { None };
            let (mut commands, cut, marks, counts, trail, pictures, asked) = match made {
                Some(m) => m,
                None => {
                    match Player::new(self, nows[0], gpu::Lane::Main, j.id, 0) {
                    // (Nothing of it can be recorded: it is submitted all the same, so that its marks are written, and what waits for it goes on.)
                    Err(e) => {
                        gpu::say(2, &e);
                        (vec![gpu::Submission::missing(self.g)], None, play::marks_of(&j.lists), Counts::default(), Vec::new(), Vec::new(), Vec::new())
                    }
                    Ok(mut p) => {
                    p.instead(known);
                    p.blurs(self.moves_in(&j.lists));
                    if let Some((a, _)) = times {
                        p.commands().note_time(a);
                    }
                    p.begins();
                    if let Some((w, _)) = j.taken.take() {
                        self.work.record(p.commands(), w);
                    }
                    for l in &j.lists {
                        p.play(l);
                    }
                    if let Some((_, b)) = times {
                        p.commands().note_time(b);
                    }
                    let mut pictures = Vec::new();
                    for (at, layer, file, bright, shrink) in j.frame.iter().flat_map(|f| &f.pictures) {
                        match self.images.at(*at) {
                            Some(h) => pictures.extend(Picture::ask(self.g, p.commands(), h, *layer).map(|x| (x, file.clone(), *bright, *shrink))),
                            None => gpu::say(1, &format!("no picture of {at:#x}: nothing was drawn there")),
                        }
                    }
                    let play::Played { parts, cut, now: n, marks, counts, trail, looked, asked, .. } = p.finish();
                    if !looked.is_empty() {
                        *self.look.lock() = None;
                    }
                    pictures.extend(looked);
                    nows[0] = n;
                    (parts.into_iter().map(|x| x.0).collect(), cut, marks, counts, trail, pictures, asked)
                    }
                    }
                }
            };
            // (What was written while they were made.)
            if !self.send_due() {
                commands.push(gpu::Submission::missing(self.g));
            }
            let mut marks = marks;
            marks.extend(play::owed(&commands, gpu::broken(&commands)));
            if let (Some(at), Some((f, _)), Some(frame)) = (cut, &found, &j.frame) {
                match self.instead_of(f, 0, frame) {
                    Ok(c) => commands.insert(at, c),
                    Err(e) => gpu::say(2, &e),
                }
            }
            self.count(&counts);
            if !self.wait_for_apart(j.apart_before) {
                continue;
            }
            let submitted = sys::time::ticks();
            let _s = sys::spans::span("submits", j.id);
            let tells = |at| if let (Some(f), Some(t)) = (&j.frame, TELLS.get()) { t(f.number, at) };
            tells(gpu::Mark::SubmitBegin);
            let r = self.g.submit_on(gpu::Lane::Main, commands, &[], None, j.apart_before);
            tells(gpu::Mark::SubmitEnd);
            drop(_s);
            {
                let mut c = self.counts.lock();
                c.making += t.elapsed().as_micros() as u32;
                if j.frame.is_none() {
                    c.apart += 1;
                    c.apart_making += t.elapsed().as_micros() as u64;
                }
            }
            match r {
                Ok(submission) => {
                    if let Some(f) = &j.frame {
                        self.given[f.number as usize % 8].store(submitted, std::sync::atomic::Ordering::Relaxed);
                    }
                    self.main_sent.lock().push_back((j.id, submission));
                    self.main_sent_now.notify_all();
                    let steps = match &j.frame {
                        Some(f) => f.steps.clone(),
                        None => (!trail.is_empty()).then(|| self.own_folder.join(format!("main-{submission}-steps.txt"))),
                    };
                    self.watched.lock().push_back(Watched { submission, times, job: j.id, handed: j.handed, marks, frame: j.frame.as_ref().map(|f| f.number), between: false, pictures, trail, asked, steps, parts: Vec::new(), number: j.frame.as_ref().map_or(0, |f| f.number), after_apart: if j.frame.is_none() && self.g.has_apart() { j.apart_before } else { 0 }, submitted });
                    self.watch.notify_one();
                }
                Err(e) => gpu::say(2, &e),
            }
            if let Some(f) = &j.frame {
                self.show(f, None);
            }
            if j.frame.is_some() {
                self.instead_changes(false);
                self.work.next();
                self.g.collect();
            }
            self.give_back(j.lists.into_iter());
        }
    }

    fn count(&self, counts: &Counts) {
        let mut c = self.counts.lock();
        c.draws += counts.draws;
        c.runs += counts.runs;
        c.passes += counts.passes;
        c.waits += counts.waits;
        c.numbers += counts.numbers;
        (c.joined, c.joins) = (c.joined + counts.joined, c.joins + counts.joins);
        c.lost += counts.lost;
        c.across.iter_mut().zip(counts.across).for_each(|(a, b)| *a += b);
    }
    /// Waits until a queue has come so far, the marks written too: seldom, and then not for long.
    fn reached(&self, queue: &AtomicU64, n: u64) {
        while queue.load(std::sync::atomic::Ordering::Acquire) < n && !self.ending() {
            std::thread::sleep(std::time::Duration::from_micros(50));
        }
    }
    /// Waits until the lists apart up to `n` are submitted. False: the program ends, and they never will be. What needs them mustn't go to the card then: it would wait there for good, and
    /// so would whoever waits for the card to come to rest. (Until 2026-12-24 it went, and on a busy PC the port often didn't end by itself.)
    #[must_use]
    fn wait_for_apart(&self, n: u64) -> bool {
        let mut s = self.apart_sent.lock();
        while *s < n && !self.ending() {
            self.apart_sent_now.wait_for(&mut s, std::time::Duration::from_millis(100));
        }
        *s >= n
    }
    /// The picture as the card's commands so far leave it, brought to the window.
    fn show(&'static self, f: &Frame, after: Option<(u32, std::time::Duration)>) {
        let Some(h) = f.shown.and_then(|at| self.images.at(at)) else { return };
        if let Some(e) = &mut *self.eye.lock() {
            e.see(self, h, f, after.map(|a| a.1));
        }
        if let Some(w) = &mut *self.window.lock() {
            let (which, after) = after.unwrap_or_default();
            w.show(self, h, (f.number, which), after);
        }
    }

    /// What the card was at on each queue, by the programs' names, when it doesn't answer: read from the PC's own memory, without a word to its driver.
    pub fn tell_where(&self) {
        for (lane, name) in [(gpu::Lane::Main, "the frames'"), (gpu::Lane::Apart, "the other")] {
            if let Some(l) = self.g.came(lane) {
                let l: Vec<String> = l.into_iter().map(|h| self.programs.called(h)).collect();
                gpu::say(2, &format!("on {name} queue the card was done with all before {}; behind that come {}", l[0], if l.len() > 1 { l[1..].join(", ") } else { "nothing more".into() }));
            }
        }
    }

    /// What a frame's parts took (`parted`): each was noted as it was done.
    fn parts_of(&self, frame: u64, l: Vec<(u32, String)>) -> Option<Parts> {
        let mut last = None;
        let mut p = Parts { frame, begun: 0, ended: 0, each: Vec::with_capacity(l.len()) };
        for (q, name) in l {
            let Some(t) = self.g.answer(gpu::Query::Time, q) else { continue };
            match last {
                None => p.begun = t,
                Some(b) => p.each.push((t.saturating_sub(b) as f64 * self.g.caps.timestamps_ns / 1e6, name)),
            }
            last = Some(last.map_or(t, |b: u64| b.max(t)));
        }
        p.ended = last?;
        Some(p)
    }
    /// `stuck`: where the card came to. `to`: a file for all steps, with the time between their ends (microseconds).
    fn tell_trail(&self, l: &[(u32, String)], stuck: bool, to: Option<PathBuf>) {
        let times: Vec<Option<u64>> = l.iter().map(|x| self.g.answer(gpu::Query::Time, x.0)).collect();
        if stuck {
            // (What the driver remembers is better: the times are often lost with the device.)
            let (n, begun) = match self.g.came_to() {
                Some((n, begun)) => (n as usize, begun as usize),
                None => (times.iter().take_while(|t| t.is_some()).count(), 0),
            };
            for (i, x) in l.iter().enumerate().skip(n.saturating_sub(4)).take(begun.saturating_sub(n).min(40) + 12) {
                gpu::say(2, &format!("  step {i} of {}{}: {}", l.len(), if i < n { " (done)" } else if i < begun { " (begun)" } else { "" }, x.1.lines().next().unwrap_or("")));
            }
        }
        if let Some(to) = to {
            let mut last = times.first().copied().flatten().unwrap_or(0);
            let text: String = l
                .iter()
                .zip(&times)
                .enumerate()
                .map(|(i, (x, t))| {
                    let t = t.unwrap_or(last);
                    let us = t.saturating_sub(last) as f64 * self.g.caps.timestamps_ns / 1e3;
                    last = t.max(last);
                    // (Behind the @: the card's own clock, one for both queues, `tools/cardline.py`.)
                    format!("{i} ({us:.1} us @{:.1}) {}{}\n", t as f64 * self.g.caps.timestamps_ns / 1e3 % 1e9, x.1, peek(&x.1))
                })
                .collect();
            let _ = std::fs::write(to, text);
        }
    }

    /// A time of the card's on the system's steady clock, where the driver relates the two (taken again each second).
    fn host_ticks(&self, card: u64) -> Option<u64> {
        let now = sys::time::ticks();
        let mut c = self.calibration.lock();
        if c.2 == 0 || now.saturating_sub(c.2) > sys::time::per_second() {
            let clock = match sys::time::clock() {
                sys::time::Clock::PerformanceCounter => gpu::HostClock::PerformanceCounter,
                sys::time::Clock::MonotonicRaw => gpu::HostClock::MonotonicRaw,
            };
            let (g, h) = self.g.calibrated(clock)?;
            *c = (g, h, now);
        }
        let ns = (card as i128 - c.0 as i128) as f64 * self.g.caps.timestamps_ns;
        Some((c.1 as f64 + ns * sys::time::per_second() as f64 / 1e9) as u64)
    }

    /// Lists apart from the frames, on the second queue: made as they come by several of these threads, each recording offered for
    /// submission when made and submitted in the order the lists were handed over (`offer`). (Their steps don't look at what the others'
    /// touched: their order is the engine's barriers.)
    fn apart(&'static self) {
        use std::sync::atomic::Ordering::Relaxed;
        static THREADS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let first = THREADS.fetch_add(1, Relaxed) == 0;
        let mut now = 1 << 30;
        loop {
            let mut j = {
                let mut q = self.apart_jobs.lock();
                loop {
                    match q.pop_front() {
                        Some(j) if first || self.apart_mode.load(Relaxed) != APART_ONE => break j,
                        Some(j) => {
                            q.push_front(j);
                            self.apart_more.wait_for(&mut q, std::time::Duration::from_millis(100));
                        }
                        None => self.apart_more.wait(&mut q),
                    }
                }
            };
            let popped = sys::time::ticks();
            // (For tests, `IFL_HELD_UP=<ms>`: every seventh list comes so much late, as on a PC with no thread to spare. Nothing may be written meanwhile that it still reads.)
            static HELD_UP: LazyLock<u64> = LazyLock::new(|| std::env::var("IFL_HELD_UP").ok().and_then(|n| n.parse().ok()).unwrap_or(0));
            if *HELD_UP > 0 && j.id.is_multiple_of(7) {
                std::thread::sleep(std::time::Duration::from_millis(*HELD_UP));
            }
            let _going = self.apart_going.read();
            let _s = sys::spans::span("commands apart", j.id);
            let t = std::time::Instant::now();
            self.bring_along(&j.lists, false);
            let mut over = self.written_for(&j.lists);
            let (waiting, flying) = j.taken.take().unwrap_or_default();
            // (What it sends needs what lists on the main queue still send to the same places: their memory and images.)
            let (sends, sends_images) = waiting.targets();
            let times = self.g.query(gpu::Query::Time).zip(self.g.query(gpu::Query::Time));
            let made = Player::new(self, now, gpu::Lane::Apart, 0, 1).map(|mut p| {
                if let Some((a, _)) = times {
                    p.commands().note_time(a);
                }
                p.begins();
                self.work.record(p.commands(), waiting);
                for l in &j.lists {
                    p.play(l);
                }
                if let Some((_, b)) = times {
                    p.commands().note_time(b);
                }
                p.finish()
            });
            let mut trail = Vec::new();
            let (commands, marks, after) = match made {
                Ok(mut p) => {
                    now = p.now;
                    trail = std::mem::take(&mut p.trail);
                    {
                        let mut c = self.counts.lock();
                        (c.runs, c.waits, c.lost) = (c.runs + p.counts.runs, c.waits + p.counts.waits, c.lost + p.counts.lost);
                        c.numbers += p.counts.numbers;
                        (c.joined, c.joins) = (c.joined + p.counts.joined, c.joins + p.counts.joins);
                        c.across.iter_mut().zip(p.counts.across).for_each(|(a, b)| *a += b);
                    }
                    // What it needs that is still on its way on the main queue.
                    let meets = |f: &work::Flying| {
                        if f.image != 0 {
                            p.touched_images.contains(&f.image) || sends_images.contains(&f.image)
                        } else {
                            p.touched.iter().chain(&sends).any(|t| t.0 < f.to && f.from < t.1)
                        }
                    };
                    let need = flying.iter().filter(|f| meets(f)).map(|f| f.job).max().unwrap_or(0);
                    let after = self.submission_of(need);
                    let mut commands: Vec<gpu::Submission> = p.parts.into_iter().map(|x| x.0).collect();
                    // (Its records and what was written meanwhile go over first, on its own queue: they are few.)
                    over.append(&mut p.brought);
                    if !over.is_empty() {
                        gpu::joined_stretches(&mut over, 256);
                        commands.insert(0, self.copies_first(gpu::Lane::Apart, &over).unwrap_or_else(|| gpu::Submission::missing(self.g)));
                    }
                    (commands, p.marks, if self.g.finished() < self.opening { after.max(self.opening) } else { after })
                }
                Err(e) => {
                    // (Even a list that failed is submitted, so that the frames know which to wait for.)
                    gpu::say(2, &e);
                    times.into_iter().flat_map(|(a, b)| [a, b]).for_each(|q| self.g.forget(gpu::Query::Time, q));
                    (Vec::new(), play::marks_of(&j.lists), 0)
                }
            };
            let times = if commands.is_empty() { None } else { times };
            // (One before it went over the main queue: this one's work and marks come after that one's.)
            self.reached(&self.main_done, j.follows);
            self.offer(Some(Unit {
                number: j.id,
                main_before: j.apart_before,
                commands,
                marks,
                after,
                times,
                trail,
                list: (j.ticks, popped),
                handed: j.handed,
                made: j.lists,
                making_us: t.elapsed().as_micros() as u64,
            }));
        }
    }

    /// A recording of lists apart is ready (None: the card has done a submission of ours). Whoever finds the next one's turn come submits
    /// it, so recordings go to the card in the order their lists were handed over, and the marks' thread writes the marks in that order.
    ///
    /// With `apart batch` and `hold` those after it that are ready go in the same submission: the card begins each submission of ours on
    /// its own, after a gap of 0.3-0.8 ms when it is busy (seen beside another port, a test run), and the recordings of one
    /// submission one after the other (but see `APART_ALL`). Only lists handed over between the same two lists of the main queue go
    /// together: a submission never waits for a list of the main queue that waits for it. With `apart hold`, while the card hasn't done
    /// the last submission of ours what is ready waits; the marks' thread offers again when a submission is done, so what waits always
    /// has one on its way to be submitted after it.
    fn offer(&self, u: Option<Unit>) {
        let mut t = self.apart_turns.lock();
        if let Some(u) = u {
            t.ready.insert(u.number, u);
        }
        if t.submitting || self.ending() {
            return;
        }
        t.submitting = true;
        loop {
            let next = t.next;
            let mode = self.apart_mode.load(std::sync::atomic::Ordering::Relaxed);
            if mode == APART_HOLD && t.ready.contains_key(&next) && self.g.finished_on(gpu::Lane::Apart) < *self.apart_sent.lock() {
                break;
            }
            let Some(first) = t.ready.remove(&next) else { break };
            let mut run = vec![first];
            if mode == APART_BATCH || mode == APART_HOLD {
                while run.len() < 32 {
                    let k = run.last().unwrap().number + 1;
                    if !t.ready.get(&k).is_some_and(|u| u.main_before == run[0].main_before) {
                        break;
                    }
                    run.push(t.ready.remove(&k).unwrap());
                }
            }
            t.next = run.last().unwrap().number + 1;
            drop(t);
            self.submit_apart(run);
            t = self.apart_turns.lock();
        }
        t.submitting = false;
    }

    fn submit_apart(&self, mut run: Vec<Unit>) {
        let last = run.last().unwrap().number;
        let after = run.iter().map(|u| u.after).max().unwrap_or(0);
        // (With one that is missing all of them are left out: each one's marks, in their order.)
        let broken = run.iter().any(|u| gpu::broken(&u.commands));
        for u in &mut run {
            u.marks.extend(play::owed(&u.commands, broken));
        }
        let commands: Vec<gpu::Submission> = run.iter_mut().flat_map(|u| std::mem::take(&mut u.commands)).collect();
        let _s = sys::spans::span("submits apart", last);
        let r = self.g.submit_numbered(gpu::Lane::Apart, commands, after, last);
        drop(_s);
        let submitted = sys::time::ticks();
        let lists = run.len();
        match r {
            Ok(submission) => {
                {
                    let mut l = self.apart_ran.lock();
                    let mut old = if l.len() >= RAN { l.pop_front().map(|x| x.1).unwrap_or_default() } else { Vec::new() };
                    old.clear();
                    old.extend(run.iter().flat_map(|u| &u.made).flat_map(|m| &m.runs).map(|r| r.program));
                    l.push_back((submission, old));
                }
                let marks = run.iter_mut().flat_map(|u| std::mem::take(&mut u.marks)).collect();
                let trail: Vec<(u32, String)> = run.iter_mut().flat_map(|u| std::mem::take(&mut u.trail)).collect();
                let parts = run.iter().map(|u| (u.times, u.number, u.list.0, u.list.1)).collect();
                let steps = (!trail.is_empty()).then(|| self.own_folder.join(format!("apart-{submission}-steps.txt")));
                self.apart_watched.lock().push_back(Watched { submission, times: None, job: 0, handed: run[0].handed, marks, frame: None, between: false, pictures: Vec::new(), steps, trail, asked: Vec::new(), parts, submitted, number: 0, after_apart: 0 });
                self.apart_watch.notify_one();
            }
            Err(e) => {
                gpu::say(2, &e);
                self.apart_marked.fetch_max(last, std::sync::atomic::Ordering::Release);
            }
        }
        *self.apart_sent.lock() = last;
        self.apart_sent_now.notify_all();
        {
            let mut c = self.counts.lock();
            c.apart += lists as u32;
            c.apart_making += run.iter().map(|u| u.making_us).sum::<u64>();
            c.apart_after += (after > self.g.finished()) as u32;
            c.apart_sent += run.iter().map(|u| u.handed.elapsed().as_micros() as u64).sum::<u64>();
            c.apart_submissions += 1;
        }
        self.give_back(run.into_iter().flat_map(|u| u.made));
    }

    /// A frame's lists made on several threads, each stretch in a recording that can be submitted again (`again`), what is done once in
    /// recordings around them. None: it can't be (it is made as others are).
    fn make_kept(&'static self, j: &mut Job, nows: &mut [u32; play::SLOTS], times: Option<(u32, u32)>, known: Option<&Arc<instead::Known>>) -> Option<again::Kept> {
        let taken = j.taken.take();
        let mut head = self.g.commands().ok()?;
        if let Some((a, _)) = times {
            head.note_time(a);
        }
        if let Some((w, f)) = taken {
            self.work.record(&mut head, w);
            j.taken = Some((work::Waiting::default(), f));
        }
        let head = head.finish().apart();
        let once = Arc::new(self.once(&j.lists));
        let Some(made) = self.make_stretches(j, nows, None, known, Some(&once)) else {
            // (What waited to be sent goes all the same.)
            let _ = self.g.submit(vec![head], &[], None).map_err(|e| gpu::say(2, &e));
            return None;
        };
        let mut p = Player::new(self, nows[0], gpu::Lane::Main, j.id, 0).ok()?;
        if let Some((_, b)) = times {
            p.commands().note_time(b);
        }
        let mut pictures = Vec::new();
        for (at, layer, file, bright, shrink) in j.frame.iter().flat_map(|f| &f.pictures) {
            match self.images.at(*at) {
                Some(h) => pictures.extend(Picture::ask(self.g, p.commands(), h, *layer).map(|x| (x, file.clone(), *bright, *shrink))),
                None => gpu::say(1, &format!("no picture of {at:#x}: nothing was drawn there")),
            }
        }
        let tail = p.finish();
        nows[0] = tail.now;
        let mut k = again::Kept { head, parts: Vec::new(), cut: None, again: true, tail: tail.parts.into_iter().map(|x| x.0).next_back()?, marks: Vec::new(), counts: Counts::default(), asked: Vec::new(), pictures };
        for (i, m) in made.into_iter().enumerate() {
            nows[STRETCHES[i]] = nows[STRETCHES[i]].max(m.now);
            k.again &= !m.once;
            if let Some(at) = m.cut {
                k.cut = Some(k.parts.len() + at);
            }
            k.parts.extend(m.parts.into_iter().map(|(c, when)| (c.keep(), when)));
            k.marks.extend(m.marks);
            k.asked.extend(m.asked);
            k.counts.add(&m.counts);
        }
        k.again &= k.parts.iter().all(|p| p.0.again().is_some());
        Some(k)
    }

    /// A frame's lists made on several threads. None: one of them failed (it is made again on one).
    #[allow(clippy::type_complexity)]
    fn make_several(&'static self, j: &mut Job, nows: &mut [u32; play::SLOTS], times: Option<(u32, u32)>, known: Option<&Arc<instead::Known>>) -> Option<(Vec<gpu::Submission>, Option<usize>, Vec<Mark>, Counts, Vec<(u32, String)>, Vec<(Picture, PathBuf, f32, u32)>, Vec<u32>)> {
        let made = self.make_stretches(j, nows, times, known, None)?;
        let mut out = (Vec::new(), None, Vec::new(), Counts::default(), Vec::new(), Vec::new(), Vec::new());
        for (i, p) in made.into_iter().enumerate() {
            nows[STRETCHES[i]] = p.now;
            if let Some(at) = p.cut {
                out.1 = Some(out.0.len() + at);
            }
            out.0.extend(p.parts.into_iter().map(|x| x.0));
            out.2.extend(p.marks);
            out.3.add(&p.counts);
            out.6.extend(p.asked);
            out.4.extend(p.trail);
        }
        // Pictures of the frame, in a recording behind.
        if let Some(f) = j.frame.as_ref().filter(|f| !f.pictures.is_empty()) {
            let mut p = Player::new(self, nows[0], gpu::Lane::Main, j.id, 0).ok()?;
            for (at, layer, file, bright, shrink) in &f.pictures {
                match self.images.at(*at) {
                    Some(h) => out.5.extend(Picture::ask(self.g, p.commands(), h, *layer).map(|x| (x, file.clone(), *bright, *shrink))),
                    None => gpu::say(1, &format!("no picture of {at:#x}: nothing was drawn there")),
                }
            }
            let done = p.finish();
            nows[0] = done.now;
            out.0.extend(done.parts.into_iter().map(|x| x.0));
        }
        Some(out)
    }

    /// The stretches of a frame's lists, each made by whichever of the makers is free, in their order. `times`: the card's time at the
    /// beginning of the first and the end of the last is noted.
    fn make_stretches(&'static self, j: &mut Job, nows: &[u32; play::SLOTS], times: Option<(u32, u32)>, known: Option<&Arc<instead::Known>>, once: Option<&Arc<again::Once>>) -> Option<Vec<play::Played>> {
        // Stretches of about the same number of ops, in order.
        let ops: usize = j.lists.iter().map(|l| l.ops.len()).sum();
        let mut parts: Vec<std::ops::Range<usize>> = Vec::new();
        let (mut from, mut sum) = (0, 0);
        for (i, l) in j.lists.iter().enumerate() {
            sum += l.ops.len();
            if sum * makers() >= ops * (parts.len() + 1) && parts.len() + 1 < makers() {
                parts.push(from..i + 1);
                from = i + 1;
            }
        }
        parts.push(from..j.lists.len());
        let slots = STRETCHES;
        let taken = Mutex::new(j.taken.take());
        let (lists, id, then) = (&j.lists, j.id, *nows);
        let moves = self.moves_in(lists);
        // (On the threads that wait for it, the card's own included: each stretch is taken by whoever is free.)
        let made: Vec<Mutex<Option<Result<play::Played, String>>>> = parts.iter().map(|_| Mutex::new(None)).collect();
        self.crew.run(parts.len(), &|i| {
            let make = || -> Result<play::Played, String> {
                let mut p = Player::new(self, then[slots[i]], gpu::Lane::Main, id, slots[i])?;
                p.instead(known);
                p.blurs(moves);
                p.again(once);
                let c = p.commands();
                if let Some((a, _)) = times.filter(|_| i == 0) {
                    c.note_time(a);
                }
                if i == 0 {
                    p.part_done("");
                }
                let c = p.commands();
                if i == 0
                    && let Some((w, _)) = taken.lock().take()
                {
                    self.work.record(c, w);
                }
                for l in &lists[parts[i].clone()] {
                    p.play(l);
                }
                if let Some((_, b)) = times.filter(|_| i + 1 == parts.len()) {
                    p.commands().note_time(b);
                }
                Ok(p.finish())
            };
            let m = std::panic::catch_unwind(std::panic::AssertUnwindSafe(make)).unwrap_or_else(|_| Err("a thread making commands failed".into()));
            *made[i].lock() = Some(m);
        });
        let l: Result<Vec<play::Played>, String> = made.into_iter().map(|m| m.into_inner().unwrap_or_else(|| Err("a stretch of a frame wasn't made".into()))).collect();
        l.map_err(|e| gpu::say(2, &e)).ok()
    }

    /// The submission the main queue's list `job` became, waiting until it is made (lists handed over before don't wait for what
    /// comes after them, so it comes). 0: none to wait for, it is done already.
    fn submission_of(&self, job: u64) -> u64 {
        let mut s = self.main_sent.lock();
        loop {
            if job <= self.main_done.load(std::sync::atomic::Ordering::Relaxed) || self.ending() {
                return 0;
            }
            if let Some(x) = s.iter().find(|x| x.0 >= job) {
                return x.1;
            }
            self.main_sent_now.wait_for(&mut s, std::time::Duration::from_millis(100));
        }
    }

    fn watcher(&'static self, lane: gpu::Lane) {
        let (watched, watch) = if lane == gpu::Lane::Apart { (&self.apart_watched, &self.apart_watch) } else { (&self.watched, &self.watch) };
        loop {
            let w = {
                let mut q = watched.lock();
                loop {
                    match q.pop_front() {
                        Some(w) => break w,
                        None => watch.wait(&mut q),
                    }
                }
            };
            // (Nothing here should take the card two seconds: what it is at is said while it is at it, whether it comes to an end or not.)
            if !self.g.done_within(lane, w.submission, 2) {
                let began = std::time::Instant::now();
                gpu::say(2, &format!("submission {} has taken the card two seconds: {}", w.submission, self.g.tell_waits(lane, w.submission)));
                self.tell_where();
                let next = self.g.finished_on(gpu::Lane::Apart) + 1;
                if let Some((_, l)) = self.apart_ran.lock().iter().find(|x| x.0 == next) {
                    gpu::say(2, &format!("  submission {next} of the queue apart runs {}", l.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")));
                }
                if self.g.done_within(lane, w.submission, 12) {
                    gpu::say(2, &format!("submission {} is done, {:.1} s later", w.submission, began.elapsed().as_secs_f32()));
                }
            }
            let waited = self.g.wait_on(lane, w.submission);
            let seen = sys::time::ticks();
            if !waited {
                self.tell_where();
                gpu::say(2, &format!("the card stopped answering: {}", self.g.tell_waits(lane, w.submission)));
                // (What the queue for compute work is at: waiting too, or in a program that doesn't end.)
                let next = self.g.finished_on(gpu::Lane::Apart) + 1;
                gpu::say(2, &format!("  submission {next} of the queue apart: {}", self.g.tell_waits(gpu::Lane::Apart, next)));
                if let Some((_, l)) = self.apart_ran.lock().iter().find(|x| x.0 == next) {
                    let mut names: Vec<(&str, usize)> = Vec::new();
                    for p in l {
                        match names.iter_mut().find(|n| n.0 == p.name) {
                            Some(n) => n.1 += 1,
                            None => names.push((&p.name, 1)),
                        }
                    }
                    gpu::say(2, &format!("  it runs {}", names.iter().map(|(n, k)| format!("{n} x {k}")).collect::<Vec<_>>().join(", ")));
                }
                for p in self.space.all() {
                    gpu::say(1, &format!("  {:#x} to {:#x} lies at {:#x}{}", p.from, p.to, p.buffer.address, if p.twin { ", a copy" } else { "" }));
                }
                self.tell_trail(&w.trail, true, Some(self.own_folder.join("stuck-steps.txt")));
                (self.lost)()
            }
            match w.frame.filter(|_| w.steps.is_none() && !w.trail.is_empty() && !self.trail.load(std::sync::atomic::Ordering::Relaxed)) {
                Some(frame) => self.parts.lock().extend(self.parts_of(frame, w.trail)),
                None => self.tell_trail(&w.trail, false, w.steps),
            }
            w.asked.iter().for_each(|q| self.g.forget(gpu::Query::Samples, *q));
            // (Two queues, one count: a mark written late would take the game's count back, and it would wait for ever for what was there already.)
            self.reached(&self.apart_marked, w.after_apart);
            for m in w.marks {
                // SAFETY: the game's memory. Whoever waits for a mark reads it in one go.
                match m {
                    Mark::Number { at, value, bytes: 8 } => unsafe { std::ptr::write_volatile(at as *mut u64, value) },
                    Mark::Number { at, value, .. } => unsafe { std::ptr::write_volatile(at as *mut u32, value as u32) },
                    Mark::Time { at } => unsafe { std::ptr::write_volatile(at as *mut u64, (self.time)()) },
                }
            }
            if let Some(last) = w.parts.last() {
                self.apart_marked.fetch_max(last.1, std::sync::atomic::Ordering::Release);
            }
            if w.frame.is_none() && w.parts.is_empty() {
                self.counts.lock().apart_done += w.handed.elapsed().as_micros() as u64;
            }
            // (Where the time of the lists apart went, each from being handed over until its marks were written. Each question about the
            // card's time is answered once: that gives it back.)
            let marked = sys::time::ticks();
            let us_card = |s: u64, e: u64| (e.saturating_sub(s) as f64 * self.g.caps.timestamps_ns / 1e3) as u64;
            for &(times, n, handed, taken) in &w.parts {
                let answered = times.map(|(a, b)| (self.g.answer(gpu::Query::Time, a), self.g.answer(gpu::Query::Time, b)));
                let card = match answered {
                    Some((Some(s), Some(e))) => Some((s, e, self.host_ticks(s), self.host_ticks(e))),
                    _ => None,
                };
                let mut c = self.counts.lock();
                if let Some((s, e, ..)) = card {
                    c.card_apart += us_card(s, e);
                }
                let us = |t: u64| (t.saturating_sub(handed) as f64 * 1e6 / sys::time::per_second() as f64) as u64;
                c.apart_done += us(marked);
                if let Some((_, _, Some(begun), Some(ended))) = card {
                    for (s, t) in c.apart_hops.iter_mut().zip([taken, w.submitted, begun, ended, seen, marked]) {
                        *s += us(t);
                    }
                    c.apart_hopped += 1;
                    self.trace(|| format!("d {n} {}", [handed, taken, w.submitted, begun, ended, seen, marked].map(us).map(|x| x.to_string()).join(" ")));
                }
            }
            if let Some((a, b)) = w.times
                && let (Some(s), Some(e)) = (self.g.answer(gpu::Query::Time, a), self.g.answer(gpu::Query::Time, b))
            {
                if lane == gpu::Lane::Main {
                    let ns = (e.saturating_sub(s) as f64 * self.g.caps.timestamps_ns) as u64;
                    self.worked[w.between as usize].fetch_add(ns, std::sync::atomic::Ordering::Relaxed);
                    self.worked[2 + w.between as usize].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if let (Some(begun), Some(ended)) = (self.host_ticks(s), self.host_ticks(e)) {
                        let mut p = self.passed.lock();
                        if p.len() < 256 {
                            p.push(latency::Passed { frame: w.number, between: w.between, submitted: w.submitted, begun, ended });
                        }
                    }
                }
                let mut c = self.counts.lock();
                if w.between {
                    c.between += us_card(s, e);
                    c.pictures += 1;
                } else if lane == gpu::Lane::Main {
                    c.card += us_card(s, e);
                    c.card_frames += 1;
                } else {
                    c.card_apart += us_card(s, e);
                }
            }
            if lane == gpu::Lane::Main {
                self.main_done.fetch_max(w.job, std::sync::atomic::Ordering::Release);
                self.main_sent.lock().retain(|x| x.0 > w.job);
            } else if self.apart_mode.load(std::sync::atomic::Ordering::Relaxed) == APART_HOLD {
                self.offer(None);
            }
            if let Some(f) = w.frame {
                *self.frames.lock() = f;
                self.frame_done.notify_all();
            }
            if let Some(l) = self.picked.lock().take_if(|l| l.job == w.job && lane == gpu::Lane::Main) {
                let r = std::fs::write(&l.file, l.text());
                gpu::say(0, &format!("{}: {}", l.file.display(), r.map_or_else(|e| e.to_string(), |_| "every draw that changed the point".into())));
            }
            let points = self.look_points.lock().clone();
            for (p, file, bright, shrink) in w.pictures {
                for (x, y) in points.iter().filter(|_| file.to_string_lossy().contains("-step-")) {
                    gpu::say(0, &format!("{} at {x} {y}: {:?}", file.file_name().unwrap_or_default().display(), p.at(*x, *y)));
                }
                self.written.write(p, file, bright, shrink);
            }
        }
    }
}
