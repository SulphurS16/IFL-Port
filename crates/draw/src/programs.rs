//! Programs and pipelines. Each program is translated once; a draw's pipeline is joined from parts where the card can (`Caps::parts`):
//! each vertex and pixel program's part is made with it, ahead, and joining them at the first draw takes a fraction of a
//! millisecond. Elsewhere the whole pipeline is made then.

use crate::store::Store;
use gpu::{Blend, Format, Gpu, Module, Part, Pipeline, PipelineDesc, Topology};
use parking_lot::{Condvar, Mutex, RwLock};
use shaders::{Class, Options, Shader, Shape, Stage, Variant};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Arc, OnceLock};

/// What its images turned out to be, where that isn't what their use in the program suggests.
pub type Images = Vec<(u32, Shape, Class)>;

pub struct Program {
    /// Of all that makes it what it is.
    pub hash: u64,
    /// The hash of its code, as the tools name it.
    pub name: String,
    pub source: Arc<shaders::Program>,
    images: Images,
    shader: OnceLock<Option<Shader>>,
    module: OnceLock<Option<Module>>,
    /// A vertex program translated for the card's vertex input (`Variant::vertex_input`), where it has inputs.
    input: OnceLock<Option<Module>>,
    compute: OnceLock<Option<Pipeline>>,
    /// The same program for other kinds of images.
    others: RwLock<Vec<&'static Program>>,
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
    /// words in the record while running, which is the same, only slower. With it whether the card's vertex input gives its vertex
    /// program the vertex buffers' elements (`Commands::vertex_input`).
    better: OnceLock<Option<(Pipeline, bool)>>,
    /// For comparing (`inputs off` in a list of steps): the pipeline for the draw's formats whose vertex program reads its vertices
    /// itself, made when first asked for.
    fetching: OnceLock<Option<Pipeline>>,
    fetching_asked: std::sync::atomic::AtomicBool,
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
    /// The pipeline, made now if nobody has begun it; None: it can't be made.
    pub fn get(&'static self, p: &Programs) -> Option<&'static Pipeline> {
        self.get_input(p).map(|x| x.0)
    }
    /// The same, and whether its vertex program reads the card's vertex input.
    pub fn get_input(&'static self, p: &Programs) -> Option<(&'static Pipeline, bool)> {
        if let Some(Some((x, input))) = self.better.get().filter(|_| p.formats_on.load(Relaxed)) {
            if !*input || p.inputs_on.load(Relaxed) {
                return Some((x, *input));
            }
            // (For comparing: the same program for the formats, fetching for itself.)
            return self.fetching(p).map(|x| (x, false));
        }
        self.plain(p).map(|x| (x, false))
    }
    /// The pipeline for the draw's formats whose vertex program reads its vertices itself, once a helper has made it (asked for
    /// when first wanted); until then the plain one.
    pub fn fetching(&'static self, p: &Programs) -> Option<&'static Pipeline> {
        match self.fetching.get() {
            Some(Some(x)) => return Some(x),
            Some(None) => {}
            None => {
                if !self.fetching_asked.swap(true, Relaxed) {
                    p.ask(Task::Fetching(self), false);
                }
            }
        }
        self.plain(p)
    }
    /// The pipeline whose vertex program reads its vertices itself.
    pub fn plain(&self, p: &Programs) -> Option<&Pipeline> {
        if let Some(x) = self.made.get() {
            return x.as_ref();
        }
        let t = std::time::Instant::now();
        let r = self.made.get_or_init(|| p.make(&self.key, false).map(|x| x.0).map_err(|e| gpu::say(2, &e)).ok()).as_ref();
        p.waited.0.fetch_add(1, Relaxed);
        p.waited.1.fetch_add(t.elapsed().as_micros() as u64, Relaxed);
        r
    }
}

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
    /// The same, its vertex program reading its vertices itself (for comparing).
    Fetching(&'static Planned),
    Program(&'static Program),
}

pub struct Programs {
    g: &'static Gpu,
    options: Options,
    by_hash: Mutex<HashMap<u64, &'static Program>>,
    /// By where the game keeps its record of them.
    by_place: RwLock<HashMap<usize, &'static Program>>,
    /// The same places in their order, to find those in a stretch of memory.
    places: Mutex<BTreeSet<usize>>,
    fetches: RwLock<HashMap<usize, &'static Fetch>>,
    pipelines: RwLock<HashMap<Key, &'static Planned>>,
    /// Programs for a special use: with a vertex program that lacks some of their inputs, or with targets of another kind.
    variants: Mutex<HashMap<(usize, u32, u8, bool), &'static Option<Module>>>,
    /// What somebody waits for, and what will be wanted some time.
    tasks: Mutex<(VecDeque<Task>, VecDeque<Task>)>,
    /// For those who do the first kind only, and for those who do both.
    more: [Condvar; 2],
    /// Told when a helper has made something.
    made_one: (Mutex<()>, Condvar),
    /// Parts of pipelines by module, kind and formats, by topology, by targets and blending.
    parts: RwLock<HashMap<(usize, u8, u32), Arc<Part>>>,
    /// The format words of draws, each list once: by its number (0: the empty one), and the numbers.
    formats: RwLock<(Vec<Arc<[u32]>>, HashMap<Arc<[u32]>, u32>)>,
    inputs: Mutex<HashMap<(Topology, bool), Arc<Part>>>,
    outputs: Mutex<HashMap<([Format; 9], [Blend; 8]), Arc<Part>>>,
    /// The part for draws without a pixel program.
    no_pixel: OnceLock<Option<Arc<Part>>>,
    /// Held by each helper while it has the driver do something; taken for good when the program ends.
    going: RwLock<()>,
    /// Pipelines made while something waited for them, and the time that took (us).
    pub waited: (AtomicUsize, AtomicU64),
    pub made: AtomicUsize,
    /// Pipelines made for draws' formats; whether draws take them (for comparisons: `formats off` in a list of steps).
    pub better_made: AtomicUsize,
    pub formats_on: std::sync::atomic::AtomicBool,
    /// Whether draws take the pipelines for their formats whose vertex program reads the card's vertex input, where there are (for
    /// comparisons: `inputs off` in a list of steps, IFL_NO_INPUTS=1; the card's vertex input itself: GPU_WITHOUT=vertex_input).
    pub inputs_on: std::sync::atomic::AtomicBool,
    /// Where the programs' formats seen in play are noted, and those noted: made with the others where programs are made ahead in
    /// processes of their own (`FORMATS`), they are kept for the next start.
    formats_seen: Mutex<(Option<std::path::PathBuf>, std::collections::HashSet<String>)>,
}

/// Beside the kept programs: a line for each program and part made for draws' formats, `<name> <front|lines|pixel> <words>`.
pub const FORMATS: &str = "formats.txt";

const PIXEL_PART: u8 = 0;
const FRONT_PART: u8 = 1;
const LINES_PART: u8 = 2;

fn fnv(h: u64, w: &[u32]) -> u64 {
    w.iter().fold(h, |h, w| (h ^ *w as u64).wrapping_mul(0x100_0000_01b3).rotate_left(23))
}
fn hash(p: &shaders::Program, images: &Images) -> u64 {
    // (The same code with other registers, slots or inputs is another program.)
    let mut h = fnv(0xcbf2_9ce4_8422_2325, &p.image);
    h = fnv(h, &p.registers[2..]);
    p.usage.iter().for_each(|u| h = fnv(h, &[u32::from_le_bytes([u.kind, u.slot, u.register, u.flags])]));
    p.vertex_inputs.iter().for_each(|i| h = fnv(h, &[u32::from_le_bytes([i.semantic, i.vgpr, i.components, 1])]));
    for p in p.pixel_inputs.iter().chain(&p.exports) {
        h = fnv(h, &[p.semantic as u32 | (p.index as u32) << 8 | (p.flat as u32) << 16 | (p.custom as u32) << 17 | (p.linear as u32) << 18 | (p.default as u32) << 20]);
    }
    images.iter().for_each(|i| h = fnv(h, &[i.0, i.1 as u32, i.2 as u32]));
    h
}

impl Programs {
    /// `helpers`: threads that make programs and pipelines ahead. `folder`: where what the driver makes of them is kept.
    pub fn new(g: &'static Gpu, helpers: usize, folder: Option<&std::path::Path>) -> &'static Programs {
        let c = &g.caps;
        let options = Options {
            barycentric: c.barycentric,
            subgroup_size: if (c.lanes.0..=c.lanes.1).contains(&32) { 32 } else { c.usual_lanes },
            max_reconverge: c.reconverge,
            denorm_flush32: c.flush_denormals,
            group_memory: c.group_memory,
        };
        // (`GPU_COLD`: as if there were nothing.)
        let seen = folder.filter(|_| std::env::var_os("GPU_COLD").is_none()).map(|f| f.join(FORMATS));
        let noted = seen.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).map(|t| t.lines().map(str::to_string).collect()).unwrap_or_default();
        match folder.filter(|_| std::env::var_os("GPU_COLD").is_none()).map(|f| Store::open(g, f)) {
            Some(Ok(Some(s))) => {
                gpu::say(0, &format!("{} programs are kept from earlier runs", s.programs()));
                g.keep_with(Box::new(s));
            }
            Some(Ok(None)) => gpu::say(0, "the driver keeps programs itself"),
            Some(Err(e)) => gpu::say(1, &format!("programs can't be kept: {e}")),
            None => {}
        }
        let p: &'static Programs = Box::leak(Box::new(Programs {
            g,
            options,
            by_hash: Mutex::default(),
            by_place: RwLock::default(),
            places: Mutex::default(),
            fetches: RwLock::default(),
            pipelines: RwLock::default(),
            variants: Mutex::default(),
            tasks: Mutex::default(),
            more: Default::default(),
            made_one: Default::default(),
            parts: RwLock::default(),
            formats: RwLock::new((vec![Arc::from([])], HashMap::new())),
            inputs: Mutex::default(),
            outputs: Mutex::default(),
            no_pixel: OnceLock::new(),
            going: RwLock::new(()),
            waited: Default::default(),
            made: AtomicUsize::new(0),
            better_made: AtomicUsize::new(0),
            formats_on: std::sync::atomic::AtomicBool::new(std::env::var_os("IFL_NO_FORMATS").is_none()),
            inputs_on: std::sync::atomic::AtomicBool::new(std::env::var_os("IFL_NO_INPUTS").is_none()),
            formats_seen: Mutex::new((seen, noted)),
        }));
        // (Some are only there for what is waited for; the others work ahead, behind everybody else's back. Translating goes deep.)
        for i in 0..helpers + helpers.div_ceil(3) {
            let ahead = i < helpers;
            let run = move || {
                if ahead {
                    sys::thread::set_rank(sys::thread::Rank::Behind);
                }
                p.helper(ahead)
            };
            std::thread::Builder::new().name(format!("programs {i}")).stack_size(16 << 20).spawn(run).ok();
        }
        p
    }

    fn helper(&self, ahead: bool) {
        loop {
            let t = {
                let mut q = self.tasks.lock();
                loop {
                    if let Some(t) = q.0.pop_front().or_else(|| if ahead { q.1.pop_front() } else { None }) {
                        break t;
                    }
                    self.more[ahead as usize].wait(&mut q);
                }
            };
            let going = self.going.read();
            match t {
                Task::Planned(s) => {
                    s.made.get_or_init(|| self.make(&s.key, false).map(|x| x.0).map_err(|e| gpu::say(2, &e)).ok());
                }
                Task::Fetching(s) => {
                    s.fetching.get_or_init(|| self.make_as(&s.key, true, false).map(|x| x.0).map_err(|e| gpu::say(2, &e)).ok());
                }
                Task::Better(s) => {
                    if s.better.get_or_init(|| self.make(&s.key, true).map_err(|e| gpu::say(2, &e)).ok()).is_some() {
                        self.better_made.fetch_add(1, Relaxed);
                    }
                }
                Task::Program(p) => {
                    self.shader(p);
                    self.tell();
                    self.ready(p);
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
    /// `first`: somebody waits for it.
    fn ask(&self, t: Task, first: bool) {
        let mut q = self.tasks.lock();
        if first {
            q.0.push_back(t);
            self.more[0].notify_one();
        } else {
            q.1.push_back(t);
        }
        self.more[1].notify_one();
    }
    /// Has a helper make something of a program's and waits for it: the game's threads have small stacks, and translating goes deep.
    fn wait_for<T>(&self, p: &'static Program, cell: &'static OnceLock<Option<T>>) -> Option<&'static T> {
        if let Some(x) = cell.get() {
            return x.as_ref();
        }
        let t = std::time::Instant::now();
        self.ask(Task::Program(p), true);
        let mut l = self.made_one.0.lock();
        while cell.get().is_none() {
            self.made_one.1.wait(&mut l);
        }
        drop(l);
        self.waited.0.fetch_add(1, Relaxed);
        self.waited.1.fetch_add(t.elapsed().as_micros() as u64, Relaxed);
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
        self.wait_for(p, &p.compute)
    }
    /// All of a program that can be made without a draw. False: it can't be made.
    /// For development (`GPU_STATISTICS=1`): what the driver made of a program, its pipeline or its part of pipelines.
    pub fn statistics(&self, p: &'static Program) -> String {
        match p.source.stage {
            Stage::Compute => self.runs(p).map(|x| x.statistics()).unwrap_or_default(),
            s => self.module(p).and_then(|m| self.part(m, if s == Stage::Pixel { PIXEL_PART } else { FRONT_PART }, 0)).map(|x| x.statistics()).unwrap_or_default(),
        }
    }
    pub fn ready(&self, p: &'static Program) -> bool {
        match p.source.stage {
            Stage::Compute => self.compute(p).is_some(),
            s => self.module(p).is_some_and(|m| !self.g.caps.parts || self.part(m, if s == Stage::Pixel { PIXEL_PART } else { FRONT_PART }, 0).is_some()),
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
    /// How many wait to be made ahead.
    pub fn left(&self) -> usize {
        self.tasks.lock().1.len()
    }
    /// Programs, pipelines, pipelines made for draws' formats.
    pub fn count(&self) -> (usize, usize, usize) {
        (self.by_hash.lock().len(), self.pipelines.read().len(), self.better_made.load(Relaxed))
    }

    fn new_one(&self, source: Arc<shaders::Program>, images: Images) -> &'static Program {
        let h = hash(&source, &images);
        let mut l = self.by_hash.lock();
        if let Some(p) = l.get(&h) {
            return p;
        }
        let p: &'static Program = Box::leak(Box::new(Program { hash: h, name: format!("{:016x}", shaders::program::hash(&source.code)), source, images, shader: OnceLock::new(), module: OnceLock::new(), input: OnceLock::new(), compute: OnceLock::new(), others: RwLock::default() }));
        l.insert(h, p);
        p
    }
    pub fn add(&self, source: shaders::Program) -> &'static Program {
        self.new_one(Arc::new(source), Vec::new())
    }
    /// The program whose record the game keeps at `place`. None: there is none this can read.
    ///
    /// # Safety
    /// The record and the code it names are the game's, whole in its memory.
    #[inline]
    pub unsafe fn of(&self, place: usize) -> Option<&'static Program> {
        if let Some(p) = self.by_place.read().get(&place) {
            return Some(p);
        }
        unsafe { self.read(place) }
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
        Some(f)
    }
    /// Other bytes lie there now than when its programs were read.
    pub fn changed(&self, from: usize, to: usize) {
        let there = |p: &usize| (from..to).contains(p);
        let gone: Vec<usize> = {
            let mut l = self.places.lock();
            let gone: Vec<usize> = l.range(from..to).copied().collect();
            for p in &gone {
                l.remove(p);
            }
            gone
        };
        if !gone.is_empty() {
            let mut l = self.by_place.write();
            for p in &gone {
                l.remove(p);
            }
        }
        if self.fetches.read().keys().any(there) {
            self.fetches.write().retain(|p, _| !there(p));
        }
    }
    /// The same program where some of its images are of another kind.
    pub fn with_images(&self, p: &'static Program, images: &[(u32, Shape, Class)]) -> &'static Program {
        if let Some(o) = p.others.read().iter().find(|o| o.images == images) {
            return o;
        }
        let o = self.new_one(p.source.clone(), images.to_vec());
        p.others.write().push(o);
        gpu::say(0, &format!("program {}: its images are {images:?}", p.name));
        o
    }

    pub fn shader<'a>(&self, p: &'a Program) -> Option<&'a Shader> {
        p.shader
            .get_or_init(|| {
                let v = Variant { images: p.images.clone(), ..Default::default() };
                p.source.translate(&self.options, &v).map_err(|e| gpu::say(2, &format!("program {} can't be translated: {e}", p.name))).ok()
            })
            .as_ref()
    }
    fn module<'a>(&self, p: &'a Program) -> Option<&'a Module> {
        p.module.get_or_init(|| self.g.module(&self.shader(p)?.spirv).map_err(|e| gpu::say(2, &format!("program {}: {e}", p.name))).ok()).as_ref()
    }
    /// A vertex program translated for the card's vertex input (`Caps::vertex_input`). None: it has no inputs, or the translation
    /// doesn't number its format words as the plain one does (its pipelines are then made with the plain one).
    fn input_module<'a>(&self, p: &'a Program) -> Option<&'a Module> {
        p.input
            .get_or_init(|| {
                let plain = self.shader(p)?;
                if !self.g.caps.vertex_input || p.source.stage != Stage::Vertex || plain.vertex_inputs.is_empty() {
                    return None;
                }
                let v = Variant { images: p.images.clone(), vertex_input: true, ..Default::default() };
                let s = p.source.translate(&self.options, &v).map_err(|e| gpu::say(1, &format!("program {} for the vertex input can't be translated: {e}", p.name))).ok()?;
                if s.formats != plain.formats || s.vertex_inputs != plain.vertex_inputs {
                    gpu::say(1, &format!("program {} for the vertex input names its formats otherwise", p.name));
                    return None;
                }
                self.g.module(&s.spirv).map_err(|e| gpu::say(2, &format!("program {}: {e}", p.name))).ok()
            })
            .as_ref()
    }
    /// A compute program's pipeline; waits for it if it isn't done.
    pub fn compute<'a>(&self, p: &'a Program) -> Option<&'a Pipeline> {
        p.compute
            .get_or_init(|| {
                let (m, s) = (self.module(p)?, self.shader(p)?);
                self.made.fetch_add(1, Relaxed);
                self.g.compute(m, if s.wave64 { 64 } else { self.options.subgroup_size }).map_err(|e| gpu::say(2, &format!("program {}: {e}", p.name))).ok()
            })
            .as_ref()
    }
    /// A program for a special use.
    fn variant(&self, p: &'static Program, missing: u32, flip: u8, dual: bool) -> Option<&'static Module> {
        let k = (p as *const Program as usize, missing, flip, dual);
        if let Some(m) = self.variants.lock().get(&k) {
            return m.as_ref();
        }
        let v = Variant { missing_inputs: missing, flip_targets: flip, dual, images: p.images.clone(), vertex_input: false };
        let m = p.source.translate(&self.options, &v).and_then(|s| self.g.module(&s.spirv)).map_err(|e| gpu::say(2, &format!("program {}: {e}", p.name))).ok();
        self.variants.lock().entry(k).or_insert_with(|| Box::leak(Box::new(m))).as_ref()
    }

    /// A draw's pipeline; a helper begins making it if it is new.
    pub fn graphics(&self, k: &Key) -> &'static Planned {
        if let Some(p) = self.pipelines.read().get(k) {
            return p;
        }
        let mut l = self.pipelines.write();
        if let Some(p) = l.get(k) {
            return p;
        }
        let s: &'static Planned = Box::leak(Box::new(Planned { key: *k, made: OnceLock::new(), better: OnceLock::new(), fetching: OnceLock::new(), fetching_asked: Default::default() }));
        l.insert(*k, s);
        drop(l);
        self.ask(Task::Planned(s), true);
        if k.formats != [0; 2] {
            self.ask(Task::Better(s), false);
        }
        s
    }
    /// The number of a list of format words (0: none).
    pub fn formats_of(&self, w: &[u32]) -> u32 {
        if w.is_empty() {
            return 0;
        }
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
    /// Notes lines of formats seen (`FORMATS`), each once.
    fn note_formats<'a>(&self, lines: impl Iterator<Item = &'a String>) {
        let mut s = self.formats_seen.lock();
        let new: Vec<&String> = lines.filter(|l| !l.ends_with(' ') && !s.1.contains(*l)).collect();
        if new.is_empty() {
            return;
        }
        if let Some(f) = s.0.clone() {
            use std::io::Write;
            let text: String = new.iter().map(|l| format!("{l}\n")).collect();
            let _ = std::fs::OpenOptions::new().create(true).append(true).open(&f).and_then(|mut x| x.write_all(text.as_bytes()));
        }
        s.1.extend(new.into_iter().cloned());
    }
    /// Has a program's part of pipelines made for these format words (`front`, `lines` or `pixel`, as `FORMATS` has them).
    pub fn ready_with(&self, p: &'static Program, part: &str, words: &[u32]) -> bool {
        let kind = match part {
            "pixel" => PIXEL_PART,
            "lines" | "lines-input" => LINES_PART,
            _ => FRONT_PART,
        };
        // (The vertex program for the card's vertex input, where this card has it; else the plain one, which then serves.)
        let m = if part.ends_with("input") { self.input_module(p).or_else(|| self.module(p)) } else { self.module(p) };
        self.g.caps.parts && m.is_some_and(|m| self.part(m, kind, self.formats_of(words)).is_some())
    }
    /// A program the game will use soon.
    pub fn soon(&self, p: &'static Program) {
        if p.module.get().is_none() {
            self.ask(Task::Program(p), false);
        }
    }

    /// A module's part of pipelines (with the values of its specialization constants, numbered by `formats_of`), made now if it isn't
    /// yet.
    fn part(&self, m: &Module, kind: u8, formats: u32) -> Option<Arc<Part>> {
        let key = (m as *const Module as usize, kind, formats);
        if let Some(p) = self.parts.read().get(&key) {
            return Some(p.clone());
        }
        let values = self.format_values(formats);
        let mut d = PipelineDesc { samples: 1, clamp_depth: true, wireframe: kind == LINES_PART, ..Default::default() };
        let p = if kind == PIXEL_PART {
            d.pixel = Some(m);
            d.pixel_constants = &values;
            self.g.part_pixel(&d)
        } else {
            d.vertex = Some(m);
            d.vertex_constants = &values;
            self.g.part_front(&d)
        };
        let p = Arc::new(p.map_err(|e| gpu::say(2, &e)).ok()?);
        Some(self.parts.write().entry(key).or_insert(p).clone())
    }

    /// A draw's pipeline joined from parts; `formats`: the numbers of its programs' format words (0: read while running).
    fn join(&self, d: &PipelineDesc, formats: [u32; 2]) -> Result<Pipeline, String> {
        let input = {
            let mut l = self.inputs.lock();
            match l.get(&(d.topology, d.vertex_input)) {
                Some(p) => p.clone(),
                None => {
                    let p = Arc::new(self.g.part_input(&PipelineDesc { topology: d.topology, vertex_input: d.vertex_input, ..Default::default() })?);
                    l.insert((d.topology, d.vertex_input), p.clone());
                    p
                }
            }
        };
        let front = self.part(d.vertex.ok_or("no vertex program")?, if d.wireframe { LINES_PART } else { FRONT_PART }, formats[0]).ok_or("no part of the vertex program")?;
        let pixel = match d.pixel {
            Some(m) => self.part(m, PIXEL_PART, formats[1]),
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

    /// `better`: with the programs made for the draw's formats (`Key::formats`), and, where the card can, the vertex program for the
    /// card's vertex input (then true).
    fn make(&self, k: &Key, better: bool) -> Result<(Pipeline, bool), String> {
        self.make_as(k, better, true)
    }
    /// `input`: the card's vertex input may give the vertex program its elements.
    fn make_as(&self, k: &Key, better: bool, input: bool) -> Result<(Pipeline, bool), String> {
        // SAFETY: programs are never freed; the key was made from references to them.
        let (v, p): (&'static Program, Option<&'static Program>) = unsafe { (&*(k.vertex as *const Program), (k.pixel as *const Program).as_ref()) };
        let none = |p: &Program| format!("program {}: not there", p.name);
        let vs = self.shader(v).ok_or_else(|| none(v))?;
        let vm = self.module(v).ok_or_else(|| none(v))?;
        // (What lies beyond the near or far plane is drawn with the depth held there.)
        let mut d = PipelineDesc { vertex: Some(vm), depth: k.depth, colors: k.colors, topology: k.topology, samples: 1, wireframe: k.lines, clamp_depth: true, ..Default::default() };
        let mut written = 0;
        let mut plain_pixel = false;
        if let Some(p) = p {
            let ps = self.shader(p).ok_or_else(|| none(p))?;
            written = ps.targets;
            let missing = ps.inputs & !vs.outputs;
            let mut flip = 0u8;
            for i in 0..8 {
                if ps.targets >> i & 1 != 0 && k.colors[i] != Format::NONE && whole(k.colors[i]) != (ps.whole_targets >> i & 1 != 0) {
                    flip |= 1 << i;
                }
            }
            // (Blending with the program's second colour: factors 16 to 19.)
            let b = blend(k.blend[0], 15);
            let dual = b.enable && b.color[..2].iter().chain(&b.alpha[..2]).any(|f| (16..=19).contains(f)) && ps.targets & 2 != 0;
            plain_pixel = missing == 0 && flip == 0 && !dual;
            d.pixel = if plain_pixel { self.module(p) } else { self.variant(p, missing, flip, dual) };
            if d.pixel.is_none() {
                return Err(none(p));
            }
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
        let formats = if better { [k.formats[0], if plain_pixel { k.formats[1] } else { 0 }] } else { [0; 2] };
        let (vc, pc) = (self.format_values(formats[0]), self.format_values(formats[1]));
        // (The card's vertex input reads the elements where the vertex program is made for its formats: those say what it reads.)
        if better && input && formats[0] != 0 && let Some(m) = self.input_module(v) {
            d.vertex = Some(m);
            d.vertex_input = true;
        }
        // (For development, GPU_STATISTICS=1: what the driver makes of a vertex program with its formats, against without.)
        if better && formats[0] != 0 && self.g.caps.parts && let Some(m) = d.vertex {
            let kind = if d.wireframe { LINES_PART } else { FRONT_PART };
            let st = |f: u32| self.part(m, kind, f).map(|x| x.statistics()).unwrap_or_default().replace('\n', " ");
            let with = st(formats[0]);
            if !with.is_empty() {
                gpu::say(0, &format!("program {} with formats {:x?}: {with}; read while running: {}", v.name, self.format_values(formats[0]), st(0)));
            }
        }
        let r = if self.g.caps.parts {
            self.join(&d, formats)
        } else {
            (d.vertex_constants, d.pixel_constants) = (&vc, &pc);
            self.g.graphics(&d)
        };
        if better && r.is_ok() {
            let words = |w: &[u32]| w.iter().map(|w| format!("{w:x}")).collect::<Vec<_>>().join(" ");
            let part = if k.lines { "lines" } else { "front" };
            let mut l = vec![format!("{} {part}{} {}", v.name, if d.vertex_input { "-input" } else { "" }, words(&vc))];
            if let (Some(p), true) = (p, formats[1] != 0) {
                l.push(format!("{} pixel {}", p.name, words(&pc)));
            }
            self.note_formats(l.iter().filter(|_| !vc.is_empty() || formats[1] != 0));
        }
        r.map(|x| (x, d.vertex_input)).map_err(|e| format!("{} with {}: {e}", v.name, p.map_or("no pixel program", |p| &p.name)))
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
