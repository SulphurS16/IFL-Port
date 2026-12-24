//! How finely the physics goes through a frame.
//!
//! The engine steps its physics once a frame (0x436dd0) and has the solver go through that in small steps: as many as make each at most 1/90 s, but at least four,
//! with the contacts' stiffness worked out for their length. At the console's 30 to 60 frames a second that is 120 to 240 small steps a second. At 450 it would be
//! 1,800, and things that are thrown about behave otherwise: they jump up again from the ground where they hardly did, and take twice as long to lie still (measured
//! 2026-12-24, `tools/throws.py`). And every small step rounds a body's place, so that people drifted off their own.
//!
//! So a frame shorter than the console's shortest gets as many as make 240 a second, one at least; the stiffness for that length as the engine works it out.

use host::ours;
use std::sync::LazyLock;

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

host::for_game! {
    fn collide(world: usize, step: *const f32, tasks: usize, at: usize) {
        // SAFETY: the engine's own world and step, as it is about to read them itself.
        unsafe {
            if ((world + AT) as *const i32).read() == 1 && !*THEIRS && let Some(n) = steps(step.read()) {
                theirs::solver()(world + SOLVER, stiffness(step.read(), n), SLOWED);
                ((world + STEPS) as *mut i32).write(n);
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
}
