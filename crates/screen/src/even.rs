//! When frames are shown under a limit. What a frame shows is the moment the game began it, and with a limit it begins them on time; they are ready at uneven times after that, as
//! each needs another time to be made. A screen that waits for its pictures (G-SYNC, FreeSync) shows just that unevenness. So each is shown the same time after its beginning: as
//! long as nearly all of the last ones needed. One that needs longer is late by itself and leaves the others where they are.
//!
//! (After another port of the author's, `crates/runtime/src/native/pace.rs`, `Even`.)

use std::time::Duration;

pub struct Even {
    /// What the last frames needed, in microseconds.
    needed: [u32; LAST],
    n: usize,
    after: f64,
}
const LAST: usize = 64;
/// So many of them may have needed longer.
const LATE: usize = 2;

impl Default for Even {
    fn default() -> Even {
        Even { needed: [0; LAST], n: 0, after: 0.0 }
    }
}
impl Even {
    /// How long after its beginning to show a frame that was ready after `needed`, where one begins every `step`.
    pub fn turn(&mut self, needed: Duration, step: Duration) -> Duration {
        let (us, step) = (needed.as_secs_f64() * 1e6, step.as_secs_f64() * 1e6);
        // (Something was loaded: no measure for the next ones.)
        if us > step * 4.0 {
            return needed;
        }
        self.needed[self.n % LAST] = us as u32;
        self.n += 1;
        let n = self.n.min(LAST);
        let mut l = self.needed;
        l[..n].sort_unstable();
        let most = l[(n - 1).saturating_sub(LATE)] as f64;
        // (It moves slowly, or would be uneven itself.)
        self.after = if self.n <= LATE { most } else { self.after + (most - self.after).clamp(step * -0.002, step * 0.02) };
        // (No frame waits longer than half of one.)
        if self.after <= us || self.after > us + step / 2.0 { needed } else { Duration::from_secs_f64(self.after / 1e6) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const STEP: Duration = Duration::from_micros(16_667);

    #[test]
    fn frames_that_need_uneven_times_are_shown_evenly() {
        let mut e = Even::default();
        let l: Vec<f64> = (0..400u64).map(|i| e.turn(Duration::from_micros(4_000 + i * 7919 % 3_000), STEP).as_secs_f64() * 1e3).collect();
        let last = &l[200..];
        let uneven = last.windows(2).filter(|w| (w[1] - w[0]).abs() > 0.15).count();
        assert!(uneven < 20, "{uneven} of {} steps", last.len());
        assert!(last.iter().all(|x| (4.0..7.3).contains(x)));
    }
    #[test]
    fn a_late_one_stays_alone() {
        let mut e = Even::default();
        for _ in 0..100 {
            e.turn(Duration::from_millis(5), STEP);
        }
        assert_eq!(e.turn(Duration::from_millis(12), STEP), Duration::from_millis(12));
        assert!(e.turn(Duration::from_millis(5), STEP) < Duration::from_micros(5_500));
        // (Something was loaded.)
        assert_eq!(e.turn(Duration::from_millis(300), STEP), Duration::from_millis(300));
        assert!(e.turn(Duration::from_millis(5), STEP) < Duration::from_micros(5_500));
    }
    #[test]
    fn no_frame_waits_longer_than_half_of_one() {
        let mut e = Even::default();
        for _ in 0..100 {
            e.turn(Duration::from_millis(14), STEP);
        }
        assert_eq!(e.turn(Duration::from_millis(2), STEP), Duration::from_millis(2));
    }
}
