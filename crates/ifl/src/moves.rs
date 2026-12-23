//! A character's move and the steps of its place.
//!
//! The game moves its characters (Fetch, people, enemies) itself: each frame 0x5af700 adds the move it wants to the place where the
//! character stands, sweeps the character's shape from there to that place (0x3e7e50), works the move out again from where the sweep
//! ended, and at the end hands 0x696b30 the place to go to and the speed that took it there: the place gone to minus the place stood
//! at, over the frame's time. That speed is kept for the next frame, which slows down or speeds up from it (`ENGINE.md`, "How a
//! character moves").
//!
//! Places are floats in centimetres. Far from the world's middle they go in steps (1/128 cm 655 to 1,311 m out, twice as coarse past
//! that), and the move of every frame came out a whole number of them, so did the speed kept. At 30 frames a second a frame's move is
//! thousands of steps and that is nothing; at hundreds a second a frame's braking is a step or two, rounded every frame: a stop quicker
//! than at 120.
//!
//! So here, where the sweep's place to go to is made, the move is added to the place in one go, and what the place couldn't hold is
//! kept for the character's next frame, where it goes into the move again: the character's way follows the moves wanted to within
//! half a step, at every rate. Where the speed is kept, it is the move wanted over the frame's time. Both only where the sweep ended
//! at the place asked for; when something stopped it, the game's own speed stands and nothing is carried over. And both only when
//! the function's own values stand where they were read to be, the place asked for checked to the bit against them; otherwise the
//! game's own way goes on. `IFL_MOVES=0` leaves the game's way, to compare.
//!
//! Moves without the sweep (moves through things: steps that don't collide, dashes, scenes) make the place to go to in the same way at
//! the end, a part at a time from the place, and go into its steps there. Where the speed is kept, that place is made again from the
//! function's values (its frame comes along with the call), checked to the bit, and the move goes into the place in one go as above.
//!
//! After another port of the author's (`crates/iss/src/moves.rs` there, the author's own work), which found and mended this in the
//! same engine; made to fit First Light's code, which keeps some of its values at other places and some only in registers: the block
//! (its first word the object) stays in r14 throughout, and by the call that keeps the speed the frame's time is only in xmm9. Both
//! calls hand those on (`host::Call`).

// (Four floats go in a vector register, as the game's code passes them: x86-64 always has them, whatever the lint says of vectors.)
#![allow(improper_ctypes_definitions)]

use host::{Call, Register, for_game, theirs};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Four floats in a vector register.
#[cfg(target_arch = "x86_64")]
pub type Four = core::arch::x86_64::__m128;
#[cfg(not(target_arch = "x86_64"))]
#[derive(Clone, Copy)]
#[repr(C, align(16))]
pub struct Four([f32; 4]);

fn floats(v: Four) -> [f32; 4] {
    // SAFETY: sixteen bytes either way.
    unsafe { std::mem::transmute::<Four, [f32; 4]>(v) }
}
fn four(v: [f32; 4]) -> Four {
    // SAFETY: as above.
    unsafe { std::mem::transmute::<[f32; 4], Four>(v) }
}
/// Four floats in memory of the game's (its stack, a block).
///
/// # Safety
/// `at` is in a frame of 0x5af700 that is running, or in its block.
unsafe fn read(at: u64) -> [f32; 4] {
    // SAFETY: as the caller says.
    unsafe { std::ptr::read_unaligned(at as *const [f32; 4]) }
}

theirs! {
    // The sweep: the world, the query (the character's shape), where it first met something and where it ended, from and to.
    sweep: 0x3e7e50, fn(u64, u64, u64, u64, Four, Four) -> u64;
    // The object, the place to go to, the speed kept.
    keep: 0x696b30, fn(u64, Four, Four);
}

/// What each character's place couldn't hold of its last move (x and y), by object.
static LEFT: Mutex<Option<HashMap<u64, [f32; 2]>>> = Mutex::new(None);

/// What the sweep's frame hands on to where the speed is kept, a few instructions later in the same call.
#[derive(Clone, Copy)]
struct Asked {
    object: u64,
    /// The move wanted (x and y), the place stood at, the place gone to, the frame's time.
    wanted: [f32; 2],
    at: [f32; 2],
    to: [f32; 2],
    step: f32,
}
/// What the sweep of the call at hand came to, for where its speed is kept.
#[derive(Clone, Copy)]
enum Swept {
    /// No sweep in this call (yet).
    Not,
    /// The function's values weren't where they were read to be: the game's own way.
    Odd,
    /// Something stopped it: the game's own speed.
    Stopped,
    Asked(Asked),
}
thread_local! {
    static SWEPT: Cell<Swept> = const { Cell::new(Swept::Not) };
}

/// How often the function's values weren't where they were read to be (each time the game's own way went on), how often the sweep
/// was stopped, how often a move was kept whole after its sweep, how often something moved it again after its sweep (the game's own
/// speed then), and how often a move without a sweep was kept whole.
static ODD: AtomicU64 = AtomicU64::new(0);
static STOPPED: AtomicU64 = AtomicU64::new(0);
static WHOLE: AtomicU64 = AtomicU64::new(0);
static AGAIN: AtomicU64 = AtomicU64::new(0);
static FREE: AtomicU64 = AtomicU64::new(0);
/// How many of those kept whole after their sweep had the platform's move or the block's own part added after it.
static PARTS: AtomicU64 = AtomicU64::new(0);
/// How many of the moves without a sweep were the hero's.
static FREE_HERO: AtomicU64 = AtomicU64::new(0);

// Where 0x5af700 keeps what is read, from its rbp (the 1.04 program, which is checked whole before it is loaded).
const MOVE: u64 = 0x180;
const TURN: [u64; 3] = [0x240, 0x230, 0x220];
const PLACE: u64 = 0x2e0;
/// (Up to the sweep: by the call that keeps the speed it holds the turn's speed, and the frame's time comes along from xmm9.)
const STEP: u64 = 0x200;
const ASKED_TO: u64 = 0x300;
const MET: u64 = 0x1e0;
const ENDED: u64 = 0x1f0;
// At the end, where the place to go to is made: the place (0x68f280's), the platform's speed, and in the block the part of the move of
// its own.
const AT: u64 = 0x190;
const PLATFORM: u64 = 0x250;
const OWN: u64 = 0x10;

/// One step of a place: the distance to the next float away from nought.
fn step_of(x: f32) -> f32 {
    f32::from_bits(x.abs().to_bits() + 1) - x.abs()
}

/// The move wanted (x and y) goes into the place in one go, with what the place couldn't hold of the character's last: the place gone to
/// (x and y), and what it couldn't hold of this one is kept for the next.
fn whole_move(object: u64, p: [f32; 4], wanted: [f32; 2]) -> [f32; 2] {
    let mut l = LEFT.lock().unwrap();
    let l = l.get_or_insert_with(HashMap::new);
    let before = l.get(&object).copied().unwrap_or([0.0; 2]);
    let mut whole = [0.0f32; 2];
    let mut left = [0.0f32; 2];
    for i in 0..2 {
        let aim = wanted[i] + before[i];
        whole[i] = p[i] + aim;
        left[i] = aim - (whole[i] - p[i]);
    }
    if l.len() > 4096 {
        l.clear();
    }
    // (What is carried over is never more than one step of the place: half of one, give or take the last bit.)
    if (0..2).all(|i| left[i].abs() <= step_of(p[i])) {
        l.insert(object, left);
    } else {
        l.remove(&object);
    }
    whole
}
fn forget(object: u64) {
    if let Some(l) = LEFT.lock().unwrap().as_mut() {
        l.remove(&object);
    }
}

/// Where the speed is kept: 0x5af700 made the place to go to from the place, the platform's speed over the frame's time, the block's own
/// part and the move turned (after a sweep, the move it worked out again from the sweep's end), a part at a time, and the speed from
/// that. Made again here from its frame and checked to the bit: the place to go to and the speed kept with the move put into the place in
/// one go. After a sweep, `swept` is the move wanted there: what the place couldn't hold of it is kept already, and the speed is the
/// platform's and the block's part with that.
///
/// # Safety
/// `frame` is 0x5af700's (its rbp) at its call of 0x696b30, `block` its block (r14) and `step` the frame's time it divides by (xmm9).
unsafe fn free(object: u64, frame: u64, block: u64, step: f32, to: [f32; 4], speed: [f32; 4], swept: Option<[f32; 2]>) -> Option<([f32; 4], [f32; 4])> {
    // SAFETY: the block, whose first word is the object (checked).
    if block == 0 || !(step > 0.0) || unsafe { std::ptr::read_unaligned(block as *const u64) } != object {
        return None;
    }
    // SAFETY: as the caller says.
    let (m, c, p, a, b) = unsafe { (read(frame - MOVE), TURN.map(|t| read(frame - t)), read(frame - AT), read(frame - PLATFORM), read(block + OWN)) };
    let (mut wanted, mut fast) = ([0.0f32; 2], [0.0f32; 2]);
    for i in 0..2 {
        let pa = a[i] * step;
        let made = ((((p[i] + pa) + b[i]) + m[0] * c[0][i]) + m[1] * c[1][i]) + m[2] * c[2][i];
        if made.to_bits() != to[i].to_bits() {
            return None;
        }
        wanted[i] = (((pa + b[i]) + m[0] * c[0][i]) + m[1] * c[1][i]) + m[2] * c[2][i];
        fast[i] = swept.map_or(wanted[i], |w| (pa + b[i]) + w[i]);
    }
    let whole = whole_move(object, p, wanted);
    let (mut t, mut v) = (to, speed);
    for i in 0..2 {
        v[i] += (fast[i] - (to[i] - p[i])) / step;
        t[i] = whole[i];
    }
    Some((t, v))
}

for_game! {
    /// The sweep of 0x5af700's, from where the character stands to where its move takes it (its block comes along, from r14).
    fn sweep_whole(world: u64, query: u64, met: u64, ended: u64, from: Four, to: Four, block: u64) -> u64 {
        let frame = met + MET;
        // SAFETY: the block on the caller's stack, its first word the object.
        let object = if block == 0 { 0 } else { unsafe { std::ptr::read_unaligned(block as *const u64) } };
        if ended != frame - ENDED || object == 0 {
            ODD.fetch_add(1, Relaxed);
            SWEPT.set(Swept::Odd);
            return theirs::sweep()(world, query, met, ended, from, to);
        }
        // SAFETY: 0x5af700's frame, which called (the place of its second result says so); what is read is checked below.
        let (m, turn, p, step) = unsafe { (read(frame - MOVE), TURN.map(|t| read(frame - t)), read(frame - PLACE), read(frame - STEP)[0]) };
        // The place asked for, made as the game makes it: the place plus the move turned, a part at a time.
        let asked = floats(to);
        let made: [f32; 4] = std::array::from_fn(|i| ((m[0] * turn[0][i] + p[i]) + m[1] * turn[1][i]) + m[2] * turn[2][i]);
        if made.map(f32::to_bits) != asked.map(f32::to_bits) || !(step > 0.0) {
            ODD.fetch_add(1, Relaxed);
            SWEPT.set(Swept::Odd);
            return theirs::sweep()(world, query, met, ended, from, to);
        }
        let wanted: [f32; 2] = std::array::from_fn(|i| (m[0] * turn[0][i] + m[1] * turn[1][i]) + m[2] * turn[2][i]);
        // (What is left over is kept for the character's next move at once, and taken back below if the sweep doesn't end there.)
        let w = whole_move(object, p, wanted);
        let mut whole = asked;
        whole[..2].copy_from_slice(&w);
        // SAFETY: the game's own copy of the place asked for, which it measures the sweep's end against.
        unsafe { std::ptr::write_unaligned((frame - ASKED_TO) as *mut [f32; 4], whole) };
        let r = theirs::sweep()(world, query, met, ended, from, four(whole));
        // SAFETY: the sweep's end, just written.
        let end = unsafe { read(ended) };
        if end[0].to_bits() == whole[0].to_bits() && end[1].to_bits() == whole[1].to_bits() {
            SWEPT.set(Swept::Asked(Asked { object, wanted, at: [p[0], p[1]], to: [whole[0], whole[1]], step }));
        } else {
            STOPPED.fetch_add(1, Relaxed);
            forget(object);
            SWEPT.set(Swept::Stopped);
        }
        r
    }
    /// 0x5af700 hands over the place to go to and the speed kept; its frame (rbp), its block (r14) and the frame's time (xmm9) come along.
    fn keep_whole(object: u64, frame: u64, block: u64, to: Four, speed: Four, step: Four) {
        let (mut to, mut speed, step) = (to, speed, floats(step)[0]);
        match SWEPT.replace(Swept::Not) {
            Swept::Not => {
                if object == crate::steps::hero() {
                    FREE_HERO.fetch_add(1, Relaxed);
                }
                // SAFETY: 0x5af700's frame, block and time, as the call hands them on.
                match unsafe { free(object, frame, block, step, floats(to), floats(speed), None) } {
                    Some((t, v)) => {
                        (to, speed) = (four(t), four(v));
                        FREE.fetch_add(1, Relaxed);
                    }
                    None => {
                        ODD.fetch_add(1, Relaxed);
                        forget(object);
                    }
                }
            }
            Swept::Odd | Swept::Stopped => {}
            Swept::Asked(a) => {
                let t = floats(to);
                if a.object == object && t[0].to_bits() == a.to[0].to_bits() && t[1].to_bits() == a.to[1].to_bits() {
                    let mut v = floats(speed);
                    for i in 0..2 {
                        v[i] += (a.wanted[i] - (t[i] - a.at[i])) / a.step;
                    }
                    speed = four(v);
                    WHOLE.fetch_add(1, Relaxed);
                // SAFETY: as above.
                } else if let Some((t, v)) = (a.object == object).then(|| unsafe { free(object, frame, block, step, floats(to), floats(speed), Some(a.wanted)) }).flatten() {
                    // (The platform's move or the block's own part came after the sweep: they go into the place with it.)
                    (to, speed) = (four(t), four(v));
                    WHOLE.fetch_add(1, Relaxed);
                    PARTS.fetch_add(1, Relaxed);
                } else {
                    // (Something else moved it after the sweep: nothing is carried over.)
                    AGAIN.fetch_add(1, Relaxed);
                    forget(a.object);
                }
            }
        }
        theirs::keep()(object, to, speed)
    }
}

/// For the log's frame lines: the characters' moves since the last.
pub fn report() -> Option<String> {
    let (whole, free, stopped, again, odd) = (WHOLE.swap(0, Relaxed), FREE.swap(0, Relaxed), STOPPED.swap(0, Relaxed), AGAIN.swap(0, Relaxed), ODD.swap(0, Relaxed));
    let (hero, parts) = (FREE_HERO.swap(0, Relaxed), PARTS.swap(0, Relaxed));
    (whole + free + stopped + again + odd > 0).then(|| {
        format!(
            "  characters' moves: {whole} kept whole after their sweep ({parts} of them with a platform's move or the block's own part after it), {free} without a sweep ({hero} of them the hero's), {stopped} stopped by something, {again} moved again after their sweep, {odd} with 0x5af700's values not where they were read to be (the game's own way)"
        )
    })
}

/// The two calls in 0x5af700 that go to ours, unless `IFL_MOVES=0`.
pub fn calls() -> Vec<Call> {
    if std::env::var("IFL_MOVES").is_ok_and(|v| v == "0") {
        return vec![];
    }
    vec![
        Call { at: 0x5afdbe, from: 0x3e7e50, ours: sweep_whole as *const () as usize, hand: &[(Register::R14, Register::R8)] },
        Call { at: 0x5b0a59, from: 0x696b30, ours: keep_whole as *const () as usize, hand: &[(Register::Rbp, Register::Rsi), (Register::R14, Register::Rdx), (Register::Xmm(9), Register::Xmm(2))] },
    ]
}
