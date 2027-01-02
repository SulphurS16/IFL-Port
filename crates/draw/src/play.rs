//! Makes commands of lists, in the order the game gave them.
//!
//! Work is kept apart only where one step needs another: each image remembers between which of our waits it was last read and written,
//! compute runs are compared by the memory they touch.

use crate::Card;
use crate::images::{Held, Target};
use crate::list::{BufferUse, Corners, Groups, Made, NONE, Run, Set, Stand, Uniform};
use crate::instead::{Known, What};
use crate::picture::Picture;
use crate::programs::Planned;
use gnm::record::{Op, Place};
use gpu::{Access, Buffer, Commands, Load, Pass, RasterState, Rect, Submission, Topology, Viewport};
use std::path::PathBuf;
use std::sync::atomic::Ordering::*;

/// What the processor is told once the card has done what came before.
#[derive(Clone, Copy, Debug)]
pub enum Mark {
    Number { at: usize, value: u64, bytes: u8 },
    Time { at: usize },
}
/// The marks the card was to write itself in these, if `all` that they are sent with is left out (`gpu::broken`).
pub(crate) fn owed(l: &[gpu::Submission], all: bool) -> Vec<Mark> {
    if !all {
        return Vec::new();
    }
    gpu::owed(l).into_iter().map(|(at, value)| Mark::Number { at, value: value as u64, bytes: 4 }).collect()
}
/// All the marks of lists of which nothing can be recorded: whoever waits for them goes on.
pub(crate) fn marks_of(lists: &[Made]) -> Vec<Mark> {
    lists.iter().flat_map(|l| &l.ops).filter_map(|o| match *o {
        Op::Mark { at, value, bytes } => Some(Mark::Number { at, value, bytes }),
        Op::Time { at } => Some(Mark::Time { at }),
        _ => None,
    }).collect()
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
    clamp: Option<bool>,
    /// Whether draws read colours, or depth, of their own pass.
    own: Option<(bool, bool)>,
    index: Option<(usize, u64, bool)>,
    compute: usize,
    /// What lies in each stage's uniform buffers (runs, vertices, pixels): the buffer, from where on, how many bytes.
    uniforms: [[(usize, u64, u64); gpu::UNIFORMS as usize]; 3],
}

impl Told {
    /// A step of the port's own ran: what runs were told holds no more.
    fn runs_anew(&mut self) {
        (self.compute, self.uniforms[0]) = (0, Default::default());
    }
}
/// Those making commands at once: 0 and 2 onwards the main queue's (a frame's lists are made on several threads), 1 the queue
/// apart.
pub const SLOTS: usize = 6;
/// Figures of a frame.
#[derive(Default, Clone, Copy, Debug)]
pub struct Counts {
    pub draws: u32,
    pub runs: u32,
    pub passes: u32,
    pub waits: u32,
    /// Of them, those that name the numbers draws and runs read from memory.
    pub numbers: u32,
    pub lost: u32,
    /// Runs that went as one with others, and how many such there were.
    pub joined: u32,
    pub joins: u32,
    /// Microseconds spent making commands.
    pub making: u32,
    /// Lists that aren't a frame's (compute work): how many, microseconds making them, and microseconds from being handed over
    /// until the card had done them.
    pub apart: u32,
    pub apart_making: u64,
    pub apart_done: u64,
    /// Of those, how many waited for a submission on the main queue; in how many submissions they went.
    pub apart_after: u32,
    /// How many took something along that waited to be sent, and how many bytes of that went into memory of the game's.
    pub apart_took: (u32, u64),
    pub apart_submissions: u32,
    /// Microseconds from being handed over until submitted.
    pub apart_sent: u64,
    /// Barriers the engine asked for among compute work.
    pub barriers: u32,
    /// Microseconds the card took for frames, and for how many.
    pub card: u64,
    pub card_frames: u32,
    /// Microseconds the card took for pictures between frames, and for how many (`again`).
    pub between: u64,
    pub pictures: u32,
    /// Microseconds the card's thread spent on them (waiting for the next frame's camera included).
    pub following: u64,
    /// Microseconds the card took for the work apart.
    pub card_apart: u64,
    /// Lists apart: microseconds from being handed over until their thread took them, submitted them, the card began and ended
    /// them, their marks thread saw that, and wrote their marks; summed over `apart_hopped` of them.
    pub apart_hops: [u64; 6],
    pub apart_hopped: u32,
    /// Bytes read across the bus and carried along (`Made::across`).
    pub across: [u64; 5],
}

impl Counts {
    /// What was made for one more stretch of a frame.
    pub fn add(&mut self, o: &Counts) {
        (self.draws, self.runs, self.passes, self.waits, self.lost) = (self.draws + o.draws, self.runs + o.runs, self.passes + o.passes, self.waits + o.waits, self.lost + o.lost);
        self.numbers += o.numbers;
        (self.joined, self.joins) = (self.joined + o.joined, self.joins + o.joins);
        self.across.iter_mut().zip(o.across).for_each(|(a, b)| *a += b);
    }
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
    /// The queue it is for, and on the main queue its list's number; which of those making commands it is (`SLOTS`).
    lane: gpu::Lane,
    job: u64,
    slot: usize,
    /// For the other queue: all stretches of the card's memory and the images its steps touch.
    pub touched: Vec<(u64, u64)>,
    pub touched_images: Vec<usize>,
    /// A pass has begun, and nobody has said yet what it draws (`Commands::mile_is`).
    unsaid: bool,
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
    /// Something has written memory since the last wait that named the numbers draws and runs read from there; whether draws of the pass that begins read some.
    numbers: bool,
    reads_numbers: bool,
    /// The pass's targets the engine said must be finished (`Op::Flush`) after this pass drew into them: what reads them after has to
    /// wait. Whether the depth target was read before the pass began.
    flushed: Vec<*const Held>,
    depth_seen_before: bool,
    /// Whether the pass under way has a label (for profilers), and a stretch of its draws with one pipeline (`GPU_LABELS=switches`):
    /// the programs it has, and what kind they are.
    labelled: bool,
    /// `Card::parted`, and the pass under way: its name, and what its last draws were drawn with where that is told apart.
    parted: u8,
    pass: Option<(String, String)>,
    switch: Option<(usize, usize, String)>,
    /// `Card::bare` as it was when the list began.
    bare: u8,
    /// `Card::skip` as it was when the list began (mostly none).
    skip: Vec<String>,
    /// On the queue apart: something was copied or filled that nothing has waited for yet. The next run does, or whatever touches the same memory. (Until 2026-12-25 each copy was waited for by
    /// itself. The engine copies four bytes for each of some 100 particle systems, one after the other, several times a frame: 530 of a frame's 640 full stops, a millisecond of the card's time.)
    copied: bool,
    /// The levels and layers of pictures that were drawn to since the last wait (several layers at once: no level, layer 0).
    parts: std::collections::HashSet<(usize, u32, u32)>,
    /// Textures whose bytes were copied about in the game's memory: sent anew when the game waits for the copies.
    changed: Vec<(&'static Held, Vec<(usize, usize)>)>,
    /// It sent something from memory that is given back afterwards: these commands can't be run again.
    once: bool,
    /// Runs that need no order among themselves, waiting for more of their program (`together`), what lies in their uniform buffers, and memory for their tables.
    small: Vec<Small>,
    small_binds: Vec<Uniform>,
    /// Copies of a few words that wait for each other in the same way: from where, to where, how many words.
    few_words: Vec<[u32; 6]>,
    tables: gnm::arena::Piece,
    /// What was written into the frame's records for commands that go to the other queue (`wrote_there`).
    brought: Vec<(u64, u64)>,
    /// Samples being counted.
    counting: Option<Counting>,
    /// Counts that go into memory as soon as no pass is open: where to, the questions whose answers together are the count.
    counted: Vec<(usize, Vec<u32>)>,
    /// Questions to be given back once the card has done all this.
    asked: Vec<u32>,
    pub marks: Vec<Mark>,
    /// Marks the card writes itself at the end, into the game's memory it reaches where it lies: where (on the card and in the game's
    /// memory), the number. Whether it does.
    on_card: Vec<(&'static Buffer, u64, usize, u32)>,
    card_marks: bool,
    pub counts: Counts,
    /// Numbers of counted draws with corners in fours, worked out ahead for the pass: the draw, the place in `Card::counted`.
    ahead: Vec<(u32, u64)>,
    /// Where the card is, while that is wanted: after each step its time, and what the step was.
    pub trail: Vec<(u32, String)>,
    /// Where a step of the port's own comes in the place of some of the frame's (`instead`), and the recording up to there once it was met.
    known: Option<std::sync::Arc<Known>>,
    /// What says where the large squares of the draw at hand may be worked out by blocks of points: it has a pass of its own for that (`blocks`).
    rates: Option<std::sync::Arc<crate::blocks::Rates>>,
    /// The frame's motion and depth, for the motion blur's steps; while those are under way: the picture of the port's own they look at.
    moves: Option<crate::blur::Moves>,
    blurs: Option<std::sync::Arc<crate::blur::Ours>>,
    cut: Option<usize>,
    /// Where rays come in the place of a step of the frame's (`rays`).
    casts: Option<std::sync::Arc<crate::rays::Casts>>,
    /// Another depth map that draws go into (`into_map`).
    map: Option<&'static Target>,
    /// Which of the frame's steps the pictures after it do without; the recordings that are done, and when the one under way is submitted.
    alone: Option<std::sync::Arc<crate::again::Once>>,
    done: Vec<(Submission, When)>,
    when: When,
    /// All that comes now comes after it.
    after: bool,
    /// `Card::look` as it was when the lists began, and its pictures.
    look: Option<crate::LookAt>,
    looked: Vec<(Picture, PathBuf, f32, u32)>,
    picked: Option<crate::picture::Picked>,
}

/// Samples that are counted between two marks of the game's: where the count goes, the questions so far (a new one for each pass), the
/// one that is open.
struct Counting {
    at: usize,
    asked: Vec<u32>,
    open: Option<u32>,
}

/// A run that waits for others of its program: its groups, all in a row, and which of `Player::small_binds` are its own.
#[derive(Clone, Copy)]
struct Small {
    program: &'static crate::programs::Program,
    pipeline: &'static gpu::Pipeline,
    groups: u32,
    binds: (u32, u32),
}
/// Runs of more groups than this go by themselves; so many of one program are worth to be joined.
const SMALL: u32 = 512;
const FEW: usize = 3;
/// `switch joins off` in a list of steps: each by itself, to compare.
pub static JOINS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// When a recording of a frame's is submitted, where the frame is run again for pictures after it (`again`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum When {
    /// With the frame and each picture.
    Always,
    /// With the frame alone.
    Once,
}
/// What became of some lists.
pub struct Played {
    /// The recordings in their order.
    pub parts: Vec<(Submission, When)>,
    /// Before which of them a step of the port's own comes (`instead`), where these lists have its place.
    pub cut: Option<usize>,
    /// It can't be run again.
    pub once: bool,
    pub now: u32,
    pub marks: Vec<Mark>,
    pub counts: Counts,
    pub trail: Vec<(u32, String)>,
    pub looked: Vec<(Picture, PathBuf, f32, u32)>,
    /// Questions that are free again once the card is done.
    pub asked: Vec<u32>,
    /// For the other queue: what its steps touched.
    pub touched: Vec<(u64, u64)>,
    pub touched_images: Vec<usize>,
    /// For the other queue: what was written into the frame's records for them meanwhile (`Card::apart` copies it over).
    pub brought: Vec<(u64, u64)>,
}

/// The game's program that puts particles that hang together in order: each of up to several hundred reads all others from memory, one after the other. It takes few of the card's cores for long,
/// and the frames' queue, whose full stops wait for such runs too, lost up to half a millisecond a frame by it. The port's own (`own/strands.comp`) does the same in a fifteenth of the time.
const STRANDS: &str = "b02ecb98737ae7d2";
/// `switch strands off` in a list of steps: the game's program, to compare.
pub static STRANDS_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// Where the program's record and its three sets of constants lie, if this run is one of it.
fn strands(m: &Made, s: &Set, r: &Run) -> Option<[u32; 8]> {
    if r.program.name != STRANDS || !STRANDS_ON.load(Relaxed) {
        return None;
    }
    let l = &m.uniforms[s.uniforms.0 as usize..s.uniforms.1 as usize];
    // (Particles of 96 bytes: what the port's own counts on.)
    let known = m.buffers[s.buffers.0 as usize..s.buffers.1 as usize].iter().any(|b| b.writes && b.stride == 96);
    let l: &[Uniform; 4] = l.try_into().ok().filter(|_| known)?;
    let mut at = [0; 8];
    for (to, u) in at.chunks_exact_mut(2).zip(l) {
        let a = u.piece.buffer.address + u.at;
        to.copy_from_slice(&[a as u32, (a >> 32) as u32]);
    }
    Some(at)
}
fn same(a: Option<&'static Target>, b: Option<&'static Target>) -> bool {
    a.map(|x| x as *const Target) == b.map(|x| x as *const Target)
}

impl Player {
    /// `now`: goes on counting from the last one's.
    pub fn new(k: &'static Card, now: u32, lane: gpu::Lane, job: u64, slot: usize) -> Result<Player, String> {
        let c = k.g.commands_on(lane)?;
        Ok(Player { k, c, lane, job, slot, touched: Vec::new(), touched_images: Vec::new(), phase: Phase::Open, unsaid: false, now: now + 1, colors: [None; 8], depth: None, area: (0, 0, 0), told: Told::default(), read: Vec::new(), written: Vec::new(), wrote: false, numbers: true, reads_numbers: false, flushed: Vec::new(), depth_seen_before: false, labelled: false, parted: if lane == gpu::Lane::Main { k.parted.load(Relaxed) } else { 0 }, pass: None, switch: None, bare: k.bare.load(Relaxed), skip: k.skip.lock().clone(), copied: false, parts: Default::default(), changed: Vec::new(), once: false, small: Vec::new(), small_binds: Vec::new(), few_words: Vec::new(), tables: Default::default(), brought: Vec::new(), counting: None, counted: Vec::new(), asked: Vec::new(), marks: Vec::new(), on_card: Vec::new(), card_marks: lane == gpu::Lane::Apart && k.card_marks.load(Relaxed), counts: Counts::default(), ahead: Vec::new(), trail: Vec::new(), map: None, casts: (lane == gpu::Lane::Main).then(|| k.casts.lock().clone()).flatten(), known: None, rates: None, moves: None, blurs: None, cut: None, alone: None, done: Vec::new(), when: When::Always, after: false, look: k.look.lock().clone(), looked: Vec::new(), picked: None })
    }
    /// For the log (`Card::parted`): the card notes when this is done.
    pub(crate) fn part_done(&mut self, name: &str) {
        if self.parted > 0 && let Some(q) = self.note() {
            self.trail.push((q, name.into()));
        }
    }
    /// For the trail: when the card comes to this recording, all it waits for behind it.
    pub(crate) fn begins(&mut self) {
        self.step_done(|_| "begins\n".into());
    }
    /// The frame is to be run again: what of it isn't.
    pub(crate) fn again(&mut self, alone: Option<&std::sync::Arc<crate::again::Once>>) {
        self.alone = alone.cloned();
    }
    /// Leaves out the steps a step of the port's own takes the place of, and cuts the recording there (`Played::cut`).
    pub(crate) fn instead(&mut self, known: Option<&std::sync::Arc<Known>>) {
        self.known = known.cloned();
    }
    /// For the motion blur's steps (`blur`).
    pub(crate) fn blurs(&mut self, m: Option<crate::blur::Moves>) {
        self.moves = m;
    }
    /// The place of a step of the port's own.
    fn cut(&mut self) {
        self.next(When::Always);
        self.cut = Some(self.done.len());
        self.after = true;
    }
    /// What follows is submitted then: in the recording under way if that is too.
    fn turn(&mut self, when: When) {
        if self.when != when {
            self.next(when);
        }
    }
    /// What was recorded so far is one recording, what follows another.
    fn next(&mut self, when: When) {
        self.outside();
        self.c.barriers();
        match self.k.g.commands_on(self.lane) {
            Ok(new) => self.done.push((std::mem::replace(&mut self.c, new).finish(), std::mem::replace(&mut self.when, when))),
            Err(e) => return gpu::say(2, &e),
        }
        // (The new one knows nothing of what was bound.)
        (self.told, self.colors, self.depth, self.area) = (Told::default(), [None; 8], None, (0, 0, 0));
        (self.wrote, self.depth_seen_before) = (false, false);
        self.numbers = true;
        self.flushed.clear();
        self.now += 1;
    }
    pub fn commands(&mut self) -> &mut Commands {
        self.outside();
        self.numbers = true;
        &mut self.c
    }
    /// For small steps of ours among the frame's draws: no pass is under way, all before is waited for, and what comes next binds anew what it needs.
    fn between_passes(&mut self) -> &mut Commands {
        self.outside();
        (self.told, self.numbers) = (Told::default(), true);
        &mut self.c
    }
    /// Draws a step over the whole picture as it is, but for its pixel program: `pipeline` has another one, which gets these words besides.
    pub(crate) fn step_with(&mut self, m: &Made, made: u32, pipeline: &gpu::Pipeline, words: &[u32]) {
        let d = &m.draws[made as usize];
        let s = &m.stands[d.stand as usize];
        self.told = Told::default();
        self.begin(s.colors, s.depth);
        for t in [d.vertex, d.pixel] {
            let t = &m.sets[t as usize];
            m.images[t.images.0 as usize..t.images.1 as usize].iter().for_each(|i| i.held.read[self.slot].store(self.now, Relaxed));
        }
        let c = &mut self.c;
        c.pipeline(pipeline);
        c.raster(&s.raster, None);
        c.viewports(&[s.view.0], &[s.view.1]);
        if c.gpu().caps.dynamic_clamp {
            c.clamp_depth(s.clamp);
        }
        c.blend_constants(s.blend_color);
        c.topology(s.topology);
        self.uniforms(m, &m.sets[d.vertex as usize], false, shaders::first_binding(shaders::Stage::Vertex));
        self.uniforms(m, &m.sets[d.pixel as usize], false, shaders::first_binding(shaders::Stage::Pixel));
        self.c.words(0, words);
        if let Corners::Count(n) = d.corners {
            self.c.draw(n, d.instances, 0, 0);
        }
        self.counts.draws += 1;
        self.told = Told::default();
    }
    /// Draws once more into another depth map than the one they are for, which is empty at first.
    pub(crate) fn into_map(&mut self, l: &[(&Made, u32)], to: &'static Target) {
        self.begin([None; 8], Some(to));
        to.held.written[self.slot].store(self.now, Relaxed);
        let all = Rect { x: 0, y: 0, width: to.width, height: to.height };
        self.c.clear_targets(&[], Some(0.0), None, all, 1);
        self.map = Some(to);
        for (m, made) in l {
            self.draw(m, m.ops.len(), *made);
        }
        self.map = None;
        self.outside();
    }
    /// Rays were sent: for the trail.
    pub(crate) fn sent(&mut self, what: impl FnOnce() -> String) {
        self.step_done(|_| what());
    }
    fn send_changed(&mut self) {
        if !self.changed.is_empty() {
            self.once = true;
            let changed = std::mem::take(&mut self.changed);
            for (x, parts) in &changed {
                self.k.images.renew(x, &self.k.work, Some(parts));
            }
            self.outside();
            if self.lane == gpu::Lane::Main {
                // (Only what these images need: the rest that waits belongs to lists handed over after this one.)
                let images: Vec<usize> = changed.iter().map(|x| x.0.image as *const gpu::Image as usize).collect();
                let w = self.k.work.take_images(&images, self.job);
                self.k.work.record(&mut self.c, w);
            } else {
                // (Compute work copies nothing: what waits is left to the main queue, which notes it.)
                self.k.strange(0, "a list apart from the frames that changes textures");
            }
        }
    }
    pub fn finish(mut self) -> Played {
        self.send_changed();
        self.outside();
        self.c.barriers();
        let mut owes = Vec::new();
        // (A list with marks the card can't write leaves all to the marks' thread: they are seen in their order, as on the console.)
        if !self.marks.is_empty() {
            let card: Vec<Mark> = self.on_card.drain(..).map(|(_, _, at, value)| Mark::Number { at, value: value as u64, bytes: 4 }).collect();
            self.marks.splice(0..0, card);
        }
        if !self.on_card.is_empty() {
            // (All that came before is done, and its writes are where the processor sees them, before a mark says so.)
            self.c.buffers(Access::All, Access::CopyTo);
            self.wait(Access::All, Access::Host);
            self.c.barriers();
            for (b, at, to, value) in std::mem::take(&mut self.on_card) {
                self.c.fill_buffer(b, at, 4, value);
                owes.push((to, value));
            }
        }
        self.wait(Access::All, Access::Host);
        self.now += 1;
        self.step_done(|_| "the end".into());
        if let Some(l) = self.picked.take() {
            *self.k.look.lock() = None;
            *self.k.picked.lock() = Some(l);
        }
        let when = self.when;
        let mut parts = std::mem::take(&mut self.done);
        let last = Played { parts: Vec::new(), cut: self.cut, once: self.once, now: self.now, marks: std::mem::take(&mut self.marks), counts: self.counts, trail: std::mem::take(&mut self.trail), looked: std::mem::take(&mut self.looked), asked: std::mem::take(&mut self.asked), touched: std::mem::take(&mut self.touched), touched_images: std::mem::take(&mut self.touched_images), brought: std::mem::take(&mut self.brought) };
        parts.push((self.c.finish().owes(owes), when));
        Played { parts, ..last }
    }
    /// A number the processor waits for, once the card has done all before it. The card writes it itself where it reaches it (the game's
    /// memory it reads where it lies), as the console's card did: the processor sees it as soon as it is so, without a thread of ours
    /// waking for it. (Numbers of 32 bits, which the card writes in one go.)
    fn mark(&mut self, at: usize, value: u64, bytes: u8) {
        if self.card_marks && bytes == 4 && !self.k.space.own(at) && let Some(p) = self.k.space.find(at, &self.k.work).filter(|p| !p.twin) {
            self.on_card.push((&p.buffer, (at - p.from) as u64, at, value as u32));
            return;
        }
        static TOLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if self.card_marks && !TOLD.swap(true, Relaxed) {
            gpu::say(1, &format!("a mark at {at:#x} ({bytes} bytes) the card doesn't reach: written by the marks' thread"));
        }
        self.marks.push(Mark::Number { at, value, bytes });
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

    /// All of a queue's work but for its reading of numbers from memory.
    fn work(&self) -> Access {
        match self.lane {
            _ if self.k.names_all.load(Relaxed) => Access::All,
            gpu::Lane::Main => Access::Work,
            gpu::Lane::Apart => Access::Compute,
        }
    }
    fn wait_all(&mut self) {
        self.wait(self.work(), self.work());
    }
    /// A draw or a run comes that reads its numbers from memory, where something may have written them since the last wait that said so.
    fn wait_for_numbers(&mut self) {
        if std::mem::take(&mut self.numbers) {
            self.together();
            self.c.buffers(self.work(), Access::Arguments);
            self.counts.numbers += 1;
        }
    }
    fn wait(&mut self, from: Access, to: Access) {
        self.together();
        // (In the trail the card's time before the wait: so what came since the last one is timed as a whole.)
        self.step_done(|_| format!("wait {from:?} {to:?}\n"));
        self.c.buffers(from, to);
        self.now += 1;
        self.read.clear();
        self.written.clear();
        self.copied = false;
        self.parts.clear();
        self.counts.waits += 1;
    }
    fn end_pass(&mut self) {
        if self.phase == Phase::Pass {
            self.count(false);
            if std::mem::take(&mut self.labelled) {
                if self.switch.take().is_some() {
                    self.c.label_end();
                }
                self.c.label_end();
            }
            self.c.end();
            self.phase = Phase::Open;
            if let Some((name, with)) = self.pass.take() {
                self.part_done(&if with.is_empty() { name } else { format!("{name}|{with}") });
            }
            if std::mem::take(&mut self.wrote) {
                self.numbers = true;
                self.wait_all();
            }
        }
    }
    /// No pass and no compute work under way; all that came before is waited for.
    fn outside(&mut self) {
        self.end_pass();
        self.wait_all();
        self.phase = Phase::Open;
        self.put_counts();
    }
    /// The console's card has eight parts that count for themselves, so a count is eight numbers before and eight after (and room for
    /// eight more); whoever wants it adds up the differences. Here each is what one of our questions says.
    fn put_counts(&mut self) {
        let l = std::mem::take(&mut self.counted);
        if l.is_empty() {
            return;
        }
        let places: Vec<_> = l.iter().map(|(at, _)| self.k.space.find(*at, &self.k.work).map(|p| (&p.buffer, (at - p.from) as u64))).collect();
        self.c.barriers();
        for (b, at) in places.iter().flatten() {
            self.c.write_buffer(b, *at, &[0; 32]);
        }
        self.wait(Access::CopyTo, Access::CopyTo);
        self.c.barriers();
        for ((_, asked), place) in l.iter().zip(&places) {
            if let Some((b, at)) = place {
                asked.iter().take(8).enumerate().for_each(|(i, q)| self.c.put_samples(*q, b, at + i as u64 * 16 + 8));
            }
            self.asked.extend(asked);
        }
        self.wait(Access::CopyTo, self.work());
    }
    /// The card begins to count, or stops (with the pass, or because all was drawn that counts).
    fn count(&mut self, on: bool) {
        let Some(s) = &mut self.counting else { return };
        match s.open {
            None if on => {
                s.open = self.k.g.query(gpu::Query::Samples);
                if let Some(q) = s.open {
                    self.c.count_samples(q, true);
                }
            }
            Some(q) if !on => {
                self.c.count_samples(q, false);
                s.open = None;
                s.asked.push(q);
            }
            _ => {}
        }
    }

    pub fn play(&mut self, m: &Made) {
        self.ahead.clear();
        for m in m.all() {
            self.counts.across.iter_mut().zip(m.across).for_each(|(a, b)| *a += b);
        }
        // (Lists behind the one with the step's place come after it.)
        self.after |= self.known.as_ref().is_some_and(|k| k.after(m));
        let list = m as *const Made as usize;
        for (i, op) in m.ops.iter().enumerate() {
            // (Marks and the like in between go with either.)
            if let Some(o) = &self.alone
                && matches!(op, Op::Draw { .. } | Op::Run { .. } | Op::Later { .. } | Op::Copy { .. } | Op::Fill { .. } | Op::Gather { .. } | Op::Collect { .. } | Op::Layers { .. } | Op::Seen { .. } | Op::Blur { .. })
            {
                let when = if o.contains(&(list, i)) { When::Once } else { When::Always };
                self.turn(when);
            }
            match *op {
                Op::Draw { made: NONE } | Op::Run { made: NONE } => self.counts.lost += 1,
                Op::Draw { made } if let Some((c, which)) = self.casts.as_ref().and_then(|c| Some((c.clone(), c.is_at(list, made)?))) => self.send(m, made, &c, which),
                Op::Draw { made } => match self.known.as_ref().map_or(What::Drawn, |k| k.what(m, m.draws[made as usize].pixel)) {
                    What::Drawn => {
                        let known = self.known.clone();
                        let flat = known.as_ref().and_then(|k| k.particles.as_ref());
                        if let Some(f) = flat.filter(|f| f.first == (list, made)) {
                            f.flat.keep(self.between_passes(), f.lit.image);
                        }
                        self.draw(m, i, made);
                        if let Some(f) = flat.filter(|f| f.last == (list, made)) {
                            f.flat.find(self.between_passes(), f.lit.image);
                        }
                        if let Some(g) = known.as_ref().and_then(|k| k.glow.as_ref()).filter(|g| g.at == (list, made)) {
                            g.steady.mix(self.between_passes(), g.target.image, g.lit.image, g.motion.image, g.shares, g.cut);
                        }
                    }
                    What::LeftOut => {}
                    What::Here if self.cut.is_none() => self.cut(),
                    What::Here => {}
                    What::Behind => {
                        self.draw(m, i, made);
                        if self.cut.is_none() {
                            self.cut();
                        }
                    }
                },
                Op::Run { made } => self.run(m, &m.runs[made as usize]),
                Op::Later { list, run } => match m.later.get(list as usize).and_then(|l| Some((l, l.ops.get(run as usize)?))) {
                    Some((l, &Op::Run { made })) if made != NONE => self.run(l, &l.runs[made as usize]),
                    _ => self.counts.lost += 1,
                },
                Op::Mark { at, value, bytes } => self.mark(at, value, bytes),
                Op::Time { at } => self.marks.push(Mark::Time { at }),
                // (Else what needs what is known from what each step touches.)
                Op::Wait { .. } => self.send_changed(),
                Op::Barrier => {
                    self.counts.barriers += 1;
                    // (On the queue apart, as on the console's compute queue, runs go on beside each other but where the engine
                    // says otherwise.)
                    if self.lane == gpu::Lane::Apart {
                        self.wait(Access::Compute, Access::Compute);
                    }
                }
                Op::Flush { at, size, targets } => self.flush(at, size, targets),
                Op::Copy { to, from, size } => self.copy(to, from, size),
                Op::Fill { to, value, size } => self.fill(to, value, size),
                Op::Gather { table, parts, to, places, words } => self.gather(table, parts, to, places, words),
                Op::Collect { table, n, to, which } => self.collect(table, n, to, which),
                Op::Layers { table, n } => self.layers(m, table, n),
                Op::Blur { at: 0 } => self.blurs = None,
                Op::Blur { at } => self.blur(at),
                Op::Seen { at, end: false } => self.counting = Some(Counting { at, asked: Vec::new(), open: None }),
                Op::Seen { end: true, .. } => {
                    self.count(false);
                    self.counted.extend(self.counting.take().map(|s| (s.at, s.asked)));
                }
            }
        }
    }

    /// For development: what a draw's targets hold just now.
    fn look(&mut self, s: &Stand, when: &str) {
        let Some(l) = self.look.clone() else { return };
        self.outside();
        for (i, t) in s.colors.iter().enumerate().filter_map(|(i, t)| t.map(|t| (i, t))) {
            let file = l.name.with_file_name(format!("{}-step-{:05}-{when}-{i}.png", l.name.file_name().unwrap_or_default().display(), self.counts.draws));
            self.looked.extend(Picture::ask(self.k.g, &mut self.c, t.held, 0).map(|p| (p, file, l.bright, 1)));
        }
        self.begin(s.colors, s.depth);
    }
    /// For development (`programs::BOTH`): the picture as it is in front of the game's particles.
    fn keep(&mut self, s: &Stand) -> Option<&'static gpu::Image> {
        let from = s.colors[0]?.held.image;
        let size = (from.desc.width, from.desc.height);
        let kept: &'static gpu::Image = Box::leak(Box::new(self.k.g.image(&crate::flat::desc(size, gpu::Format::RGBA16F)).ok()?));
        let all = gpu::Region { size: [size.0, size.1, 1], layers: 1, ..Default::default() };
        self.outside();
        self.c.image(kept, gpu::Access::Nothing, gpu::Access::All);
        crate::flat::wait(&mut self.c);
        self.c.copy_image(from, &all, kept, &all);
        crate::flat::wait(&mut self.c);
        self.begin(s.colors, s.depth);
        Some(kept)
    }
    /// What it is behind them; `kept`: these were the game's, and the picture is as it was for the port's own.
    fn both(&mut self, s: &Stand, kept: Option<&'static gpu::Image>) {
        let (Some(l), Some(t)) = (self.look.clone(), s.colors[0]) else { return };
        self.outside();
        let file = l.name.with_file_name(format!("{}-{:05}-{}.half", l.name.file_name().unwrap_or_default().display(), self.counts.draws + kept.is_some() as u32, if kept.is_some() { "theirs" } else { "ours" }));
        self.looked.extend(Picture::ask(self.k.g, &mut self.c, t.held, 0).map(|p| (p, file, l.bright, 1)));
        if let Some(kept) = kept {
            let all = gpu::Region { size: [kept.desc.width, kept.desc.height, 1], layers: 1, ..Default::default() };
            crate::flat::wait(&mut self.c);
            self.c.copy_image(kept, &all, t.held.image, &all);
            crate::flat::wait(&mut self.c);
        }
        self.begin(s.colors, s.depth);
    }
    /// For development: what a point of the draw's targets holds behind it.
    fn pick(&mut self, s: &Stand, p: &crate::programs::Planned) {
        let Some((point, file)) = self.look.as_ref().filter(|l| l.program == "*").and_then(|l| Some((*l.points.first()?, l.name.clone()))) else { return };
        let targets: Vec<_> = s.colors.iter().enumerate().filter_map(|(i, t)| t.map(|t| (i, t.held))).collect();
        if targets.is_empty() {
            return;
        }
        if self.picked.is_none() {
            self.picked = crate::picture::Picked::new(self.k.g, self.job, &file);
        }
        self.outside();
        let what = format!("draw {} with {}, blend {}", self.counts.draws, p.names(), p.blending());
        if let Some(l) = &mut self.picked {
            l.take(&mut self.c, &targets, point, &what);
        }
        self.begin(s.colors, s.depth);
    }
    /// Whether a draw is left out (for development).
    fn skips(&self, p: &crate::programs::Planned) -> bool {
        !self.skip.is_empty() && {
            let names = p.names();
            self.skip.iter().any(|s| names.contains(s.as_str()))
        }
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
        // (On the queue apart the engine's own barriers order the runs.)
        self.step_as(l, self.lane == gpu::Lane::Main)
    }
    /// The same, `infer`: whether waits are found from what is touched.
    fn step_as(&mut self, l: &[BufferUse], infer: bool) {
        if self.phase != Phase::Compute {
            self.outside();
            self.phase = Phase::Compute;
        }
        if infer && l.iter().any(|a| self.met(Stretch { from: a.from, to: a.to, loose: a.loose }, a.writes)) {
            self.wait(Access::Compute, Access::Compute);
        }
        self.numbers |= l.iter().any(|a| a.writes);
        for a in l {
            if a.writes { &mut self.written } else { &mut self.read }.push(Stretch { from: a.from, to: a.to, loose: a.loose });
        }
        if self.lane == gpu::Lane::Apart {
            self.touched.extend(l.iter().map(|a| (a.from, a.to)));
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
        if self.lane == gpu::Lane::Main && !self.written.is_empty() && l.iter().any(|u| self.met(of(u), false)) {
            self.wait(Access::Compute, Access::Compute);
        }
        self.read.extend(l.iter().map(of));
        if self.lane == gpu::Lane::Apart {
            self.touched.extend(l.iter().map(|u| { let s = of(u); (s.from, s.to) }));
        }
    }
    fn copy(&mut self, to: Place, from: Place, size: u32) {
        let k = self.k;
        // What lies in textures' memory isn't looked at there: it is copied where the game has it, and sent anew. Also where nobody has made a picture of it yet: one made later takes its pixels
        // from there. (Until 2026-12-24 that was copied on the card alone, and the pictures of some kinds of particles, brought together once after loading, were whatever lay there before: smoke
        // in shards. First written, then looked who has it: a picture made in between has the new ones or is found.)
        if let (Place::Memory(t), Place::Memory(f)) = (to, from)
            && k.space.own(t)
            && k.space.known(f)
        {
            let n = size as usize;
            (k.side.needed)(t, t + n);
            let mut whole = 0;
            (k.side.there)(f, f + n, &mut |a, b| whole += b - a);
            if k.space.own(f) && whole < n {
                static TOLD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                if TOLD.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 8 {
                    gpu::say(2, &format!("FAULT: {n} bytes at {f:#x} are to be copied to {t:#x}, and only {whole} of them are there"));
                }
            } else {
                // SAFETY: the game's own memory, which it names for a copy, and all of it is there.
                unsafe { std::ptr::copy(f as *const u8, t as *mut u8, n) };
            }
            k.work.check.sent(t, t + n);
            let l = k.images.over(t, t + n);
            if !l.is_empty() {
                for x in l {
                    let part = (t, t + size as usize);
                    match self.changed.iter_mut().find(|c| std::ptr::eq(c.0, x)) {
                        Some(c) => c.1.push(part),
                        None => self.changed.push((x, vec![part])),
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
        // (Copies and fills are done before what follows them, as the console's are, on either queue; on the queue apart: `copied`.)
        self.step_as(&[BufferUse { from: a.address + f, to: a.address + f + n, writes: false, loose: false, stride: 0 }, BufferUse { from: b.address + at, to: b.address + at + n, writes: true, loose: false, stride: 0 }], true);
        self.copied = self.lane == gpu::Lane::Apart;
        // (Those of a few words go as one, `together`.)
        // (Where their table would be read across the bus, not: `together`.)
        if n <= 16 && JOINS.load(Relaxed) && self.phase == Phase::Compute && self.k.records_at_hand() {
            let (f, t) = (a.address + f, b.address + at);
            if (f | t) & 3 == 0 {
                return self.few_words.push([f as u32, (f >> 32) as u32, t as u32, (t >> 32) as u32, n as u32 / 4, 0]);
            }
        }
        self.c.barriers();
        self.c.copy_buffer(a, f, b, at, n);
        self.step_done(|_| format!("copy {n}"));
    }
    /// Pieces of textures become layers of others (`gnm::record::Piecework`), from picture to picture.
    fn layers(&mut self, m: &Made, table: usize, n: u32) {
        let k = self.k;
        self.once = true;
        // SAFETY: what `Context::layers` wrote, there until the card has done the frame.
        let l = unsafe { std::slice::from_raw_parts(table as *const gnm::record::Piecework, n as usize) };
        let known = m.pieces.iter().find(|x| x.0 == table).map_or(&[][..], |x| &x.1);
        let pairs: Vec<_> = l.iter().zip(known).filter_map(|(p, [from, to])| Some((p, (*from)?, (*to)?))).filter(|(_, a, b)| a.image.desc.format.is_block() == b.image.desc.format.is_block() && a.image.desc.format.bytes() == b.image.desc.format.bytes()).collect();
        self.counts.lost += (l.len() - pairs.len()) as u32;
        self.outside();
        if self.lane != gpu::Lane::Main {
            return k.strange(0, "a list apart from the frames that puts textures together");
        }
        // (What is on its way into any of these pictures comes first.)
        let mut images: Vec<usize> = pairs.iter().flat_map(|x| [x.1, x.2]).map(|h| h.image as *const gpu::Image as usize).collect();
        images.sort_unstable();
        images.dedup();
        let w = k.work.take_images(&images, self.job);
        k.work.record(&mut self.c, w);
        self.wait(Access::All, Access::All);
        self.c.barriers();
        for (p, a, b) in pairs {
            // (Where textures lack their largest level, both do: `Images::reduced`.)
            for level in a.less().max(b.less())..p.levels {
                let wide = (p.side >> level).max(1);
                // (Some are strips, a single row high.)
                let high = wide.min((b.image.desc.height >> (level - b.less())).max(1));
                let from = gpu::Region { mip: level - a.less(), layer: 0, layers: 1, offset: [(p.at[0] >> level) as i32, (p.at[1] >> level) as i32, 0], size: [wide, high, 1] };
                let to = gpu::Region { mip: level - b.less(), layer: p.layer, offset: [0; 3], ..from };
                if from.mip < a.image.desc.mips && to.mip < b.image.desc.mips && to.layer < b.image.desc.layers {
                    self.c.copy_image(a.image, &from, b.image, &to);
                }
            }
        }
        self.wait(Access::All, Access::All);
        self.c.barriers();
        self.step_done(|_| format!("layers {n}"));
    }
    /// What the motion blur is to look at is worked out, in front of its steps (`own/blur.comp`).
    fn blur(&mut self, at: usize) {
        let k = self.k;
        let there = self.moves.zip(k.address(at)).filter(|(m, _)| (m.motion.image.desc.width, m.motion.image.desc.height) == (m.depth.image.desc.width, m.depth.image.desc.height));
        let Some((m, block)) = there.filter(|_| self.lane == gpu::Lane::Main) else {
            k.blurred[1].fetch_add(1, Relaxed);
            return;
        };
        let d = m.motion.image.desc;
        let ours = match k.own_moves(d.width, d.height) {
            Ok(o) => o,
            Err(e) => return k.strange(0, &format!("the motion blur's own step: {e}")),
        };
        let [depth, motion] = m.entries;
        self.outside();
        self.wait_all();
        self.c.barriers();
        self.c.pipeline(&k.own.blur);
        self.told.runs_anew();
        self.c.words(0, &[block as u32, (block >> 32) as u32, d.width, d.height, depth, motion, ours.slots.first]);
        self.c.dispatch(d.width.div_ceil(8), d.height.div_ceil(8), 1);
        self.wait(Access::All, Access::All);
        self.c.barriers();
        self.step_done(|_| "the blur's own movement".into());
        self.blurs = Some(ours);
        k.blurred[0].fetch_add(1, Relaxed);
    }
    /// Two numbers of each of many records, for the processor (`own/collect.comp`): after all that was handed over before.
    fn collect(&mut self, table: usize, n: u32, to: usize, which: [u32; 2]) {
        let k = self.k;
        let (Some(t), Some(a)) = (k.address(table), k.address(to)) else {
            self.counts.lost += 1;
            return;
        };
        let one = |from: u64, writes: bool| BufferUse { from, to: from + n as u64 * 8, writes, loose: false, stride: 0 };
        self.step_as(&[one(t, false), one(a, true)], true);
        self.wait(Access::Compute, Access::Compute);
        self.c.barriers();
        self.c.pipeline(&k.own.collect);
        self.told.runs_anew();
        let two = |x: u64| [x as u32, (x >> 32) as u32];
        self.c.words(0, &[&two(t)[..], &two(a), &which, &[n]].concat());
        self.c.dispatch(n.div_ceil(64), 1, 1);
        self.step_done(|_| format!("collect from {n}"));
    }
    /// What several programs wrote brought together, by a program of the port's (`own/gather.comp`): after all that was handed over before.
    fn gather(&mut self, table: usize, parts: u32, to: [usize; 2], places: u32, words: [u32; 2]) {
        let k = self.k;
        let (Some(t), Some(a), Some(b)) = (k.address(table), k.address(to[0]), k.address(to[1])) else {
            self.counts.lost += 1;
            return;
        };
        self.step_as(&k.gathers(table, parts, to, places, words), true);
        self.wait(Access::Compute, Access::Compute);
        self.c.barriers();
        self.c.pipeline(&k.own.gather);
        self.told.runs_anew();
        let l = t + gnm::record::lots_at(words) as u64;
        let two = |x: u64| [x as u32, (x >> 32) as u32];
        self.c.words(0, &[two(l), two(t), two(a), two(b), words, [parts, places]].concat());
        self.c.dispatch(1, 1, 1);
        self.wait(Access::Compute, self.work());
        self.step_done(|_| format!("gather {parts} into {places}"));
    }
    fn fill(&mut self, to: Place, value: u32, size: u32) {
        let Some((b, at)) = self.place(to) else {
            self.counts.lost += 1;
            return;
        };
        self.step_as(&[BufferUse { from: b.address + at, to: b.address + at + size as u64, writes: true, loose: false, stride: 0 }], true);
        self.c.barriers();
        self.c.fill_buffer(b, at, size as u64, value);
        self.copied = self.lane == gpu::Lane::Apart;
    }

    // --- Compute ----------------------------------------------------------------------------------------------------------------

    /// A stage's uniform buffers. What lies in one already isn't said again: a draw mostly has all but one of those of the draw before, and each costs the driver and the card's front end.
    /// (Until 2026-12-25 all of both stages were said for every draw.)
    fn uniforms(&mut self, m: &Made, s: &Set, compute: bool, first: u32) {
        self.bind(&m.uniforms[s.uniforms.0 as usize..s.uniforms.1 as usize], compute, first);
    }
    fn bind(&mut self, l: &[Uniform], compute: bool, first: u32) {
        let has = &mut self.told.uniforms[if compute { 0 } else if first == shaders::first_binding(shaders::Stage::Vertex) { 1 } else { 2 }];
        let mut b = [(&self.k.zeros.buffer, 0, 0); gpu::UNIFORMS as usize];
        let (mut from, mut n) = (0, 0);
        for (i, (u, has)) in l.iter().zip(has).enumerate() {
            let size = u.size.min(u.piece.buffer.size - u.at);
            let now = (&u.piece.buffer as *const Buffer as usize, u.at, size);
            if *has == now {
                if n > 0 {
                    self.c.uniforms(compute, first + from as u32, &b[..n]);
                    n = 0;
                }
                continue;
            }
            *has = now;
            if n == 0 {
                from = i;
            }
            b[n] = (&u.piece.buffer, u.at, size);
            n += 1;
        }
        if n > 0 {
            self.c.uniforms(compute, first + from as u32, &b[..n]);
        }
    }
    /// Has the runs that waited for others done: those of one program as one where they are enough, the program itself looking up which of them each of its groups belongs to
    /// (`shaders::Variant::many`). Nobody needs an order among them: whatever would need one waits first, and so comes here.
    fn together(&mut self) {
        if !self.few_words.is_empty() {
            self.copies();
        }
        if self.small.is_empty() {
            return;
        }
        let (mut small, binds) = (std::mem::take(&mut self.small), std::mem::take(&mut self.small_binds));
        self.c.barriers();
        small.sort_by_key(|s| s.pipeline as *const gpu::Pipeline as usize);
        for same in small.chunk_by(|a, b| std::ptr::eq(a.pipeline, b.pipeline)) {
            let program = same[0].program;
            // (Read by their addresses, constants must be as long as the program reads them, and lie on the card. A run by itself gets them through the card's own store for constants, once for a
            // group; joined, each lane reads each word for itself. Across the bus that made an arena half as fast: a test run, 2026-12-26, with the engine's block for constants in the
            // PC's memory, as other programs had taken the card's window.)
            let l = program.constants_read();
            let near = |u: &Uniform| u.piece.twin || u.piece.buffer.direct();
            let whole = |s: &Small| {
                let u = &binds[s.binds.0 as usize..s.binds.1 as usize];
                u.iter().all(near) && u.len() == 1 + l.len() && u[1..].iter().zip(l).all(|(u, c)| c.bytes.is_some_and(|n| u.size.min(u.piece.buffer.size - u.at) >= n as u64))
            };
            let mut rest = same;
            while rest.len() >= FEW && whole(&rest[0]) && let Some(p) = self.k.programs.many(program) {
                // (As many groups as any card takes at once, and as many runs as their numbers can say.)
                let mut groups = 0;
                let n = rest.iter().take_while(|s| { groups += s.groups; groups <= 0xFFFF && whole(s) }).count();
                if n < FEW {
                    break;
                }
                let (some, others) = rest.split_at(n);
                rest = others;
                self.joined(program, p, some, &binds);
            }
            for s in rest {
                let p = s.pipeline as *const _ as usize;
                if self.told.compute != p {
                    self.told.compute = p;
                    self.c.mile(program.hash);
                    self.c.pipeline(s.pipeline);
                }
                self.bind(&binds[s.binds.0 as usize..s.binds.1 as usize], true, 0);
                self.c.dispatch(s.groups, 1, 1);
                self.step_done(|_| format!("run {} Some([{}, 1, 1])\n", program.name, s.groups));
            }
        }
        (small.clear(), self.small = small);
        self.small_binds = binds;
        self.small_binds.clear();
    }
    /// Something was written into the frame's records for these commands: where they are copied over, it has to be on its way before they are (`Card::send_due`, `Card::apart`).
    fn wrote_there(&mut self, at: usize, n: usize) {
        if self.lane == gpu::Lane::Main {
            self.k.is_due(at, at + n);
        } else {
            let l = self.k.to_copy(std::iter::once((at, at + n)));
            self.brought.extend(l);
        }
    }
    /// The copies of a few words as one run of a program of the port's own (`own/copies.comp`).
    fn copies(&mut self) {
        let l = std::mem::take(&mut self.few_words);
        self.c.barriers();
        let at = crate::RECORDS.take(&mut self.tables, l.len() * 24, 16) as usize;
        match self.k.address(at) {
            Some(a) => {
                // SAFETY: new memory of the frame's records, taken for as many rows; only written here.
                unsafe { std::ptr::copy_nonoverlapping(l.as_ptr() as *const u32, at as *mut u32, l.len() * 6) };
                self.wrote_there(at, l.len() * 24);
                self.c.pipeline(&self.k.own.copies);
                self.told.runs_anew();
                self.c.words(0, &[a as u32, (a >> 32) as u32, l.len() as u32]);
                self.c.dispatch(l.len().div_ceil(64) as u32, 1, 1);
                self.step_done(|_| format!("copies {}", l.len()));
            }
            None => self.counts.lost += l.len() as u32,
        }
        self.few_words = l;
        self.few_words.clear();
    }
    /// These runs as one.
    fn joined(&mut self, program: &'static crate::programs::Program, p: &'static gpu::Pipeline, some: &[Small], binds: &[Uniform]) {
        let row = shaders::many_row(some[0].binds.1 as usize - some[0].binds.0 as usize - 1);
        let groups = some.iter().map(|s| s.groups).sum::<u32>();
        let words = some.len() * row + groups as usize;
        let at = crate::RECORDS.take(&mut self.tables, words * 4, 16) as usize;
        let Some(address) = self.k.address(at) else {
            self.counts.lost += some.len() as u32;
            return;
        };
        // SAFETY: new memory of the frame's records, taken for as many words; only written here, front to back.
        let out = unsafe { std::slice::from_raw_parts_mut(at as *mut u32, words) };
        let (rows, list) = out.split_at_mut(some.len() * row);
        let mut k = 0;
        for (i, (to, s)) in rows.chunks_exact_mut(row).zip(some).enumerate() {
            for (to, u) in to.chunks_exact_mut(2).zip(&binds[s.binds.0 as usize..s.binds.1 as usize]) {
                let a = u.piece.buffer.address + u.at;
                (to[0], to[1]) = (a as u32, (a >> 32) as u32);
            }
            for g in 0..s.groups {
                list[k] = i as u32 | g << 16;
                k += 1;
            }
        }
        self.wrote_there(at, words * 4);
        let behind = address + (some.len() * row * 4) as u64;
        self.told.runs_anew();
        self.c.mile(program.hash);
        self.c.pipeline(p);
        self.c.words(0, &[address as u32, (address >> 32) as u32, behind as u32, (behind >> 32) as u32]);
        self.c.dispatch(groups, 1, 1);
        self.counts.joined += some.len() as u32;
        self.counts.joins += 1;
        self.step_done(|_| format!("run {} Some([{groups}, 1, 1]) {} as one\n", program.name, some.len()));
    }
    fn run(&mut self, m: &Made, r: &Run) {
        if !self.skip.is_empty() && self.skip.iter().any(|s| r.program.name.contains(s.as_str())) {
            return;
        }
        let s = &m.sets[r.set as usize];
        self.counts.runs += 1;
        // (Programs on the card read counts of samples: they have to be there.)
        if self.phase != Phase::Compute || !self.counted.is_empty() {
            self.outside();
            self.phase = Phase::Compute;
        }
        if self.copied {
            self.wait(Access::Compute, Access::Compute);
        }
        let images = &m.images[s.images.0 as usize..s.images.1 as usize];
        // (None of the game's looks at the picture behind an upscaler's step. One that did would see the small one the frame no longer goes on in, `instead`.)
        if let Some(x) = self.known.as_ref().filter(|_| self.after).and_then(|k| k.moved)
            && images.iter().any(|i| std::ptr::eq(i.held, x.from))
        {
            self.k.strange(0, &format!("the run {} that looks at the picture behind the upscaler", r.program.name));
        }
        if self.lane == gpu::Lane::Main && images.iter().any(|i| self.fresh(i.held) || i.writes && self.seen(i.held)) {
            self.wait(Access::Compute, Access::Compute);
        }
        self.step_constants(&m.uniforms[s.uniforms.0 as usize..s.uniforms.1 as usize]);
        self.step(&m.buffers[s.buffers.0 as usize..s.buffers.1 as usize]);
        if let Groups::Indirect(p, at) = r.groups {
            let a = p.buffer.address + at;
            self.step(&[BufferUse { from: a, to: a + 12, writes: false, loose: false, stride: 0 }]);
        }
        for i in images {
            (if i.writes { &i.held.written } else { &i.held.read })[self.slot].store(self.now, Relaxed);
            if self.lane == gpu::Lane::Apart {
                self.touched_images.push(i.held.image as *const gpu::Image as usize);
            }
        }
        if matches!(r.groups, Groups::Indirect(..)) {
            self.wait_for_numbers();
        }
        // (What needs no order among itself waits for others of its program. Runs whose pictures change their layout, and those the card counts, go at once.)
        if let Groups::Count([groups, 1, 1]) = r.groups
            && groups <= SMALL
            && JOINS.load(Relaxed)
            && !images.iter().any(|i| i.writes && i.held.image.apart())
            && strands(m, s, r).is_none()
            && !(self.k.trail.load(Relaxed) && !self.k.bench.lock().0.is_empty())
        {
            let from = self.small_binds.len() as u32;
            self.small_binds.extend_from_slice(&m.uniforms[s.uniforms.0 as usize..s.uniforms.1 as usize]);
            return self.small.push(Small { program: r.program, pipeline: r.pipeline, groups, binds: (from, self.small_binds.len() as u32) });
        }
        // (What stays in a layout of its own goes out of it to be written.)
        let apart: Vec<&'static Held> = images.iter().filter(|i| i.writes && i.held.image.apart()).map(|i| i.held).collect();
        apart.iter().for_each(|h| self.c.image(h.image, Access::All, Access::Storage));
        self.c.barriers();
        let p = r.pipeline as *const _ as usize;
        if let Some(at) = strands(m, s, r) {
            self.told.runs_anew();
            self.c.mile(r.program.hash);
            self.c.pipeline(&self.k.own.strands);
            self.c.words(0, &at);
        } else {
            if self.told.compute != p {
                self.told.compute = p;
                self.c.mile(r.program.hash);
                self.c.pipeline(r.pipeline);
            }
            self.uniforms(m, s, true, 0);
        }
        let label = self.c.labelled();
        if label {
            self.c.label(&format!("run {}", r.program.name));
        }
        match r.groups {
            Groups::Count([x, y, z]) => self.c.dispatch(x, y, z),
            Groups::Indirect(p, at) => self.c.dispatch_indirect(&p.buffer, at),
        }
        apart.iter().for_each(|h| self.c.image(h.image, Access::Storage, Access::All));
        if label {
            self.c.label_end();
        }
        if self.parted > 0 {
            self.part_done(&format!("run {}", r.program.name));
        }
        self.step_done(|_| format!("run {} {:?}\n      {}", r.program.name, if let Groups::Count(n) = r.groups { Some(n) } else { None }, m.notes.get(r.set as usize).map_or("", |n| n)));
        if self.k.trail.load(Relaxed) && let Groups::Count([x, y, z]) = r.groups {
            let leaves = Some(&*self.k.bench.lock()).filter(|b| b.0 == r.program.name).map(|b| b.1.clone());
            if let Some(leaves) = leaves {
                // (For development, `bench <program> [<from>:<to>...]` in a list of steps: the same run again and again, whole and with each of those parts of its code left out, in turn, so
                // that the shortest of each can be held against the others whatever else is on the card: where its time goes. Only for programs that don't read what they write.)
                let ways: Vec<_> = std::iter::once(("whole".to_string(), Some(r.pipeline))).chain(leaves.iter().map(|&(a, b)| (format!("{a:x}:{b:x}"), self.k.programs.without(r.program, a, b)))).filter_map(|(n, p)| Some((n, p?))).collect();
                for _ in 0..10 {
                    for (name, p) in &ways {
                        self.wait(Access::Compute, Access::Compute);
                        self.c.barriers();
                        self.c.pipeline(p);
                        self.uniforms(m, s, true, 0);
                        self.c.dispatch(x, y, z);
                        self.step_done(|_| format!("bench {} {name}\n", r.program.name));
                    }
                }
                self.wait(Access::Compute, Access::Compute);
                self.told.runs_anew();
            }
        }
    }

    // --- Draws ------------------------------------------------------------------------------------------------------------------

    /// Whether an image was written since the last wait (and so can't be looked at).
    fn fresh(&self, h: &Held) -> bool {
        h.written[self.slot].load(Relaxed) == self.now
    }
    fn seen(&self, h: &Held) -> bool {
        h.read[self.slot].load(Relaxed) == self.now
    }
    /// The engine says what was drawn into these targets within these bytes must be finished for what reads it after: within a pass
    /// that is noted for the pass's own targets the pass drew into (else what each step touches says what waits for what).
    fn flush(&mut self, at: usize, size: usize, targets: u32) {
        self.step_done(|_| format!("flush {at:#x} {size:#x} {targets:#x}\n"));
        if self.phase != Phase::Pass {
            return;
        }
        let end = at.saturating_add(size);
        let covers = |h: &Held| targets == u32::MAX || h.from < end && at < h.to || h.stencil != 0 && h.stencil < end && at <= h.stencil;
        let l: Vec<*const Held> = self.colors.iter().flatten().chain(&self.depth).map(|t| t.held).filter(|h| self.fresh(h) && covers(h)).map(|h| h as *const Held).collect();
        for h in l {
            if !self.flushed.contains(&h) {
                self.flushed.push(h);
            }
        }
    }
    fn begin(&mut self, colors: [Option<&'static Target>; 8], depth: Option<&'static Target>) {
        self.end_pass();
        if self.phase == Phase::Compute {
            self.outside();
        }
        // (Drawn to since the last wait, but only other levels or layers of it: nothing to wait for. Whatever else writes, compute work and pixels' own writes, is waited for before a pass
        // begins. So the engine's putting together of the particles' pictures, a pass for each level of each layer, became one stretch: before 2026-12-25 it took the card 4 to 6 ms.)
        let part = |t: &Target| (t.held as *const Held as usize, if t.layers == 1 { t.view.desc.mip } else { u32::MAX }, if t.layers == 1 { t.view.desc.layer } else { 0 });
        let again = |t: &&'static Target| self.fresh(t.held) && (t.layers != 1 || self.parts.contains(&part(t)) || self.parts.contains(&(part(t).0, u32::MAX, 0)));
        if colors.iter().flatten().any(|t| again(t) || self.seen(t.held)) || depth.is_some_and(|t| self.fresh(t.held)) {
            self.wait_all();
        }
        self.parts.extend(colors.iter().flatten().map(|t| part(t)));
        self.depth_seen_before = depth.is_some_and(|t| self.seen(t.held));
        self.flushed.clear();
        let all = colors.iter().flatten().chain(&depth);
        self.area = all.fold((u32::MAX, u32::MAX, u32::MAX), |a, t| (a.0.min(t.width), a.1.min(t.height), a.2.min(t.layers)));
        if self.area.0 == u32::MAX {
            self.area = (1, 1, 1);
        }
        (self.colors, self.depth) = (colors, depth);
        colors.iter().flatten().for_each(|t| t.held.written[self.slot].store(self.now, Relaxed));
        let p = Pass { colors: colors.map(|t| t.map(|t| (&t.view, Load::Keep))), depth: depth.map(|t| (&t.view, Load::Keep, Load::Keep, false)), width: self.area.0, height: self.area.1, layers: self.area.2 };
        if self.reads_numbers {
            self.wait_for_numbers();
        }
        // (What it draws first is known in a moment: `draw`.)
        self.c.mile(0);
        self.unsaid = true;
        if let Some(r) = &self.rates {
            self.c.rate(&r.view, self.k.g.caps.coarse);
        }
        self.c.begin(&p);
        self.phase = Phase::Pass;
        self.counts.passes += 1;
    }

    /// Counted draws with corners in fours need other numbers: worked out for all the pass that begins will draw.
    fn count_ahead(&mut self, m: &Made, from: usize) {
        self.ahead.clear();
        self.reads_numbers = false;
        let mut first: Option<&Stand> = None;
        let k = self.k;
        for op in &m.ops[from..] {
            let made = match op {
                Op::Draw { made } if *made != NONE => *made,
                Op::Mark { .. } | Op::Time { .. } | Op::Wait { .. } | Op::Seen { .. } | Op::Barrier | Op::Flush { .. } => continue,
                _ => break,
            };
            let d = &m.draws[made as usize];
            let s = &m.stands[d.stand as usize];
            let f = first.get_or_insert(s);
            if !same(f.depth, s.depth) || (0..8).any(|i| !same(f.colors[i], s.colors[i])) {
                break;
            }
            self.reads_numbers |= matches!(d.corners, Corners::Indirect { .. });
            if let (Corners::Indirect { piece, at, indices: None }, true) = (d.corners, s.quads) {
                if self.ahead.is_empty() {
                    self.end_pass();
                    if self.phase == Phase::Compute {
                        self.outside();
                    } else {
                        self.wait_all();
                    }
                    self.c.barriers();
                    self.c.pipeline(&k.own.quads);
                    self.told.runs_anew();
                }
                let to = k.counted_next.fetch_add(32, Relaxed) % k.counted.size;
                let (a, b) = (piece.buffer.address + at, k.counted.address + to);
                self.c.words(0, &[a as u32, (a >> 32) as u32, b as u32, (b >> 32) as u32, crate::QUADS]);
                self.c.dispatch(1, 1, 1);
                self.numbers = true;
                self.ahead.push((made, to));
            }
        }
        if !self.ahead.is_empty() {
            self.wait(Access::Compute, self.work());
        }
    }

    fn draw(&mut self, m: &Made, op: usize, made: u32) {
        let d = &m.draws[made as usize];
        let s = &m.stands[d.stand as usize];
        let sets = [Some(&m.sets[d.vertex as usize]), m.sets.get(d.pixel as usize)];
        // (The frame goes on in a larger target: `instead`.)
        let moved = self.known.as_ref().filter(|_| self.after).and_then(|k| k.moved);
        let larger = moved.and_then(|x| x.stand(s)).or_else(|| {
            let mut n = s.clone();
            n.depth = Some(self.map?);
            Some(n)
        });
        let s = larger.as_ref().unwrap_or(s);
        if let Some(x) = moved {
            for t in sets.iter().flatten() {
                for i in m.images[t.images.0 as usize..t.images.1 as usize].iter().filter(|i| std::ptr::eq(i.held, x.from) && !i.writes) {
                    let r = &m.uniforms[t.uniforms.0 as usize];
                    // SAFETY: the stage's record, which the processor wrote for this frame alone; the card reads it once this is handed over.
                    unsafe { ((r.piece.from + r.at as usize) as *mut u32).add(i.word as usize).write_volatile(x.to.entry) };
                }
            }
        }
        // (Its steps look at the port's own picture in the place of the engine's motion.)
        if let (Some(o), Some(x)) = (&self.blurs, self.moves) {
            for t in sets.iter().flatten() {
                for i in m.images[t.images.0 as usize..t.images.1 as usize].iter().filter(|i| std::ptr::eq(i.held, x.motion) && !i.writes) {
                    let r = &m.uniforms[t.uniforms.0 as usize];
                    // SAFETY: as above.
                    unsafe { ((r.piece.from + r.at as usize) as *mut u32).add(i.word as usize).write_volatile(o.slots.first) };
                }
            }
        }
        // (Flat particles: how long they take the card is asked each time, and where that is long enough their large squares are worked out by blocks.)
        let smoke = d.pipeline.programs().1.filter(|p| (p.hand || p.name == crate::programs::FLAT[1]) && self.lane == gpu::Lane::Main && self.alone.is_none()).map(|p| p.hand);
        let mut asked = [None; 3];
        if smoke == Some(true) {
            crate::blocks::DRAWN[0].fetch_add(1, Relaxed);
            self.by_blocks(m, d, s, &mut asked);
        }
        let images = |s: &Set| &m.images[s.images.0 as usize..s.images.1 as usize];
        // What is really looked at where another stands in its place: that one has to be finished. (Until 2026-12-26 the check went by the one the draw names, which nothing draws to any more from the
        // step on. With an upscaler and a scene smaller than the picture, what copies the picture came before the last of it was there: the overlay stood in shreds.)
        let looked_at = |i: &crate::list::ImageUse| moved.filter(|x| !i.writes && std::ptr::eq(i.held, x.from)).map_or(i.held, |x| x.to.color.held);
        let writes_depth = s.depth.is_some() && (s.raster.depth_write && s.raster.depth_test || s.raster.stencil && s.raster.stencil_write != 0 || s.clears != (None, None));
        // (A counted draw with corners in fours whose numbers aren't there yet, as in a pass that goes on from the list before: they are worked
        // out between two passes.)
        let uncounted = s.quads && matches!(d.corners, Corners::Indirect { indices: None, .. }) && !self.ahead.iter().any(|a| a.0 == made);
        // (Numbers written since the pass began, or before one that goes on from another list: a wait has to name them, and none can be within a pass.)
        let unread = self.numbers && matches!(d.corners, Corners::Indirect { .. });
        let mut changes = uncounted || unread || self.rates.is_some() || self.phase != Phase::Pass || !same(self.depth, s.depth) || (0..8).any(|i| !same(self.colors[i], s.colors[i]));
        // What it looks at must be finished; but what it reads of its own targets is what the console's card would read: what the
        // pass drew so far may or may not be there, all before the engine's last word that it must be finished is (`flush`). (Were
        // they drawn before the pass began, it begins after a wait.) In the same way it may write the depth target the pass read.
        let own = |h: &Held| s.colors.iter().flatten().chain(&s.depth).any(|t| std::ptr::eq(t.held, h)) && !self.flushed.contains(&(h as *const Held));
        let clash = sets.iter().flatten().flat_map(|s| images(s)).any(|i| if i.writes { self.fresh(i.held) || self.seen(i.held) } else { self.fresh(looked_at(i)) && !own(looked_at(i)) })
            || writes_depth && s.depth.is_some_and(|t| self.seen(t.held)) && (changes || self.depth_seen_before);
        if clash {
            self.end_pass();
            if self.phase != Phase::Compute {
                self.wait_all();
            }
            changes = true;
        }
        if changes {
            self.count_ahead(m, op);
            self.begin(s.colors, s.depth);
            // (For profilers: the pass named by its size, its targets' formats and its first draw's programs.)
            if self.c.labelled() || self.parted > 0 {
                let f = |t: &Target| format!("{:?}", t.format);
                let targets: Vec<String> = s.colors.iter().flatten().map(|t| f(t)).chain(s.depth.map(|t| format!("depth {}", f(t)))).collect();
                let name = format!("pass {}x{}x{} {}: {}", self.area.0, self.area.1, self.area.2, targets.join("+"), d.pipeline.names());
                if self.c.labelled() {
                    self.c.label(&name);
                    self.labelled = true;
                }
                if self.parted > 0 {
                    let split = self.parted > 1 && self.k.split.lock().contains(&name);
                    self.pass = Some((name, if split { d.pipeline.names() } else { String::new() }));
                }
            }
        }
        // (In a pass that is told apart by what it draws with: what was drawn until now is done.)
        if let Some((name, with)) = self.pass.as_mut().filter(|p| !p.1.is_empty())
            && let now = d.pipeline.names()
            && *with != now
        {
            let done = format!("{name}|{}", std::mem::replace(with, now));
            self.part_done(&done);
        }
        let mut own = (false, false);
        for i in sets.iter().flatten().flat_map(|s| images(s)) {
            (if i.writes { &i.held.written } else { &looked_at(i).read })[self.slot].store(self.now, Relaxed);
            self.wrote |= i.writes;
            if i.held.drawn && !i.writes {
                let mine = |t: &Target| std::ptr::eq(t.held, i.held);
                let which = (s.colors.iter().flatten().any(|t| mine(t)), s.depth.is_some_and(|t| mine(t)));
                if (which.0 || which.1) && i.held.image.desc.usage & gpu::usage::OWN == 0 {
                    self.k.images.found_looped(i.held, &d.pipeline.names());
                } else {
                    // (A depth that is only looked at and tested against isn't drawn to: said otherwise, a card may leave the test for later. The port's own programs for particles count on it, `programs::FLAT`.)
                    let looks_only = which.1 && d.pipeline.programs().1.is_some_and(|p| p.hand);
                    own = (own.0 | which.0, own.1 | which.1 && !looks_only);
                }
            }
        }
        self.wrote |= sets.iter().flatten().any(|s| m.buffers[s.buffers.0 as usize..s.buffers.1 as usize].iter().any(|b| b.writes));
        if let Some(t) = s.depth.filter(|_| writes_depth) {
            t.held.written[self.slot].store(self.now, Relaxed);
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
        if self.skips(&d.pipeline) {
            return;
        }
        let planned = d.blocks.filter(|_| self.rates.is_some()).unwrap_or(d.pipeline);
        let Some(pipeline) = planned.get(self.k.programs) else {
            self.counts.lost += 1;
            return;
        };
        let flat = if crate::programs::BOTH.load(Relaxed) { d.pipeline.programs().1.filter(|p| p.hand || p.name == crate::programs::FLAT[1]).map(|p| p.hand) } else { None };
        let both = flat.is_some() && self.look.as_ref().is_some_and(|l| l.program == "both");
        let mut kept = None;
        if flat == Some(false) {
            if !both {
                return;
            }
            kept = self.keep(s);
        }
        // (At most ten draws of a frame: their pictures take room.)
        let looks = self.looked.len() < 40 && self.look.as_ref().is_some_and(|l| d.pipeline.names().contains(&l.program));
        if looks {
            self.look(s, "a");
        }
        let (c, told) = (&mut self.c, &mut self.told);
        let a = planned as *const Planned as usize;
        let switched = told.pipeline != a;
        if std::mem::take(&mut self.unsaid) {
            let (v, p) = d.pipeline.programs();
            c.mile_is(p.map_or(v.hash, |p| p.hash));
        }
        if switched {
            told.pipeline = a;
            c.pipeline(pipeline);
            if self.labelled && switch_labels() {
                self.label_switch(d.pipeline);
            }
        }
        let (c, told) = (&mut self.c, &mut self.told);
        if told.raster != Some(s.raster) {
            c.raster(&s.raster, told.raster.as_ref());
            told.raster = Some(s.raster);
        }
        let rect = if self.bare == 0 { rect } else { Rect { x: 0, y: 0, width: 0, height: 0 } };
        if told.view != Some((v, rect)) {
            c.viewports(&[v], &[rect]);
            told.view = Some((v, rect));
        }
        // (A card that can't change it while recording has it in the pipelines: held, always.)
        if told.clamp != Some(s.clamp) {
            if c.gpu().caps.dynamic_clamp {
                c.clamp_depth(s.clamp);
            }
            told.clamp = Some(s.clamp);
        }
        if told.own != Some(own) {
            c.reads_own(own.0, own.1);
            told.own = Some(own);
        }
        if told.blend_color != Some(s.blend_color) {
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
        self.count(true);
        let k = self.k;
        if self.rates.is_some() {
            self.c.words(0, &[(s.depth.map_or(0, |t| t.height) as f32 / 2.0).to_bits()]);
        }
        if smoke.is_some() {
            asked[1] = self.note();
        }
        let instances = if self.bare == 2 { 0 } else { d.instances };
        match d.corners {
            // (Fours without indices take them from a list of ours.)
            Corners::Count(n) if s.quads => {
                self.indices(k.quads, 0, true);
                self.c.draw_indexed((n / 4).min(crate::QUADS) * 6, instances, 0, 0, 0);
            }
            Corners::Count(n) => self.c.draw(n, instances, 0, 0),
            Corners::Indices { piece, at, count, wide } => {
                self.indices(&piece.buffer, at, wide);
                self.c.draw_indexed(count, instances, 0, 0, 0);
            }
            Corners::Indirect { indices: None, .. } if s.quads => {
                let Some((_, at)) = self.ahead.iter().find(|a| a.0 == made).copied() else {
                    self.counts.lost += 1;
                    return;
                };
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
        if let Some(ours) = smoke {
            asked[2] = self.note();
            k.blocks.costs.lock().ask(k.g, ours, asked);
        }
        if looks {
            self.look(s, "b");
        }
        if both {
            self.both(s, kept);
        }
        if self.rates.take().is_some() {
            // (Nothing else is made for such a pass.)
            self.end_pass();
            self.told.pipeline = 0;
        }
        self.pick(s, d.pipeline);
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
            format!("draw {what} x {} with {} to {}; view {:?} cut {:?}; {:?}; blend {}{}\n      {}\n    pixels:\n      {}", d.instances, d.pipeline.names(), t.join(" "), s.view.0, s.view.1, s.raster, d.pipeline.blending(), if switched { "; switched" } else { "" }, notes(d.vertex), notes(d.pixel)) + &numbers
        });
    }
    /// The card's time once it is through with all so far.
    fn note(&mut self) -> Option<u32> {
        let q = self.k.g.query(gpu::Query::Time)?;
        self.c.note_time(q);
        Some(q)
    }
    /// In front of a draw of flat particles: where it pays, outlines are looked for, and the draw gets a pass of its own in which its large squares are worked out by blocks elsewhere (`blocks`).
    fn by_blocks(&mut self, m: &Made, d: &crate::list::Draw, s: &Stand, asked: &mut [Option<u32>; 3]) {
        let k = self.k;
        let on = k.blocks.costs.lock().by_blocks(k.g) && k.g.caps.coarse > 0;
        let Some(depth) = s.depth.filter(|t| on && d.blocks.is_some() && t.layers == 1 && (t.view.desc.mip, t.view.desc.layer) == (0, 0)) else { return };
        // (Its number in the card's table, as the draw's own pixel program looks at it; the two numbers that lead from a depth to a distance, out of the vertex program's constants.)
        let (Some(pixels), corners) = (m.sets.get(d.pixel as usize), &m.sets[d.vertex as usize]) else { return };
        let record = |s: &Set| &m.uniforms[s.uniforms.0 as usize];
        let Some(i) = m.images[pixels.images.0 as usize..pixels.images.1 as usize].iter().find(|i| !i.writes && std::ptr::eq(i.held, depth.held)) else { return };
        let Some(eye) = crate::programs::eye(d.pipeline.programs().0).and_then(|at| m.uniforms.get(corners.uniforms.0 as usize + at)).filter(|u| !u.piece.twin && u.size >= 40) else { return };
        // SAFETY: the stage's record and its constants, which the processor wrote for this frame and sees; the card reads them once this is handed over.
        let (entry, way) = unsafe { (((record(pixels).piece.from + record(pixels).at as usize) as *const u32).add(i.word as usize).read(), ((eye.piece.from + eye.at as usize + 32) as *const [u32; 2]).read_unaligned()) };
        let [a, b] = way.map(f32::from_bits);
        if !(a.is_finite() && b.is_finite() && b > 0.0) {
            return;
        }
        let Some(r) = k.blocks.rates(k.g, (depth.width, depth.height)) else { return };
        self.outside();
        asked[0] = self.note();
        k.blocks.look(k, &mut self.c, entry, &r, way);
        self.told.runs_anew();
        self.step_done(|_| "outlines for smoke".into());
        crate::blocks::DRAWN[1].fetch_add(1, Relaxed);
        self.rates = Some(r);
    }
    /// For profilers: a label for each stretch of a pass's draws with one pipeline, saying which of its programs changed and what kind
    /// the programs before and now are (`k` its pixel program discards, `z` writes depth, `m` writes memory, `e` has its tests early,
    /// `n` there is none).
    fn label_switch(&mut self, p: &crate::programs::Planned) {
        let (v, x) = p.programs();
        let kind = |x: Option<&'static crate::programs::Program>| -> String {
            let Some(s) = x.and_then(|x| self.k.programs.translated(x)) else { return "n".into() };
            let words = x.and_then(|x| self.k.programs.words_anew(x)).unwrap_or_default();
            let ops = spirv_ops(&words);
            let kills = ops.iter().any(|(op, _)| matches!(op, 252 | 4416 | 5380));
            let early = ops.iter().any(|(op, w)| *op == 16 && w.get(2) == Some(&9));
            [(kills, 'k'), (s.writes_depth, 'z'), (s.writes_memory, 'm'), (early, 'e')].iter().filter(|f| f.0).map(|f| f.1).collect::<String>() + "."
        };
        let now = (v as *const _ as usize, x.map_or(0, |x| x as *const _ as usize), kind(x));
        let name = match &self.switch {
            Some((a, b, was)) => format!("pipe {}{} {was}>{} : {} {}", if *a != now.0 { 'V' } else { '-' }, if *b != now.1 { 'P' } else { '-' }, now.2, v.name, x.map_or("-", |x| &x.name)),
            None => format!("pipe first {} : {} {}", now.2, v.name, x.map_or("-", |x| &x.name)),
        };
        if self.switch.is_some() {
            self.c.label_end();
        }
        self.c.label(&name);
        self.switch = Some(now);
    }
    fn indices(&mut self, b: &Buffer, at: u64, wide: bool) {
        let x = (b as *const Buffer as usize, at, wide);
        if self.told.index != Some(x) {
            self.told.index = Some(x);
            self.c.index_buffer(b, at, wide);
        }
    }
}

/// Whether each stretch of draws with one pipeline gets a label of its own (for profilers: GPU_LABELS=switches).
fn switch_labels() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("GPU_LABELS").is_ok_and(|v| v == "switches"))
}
/// A SPIR-V module's instructions: each one's number and words.
fn spirv_ops(words: &[u32]) -> Vec<(u32, &[u32])> {
    let mut l = Vec::new();
    let mut i = 5;
    while i < words.len() {
        let n = (words[i] >> 16) as usize;
        if n == 0 || i + n > words.len() {
            break;
        }
        l.push((words[i] & 0xFFFF, &words[i..i + n]));
        i += n;
    }
    l
}
