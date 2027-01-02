//! For tests that compare: how the frames were between one `lap <what they were>` of a list of steps and the next. (After another port of the author's, `crates/iss/src/display.rs`.)
//!
//! A lap says how long its frames took (the mean, the middle one, the best tenth, the worst hundredth), what the game's main thread itself needed of a processor, how long the card was at each frame and
//! had nothing to do before it, and **what other programs took of the processor meanwhile**: beside more than two of its threads a number counts for nothing, and only two ways in turn within one run can
//! be compared. `local/laps.py` puts the laps of a run side by side.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Lap {
    /// When the last frame was handed over, and how long each took (milliseconds).
    last: Option<Instant>,
    each: Vec<f32>,
    /// Seconds the main thread had been at work at its first frame, and at its last.
    main: Option<(f64, f64)>,
    /// What this program and all programs together had of the processor as it began, and when.
    from: Option<(Duration, Duration, Instant)>,
    /// The card's: frames, milliseconds at them, milliseconds with nothing to do before them; when the last ended.
    card: (u32, f64, f64, u64),
}
static NOW: Mutex<Option<Lap>> = Mutex::new(None);
/// Nanoseconds since the last lap that jobs took to write draws down, all threads together, and that the main thread took to gather the lists: they say what these cost where the card is the limit, too.
pub static DRAWS: AtomicU64 = AtomicU64::new(0);
pub static GATHERS: AtomicU64 = AtomicU64::new(0);

/// A frame was handed over. (On the game's main thread.)
pub fn frame() {
    let (most, now) = (HEAVY.load(Relaxed), draw::blocks::LAST.load(Relaxed) as u64);
    if most != 0 && now > most {
        HEAVY.store(0, Relaxed);
        HELD.store(true, Relaxed);
        if HOLDS.load(Relaxed) {
            crate::steps::pretend(&[100_000]);
        }
        crate::say!("heavy: smoke takes the card {:.2} ms{}", now as f64 / 1e3, if HOLDS.load(Relaxed) { ", the game's time is held" } else { "" });
    }
    if let Some(l) = NOW.lock().unwrap().as_mut() {
        let now = Instant::now();
        if let Some(last) = l.last.replace(now) {
            l.each.push((now - last).as_secs_f32() * 1e3);
        }
        if let Some(t) = sys::time::of_this_thread() {
            l.main.get_or_insert((t, t)).1 = t;
        }
    }
}
/// As soon as smoke and sparks take the card so many microseconds in a frame, the game's time is held (`heavy` in a list of steps; 0: never).
pub static HEAVY: AtomicU64 = AtomicU64::new(0);
pub static HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub static HOLDS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// The card was at a frame of the game's from then to then, by the steady clock.
pub fn passed(begun: u64, ended: u64) {
    if let Some(l) = NOW.lock().unwrap().as_mut() {
        let ms = |ticks: u64| ticks as f64 * 1e3 / sys::time::per_second() as f64;
        let c = &mut l.card;
        let rest = ms(begun.saturating_sub(c.3));
        // (The first one's rest isn't known, nor what stands still for long.)
        if c.3 != 0 && rest < 100.0 {
            (c.0, c.1, c.2) = (c.0 + 1, c.1 + ms(ended.saturating_sub(begun)), c.2 + rest);
        }
        c.3 = c.3.max(ended);
    }
}
/// The lap under way ends and is told, the next begins.
pub fn lap(name: &str) {
    // (Its first call takes 50 ms to learn how fast the processor counts: here, not at a frame.)
    sys::time::of_this_thread();
    let now = sys::worked().zip(sys::worked_by_all()).map(|(own, all)| (own, all, Instant::now()));
    let [draws, gathers] = [&DRAWS, &GATHERS].map(|x| x.swap(0, Relaxed) as f64 * 1e-6);
    let was = NOW.lock().unwrap().replace(Lap { from: now, each: Vec::with_capacity(4096), ..Default::default() });
    let Some(mut l) = was.filter(|w| w.each.len() > 2) else { return };
    let more = |a: Duration, b: Duration| b.saturating_sub(a).as_secs_f64();
    let (own, others) = l.from.zip(now).map_or((0.0, 0.0), |(a, b)| {
        let time = (b.2 - a.2).as_secs_f64().max(1e-3);
        (more(a.0, b.0) / time, (more(a.1, b.1) - more(a.0, b.0)).max(0.0) / time)
    });
    let n = l.each.len();
    let mean = l.each.iter().sum::<f32>() / n as f32;
    let mut at = 0.0;
    let long: Vec<String> = l.each.iter().filter_map(|t| { at += t; (*t > 12.0).then(|| format!("{t:.1} at {:.2} s", (at - t) * 1e-3)) }).take(16).collect();
    l.each.sort_by(f32::total_cmp);
    let main = l.main.map_or(0.0, |(a, b)| (b - a) * 1e3 / (n - 1) as f64);
    let (frames, work, rest, _) = l.card;
    let card = |x: f64| x / frames.max(1) as f64;
    crate::say!(
        "lap {name}: {n} frames, {mean:.2} ms each, the middle one {:.2}, a tenth under {:.2}, a hundredth over {:.2}, the longest {:.1}; the main thread at work {main:.2} ms a frame; the card at work {:.2} ms and at rest {:.2} before each; {own:.1} threads of the processor, others had {others:.1}{}; draws written down in {:.3} ms of all threads, gathered in {:.3}",
        l.each[n / 2],
        l.each[n / 10],
        l.each[n - 1 - n / 100],
        l.each[n - 1],
        card(work),
        card(rest),
        if long.is_empty() { String::new() } else { format!("; long ones {}", long.join(", ")) },
        draws / n as f64,
        gathers / n as f64
    );
}
