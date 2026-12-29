//! Frames of play that took much longer than those around them, each with what was waited for in it: for the log, so that one says what held the picture up, a player's as well as a test's.
//!
//! Not while a load holds the game: nobody sees anything of that. (From another port of the author's, `crates/iss/src/hitches.rs`, 41b49cc.)

use crate::{display, packages, say};
use std::collections::VecDeque;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Longer than this (milliseconds), and so many times as long as the middle of the last ones. (`IFL_LONG`, for tests: another number.)
static LONG: LazyLock<f32> = LazyLock::new(|| std::env::var("IFL_LONG").ok().and_then(|v| v.parse().ok()).unwrap_or(18.0));
const TIMES: f32 = 2.2;
/// So many are told one by one.
const MOST: u32 = 400;

/// For tests (`IFL_TIMES=1`): when each frame of the game's was done and how long it had taken, and when each picture came to the window (`times.txt` in the run's folder: `f <s> <ms>`, `p <s> <which>`:
/// 0 a frame, 1 and so on one between two). `tools/stutters.py` reads it.
static TIMES_OF: LazyLock<Option<Mutex<(String, Option<std::fs::File>)>>> = LazyLock::new(|| {
    let f = std::env::var("IFL_TIMES").is_ok_and(|v| v == "1").then(|| std::fs::File::create(crate::places::own().join("times.txt")).ok())?;
    Some(Mutex::new((String::new(), f)))
});
fn write(line: std::fmt::Arguments) {
    use std::io::Write as _;
    if let Some(t) = &*TIMES_OF {
        let mut t = t.lock().unwrap();
        let (text, file) = &mut *t;
        let _ = std::fmt::Write::write_fmt(text, line);
        if text.len() > 1 << 16 {
            file.as_mut().map(|f| f.write_all(text.as_bytes()));
            text.clear();
        }
    }
}
/// What is still unwritten of it, before the program ends.
pub fn finish() {
    use std::io::Write as _;
    if let Some(t) = &*TIMES_OF {
        let mut t = t.lock().unwrap();
        let (text, file) = &mut *t;
        file.as_mut().map(|f| f.write_all(text.as_bytes()));
        text.clear();
    }
}
/// A picture came to the window: a frame (0) or the so manieth between two.
pub fn picture(at: Instant, which: u32) {
    if TIMES_OF.is_some() {
        // (It may be planned for a moment still to come.)
        let (now, s) = (Instant::now(), crate::log::seconds());
        write(format_args!("p {:.5} {which}\n", s + at.saturating_duration_since(now).as_secs_f64() - now.saturating_duration_since(at).as_secs_f64()));
    }
}

/// What was waited for by now, in microseconds since the start: finished programs, how many of these, the display, a limit and the card, how often the driver was asked for memory and given it back.
type Waited = [u64; 4];
fn waited() -> Waited {
    let (us, n) = draw::card().map_or((0, 0), |k| (k.programs.waited_all.1.load(Relaxed), k.programs.waited_all.0.load(Relaxed) as u64));
    [us, n, display::waits().0, gpu::blocks_asked().iter().sum()]
}
struct Seen {
    before: Waited,
    lengths: VecDeque<f32>,
    told: u32,
    /// Since the log's last line: how many, the milliseconds they took more than the others.
    since: (u32, f32),
    /// The last two times it was looked who had the processor (`sys::cores::worked`).
    looked: [Option<(Instant, u64, u64)>; 2],
}
static SEEN: Mutex<Seen> = Mutex::new(Seen { before: [0; 4], lengths: VecDeque::new(), told: 0, since: (0, 0.0), looked: [None; 2] });
/// How many threads' worth of the processor other programs had since the last look but one, a fifth of a second and more. (None: it can't be told.)
fn others(looked: &[Option<(Instant, u64, u64)>; 2]) -> Option<f64> {
    let ((t, all, own), now) = (looked[0]?, sys::cores::worked()?);
    let us = t.elapsed().as_micros().max(1) as f64;
    Some(((now.0.saturating_sub(all)) as f64 - (now.1.saturating_sub(own)) as f64).max(0.0) / us)
}

/// The middle of the last frames' lengths.
fn middle(l: &VecDeque<f32>) -> f32 {
    let mut l: Vec<f32> = l.iter().copied().collect();
    l.sort_by(f32::total_cmp);
    l.get(l.len() / 2).copied().unwrap_or(0.0)
}
/// A frame of the game's is over, on its main thread.
pub fn frame(length: Duration) {
    let holds = packages::HOLDS.load(Relaxed);
    if TIMES_OF.is_some() {
        write(format_args!("f {:.5} {:.3}{}\n", crate::log::seconds(), length.as_secs_f64() * 1e3, if holds { " held" } else { "" }));
    }
    let now = waited();
    let mut s = SEEN.lock().unwrap();
    let s = &mut *s;
    let before = std::mem::replace(&mut s.before, now);
    if holds {
        s.lengths.clear();
        return;
    }
    if s.looked[1].is_none_or(|l| l.0.elapsed() > Duration::from_millis(200)) {
        s.looked = [s.looked[1], sys::cores::worked().map(|(all, own)| (Instant::now(), all, own))];
    }
    let ms = length.as_secs_f32() * 1e3;
    let usual = middle(&s.lengths);
    let long = s.lengths.len() >= 12 && ms > *LONG && ms > TIMES * usual;
    s.lengths.push_back(ms);
    if s.lengths.len() > 24 {
        s.lengths.pop_front();
    }
    if !long {
        return;
    }
    (s.since.0, s.since.1) = (s.since.0 + 1, s.since.1 + ms - usual);
    s.told += 1;
    if s.told <= MOST {
        let [programs, many, held, asked] = std::array::from_fn(|i| now[i].saturating_sub(before[i]));
        let of = |us: u64| us as f64 / 1e3;
        say!("a frame of {ms:.0} ms among frames of {usual:.1}: waited {:.1} ms for {many} finished programs (all threads together), {:.1} for the display, a limit or the card; the driver was asked for memory or given it back {asked} times{}", of(programs), of(held), others(&s.looked).map_or(String::new(), |n| format!("; other programs had {n:.1} of the processor's threads")));
    }
}
/// For the log, since this was last asked.
pub fn told() -> String {
    let (n, ms) = std::mem::take(&mut SEEN.lock().unwrap().since);
    if n == 0 { String::new() } else { format!("; {n} frames much longer than the others, {ms:.0} ms in all") }
}
