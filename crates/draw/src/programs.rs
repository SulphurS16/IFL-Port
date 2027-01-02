//! Programs and pipelines. Each program is translated once; a draw's pipeline is joined from parts where the card can (`Caps::parts`):
//! each vertex and pixel program's part is made with it, ahead, and joining them at the first draw takes a fraction of a
//! millisecond. Elsewhere the whole pipeline is made then.
//!
//! Everything made is kept (`store`), what is made while playing too, and found again by names of the port's own: a later start neither translates a
//! program nor has the driver compile one. What isn't there is made as its package is loaded, first the programs play is known to use (`USED`).

use crate::quick::{Lately, QuickMap};
use crate::store::{Shared, Store};
use gpu::{Blend, Format, Gpu, Module, Part, Pipeline, PipelineDesc, Topology};
use parking_lot::{Condvar, Mutex, RwLock};
use shaders::{Class, Options, Shader, Shape, Stage, Variant};
use std::cell::UnsafeCell;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Arc, OnceLock};

/// A number in the code of one of the game's programs that is another one here: where the port hands the program something in another shape than the game did.
#[derive(Clone, Copy, Debug)]
pub struct Number {
    /// By its hash, as the tools name it.
    pub program: &'static str,
    /// Which word of its code, and what stands there.
    pub word: usize,
    pub was: u32,
    pub is: u32,
}

/// Another one whenever `keep_others` makes more than before: what an earlier version of the port prepared lacks it, and preparing goes through all once more, which takes a moment for what is there.
const RULES: &str = "2";
/// What its images turned out to be, where that isn't what their use in the program suggests.
pub type Images = Vec<(u32, Shape, Class)>;
/// What a program's images may be instead of what its code suggests: one taken for a picture with depth flat (so it was in 53 of 60 programs that play had drawn with), one taken for a cube an array
/// of flat ones (8); each by itself, two together (of many the first four), and all of them; and pictures of light where it takes what it reads as whole numbers. (In the order the program has them, as
/// play names them: the store goes by that. Two together and those of light since 2026-12-29, after another port of the author's: a tour with everything made by rule alone had a draw wait for them. What
/// play has met is covered but for one of 58, `shapes_by_rule`.)
pub fn other_shapes(l: Images) -> Vec<Images> {
    let flat = |s| match s {
        Shape::D3 => Some(Shape::D2),
        Shape::Cube => Some(Shape::D2Array),
        _ => None,
    };
    let at: Vec<usize> = (0..l.len()).filter(|&i| flat(l[i].1).is_some()).collect();
    let with = |which: &[usize]| {
        let mut l = l.clone();
        which.iter().for_each(|&i| l[i].1 = flat(l[i].1).unwrap_or(l[i].1));
        l
    };
    let mut out: Vec<Images> = at.iter().map(|&i| with(&[i])).collect();
    if at.len() > 2 {
        let few = &at[..at.len().min(4)];
        out.extend(few.iter().enumerate().flat_map(|(k, &i)| few[k + 1..].iter().map(move |&j| [i, j])).map(|two| with(&two)));
    }
    if at.len() > 1 {
        out.push(with(&at));
    }
    if l.iter().any(|x| x.2 != Class::Float) {
        out.push(l.iter().map(|&(r, s, _)| (r, s, Class::Float)).collect());
    }
    out
}

pub struct Program {
    /// Of all that makes it what it is.
    pub hash: u64,
    /// The hash of its code, as the tools name it.
    pub name: String,
    pub source: Arc<shaders::Program>,
    images: Images,
    /// A vertex program whose triangles are cut by a plane (`shaders::Variant::cut`).
    pub cut: bool,
    /// One of the port's own that stands in for the game's of this name (`FLAT`): it takes and gives the same, and what a translation says of the game's holds for it.
    pub hand: bool,
    /// Such a vertex program that says of each square whether it is worked out by blocks of points, for pipelines and passes of their own (`blocks`).
    pub blocks: bool,
    /// Of the game's: that one, and that one for blocks; of those: whether all of it is ready to be drawn with.
    by_hand: OnceLock<Option<&'static Program>>,
    by_blocks: OnceLock<Option<&'static Program>>,
    there: AtomicBool,
    /// Its translation, but for the words: those are the driver's to have, and let go then.
    shader: OnceLock<Option<Shader>>,
    words: Mutex<Vec<u32>>,
    /// (Of programs that draw only: their pipelines are made of it again and again. A compute program has one, and is done with it.)
    module: OnceLock<Option<Module>>,
    compute: OnceLock<Option<Pipeline>>,
    /// A vertex program run for its corners (`rays`), and whether somebody wanted that.
    corners: OnceLock<Option<Pipeline>>,
    corners_asked: AtomicBool,
    /// A compute program in the form that does many small runs as one (`Programs::many`), and whether somebody wanted that.
    many: OnceLock<Option<Pipeline>>,
    many_asked: AtomicBool,
    /// The same program for other kinds of images, or cut.
    others: RwLock<Vec<&'static Program>>,
    /// Somebody asked for it to be made ahead; something was drawn or run with it.
    asked: AtomicBool,
    used: AtomicBool,
}

impl Program {
    /// The constants it reads, once it is translated.
    pub fn constants_read(&self) -> &[shaders::Constants] {
        self.shader.get().and_then(|s| s.as_ref()).map_or(&[], |s| &s.constants)
    }
}

/// A program as a pipeline has it: as it is, or a pixel program for a special use (`shaders::Variant`): with a vertex program that lacks some of its
/// inputs, with targets of another kind, with a second colour for blending.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Use {
    /// Where it lies (programs are never freed).
    program: usize,
    missing: u32,
    flip: u8,
    dual: bool,
}
impl Use {
    fn plain(p: &'static Program) -> Use {
        Use { program: p as *const Program as usize, missing: 0, flip: 0, dual: false }
    }
    fn program(&self) -> &'static Program {
        // SAFETY: programs are never freed; made from a reference to one.
        unsafe { &*(self.program as *const Program) }
    }
    fn is_plain(&self) -> bool {
        self.missing == 0 && self.flip == 0 && !self.dual
    }
}

/// What a draw's pipeline depends on.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    /// The programs, by where they lie (they live as long as the port runs); 0: no pixel program.
    pub vertex: usize,
    pub pixel: usize,
    pub blend: [u32; 8],
    /// Four bits of channels for each target.
    pub mask: u32,
    pub colors: [Format; 8],
    pub depth: Format,
    pub topology: Topology,
    pub lines: bool,
    /// The format words the draw's vertex and pixel programs read their buffers by (`Programs::formats_of`; 0: none).
    pub formats: [u32; 2],
}

/// A draw's pipeline, made by a helper thread or by whoever needs it first. What the game's threads record names it; only who makes
/// the commands needs the pipeline itself.
pub struct Planned {
    key: Key,
    made: OnceLock<Option<Pipeline>>,
    /// The same with the programs made for the draw's formats, once a helper has made it: in the meantime `made` reads them by the
    /// words in the record while running, which is the same, only slower.
    better: OnceLock<Option<Pipeline>>,
}
impl Planned {
    /// Its programs (the pixel program's, where there is one).
    pub fn programs(&self) -> (&'static Program, Option<&'static Program>) {
        // SAFETY: programs are never freed; the key was made from references to them.
        unsafe { (&*(self.key.vertex as *const Program), (self.key.pixel as *const Program).as_ref()) }
    }
    pub fn blending(&self) -> String {
        format!("{:x?} mask {:x}", self.key.blend.iter().take_while(|b| **b != 0).collect::<Vec<_>>(), self.key.mask)
    }
    /// Its programs' names.
    pub fn names(&self) -> String {
        // SAFETY: programs are never freed; the key was made from references to them.
        let (v, p) = unsafe { (&*(self.key.vertex as *const Program), (self.key.pixel as *const Program).as_ref()) };
        format!("{} {}", v.name, p.map_or("-", |p| &p.name))
    }
    /// Whether it can be drawn with at once.
    pub fn is_made(&self) -> bool {
        self.made.get().is_some_and(|x| x.is_some())
    }
    /// The pipeline, made now if nobody has begun it; None: it can't be made.
    pub fn get(&self, p: &Programs) -> Option<&Pipeline> {
        if let Some(Some(x)) = self.better.get().filter(|_| p.formats_on.load(Relaxed)) {
            return Some(x);
        }
        if let Some(x) = self.made.get() {
            return x.as_ref();
        }
        let t = std::time::Instant::now();
        let _waits = p.somebody_waits();
        let r = self.made.get_or_init(|| p.make(&self.key, false).map_err(|e| gpu::say(2, &e)).ok()).as_ref();
        let waited = t.elapsed().as_micros() as u64;
        for w in [&p.waited, &p.waited_all] {
            w.0.fetch_add(1, Relaxed);
            w.1.fetch_add(waited, Relaxed);
        }
        if waited >= LONG_WAIT {
            // (What a frame stalled for, so that the store can be given it: a pipeline met in play that nobody had made.)
            gpu::say(0, &format!("a draw waited {} ms for the pipeline of the programs {} (blending {})", waited / 1000, self.names(), self.blending()));
        }
        r
    }
}

/// Which of the programs that a package names stay on the disk until they are asked for, if they are there: 0 none, 1 those play was never seen to use, 2 all. (What the driver has it keeps,
/// some 350 KB of the PC's memory each and 85 of the card's: 1 GB in the city, where a third of it is drawn with. From the disk one is there in half a millisecond. So all stay
/// there, on every PC since 2026-12-25. `programs all|used|asked` in a list of steps, to compare.)
pub static LEAVE: AtomicU8 = AtomicU8::new(1);
/// The PC has so little memory left that programs better wait on the disk. (Asked once a second at most.)
fn short_of_memory() -> bool {
    use std::time::Instant;
    static ASKED: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut a = ASKED.lock();
    match *a {
        Some((t, short)) if t.elapsed().as_secs() < 1 => short,
        was => {
            let short = sys::memory::free() < 7 << 29;
            if short && !was.is_some_and(|w| w.1) {
                gpu::say(0, "less than 3.5 GB of the PC's memory are free: programs wait on the disk from now on");
            }
            *a = Some((Instant::now(), short));
            short
        }
    }
}
/// A wait for something of the programs this long (in microseconds) goes into the log with what it was.
const LONG_WAIT: u64 = 20_000;

/// What a fetch program does: for each of a vertex program's registers the vertex buffer it is filled from.
pub struct Fetch {
    inputs: Vec<Fetched>,
}
#[derive(Clone, Copy, Debug)]
pub struct Fetched {
    vgpr: u16,
    pub slot: u8,
    /// By the instance (else by the vertex), and which of the two divisors (0: none).
    pub by_instance: bool,
    pub step: u8,
}
impl Fetch {
    #[inline]
    pub fn of(&self, vgpr: u8) -> Option<&Fetched> {
        self.inputs.iter().find(|i| i.vgpr == vgpr as u16)
    }
    /// The program as the console would run it: loads of descriptions from a table, then reads of a buffer's element each.
    unsafe fn read(place: usize) -> Option<Fetch> {
        let (mut tables, mut inputs) = (Vec::new(), Vec::new());
        // SAFETY: the caller's promise; such a program ends by going back.
        let code = unsafe { std::slice::from_raw_parts(place as *const u32, 256) };
        let mut at = 0;
        while at < code.len() {
            let i = gcn::decode(code, at).ok()?;
            let name = i.name();
            if name == "s_setpc_b64" || i.is_endpgm() {
                return Some(Fetch { inputs });
            }
            if name.starts_with("s_load_dword") {
                tables.push((i.sdst(), i.smrd_const_offset()?));
            } else if name.starts_with("buffer_load_format") || name.starts_with("tbuffer_load_format") {
                let (_, offset) = tables.iter().rev().find(|t| t.0 == i.mem_srsrc())?;
                let from = i.mem_vaddr() & 0xFF;
                inputs.push(Fetched { vgpr: i.mem_vdata() & 0xFF, slot: (offset / 16) as u8, by_instance: from != 0, step: if from == 3 { 0 } else { from as u8 } });
            }
            at += i.len as usize;
        }
        None
    }
}

enum Task {
    Planned(&'static Planned),
    /// The pipeline for the draw's formats.
    Better(&'static Planned),
    Program(&'static Program),
    /// The program as one that leaves its corners.
    Corners(&'static Program),
    /// The program as one that does many runs as one.
    Many(&'static Program),
}

thread_local! {
    /// What this thread found last (`quick::Lately`): programs by where the game's record of them lies, pipelines, lists of format words.
    static PROGRAMS: UnsafeCell<Lately<usize, &'static Program, 256>> = const { UnsafeCell::new(Lately::new()) };
    static PIPELINES: UnsafeCell<Lately<Key, &'static Planned, 256>> = const { UnsafeCell::new(Lately::new()) };
    static WORDS: UnsafeCell<Lately<([u32; 16], usize), u32, 64>> = const { UnsafeCell::new(Lately::new()) };
}

pub struct Programs {
    g: &'static Gpu,
    options: Options,
    numbers: &'static [Number],
    by_hash: Mutex<HashMap<u64, &'static Program>>,
    /// By where the game keeps its record of them.
    by_place: RwLock<QuickMap<usize, &'static Program>>,
    /// Their places and those of the fetch programs in their order, to find those in a stretch of memory.
    places: Mutex<BTreeSet<usize>>,
    fetches: RwLock<QuickMap<usize, &'static Fetch>>,
    pipelines: RwLock<QuickMap<Key, &'static Planned>>,
    /// Programs for a special use (`Use`), translated.
    variants: Mutex<HashMap<Use, &'static Option<Module>>>,
    /// What somebody waits for; what will be wanted some time: the programs play is known to use, all others.
    tasks: Mutex<[VecDeque<Task>; 3]>,
    /// For those who do the first kind only, and for those who do both.
    more: [Condvar; 2],
    /// Vertex programs are made for their corners too (`rays`).
    corners_on: AtomicBool,
    /// Told when a helper has made something.
    made_one: (Mutex<()>, Condvar),
    /// Parts of pipelines by program, kind and formats, by topology, by targets and blending.
    parts: RwLock<HashMap<(Use, u8, u32), Arc<Part>>>,
    /// The format words of draws, each list once: by its number (0: the empty one), and the numbers.
    formats: RwLock<(Vec<Arc<[u32]>>, QuickMap<Arc<[u32]>, u32>)>,
    inputs: Mutex<HashMap<Topology, Arc<Part>>>,
    outputs: Mutex<HashMap<([Format; 9], [Blend; 8]), Arc<Part>>>,
    /// The part for draws without a pixel program.
    no_pixel: OnceLock<Option<Arc<Part>>>,
    /// Held by each helper while it has the driver do something; taken for good when the program ends.
    going: RwLock<()>,
    /// Pipelines made while something waited for them, and the time that took (us).
    pub waited: (AtomicUsize, AtomicU64),
    /// The same since the start.
    pub waited_all: (AtomicUsize, AtomicU64),
    /// How many wait for the driver to make something just now.
    waiting: AtomicUsize,
    pub made: AtomicUsize,
    /// Pipelines made for draws' formats; whether draws take them (for comparisons: `formats off` in a list of steps).
    pub better_made: AtomicUsize,
    /// Counts the times programs were forgotten (`changed`): what a list found before holds while it stays the same.
    pub changes: AtomicU64,
    /// How many programs named by packages were left on the disk until somebody asks (`soon`).
    pub left_there: AtomicU64,
    pub formats_on: AtomicBool,
    /// Where what is made is kept, and what all names there begin with: which translator made it, for a card that can what.
    store: Option<Arc<Store>>,
    mark: u64,
    /// Lies there once every program of the game's was made ready for this card, its driver and this translator.
    prepared: Option<std::path::PathBuf>,
    /// A list of what play uses came along (`Known::used`).
    listed: bool,
    /// Programs translated in this run.
    pub translated_now: AtomicUsize,
    /// What play was seen to use, by the programs' names: with a new driver, or after an update that changes the translator, it is made ahead
    /// (`FORMATS`, `USED`).
    seen: Mutex<Seen>,
}
/// What a program's play is known to use: names as in `USED`, lines as in `FORMATS`.
#[derive(Clone, Default)]
pub struct Known {
    pub used: Vec<&'static str>,
    pub formats: &'static str,
    /// Names and lines met since those two were made. What a player has prepared counts as complete by the two alone: these are made along with them, or in the background as the place is loaded that uses them.
    pub more: [&'static str; 2],
}
#[derive(Default)]
struct Seen {
    folder: Option<std::path::PathBuf>,
    /// The parts of each program, as their lines name them.
    formats: HashMap<String, Vec<(String, Vec<u32>)>>,
    lines: HashSet<String>,
    used: HashSet<String>,
}

/// Beside the kept programs, what play was seen to have of each program (by its name, numbers in hex): a line for each part made for draws' formats,
/// `<name> <front|lines|pixel> <words>`; for each pixel program's variant, `<name> variant <missing inputs> <flipped targets> <dual>`; for images that
/// aren't what the program suggests, `<name> images <resource> <shape> <class> ...`; for a vertex program whose triangles are cut, `<name> cut 1`; for a compute program that did many runs as one,
/// `<name> many 1`; and for each pipeline, where the card can't join it from parts or in test runs (`DRAWN`), `<vertex program's name> drawn` and `Key` (`Programs::drawn_line`).
pub const FORMATS: &str = "formats.txt";
/// Likewise: the names of all programs something was drawn or run with, a line each.
pub const USED: &str = "used.txt";

/// Which pipelines draws had is noted: for cards that can't join them from parts, and have to have each made whole before somebody plays. (In test runs; players' copies note them only on such a card.)
pub static DRAWN: AtomicBool = AtomicBool::new(false);

const PIXEL_PART: u8 = 0;
const FRONT_PART: u8 = 1;
const LINES_PART: u8 = 2;
const COMPUTE: u8 = 3;
const WHOLE: u8 = 4;
const CORNERS: u8 = 5;
const MANY: u8 = 6;

/// Somebody who waits for the driver, as long as this is held.
struct Waits<'a>(&'a AtomicUsize);
impl Drop for Waits<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Relaxed);
    }
}

/// What a program's part of pipelines is made of.
fn part_desc<'a>(m: &'a Module, kind: u8, values: &'a [u32]) -> PipelineDesc<'a> {
    let d = PipelineDesc { samples: 1, clamp_depth: true, wireframe: kind == LINES_PART, ..Default::default() };
    if kind == PIXEL_PART { PipelineDesc { pixel: Some(m), pixel_constants: values, ..d } } else { PipelineDesc { vertex: Some(m), vertex_constants: values, ..d } }
}
/// A pixel program's variant as `FORMATS` notes it: `<missing> <flip> <dual>`.
fn variant_use(p: &'static Program, words: &[u32]) -> Use {
    let [missing, flip, dual] = [0, 1, 2].map(|i| words.get(i).copied().unwrap_or(0));
    Use { missing, flip: flip as u8, dual: dual != 0, ..Use::plain(p) }
}
fn fnv(h: u64, w: &[u32]) -> u64 {
    w.iter().fold(h, |h, w| (h ^ *w as u64).wrapping_mul(0x100_0000_01b3).rotate_left(23))
}
/// What tells a program of the game's from all others: its code, and with which registers, slots and inputs it comes. (The game has the same code with several of these.)
pub fn own(p: &shaders::Program) -> u64 {
    hash(p, &Vec::new(), false, Whose::Games)
}
/// Whether a program is the game's, or one of the port's own that stands in for it, for blocks of points or not.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Whose {
    Games,
    Hand,
    Blocks,
}
fn hash(p: &shaders::Program, images: &Images, cut: bool, whose: Whose) -> u64 {
    // (The same code with other registers, slots or inputs is another program.)
    let mut h = fnv(0xcbf2_9ce4_8422_2325, &p.image);
    h = fnv(h, &p.registers[2..]);
    p.usage.iter().for_each(|u| h = fnv(h, &[u32::from_le_bytes([u.kind, u.slot, u.register, u.flags])]));
    p.vertex_inputs.iter().for_each(|i| h = fnv(h, &[u32::from_le_bytes([i.semantic, i.vgpr, i.components, 1])]));
    for p in p.pixel_inputs.iter().chain(&p.exports) {
        h = fnv(h, &[p.semantic as u32 | (p.index as u32) << 8 | (p.flat as u32) << 16 | (p.custom as u32) << 17 | (p.linear as u32) << 18 | (p.default as u32) << 20]);
    }
    images.iter().for_each(|i| h = fnv(h, &[i.0, i.1 as u32, i.2 as u32]));
    let h = if cut { fnv(h, &[1]) } else { h };
    match whose {
        Whose::Games => h,
        Whose::Hand => fnv(h, &[2, BY_HAND]),
        Whose::Blocks => fnv(h, &[3, BY_HAND]),
    }
}

/// Programs of the game's that ones of the port's own stand in for: those of flat particles (smoke, steam, dust, rain, sparks), a frame's largest draw wherever there is much of that. The vertex program, with a depth that
/// lets the card throw away what is hidden (`nearer.rs`), and the pixel program, written by hand (`own/flat.frag`).
pub const FLAT: [&str; 2] = ["7ec6fc1f63c8c731", "4d558e4cf617aa8c"];
/// Another number with each change of them: what is kept of them goes by it.
const BY_HAND: u32 = 4;
/// (`by_hand off` in a list of steps, `IFL_BY_HAND=0`: the game's, to compare.)
pub static HANDS: std::sync::LazyLock<AtomicBool> = std::sync::LazyLock::new(|| AtomicBool::new(std::env::var("IFL_BY_HAND").map_or(true, |v| v != "0")));
/// The pixel program's words. (`IFL_BY_HAND=<file>`: another version of it, while one is being worked on.)
fn flat_pixel() -> Vec<u32> {
    let tried = std::env::var("IFL_BY_HAND").ok().and_then(|f| std::fs::read(f).ok());
    tried.as_deref().unwrap_or(include_bytes!("own/flat.frag.spv")).chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect()
}
/// What stands in for the game's words, `theirs`.
fn in_place(p: &shaders::Program, s: &Shader, theirs: &[u32], blocks: bool) -> Option<Vec<u32>> {
    use crate::nearer::{BUFFERS, CAMERA, EYE, Places, nearer, nearer_by_blocks};
    if p.stage == Stage::Pixel {
        return Some(flat_pixel());
    }
    let constants = |slot: u8| s.constants.iter().find(|c| c.slot == slot).map(|c| c.binding);
    if !blocks {
        return nearer(theirs, constants(EYE)?);
    }
    let buffer = |slot: u8| s.record.iter().find(|e| e.kind == shaders::Kind::Buffer && e.slot == slot).map(|e| e.at as u32);
    let [squares, order, materials] = BUFFERS.map(buffer);
    nearer_by_blocks(theirs, &Places { eye: constants(EYE)?, camera: constants(CAMERA)?, squares: squares?, order: order?, materials: materials? })
}
/// Which of a stage's uniform buffers has the eye's constants (`nearer::EYE`).
pub(crate) fn eye(p: &Program) -> Option<usize> {
    let c = p.shader.get()?.as_ref()?.constants.iter().find(|c| c.slot == crate::nearer::EYE)?;
    Some((c.binding - shaders::first_binding(Stage::Vertex)) as usize)
}
/// For development (`firsts begin`, then `firsts <name>`): the programs drawn or run with for the first time meanwhile.
pub static FIRSTS: Mutex<Option<Vec<String>>> = Mutex::new(None);
/// For development (`switch both on`, then `look both <name>`): flat particles are drawn by the game's programs and by the port's own on the very same picture, each written into a file.
pub static BOTH: AtomicBool = AtomicBool::new(false);
/// The same for one of `FLAT` as it was translated (`examples/flat.rs`). None: it isn't laid out as those written by hand count on.
pub fn flat_words(p: &shaders::Program, s: &Shader, blocks: bool) -> Option<Vec<u32>> {
    if fits(p, false, s) { in_place(p, s, &s.spirv, blocks) } else { None }
}
/// Whether a program is laid out as those written by hand count on.
fn fits(p: &shaders::Program, cut: bool, s: &Shader) -> bool {
    let constants = |l: &[(u8, u32, u32)]| l.iter().all(|x| s.constants.iter().any(|c| c.slot == x.0 && c.binding == x.1 && c.bytes.is_none_or(|b| b >= x.2)));
    match p.stage {
        Stage::Vertex => !cut && s.constants.iter().any(|c| c.slot == crate::nearer::EYE && c.bytes.is_none_or(|b| b >= 40)),
        Stage::Pixel => {
            use shaders::Kind::*;
            const RECORD: [(shaders::Kind, u8, u16); 10] = [(Buffer, 14, 4), (Image, 0, 8), (Image, 8, 9), (Image, 9, 10), (Image, 16, 11), (Image, 17, 12), (Image, 18, 13), (Sampler, 0, 14), (Sampler, 8, 15), (Sampler, 9, 16)];
            let shape = |slot: u8| if matches!(slot, 0 | 9) { Shape::D2 } else { Shape::D2Array };
            s.record.len() == RECORD.len()
                && RECORD.iter().all(|x| s.record.iter().any(|e| (e.kind, e.slot, e.at) == *x))
                && constants(&[(12, 10, 40), (5, 11, 112), (6, 12, 200)])
                && s.images.iter().all(|(slot, u)| u.shape == shape(*slot) && u.class == Class::Float)
        }
        _ => false,
    }
}

impl Programs {
    /// `helpers`: threads that make programs and pipelines ahead. `folder`: where what the driver makes of them is kept. `moves`: which
    /// move things. `numbers`: which have numbers that are others here. `known`: what play is known to use before it was ever played here.
    pub fn new(g: &'static Gpu, helpers: usize, folder: Option<&std::path::Path>, moves: Option<shaders::Moves>, numbers: &'static [Number], known: Known) -> &'static Programs {
        let c = &g.caps;
        let options = Options {
            barycentric: c.barycentric,
            blends: c.blends,
            subgroup_size: if (c.lanes.0..=c.lanes.1).contains(&32) { 32 } else { c.usual_lanes },
            max_reconverge: c.reconverge,
            quads: c.quads,
            denorm_flush32: c.flush_denormals,
            keep_nan: c.keeps_nan,
            group_memory: c.group_memory,
            moves,
        };
        // (`GPU_COLD`: as if there were nothing.)
        let folder = folder.filter(|_| std::env::var_os("GPU_COLD").is_none());
        let mut seen = Seen { folder: folder.map(|f| f.to_path_buf()), ..Default::default() };
        let read = |f: &str| folder.and_then(|d| std::fs::read_to_string(d.join(f)).ok()).unwrap_or_default();
        for l in known.formats.lines().chain(known.more[1].lines()).chain(read(FORMATS).lines()) {
            seen.formats_line(l);
        }
        seen.used = known.used.iter().copied().chain(known.more[0].lines()).chain(read(USED).lines()).map(str::to_string).collect();
        // (Of what the card can do only what makes a program or a pipeline another one. All of it was in there until 2026-12-26: a driver that can do one thing more would have had every program made
        // anew. Which card and driver it is, the store's folder says.)
        let can = (c.lanes, c.usual_lanes, c.parts, c.dynamic_clamp, c.depth_bounds, c.one_layout, c.loops, c.loops_told, c.exact_samples, c.storage_read_any, c.robust);
        let mark = [shaders::TRANSLATOR, gpu::MADE_BY, &format!("{can:?} {options:?}")].iter().flat_map(|s| s.bytes()).fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
        // (For development, `IFL_KEPT_AS=<the mark of another build>`, from its log: what that one kept holds, where nothing of how programs are made changed but the text of the code.)
        let mark = std::env::var("IFL_KEPT_AS").ok().and_then(|m| u64::from_str_radix(&m, 16).ok()).unwrap_or(mark);
        if let Some(f) = folder {
            _ = std::fs::create_dir_all(f);
            g.guard_in(f);
        }
        let store = match folder.map(|f| Store::open(g, f, mark)) {
            Some(Ok(Some(s))) => {
                let (pipelines, said) = s.count();
                gpu::say(0, &format!("{pipelines} pipelines and parts of them are kept from earlier runs, {said} programs known by name (translator {mark:016x})"));
                let s = Arc::new(s);
                g.keep_with(Box::new(Shared(s.clone())));
                Some(s)
            }
            Some(Ok(None)) => {
                gpu::say(0, "the driver keeps programs itself");
                None
            }
            Some(Err(e)) => {
                gpu::say(1, &format!("programs can't be kept: {e}"));
                None
            }
            None => None,
        };
        let p: &'static Programs = Box::leak(Box::new(Programs {
            g,
            options,
            numbers,
            by_hash: Mutex::default(),
            by_place: RwLock::default(),
            places: Mutex::default(),
            fetches: RwLock::default(),
            pipelines: RwLock::default(),
            variants: Mutex::default(),
            tasks: Mutex::default(),
            more: Default::default(),
            corners_on: AtomicBool::new(false),
            made_one: Default::default(),
            parts: RwLock::default(),
            formats: RwLock::new((vec![Arc::from([])], QuickMap::default())),
            inputs: Mutex::default(),
            outputs: Mutex::default(),
            no_pixel: OnceLock::new(),
            going: RwLock::new(()),
            waited: Default::default(),
            waited_all: Default::default(),
            waiting: AtomicUsize::new(0),
            made: AtomicUsize::new(0),
            better_made: AtomicUsize::new(0),
            changes: AtomicU64::new(0),
            left_there: AtomicU64::new(0),
            formats_on: AtomicBool::new(std::env::var_os("IFL_NO_FORMATS").is_none()),
            store,
            mark,
            prepared: folder.map(|f| f.join(crate::store::PREPARED).join(format!("{}-{:016x}", g.same(), known.used.iter().copied().chain([known.formats, RULES]).flat_map(str::bytes).fold(mark, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))))),
            listed: !known.used.is_empty(),
            translated_now: AtomicUsize::new(0),
            seen: Mutex::new(seen),
        }));
        if let Some(s) = p.store.clone().filter(|_| helpers > 0) {
            std::thread::Builder::new().name("kept programs".into()).spawn(move || s.read_through()).ok();
        }
        // (Some are only there for what is waited for; the others work ahead, behind everybody else's back. Translating goes deep.)
        for i in 0..helpers + helpers.div_ceil(3) {
            let ahead = i < helpers;
            let run = move || {
                sys::cores::mine(sys::cores::Side::Away);
                if ahead {
                    sys::thread::set_rank(sys::thread::Rank::Behind);
                }
                p.helper(ahead)
            };
            std::thread::Builder::new().name(format!("programs {i}")).stack_size(16 << 20).spawn(run).ok();
        }
        p
    }

    /// Whether every program of the game's was made ready here once (`set_prepared`); a new driver, another card or a changed translator begins anew. (Until 2026-12-26 the driver wasn't in that
    /// file's name: after an update of it the launcher would have said that all is there, and nothing was.)
    pub fn is_prepared(&self) -> bool {
        self.prepared.as_ref().is_some_and(|p| p.is_file())
    }
    /// Whether what is made is kept by us. (Else by the driver, and in its own words: `Gpu::cache_data`.)
    pub fn keeps(&self) -> bool {
        self.store.is_some()
    }
    /// Whether the disk takes no more of it.
    pub fn is_refused(&self) -> bool {
        self.store.as_ref().is_some_and(|s| s.is_refused())
    }
    pub fn set_prepared(&self) {
        if let Some(p) = &self.prepared {
            let _ = std::fs::create_dir_all(p.parent().unwrap_or(p)).and_then(|_| std::fs::write(p, []));
        }
    }

    /// The name of the program with this hash of all that makes it what it is, for the log. (Asked when the card has stopped: nobody is waited for long.)
    pub fn called(&self, hash: u64) -> String {
        let l = self.by_hash.try_lock_for(std::time::Duration::from_millis(200));
        l.and_then(|l| l.get(&hash).map(|p| p.name.clone())).unwrap_or_else(|| if hash == 0 { "a pass that drew nothing".into() } else { format!("{hash:016x}") })
    }
    fn helper(&self, ahead: bool) {
        loop {
            let t = {
                let mut q = self.tasks.lock();
                loop {
                    if let Some(t) = q.iter_mut().take(if ahead { 3 } else { 1 }).find_map(|q| q.pop_front()) {
                        break t;
                    }
                    self.more[ahead as usize].wait(&mut q);
                }
            };
            let going = self.going.read();
            match t {
                Task::Planned(s) => {
                    s.made.get_or_init(|| self.make(&s.key, false).map_err(|e| gpu::say(2, &e)).ok());
                }
                Task::Better(s) => {
                    if self.better_is_there(&s.key) && s.better.get_or_init(|| self.make(&s.key, true).map_err(|e| gpu::say(2, &e)).ok()).is_some() {
                        self.better_made.fetch_add(1, Relaxed);
                    }
                }
                Task::Program(p) => {
                    self.shader(p);
                    self.tell();
                    if self.ready(p) {
                        p.there.store(true, Release);
                    }
                    self.tell();
                    self.ready_as_seen(p);
                }
                Task::Corners(p) => {
                    p.corners.get_or_init(|| self.make_corners(p));
                }
                Task::Many(p) => {
                    p.many.get_or_init(|| self.make_many(p));
                }
            }
            drop(going);
            self.tell();
        }
    }
    fn tell(&self) {
        let _l = self.made_one.0.lock();
        self.made_one.1.notify_all();
    }
    /// `when`: 0, somebody waits for it; 1, play is known to use it; 2, it may be wanted some time.
    fn ask(&self, t: Task, when: usize) {
        self.tasks.lock()[when].push_back(t);
        if when == 0 {
            self.more[0].notify_one();
        }
        self.more[1].notify_one();
    }
    /// Has a helper make something of a program's and waits for it: the game's threads have small stacks, and translating goes deep.
    fn wait_for<T>(&self, p: &'static Program, cell: &'static OnceLock<Option<T>>) -> Option<&'static T> {
        if let Some(x) = cell.get() {
            return x.as_ref();
        }
        let t = std::time::Instant::now();
        let _waits = self.somebody_waits();
        self.ask(Task::Program(p), 0);
        let mut l = self.made_one.0.lock();
        while cell.get().is_none() {
            self.made_one.1.wait(&mut l);
        }
        drop(l);
        let waited = t.elapsed().as_micros() as u64;
        for w in [&self.waited, &self.waited_all] {
            w.0.fetch_add(1, Relaxed);
            w.1.fetch_add(waited, Relaxed);
        }
        if waited >= LONG_WAIT {
            gpu::say(0, &format!("a draw waited {} ms for the program {} to be made", waited / 1000, p.name));
        }
        cell.get()?.as_ref()
    }
    /// A program's translation, on any thread.
    #[inline]
    pub fn translated(&self, p: &'static Program) -> Option<&'static Shader> {
        self.wait_for(p, &p.shader)
    }
    /// A compute program's pipeline, on any thread.
    #[inline]
    pub fn runs(&self, p: &'static Program) -> Option<&'static Pipeline> {
        self.is_used(p);
        self.wait_for(p, &p.compute)
    }
    /// For development (`GPU_STATISTICS=1`): what the driver made of a program, its pipeline or its part of pipelines.
    pub fn statistics(&self, p: &'static Program) -> String {
        match p.source.stage {
            Stage::Compute => self.compute(p).map(|x| x.statistics()).unwrap_or_default(),
            s => self.part(Use::plain(p), if s == Stage::Pixel { PIXEL_PART } else { FRONT_PART }, 0).map(|x| x.statistics()).unwrap_or_default(),
        }
    }
    /// All of a program that can be made without a draw. False: it can't be made.
    pub fn ready(&self, p: &'static Program) -> bool {
        match p.source.stage {
            Stage::Compute => self.compute(p).is_some(),
            _ if !self.g.caps.parts || p.blocks => self.module(p).is_some(),
            s => self.part(Use::plain(p), if s == Stage::Pixel { PIXEL_PART } else { FRONT_PART }, 0).is_some(),
        }
    }
    /// What play was seen to have of it (`FORMATS`): the program with the images it had, and the lines of its parts.
    fn as_seen(&self, p: &'static Program) -> (Vec<&'static Program>, Vec<(String, Vec<u32>)>) {
        let l = self.seen.lock().formats.get(&p.name).cloned().unwrap_or_default();
        let images = |w: &[u32]| -> Images { w.chunks_exact(3).filter_map(|x| Some((x[0], *Shape::ALL.get(x[1] as usize)?, *Class::ALL.get(x[2] as usize)?))).collect() };
        let mut its: Vec<&'static Program> = l.iter().filter(|x| x.0 == "images").map(|x| self.with_images(p, &images(&x.1))).collect();
        if its.is_empty() {
            its.push(p);
        }
        // (Where some of its triangles are cut by a plane it is another program, which has the same parts. Until 2026-12-27 only its plain form was made ahead: a new game's first picture had the driver make
        // 19 others, and a finished program waited 122 ms behind them, a test run.)
        if l.iter().any(|x| x.0 == "cut") {
            let cut: Vec<_> = its.iter().map(|p| self.cut(p)).collect();
            its.extend(cut);
        }
        (its, l)
    }
    /// As play was seen to have it: with images of other kinds, cut, its parts for formats and special uses.
    pub fn ready_as_seen(&self, p: &'static Program) {
        // (Those for blocks have pipelines of their own alone.)
        if p.blocks {
            return;
        }
        let (its, l) = if p.hand { (vec![p], self.as_seen(p).1) } else { self.as_seen(p) };
        its.iter().filter(|p| self.shader(p).is_some()).for_each(|p| _ = self.hand_of(p));
        for p in its {
            self.ready(p);
            for (part, words) in &l {
                match &part[..] {
                    "images" | "cut" => false,
                    "variant" => self.ready_variant(p, words),
                    "many" => self.many(p).is_some(),
                    "drawn" => false,
                    _ => self.ready_with(p, part, words),
                };
            }
        }
    }
    /// Something is drawn or run with it.
    fn is_used(&self, p: &Program) {
        if !p.used.load(Relaxed) && !p.used.swap(true, Relaxed) {
            if let Some(l) = FIRSTS.lock().as_mut() {
                l.push(p.name.clone());
            }
            self.seen.lock().uses(&p.name);
        }
    }
    /// Before the program ends: no helper begins anything new, and what each is at gets done. False: not within that time.
    pub fn stop(&self, most: std::time::Duration) -> bool {
        *self.tasks.lock() = Default::default();
        match self.going.try_write_for(most) {
            Some(g) => {
                std::mem::forget(g);
                true
            }
            None => false,
        }
    }
    fn somebody_waits(&self) -> Waits<'_> {
        self.waiting.fetch_add(1, Relaxed);
        Waits(&self.waiting)
    }
    /// Whether a draw waits for the driver to make its program or pipeline: then the card isn't what takes its time.
    pub fn are_waited_for(&self) -> bool {
        self.waiting.load(Relaxed) > 0
    }
    /// How many wait to be made ahead.
    pub fn left(&self) -> usize {
        self.tasks.lock()[1..].iter().map(|q| q.len()).sum()
    }
    /// Programs, pipelines, pipelines made for draws' formats.
    pub fn count(&self) -> (usize, usize, usize) {
        (self.by_hash.lock().len(), self.pipelines.read().len(), self.better_made.load(Relaxed))
    }

    fn new_one(&self, name: String, source: Arc<shaders::Program>, images: Images, cut: bool, whose: Whose) -> &'static Program {
        let h = hash(&source, &images, cut, whose);
        let mut l = self.by_hash.lock();
        if let Some(p) = l.get(&h) {
            return p;
        }
        let p: &'static Program = Box::leak(Box::new(Program { hash: h, name, source, images, cut, hand: whose != Whose::Games, blocks: whose == Whose::Blocks, by_hand: OnceLock::new(), by_blocks: OnceLock::new(), there: AtomicBool::new(false), shader: OnceLock::new(), words: Mutex::default(), module: OnceLock::new(), compute: OnceLock::new(), corners: OnceLock::new(), corners_asked: AtomicBool::new(false), many: OnceLock::new(), many_asked: AtomicBool::new(false), others: RwLock::default(), asked: AtomicBool::new(false), used: AtomicBool::new(false) }));
        l.insert(h, p);
        p
    }
    pub fn add(&self, mut source: shaders::Program) -> &'static Program {
        // (Named by the code as the game has it; what is kept of it goes by the code as it is made.)
        let name = format!("{:016x}", shaders::program::hash(&source.code));
        for n in self.numbers.iter().filter(|n| n.program == name) {
            match source.code.get_mut(n.word) {
                Some(w) if *w == n.was => *w = n.is,
                _ => gpu::say(2, &format!("the program {name} has no {:#x} at its word {}", n.was, n.word)),
            }
        }
        self.new_one(name, Arc::new(source), Vec::new(), false, Whose::Games)
    }
    /// The program whose record the game keeps at `place`. None: there is none this can read.
    ///
    /// # Safety
    /// The record and the code it names are the game's, whole in its memory.
    #[inline]
    pub unsafe fn of(&self, place: usize) -> Option<&'static Program> {
        PROGRAMS.with(|l| {
            // SAFETY: this thread's own, and nothing called here comes back to it; the caller's promise for the game's record.
            unsafe {
                (*l.get()).get(&place, self.changes.load(Acquire), || {
                    // (Two steps: reading it in needs the table for itself.)
                    let known = self.by_place.read().get(&place).copied();
                    known.or_else(|| self.read(place))
                })
            }
        })
    }
    #[cold]
    unsafe fn read(&self, place: usize) -> Option<&'static Program> {
        // SAFETY: the caller's promise. (A record is followed by others of the same file.)
        let source = unsafe {
            let header = std::slice::from_raw_parts(place as *const u8, 0x200);
            let (size, more) = shaders::Program::sizes(header)?;
            let code = ((place + 8) as *const [u32; 2]).read_unaligned();
            let at = (code[0] as usize | (code[1] as usize & 0xFF) << 32) << 8;
            shaders::Program::read(header, std::slice::from_raw_parts(at as *const u8, size + more))?.0
        };
        let p = self.add(source);
        self.by_place.write().insert(place, p);
        self.places.lock().insert(place);
        Some(p)
    }
    /// The fetch program at a place.
    ///
    /// # Safety
    /// As for `of`.
    #[inline]
    pub unsafe fn fetch(&self, place: usize) -> Option<&'static Fetch> {
        if let Some(f) = self.fetches.read().get(&place) {
            return Some(f);
        }
        if place == 0 {
            return None;
        }
        // SAFETY: the caller's promise.
        let f: &'static Fetch = Box::leak(Box::new(unsafe { Fetch::read(place) }.or_else(|| {
            gpu::say(1, &format!("a fetch program at {place:#x} can't be read"));
            None
        })?));
        self.fetches.write().insert(place, f);
        self.places.lock().insert(place);
        Some(f)
    }
    /// Other bytes lie there now than when its programs were read.
    pub fn changed(&self, from: usize, to: usize) {
        let gone: Vec<usize> = {
            let mut l = self.places.lock();
            let gone: Vec<usize> = l.range(from..to).copied().collect();
            gone.iter().for_each(|p| {
                l.remove(p);
            });
            gone
        };
        // (Mostly no program lay there: the game gives memory back several times a frame. Then all that was found holds.)
        if gone.is_empty() {
            return;
        }
        {
            let (mut programs, mut fetches) = (self.by_place.write(), self.fetches.write());
            for p in &gone {
                programs.remove(p);
                fetches.remove(p);
            }
        }
        // (What lists and threads found before holds no more. Counted only now: who sees the new number mustn't find the old ones.)
        self.changes.fetch_add(1, Release);
    }
    /// The same program where some of its images are of another kind.
    pub fn with_images(&self, p: &'static Program, images: &[(u32, Shape, Class)]) -> &'static Program {
        if let Some(o) = p.others.read().iter().find(|o| o.images == images && o.cut == p.cut) {
            return o;
        }
        let o = self.new_one(p.name.clone(), p.source.clone(), images.to_vec(), p.cut, Whose::Games);
        p.others.write().push(o);
        let words = images.iter().map(|i| format!("{:x} {:x} {:x}", i.0, i.1 as u32, i.2 as u32)).collect::<Vec<_>>().join(" ");
        self.seen.lock().sees([format!("{} images {words}", p.name)]);
        o
    }
    /// For development: a compute program that leaves out a part of its code (`bench`).
    pub fn without(&self, p: &'static Program, from: u32, to: u32) -> Option<&'static Pipeline> {
        let mut source = (*p.source).clone();
        // (s_branch, so many words behind the next one.)
        let jump = 0xBF82_0000 | ((to as i32 - from as i32 - 4) / 4) as i16 as u16 as u32;
        *source.code.get_mut(from as usize / 4)? = jump;
        *source.image.get_mut(from as usize / 4)? = jump;
        self.runs(self.new_one(format!("{}-{from:x}-{to:x}", p.name), Arc::new(source), p.images.clone(), p.cut, Whose::Games))
    }
    /// The same vertex program where its triangles are cut by a plane.
    pub fn cut(&self, p: &'static Program) -> &'static Program {
        if p.cut {
            return p;
        }
        if let Some(o) = p.others.read().iter().find(|o| o.cut && o.images == p.images) {
            return o;
        }
        let o = self.new_one(p.name.clone(), p.source.clone(), p.images.clone(), true, Whose::Games);
        p.others.write().push(o);
        self.seen.lock().sees([format!("{} cut 1", p.name)]);
        o
    }

    /// The one of the port's own that stands in for a program of the game's (`FLAT`). None: there is none for it, or it isn't ready yet. (Nobody waits for it: the game's is drawn with until a helper has it.)
    pub fn by_hand(&self, p: &'static Program) -> Option<&'static Program> {
        let o = self.hand_of(p)?;
        o.there.load(Acquire).then_some(o)
    }
    fn hand_of(&self, p: &'static Program) -> Option<&'static Program> {
        let s = p.shader.get()?.as_ref()?;
        *p.by_hand.get_or_init(|| {
            if p.hand || !FLAT.contains(&&p.name[..]) {
                return None;
            }
            if !fits(&p.source, p.cut, s) {
                gpu::say(1, &format!("the program {} isn't laid out as the one written by hand for it: the game's is drawn with", p.name));
                return None;
            }
            let o = self.new_one(p.name.clone(), p.source.clone(), p.images.clone(), false, Whose::Hand);
            self.ask(Task::Program(o), 1);
            Some(o)
        })
    }
    /// The same of a vertex program for a pass in which large squares are worked out by blocks (`blocks`), where the card can.
    pub fn by_blocks(&self, p: &'static Program) -> Option<&'static Program> {
        let o = *p.by_blocks.get_or_init(|| {
            if self.g.caps.coarse == 0 || p.source.stage != Stage::Vertex || p.by_hand.get()?.is_none() {
                return None;
            }
            let o = self.new_one(p.name.clone(), p.source.clone(), p.images.clone(), false, Whose::Blocks);
            self.ask(Task::Program(o), 1);
            Some(o)
        });
        o.filter(|o| o.there.load(Acquire))
    }
    /// The name in the store of a program's pipeline or part of pipelines, for these values of its specialization constants.
    fn name(&self, u: &Use, kind: u8, values: &[u32]) -> [u8; 32] {
        let mut n = [0; 32];
        n[..8].copy_from_slice(&self.mark.to_le_bytes());
        n[8..16].copy_from_slice(&u.program().hash.to_le_bytes());
        n[16..19].copy_from_slice(&[kind, u.flip, u.dual as u8]);
        n[20..24].copy_from_slice(&u.missing.to_le_bytes());
        n[24..].copy_from_slice(&fnv(values.len() as u64, values).to_le_bytes());
        n
    }
    /// What the store has under a name of ours, made of the pieces kept there; else made anew, its name kept.
    fn known_or<T>(&self, name: &[u8], known: impl FnOnce(&[u8]) -> Option<T>, key: impl FnOnce(&T) -> Option<&[u8]>, make: impl FnOnce() -> Option<T>) -> Option<T> {
        let Some(s) = &self.store else { return make() };
        if let Some(x) = s.key(name).and_then(|k| known(&k)) {
            return Some(x);
        }
        self.tell_new(|| {
            let h = name.get(8..16).map_or(0, |h| u64::from_le_bytes(h.try_into().unwrap()));
            let kind = ["a pixel program's part", "a vertex program's part", "a vertex program's part for lines", "a compute program", "a whole pipeline", "a vertex program for its corners", "a compute program for many runs"];
            match name {
                n if n.len() == 32 && n[..8] == self.mark.to_le_bytes() => format!("{} is made: {h:016x}, words {:x?}", kind.get(n[16] as usize).unwrap_or(&"?"), &n[17..]),
                _ => format!("a whole pipeline is made ({h:016x})"),
            }
        });
        let x = make()?;
        if let Some(k) = key(&x) {
            s.keep_key(name, k);
        }
        Some(x)
    }
    /// For tests: what play still makes though everything was prepared before.
    fn tell_new(&self, what: impl FnOnce() -> String) {
        if DRAWN.load(Relaxed) && self.is_prepared() {
            gpu::say(0, &format!("new though all was prepared: {}", what()));
        }
    }
    pub fn shader<'a>(&self, p: &'a Program) -> Option<&'a Shader> {
        p.shader
            .get_or_init(|| {
                let name = [self.mark.to_le_bytes(), p.hash.to_le_bytes()].concat();
                if let Some(s) = self.store.as_ref().and_then(|s| Shader::from_said(&s.said(&name)?)) {
                    return Some(s);
                }
                self.translated_now.fetch_add(1, Relaxed);
                if !p.hand {
                    self.tell_new(|| format!("the program {} ({:016x}, {} of its pictures of other shapes{}) is translated", p.name, p.hash, p.images.len(), if p.cut { ", cut" } else { "" }));
                }
                let v = Variant { images: p.images.clone(), cut: p.cut, ..Default::default() };
                let mut s = p.source.translate(&self.options, &v).map_err(|e| gpu::say(1, &format!("program {} can't be translated: {e} (three of the game's can't, and nothing draws with those)", p.name))).ok()?;
                let words = std::mem::take(&mut s.spirv);
                *p.words.lock() = if p.hand { self.hand_words(p, &s, words)? } else { words };
                if let Some(x) = &self.store {
                    x.keep_said(&name, &s.said());
                }
                Some(s)
            })
            .as_ref()
    }
    /// How long its translation is, in words, before the driver has it.
    pub fn length(&self, p: &Program) -> usize {
        self.shader(p).map_or(0, |_| p.words.lock().len())
    }
    /// Its translated words, for the driver: nobody else keeps them. (Those of all 11,000 programs are a gigabyte, and the driver holds a copy of its
    /// own as long as there is a module. Found by another port of the author's in itself first.)
    fn words(&self, p: &Program) -> Option<Vec<u32>> {
        self.shader(p)?;
        let w = std::mem::take(&mut *p.words.lock());
        if w.is_empty() { self.words_anew(p) } else { Some(w) }
    }
    /// The same, translated once more.
    pub fn words_anew(&self, p: &Program) -> Option<Vec<u32>> {
        let v = Variant { images: p.images.clone(), cut: p.cut, ..Default::default() };
        let mut s = p.source.translate(&self.options, &v).ok()?;
        let words = std::mem::take(&mut s.spirv);
        if p.hand { self.hand_words(p, &s, words) } else { Some(words) }
    }
    /// The words of one written by hand; `theirs`: the game's, translated.
    fn hand_words(&self, p: &Program, s: &Shader, theirs: Vec<u32>) -> Option<Vec<u32>> {
        let w = in_place(&p.source, s, &theirs, p.blocks);
        if w.is_none() {
            gpu::say(1, &format!("the program {} isn't built as it was: its depth stays its own", p.name));
        }
        w
    }
    fn module<'a>(&self, p: &'a Program) -> Option<&'a Module> {
        p.module.get_or_init(|| self.g.module(&self.words(p)?).map_err(|e| gpu::say(2, &format!("program {}: {e}", p.name))).ok()).as_ref()
    }
    /// A compute program's pipeline; waits for it if it isn't done.
    pub fn compute(&self, p: &'static Program) -> Option<&'static Pipeline> {
        p.compute.get_or_init(|| self.make_compute(p)).as_ref()
    }
    fn make_compute(&self, p: &'static Program) -> Option<Pipeline> {
        let lanes = if self.shader(p)?.wave64 { 64 } else { self.options.subgroup_size };
        self.made.fetch_add(1, Relaxed);
        let make = || {
            let m = self.g.module(&self.words(p)?).map_err(|e| gpu::say(2, &format!("program {}: {e}", p.name))).ok()?;
            self.g.compute(&m, lanes).map_err(|e| gpu::say(2, &format!("program {}: {e}", p.name))).ok()
        };
        self.known_or(&self.name(&Use::plain(p), COMPUTE, &[]), |k| self.g.compute_known(k, lanes), |x| x.key(), make)
    }
    /// Has a program made, so that the store has it, and lets go of it: for a first start, where all there are are made and none is drawn with. One the store has already is left alone. False: it can't be made.
    pub fn keep(&self, p: &'static Program) -> bool {
        let kind = match p.source.stage {
            Stage::Compute => COMPUTE,
            Stage::Pixel => PIXEL_PART,
            _ => FRONT_PART,
        };
        if kind == COMPUTE {
            return self.has(&self.name(&Use::plain(p), kind, &[])) || self.make_compute(p).is_some();
        }
        if !self.g.caps.parts {
            return self.ready(p);
        }
        self.keep_part(Use::plain(p), kind, 0)
    }
    /// Whether the store has something of this name. (Without a store nobody knows, and it is made: the driver finds it in its own.)
    fn has(&self, name: &[u8]) -> bool {
        self.store.as_ref().is_some_and(|s| s.has_key(name))
    }
    fn keep_part(&self, u: Use, kind: u8, formats: u32) -> bool {
        let values = self.format_values(formats);
        let name = self.name(&u, kind, &values);
        if self.has(&name) {
            return true;
        }
        let p = u.program();
        let make = || {
            let words = if u.is_plain() {
                self.words(p).ok_or("no translation")?
            } else {
                let v = Variant { missing_inputs: u.missing, flip_targets: u.flip, dual: u.dual, images: p.images.clone(), cut: p.cut, ..Default::default() };
                p.source.translate(&self.options, &v)?.spirv
            };
            let m = self.g.module(&words)?;
            let d = part_desc(&m, kind, &values);
            if kind == PIXEL_PART { self.g.part_pixel(&d) } else { self.g.part_front(&d) }
        };
        match make() {
            Ok(x) => {
                if let Some((s, k)) = self.store.as_ref().zip(x.key()) {
                    s.keep_key(&name, k);
                }
                true
            }
            Err(e) => {
                gpu::say(2, &format!("program {}: {e}", p.name));
                false
            }
        }
    }
    /// The same for what else a program may turn out to be once it is drawn with, which nothing in its package says: a vertex program cut by a plane; a pixel program with two outputs that blends
    /// with the second; one whose pictures aren't of the shape its code suggests (`other_shapes`), a compute program too. Some 900 for all programs of the game. Without them a first session, with every
    /// program its packages tell of made before, still met 57 of them in eight places, and some held a frame up, by 20 to 300 ms (2026-12-26, `pt1`).
    pub fn keep_others(&self, p: &'static Program) {
        let Some(x) = self.shader(p) else { return };
        if !self.g.caps.parts && p.source.stage != Stage::Compute {
            return;
        }
        let form = |images: Images, cut: bool| self.new_one(p.name.clone(), p.source.clone(), images, cut, Whose::Games);
        match p.source.stage {
            Stage::Vertex => _ = self.keep(form(p.images.clone(), true)),
            Stage::Pixel => {
                let shapes = other_shapes(x.images.iter().map(|i| (i.1.resource, i.1.shape, i.1.class)).collect());
                for q in std::iter::once(p).chain(shapes.into_iter().map(|l| form(l, p.cut))) {
                    self.keep(q);
                    if x.targets == 3 {
                        self.keep_part(Use { dual: true, ..Use::plain(q) }, PIXEL_PART, 0);
                    }
                }
            }
            // (Four of 8,567.)
            Stage::Compute => {
                let shapes = other_shapes(x.images.iter().map(|i| (i.1.resource, i.1.shape, i.1.class)).collect());
                shapes.into_iter().for_each(|l| _ = self.keep(form(l, p.cut)));
            }
        }
    }
    /// A vertex program as one that leaves its corners, for ray tracing: made for the store like the others.
    pub fn keep_corners(&self, p: &'static Program) {
        if p.source.stage == Stage::Vertex && !self.has(&self.name(&Use::plain(p), CORNERS, &[])) {
            self.make_corners(p);
        }
    }
    /// A pipeline's line in `FORMATS`: the hashes of its two programs in the forms they had, then what else it depends on.
    fn drawn_line(&self, k: &Key) -> String {
        // SAFETY: programs are never freed; the key was made from references to them.
        let (v, p) = unsafe { (&*(k.vertex as *const Program), (k.pixel as *const Program).as_ref()) };
        let hash = |h: u64| [(h >> 32) as u32, h as u32];
        let mut w: Vec<u32> = [hash(v.hash), hash(p.map_or(0, |p| p.hash)), [k.mask, k.depth.0 as u32], [k.topology as u32, k.lines as u32]].concat();
        w.extend(k.blend);
        w.extend(k.colors.map(|c| c.0 as u32));
        while w.last() == Some(&0) {
            w.pop();
        }
        format!("{} drawn {}", v.name, w.iter().map(|w| format!("{w:x}")).collect::<Vec<_>>().join(" "))
    }
    /// All pipelines the lines know, for a card that can't join them from parts, once all programs are there in all their forms (`keep_others`). For the others there is nothing to do.
    pub fn drawn(&self) -> Vec<Key> {
        if self.g.caps.parts { Vec::new() } else { self.lines_drawn() }
    }
    /// Those whose pixel program has one of these names: steps in whose place something else is drawn (`with_pixel`).
    pub fn drawn_by(&self, names: &[&str]) -> Vec<Key> {
        // SAFETY: programs are never freed; the keys were made from references to them.
        self.lines_drawn().into_iter().filter(|k| unsafe { (k.pixel as *const Program).as_ref() }.is_some_and(|p| names.contains(&&p.name[..]))).collect()
    }
    fn lines_drawn(&self) -> Vec<Key> {
        let lines: Vec<Vec<u32>> = self.seen.lock().formats.values().flatten().filter(|x| x.0 == "drawn").map(|x| x.1.clone()).collect();
        let by_hash = self.by_hash.lock();
        let key = |w: Vec<u32>| -> Option<Key> {
            let at = |i: usize| w.get(i).copied().unwrap_or(0);
            let program = |i: usize| match (at(i) as u64) << 32 | at(i + 1) as u64 {
                0 => Some(0),
                h => by_hash.get(&h).map(|p| *p as *const Program as usize),
            };
            Some(Key {
                vertex: program(0).filter(|v| *v != 0)?,
                pixel: program(2)?,
                blend: std::array::from_fn(|i| at(8 + i)),
                mask: at(4),
                colors: std::array::from_fn(|i| Format(at(16 + i) as _)),
                depth: Format(at(5) as _),
                topology: *Topology::ALL.get(at(6) as usize)?,
                lines: at(7) != 0,
                formats: [0; 2],
            })
        };
        lines.into_iter().filter_map(key).collect()
    }
    /// Has one of them made for the store, and lets go of it.
    pub fn keep_drawn(&self, k: &Key) {
        if let Err(e) = self.make(k, false) {
            gpu::say(2, &e);
        }
    }
    /// Has one of them made with another pixel program, one of the port's (its words), and lets go of it.
    pub fn keep_with_pixel(&self, k: &Key, pixel: &[u32]) {
        if let Err(e) = self.with_pixel(&Planned { key: *k, made: OnceLock::new(), better: OnceLock::new() }, pixel) {
            gpu::say(2, &e);
        }
    }
    /// All that `ready_as_seen` makes, for a first start: each is let go of once the store has it.
    pub fn keep_as_seen(&self, p: &'static Program) {
        let (mut its, l) = self.as_seen(p);
        // (And those of ours that stand in for some of them.)
        let hands: Vec<_> = its.iter().filter(|p| self.shader(p).is_some()).filter_map(|p| self.hand_of(p)).collect();
        its.extend(hands);
        for p in its {
            self.keep(p);
            for (part, words) in &l {
                if part == "many" {
                    if !self.has(&self.name(&Use::plain(p), MANY, &[])) {
                        self.make_many(p);
                    }
                    continue;
                }
                if !self.g.caps.parts {
                    continue;
                }
                let (u, kind, formats) = match &part[..] {
                    "variant" => (variant_use(p, words), PIXEL_PART, 0),
                    "pixel" => (Use::plain(p), PIXEL_PART, self.formats_of(words)),
                    "lines" => (Use::plain(p), LINES_PART, self.formats_of(words)),
                    "front" => (Use::plain(p), FRONT_PART, self.formats_of(words)),
                    _ => continue,
                };
                self.keep_part(u, kind, formats);
            }
        }
    }
    /// A draw's pipeline with another pixel program than its own, one of the port's (its words).
    pub fn with_pixel(&self, x: &Planned, pixel: &[u32]) -> Result<Pipeline, String> {
        let k = &x.key;
        let v = x.programs().0;
        let mut d = PipelineDesc { depth: k.depth, colors: k.colors, topology: k.topology, samples: 1, clamp_depth: true, ..Default::default() };
        for i in 0..8 {
            d.blend[i] = blend(k.blend[i], (k.mask >> (4 * i) & 15) as u8);
        }
        let what: Vec<u32> = [k.mask, k.topology as u32, k.depth.0 as u32].into_iter().chain(k.blend).chain(k.colors.map(|c| c.0 as u32)).chain(self.name(&Use::plain(v), WHOLE, &[]).map(|b| b as u32)).collect();
        let name = [self.mark, fnv(1, &what), fnv(2, pixel), CORNERS as u64].map(u64::to_le_bytes).concat();
        let nothing = self.g.no_module();
        let known = PipelineDesc { vertex: Some(&nothing), pixel: Some(&nothing), ..d };
        let mut failed = String::new();
        let make = || {
            let make = || self.g.graphics(&PipelineDesc { vertex: Some(self.module(v).ok_or("no vertex program")?), pixel: Some(&self.g.module(pixel)?), ..d });
            make().map_err(|e: String| failed = e).ok()
        };
        self.known_or(&name, |k| self.g.graphics_known(&known, k), |x| x.key(), make).ok_or(failed)
    }
    /// Whether the vertex programs are wanted for their corners too: those that are there are made so now, those that come as their packages are loaded.
    pub fn want_corners(&self, on: bool) {
        if !self.corners_on.swap(on, Relaxed) && on {
            let l: Vec<&'static Program> = self.by_hash.lock().values().copied().collect();
            l.into_iter().for_each(|p| self.corners_ahead(p));
        }
    }
    fn corners_ahead(&self, p: &'static Program) {
        if p.source.stage == Stage::Vertex && !p.cut && self.corners_on.load(Relaxed) && !p.corners_asked.swap(true, Relaxed) {
            self.ask(Task::Corners(p), 1);
        }
    }
    /// A vertex program as one that leaves its corners (`shaders::Variant::corners`), if it is made by now; else a helper begins with it.
    pub fn corners(&self, p: &'static Program) -> Option<&'static Pipeline> {
        if p.corners.get().is_none() && !p.corners_asked.swap(true, Relaxed) {
            self.ask(Task::Corners(p), 0);
        }
        p.corners.get()?.as_ref()
    }
    fn make_corners(&self, p: &'static Program) -> Option<Pipeline> {
        let make = || {
            let v = Variant { images: p.images.clone(), corners: true, ..Default::default() };
            self.made.fetch_add(1, Relaxed);
            let r = p.source.translate(&self.options, &v).and_then(|s| self.g.module(&s.spirv)).and_then(|m| self.g.compute(&m, 0));
            r.map_err(|e| gpu::say(1, &format!("program {} for its corners: {e}", p.name))).ok()
        };
        self.known_or(&self.name(&Use::plain(p), CORNERS, &[]), |k| self.g.compute_known(k, 0), |x| x.key(), make)
    }
    /// A compute program in the form that does many small runs as one (`shaders::Variant::many`), if it is made by now; else a helper begins with it, and until then each goes by itself.
    pub fn many(&self, p: &'static Program) -> Option<&'static Pipeline> {
        if p.many.get().is_none() && !p.many_asked.swap(true, Relaxed) {
            self.seen.lock().sees([format!("{} many 1", p.name)]);
            // (Before all that may be wanted some time: this one is, in every frame.)
            self.tasks.lock()[1].push_front(Task::Many(p));
            self.more[1].notify_one();
        }
        p.many.get()?.as_ref()
    }
    /// Whether it reads its constants at places known beforehand, without which it isn't made for many runs. (For the examples.)
    pub fn constants_known(&self, p: &'static Program) -> bool {
        self.shader(p).is_some_and(|s| s.constants.iter().all(|c| c.bytes.is_some()))
    }
    /// Whether the driver takes a program for many runs, made at once. (For the examples: play asks for them with `many`.)
    pub fn takes_many(&self, p: &'static Program) -> bool {
        self.make_many(p).is_some()
    }
    fn make_many(&self, p: &'static Program) -> Option<Pipeline> {
        let s = self.shader(p)?;
        // (Few work out places in their constants: those stay as they are.)
        if s.constants.iter().any(|c| c.bytes.is_none()) {
            return None;
        }
        let lanes = if s.wave64 { 64 } else { self.options.subgroup_size };
        let make = || {
            let v = Variant { images: p.images.clone(), many: true, ..Default::default() };
            self.made.fetch_add(1, Relaxed);
            let r = p.source.translate(&self.options, &v).and_then(|s| self.g.module(&s.spirv)).and_then(|m| self.g.compute(&m, lanes));
            r.map_err(|e| gpu::say(1, &format!("program {} for many runs: {e}", p.name))).ok()
        };
        self.known_or(&self.name(&Use::plain(p), MANY, &[]), |k| self.g.compute_known(k, lanes), |x| x.key(), make)
    }
    /// The words of a program for a special use, given to the driver.
    fn variant(&self, u: Use) -> Option<&'static Module> {
        if let Some(m) = self.variants.lock().get(&u) {
            return m.as_ref();
        }
        let p = u.program();
        let v = Variant { missing_inputs: u.missing, flip_targets: u.flip, dual: u.dual, images: p.images.clone(), ..Default::default() };
        self.translated_now.fetch_add(1, Relaxed);
        let m = p.source.translate(&self.options, &v).and_then(|s| self.g.module(&s.spirv)).map_err(|e| gpu::say(2, &format!("program {}: {e}", p.name))).ok();
        self.variants.lock().entry(u).or_insert_with(|| Box::leak(Box::new(m))).as_ref()
    }
    fn module_of(&self, u: Use) -> Option<&'static Module> {
        if u.is_plain() { self.module(u.program()) } else { self.variant(u) }
    }
    /// Has a pixel program's variant made, with its part of pipelines (as `FORMATS` notes them: `<name> variant <missing> <flip>
    /// <dual>`), so that it is kept for the next start.
    pub fn ready_variant(&self, p: &'static Program, words: &[u32]) -> bool {
        let u = variant_use(p, words);
        if self.g.caps.parts { self.part(u, PIXEL_PART, 0).is_some() } else { self.variant(u).is_some() }
    }

    /// A draw's pipeline; a helper begins making it if it is new.
    #[inline]
    pub fn graphics(&self, k: &Key) -> &'static Planned {
        // SAFETY: this thread's own, and nothing called here comes back to it. (They stay for good.)
        PIPELINES.with(|l| unsafe { (*l.get()).get(k, 0, || Some(self.planned(k))) }).unwrap_or_else(|| self.planned(k))
    }
    fn planned(&self, k: &Key) -> &'static Planned {
        if let Some(p) = self.pipelines.read().get(k) {
            return p;
        }
        let mut l = self.pipelines.write();
        if let Some(p) = l.get(k) {
            return p;
        }
        let s: &'static Planned = Box::leak(Box::new(Planned { key: *k, made: OnceLock::new(), better: OnceLock::new() }));
        l.insert(*k, s);
        drop(l);
        self.ask(Task::Planned(s), 0);
        if k.formats != [0; 2] {
            self.ask(Task::Better(s), 1);
        }
        let (v, p) = s.programs();
        std::iter::once(v).chain(p).for_each(|p| self.is_used(p));
        s
    }
    /// Whether the form for its buffers' formats was made before anybody played. One that wasn't isn't made while the game runs: what it is for draws all the same with the form that reads them, a little
    /// slower on the card, and the driver at work beside the game holds up whoever else asks it for something. It is noted, and the next preparing has it. (Until 2026-12-29 helpers made them in play;
    /// after two other ports of the author's, ff9a465 and 41b49cc. Without a store nothing was made before, as in some tests: then as it was.)
    fn better_is_there(&self, k: &Key) -> bool {
        if self.store.is_none() || !self.is_prepared() {
            return true;
        }
        // SAFETY: programs are never freed; the key was made from references to them.
        let (v, p): (&'static Program, Option<&'static Program>) = unsafe { (&*(k.vertex as *const Program), (k.pixel as *const Program).as_ref()) };
        let kinds = if self.g.caps.parts { [if k.lines { LINES_PART } else { FRONT_PART }, PIXEL_PART] } else { return false };
        let mut lacks = Vec::new();
        for (p, kind, f) in [(Some(v), kinds[0], k.formats[0]), (p, kinds[1], k.formats[1])] {
            let Some(p) = p.filter(|_| f != 0) else { continue };
            let values = self.format_values(f);
            if !self.has(&self.name(&Use::plain(p), kind, &values)) {
                let what = match kind { PIXEL_PART => "pixel", LINES_PART => "lines", _ => "front" };
                lacks.push(format!("{} {what} {}", p.name, values.iter().map(|w| format!("{w:x}")).collect::<Vec<_>>().join(" ")));
            }
        }
        let there = lacks.is_empty();
        if !there {
            self.seen.lock().sees(lacks);
        }
        there
    }
    /// The number of a list of format words (0: none).
    pub fn formats_of(&self, w: &[u32]) -> u32 {
        if w.is_empty() {
            return 0;
        }
        if w.len() > 16 {
            return self.numbered(w);
        }
        let mut key = ([0; 16], w.len());
        key.0[..w.len()].copy_from_slice(w);
        // SAFETY: this thread's own, and nothing called here comes back to it. (Numbers stay for good.)
        WORDS.with(|l| unsafe { (*l.get()).get(&key, 0, || Some(self.numbered(w))) }).unwrap_or(0)
    }
    fn numbered(&self, w: &[u32]) -> u32 {
        if let Some(&n) = self.formats.read().1.get(w) {
            return n;
        }
        let mut l = self.formats.write();
        if let Some(&n) = l.1.get(w) {
            return n;
        }
        let x: Arc<[u32]> = Arc::from(w);
        let n = l.0.len() as u32;
        l.0.push(x.clone());
        l.1.insert(x, n);
        n
    }
    fn format_values(&self, n: u32) -> Arc<[u32]> {
        self.formats.read().0.get(n as usize).cloned().unwrap_or_else(|| Arc::from([]))
    }
    /// Has a program's part of pipelines made for these format words (`front`, `lines` or `pixel`, as `FORMATS` has them).
    pub fn ready_with(&self, p: &'static Program, part: &str, words: &[u32]) -> bool {
        let kind = match part {
            "pixel" => PIXEL_PART,
            "lines" => LINES_PART,
            "front" => FRONT_PART,
            // (Written by another version of the port, which knew more kinds.)
            _ => return false,
        };
        self.g.caps.parts && self.part(Use::plain(p), kind, self.formats_of(words)).is_some()
    }
    /// Whether the store has all of it that can be made without a draw.
    fn on_disk(&self, p: &'static Program) -> bool {
        let kind = match p.source.stage {
            Stage::Compute => COMPUTE,
            _ if !self.g.caps.parts => return false,
            Stage::Pixel => PIXEL_PART,
            _ => FRONT_PART,
        };
        LEAVE.load(Relaxed) > 0 && self.store.as_ref().is_some_and(|s| s.has_key(&self.name(&Use::plain(p), kind, &[])))
    }
    /// These, by name, are about to be used: those that wait on the disk (`LEAVE`) are taken from there by the helpers. How many that are.
    pub fn soon_by_name(&self, names: impl Iterator<Item = &'static str>) -> usize {
        let names: HashSet<&str> = names.collect();
        let l: Vec<&'static Program> = self.by_hash.lock().values().copied().filter(|p| !p.hand && !p.cut && p.images.is_empty() && names.contains(&p.name[..])).collect();
        let left = l.iter().filter(|p| !p.used.load(Relaxed) && !p.there.load(Relaxed));
        let asked = left.map(|p| {
            p.asked.store(true, Relaxed);
            self.ask(Task::Program(p), 1);
        });
        asked.count()
    }
    /// A program the game will use soon.
    pub fn soon(&self, p: &'static Program) {
        if !p.asked.swap(true, Relaxed) {
            let used = self.seen.lock().used.contains(&p.name);
            let (leave, there) = (LEAVE.load(Relaxed), self.on_disk(p));
            let leave = if leave == 1 && short_of_memory() { 2 } else { leave };
            // (One finished on the disk stays there until somebody asks: it is there in less than a millisecond then, and the driver keeps a quarter of a megabyte for each it has. A place in the city
            // names some 4,000 that nobody was ever seen to use. Those aren't made either as long as nobody asks, where a list says what play uses: while the driver makes others, one that is needed waits
            // for it, up to a tenth of a second, and a first session made 1,400 of them during the opening film alone, 2026-12-26.)
            let wanted = if used { leave < 2 || !there } else { !there && (leave == 0 || !self.listed) };
            if wanted {
                self.ask(Task::Program(p), if used { 1 } else { 2 });
            } else {
                self.left_there.fetch_add(1, Relaxed);
                return;
            }
        }
        self.corners_ahead(p);
    }

    /// A program's part of pipelines (with the values of its specialization constants, numbered by `formats_of`), made now if it isn't yet.
    fn part(&self, u: Use, kind: u8, formats: u32) -> Option<Arc<Part>> {
        let key = (u, kind, formats);
        if let Some(p) = self.parts.read().get(&key) {
            return Some(p.clone());
        }
        let (values, none) = (self.format_values(formats), self.g.no_module());
        let make = || {
            let d = part_desc(self.module_of(u)?, kind, &values);
            if kind == PIXEL_PART { self.g.part_pixel(&d) } else { self.g.part_front(&d) }.map_err(|e| gpu::say(2, &format!("program {} for formats {values:x?}: {e}", u.program().name))).ok()
        };
        let p = Arc::new(self.known_or(&self.name(&u, kind, &values), |k| self.g.part_known(&part_desc(&none, kind, &values), k), |x| x.key(), make)?);
        Some(self.parts.write().entry(key).or_insert(p).clone())
    }

    /// A draw's pipeline joined from parts of its programs; `formats`: the numbers of their format words (0: read while running).
    fn join(&self, d: &PipelineDesc, (vertex, pixel): (Use, Option<Use>), formats: [u32; 2]) -> Result<Pipeline, String> {
        let input = {
            let mut l = self.inputs.lock();
            match l.get(&d.topology) {
                Some(p) => p.clone(),
                None => {
                    let p = Arc::new(self.g.part_input(&PipelineDesc { topology: d.topology, ..Default::default() })?);
                    l.insert(d.topology, p.clone());
                    p
                }
            }
        };
        let front = self.part(vertex, if d.wireframe { LINES_PART } else { FRONT_PART }, formats[0]).ok_or("no part of the vertex program")?;
        let pixel = match pixel {
            Some(u) => self.part(u, PIXEL_PART, formats[1]),
            None => self.no_pixel.get_or_init(|| self.g.part_pixel(&PipelineDesc { samples: 1, ..Default::default() }).map(Arc::new).map_err(|e| gpu::say(2, &e)).ok()).clone(),
        }
        .ok_or("no part of the pixel program")?;
        let output = {
            let mut formats = [Format::NONE; 9];
            formats[..8].copy_from_slice(&d.colors);
            formats[8] = d.depth;
            let key = (formats, d.blend);
            let mut l = self.outputs.lock();
            match l.get(&key) {
                Some(p) => p.clone(),
                None => {
                    let p = Arc::new(self.g.part_output(&PipelineDesc { colors: d.colors, depth: d.depth, blend: d.blend, samples: 1, ..Default::default() })?);
                    l.insert(key, p.clone());
                    p
                }
            }
        };
        self.g.join([input, front, pixel, output])
    }

    /// `better`: with the programs made for the draw's formats (`Key::formats`).
    fn make(&self, k: &Key, better: bool) -> Result<Pipeline, String> {
        // SAFETY: programs are never freed; the key was made from references to them.
        let (v, p): (&'static Program, Option<&'static Program>) = unsafe { (&*(k.vertex as *const Program), (k.pixel as *const Program).as_ref()) };
        let none = |p: &Program| format!("program {}: not there", p.name);
        let vs = self.shader(v).ok_or_else(|| none(v))?;
        // (What lies beyond the near or far plane is drawn with the depth held there.)
        let mut d = PipelineDesc { depth: k.depth, colors: k.colors, topology: k.topology, samples: 1, wireframe: k.lines, clamp_depth: true, ..Default::default() };
        let mut written = 0;
        let (vertex, mut pixel) = (Use::plain(v), None);
        if let Some(p) = p {
            let ps = self.shader(p).ok_or_else(|| none(p))?;
            written = ps.targets;
            let mut flip = 0u8;
            for i in 0..8 {
                if ps.targets >> i & 1 != 0 && k.colors[i] != Format::NONE && whole(k.colors[i]) != (ps.whole_targets >> i & 1 != 0) {
                    flip |= 1 << i;
                }
            }
            // (Blending with the program's second colour: factors 16 to 19.)
            let b = blend(k.blend[0], 15);
            let dual = b.enable && b.color[..2].iter().chain(&b.alpha[..2]).any(|f| (16..=19).contains(f)) && ps.targets & 2 != 0;
            let u = Use { missing: ps.inputs & !vs.outputs, flip, dual, ..Use::plain(p) };
            if !u.is_plain() {
                // (Met in play: noted, so that it is made ahead where all is made anew.)
                self.seen.lock().sees([format!("{} variant {:x} {flip:x} {}", p.name, u.missing, dual as u8)]);
            }
            pixel = Some(u);
        }
        for i in 0..8 {
            let mask = k.mask >> (4 * i) & 15;
            d.blend[i] = blend(k.blend[i], if written >> i & 1 != 0 { mask as u8 } else { 0 });
            if k.colors[i] == Format::NONE || whole(k.colors[i]) {
                d.blend[i].enable = false;
            }
        }
        self.made.fetch_add(1, Relaxed);
        // (Formats only for the program as it is: a variant is another translation.)
        let formats = if better { [k.formats[0], if pixel.is_some_and(|u| u.is_plain()) { k.formats[1] } else { 0 }] } else { [0; 2] };
        let (vc, pc) = (self.format_values(formats[0]), self.format_values(formats[1]));
        // (For development, GPU_STATISTICS=1: what the driver makes of a vertex program with its formats, against without.)
        if better && formats[0] != 0 && self.g.caps.parts {
            let kind = if d.wireframe { LINES_PART } else { FRONT_PART };
            let st = |f: u32| self.part(vertex, kind, f).map(|x| x.statistics()).unwrap_or_default().replace('\n', " ");
            let with = st(formats[0]);
            if !with.is_empty() {
                gpu::say(0, &format!("program {} with formats {:x?}: {with}; read while running: {}", v.name, self.format_values(formats[0]), st(0)));
            }
        }
        // (Of parts where the device can. One that can't be joined is made in one piece.)
        // (Nor one for a pass with an image of rates: all its parts would have to be made for that.)
        d.coarse = v.blocks;
        let joined = (self.g.caps.parts && !d.coarse).then(|| self.join(&d, (vertex, pixel), formats));
        if let Some(Err(e)) = &joined {
            gpu::say(1, &format!("{} with {}: {e}. It is made in one piece", v.name, p.map_or("no pixel program", |p| &p.name)));
        }
        let r = if let Some(Ok(x)) = joined {
            Ok(x)
        } else {
            (d.vertex_constants, d.pixel_constants) = (&vc, &pc);
            let name = {
                let what = [k.mask, k.topology as u32, k.lines as u32, k.depth.0 as u32].into_iter().chain(k.blend).chain(k.colors.map(|c| c.0 as u32)).collect::<Vec<u32>>();
                let l: Vec<[u8; 32]> = [(vertex, &vc)].into_iter().chain(pixel.map(|u| (u, &pc))).map(|(u, w)| self.name(&u, WHOLE, w)).collect();
                let all = l.as_flattened().iter().map(|b| *b as u32).chain(what).collect::<Vec<u32>>();
                [self.mark, fnv(1, &all), fnv(2, &all)].map(u64::to_le_bytes).concat()
            };
            let nothing = self.g.no_module();
            let known = PipelineDesc { vertex: Some(&nothing), pixel: pixel.map(|_| &nothing), ..d };
            let mut failed = String::new();
            let make = || {
                let make = || -> Result<Pipeline, String> {
                    let pixel = pixel.map(|u| self.module_of(u).ok_or_else(|| none(u.program()))).transpose()?;
                    self.g.graphics(&PipelineDesc { vertex: Some(self.module(v).ok_or_else(|| none(v))?), pixel, ..d })
                };
                make().map_err(|e| failed = e).ok()
            };
            self.known_or(&name, |k| self.g.graphics_known(&known, k), |x| x.key(), make).ok_or(failed)
        };
        if !better && r.is_ok() && (DRAWN.load(Relaxed) || !self.g.caps.parts) {
            let l = self.drawn_line(k);
            self.seen.lock().sees([l]);
        }
        if better && r.is_ok() {
            let words = |w: &[u32]| w.iter().map(|w| format!("{w:x}")).collect::<Vec<_>>().join(" ");
            let front = (!vc.is_empty()).then(|| format!("{} {} {}", v.name, if k.lines { "lines" } else { "front" }, words(&vc)));
            let pixel = p.filter(|_| formats[1] != 0).map(|p| format!("{} pixel {}", p.name, words(&pc)));
            self.seen.lock().sees(front.into_iter().chain(pixel));
        }
        r.map_err(|e| format!("{} with {}: {e}", v.name, p.map_or("no pixel program", |p| &p.name)))
    }
}

impl Seen {
    /// A line of `FORMATS`. False: it is known already, or none.
    fn formats_line(&mut self, l: &str) -> bool {
        let w: Vec<&str> = l.split_whitespace().collect();
        if w.len() < 3 || !self.lines.insert(l.to_string()) {
            return false;
        }
        self.formats.entry(w[0].to_string()).or_default().push((w[1].to_string(), w[2..].iter().filter_map(|x| u32::from_str_radix(x, 16).ok()).collect()));
        true
    }
    /// New ones of these lines are noted, each once.
    fn sees(&mut self, l: impl IntoIterator<Item = String>) {
        let new: Vec<String> = l.into_iter().filter(|l| self.formats_line(l)).collect();
        self.note(FORMATS, &new);
    }
    fn uses(&mut self, name: &str) {
        if self.used.insert(name.to_string()) {
            self.note(USED, &[name.to_string()]);
        }
    }
    fn note(&self, file: &str, l: &[String]) {
        let Some(f) = self.folder.as_ref().filter(|_| !l.is_empty()) else { return };
        use std::io::Write;
        let text: String = l.iter().map(|l| format!("{l}\n")).collect();
        let _ = std::fs::OpenOptions::new().create(true).append(true).open(f.join(file)).and_then(|mut x| x.write_all(text.as_bytes()));
    }
}

/// Whether a format's numbers are whole ones.
pub fn whole(f: Format) -> bool {
    matches!(f.0, 3 | 4 | 7 | 8 | 12 | 14 | 17 | 18 | 25 | 30 | 32 | 36 | 38 | 42 | 43 | 50 | 52 | 57 | 59 | 62 | 64)
}

/// The console's word for a target's blending, and the target's channels.
fn blend(w: u32, mask: u8) -> Blend {
    let op = |v: u32| [1u8, 2, 4, 5, 3][(v & 7).min(4) as usize];
    let factor = |v: u32| (v & 31) as u8 + 1;
    let color = [factor(w), factor(w >> 8), op(w >> 5)];
    let alpha = if w >> 29 & 1 != 0 { [factor(w >> 16), factor(w >> 24), op(w >> 21)] } else { color };
    Blend { enable: w >> 30 & 1 != 0, color, alpha, mask }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_else_images_may_be() {
        let of = |a, b| vec![(4, a, Class::Float), (0, Shape::D2, Class::Float), (7, b, Class::Float)];
        let l = of(Shape::D3, Shape::Cube);
        assert_eq!(other_shapes(l), [of(Shape::D2, Shape::Cube), of(Shape::D3, Shape::D2Array), of(Shape::D2, Shape::D2Array)]);
        assert_eq!(other_shapes(vec![(1, Shape::D3, Class::Float)]), [vec![(1, Shape::D2, Class::Float)]]);
        assert!(other_shapes(vec![(0, Shape::D2Array, Class::Float)]).is_empty());
        assert_eq!(other_shapes(vec![(0, Shape::D2Array, Class::Uint), (1, Shape::D2, Class::Float)]), [vec![(0, Shape::D2Array, Class::Float), (1, Shape::D2, Class::Float)]]);
        let l = other_shapes(vec![(1, Shape::D3, Class::Float), (2, Shape::D3, Class::Float), (3, Shape::Cube, Class::Float)]);
        assert_eq!((l.len(), l.iter().filter(|x| x.iter().filter(|i| i.1 != Shape::D3 && i.1 != Shape::Cube).count() == 2).count()), (7, 3));
    }
}
