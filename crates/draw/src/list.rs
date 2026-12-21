//! Turns what the game asks for into what a card needs, on the game's own threads, while they ask: programs are found, each stage's
//! record is written into the frame's memory, textures and buffers get their places on the card, state becomes ours. What is handed over
//! in the end (`Made`) stands for itself: making commands of it needs nothing else of the game's.

use crate::images::{Held, Target};
use crate::programs::{Key, Planned, Program};
use crate::space::Piece;
use crate::{Card, formats};
use gnm::record::{Op, Shape};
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
    /// Draws only leave this depth and stencil where they fall.
    pub clears: (Option<f32>, Option<u8>),
    key: Key,
}
/// What one stage finds: its uniform buffers, what it looks at and what it writes.
#[derive(Clone, Copy, Default)]
pub struct Set {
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
}
/// A stretch of memory by the card's addresses.
#[derive(Clone, Copy)]
pub struct BufferUse {
    pub from: u64,
    pub to: u64,
    pub writes: bool,
    /// Several such uses need no order among themselves.
    pub loose: bool,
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
}
impl Made {
    pub fn clear(&mut self) {
        self.ops.clear();
        self.draws.clear();
        self.runs.clear();
        self.stands.clear();
        self.sets.clear();
        self.uniforms.clear();
        self.images.clear();
        self.buffers.clear();
        self.notes.clear();
    }
}

/// One of the game's contexts with what was made of it.
pub struct List {
    c: Context,
    made: Made,
    /// What was found last for each stage, and the state: valid while nothing was told anew.
    bound: [Option<(&'static Program, u32)>; 3],
    /// For each stage the number of the format words its program reads buffers by, as its record has them (`Programs::formats_of`).
    formats: [u32; 3],
    stand: u32,
    pipeline: Option<(Key, &'static Planned)>,
    lost: u32,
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
        List { c: Context::new(arena), made: Made::default(), bound: [None; 3], formats: [0; 3], stand: NONE, pipeline: None, lost: 0 }
    }
    /// As if new.
    pub fn reset(&mut self) {
        self.c.reset();
        self.made.clear();
        self.forget();
    }
    fn forget(&mut self) {
        (self.bound, self.stand, self.pipeline) = ([None; 3], NONE, None);
        self.c.told = [true; 4];
    }
    /// What was written down; the list goes on as things stand. `empty`: memory for what comes next.
    pub fn hand_over(&mut self, mut empty: Made) -> Made {
        empty.clear();
        let mut m = std::mem::replace(&mut self.made, empty);
        m.ops = std::mem::replace(&mut self.c.ops, std::mem::take(&mut self.made.ops));
        self.forget();
        m
    }
    fn lose(&mut self, what: &str, why: &str) {
        self.lost += 1;
        if self.lost <= 4 {
            gpu::say(1, &format!("{what} is left out: {why}"));
        }
    }

    /// Finds what a stage needs. None: it has no program, or one that can't be had.
    fn bind(&mut self, k: &'static Card, s: Stage) -> Option<(&'static Program, u32)> {
        if !std::mem::take(&mut self.c.told[1 + s as usize]) {
            return self.bound[s as usize];
        }
        self.bound[s as usize] = None;
        // (They are read while the frame's memory is taken: both are the context's.)
        // SAFETY: nothing here changes the slots, and nobody else has the list.
        let slots: &gnm::record::Slots = unsafe { &*(self.c.slots(s) as *const _) };
        if slots.program == 0 {
            return None;
        }
        // SAFETY: the game's records of programs.
        let mut p = unsafe { k.programs.of(slots.program) }?;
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
        let mut set = Set { uniforms: (m.uniforms.len() as u32, 0), images: (m.images.len() as u32, 0), buffers: (m.buffers.len() as u32, 0) };
        // The record.
        let words = shader.record_words.next_multiple_of(4) as usize;
        let at = self.c.memory(words * 4, k.uniform_align);
        // SAFETY: new memory of the frame's.
        let record = unsafe { std::slice::from_raw_parts_mut(at as *mut u32, words) };
        record[..4].copy_from_slice(&k.head);
        let fetch = if s == Stage::Vertex { unsafe { k.programs.fetch(slots.fetch) } } else { None };
        let buffer = |m: &mut Made, d: &gnm::Buffer, writes: bool, loose: bool| -> [u32; 4] {
            let (a, n) = (d.address(), d.size());
            let none = [k.head[0], k.head[1] | d.0[1] & 0x3FFF_0000, 0, d.0[3]];
            if a == 0 || n == 0 {
                return none;
            }
            let Some(x) = k.space.find(a, &k.work) else {
                k.strange(a, "a buffer");
                return none;
            };
            let card = x.card(a);
            m.buffers.push(BufferUse { from: card, to: card + n, writes, loose });
            slots::description(d.0, card)
        };
        for e in &shader.record {
            let (i, at) = (e.slot as usize, e.at as usize);
            match e.kind {
                Kind::Buffer => {
                    let d = gnm::Buffer(slots.read[i][..4].try_into().unwrap());
                    record[at..at + 4].copy_from_slice(&buffer(m, &d, false, false));
                }
                Kind::WrittenBuffer => {
                    let d = gnm::Buffer(slots.written[i][..4].try_into().unwrap());
                    record[at..at + 4].copy_from_slice(&buffer(m, &d, true, e.loose));
                }
                Kind::Constants => record[at..at + 4].copy_from_slice(&buffer(m, &slots.constants[i], false, false)),
                Kind::Vertices => {
                    let input = p.source.vertex_inputs.iter().find(|v| v.semantic == e.slot);
                    let f = input.and_then(|v| fetch?.of(v.vgpr)).copied();
                    let (slot, by_instance) = f.map_or((i, false), |f| (f.slot as usize, f.by_instance));
                    let d = slots.vertices.get(slot).copied().unwrap_or_default();
                    let w = buffer(m, &d, false, false);
                    record[at..at + 4].copy_from_slice(&slots::vertices(w, by_instance));
                }
                Kind::Image | Kind::WrittenImage => {
                    let writes = e.kind == Kind::WrittenImage;
                    let Some(l) = look(e.slot, writes) else { continue };
                    record[at] = l.entry;
                    if let Some(h) = l.held.filter(|h| writes || h.drawn) {
                        m.images.push(ImageUse { held: h, writes });
                    }
                }
                Kind::Sampler => record[at] = k.sampler(&slots.samplers[i]),
                Kind::Counter => {
                    let a = k.counters.address;
                    record[at..at + 3].copy_from_slice(&[slots.counters, a as u32, (a >> 32) as u32]);
                    let (first, n) = ((slots.counters >> 16) as u64, (slots.counters & 0xFFFF) as u64);
                    m.buffers.push(BufferUse { from: a + first, to: a + first + n, writes: true, loose: true });
                }
            }
        }
        // (Pipelines may be made for the format words the program reads its buffers by: from the record as it is now.)
        self.formats[s as usize] = match shader.formats.len() {
            0 => 0,
            n if n <= 16 => {
                let mut w = [0u32; 16];
                w.iter_mut().zip(&shader.formats).for_each(|(w, &i)| *w = record.get(i as usize).copied().unwrap_or(0));
                k.programs.formats_of(&w[..n])
            }
            _ => k.programs.formats_of(&shader.formats.iter().map(|&i| record.get(i as usize).copied().unwrap_or(0)).collect::<Vec<_>>()),
        };
        // Uniform buffers: the record, then the constants.
        let put = |a: usize, n: u64| k.space.find(a, &k.work).map(|p| Uniform { piece: p, at: (a - p.from) as u64, size: n });
        let Some(r) = put(record.as_ptr() as usize, words as u64 * 4) else {
            self.lose("a draw or run", "the card can't reach the frame's memory");
            return None;
        };
        m.uniforms.push(r);
        for c in &shader.constants {
            let d = &slots.constants[c.slot as usize & 15 | c.slot as usize & 16];
            let (mut a, n) = (d.address(), d.size().min(shaders::CONSTANT_BYTES as u64));
            let x = if a == 0 || n == 0 {
                Uniform { piece: k.zeros, at: 0, size: k.zeros.buffer.size }
            } else {
                if a % k.uniform_align != 0 {
                    // (The card wants them at round places.)
                    let to = self.c.memory(n as usize, k.uniform_align);
                    // SAFETY: the game's constants, as large as they say.
                    unsafe { std::ptr::copy_nonoverlapping(a as *const u8, to, n as usize) };
                    a = to as usize;
                }
                match put(a, n) {
                    Some(x) => x,
                    None => {
                        // (Memory the card doesn't know: what the program needs of it goes along with the frame.)
                        let to = self.c.memory(n as usize, k.uniform_align);
                        // SAFETY: as above.
                        unsafe { std::ptr::copy_nonoverlapping(a as *const u8, to, n as usize) };
                        match put(to as usize, n) {
                            Some(x) => x,
                            None => continue,
                        }
                    }
                }
            };
            m.uniforms.push(x);
        }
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
        self.bound[s as usize] = Some((p, m.sets.len() as u32 - 1));
        self.bound[s as usize]
    }

    /// The state in our words. False: nothing can be drawn with it.
    fn restate(&mut self, k: &'static Card) -> bool {
        if !std::mem::take(&mut self.c.told[0]) {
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
            match k.images.color(c, &k.work) {
                Ok(t) => {
                    x.colors[i] = Some(t);
                    x.key.colors[i] = t.format;
                }
                Err(e) => k.strange((c.address() as usize) << 8, &format!("a colour target ({e})")),
            }
        }
        if let Some(d) = &s.depth {
            match k.images.depth(d, &k.work) {
                Ok(t) => {
                    x.depth = Some(t);
                    x.key.depth = t.format;
                }
                Err(e) => k.strange((d.address() as usize) << 8, &format!("a depth target ({e})")),
            }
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
        let Some(k) = crate::card() else {
            self.c.ops.push(Op::Draw { made: NONE });
            return;
        };
        let Some((vertex, vs)) = self.bind(k, Stage::Vertex) else { return self.lose("a draw", "no vertex program") };
        let pixel = self.bind(k, Stage::Pixel);
        if !self.restate(k) {
            return;
        }
        let (now, stand) = (self.c.now(), &self.made.stands[self.stand as usize]);
        let find = |a: usize| k.space.find(a, &k.work).map(|p| (p, (a - p.from) as u64));
        let corners = match shape {
            Shape::Count(0) | Shape::Indices { count: 0, .. } => return,
            Shape::Count(n) => Some(Corners::Count(n)),
            Shape::Indices { count, at } => find(at).map(|(piece, at)| Corners::Indices { piece, at, count, wide: now.wide_indices }),
            Shape::Indirect { at, indexed } => find(at).and_then(|(piece, at)| {
                let indices = if indexed { Some(find(now.indices).map(|x| (x.0, x.1, now.wide_indices))?) } else { None };
                Some(Corners::Indirect { piece, at, indices })
            }),
        };
        let Some(corners) = corners else { return self.lose("a draw", "the card can't reach its numbers") };
        let mut key = stand.key;
        key.vertex = vertex as *const Program as usize;
        key.pixel = pixel.map_or(0, |p| p.0 as *const Program as usize);
        key.formats = [self.formats[Stage::Vertex as usize], if pixel.is_some() { self.formats[Stage::Pixel as usize] } else { 0 }];
        let instances = now.instances;
        let pipeline = match self.pipeline {
            Some((of, p)) if of == key => p,
            _ => {
                let p = k.programs.graphics(&key);
                self.pipeline = Some((key, p));
                p
            }
        };
        self.made.draws.push(Draw { pipeline, stand: self.stand, vertex: vs, pixel: pixel.map_or(NONE, |p| p.1), corners, instances });
        self.c.ops.push(Op::Draw { made: self.made.draws.len() as u32 - 1 });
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
        let Some((program, set)) = self.bind(k, Stage::Compute) else { return self.lose("a run", "no program") };
        let Some(pipeline) = k.programs.runs(program) else { return self.lose("a run", "no pipeline") };
        self.made.runs.push(Run { program, pipeline, set, groups });
        self.c.ops.push(Op::Run { made: self.made.runs.len() as u32 - 1 });
    }
}
