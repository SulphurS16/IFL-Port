//! The engine's queue for compute work (its particles): a class of its own, taken over whole. Programs, slots and runs go into a list
//! like those of the drawing contexts; handed over, it is done apart from the frame.

use crate::say;
use crate::display;
use crate::graphics::of;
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
// (`pause`: so many microseconds, awake. `lamps_keep`: so many places in both lists of lamps, from where on, how many there were. `note`: a system's hits are looked
// through by a job.)
theirs! {
    mark_take: 0x18d220, fn(usize, u64) -> u32;
    mark_give: 0x18d240, fn(usize, i32);
    pause: 0x60bb40, fn(u32);
    lamps_keep: 0x1925e0, fn(usize, i32, *mut usize, *mut usize) -> i32;
    note: 0x480db0, fn(usize, usize);
}
const MARKS: u32 = 0xf2e0b0;
/// The engine's object for all particles.
const PARTICLES: u32 = 0x7f9bfa0;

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
fn word(q: usize, at: usize) -> *mut u32 {
    (q + at) as *mut u32
}
/// The library's record of one of the engine's programs.
fn program_of(program: usize) -> *const u32 {
    // SAFETY: the engine's object for a program.
    unsafe { *((*((program + 8) as *const usize) + 0x30) as *const *const u32) }
}
fn put<T: Copy>(into: Option<&mut T>, from: *const T) {
    match into {
        // SAFETY: the game's description.
        Some(s) => *s = unsafe { from.read_unaligned() },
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
// So the piece is done in two. Where it was, places are kept for the lights of all systems together, as many as there were in the frame before and some more, and
// one step on the card brings them there by its own counts and puts the engine's empty lamp into what is left (`gnm::record::Lot`). The rest is taken in once the frame
// is handed over, before the next one begins. By then the work is long done. The second wait the card sees to itself: a frame's lists wait on it for the compute
// lists before them (`draw::Card`).

/// Off: all of it where the game has it, with both waits.
pub static LATER: AtomicBool = AtomicBool::new(true);
/// For development: every light the particles give off is looked up in the frame's lists.
pub static CHECKED: AtomicBool = AtomicBool::new(false);
/// Where the main thread is in it.
#[derive(Clone, Copy, PartialEq)]
#[repr(u8)]
enum At {
    /// Somewhere else.
    Elsewhere,
    /// Where the game takes it in: the lights only.
    Lights,
    /// The frame is handed over: the rest.
    Rest,
    /// At the end of either.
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
    /// Places kept for lights in this frame and where, how many there were; the most lately, which goes down slowly.
    places: u32,
    to: [usize; 2],
    lights: u32,
    lately: f32,
}
static TAKING: Mutex<Taking> = Mutex::new(Taking { at: At::Elsewhere, lots: Vec::new(), whence: Vec::new(), particles: 0, until: 0, places: 0, to: [0; 2], lights: 0, lately: 0.0 });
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
/// Of a system of particles: what it is made after, how many it has, what the card found out, its lights' two arrays.
mod system {
    pub const KIND: usize = 0x28;
    pub const COUNTS: usize = 0xe8;
    pub const RESULTS: usize = 0xf0;
    pub const LIGHTS: [usize; 2] = [0x110, 0x118];
}
/// The lights of one system, if it may have any.
fn lights_of(s: usize) -> Option<(usize, u32)> {
    let results: usize = get(s + system::RESULTS);
    let most: i32 = get(get::<usize>(s + system::COUNTS) + 4);
    let has = results != 0 && most > 0 && get::<i32>(get::<usize>(s + system::KIND) + 0x8c) == 0 && system::LIGHTS.iter().all(|l| get::<usize>(s + l) != 0);
    has.then_some((results + 0x28, most as u32))
}
/// Places for the lights of all systems, and the step that brings them there.
fn keep_places(q: usize) {
    let mut t = TAKING.lock().unwrap();
    // SAFETY: the queue's own count.
    t.until = unsafe { *word(q, at::COUNT) };
    (t.places, t.lights) = (0, 0);
    if t.lots.is_empty() {
        return;
    }
    let lots = std::mem::take(&mut t.lots);
    let want = (t.lately * 1.5) as i32 + 32;
    let (lamps, mut to) = (host::at(LAMPS), [0usize; 2]);
    let [first, second] = &mut to;
    let places = theirs::lamps_keep()(lamps, want, first, second).max(0) as u32;
    (t.places, t.to) = (places, to);
    if places == 0 {
        return;
    }
    // (As 0x1927c0 has it: one that shines nowhere, all round, very far off.)
    let (mut how, mut whence) = ([0u32; LAMP[0]], [0u32; LAMP[1]]);
    how[11] = 1;
    whence[..3].copy_from_slice(&get::<[u32; 3]>(lamps + 0x1c0));
    let c = of(q + at::COMMANDS);
    c.gather(&lots, [&how, &whence], to, places);
    if CHECKED.load(Relaxed) {
        t.lots = lots;
        copied(c, &mut t);
    }
    drop(t);
    hand_over(q);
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
/// Each light of each system against what stands in the frame's lists, by the processor.
fn check(t: &Taking) {
    static TOLD: Mutex<[u64; 3]> = Mutex::new([0; 3]);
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
    if wrong > 0 && told[2] == wrong as u64 || told[0] == 240 {
        say!("the particles' lights: {} in {} frames, {} of them (or of the empty places) not as they should be", told[1], told[0], told[2]);
        if told[0] == 240 {
            *told = [0; 3];
        }
    }
}
/// A frame was handed over, and the next one is about to begin: what the card found out is taken in.
pub fn settle() {
    let (particles, until) = {
        let mut t = TAKING.lock().unwrap();
        (std::mem::take(&mut t.particles), t.until)
    };
    if particles == 0 {
        return;
    }
    let q = host::at(QUEUE);
    let checked = CHECKED.load(Relaxed);
    let until = until + checked as u32;
    // SAFETY: the engine's mark, which the card writes.
    let reached = || unsafe { (mark(*word(q, at::MARK)) as *const u32).read_volatile() } >= until;
    timed(2, || {
        // (With the check the step for the lights is one more list, if there was one.)
        while !reached() && (!checked || TAKING.lock().unwrap().places > 0) {
            theirs::pause()(50);
        }
    });
    go(At::Rest);
    own::take_in()(particles);
    go(At::End);
    own::ends()(particles);
    let mut t = TAKING.lock().unwrap();
    t.at = At::Elsewhere;
    if checked && t.places > 0 {
        check(&t);
    }
    WAITED[3].fetch_add(t.lights as u64, Relaxed);
    WAITED[4].fetch_add(t.lights.saturating_sub(t.places) as u64, Relaxed);
    t.lately = (t.lights as f32).max(t.lately * 0.97);
}

// SAFETY, for all of these: `q` is the engine's one queue.
for_game! {
    fn wait(q: usize, more: usize) {
        let at = TAKING.lock().unwrap().at;
        if !LATER.load(Relaxed) {
            timed((at == At::End) as usize, || own::wait()(q, more));
        } else if at == At::Elsewhere {
            own::wait()(q, more);
        }
    }
    fn take_in(particles: usize) {
        if !LATER.load(Relaxed) {
            return own::take_in()(particles);
        }
        // (Nothing, unless a frame wasn't handed over.)
        settle();
        {
            let mut t = TAKING.lock().unwrap();
            t.lots.clear();
            t.whence.clear();
        }
        go(At::Lights);
        own::take_in()(particles);
        go(At::Elsewhere);
        keep_places(host::at(QUEUE));
        TAKING.lock().unwrap().particles = particles;
    }
    fn ends(particles: usize) {
        go(At::End);
        own::ends()(particles);
        go(At::Elsewhere);
    }
    /// One system's.
    fn take_in_one(s: usize) {
        let mut t = TAKING.lock().unwrap();
        match t.at {
            At::Lights => {
                if let (Some((count, most)), Some(k)) = (lights_of(s), draw::card()) {
                    let card = |a: usize| k.address(a).unwrap_or(0);
                    let l = Lot { longer: card(get(s + system::LIGHTS[0])), shorter: card(get(s + system::LIGHTS[1])), count: card(count), most, none: 0 };
                    if l.longer != 0 && l.shorter != 0 && l.count != 0 {
                        t.lots.push(l);
                        t.whence.push([get(s + system::LIGHTS[0]), get(s + system::LIGHTS[1]), count]);
                    }
                }
            }
            At::Rest => {
                if let Some((count, most)) = lights_of(s) {
                    t.lights += get::<u32>(count).min(most);
                }
                drop(t);
                let (counts, results): (usize, usize) = (get(s + system::COUNTS), get(s + system::RESULTS));
                let live = if results == 0 { 0 } else { get::<i32>(results + 4) };
                // SAFETY: the system's own count, as 0x486ff0 writes it.
                unsafe { ((counts + 8) as *mut i32).write_unaligned(live) };
                if results != 0 && get::<i32>(get::<usize>(s + system::KIND) + 0x12c) != -1 {
                    theirs::note()(host::at(PARTICLES), s);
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
        slots(q).program = program_of(p) as usize;
    }
    fn constants(q: usize, slot: u32, d: *const gnm::Buffer) {
        put(slots(q).constants.get_mut(slot as usize), d)
    }
    fn buffer_to_read(q: usize, slot: u32, d: *const [u32; 4]) {
        put(slots(q).read.get_mut(slot as usize).and_then(|s| s.first_chunk_mut()), d)
    }
    fn buffer_to_write(q: usize, slot: u32, d: *const [u32; 4]) {
        put(slots(q).written.get_mut(slot as usize).and_then(|s| s.first_chunk_mut()), d)
    }
    fn texture_to_read(q: usize, slot: u32, d: *const [u32; 8]) {
        put(slots(q).read.get_mut(slot as usize), d)
    }
    fn texture_to_write(q: usize, slot: u32, d: *const [u32; 8]) {
        put(slots(q).written.get_mut(slot as usize), d)
    }
    /// The same, from the engine's object for a texture.
    fn texture_object_to_write(t: usize, slot: u32, q: usize) {
        texture_to_write(q, slot, (t + 12) as *const _)
    }
    fn sampler(q: usize, slot: u32, d: *const [u32; 4]) {
        put(slots(q).samplers.get_mut(slot as usize), d)
    }
    fn counters(q: usize, first: u32, size: u32) {
        slots(q).counters = first << 16 | size
    }
    fn run(q: usize, groups: u32) {
        crate::weather::run(of(q + at::COMMANDS), |c| c.run([groups, 1, 1]))
    }
    /// So many things, each a lane of the program's groups.
    fn run_for(p: usize, n: i32, q: usize) {
        let r = program_of(p);
        let lanes = unsafe { *r.add(6) * *r.add(7) * *r.add(8) }.max(1);
        crate::weather::run(of(q + at::COMMANDS), |c| c.run([(n as u32).wrapping_add(lanes - 1) / lanes, 1, 1]))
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
    take_in_one (also): 0x486ff0, fn(usize), take_in_one;
    ends (also): 0x480f20, fn(usize), ends;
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
