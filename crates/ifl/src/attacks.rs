//! The Neon Singularity uses some 700 programs within its first seconds that hardly anything else does. Those play was known to use lie ready with their place; the others, and on a PC with little memory all of them,
//! wait on the disk until the first draw with them (`draw::programs::LEAVE`), and each of those waits a little: hundreds of times in the very seconds that are the slowest anyway. So they are taken from there
//! as the attack's meter fills. (After another port of the author's, `graphics/ahead.rs`, 1a80d94.)
//!
//! `known/singularity.txt`: their names, as a test run met them (`docs/TESTING.md`, "The lists that go with the port").

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

const SINGULARITY: &str = include_str!("known/singularity.txt");
/// The attack's meter (the scripts' `SP_IONIC`), and what it holds when it is full.
const METER: u32 = 0x1112df0;
const FULL: f32 = 20.0;

/// Once a frame, on the game's main thread.
pub fn look(k: &draw::Card, frame: u64) {
    /// From which frame on it is looked again, and how many programs there were when they were last gone through.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    static OF: AtomicUsize = AtomicUsize::new(0);
    const APART: u64 = 240;
    if frame < NEXT.load(Relaxed) {
        return;
    }
    NEXT.store(frame + APART, Relaxed);
    // SAFETY: the engine's own number.
    let meter = unsafe { (host::at(METER) as *const f32).read() };
    // (Half of it: there is a while left to fight then. More programs come with each package.)
    let all = k.programs.count().0;
    if meter < FULL * 0.5 || OF.swap(all, Relaxed) == all {
        return;
    }
    let n = k.programs.soon_by_name(SINGULARITY.lines());
    if n > 0 {
        crate::say!("the Singularity's meter is at {meter:.0} of {FULL:.0}: {n} of its programs are taken from the disk");
    }
}
