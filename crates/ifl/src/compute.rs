//! The engine's queue for compute work (its particles): a class of its own, taken over whole. Programs, slots and runs go into a list
//! like those of the drawing contexts; handed over, it is done apart from the frame.

use crate::say;
use crate::display;
use crate::graphics::of;
use crate::runs::{self, Told};
use gnm::Stage;
use gnm::record::{Lot, Place, Slots};
use host::{for_game, ours, theirs};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::Instant;

/// Where the class keeps what others of the engine look at.
mod at {
    /// The library's command buffer: ours hangs on it, frame memory is asked of it.
    pub const COMMANDS: usize = 0x10;
    /// How many lists were handed over, and the mark that says how many are done.
    pub const COUNT: usize = 0x1b88;
    pub const MARK: usize = 0x1b8c;
    pub const PROGRAM: usize = 0x1b90;
}
// (`lamps_keep`: so many places in both lists of lamps, from where on, how many there were.
// The engine's jobs: memory until the frame's end, a list of them, on they go, until a list is done.)
theirs! {
    mark_take: 0x18d220, fn(usize, u64) -> u32;
    mark_give: 0x18d240, fn(usize, i32);
    lamps_keep: 0x1925e0, fn(usize, i32, *mut usize, *mut usize) -> i32;
    job_memory: 0x29f790, fn(usize, u32, u32) -> usize;
    jobs_add: 0x29f8a0, fn(usize, usize);
    jobs_go: 0x29f6e0, fn(usize);
    jobs_wait: 0x29f9f0, fn(usize, usize);
    by_chance: 0x6f3e20, fn(usize) -> u32;
    follow: 0x480c40, fn(usize);
}
const FOLLOWS: u32 = 0x480c40;
const MARKS: u32 = 0xf2e0b0;
/// The engine's jobs.
const JOBS: u32 = 0x1f40f00;

/// Where one of the engine's marks lies: numbers of 64 bits the card writes and the processor waits for.
pub fn mark(n: u32) -> usize {
    // SAFETY: the list the engine made at its start.
    unsafe { *(host::at(MARKS) as *const usize) + n as usize * 8 }
}
pub fn new_mark() -> u32 {
    theirs::mark_take()(host::at(MARKS), 0)
}
fn slots(q: usize) -> &'static mut Slots {
    of(q + at::COMMANDS).stage(Stage::Compute)
}
/// The engine's one queue; where our list hangs on it.
pub fn queue() -> usize {
    host::at(QUEUE)
}
pub const COMMANDS: usize = at::COMMANDS;
/// Hands it over (`runs`).
pub fn hands_over(q: usize) {
    hand_over(q);
}
fn word(q: usize, at: usize) -> *mut u32 {
    (q + at) as *mut u32
}
/// The library's record of one of the engine's programs.
fn program_of(program: usize) -> *const u32 {
    // SAFETY: the engine's object for a program.
    unsafe { *((*((program + 8) as *const usize) + 0x30) as *const *const u32) }
}
fn put<const N: usize>(q: usize, what: Told, slot: u32, into: Option<&mut [u32; N]>, from: *const [u32; N]) {
    match into {
        Some(s) => {
            // SAFETY: the game's description.
            *s = unsafe { from.read_unaligned() };
            runs::tell(q, what, slot, s);
        }
        None => crate::say!("a slot of the compute queue that isn't there"),
    }
}

// What the card found out about the particles, taken in without waiting for it.
//
// The game's main thread waited for this work twice a frame (0x18de50, until every list handed over so far is done): before it takes in what the card counted
// (0x4809a0, for each system of particles 0x486ff0), and at the end of that (0x480f20), so that the frame's own lists, handed over right behind it, are drawn after
// it. The first wait was a fifth of the main thread's time in a busy city, and most of it beside other programs that draw. What it takes in there is three things:
// - how many particles of a system live: needed as the next frame's particles begin (0x481280);
// - what they hit: sounds and marks, made by jobs that 0x480f20 waits for; seen in the next frame at the earliest;
// - how many lights they give off (+0x28 of a system's results): places for those are kept in the frame's lists of lamps (0x1925e0), and the card copies them there,
//   system by system. These belong to this very frame.
// So the piece is done in two. Where it was, the systems with results are noted, and places are kept for the lights of all systems together, as many as there were in the frame before and some more, and
// one step on the card brings them there by its own counts and puts the engine's empty lamp into what is left (`gnm::record::Lot`). The rest is taken in once the frame
// is handed over, once the next one comes to its own lists (`begins.rs`, 0x4b31b0): these lists reach the card with the frame, so whoever waits for them right behind it waits for the
// card (until 2026-12-25 the main thread did, 12 % of its time in the city at night). By then the work is long done. What the next frame's own work sees of it, whether an effect still has
// particles, is a frame older than on the console, where the main thread waited in the middle of the frame. How many live and shine the card writes for each of them into memory the processor reads
// quickly (`Op::Collect`): the results themselves lie in the card's own, and each number read there took 0.7 microseconds, for some 500 systems. The second wait the card sees to itself: a frame's lists wait on it for the compute
// lists before them (`draw::Card`).

/// Off: all of it where the game has it, with both waits.
pub static LATER: AtomicBool = AtomicBool::new(true);
/// Off (`switch hits_brought off`): particles that may hit something are read where they lie.
pub static BRINGS: AtomicBool = AtomicBool::new(true);
/// Off (`switch hits_back off`, to compare): what hit something isn't sent back, as until 2027-01-02.
pub static BACK_AGAIN: AtomicBool = AtomicBool::new(true);
/// For development: every light the particles give off is looked up in the frame's lists.
pub static CHECKED: AtomicBool = AtomicBool::new(false);
/// Where the main thread is in it.
#[derive(Clone, Copy, PartialEq)]
#[repr(u8)]
enum At {
    /// Somewhere else.
    Elsewhere,
    /// Where the game takes it in: what there is, and the lights.
    Lights,
    /// At the end of the piece, there or once the frame is handed over.
    End,
}
struct Taking {
    at: At,
    /// Of this frame: the lots of lights, the engine's object for all particles, and which count of lists has to be reached before the rest.
    lots: Vec<Lot>,
    /// For the check: the same by the game's addresses.
    whence: Vec<[usize; 3]>,
    particles: usize,
    until: u32,
    /// The systems with results (0: one that is gone meanwhile, `system_gone`), where the card has them, and which part of `draw::Card::answers` their numbers go to.
    waits: Vec<usize>,
    results: Vec<u64>,
    turn: usize,
    /// Of those the ones the card brings over whole.
    brought: Vec<Brought>,
    /// Places kept for lights in this frame and where, how many there were; the most lately, which goes down slowly.
    places: u32,
    to: [usize; 2],
    lights: u32,
    lately: f32,
}
static TAKING: Mutex<Taking> = Mutex::new(Taking { at: At::Elsewhere, lots: Vec::new(), whence: Vec::new(), particles: 0, until: 0, waits: Vec::new(), results: Vec::new(), turn: 0, brought: Vec::new(), places: 0, to: [0; 2], lights: 0, lately: 0.0 });
fn go(at: At) {
    TAKING.lock().unwrap().at = at;
}
/// Microseconds the main thread waited: before taking it in and at the end of that (the game's way), and before the next frame. How many lights there were, how many
/// had no place. Since last asked.
static WAITED: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
pub fn waited() -> [u64; 5] {
    WAITED.each_ref().map(|w| w.swap(0, Relaxed))
}
/// The one queue there is; the frame's lamps.
const QUEUE: u32 = 0x7f9a3a0;
const LAMPS: u32 = 0xf2eaa0;
/// How many records the frame's particles have places for so far.
const RECORDS: u32 = 0x7f9c008;
/// Words of a lamp in the two lists.
const LAMP: [usize; 2] = [44, 20];
fn timed(which: usize, f: impl FnOnce()) {
    let t = Instant::now();
    f();
    WAITED[which].fetch_add(t.elapsed().as_micros() as u64, Relaxed);
}
fn get<T: Copy>(at: usize) -> T {
    // SAFETY: a field of an object of the engine's, on its main thread.
    unsafe { (at as *const T).read_unaligned() }
}
/// Systems whose numbers go through `Card::answers` in one frame, and how many frames' there is room for.
const ANSWERED: usize = 4096;
const TURNS: usize = draw::ANSWERS / (ANSWERED * 8);
fn answers(k: &draw::Card, turn: usize) -> usize {
    k.answers.from + turn % TURNS * ANSWERED * 8
}
/// Of a system of particles: what it is made after, how many it has, what the card found out, the particles themselves, its lights' two arrays.
mod system {
    pub const KIND: usize = 0x28;
    pub const COUNTS: usize = 0xe8;
    pub const RESULTS: usize = 0xf0;
    pub const PARTICLES: usize = 0xf8;
    pub const LIGHTS: [usize; 2] = [0x110, 0x118];
}
/// A system whose particles may hit something, as the card brings it to where the processor reads quickly: its results, behind them so many of its particles.
///
/// The engine's job for it (0x480c40, 0x492cb0) copies every living particle of the system and follows each one's way through the world. The console's processor and card share one memory; here they lie in the
/// card's own, which the processor reads at some 90 MB a second: a few thousand sparks or shards took 20 ms, a dozen times a second for as long as they lay about (in arenas, behind a lost fight; found
/// 2026-12-29 by `tools/stall.py` in the run `x2a`, and on the longest frames of older runs too). So the card copies them, and the job is given a system that names the copies.
///
/// At its end the job puts all of them back, those that hit something where they bounce to, and then goes through the system's squares of this frame (its part of the list of records, 0x60 bytes each) and moves each to
/// where its particle is now. So what it has done to the copies goes back to the particles (`followed`): until 2027-01-02 it didn't, and sparks and shards fell through the ground. The squares are left alone: the frame they
/// belong to is with the card long since, and the number in each that says whose it is would be read across the bus one by one.
struct Brought {
    system: usize,
    particles: usize,
    to: usize,
    n: u32,
}
/// Of a kind of system: which things its particles hit (-1: none), and how many bytes one of them has.
const HIT_BY: usize = 0x12c;
const BYTES: usize = 0x88;
/// Of a system's results the part the job reads.
const TOLD_OF: usize = 0x30;
/// Where the particles lie behind the results.
const BEHIND: usize = 0x40;
/// Since last asked: systems whose particles were looked through, those of them read where they lie, bytes brought, the most of a frame.
static HITS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
pub fn hits() -> [u64; 4] {
    HITS.each_ref().map(|w| w.swap(0, Relaxed))
}
/// The steps that bring them, into this frame's half of the memory for it. (As many as lived a frame ago and a quarter more: with more than that the job reads them where they lie.)
fn bring(k: &draw::Card, c: &mut gnm::record::Context, t: &mut Taking) {
    let half = draw::HITS / 2;
    let (from, mut at) = (k.hits.from + t.turn % 2 * half, 0);
    t.brought.clear();
    for &s in t.waits.iter().filter(|s| **s != 0) {
        let [kind, counts, results, particles]: [usize; 4] = [system::KIND, system::COUNTS, system::RESULTS, system::PARTICLES].map(|o| get(s + o));
        if results == 0 || particles == 0 || get::<i32>(kind + HIT_BY) == -1 {
            continue;
        }
        let (bytes, [most, lately]): (u32, [u32; 2]) = (get(kind + BYTES), get(counts + 4));
        let n = most.min(lately.saturating_add(lately / 4 + 256));
        let size = n as usize * bytes as usize;
        if size == 0 || bytes % 4 != 0 || at + BEHIND + size > half {
            continue;
        }
        let to = from + at;
        c.copy(Place::Memory(to), Place::Memory(results), TOLD_OF as u32);
        c.copy(Place::Memory(to + BEHIND), Place::Memory(particles), size as u32);
        t.brought.push(Brought { system: s, particles, to, n });
        at += (BEHIND + size + 63) & !63;
    }
    HITS[2].fetch_add(at as u64, Relaxed);
    HITS[3].fetch_max(at as u64, Relaxed);
}
/// The class of all systems (its table of functions), for the check; since the start, how many went between a frame and the taking in of its numbers, and how many places
/// were taken for one that weren't.
const SYSTEM: u32 = 0xe5d720;
static GONE: AtomicU64 = AtomicU64::new(0);
static NOT_THERE: AtomicU64 = AtomicU64::new(0);
/// The lights of one system, if it may have any.
fn lights_of(s: usize) -> Option<(usize, u32)> {
    let results: usize = get(s + system::RESULTS);
    let most: i32 = get(get::<usize>(s + system::COUNTS) + 4);
    let has = results != 0 && most > 0 && get::<i32>(get::<usize>(s + system::KIND) + 0x8c) == 0 && system::LIGHTS.iter().all(|l| get::<usize>(s + l) != 0);
    has.then_some((results + 0x28, most as u32))
}
/// Places for the lights of all systems with the step that brings them there, and the step that brings all systems' numbers to where the processor reads them.
fn hand_on(k: &draw::Card, q: usize) {
    let mut t = TAKING.lock().unwrap();
    (t.places, t.lights) = (0, 0);
    if t.waits.is_empty() {
        // SAFETY: the queue's own count.
        t.until = unsafe { *word(q, at::COUNT) };
        return;
    }
    let c = of(q + at::COMMANDS);
    if !t.lots.is_empty() {
        let want = (t.lately * 1.5) as i32 + 32;
        let (lamps, mut to) = (host::at(LAMPS), [0usize; 2]);
        let [first, second] = &mut to;
        let places = theirs::lamps_keep()(lamps, want, first, second).max(0) as u32;
        (t.places, t.to) = (places, to);
        if places > 0 {
            // (As 0x1927c0 has it: one that shines nowhere, all round, very far off.)
            let (mut how, mut whence) = ([0u32; LAMP[0]], [0u32; LAMP[1]]);
            how[11] = 1;
            whence[..3].copy_from_slice(&get::<[u32; 3]>(lamps + 0x1c0));
            c.gather(&t.lots, [&how, &whence], to, places);
            if CHECKED.load(Relaxed) {
                copied(c, &mut t);
            }
        }
    }
    t.turn += 1;
    // (Words 1 and 10 of a system's results: how many live, how many lights there are.)
    c.collect(&t.results[..t.results.len().min(ANSWERED)], [1, 10], answers(k, t.turn));
    if BRINGS.load(Relaxed) {
        bring(k, c, &mut t);
    }
    drop(t);
    let n = hand_over(q);
    TAKING.lock().unwrap().until = n;
}
/// For development: the card copies what the step for the lights read and wrote to where the processor sees it, right behind that step.
fn copied(c: &mut gnm::record::Context, t: &mut Taking) {
    let mut kept = |from: usize, words: usize| {
        let to = c.memory(words * 4, 16) as usize;
        c.copy(Place::Memory(to), Place::Memory(from), words as u32 * 4);
        to
    };
    for (l, w) in t.lots.iter_mut().zip(&mut t.whence) {
        l.most = l.most.min(256);
        *w = [kept(w[0], l.most as usize * LAMP[0]), kept(w[1], l.most as usize * LAMP[1]), kept(w[2], 1)];
    }
    t.to = [kept(t.to[0], t.places as usize * LAMP[0]), kept(t.to[1], t.places as usize * LAMP[1])];
}
/// Each light of each system against what stands in the frame's lists, by the processor. `counts`: how many systems' numbers came otherwise than they stand in the
/// results, of how many.
fn check(t: &Taking, counts: usize, systems: usize) {
    static TOLD: Mutex<[u64; 5]> = Mutex::new([0; 5]);
    // SAFETY, for all of these: the frame's own memory, of that many words, which the card has filled.
    let of = |at: usize, first: usize, n: usize, words: usize| unsafe { std::slice::from_raw_parts((at as *const u32).add(first * words), n * words) };
    let (mut at, mut wrong) = (0usize, 0);
    for (l, w) in t.lots.iter().zip(&t.whence) {
        let n = (of(w[2], 0, 1, 1)[0].min(l.most) as usize).min(t.places as usize - at);
        for (k, words) in LAMP.into_iter().enumerate() {
            wrong += of(t.to[k], at, n, words).chunks_exact(words).zip(of(w[k], 0, n, words).chunks_exact(words)).filter(|(a, b)| a != b).count();
        }
        at += n;
    }
    // (And the places left: they shine nowhere.)
    wrong += of(t.to[0], at, t.places as usize - at, LAMP[0]).chunks_exact(LAMP[0]).filter(|e| !e.iter().enumerate().all(|(i, w)| *w == (i == 11) as u32)).count();
    let mut told = TOLD.lock().unwrap();
    told[0] += 1;
    told[1] += at as u64;
    told[2] += wrong as u64;
    told[3] += systems as u64;
    told[4] += counts as u64;
    let [gone, not] = [&GONE, &NOT_THERE].map(|n| n.load(Relaxed));
    if told[0] == 240 {
        say!("systems that went before their numbers were taken in: {gone}; places in memory taken for one that is none: {not}");
    }
    if wrong > 0 && told[2] == wrong as u64 || told[0] == 240 {
        say!("the particles' lights: {} in {} frames, {} of them (or of the empty places) not as they should be; numbers of {} systems, {} of them wrong", told[1], told[0], told[2], told[3], told[4]);
        if told[0] == 240 {
            *told = [0; 5];
        }
    }
}
/// What the last frame's particles hit is looked through by the engine's jobs by then (`late`): that they are done, and their list gone.
fn looked_through(particles: usize) {
    let list: usize = get(particles + 0x2f8);
    if list != 0 {
        theirs::jobs_wait()(host::at(JOBS), list);
        // SAFETY: the engine's own fields, as 0x480f20 leaves them.
        unsafe {
            *(list as *mut u64) = 0;
            *((particles + 0x2f8) as *mut usize) = 0;
        }
    }
}
/// What the card found out about the last frame's particles is taken in: once the next comes to its lists (`late`; its own work for the particles has begun by then, 0x47ce70, so only what
/// belongs to the frame before is ended), or, where the game's frames don't come by there, right behind the hand-over.
pub fn settle(late: bool) {
    let (particles, until) = {
        let mut t = TAKING.lock().unwrap();
        (std::mem::take(&mut t.particles), t.until)
    };
    if particles == 0 {
        return;
    }
    let _s = sys::spans::span("takes in the particles", 0);
    let (q, k) = (host::at(QUEUE), draw::card());
    // SAFETY: the engine's mark, which the card writes.
    let reached = || unsafe { (mark(*word(q, at::MARK)) as *const u32).read_volatile() } >= until;
    timed(2, || {
        while !reached() {
            rest(50);
        }
    });
    let checked = CHECKED.load(Relaxed);
    let (mut lights, mut hits, mut wrong) = (0, Vec::new(), 0);
    // (Held while they are gone through: whoever lets one go meanwhile waits for that, `system_gone`. Not while the jobs below run, which may do so themselves.)
    let mut t = TAKING.lock().unwrap();
    t.at = At::End;
    let (turn, systems) = (t.turn, t.waits.len());
    let before = std::mem::take(&mut *BOUNCED.lock().unwrap());
    for (i, &s) in t.waits.iter().enumerate().filter(|x| *x.1 != 0) {
        if checked && get::<usize>(s) != host::at(SYSTEM) {
            NOT_THERE.fetch_add(1, Relaxed);
            continue;
        }
        let (counts, results): (usize, usize) = (get(s + system::COUNTS), get(s + system::RESULTS));
        let [live, shine]: [u32; 2] = match k {
            _ if results == 0 => [0, 0],
            Some(k) if i < ANSWERED => get(answers(k, turn) + i * 8),
            _ => [get(results + 4), get(results + 0x28)],
        };
        if checked && results != 0 {
            wrong += ([live, shine] != [get(results + 4), get(results + 0x28)]) as usize;
        }
        // SAFETY: the system's own count, as 0x486ff0 writes it.
        unsafe { ((counts + 8) as *mut u32).write_unaligned(live) };
        lights += lights_of(s).map_or(0, |(_, most)| shine.min(most));
        if results != 0 && get::<i32>(get::<usize>(s + system::KIND) + HIT_BY) != -1 {
            // (The copies are of the same moment: these lists and their copies came to the card as one.)
            let there = t.brought.iter().find(|b| b.system == s && b.particles == get(s + system::PARTICLES) && live <= b.n);
            if checked && let Some(b) = there {
                let n = live as usize * get::<u32>(get::<usize>(s + system::KIND) + BYTES) as usize;
                // SAFETY: the engine's particles, so many bytes of them, and their copy, which has room for as many.
                let same = unsafe { std::slice::from_raw_parts(b.particles as *const u8, n) == std::slice::from_raw_parts((b.to + BEHIND) as *const u8, n) };
                wrong += !same as usize;
                goes_on(&before, b, get(s + system::KIND), live as usize);
            }
            HITS[0].fetch_add(1, Relaxed);
            HITS[1].fetch_add((there.is_none() && live > 0) as u64, Relaxed);
            hits.push((s, there.map(|b| b.to)));
        }
    }
    t.waits.clear();
    t.brought.clear();
    drop(t);
    look_through(particles, &hits);
    if late {
        looked_through(particles);
    } else {
        own::ends()(particles);
    }
    let mut t = TAKING.lock().unwrap();
    t.at = At::Elsewhere;
    t.lights = lights;
    if checked && t.places > 0 {
        check(&t, wrong, systems);
    }
    WAITED[3].fetch_add(t.lights as u64, Relaxed);
    WAITED[4].fetch_add(t.lights.saturating_sub(t.places) as u64, Relaxed);
    t.lately = (t.lights as f32).max(t.lately * 0.97);
}
/// Of a system's results: how many live, and how many of the list of records are its own.
const LIVE: usize = 4;
const SQUARES: usize = 0xc;
/// What is behind a job's own two numbers, where it has copies: a system that names them, then where the particles lie themselves, how many bytes of them live, and the system they are of. (Each system has two places
/// for its particles, and takes one frame's from one into the other.)
const NAMES: usize = 0x10;
const BACK: usize = 0x110;
/// Behind that the results as its job is to see them: of so many particles, and without squares.
const PIECES: usize = 0x130;
/// So many of a system's particles are followed at once. Each takes some 2 microseconds, and the engine has all of a system's in one job: some 400 sparks of one took 0.75 to 1 ms in every frame, and everybody waited for
/// that one job (found 2027-01-02 in the run `sg2`).
const AT_ONCE: u32 = 48;
/// Off (`switch hits_split off`, to compare): all in one job, as the engine has it.
pub static SPLITS: AtomicBool = AtomicBool::new(true);
for_game! {
    /// The engine's job for one system with copies (0x480c40), and what it did to them goes back to the particles themselves. (Into memory the processor writes well, it just doesn't read well there.)
    fn followed(what: usize) {
        let (to, bytes): (usize, usize) = (get(what + BACK), get(what + BACK + 8));
        let [kind, from]: [usize; 2] = [system::KIND, system::PARTICLES].map(|o| get(what + NAMES + o));
        // SAFETY: the engine's particles and their copy, each at least as large; the main thread waits for this job before anything else happens to either.
        let all = || unsafe { std::slice::from_raw_parts(from as *const u8, bytes) };
        let before = CHECKED.load(Relaxed).then(|| all().to_vec());
        theirs::follow()(what);
        if BACK_AGAIN.load(Relaxed) {
            unsafe { std::ptr::copy_nonoverlapping(from as *const u8, to as *mut u8, bytes) }
        }
        if let Some(before) = before {
            bounced(kind, get(what + BACK + 16), &before, all());
        }
    }
}
/// For the check: where the particles of each system that hit something were sent and how fast. And since last told: how many there were, how many of them went on from there a frame later.
static BOUNCED: Mutex<Vec<(usize, [f32; 3], [f32; 3])>> = Mutex::new(Vec::new());
static WENT_ON: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
pub fn went_on() -> Option<String> {
    let [all, on] = WENT_ON.each_ref().map(|n| n.swap(0, Relaxed));
    (all > 0).then(|| format!("  particles that hit something: {all}, of which {on} went on as they were sent"))
}
/// How fast a particle is, behind where it is.
const FAST: usize = 0x10;
fn bounced(kind: usize, system: usize, before: &[u8], after: &[u8]) {
    let three = |b: &[u8], at: usize| std::array::from_fn(|k| f32::from_le_bytes(b[at + k * 4..at + k * 4 + 4].try_into().unwrap()));
    let each = (get::<u32>(kind + BYTES) as usize).max(FAST + 12);
    let l = before.chunks_exact(each).zip(after.chunks_exact(each)).filter(|(a, b)| a[..12] != b[..12]).map(|(_, b)| (system, three(b, 0), three(b, FAST)));
    BOUNCED.lock().unwrap().extend(l);
}
/// A frame later: one of the system's particles came from where each was sent, a step or two ago, and is as fast. (Which one it is changes where one before it is gone meanwhile.)
fn goes_on(l: &[(usize, [f32; 3], [f32; 3])], b: &Brought, kind: usize, live: usize) {
    let (each, parts): (u32, usize) = (get(kind + BYTES), get(kind + 0xd0));
    // (What a particle is made of: for each part which it is, where it begins. The one it came from is the first kind.)
    let Some(from) = (0..get::<i32>(kind + 0xd8).max(0) as usize).find(|i| get::<u32>(parts + i * 12) == 0).map(|i| get::<u32>(parts + i * 12 + 4) as usize) else { return };
    let far = |a: [f32; 3], b: [f32; 3]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt();
    for &(_, to, fast) in l.iter().filter(|x| x.0 == b.system) {
        let goes = (0..live).any(|i| {
            let at = b.to + BEHIND + i * each as usize;
            let [now, came, is]: [[f32; 3]; 3] = [get(at), get(at + from), get(at + FAST)];
            far(came, to) <= 1.5 * far(now, came) + 0.05 && far(is, fast) <= 0.15 * far(fast, [0.0; 3]) + 30.0
        });
        WENT_ON[0].fetch_add(1, Relaxed);
        WENT_ON[1].fetch_add(goes as u64, Relaxed);
    }
}
/// What these systems' particles hit is looked through by the engine's jobs (0x480c40), as 0x4809a0 starts them; 0x480f20 waits for them. With each where its copy is, if there is one (`Brought`).
fn look_through(particles: usize, l: &[(usize, Option<usize>)]) {
    // (How many of the system's are followed by one job: all of them, where they are followed where they lie.)
    let pieces = |copy: Option<usize>| copy.map_or(1, |to| get::<u32>(to + LIVE).div_ceil(if SPLITS.load(Relaxed) { AT_ONCE } else { u32::MAX }).max(1));
    let all: u32 = l.iter().map(|x| pieces(x.1)).sum();
    if all == 0 {
        return;
    }
    let jobs = host::at(JOBS);
    let list = theirs::job_memory()(jobs, all * 0x18 + 0x18, 16);
    if list == 0 {
        return;
    }
    // SAFETY: the engine's own memory for its jobs, just taken, as large; a list: how far it is, how many, two links; each job: how far it is, what it calls, for what.
    unsafe {
        std::ptr::write_bytes(list as *mut u8, 0, 0x18);
        let mut n = 0;
        'systems: for &(s, copy) in l {
            for i in 0..pieces(copy) {
                let what = theirs::job_memory()(jobs, if copy.is_some() { PIECES as u32 + TOLD_OF as u32 } else { 0x10 }, 16);
                if what == 0 {
                    break 'systems;
                }
                // (Of the system the job reads three things alone: its kind, its results and where its particles are. Of its results how many there are, which squares are its own, and the box around it.)
                *(what as *mut usize) = copy.map_or(s, |to| {
                    let (one, kind) = (what + NAMES, get::<usize>(s + system::KIND));
                    let (each, first) = (get::<u32>(kind + BYTES) as usize, (i * AT_ONCE) as usize);
                    let many = (get::<u32>(to + LIVE) as usize - first).min(if SPLITS.load(Relaxed) { AT_ONCE as usize } else { usize::MAX });
                    std::ptr::write_bytes(one as *mut u8, 0, BACK - NAMES);
                    std::ptr::copy_nonoverlapping(to as *const u8, (what + PIECES) as *mut u8, TOLD_OF);
                    *((what + PIECES + LIVE) as *mut u32) = many as u32;
                    *((what + PIECES + SQUARES) as *mut u32) = 0;
                    for (o, v) in [(system::KIND, kind), (system::RESULTS, what + PIECES), (system::PARTICLES, to + BEHIND + first * each)] {
                        *((one + o) as *mut usize) = v;
                    }
                    *((what + BACK) as *mut [usize; 3]) = [get::<usize>(s + system::PARTICLES) + first * each, many * each, s];
                    one
                });
                *((what + 8) as *mut u32) = theirs::by_chance()(host::at(0x82228b0));
                let one = list + 0x18 + n * 0x18;
                *(one as *mut u32) = 0;
                *((one + 8) as *mut usize) = if copy.is_some() { followed as *const () as usize } else { host::at(FOLLOWS) };
                *((one + 0x10) as *mut usize) = what;
                n += 1;
            }
        }
        *((list + 4) as *mut i32) = n as i32;
        *((particles + 0x2f8) as *mut usize) = list;
    }
    theirs::jobs_add()(jobs, list);
    theirs::jobs_go()(jobs);
}

// SAFETY, for all of these: `q` is the engine's one queue.
for_game! {
    /// Waits so many microseconds, awake (the engine between two looks at whether something is done; above 500 it sleeps). It read the clock without rest, which on a
    /// processor with two threads to a core takes from what runs on the other one, often a worker it waits for.
    fn rest(us: u32) {
        if us > 500 {
            return std::thread::sleep(std::time::Duration::from_micros(us as u64));
        }
        let (since, us) = (Instant::now(), us as u128);
        while since.elapsed().as_micros() < us {
            (0..4).for_each(|_| std::hint::spin_loop());
        }
    }
    fn wait(q: usize, more: usize) {
        let at = TAKING.lock().unwrap().at;
        if !LATER.load(Relaxed) {
            timed((at == At::End) as usize, || own::wait()(q, more));
        } else if at == At::Elsewhere {
            own::wait()(q, more);
        }
    }
    fn take_in(particles: usize) {
        let Some(k) = draw::card().filter(|_| LATER.load(Relaxed)) else { return own::take_in()(particles) };
        // (Nothing, unless a frame wasn't handed over, or began early and never came to its lists.)
        settle(true);
        {
            let mut t = TAKING.lock().unwrap();
            t.lots.clear();
            t.whence.clear();
            t.results.clear();
        }
        go(At::Lights);
        own::take_in()(particles);
        go(At::Elsewhere);
        hand_on(k, host::at(QUEUE));
        TAKING.lock().unwrap().particles = particles;
    }
    /// A system goes: what the card found out about it is nobody's any more. (They are not held until then: a change of place frees all of them at once, whoever holds them. Until 2026-12-26
    /// this stood at the end of a whole effect, 0x48b8c0, which has systems but is none, so that nothing was ever found here: one that went between two frames was written into where it had been,
    /// a test run.)
    fn system_gone(s: usize) {
        if let Some(x) = TAKING.lock().unwrap().waits.iter_mut().find(|x| **x == s) {
            *x = 0;
            GONE.fetch_add(1, Relaxed);
        }
        own::system_gone()(s)
    }
    fn ends(particles: usize) {
        go(At::End);
        own::ends()(particles);
        go(At::Elsewhere);
    }
    /// A system's births for this frame, and where its results go and its records begin. The engine writes the latter into the results (+8), in the card's own memory, and each draw of what flies about takes
    /// it from there as a constant: the renderer is told the number too (`draw::Card::wrote_number`).
    fn born(s: usize) -> u8 {
        let first: u32 = get(host::at(RECORDS));
        let any = own::born()(s);
        let results: usize = get(s + system::RESULTS);
        if results != 0 && let Some(k) = draw::card() {
            k.wrote_number(results + 8, first);
        }
        any
    }
    /// One system's.
    fn take_in_one(s: usize) {
        let mut t = TAKING.lock().unwrap();
        match t.at {
            At::Lights => {
                let results: usize = get(s + system::RESULTS);
                let Some(k) = draw::card() else { return };
                let card = |a: usize| k.address(a).unwrap_or(0);
                let there = if results == 0 { 0 } else { card(results) };
                if there == 0 {
                    // SAFETY: the system's own count, as 0x486ff0 writes it.
                    return unsafe { ((get::<usize>(s + system::COUNTS) + 8) as *mut i32).write_unaligned(0) };
                }
                t.waits.push(s);
                t.results.push(there);
                if let Some((count, most)) = lights_of(s) {
                    let l = Lot { longer: card(get(s + system::LIGHTS[0])), shorter: card(get(s + system::LIGHTS[1])), count: card(count), most, none: 0 };
                    if l.longer != 0 && l.shorter != 0 && l.count != 0 {
                        t.lots.push(l);
                        t.whence.push([get(s + system::LIGHTS[0]), get(s + system::LIGHTS[1]), count]);
                    }
                }
            }
            _ => {
                drop(t);
                own::take_in_one()(s)
            }
        }
    }
    fn create(q: usize, _size: u32, _pipe: u32) {
        unsafe {
            *word(q, at::COUNT) = 0;
            *word(q, at::MARK) = new_mark();
        }
        of(q + at::COMMANDS).reset();
    }
    fn gone(q: usize) {
        unsafe {
            theirs::mark_give()(host::at(MARKS), *word(q, at::MARK) as i32);
            *word(q, at::MARK) = !0;
        }
    }
    fn program(q: usize, p: usize) {
        unsafe { *((q + at::PROGRAM) as *mut usize) = p };
        let r = program_of(p) as usize;
        slots(q).program = r;
        runs::tell(q, Told::Program, 0, &[r as u32, (r >> 32) as u32]);
    }
    fn constants(q: usize, slot: u32, d: *const gnm::Buffer) {
        put(q, Told::Constants, slot, slots(q).constants.get_mut(slot as usize).map(|b| &mut b.0), d as *const _)
    }
    fn buffer_to_read(q: usize, slot: u32, d: *const [u32; 4]) {
        put(q, Told::Read, slot, slots(q).read.get_mut(slot as usize).and_then(|s| s.first_chunk_mut()), d)
    }
    fn buffer_to_write(q: usize, slot: u32, d: *const [u32; 4]) {
        put(q, Told::Written, slot, slots(q).written.get_mut(slot as usize).and_then(|s| s.first_chunk_mut()), d)
    }
    fn texture_to_read(q: usize, slot: u32, d: *const [u32; 8]) {
        put(q, Told::ReadWhole, slot, slots(q).read.get_mut(slot as usize), d)
    }
    fn texture_to_write(q: usize, slot: u32, d: *const [u32; 8]) {
        put(q, Told::WrittenWhole, slot, slots(q).written.get_mut(slot as usize), d)
    }
    /// The same, from the engine's object for a texture.
    fn texture_object_to_write(t: usize, slot: u32, q: usize) {
        texture_to_write(q, slot, (t + 12) as *const _)
    }
    fn sampler(q: usize, slot: u32, d: *const [u32; 4]) {
        put(q, Told::Sampler, slot, slots(q).samplers.get_mut(slot as usize), d)
    }
    fn counters(q: usize, first: u32, size: u32) {
        slots(q).counters = first << 16 | size;
        runs::tell(q, Told::Counters, 0, &[first << 16 | size]);
    }
    fn run(q: usize, groups: u32) {
        if !runs::run(q, [groups, 1, 1]) {
            crate::weather::run(of(q + at::COMMANDS), |c| c.run([groups, 1, 1]))
        }
    }
    /// So many things, each a lane of the program's groups.
    fn run_for(p: usize, n: i32, q: usize) {
        let r = program_of(p);
        let lanes = unsafe { *r.add(6) * *r.add(7) * *r.add(8) }.max(1);
        run(q, (n as u32).wrapping_add(lanes - 1) / lanes)
    }
    /// What comes after needs what came before.
    fn barrier(q: usize) {
        of(q + at::COMMANDS).ops.push(gnm::record::Op::Barrier)
    }
    /// Begins its memory for the console's commands anew: ours keeps none.
    fn rewind(_q: usize) {}
    fn has_work(q: usize) -> bool {
        !of(q + at::COMMANDS).ops.is_empty()
    }
    /// Hands over what was written down; what comes back is the number the mark will have when it is done.
    fn hand_over(q: usize) -> u32 {
        runs::gather(q);
        let c = of(q + at::COMMANDS);
        let n = unsafe {
            *word(q, at::COUNT) += 1;
            *word(q, at::COUNT)
        };
        c.mark(mark(unsafe { *word(q, at::MARK) }), 1, n as u64);
        display::play(c);
        n
    }
}
ours! {
    wait (also): 0x18de50, fn(usize, usize), wait;
    take_in (also): 0x4809a0, fn(usize), take_in;
    born (also): 0x482d70, fn(usize) -> u8, born;
    take_in_one (also): 0x486ff0, fn(usize), take_in_one;
    system_gone (also): 0x485f50, fn(usize), system_gone;
    ends (also): 0x480f20, fn(usize), ends;
    rest: 0x60bb40, fn(u32), rest;
    create: 0x18d3e0, fn(usize, u32, u32), create;
    gone: 0x18d5e0, fn(usize), gone;
    program: 0x18d6c0, fn(usize, usize), program;
    constants: 0x18d7d0, fn(usize, u32, *const gnm::Buffer), constants;
    flush: 0x18d810, fn(usize), barrier;
    hand_over: 0x18da50, fn(usize) -> u32, hand_over;
    barrier: 0x18dd50, fn(usize), barrier;
    has_work: 0x18deb0, fn(usize) -> bool, has_work;
    rewind: 0x18ded0, fn(usize), rewind;
    buffer_to_read: 0x18df20, fn(usize, u32, *const [u32; 4]), buffer_to_read;
    buffer_to_write: 0x18df60, fn(usize, u32, *const [u32; 4]), buffer_to_write;
    texture_to_read: 0x18dfa0, fn(usize, u32, *const [u32; 8]), texture_to_read;
    texture_to_write: 0x18dfe0, fn(usize, u32, *const [u32; 8]), texture_to_write;
    sampler: 0x18e020, fn(usize, u32, *const [u32; 4]), sampler;
    counters: 0x18e060, fn(usize, u32, u32), counters;
    run: 0x18e0c0, fn(usize, u32), run;
    texture_object_to_write: 0x18e270, fn(usize, u32, usize), texture_object_to_write;
    run_for: 0x18e7d0, fn(usize, i32, usize), run_for;
}
