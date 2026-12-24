//! When each of the game's frames begins (`display::hand_over` is the end of the one before). The game reads the controls right at a frame's beginning,
//! so the later that is, the sooner a movement is seen:
//!
//! - with V-Sync, once no more pictures stand in line for the display than have to (`screen::line`),
//! - and where the graphics card is what holds the game up, so much later that its work comes to the card just in time (`latency`).
//!
//! Both only wait where the frame would have waited later on. (The setting: `display.low_latency`; how long it takes stands in the log's frame lines.)

use crate::window;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::time::{Duration, Instant};

pub static ON: AtomicBool = AtomicBool::new(false);

struct State {
    learned: latency::Begins,
    /// When the last frames began, by number.
    begun: [(u64, Option<Instant>); 64],
    /// From there until they were on the screen, with V-Sync: how many, milliseconds, the longest.
    screen: (u32, f64, f64),
}
static STATE: Mutex<Option<State>> = Mutex::new(None);
/// Microseconds the frames waited to begin.
static WAITED: AtomicU64 = AtomicU64::new(0);

/// When a frame began, one of the last 64.
pub fn began(frame: u64) -> Option<Instant> {
    let (n, at) = STATE.lock().unwrap().as_ref()?.begun[frame as usize % 64];
    at.filter(|_| n == frame)
}
/// The game is about to begin a frame, any limit's wait behind it.
pub fn begin(frame: u64) {
    let Some(k) = draw::card() else { return };
    let mut s = STATE.lock().unwrap();
    let s = s.get_or_insert_with(|| State { learned: latency::Begins::new(sys::time::per_second()), begun: [(u64::MAX, None); 64], screen: (0, 0.0, 0.0) });
    for p in std::mem::take(&mut *k.passed.lock()) {
        s.learned.passed(p);
    }
    let shows = window::SHOWS.get();
    for (n, at) in shows.map(|w| w.came()).unwrap_or_default() {
        if let (f, Some(from)) = s.begun[n as usize % 64]
            && f == n
        {
            let ms = at.saturating_duration_since(from).as_secs_f64() * 1e3;
            s.screen = (s.screen.0 + 1, s.screen.1 + ms, s.screen.2.max(ms));
        }
    }
    let mut later = 0.0;
    if ON.load(Relaxed) {
        let from = Instant::now();
        if let (Some(w), Some(rate)) = (shows, window::rate()) {
            w.begin(frame, crate::between::share(), rate);
        }
        later = s.learned.later();
        if later > 0.0 {
            sys::time::sleep_until(Instant::now() + Duration::from_secs_f64(later / 1e3));
        }
        WAITED.fetch_add(from.elapsed().as_micros() as u64, Relaxed);
    }
    s.begun[frame as usize % 64] = (frame, Some(Instant::now()));
    s.learned.begins(frame, sys::time::ticks(), later);
}

/// For the log: how long frames take since this was last asked.
pub fn told() -> String {
    let mut s = STATE.lock().unwrap();
    let Some(s) = s.as_mut() else { return String::new() };
    let c = s.learned.counted();
    let n = c.frames.max(1) as f64;
    let (shown, all, longest) = std::mem::take(&mut s.screen);
    let screen = if shown > 0 { format!(", {:.1} to the screen (at most {longest:.0})", all / shown as f64) } else { String::new() };
    format!(
        "; from the controls {:.1} ms to the card's end (at most {:.0}){screen}: {:.2} waited to begin ({:.2} for the card), {:.2} in line, {} too late",
        c.through / n,
        c.longest,
        WAITED.swap(0, Relaxed) as f64 / 1e3 / n,
        c.later / n,
        c.in_line / n,
        c.missed
    )
}
