//! A frame rate limit from outside. RivaTuner, the graphics driver's own (the NVIDIA app's) and their like hold each picture back while it is handed to the window, until the one before has had its time.
//!
//! Held there, everything in front of it goes wrong: the window is busy for most of a frame's time, so the next frames find no image of its, wait in line behind each other, and what is put between two comes at other
//! moments than it was drawn for, or not at all (players of another port of the author's with 60 in RivaTuner and no limit in the game, 2026-12-29: it stutters). The game's own limit has none of that, as the
//! game begins its frames by it.
//!
//! So a limit from outside is learned from how long the window takes for each picture, and then kept as if the player had set it in the game (`rate`: the game's frames, and how many come between them), with the
//! pictures handed over a moment before they are let go (`shift`). As long as they are held for that moment it is still there. Once some come too early for it and aren't held, it is gone, or it is another one, which
//! is learned anew.
//!
//! `test` is such a limit, for tests (`limiter <pictures a second>` in a list of steps); `ON` leaves it to itself.
//!
//! (From that port, `crates/runtime/src/render/outside.rs`, 4bb6dac4.)

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Pictures looked back over.
const PAST: usize = 16;
/// A picture held for so long was held by somebody (ms); one that isn't takes a quarter of a millisecond, so long at the most as a rule.
const HELD: f64 = 1.5;
const TAKES: f64 = 0.6;
/// So long the window is to take for each while there is a limit (ms).
const AHEAD: f64 = 1.2;
/// By so much each picture comes sooner than the limit allows while none is held: to see whether it is still there. So many of them in a row, and it isn't.
const SOONER: f64 = 0.4;
const FREE: u32 = 8;

/// What the last pictures tell.
#[derive(Default)]
struct Outside {
    /// When the window had each of them, and how long that took (ms).
    past: VecDeque<(Instant, f64)>,
    /// From one picture to the next by the limit (ms; 0: there is none).
    each: f64,
    /// So many came too early for it and weren't held, one after the other.
    free: u32,
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

impl Outside {
    /// A picture was handed over, from `began` to `ended`. Whether the limit is another one now.
    fn picture(&mut self, began: Instant, ended: Instant) -> bool {
        let took = ms(ended.saturating_duration_since(began));
        let last = self.past.back().map(|p| p.0);
        // (It stood still: what was before says nothing of the pictures' step.)
        if last.is_some_and(|l| ended.saturating_duration_since(l) > Duration::from_millis(250)) {
            self.past.clear();
        }
        self.past.push_back((ended, took));
        while self.past.len() > PAST + 1 {
            self.past.pop_front();
        }
        let Some(last) = last.filter(|_| self.past.len() > 1) else { return false };
        if let Some(each) = self.learned().filter(|e| (e / self.each.max(0.01) - 1.0).abs() > 0.02) {
            (self.each, self.free) = (each, 0);
            return true;
        }
        if self.each == 0.0 {
            return false;
        }
        let (gap, came) = (ms(ended.saturating_duration_since(last)), ms(began.saturating_duration_since(last)));
        if took > TAKES {
            self.free = 0;
            if (gap / self.each - 1.0).abs() < 0.02 {
                self.each += (gap - self.each) * 0.02;
            }
        } else if came < self.each - SOONER * 0.6 {
            // (One that came later than that wouldn't have been held anyway.)
            self.free += 1;
            if self.free >= FREE {
                *self = Outside::default();
                return true;
            }
        }
        false
    }
    /// The step in which the last pictures were let go, where three in four were held, and let go evenly. (Everything else that takes the window long comes at random.)
    fn learned(&self) -> Option<f64> {
        if self.past.len() <= PAST {
            return None;
        }
        let held = self.past.iter().skip(1).filter(|p| p.1 >= HELD).count();
        let mut gaps: Vec<f64> = self.past.iter().zip(self.past.iter().skip(1)).map(|(a, b)| ms(b.0.saturating_duration_since(a.0))).collect();
        gaps.sort_by(f64::total_cmp);
        let middle = gaps[gaps.len() / 2];
        gaps.retain(|g| (g - middle).abs() <= 0.04 * middle + 0.1);
        (held * 4 >= PAST * 3 && gaps.len() * 4 >= PAST * 3 && (1.8..=110.0).contains(&middle)).then(|| gaps.iter().sum::<f64>() / gaps.len() as f64)
    }
}

static STATE: Mutex<Option<Outside>> = Mutex::new(None);
/// (To compare, `switch outside off`: such a limit is left to itself, as until 2026-12-31.)
pub static ON: AtomicBool = AtomicBool::new(true);
/// Something is being loaded: pictures come as they like then, and say nothing of a limit.
pub static LOADS: AtomicBool = AtomicBool::new(false);
/// The limit's step as it is kept (ns; 0: none), how long the window took the last picture (ns), by how much more the next frame waits, once (ns); limits learned.
static EACH: AtomicU64 = AtomicU64::new(0);
static TOOK: AtomicU64 = AtomicU64::new(0);
static ONCE: AtomicI64 = AtomicI64::new(0);
static LEARNED: AtomicU32 = AtomicU32::new(0);

/// Pictures a second that a limit from outside lets through. (To a tenth: whoever goes by it would begin to count anew with another one.)
pub fn rate() -> Option<f64> {
    match EACH.load(Relaxed) {
        0 => None,
        ns => Some((10.0 * 1e9 / ns as f64).round() / 10.0),
    }
}

/// The window has taken a picture, from `began` to `ended`. `display`: the display's own step, where the window keeps each picture for one of them (V-Sync): that is no limit from outside.
pub(crate) fn handed(began: Instant, ended: Instant, display: Option<Duration>) {
    TOOK.store(ended.saturating_duration_since(began).as_nanos() as u64, Relaxed);
    if !ON.load(Relaxed) || LOADS.load(Relaxed) {
        if EACH.swap(0, Relaxed) != 0 {
            *STATE.lock().unwrap() = None;
        }
        return;
    }
    let mut g = STATE.lock().unwrap();
    let s = g.get_or_insert_default();
    let other = s.picture(began, ended);
    let its = display.is_some_and(|d| (s.each / ms(d).max(0.01) - 1.0).abs() < 0.03);
    let (new, kept) = (if its { 0.0 } else { s.each }, EACH.load(Relaxed) as f64 / 1e6);
    if other || (new - kept).abs() > 0.002 * kept {
        EACH.store((new * 1e6) as u64, Relaxed);
    }
    if !other || new == 0.0 && kept == 0.0 {
        return;
    }
    // (With V-Sync it may be the window's own line of pictures that is full. It runs empty while the next one waits, and then nothing is held any more.)
    ONCE.store(if new > 0.0 && display.is_some() { (new * 2e6) as i64 } else { 0 }, Relaxed);
    if LEARNED.fetch_add(1, Relaxed) < 40 {
        match rate() {
            Some(r) => gpu::say(0, &format!("something outside the game holds its pictures to {r} a second (RivaTuner, the graphics driver's limit or the like): kept as if it were the game's own limit")),
            None => gpu::say(0, "nothing outside holds the pictures any more"),
        }
    }
}

/// By how much the game's next frame comes later (below 0: sooner) than the limit's step after the last (ns), `share` pictures for each of its frames: so that the window takes a little longer for each than it would by
/// itself.
pub fn shift(share: u32) -> i64 {
    let each = EACH.load(Relaxed) as f64 / 1e6;
    if each == 0.0 {
        return 0;
    }
    let took = TOOK.load(Relaxed) as f64 / 1e6;
    let by = if took <= TAKES { -SOONER * share as f64 } else { ((took - AHEAD) * 0.5).clamp(-SOONER, each * 0.25) };
    (by * 1e6) as i64 + ONCE.swap(0, Relaxed)
}

// --- For tests -----------------------------------------------------------------------------------------------------------------

static TEST: AtomicU64 = AtomicU64::new(0);
/// Such a limit of so many pictures a second (0: none).
pub fn test(rate: f64) {
    TEST.store(if rate > 0.0 { (1e9 / rate) as u64 } else { 0 }, Relaxed);
}
/// Holds the picture that is being handed over as such programs do: until so long after the last one. (Asked where the window's own call is.)
pub(crate) fn hold() {
    let each = Duration::from_nanos(TEST.load(Relaxed));
    if each.is_zero() {
        return;
    }
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut l = LAST.lock().unwrap();
    let due = l.map(|l| l + each).filter(|d| *d > Instant::now());
    if let Some(d) = due {
        while let Some(left) = d.checked_duration_since(Instant::now()).filter(|l| !l.is_zero()) {
            if left > Duration::from_micros(1500) { std::thread::sleep(left - Duration::from_millis(1)) } else { std::thread::yield_now() }
        }
    }
    *l = Some(due.unwrap_or_else(Instant::now));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A game whose pictures would come every `own` ms, and somebody who lets one go every `limit` ms at the most (0: nobody) and takes as long as that takes; by `each` and `shift` as the game's frames have it.
    struct Play {
        s: Outside,
        now: Instant,
        /// When the last was due by the game's line, and when the outside let the last one go.
        line: Instant,
        gone: Instant,
        took: f64,
    }
    impl Play {
        fn new() -> Play {
            let now = Instant::now() + Duration::from_secs(1);
            Play { s: Outside::default(), now, line: now, gone: now, took: 0.0 }
        }
        /// So many pictures: how long each of the last half was held, and the pictures a second.
        fn go(&mut self, n: usize, own: f64, limit: f64) -> (f64, f64) {
            let step = |x: f64| Duration::from_secs_f64(x / 1e3);
            let (mut held, mut first) = (0.0, self.now);
            for k in 0..n {
                let each = self.s.each;
                let by = if each == 0.0 { 0.0 } else if self.took <= TAKES { -SOONER } else { ((self.took - AHEAD) * 0.5).clamp(-SOONER, each * 0.25) };
                let line = self.line + step(own.max(each + by));
                // (It is handed over when it is due, and the window is free again.)
                let began = line.max(self.now);
                self.line = if self.s.each > 0.0 { line } else { began };
                let ended = if limit > 0.0 { began.max(self.gone + step(limit)) } else { began } + step(0.25);
                self.gone = ended - step(0.25);
                self.took = ms(ended - began);
                self.s.picture(began, ended);
                self.now = ended;
                if k == n / 2 {
                    first = ended;
                }
                if k > n / 2 {
                    held += self.took;
                }
            }
            (held / (n - n / 2 - 1) as f64, (n - n / 2 - 1) as f64 * 1e3 / ms(self.now - first))
        }
    }

    #[test]
    fn a_limit_from_outside_is_kept_as_ones_own() {
        let mut p = Play::new();
        // Nobody holds anything: nothing is learned.
        p.go(200, 7.0, 0.0);
        assert_eq!(p.s.each, 0.0);
        // Sixty a second: soon every picture comes a moment before it is let go, and none is lost.
        let (held, rate) = p.go(400, 7.0, 1e3 / 60.0);
        assert!((held - AHEAD).abs() < 0.3 && (rate - 60.0).abs() < 0.1, "{held} {rate}");
        assert!((p.s.each - 1e3 / 60.0).abs() < 0.05);
        // A place where the game is slower than that changes nothing, and it holds again after.
        p.go(100, 22.0, 1e3 / 60.0);
        assert!(p.s.each > 0.0);
        let (held, rate) = p.go(200, 7.0, 1e3 / 60.0);
        assert!((held - AHEAD).abs() < 0.3 && (rate - 60.0).abs() < 0.1, "{held} {rate}");
        // Another one, higher or lower, is learned; without any the game is as fast as it can be.
        for limit in [144.0, 30.0, 120.0] {
            let (held, rate) = p.go(500, 5.0, 1e3 / limit);
            assert!((held - AHEAD).abs() < 0.3 && (rate / limit - 1.0).abs() < 0.003, "{limit}: {held} {rate}");
        }
        let (_, rate) = p.go(200, 7.0, 0.0);
        assert!(p.s.each == 0.0 && (rate - 1e3 / 7.0).abs() < 6.0, "{rate}");
    }

    #[test]
    fn what_takes_long_at_random_is_no_limit() {
        // Every other picture held, and pictures that take long at other times each.
        let mut s = Outside::default();
        let mut t = Instant::now();
        for k in 0..400u32 {
            let took = if k % 2 == 0 { 9.0 } else { 0.2 };
            let ended = t + Duration::from_secs_f64((took + (k * 7 % 5) as f64) / 1e3);
            assert!(!s.picture(t + Duration::from_secs_f64((k * 7 % 5) as f64 / 1e3), ended));
            t = ended;
        }
        assert_eq!(s.each, 0.0);
    }
}
