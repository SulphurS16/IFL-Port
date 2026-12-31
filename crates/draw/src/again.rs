//! Pictures between the game's frames: what a frame ran is run once more with some of its constants changed, for a moment a part of a
//! frame's time after it. The game sees nothing of it. (After another port of the author's, `d3d/again.rs`, and another port,
//! `render/between.rs`: `docs/PROVENANCE.md`.)
//!
//! * While pictures are wanted (`Card::between`), a frame's recordings are made to be submitted more than once, with what is done once (what
//!   waits to be sent, the times) in recordings of their own around them.
//! * What changes is said by whoever knows the game (`Follow`): rows of numbers the card's programs read, as they are to be or times a matrix of the
//!   picture's. A program of the port's own brings them there on the card's time in front of the recordings (`own/rows.comp`): thousands of
//!   places cost the processor next to nothing a picture. Nobody reads them after the frame but the next picture, so nothing is put back.
//! * Images that are read before they are drawn anew carry something over from the frame before (the anti-aliasing's last picture, the
//!   fog's). **Each picture between two frames has its own of them**, those it left the frame before: so the first pictures after each
//!   frame are a sequence of their own, one of the game's frames apart like the frames themselves, and everything the game's programs say of
//!   "the frame before" (where things were, how the picture was shifted for the anti-aliasing) holds for it. The game's own are put aside
//!   before the first picture and back after the last.
//! * Some of a frame's steps are left out: runs that put their results where they found what they work on, which the frame doesn't fill again
//!   itself (`Card::once`): they would do it twice. So a frame made for this is cut into recordings that go with each picture or with the
//!   frame alone (`play::When`). (Shadow maps are drawn for each picture: kept from the frame, whoever moves stood partly in their own
//!   shadow of a moment before.)
//! * Things drawn from records the card itself writes (a game's particles) are shifted there, by a part of the way each went in the
//!   frame's own step: the programs that move them note it beside the records (`shaders::Moves`, `Card::beside`). Behind the last picture
//!   they stand where the frame had them.
//! * The game goes on only when the last picture after a frame is done, where it waits for that frame (`Card::wait_for`): until then the
//!   memory the frame's lists name stays as it is.

use crate::images::Held;
use crate::instead::Found;
use crate::list::{Made, NONE};
use crate::picture::Picture;
use crate::play::{Counts, Mark, When};
use crate::{Card, Frame, Job, Wanted, Watched};
use gnm::record::Op;
use gpu::{Access, Image, Lane, Query, Region, Submission};
use std::collections::HashMap;
use std::path::PathBuf;

/// For development: every row that changes for a picture is looked at (`Card::check_rows`).
pub static ROWS_CHECKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// At most so many pictures after a frame.
pub const MOST: usize = 3;

pub type Matrix = [[f32; 4]; 4];

/// Rows of four numbers and where the card's programs read them: whole ones, or three numbers of each one after another.
#[derive(Default)]
pub struct Rows {
    /// As `own/rows.comp` reads them: the card's address, the first of `rows`, how many of them, of what kind and by which matrix.
    places: Vec<[u32; 4]>,
    rows: Vec<[f32; 4]>,
    /// Places that belong in a draw's record (`in_record`), for `Card::check_rows`.
    in_records: std::collections::HashSet<u64>,
}
/// (A place has at most so many: long ones are cut, so that the card's threads share them.)
const AT_ONCE: usize = 64;
impl Rows {
    pub fn clear(&mut self) {
        self.places.clear();
        self.rows.clear();
        self.in_records.clear();
    }
    /// Four words that stand in the record of a draw or a run itself: the plane that cuts its triangles, where a list it reads lies.
    pub fn in_record(&mut self, to: u64, words: [f32; 4]) {
        if ROWS_CHECKED.load(std::sync::atomic::Ordering::Relaxed) {
            self.in_records.insert(to);
        }
        self.add(to, &[words], None, false);
    }
    /// The rows the card is to find at an address of its own (`Card::address`): as they are, or each times a matrix of the picture's
    /// (`Changes::matrices`, by number). `three`: only the first three numbers of each are there.
    #[inline]
    pub fn add(&mut self, mut to: u64, rows: &[[f32; 4]], by: Option<u32>, three: bool) {
        for r in rows.chunks(AT_ONCE) {
            let how = r.len() as u32 | (three as u32) << 8 | by.map_or(0, |b| b + 1) << 9;
            self.places.push([to as u32, (to >> 32) as u32, self.rows.len() as u32, how]);
            self.rows.extend_from_slice(r);
            to += (r.len() * if three { 12 } else { 16 }) as u64;
        }
    }
    /// So many rows that lie on the card already: from there to there, as they are or each times a matrix. `place`: the first three numbers of each are a
    /// place, which goes by the matrix as a point does; the fourth stays.
    pub fn bring(&mut self, mut to: u64, mut from: u64, mut rows: usize, by: Option<u32>, place: bool) {
        while rows > 0 {
            let n = rows.min(AT_ONCE);
            let how = n as u32 | 0x80 | (place as u32) << 8 | by.map_or(0, |b| b + 1) << 9;
            self.places.push([to as u32, (to >> 32) as u32, self.rows.len() as u32, how]);
            self.rows.push([from as u32, (from >> 32) as u32, 0, 0].map(f32::from_bits));
            (to, from, rows) = (to + n as u64 * 16, from + n as u64 * 16, rows - n);
        }
    }
    /// The rows of place `n` (in the order of `add`; at most 64 of them went there) are times another matrix after all.
    #[inline]
    pub fn times(&mut self, n: usize, by: u32) {
        let how = &mut self.places[n][3];
        *how = *how & 0x1ff | (by + 1) << 9;
    }
    pub fn append(&mut self, other: &Rows) {
        let from = self.rows.len() as u32;
        self.places.extend(other.places.iter().map(|p| [p[0], p[1], p[2] + from, p[3]]));
        self.in_records.extend(&other.in_records);
        self.rows.extend_from_slice(&other.rows);
    }
    pub fn len(&self) -> usize {
        self.places.len()
    }
    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }
}

/// What the frame's programs are to find for one picture: rows of its own, and the matrices for those gathered once for all of them.
#[derive(Default)]
pub struct Changes {
    pub rows: Rows,
    pub matrices: Vec<Matrix>,
    /// How much further what is drawn from records (`Layout::moves`) goes on the way it went in the frame's step (1: as far again), and the
    /// longest way that counts as going.
    pub on: f32,
    pub most: f32,
}

/// Memory beside records that things are drawn from: how far each went, noted by the programs that move them.
struct Beside {
    /// Where the records lie on the card, the bytes of one, how many there are.
    records: u64,
    stride: u32,
    count: u32,
    ways: gpu::Buffer,
    /// The number of the last step that wrote them.
    step: u32,
}
#[derive(Default)]
pub(crate) struct Besides {
    l: Vec<Beside>,
    /// The records written last, and how many steps there were.
    last: u64,
    steps: u32,
}
/// The records a frame is drawn from, with what lies beside them.
#[derive(Clone, Copy)]
struct Ways {
    records: u64,
    ways: u64,
    count: u32,
    stride: u32,
    step: u32,
}

/// Whoever knows the game: which of a frame's constants follow the camera, what moves.
pub trait Follow: Send {
    /// A frame has been handed to the card: its lists (the memory they name stays as it is until its last picture is done). How many
    /// pictures are to come after it; `rows`: what all of them are to find, times a matrix of each one's; `aside`: what the card is to put aside before the
    /// first of them changes it.
    fn frame(&mut self, k: &'static Card, lists: &[Made], f: &Frame, rows: &mut Rows, aside: &mut Rows) -> usize;
    /// What the frame's programs are to find for picture `i`. `own`: the images that carry something over hold what the picture in its place
    /// left the frame before; else the frame's own. False: no picture, and none after it.
    fn change(&mut self, k: &'static Card, i: usize, own: bool, out: &mut Changes) -> bool;
    /// Files to be made of picture `i` (for tests).
    fn wanted(&mut self, i: usize, f: &Frame) -> Vec<Wanted>;
    /// How long after the frame it is to be shown.
    fn moment(&self, i: usize) -> std::time::Duration;
    /// Picture `i` goes on from the one before it (for tests), not from the one in its place after the last frame.
    fn goes_on(&self, _i: usize) -> bool {
        false
    }
}

/// A frame made so that it can be run again.
pub(crate) struct Kept {
    pub head: Submission,
    /// Each with when it is submitted.
    pub parts: Vec<(Submission, When)>,
    /// Before which of them a step of the port's own comes (`instead`).
    pub cut: Option<usize>,
    /// They can be run again.
    pub again: bool,
    pub tail: Submission,
    pub marks: Vec<Mark>,
    pub counts: Counts,
    pub asked: Vec<u32>,
    pub pictures: Vec<(Picture, PathBuf, f32, u32)>,
}

/// Rows as the card finds them: their places, themselves, how many places.
#[derive(Clone, Copy)]
struct Gathered {
    places: u64,
    rows: u64,
    count: u32,
}

/// The bytes of numbers.
trait Bytes {
    fn as_bytes(&self) -> &[u8];
}
impl Bytes for [u32] {
    fn as_bytes(&self) -> &[u8] {
        // SAFETY: plain numbers.
        unsafe { std::slice::from_raw_parts(self.as_ptr() as *const u8, self.len() * 4) }
    }
}
impl Bytes for [f32] {
    fn as_bytes(&self) -> &[u8] {
        // SAFETY: plain numbers.
        unsafe { std::slice::from_raw_parts(self.as_ptr() as *const u8, self.len() * 4) }
    }
}

/// Steps of a frame that aren't run again, by list (where it lies in memory) and step.
pub(crate) type Once = std::collections::HashSet<(usize, usize), std::hash::BuildHasherDefault<crate::quick::Quick>>;

/// What pictures between frames keep from one frame to the next.
#[derive(Default)]
pub(crate) struct Histories {
    /// By the image's number and the picture's (`MOST`: the game's own, put aside): the copy, and the frame it was left by.
    copies: HashMap<(u32, usize), (Image, u64)>,
    rows: Rows,
    aside: Rows,
    changes: Changes,
    piece: gnm::arena::Piece,
    /// The step of the last frame's records: with the game's clock standing still the same are drawn again, and nothing goes on.
    step: u32,
}

/// Images that carry something over from frame to frame: read before they are drawn to, and drawn to later.
fn carried(lists: &[Made]) -> Vec<&'static Held> {
    let mut seen: HashMap<usize, (bool, bool, &'static Held), std::hash::BuildHasherDefault<crate::quick::Quick>> = HashMap::default();
    let mut order = Vec::new();
    // (`read`: this is a look at it.)
    let mut touch = |h: &'static Held, read: bool| {
        let e = seen.entry(h as *const Held as usize).or_insert_with(|| {
            order.push(h);
            (read, false, h)
        });
        e.1 |= !read;
    };
    for m in lists {
        let (mut last, mut stand) = ([NONE; 3], NONE);
        for op in &m.ops {
            let (sets, targets) = match *op {
                Op::Draw { made } if made != NONE => {
                    let d = &m.draws[made as usize];
                    ([d.vertex, d.pixel, NONE], d.stand)
                }
                Op::Run { made } if made != NONE => ([NONE, NONE, m.runs[made as usize].set], NONE),
                _ => continue,
            };
            for (i, s) in sets.into_iter().enumerate() {
                if s != NONE && std::mem::replace(&mut last[i], s) != s {
                    let s = &m.sets[s as usize];
                    let l = &m.images[s.images.0 as usize..s.images.1 as usize];
                    l.iter().filter(|i| !i.writes).for_each(|i| touch(i.held, true));
                    l.iter().filter(|i| i.writes).for_each(|i| touch(i.held, false));
                }
            }
            if targets != NONE && std::mem::replace(&mut stand, targets) != targets {
                let s = &m.stands[targets as usize];
                s.colors.iter().flatten().for_each(|t| touch(t.held, false));
                if let Some(t) = s.depth {
                    touch(t.held, !(s.raster.depth_write || s.clears.0.is_some()));
                }
            }
        }
    }
    order.into_iter().filter(|h| seen.get(&(*h as *const Held as usize)).is_some_and(|x| x.0 && x.1)).collect()
}

fn whole(i: &Image) -> Region {
    Region { size: [i.desc.width, i.desc.height, 1], layers: i.desc.layers, ..Default::default() }
}

impl Card {
    /// The runs of a frame that work in place on something nothing else of the frame fills anew.
    pub(crate) fn once(&self, lists: &[Made]) -> Once {
        let mut once = Once::default();
        // (Descriptions of all there is, which some programs are given, say nothing of what they touch.)
        const WHOLE: u64 = 64 << 20;
        let mut written: Vec<(u64, u64)> = Vec::new();
        let (tell, mut told) = (self.trail.load(std::sync::atomic::Ordering::Relaxed), Vec::new());
        let meets = |a: (u64, u64), b: (u64, u64)| a.0 < b.1 && b.0 < a.1;
        for m in lists {
            for (i, op) in m.ops.iter().enumerate() {
                let Op::Run { made } = *op else { continue };
                if made == NONE {
                    continue;
                }
                let s = &m.sets[m.runs[made as usize].set as usize];
                let l = || m.buffers[s.buffers.0 as usize..s.buffers.1 as usize].iter().filter(|b| b.to - b.from < WHOLE);
                let in_place = l().filter(|w| w.writes).any(|w| l().any(|r| !r.writes && meets((r.from, r.to), (w.from, w.to))) && !written.iter().any(|x| meets(*x, (w.from, w.to))));
                if in_place {
                    if tell {
                        told.push(format!("{} on {}", s.program.map_or("?", |p| p.name.as_str()), l().filter(|b| b.writes).map(|b| format!("{:#x}+{:#x}", b.from, b.to - b.from)).collect::<Vec<_>>().join(" ")));
                    }
                    // (What it leaves there isn't new for the next one that works on the same bytes in place: that is kept back too.)
                    once.insert((m as *const Made as usize, i));
                } else {
                    written.extend(l().filter(|w| w.writes).map(|w| (w.from, w.to)));
                }
            }
        }
        if tell {
            gpu::say(0, &format!("left out of the pictures between: {}", if told.is_empty() { "nothing".into() } else { told.join("; ") }));
        }
        once
    }

    /// The memory beside these records, and the number of the step that writes them (a new one each time the game turns to them: it writes to
    /// several in turn).
    pub(crate) fn beside(&'static self, records: u64, stride: u32, count: u32) -> Option<(u64, u32)> {
        let mut b = self.beside.lock();
        let b = &mut *b;
        let i = match b.l.iter().position(|x| (x.records, x.stride) == (records, stride) && x.count >= count) {
            Some(i) => i,
            None => {
                let ways = self.g.buffer(count as u64 * 16).map_err(|e| gpu::say(2, &format!("memory beside records: {e}"))).ok()?;
                b.l.push(Beside { records, stride, count, ways, step: 0 });
                b.l.len() - 1
            }
        };
        if b.last != records || b.l[i].step == 0 {
            b.steps += 1;
            (b.last, b.l[i].step) = (records, b.steps);
        }
        Some((b.l[i].ways.address, b.l[i].step))
    }
    /// The records a frame's draws read that have something beside them.
    fn ways(&self, lists: &[Made]) -> Option<Ways> {
        let b = self.beside.lock();
        let of = |u: &crate::list::BufferUse| b.l.iter().find(|x| x.records == u.from && x.stride == u.stride as u32);
        let x = lists.iter().flat_map(|m| &m.buffers).filter(|u| !u.writes).find_map(of)?;
        Some(Ways { records: x.records, ways: x.ways.address, count: x.count, stride: x.stride, step: x.step })
    }
    /// All of them go on a part `by` of their ways.
    fn go_on(&self, c: &mut gpu::Commands, w: &Ways, by: f32, most: f32) {
        c.compute(&self.own.ways, &[w.records as u32, (w.records >> 32) as u32, w.ways as u32, (w.ways >> 32) as u32, w.count, w.stride, w.step, by.to_bits(), most.to_bits()], w.count.div_ceil(64), 1, 1);
    }

    /// A frame is handed to the card, then the pictures between it and the next.
    pub(crate) fn play_with_pictures(&'static self, mut j: Job, mut kept: Kept, times: Option<(u32, u32)>, found: Option<Found>) {
        let g = self.g;
        let frame = j.frame.take().unwrap_or_default();
        self.count(&kept.counts);
        if !self.wait_for_apart(j.apart_before) {
            return;
        }
        // The recordings of the frame (place 0) or of a picture after it, in their order; the step of the port's own is made anew for each
        // (`instead`).
        let (cut, whens) = (kept.cut, kept.parts.iter().map(|p| p.1).collect::<Vec<_>>());
        let line = |place: usize, of: &mut dyn FnMut(usize) -> Option<Submission>| -> Vec<Submission> {
            let mut l = Vec::new();
            for (i, when) in whens.iter().enumerate() {
                if cut == Some(i) {
                    l.extend(found.as_ref().and_then(|f| self.instead_of(f, place, &frame).map_err(|e| gpu::say(2, &e)).ok()));
                }
                if place == 0 || *when == When::Always {
                    l.extend(of(i));
                }
            }
            l
        };
        let parts = if kept.again {
            line(0, &mut |i| kept.parts[i].0.again())
        } else {
            let mut all: Vec<Option<Submission>> = kept.parts.drain(..).map(|p| Some(p.0)).collect();
            line(0, &mut |i| all[i].take())
        };
        let mut commands: Vec<Submission> = std::iter::once(kept.head).chain(parts).chain([kept.tail]).collect();
        if !self.send_due() {
            commands.push(Submission::missing(g));
        }
        let owed = crate::play::owed(&commands, gpu::broken(&commands));
        let submitted = sys::time::ticks();
        let main = match g.submit_on(Lane::Main, commands, &[], None, j.apart_before) {
            Ok(n) => n,
            Err(e) => return gpu::say(2, &e),
        };
        self.main_sent.lock().push_back((j.id, main));
        self.main_sent_now.notify_all();
        self.show(&frame, None);
        let mut follow = self.follow.lock();
        let mut histories = self.histories.lock();
        let h = &mut *histories;
        h.rows.clear();
        h.aside.clear();
        let t = std::time::Instant::now();
        let n = if kept.again { follow.as_mut().map_or(0, |f| f.frame(self, &j.lists, &frame, &mut h.rows, &mut h.aside)).min(MOST) } else { 0 };
        let mut carried = if n > 0 { carried(&j.lists) } else { Vec::new() };
        if n > 0 {
            carried.extend(found.as_ref().and_then(|f| f.glow));
        }
        let records = if n > 0 && ROWS_CHECKED.load(std::sync::atomic::Ordering::Relaxed) { Some((self.records_of(&j.lists), self.copies_of(&j.lists))) } else { None };
        let mut meant: std::collections::HashSet<u64> = std::collections::HashSet::new();
        if let Some(r) = &records {
            meant.extend(h.rows.places.iter().chain(&h.aside.places).map(|p| p[0] as u64 | (p[1] as u64) << 32));
            self.check_rows(r, &h.rows, "all pictures", frame.number);
            self.check_rows(r, &h.aside, "what is put aside", frame.number);
        }
        let rows = if n > 0 { self.brought_rows(&mut h.piece, &h.rows) } else { None };
        let aside = if n > 0 { self.brought_rows(&mut h.piece, &h.aside) } else { None };
        // (What went a step since the last frame goes on; how far it is on its way now.)
        let ways = self.ways(&j.lists).filter(|w| std::mem::replace(&mut h.step, w.step) != w.step && n > 0);
        let (mut gone, mut most) = (0.0, 0.0);
        let mut watched = vec![Watched { submission: main, times, job: j.id, handed: j.handed, marks: Vec::new(), frame: None, between: false, pictures: std::mem::take(&mut kept.pictures), trail: Vec::new(), asked: Vec::new(), steps: None, parts: Vec::new(), number: frame.number, after_apart: 0, submitted }];
        for i in 0..n {
            let Some(f) = follow.as_mut() else { break };
            h.changes.rows.clear();
            h.changes.matrices.clear();
            (h.changes.on, h.changes.most) = (0.0, 0.0);
            // (Its own histories, where the frame before left some; else it goes on from the frame's.)
            let own = carried.iter().all(|x| h.copies.get(&(x.number, i)).is_some_and(|y| y.1 + 1 == frame.number));
            if !f.change(self, i, own, &mut h.changes) {
                break;
            }
            if let Some(r) = &records {
                self.check_rows(r, &h.changes.rows, "one picture", frame.number);
                meant.extend(h.changes.rows.places.iter().map(|p| p[0] as u64 | (p[1] as u64) << 32));
            }
            let late = self.late.load(std::sync::atomic::Ordering::Relaxed);
            if late > 0 {
                std::thread::sleep(std::time::Duration::from_millis(late as u64));
            }
            let times = g.query(Query::Time).zip(g.query(Query::Time));
            let parts = line(i + 1, &mut |i| kept.parts[i].0.again());
            let on = ways.as_ref().map(|w| (*w, h.changes.on - gone, h.changes.most));
            let r = self.picture(h, &carried, parts, &kept.asked, frame.number, i, times, &f.wanted(i, &frame), f.goes_on(i), own, (rows, aside.filter(|_| i == 0)), on);
            match r {
                Ok((submission, pictures)) => {
                    (gone, most) = (h.changes.on, h.changes.most);
                    self.show(&frame, Some((i as u32 + 1, f.moment(i))));
                    watched.push(Watched { submission, times, job: j.id, handed: j.handed, marks: Vec::new(), frame: None, between: true, pictures, trail: Vec::new(), asked: Vec::new(), steps: None, parts: Vec::new(), number: frame.number, after_apart: 0, submitted: sys::time::ticks() });
                }
                Err(e) => {
                    gpu::say(2, &format!("a picture between frames: {e}"));
                    break;
                }
            }
        }
        if n > 0 {
            self.counts.lock().following += t.elapsed().as_micros() as u64;
        }
        if watched.len() > 1 {
            // (The game's own histories back, for its next frame; and what went on stands again where the frame has it.)
            if let Err(e) = self.bring(h, &carried, MOST, frame.number, false, ways.filter(|_| gone != 0.0).map(|w| (w, -gone, most))) {
                gpu::say(2, &e);
            }
        }
        // (The frame is done for the game once the last of these is: its marks, the questions its recordings asked.)
        let last = watched.last_mut().unwrap();
        kept.marks.extend(owed);
        (last.marks, last.asked, last.frame) = (std::mem::take(&mut kept.marks), std::mem::take(&mut kept.asked), Some(frame.number));
        let after = watched.last().map_or(0, |w| w.submission);
        self.watched.lock().extend(watched);
        self.watch.notify_one();
        if ROWS_CHECKED.load(std::sync::atomic::Ordering::Relaxed) {
            self.check_records(&j.lists, &meant, after, frame.number);
        }
        self.work.next();
        g.collect();
        self.give_back(j.lists.into_iter());
    }

    /// Copies of the histories: out of picture `i`'s (into them: `put`), in a submission of its own; and what is drawn from records so much
    /// further on its way (`on`).
    fn bring(&'static self, h: &mut Histories, carried: &[&'static Held], i: usize, frame: u64, put: bool, on: Option<(Ways, f32, f32)>) -> Result<(), String> {
        let mut c = self.g.commands()?;
        self.histories_copied(&mut c, h, carried, i, frame, put)?;
        if let Some((w, by, most)) = &on {
            self.go_on(&mut c, w, *by, *most);
            c.buffers(Access::Compute, Access::All);
            c.barriers();
        }
        self.g.submit(vec![c.finish()], &[], None).map(drop)
    }
    /// The same within a recording: `put`: the images as they are go into picture `i`'s copies; else those come back.
    fn histories_copied(&'static self, c: &mut gpu::Commands, h: &mut Histories, carried: &[&'static Held], i: usize, frame: u64, put: bool) -> Result<(), String> {
        c.buffers(Access::All, Access::All);
        // (Of images that are gone, since the pictures got another size.)
        if put && h.copies.len() > 64 {
            h.copies.retain(|_, y| y.1 + 600 > frame);
        }
        for x in carried {
            if put && h.copies.get(&(x.number, i)).is_none_or(|y| y.0.desc != x.image.desc) {
                let new = self.g.image(&x.image.desc)?;
                // (Into the layout it is kept in, whichever that is: the copy takes it from there and back, `Commands::image`.)
                c.image(&new, Access::Nothing, Access::All);
                h.copies.insert((x.number, i), (new, frame));
            }
        }
        c.barriers();
        for x in carried {
            if let Some((y, at)) = h.copies.get_mut(&(x.number, i)) {
                let r = whole(x.image);
                if put {
                    c.copy_image(x.image, &r, y, &r);
                    *at = frame;
                } else {
                    c.copy_image(y, &r, x.image, &r);
                }
            }
        }
        c.buffers(Access::All, Access::All);
        c.barriers();
        Ok(())
    }

    /// Where the records of a frame's draws stand on the card, in order.
    fn records_of(&self, lists: &[Made]) -> Vec<(u64, u64)> {
        let mut l: Vec<(u64, u64)> = lists.iter().flat_map(Made::all).flat_map(|m| &m.records).filter_map(|r| self.address(r.to).map(|a| (a, a + r.used as u64))).collect();
        l.sort_unstable();
        l
    }
    /// For development: whether the records of a frame's draws are still what they were made as once the card has done the last picture of it, but for the rows that were meant to change there (`meant`:
    /// where they went, on the card). Whoever else wrote there would have led a program astray.
    fn check_records(&self, lists: &[Made], meant: &std::collections::HashSet<u64>, after: u64, frame: u64) {
        use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
        static TOLD: AtomicU32 = AtomicU32::new(0);
        static LOOKED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
        if after == 0 || !self.g.wait(after) {
            return;
        }
        let mut bytes = 0u64;
        for r in lists.iter().flat_map(Made::all).flat_map(|m| &m.records) {
            let Some(card) = self.address(r.to) else { continue };
            bytes += r.used as u64;
            // SAFETY: the frame's records, which nobody takes away before this frame counts as done.
            let now = unsafe { std::slice::from_raw_parts(r.to as *const u8, r.used) };
            if now == &r.bytes[..r.used] {
                continue;
            }
            for (i, (a, b)) in r.bytes[..r.used].chunks_exact(16).zip(now.chunks_exact(16)).enumerate() {
                let at = card + 16 * i as u64;
                // (Which of an image's looks is read is put in as the commands are made: small numbers for small numbers.)
                let number = |b: &[u8], k: usize| u32::from_le_bytes(b[4 * k..4 * k + 4].try_into().unwrap());
                let looks = (0..4).all(|k| number(a, k) == number(b, k) || number(a, k) < 1 << 20 && number(b, k) < 1 << 20);
                if a != b && !looks && !(0..4).any(|k| meant.contains(&(at + 4 * k)) || meant.contains(&(at.wrapping_sub(16) + 4 * k))) && TOLD.fetch_add(1, Relaxed) < 60 {
                    let w = |b: &[u8]| -> Vec<String> { b.chunks_exact(4).map(|w| format!("{:08x}", u32::from_le_bytes(w.try_into().unwrap()))).collect() };
                    gpu::say(2, &format!("frame {frame}'s records: at {at:#x} (byte {} of a stretch of {} at {card:#x}, {:#x} here) stood {} and stands {}", 16 * i, r.used, r.to, w(a).join(" "), w(b).join(" ")));
                }
            }
        }
        let n = LOOKED[0].fetch_add(1, Relaxed) + 1;
        let all = LOOKED[1].fetch_add(bytes, Relaxed) + bytes;
        if n.is_multiple_of(500) {
            gpu::say(0, &format!("records of {n} frames looked at, {} MB, {} places written over", all >> 20, TOLD.load(Relaxed)));
        }
    }
    /// For development: whether rows that change for a picture go where a draw's record stands, or where the card has nothing (`IFL_ROWS=check`). A record with numbers of a picture's in it leads a program
    /// to an address that isn't one, and the card is lost.
    /// Where what went along with a frame's draws stands on the card, in order.
    fn copies_of(&self, lists: &[Made]) -> Vec<(u64, u64)> {
        let mut l: Vec<(u64, u64)> = lists.iter().flat_map(Made::all).flat_map(|m| &m.carried).filter_map(|c| self.address(c.1).map(|a| (a, a + c.2 as u64))).collect();
        l.sort_unstable();
        l
    }
    fn check_rows(&self, (records, copies): &(Vec<(u64, u64)>, Vec<(u64, u64)>), rows: &Rows, what: &str, frame: u64) {
        static TOLD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        static LOOKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let all: Vec<(u64, u64)> = {
            let mut l: Vec<(u64, u64)> = self.space.all().into_iter().map(|p| (p.buffer.address, p.buffer.address + p.buffer.size)).collect();
            l.sort_unstable();
            l
        };
        let within = |l: &[(u64, u64)], a: u64, b: u64| l.partition_point(|x| x.0 <= a).checked_sub(1).is_some_and(|i| b <= l[i].1);
        let meets = |l: &[(u64, u64)], a: u64, b: u64| {
            let i = l.partition_point(|x| x.1 <= a);
            l.get(i).filter(|x| x.0 < b).copied()
        };
        for (i, p) in rows.places.iter().enumerate() {
            let (to, n) = (p[0] as u64 | (p[1] as u64) << 32, (p[3] & 127) as u64);
            let there = p[3] & 0x80 != 0;
            let end = to + n * if p[3] & 0x100 != 0 && !there { 12 } else { 16 };
            let own = &self.records.buffer;
            let wrong = match meets(records, to, end).filter(|_| !rows.in_records.contains(&to)) {
                Some(r) => Some(format!("in a record's stretch {:#x} to {:#x}", r.0, r.1)),
                // (The frame's records hold nothing else that changes for a picture but what went along.)
                None if (own.address..own.address + own.size).contains(&to) && !rows.in_records.contains(&to) && !within(copies, to, end) => {
                    let before = copies.partition_point(|x| x.0 <= to).checked_sub(1).map(|i| copies[i]).unwrap_or_default();
                    Some(format!("beyond what went along: the copy before it stands at {:#x} to {:#x}", before.0, before.1))
                }
                None if !within(&all, to, end) => Some("where the card has nothing".into()),
                None => None,
            };
            if let Some(w) = wrong
                && TOLD.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 40
            {
                gpu::say(2, &format!("rows for {what} after frame {frame}: place {i} of {}, {to:#x} to {end:#x} (how {:#x}, its first row {:x?}) lies {w}", rows.places.len(), p[3], rows.rows.get(p[2] as usize).map(|r| r.map(f32::to_bits))));
            }
        }
        let n = LOOKED.fetch_add(rows.places.len() as u64, std::sync::atomic::Ordering::Relaxed);
        if (n >> 20) != (n + rows.places.len() as u64) >> 20 {
            gpu::say(0, &format!("rows looked at so far: {}, {} of them wrong", n + rows.places.len() as u64, TOLD.load(std::sync::atomic::Ordering::Relaxed)));
        }
    }
    /// Bytes for the card's programs: where the card finds them.
    fn brought(&'static self, piece: &mut gnm::arena::Piece, bytes: &[u8]) -> Option<u64> {
        let to = crate::RECORDS.take(piece, bytes.len().max(16), 16);
        // SAFETY: new memory of the frame's records, as large.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len()) };
        self.is_due(to as usize, to as usize + bytes.len());
        self.address(to as usize)
    }
    fn brought_rows(&'static self, piece: &mut gnm::arena::Piece, r: &Rows) -> Option<Gathered> {
        if r.is_empty() {
            return None;
        }
        Some(Gathered { places: self.brought(piece, r.places.as_flattened().as_bytes())?, rows: self.brought(piece, r.rows.as_flattened().as_bytes())?, count: r.places.len() as u32 })
    }
    /// Where the card finds what lies at an address of the game's memory or the frame's records.
    #[inline]
    pub fn address(&self, at: usize) -> Option<u64> {
        self.space.find(at, &self.work).map(|p| p.card(at))
    }
    /// Shares numbered pieces of work among the threads that make big frames, the caller's own included; back when all are done.
    pub fn together(&self, pieces: usize, f: &(dyn Fn(usize) + Sync)) {
        self.crew.run(pieces, f)
    }

    /// One picture between: the frame's recordings again with what changed. `rows`: what was gathered for all of them; `aside`: what is put aside first.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn picture(&'static self, h: &mut Histories, carried: &[&'static Held], parts: Vec<Submission>, asked: &[u32], frame: u64, i: usize, times: Option<(u32, u32)>, wanted: &[Wanted], goes_on: bool, own: bool, (rows, aside): (Option<Gathered>, Option<Gathered>), on: Option<(Ways, f32, f32)>) -> Result<(u64, Vec<(Picture, PathBuf, f32, u32)>), String> {
        let g = self.g;
        let mut c = g.commands()?;
        c.buffers(Access::All, Access::All);
        c.barriers();
        if let Some((a, _)) = times {
            c.note_time(a);
        }
        if i == 0 {
            self.histories_copied(&mut c, h, carried, MOST, frame, true)?;
        }
        if goes_on {
        } else if own {
            self.histories_copied(&mut c, h, carried, i, frame, false)?;
        } else if i > 0 {
            self.histories_copied(&mut c, h, carried, MOST, frame, false)?;
        }
        let its = self.brought_rows(&mut h.piece, &h.changes.rows);
        let matrices = self.brought(&mut h.piece, h.changes.matrices.as_flattened().as_flattened().as_bytes()).ok_or("the card can't reach the new constants")?;
        let bring = |c: &mut gpu::Commands, r: &Gathered| {
            c.compute(&self.own.rows, &[r.places as u32, (r.places >> 32) as u32, r.rows as u32, (r.rows >> 32) as u32, matrices as u32, (matrices >> 32) as u32, r.count], r.count.div_ceil(64), 1, 1);
        };
        if let Some(r) = &aside {
            bring(&mut c, r);
            c.buffers(Access::All, Access::All);
            c.barriers();
        }
        [&rows, &its].into_iter().flatten().for_each(|r| bring(&mut c, r));
        if let Some((w, by, most)) = on.as_ref().filter(|x| x.1 != 0.0) {
            self.go_on(&mut c, w, *by, *most);
        }
        for q in asked {
            c.ask_again(Query::Samples, *q);
        }
        c.buffers(Access::All, Access::All);
        c.barriers();
        let mut e = g.commands()?;
        e.buffers(Access::All, Access::All);
        e.barriers();
        let mut pictures = Vec::new();
        for (at, layer, file, bright, shrink) in wanted {
            match self.images.at(*at) {
                Some(x) => pictures.extend(Picture::ask(g, &mut e, x, *layer).map(|x| (x, file.clone(), *bright, *shrink))),
                None => gpu::say(1, &format!("no picture of {at:#x}: nothing was drawn there")),
            }
        }
        self.histories_copied(&mut e, h, carried, i, frame, true)?;
        if let Some((_, b)) = times {
            e.note_time(b);
        }
        let mut l: Vec<Submission> = std::iter::once(c.finish()).chain(parts).chain([e.finish()]).collect();
        if !self.send_due() {
            l.push(Submission::missing(g));
        }
        Ok((g.submit(l, &[], None)?, pictures))
    }
}
