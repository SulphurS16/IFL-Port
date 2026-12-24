//! The game's steps made even.
//!
//! The clock steps by how long the last frame took, to the microsecond (`docs/ENGINE.md`, Time). But frames begin at more uneven times than their pictures are shown: one waits for the card
//! a little longer, the next a little less. Whatever moves at one speed then goes a tenth or a quarter of its way more or less from picture to picture, which the eye sees as a
//! tremble. So a frame steps by the mean of the last ones, and what clock and steps have come apart by is worked off a little at a time: over any second the game has gone exactly as far as
//! the clock. After a stop (something was loaded) and below 25 frames a second the clock's own lengths count.
//!
//! (After another port of the author's, `crates/runtime/src/bytime.rs`, `Even`, and his another port, which measured the mean of the last eight as the smoothest.)

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// (`switch even_steps on|off` in a list of steps, to compare.)
pub static ON: AtomicBool = AtomicBool::new(true);
/// So many frames' mean.
const MANY: usize = 12;
/// Longer than this is no step to be evened out (seconds).
const STOP: f64 = 0.04;

struct Even {
    lengths: [f64; MANY],
    n: usize,
    /// Real time that wasn't stepped yet.
    owed: f64,
}
static STEPS: Mutex<Even> = Mutex::new(Even { lengths: [0.0; MANY], n: 0, owed: 0.0 });

impl Even {
    /// The step for a frame begun `d` seconds after the one before. None: the clock's own.
    fn step(&mut self, d: f64) -> Option<f64> {
        let known = self.n.min(MANY);
        let mean = self.lengths[..known].iter().sum::<f64>() / known.max(1) as f64;
        if d > STOP || known == MANY && d > mean * 3.0 {
            // (What was owed is gone with the stop: less than a frame.)
            (self.n, self.owed) = (0, 0.0);
            return None;
        }
        self.lengths[self.n % MANY] = d;
        self.n += 1;
        if self.n < MANY {
            return None;
        }
        let mean = self.lengths.iter().sum::<f64>() / MANY as f64;
        self.owed += d;
        let step = (mean + (self.owed - mean) * 0.1).clamp(mean * 0.8, mean * 1.2);
        self.owed -= step;
        Some(step)
    }
}
/// How long the frame that begins now is to be for the game, where the counter says `d` seconds.
pub fn step(d: f64) -> Option<f64> {
    if !ON.load(Relaxed) || !(0.0..10.0).contains(&d) {
        return None;
    }
    STEPS.lock().unwrap().step(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(lengths: impl Iterator<Item = f64>) -> (Vec<f64>, f64) {
        let mut e = Even { lengths: [0.0; MANY], n: 0, owed: 0.0 };
        let mut real = 0.0;
        let l = lengths.map(|d| { real += d; e.step(d).unwrap_or(d) }).collect();
        (l, real)
    }
    #[test]
    fn uneven_frames_are_stepped_evenly_and_nothing_is_lost() {
        // (5 ms, up to 1.5 more or less.)
        let (l, real) = run((0..4000u64).map(|i| 0.005 + ((i * 7919 % 101) as f64 / 50.0 - 1.0) * 0.0015));
        let gone: f64 = l.iter().sum();
        assert!((gone - real).abs() < 0.002, "{gone} of {real}");
        let spread = |l: &[f64]| { let m = l.iter().sum::<f64>() / l.len() as f64; (l.iter().map(|x| (x - m).powi(2)).sum::<f64>() / l.len() as f64).sqrt() };
        assert!(spread(&l[20..]) < 0.00025, "{}", spread(&l[20..]));
    }
    #[test]
    fn a_change_of_the_rate_is_followed_at_once() {
        let (l, real) = run((0..300).map(|i| if i < 150 { 0.004 } else { 0.010 }));
        assert!((l.iter().sum::<f64>() - real).abs() < 0.002);
        assert!((l[190] - 0.010).abs() < 0.0006, "{}", l[190]);
    }
    #[test]
    fn a_stop_is_the_clocks() {
        let (l, real) = run((0..200).map(|i| if i == 100 { 1.5 } else { 0.006 }));
        assert_eq!(l[100], 1.5);
        assert_eq!(l[101], 0.006);
        assert!((l.iter().sum::<f64>() - real).abs() < 0.007);
    }
}
