//! Makes commands of lists, in the order the game gave them.
//!
//! Work is kept apart only where one step needs another: each image remembers between which of our waits it was last read and written,
//! compute runs are compared by the memory they touch.

use crate::Card;
use crate::images::{Held, Target};
use crate::list::{BufferUse, Corners, Groups, Made, NONE, Run, Set, Stand, Uniform};
use crate::programs::Planned;
use gnm::record::{Op, Place};
use gpu::{Access, Buffer, Commands, Load, Pass, RasterState, Rect, Submission, Topology, Viewport};
use std::sync::atomic::Ordering::*;

/// What the processor is told once the card has done what came before.
#[derive(Clone, Copy, Debug)]
pub enum Mark {
    Number { at: usize, value: u64, bytes: u8 },
    Time { at: usize },
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    /// What comes next waits for everything.
    Open,
    Pass,
    Compute,
}

#[derive(Default, Clone, Copy)]
struct Told {
    pipeline: usize,
    raster: Option<RasterState>,
    view: Option<(Viewport, Rect)>,
    topology: Option<Topology>,
    blend_color: Option<[f32; 4]>,
    index: Option<(usize, u64, bool)>,
    compute: usize,
}

/// Figures of a frame.
#[derive(Default, Clone, Copy, Debug)]
pub struct Counts {
    pub draws: u32,
    pub runs: u32,
    pub passes: u32,
    pub waits: u32,
    pub lost: u32,
    /// Microseconds spent making commands.
    pub making: u32,
}

/// A stretch of the card's memory a step touches; two loose ones may overlap (a program's own atomic counting).
#[derive(Clone, Copy)]
struct Stretch {
    from: u64,
    to: u64,
    loose: bool,
}
pub struct Player {
    k: &'static Card,
    c: Commands,
    phase: Phase,
    /// Between which of our waits we are.
    now: u32,
    colors: [Option<&'static Target>; 8],
    depth: Option<&'static Target>,
    area: (u32, u32, u32),
    told: Told,
    read: Vec<Stretch>,
    written: Vec<Stretch>,
    /// Draws of the pass wrote memory or images.
    wrote: bool,
    /// Textures whose bytes were copied about in the game's memory: sent anew when the game waits for the copies.
    changed: Vec<&'static Held>,
    /// Words that go into memory as soon as no pass is open.
    late: Vec<(usize, [u32; 2])>,
    pub marks: Vec<Mark>,
    pub counts: Counts,
    /// Numbers of counted draws with corners in fours, worked out ahead for the pass: the draw, the place in `Card::counted`.
    ahead: Vec<(u32, u64)>,
    /// Where the card is, while that is wanted: after each step its time, and what the step was.
    pub trail: Vec<(u32, String)>,
}

/// What became of some lists.
pub struct Played {
    pub commands: Submission,
    pub now: u32,
    pub marks: Vec<Mark>,
    pub counts: Counts,
    pub trail: Vec<(u32, String)>,
}

fn same(a: Option<&'static Target>, b: Option<&'static Target>) -> bool {
    a.map(|x| x as *const Target) == b.map(|x| x as *const Target)
}

impl Player {
    /// `now`: goes on counting from the last one's.
    pub fn new(k: &'static Card, now: u32) -> Result<Player, String> {
        let c = k.g.commands()?;
        Ok(Player { k, c, phase: Phase::Open, now: now + 1, colors: [None; 8], depth: None, area: (0, 0, 0), told: Told::default(), read: Vec::new(), written: Vec::new(), wrote: false, changed: Vec::new(), late: Vec::new(), marks: Vec::new(), counts: Counts::default(), ahead: Vec::new(), trail: Vec::new() })
    }
    pub fn commands(&mut self) -> &mut Commands {
        self.outside();
        &mut self.c
    }
    fn send_changed(&mut self) {
        if !self.changed.is_empty() {
            for x in std::mem::take(&mut self.changed) {
                self.k.images.renew(x, &self.k.work);
            }
            self.outside();
            self.k.work.play(&mut self.c);
        }
    }
    pub fn finish(mut self) -> Played {
        self.send_changed();
        self.outside();
        self.c.barriers();
        self.wait(Access::All, Access::Host);
        self.now += 1;
        self.step_done(|_| "the end".into());
        Played { now: self.now, marks: std::mem::take(&mut self.marks), counts: self.counts, trail: std::mem::take(&mut self.trail), commands: self.c.finish() }
    }
    /// Notes the card's time behind a step.
    fn step_done(&mut self, what: impl FnOnce(&Self) -> String) {
        if self.k.trail.load(Relaxed) && let Some(q) = self.k.g.query(gpu::Query::Time) {
            self.c.note_time(q);
            let w = what(self);
            self.trail.push((q, w));
            self.c.point(self.trail.len() as u32);
        }
    }

    fn wait(&mut self, from: Access, to: Access) {
        self.c.buffers(from, to);
        self.now += 1;
        self.read.clear();
        self.written.clear();
        self.counts.waits += 1;
    }
    fn end_pass(&mut self) {
        if self.phase == Phase::Pass {
            self.c.end();
            self.phase = Phase::Open;
            if std::mem::take(&mut self.wrote) {
                self.wait(Access::All, Access::All);
            }
        }
    }
    /// No pass and no compute work under way; all that came before is waited for.
    fn outside(&mut self) {
        self.end_pass();
        self.wait(Access::All, Access::All);
        self.phase = Phase::Open;
        let late = std::mem::take(&mut self.late);
        if !late.is_empty() {
            for (at, words) in &late {
                if let Some(p) = self.k.space.find(*at, &self.k.work) {
                    self.c.barriers();
                    self.c.write_buffer(&p.buffer, (at - p.from) as u64, words);
                }
            }
            self.wait(Access::CopyTo, Access::All);
        }
    }

    pub fn play(&mut self, m: &Made) {
        self.ahead.clear();
        for (i, op) in m.ops.iter().enumerate() {
            match *op {
                Op::Draw { made: NONE } | Op::Run { made: NONE } => self.counts.lost += 1,
                Op::Draw { made } => self.draw(m, i, made),
                Op::Run { made } => self.run(m, &m.runs[made as usize]),
                Op::Mark { at, value, bytes } => self.marks.push(Mark::Number { at, value, bytes }),
                Op::Time { at } => self.marks.push(Mark::Time { at }),
                // (Else what needs what is known from what each step touches.)
                Op::Wait { .. } => self.send_changed(),
                Op::Copy { to, from, size } => self.copy(to, from, size),
                Op::Fill { to, value, size } => self.fill(to, value, size),
                // One sample is seen: nothing hides because nobody looked. (The topmost bit says the number is there.)
                Op::Seen { at, end } => (0..8).for_each(|i| self.late.push((at + i * 16 + end as usize * 8, [end as u32, 1 << 31]))),
            }
        }
    }

    /// Whether something is left out (for development).
    fn skips(&self, names: &str) -> bool {
        let l = self.k.skip.lock();
        !l.is_empty() && l.iter().any(|s| names.contains(s.as_str()))
    }

    // --- Memory -----------------------------------------------------------------------------------------------------------------

    fn place(&self, p: Place) -> Option<(&'static Buffer, u64)> {
        match p {
            Place::Memory(a) => self.k.space.find(a, &self.k.work).map(|x| (&x.buffer, (a - x.from) as u64)),
            Place::Counters(a) => Some((self.k.counters, a as u64 % self.k.counters.size)),
        }
    }
    /// A step among compute work: it waits for those before it that it can't run beside.
    fn step(&mut self, l: &[BufferUse]) {
        if self.phase != Phase::Compute {
            self.outside();
            self.phase = Phase::Compute;
        }
        if l.iter().any(|a| self.met(Stretch { from: a.from, to: a.to, loose: a.loose }, a.writes)) {
            self.wait(Access::Compute, Access::Compute);
        }
        for a in l {
            if a.writes { &mut self.written } else { &mut self.read }.push(Stretch { from: a.from, to: a.to, loose: a.loose });
        }
    }
    /// Whether a step since the last wait wrote what is to be touched now, or read what is to be written.
    fn met(&self, a: Stretch, writes: bool) -> bool {
        let meets = |b: &Stretch| a.from < b.to && b.from < a.to && !(a.loose && b.loose);
        self.written.iter().any(meets) || writes && self.read.iter().any(meets)
    }
    /// The same for a program's constants, which it only reads.
    fn step_constants(&mut self, l: &[Uniform]) {
        let of = |u: &Uniform| Stretch { from: u.piece.buffer.address + u.at, to: u.piece.buffer.address + u.at + u.size, loose: false };
        if !self.written.is_empty() && l.iter().any(|u| self.met(of(u), false)) {
            self.wait(Access::Compute, Access::Compute);
        }
        self.read.extend(l.iter().map(of));
    }
    fn copy(&mut self, to: Place, from: Place, size: u32) {
        let k = self.k;
        // What lies in textures' memory isn't looked at there: it is copied where the game has it, and sent anew.
        if let (Place::Memory(t), Place::Memory(f)) = (to, from)
            && k.space.own(t)
        {
            let l = k.images.over(t, t + size as usize);
            if !l.is_empty() {
                // SAFETY: the game's own memory.
                unsafe { std::ptr::copy(f as *const u8, t as *mut u8, size as usize) };
                k.work.check.sent(t, t + size as usize);
                for x in l {
                    if !self.changed.iter().any(|c| std::ptr::eq(*c, x)) {
                        self.changed.push(x);
                    }
                }
                return;
            }
        }
        let (Some((b, at)), Some((a, f))) = (self.place(to), self.place(from)) else {
            self.counts.lost += 1;
            return;
        };
        let n = size as u64 & !3;
        self.step(&[BufferUse { from: a.address + f, to: a.address + f + n, writes: false, loose: false }, BufferUse { from: b.address + at, to: b.address + at + n, writes: true, loose: false }]);
        self.c.barriers();
        self.c.copy_buffer(a, f, b, at, n);
        self.step_done(|_| format!("copy {n}"));
    }
    fn fill(&mut self, to: Place, value: u32, size: u32) {
        let Some((b, at)) = self.place(to) else {
            self.counts.lost += 1;
            return;
        };
        self.step(&[BufferUse { from: b.address + at, to: b.address + at + size as u64, writes: true, loose: false }]);
        self.c.barriers();
        self.c.fill_buffer(b, at, size as u64, value);
    }

    // --- Compute ----------------------------------------------------------------------------------------------------------------

    fn uniforms(&mut self, m: &Made, s: &Set, compute: bool, first: u32) {
        let l: &[Uniform] = &m.uniforms[s.uniforms.0 as usize..s.uniforms.1 as usize];
        let mut b = [(&self.k.zeros.buffer, 0, 0); gpu::UNIFORMS as usize];
        l.iter().zip(&mut b).for_each(|(u, b)| *b = (&u.piece.buffer, u.at, u.size.min(u.piece.buffer.size - u.at)));
        self.c.uniforms(compute, first, &b[..l.len()]);
    }
    fn run(&mut self, m: &Made, r: &Run) {
        let s = &m.sets[r.set as usize];
        self.counts.runs += 1;
        if self.phase != Phase::Compute {
            self.outside();
            self.phase = Phase::Compute;
        }
        let images = &m.images[s.images.0 as usize..s.images.1 as usize];
        if images.iter().any(|i| self.fresh(i.held) || i.writes && self.seen(i.held)) {
            self.wait(Access::Compute, Access::Compute);
        }
        self.step_constants(&m.uniforms[s.uniforms.0 as usize..s.uniforms.1 as usize]);
        self.step(&m.buffers[s.buffers.0 as usize..s.buffers.1 as usize]);
        if let Groups::Indirect(p, at) = r.groups {
            let a = p.buffer.address + at;
            self.step(&[BufferUse { from: a, to: a + 12, writes: false, loose: false }]);
        }
        for i in images {
            if i.writes { &i.held.written } else { &i.held.read }.store(self.now, Relaxed);
        }
        self.c.barriers();
        let p = r.pipeline as *const _ as usize;
        if self.told.compute != p {
            self.told.compute = p;
            self.c.pipeline(r.pipeline);
        }
        self.uniforms(m, s, true, 0);
        match r.groups {
            Groups::Count([x, y, z]) => self.c.dispatch(x, y, z),
            Groups::Indirect(p, at) => self.c.dispatch_indirect(&p.buffer, at),
        }
        self.step_done(|_| format!("run {} {:?}\n      {}", r.program.name, if let Groups::Count(n) = r.groups { Some(n) } else { None }, m.notes.get(r.set as usize).map_or("", |n| n)));
    }

    // --- Draws ------------------------------------------------------------------------------------------------------------------

    /// Whether an image was written since the last wait (and so can't be looked at).
    fn fresh(&self, h: &Held) -> bool {
        h.written.load(Relaxed) == self.now
    }
    fn seen(&self, h: &Held) -> bool {
        h.read.load(Relaxed) == self.now
    }
    fn begin(&mut self, colors: [Option<&'static Target>; 8], depth: Option<&'static Target>) {
        self.end_pass();
        if self.phase == Phase::Compute {
            self.outside();
        }
        if colors.iter().flatten().any(|t| self.fresh(t.held) || self.seen(t.held)) || depth.is_some_and(|t| self.fresh(t.held)) {
            self.wait(Access::All, Access::All);
        }
        let all = colors.iter().flatten().chain(&depth);
        self.area = all.fold((u32::MAX, u32::MAX, u32::MAX), |a, t| (a.0.min(t.width), a.1.min(t.height), a.2.min(t.layers)));
        if self.area.0 == u32::MAX {
            self.area = (1, 1, 1);
        }
        (self.colors, self.depth) = (colors, depth);
        colors.iter().flatten().for_each(|t| t.held.written.store(self.now, Relaxed));
        let p = Pass { colors: colors.map(|t| t.map(|t| (&t.view, Load::Keep))), depth: depth.map(|t| (&t.view, Load::Keep, Load::Keep, false)), width: self.area.0, height: self.area.1, layers: self.area.2 };
        self.c.begin(&p);
        self.phase = Phase::Pass;
        self.counts.passes += 1;
    }

    /// Counted draws with corners in fours need other numbers: worked out for all the pass that begins will draw.
    fn count_ahead(&mut self, m: &Made, from: usize) {
        self.ahead.clear();
        let mut first: Option<&Stand> = None;
        let k = self.k;
        for op in &m.ops[from..] {
            let made = match op {
                Op::Draw { made } if *made != NONE => *made,
                Op::Mark { .. } | Op::Time { .. } | Op::Wait { .. } | Op::Seen { .. } => continue,
                _ => break,
            };
            let d = &m.draws[made as usize];
            let s = &m.stands[d.stand as usize];
            let f = first.get_or_insert(s);
            if !same(f.depth, s.depth) || (0..8).any(|i| !same(f.colors[i], s.colors[i])) {
                break;
            }
            if let (Corners::Indirect { piece, at, indices: None }, true) = (d.corners, s.quads) {
                if self.ahead.is_empty() {
                    self.end_pass();
                    if self.phase == Phase::Compute {
                        self.outside();
                    } else {
                        self.wait(Access::All, Access::All);
                    }
                    self.c.barriers();
                    self.c.pipeline(&k.own.quads);
                    self.told.compute = 0;
                }
                let to = k.counted_next.fetch_add(32, Relaxed) % k.counted.size;
                let (a, b) = (piece.buffer.address + at, k.counted.address + to);
                self.c.words(0, &[a as u32, (a >> 32) as u32, b as u32, (b >> 32) as u32, crate::QUADS]);
                self.c.dispatch(1, 1, 1);
                self.ahead.push((made, to));
            }
        }
        if !self.ahead.is_empty() {
            self.wait(Access::Compute, Access::All);
        }
    }

    fn draw(&mut self, m: &Made, op: usize, made: u32) {
        let d = &m.draws[made as usize];
        let s = &m.stands[d.stand as usize];
        let sets = [Some(&m.sets[d.vertex as usize]), m.sets.get(d.pixel as usize)];
        let images = |s: &Set| &m.images[s.images.0 as usize..s.images.1 as usize];
        let writes_depth = s.depth.is_some() && (s.raster.depth_write && s.raster.depth_test || s.raster.stencil && s.raster.stencil_write != 0 || s.clears != (None, None));
        let mut changes = self.phase != Phase::Pass || !same(self.depth, s.depth) || (0..8).any(|i| !same(self.colors[i], s.colors[i]));
        // What it looks at must be finished.
        let clash = sets.iter().flatten().flat_map(|s| images(s)).any(|i| self.fresh(i.held) || i.writes && self.seen(i.held)) || writes_depth && s.depth.is_some_and(|t| self.seen(t.held));
        if clash {
            self.end_pass();
            if self.phase != Phase::Compute {
                self.wait(Access::All, Access::All);
            }
            changes = true;
        }
        if changes {
            self.count_ahead(m, op);
            self.begin(s.colors, s.depth);
        }
        for i in sets.iter().flatten().flat_map(|s| images(s)) {
            if i.writes { &i.held.written } else { &i.held.read }.store(self.now, Relaxed);
            self.wrote |= i.writes;
        }
        self.wrote |= sets.iter().flatten().any(|s| m.buffers[s.buffers.0 as usize..s.buffers.1 as usize].iter().any(|b| b.writes));
        if let Some(t) = s.depth.filter(|_| writes_depth) {
            t.held.written.store(self.now, Relaxed);
        }
        // The rectangle drawn to is cut to the targets: nothing may go beyond them.
        let (v, r) = s.view;
        let (x0, y0) = (r.x.max(0), r.y.max(0));
        let (x1, y1) = ((r.x + r.width as i32).min(self.area.0 as i32), (r.y + r.height as i32).min(self.area.1 as i32));
        let rect = Rect { x: x0, y: y0, width: (x1 - x0).max(0) as u32, height: (y1 - y0).max(0) as u32 };
        self.counts.draws += 1;
        if s.clears != (None, None) {
            return self.c.clear_targets(&[], s.clears.0, s.clears.1, rect, self.area.2);
        }
        if self.skips(&d.pipeline.names()) {
            return;
        }
        let Some(pipeline) = d.pipeline.get(self.k.programs) else {
            self.counts.lost += 1;
            return;
        };
        let (c, told) = (&mut self.c, &mut self.told);
        let a = d.pipeline as *const Planned as usize;
        if told.pipeline != a {
            told.pipeline = a;
            c.pipeline(pipeline);
        }
        if told.raster != Some(s.raster) {
            c.raster(&s.raster, told.raster.as_ref());
            told.raster = Some(s.raster);
        }
        if told.view != Some((v, rect)) {
            c.viewports(&[v], &[rect]);
            told.view = Some((v, rect));
        }
        if told.blend_color != Some(s.blend_color) {
            if told.blend_color.is_none() && c.gpu().caps.dynamic_clamp {
                c.clamp_depth(true);
            }
            c.blend_constants(s.blend_color);
            told.blend_color = Some(s.blend_color);
        }
        if told.topology != Some(s.topology) {
            c.topology(s.topology);
            told.topology = Some(s.topology);
        }
        self.uniforms(m, sets[0].unwrap(), false, shaders::first_binding(shaders::Stage::Vertex));
        if let Some(s) = sets[1] {
            self.uniforms(m, s, false, shaders::first_binding(shaders::Stage::Pixel));
        }
        let k = self.k;
        match d.corners {
            // (Fours without indices take them from a list of ours.)
            Corners::Count(n) if s.quads => {
                self.indices(k.quads, 0, true);
                self.c.draw_indexed((n / 4).min(crate::QUADS) * 6, d.instances, 0, 0, 0);
            }
            Corners::Count(n) => self.c.draw(n, d.instances, 0, 0),
            Corners::Indices { piece, at, count, wide } => {
                self.indices(&piece.buffer, at, wide);
                self.c.draw_indexed(count, d.instances, 0, 0, 0);
            }
            Corners::Indirect { indices: None, .. } if s.quads => {
                let Some((_, at)) = self.ahead.iter().find(|a| a.0 == made).copied() else { return };
                self.indices(k.quads, 0, true);
                self.c.draw_indirect(k.counted, at, true, 1, 0);
            }
            Corners::Indirect { piece, at, indices } => {
                if let Some((p, at, wide)) = indices {
                    self.indices(&p.buffer, at, wide);
                }
                self.c.draw_indirect(&piece.buffer, at, indices.is_some(), 1, 0);
            }
        }
        self.step_done(|p| {
            let seen = |q: &crate::space::Piece, at: u64, n: usize| if q.twin { String::new() } else { format!(" peek {:#x} {n}", q.from + at as usize) };
            let numbers = if let Corners::Indirect { piece, at, .. } = d.corners { seen(piece, at, 5) } else { String::new() };
            let what = match d.corners {
                Corners::Count(n) => format!("{n}"),
                Corners::Indices { count, .. } => format!("{count} by indices"),
                Corners::Indirect { indices, .. } => format!("indirect{}", if indices.is_some() { " by indices" } else { "" }),
            };
            let t: Vec<String> = p.colors.iter().flatten().chain(&p.depth).map(|t| t.held.number.to_string()).collect();
            let notes = |i: u32| m.notes.get(i as usize).map_or("", |n| n);
            format!("draw {what} x {} with {} to {}; view {:?} cut {:?}; {:?}; blend {}\n      {}\n    pixels:\n      {}", d.instances, d.pipeline.names(), t.join(" "), s.view.0, s.view.1, s.raster, d.pipeline.blending(), notes(d.vertex), notes(d.pixel)) + &numbers
        });
    }
    fn indices(&mut self, b: &Buffer, at: u64, wide: bool) {
        let x = (b as *const Buffer as usize, at, wide);
        if self.told.index != Some(x) {
            self.told.index = Some(x);
            self.c.index_buffer(b, at, wide);
        }
    }
}
