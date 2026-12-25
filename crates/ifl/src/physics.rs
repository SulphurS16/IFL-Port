//! How finely the physics goes through a frame.
//!
//! The engine steps its physics once a frame (0x436dd0) and has the solver go through that in small steps: as many as make each at most 1/90 s, but at least four,
//! with the contacts' stiffness worked out for their length. At the console's 30 to 60 frames a second that is 120 to 240 small steps a second. At 450 it would be
//! 1,800, and things that are thrown about behave otherwise: they jump up again from the ground where they hardly did, and take twice as long to lie still (measured
//! 2026-12-24, `tools/throws.py`). And every small step rounds a body's place, so that people drifted off their own.
//!
//! So a frame shorter than the console's shortest gets as many as make 240 a second, one at least; the stiffness for that length as the engine works it out.
//!
//! And the library lets a body sleep by counting steps (0xa57e70, once a step for each that moves): it may once it has stayed within 5 cm for some windows of 4 steps, most of the game's
//! things after 17 steps in all, some after up to 244. That is 0.6 s at 30 frames a second and 0.3 s at 60, but 0.04 s at 450, where what rolls, slides or tips over then stopped in the
//! middle of it. It counts the console's 60 steps a second at most here.

use host::ours;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

/// The engine's own number instead (to compare).
static THEIRS: LazyLock<bool> = LazyLock::new(|| std::env::var("IFL_PHYSICS").is_ok_and(|v| v == "0"));

/// Of the physics' world: what it is at (1: a step begins), the solver's numbers, how many small steps.
const AT: usize = 0x390;
const SOLVER: usize = 0x1f0;
const STEPS: usize = 0x2b4;
/// The engine's: the length its stiffness is meant for, how much of a contact's error one such step takes away, and what of the speed.
const MEANT: f32 = 1.0 / 90.0;
const STIFF: f32 = 0.9;
const SLOWED: f32 = 1.1;
/// Small steps a second at the console's 60 frames.
const A_SECOND: f32 = 240.0;

/// How many small steps a frame of so many seconds gets. None: as many as the engine says.
fn steps(frame: f32) -> Option<i32> {
    let n = (frame * A_SECOND - 0.01).ceil();
    (frame > 0.0 && n < 4.0).then_some(n.max(1.0) as i32)
}
/// The solver's stiffness for them, as the engine reckons it.
fn stiffness(frame: f32, steps: i32) -> f32 {
    let r = MEANT / frame * steps as f32;
    STIFF / (r * r)
}

/// A step of the console's at its best: as often is looked whether a body rests.
const LOOKS: f32 = 1.0 / 60.0;
/// Whether this step is one of those, and how long ago the last was (the bits of a float in seconds).
static LOOK: AtomicBool = AtomicBool::new(true);
static SINCE: AtomicU32 = AtomicU32::new(0);
/// Whether a step of `frame` seconds looks, so long after the last that did, and how long ago it is then.
fn looks(frame: f32, since: f32) -> (bool, f32) {
    let since = since + frame;
    // (No other step is nearer to the time.)
    if since >= LOOKS - frame / 2.0 { (true, (since - LOOKS).clamp(-LOOKS, LOOKS / 2.0)) } else { (false, since) }
}

host::for_game! {
    /// Whether a body may sleep: all bits set, or none. `state`: 16 bytes for each, its steps at +0xa, the windows it has come through at +0xb (0xff: it never sleeps).
    fn rests(state: *mut u8, motion: usize, kinds: usize, way: usize) -> i32 {
        if LOOK.load(Relaxed) {
            let may = own::rests()(state, motion, kinds, way);
            if TOLD.load(Relaxed) != 0 {
                resting(state, may != 0);
            }
            return may;
        }
        // SAFETY: the library's own record of the body, on the thread that works on it; the kind it is of (0x40 bytes) and how many times four windows that asks for.
        unsafe {
            let through = state.add(0xb).read();
            let kind = ((motion + 0x36) as *const u16).read() as usize;
            let wanted = ((kinds + kind * 0x40 + 0x34) as *const u8).read() as u32 * 4;
            if through != 0xff && through as u32 > wanted { -1 } else { 0 }
        }
    }
    fn collide(world: usize, step: *const f32, tasks: usize, at: usize) {
        // SAFETY: the engine's own world and step, as it is about to read them itself.
        unsafe {
            if ((world + AT) as *const i32).read() == 1 && !*THEIRS {
                let (look, since) = looks(step.read(), f32::from_bits(SINCE.load(Relaxed)));
                LOOK.store(look, Relaxed);
                SINCE.store(since.to_bits(), Relaxed);
                if let Some(n) = steps(step.read()) {
                    theirs::solver()(world + SOLVER, stiffness(step.read(), n), SLOWED);
                    ((world + STEPS) as *mut i32).write(n);
                }
            }
        }
        own::collide()(world, step, tasks, at)
    }
}
host::theirs! {
    solver: 0x849cb0, fn(usize, f32, f32);
}
ours! {
    collide (also): 0x83b940, fn(usize, *const f32, usize, usize), collide;
    rests (also): 0xa57e70, fn(*mut u8, usize, usize, usize) -> i32, rests;
}

/// For development: every so many frames how all is doing that the physics moves and that was asleep when `world mark` was said (`world <n>`, 0: no more).
pub static TOLD: AtomicU32 = AtomicU32::new(0);
/// Whether to note at the end of this frame what is awake; and what was.
pub static MARK: AtomicBool = AtomicBool::new(false);
static WERE: std::sync::Mutex<std::collections::BTreeSet<usize>> = std::sync::Mutex::new(std::collections::BTreeSet::new());
/// Since when each body rests (by its record, clock 0), and how long those took that then might sleep (seconds).
static RESTING: std::sync::Mutex<(std::collections::BTreeMap<usize, i32>, Vec<f32>)> = std::sync::Mutex::new((std::collections::BTreeMap::new(), Vec::new()));
fn resting(state: *mut u8, may: bool) {
    // SAFETY: the library's own record, just written by it on this thread; the game's clock.
    let (through, now) = unsafe { (state.add(0xb).read(), *(host::at(0xf297a4) as *const i32)) };
    let mut l = RESTING.lock().unwrap();
    if through == 0 {
        l.0.insert(state as usize, now);
    } else if may && let Some(since) = l.0.remove(&(state as usize)) {
        l.1.push(now.wrapping_sub(since) as f32 / 1440.0);
    }
}
/// The end of a frame, on the game's main thread, when no step is under way.
pub fn frame() {
    let every = TOLD.load(Relaxed) as u64;
    let mark = MARK.swap(false, Relaxed);
    if !mark && (every == 0 || !crate::display::frames().is_multiple_of(every)) {
        return;
    }
    let mut were = WERE.lock().unwrap();
    if mark {
        were.clear();
    }
    // SAFETY: the physics' world between two of its steps (`docs/ENGINE.md`, "A character's body and its place"): bodies of 0x90 bytes (flags at +0x58: 2 one that moves, 8 awake; its
    // motion's number at +0x68), motions of 0x80 (how light at +0x26, how fast at +0x40 and turning at +0x50, in metres).
    unsafe {
        let world = *(host::at(0x81ee270) as *const usize);
        if world == 0 {
            return;
        }
        let (bodies, motions, n) = (*((world + 0x20) as *const usize), *((world + 0xe0) as *const usize), *((world + 0x28) as *const i32));
        let (mut awake, mut goes, mut sum, mut square, mut most, mut turning) = (0, 0, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let (mut all, mut fastest) = (0, (0.0f32, 0usize));
        let mut speeds = Vec::new();
        for i in 0..n.clamp(0, 65536) as usize {
            let b = bodies + i * 0x90;
            let (flags, motion) = (*((b + 0x58) as *const u32), *((b + 0x68) as *const i32));
            if flags & 10 != 10 || motion <= 0 {
                continue;
            }
            let v = &*((motions + motion as usize * 0x80 + 0x40) as *const [[f32; 4]; 2]);
            let fast = |v: &[f32; 4]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            let (go, turn) = (fast(&v[0]), fast(&v[1]));
            all += 1;
            if go > fastest.0 {
                fastest = (go, i);
            }
            // (What the physics alone moves: its owner's place is the physics' to say, +0x270. People and cars have bodies that go along with them.)
            let owner = *((b + 0x88) as *const usize);
            if owner < 0x10000 || *((owner + 0x270) as *const i32) != 2 {
                continue;
            }
            if mark {
                were.insert(b);
            }
            if were.contains(&b) {
                continue;
            }
            awake += 1;
            speeds.push(go);
            if go.is_finite() && go > 0.05 {
                goes += 1;
                (sum, square, most, turning) = (sum + go, square + go * go, most.max(go), turning + turn);
            }
        }
        if mark {
            return crate::say!("world: {} of {all} awake now are left out from here on", were.len());
        }
        speeds.sort_by(f32::total_cmp);
        let mut took = std::mem::take(&mut RESTING.lock().unwrap().1);
        took.sort_by(f32::total_cmp);
        if !took.is_empty() {
            crate::say!("world: {} bodies may sleep since the last line, after {:.2} s of rest at least, {:.2} in the middle", took.len(), took[0], took[took.len() / 2]);
        }
        let of = |q: f32| speeds.get(((speeds.len() as f32 * q) as usize).min(speeds.len().saturating_sub(1))).copied().unwrap_or(0.0);
        let mean = |v: f32| v / goes.max(1) as f32;
        crate::say!("world: {awake} awake, {goes} go, {:.3} m/s on the mean, {:.3} squared, {most:.2} the fastest, turning {:.2} (frame {}, clock {}); half below {:.3}, nine tenths below {:.3}; {all} awake in all, the fastest of them {:.1}",
            mean(sum), square, mean(turning), crate::display::frames(), *(host::at(0xf297a4) as *const i32), of(0.5), of(0.9), fastest.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn as_many_as_on_the_console() {
        assert_eq!([30.0, 50.0, 60.0, 62.0].map(|r: f32| steps(1.0 / r)), [None, None, None, None]);
        assert_eq!([75.0, 90.0, 120.0, 144.0, 165.0, 240.0, 450.0].map(|r: f32| steps(1.0 / r)), [4, 3, 2, 2, 2, 1, 1].map(|n| (n < 4).then_some(n)));
        // (The console's at 60: a small step of 1/240 s.)
        assert!((stiffness(1.0 / 240.0, 1) - 0.9 / (8.0f32 / 3.0).powi(2)).abs() < 1e-6);
        assert_eq!(steps(0.0), None);
    }
    #[test]
    fn rest_is_looked_for_as_often_as_on_the_console() {
        for (rate, want) in [(20.0f32, 20.0), (30.0, 30.0), (45.0, 45.0), (60.0, 60.0), (90.0, 60.0), (144.0, 60.0), (240.0, 60.0), (450.0, 60.0), (1000.0, 60.0)] {
            let (mut since, mut n) = (0.0, 0);
            for _ in 0..(10.0 * rate) as u32 {
                let (look, s) = looks(1.0 / rate, since);
                (since, n) = (s, n + look as u32);
            }
            assert!((n as f32 / 10.0 - want).abs() <= want * 0.02, "{rate}: {n} in ten seconds");
        }
    }
}
