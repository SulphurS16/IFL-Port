//! What the card was busy with when the frame rate fell far below what it just was, and what the game waited for: for the log, so that a player's says what no test here shows.
//!
//! As long as the rate holds only each frame's length is looked at. Once it has stayed under three quarters of what it was for a good number of frames, the card notes for a few of them when it was through with each pass and
//! run (`draw::Card::parted`), then for a few more the same of everything the dearest passes drew with. Some lines tell of it: those parts, how long the card had nothing to do before the next frame, what the game's main thread
//! worked and waited, how fast the card runs and whether other programs use it. Once the rate is back the same again, to compare.
//!
//! (After another port of the author's, `crates/iss/src/slowed.rs`, eec1d8f and a613a76, 2027-01-01, where a player's card took twice as long in one fight as it should have and their log only said that somebody waited.)

use crate::{display, packages, say};
use draw::{Card, Parts};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// The last so many frames are looked at together, against the middle of so many before them.
const NOW: usize = 16;
const USUAL: usize = 240;
/// The rate has fallen: to less than so much of the usual one. It is back: at more than so much of it, for so many frames.
const FELL: f32 = 0.74;
const BACK: f32 = 0.9;
const STAYS: u32 = 40;
/// Shorter frames than this aren't told of (ms), unless they take so many times as long as they did: without a limit a fast card's rate goes up and down by half with the view alone.
const FAST: f32 = 8.5;
const TIMES: f32 = 2.0;
/// Slow for so long: that is what is usual here.
const LONG: Duration = Duration::from_secs(20);
/// From one time to the next, longer after every few of them, and so many times in all. One that is worse than all before it is told of in any case.
const APART: Duration = Duration::from_secs(8);
const FEW: u32 = 8;
const MOST: u32 = 40;
/// Frames whose parts are timed, and those behind them whose dearest passes are told apart by what they draw with; so many passes.
const TIMED: usize = 5;
const APART_BY: usize = 3;
const PASSES: usize = 3;

struct Watch {
    now: VecDeque<f32>,
    before: VecDeque<f32>,
    usual: f32,
    frames: u32,
    /// Since when it has been slow, what was usual then, whether it was told, for how many frames the rate has been back.
    slow: Option<(Instant, f32, bool, u32)>,
    told: u32,
    last: Option<Instant>,
    /// So many times as long as before the frames were at the worst of those told.
    worst: f32,
}
static WATCH: Mutex<Watch> = Mutex::new(Watch { now: VecDeque::new(), before: VecDeque::new(), usual: 0.0, frames: 0, slow: None, told: 0, last: None, worst: 0.0 });
/// Whether anything is told at all (`slowed off` in a list of steps).
static ON: AtomicBool = AtomicBool::new(true);
/// Somebody is at it. The main thread's own work meanwhile, as of its last frame and the first one (microseconds; 0: none yet), and how many frames lay between.
static RUNS: AtomicBool = AtomicBool::new(false);
static OWN: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static FRAMES: AtomicU32 = AtomicU32::new(0);

/// A frame of the game's is over, on its main thread.
pub fn frame(length: Duration) {
    if RUNS.load(Relaxed) {
        let us = (sys::time::of_this_thread().unwrap_or(0.0) * 1e6) as u64;
        OWN[0].store(us, Relaxed);
        if OWN[1].load(Relaxed) == 0 {
            OWN[1].store(us, Relaxed);
        } else {
            FRAMES.fetch_add(1, Relaxed);
        }
    }
    if !ON.load(Relaxed) {
        return;
    }
    let mut w = WATCH.lock().unwrap();
    let w = &mut *w;
    // (While something is loaded nobody plays.)
    if display::loads() || packages::HOLDS.load(Relaxed) {
        (w.now.clear(), w.before.clear());
        (w.usual, w.slow) = (0.0, None);
        return;
    }
    w.now.push_back(length.as_secs_f32() * 1e3);
    if w.now.len() > NOW {
        let old = w.now.pop_front().unwrap();
        if w.slow.is_none() {
            w.before.push_back(old);
            if w.before.len() > USUAL {
                w.before.pop_front();
            }
        }
    }
    w.frames = w.frames.wrapping_add(1);
    if w.frames.is_multiple_of(16) && w.before.len() >= USUAL / 2 && w.slow.is_none() {
        let mut l: Vec<f32> = w.before.iter().copied().collect();
        l.sort_by(f32::total_cmp);
        w.usual = l[l.len() / 2];
    }
    if w.now.len() < NOW || w.usual == 0.0 {
        return;
    }
    let is = without_the_longest(&w.now);
    let times = is / w.usual;
    let since = |long: Duration| w.last.is_none_or(|l| l.elapsed() >= long);
    let free = since(APART) && (w.told < MOST && since(APART * (1 + w.told / FEW)) || times > w.worst * 1.1);
    let step = display::step_of().map_or(0.0, |s| s.as_secs_f32() * 1e3);
    match &mut w.slow {
        None if times > 1.0 / FELL && (is > FAST || times > TIMES) && is > step * 1.12 => {
            let told = free && begin(Why::Fell, w.usual, is);
            if told {
                (w.told, w.last, w.worst) = (w.told + 1, Some(Instant::now()), w.worst.max(times));
            }
            w.slow = Some((Instant::now(), w.usual, told, 0));
        }
        None => {}
        Some((since, was, told, back)) => {
            *back = if is < *was / BACK { *back + 1 } else { 0 };
            if *back >= STAYS {
                if *told {
                    begin(Why::Back, *was, is);
                }
                w.slow = None;
            } else if since.elapsed() > LONG {
                (w.slow, w.usual) = (None, 0.0);
                w.before.clear();
            }
        }
    }
}
/// The mean without the two longest: one long frame is no lower rate, and `hitches` tells of those.
fn without_the_longest(l: &VecDeque<f32>) -> f32 {
    let (mut all, mut long) = (0.0, [0.0f32; 2]);
    for t in l {
        all += t;
        if *t > long[0] {
            long = [*t, long[0]];
        } else if *t > long[1] {
            long[1] = *t;
        }
    }
    (all - long[0] - long[1]) / (l.len().max(3) - 2) as f32
}
/// `slowed off|on|now` in a list of steps.
pub fn set(word: &str) -> Result<(), String> {
    match word {
        "now" => drop(begin(Why::Asked, 0.0, 0.0)),
        "off" | "on" => ON.store(word == "on", Relaxed),
        _ => return Err("slowed off, on or now".into()),
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
enum Why {
    Fell,
    Back,
    Asked,
}
/// Looks at the next frames on a thread of its own. `was`, `is`: a frame's length before and now (ms). False: somebody is at it, or the card notes other times.
fn begin(why: Why, was: f32, is: f32) -> bool {
    let Some(k) = draw::card().filter(|k| !k.trail.load(Relaxed)) else { return false };
    if RUNS.swap(true, Relaxed) {
        return false;
    }
    OWN.iter().for_each(|o| o.store(0, Relaxed));
    FRAMES.store(0, Relaxed);
    let r = std::thread::Builder::new().name("slowed".into()).spawn(move || {
        let l = look(k, why, was, is);
        k.parted.store(0, Relaxed);
        RUNS.store(false, Relaxed);
        l.iter().flatten().for_each(|l| say!("{l}"));
    });
    if r.is_err() {
        RUNS.store(false, Relaxed);
    }
    r.is_ok()
}
/// The next `n` frames by their parts. None: they don't come.
fn timed(k: &'static Card, n: usize, how: u8) -> Option<Vec<Parts>> {
    k.parts.lock().clear();
    k.parted.store(how, Relaxed);
    let from = Instant::now();
    while k.parts.lock().len() < n {
        if from.elapsed() > Duration::from_secs(4) {
            k.parted.store(0, Relaxed);
            return None;
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    k.parted.store(0, Relaxed);
    Some(std::mem::take(&mut *k.parts.lock()))
}

static CARD: LazyLock<Option<sys::card::Card>> = LazyLock::new(|| sys::card::Card::open(draw::card()?.g.caps.number?));

/// Milliseconds a frame by what it was, and how many of that, the largest first.
fn by_name(l: &[Parts]) -> Vec<(f64, f64, String)> {
    let mut all: HashMap<&str, (f64, f64)> = HashMap::new();
    for (ms, name) in l.iter().flat_map(|p| &p.each) {
        let x = all.entry(name).or_default();
        *x = (x.0 + ms, x.1 + 1.0);
    }
    let n = l.len().max(1) as f64;
    let mut l: Vec<_> = all.into_iter().map(|(name, (ms, times))| (ms / n, times / n, name.to_string())).collect();
    l.sort_by(|a, b| b.0.total_cmp(&a.0));
    l
}
/// Takes the next frames apart: the lines about them.
fn look(k: &'static Card, why: Why, was: f32, is: f32) -> Option<Vec<String>> {
    let engines = CARD.as_ref().map(|c| (c.engines(), Instant::now()));
    let (from, waits) = (Instant::now(), display::waits());
    let l = timed(k, TIMED, 1)?;
    // (Until here nothing but the times was asked for.)
    let (long, waited, frames) = (from.elapsed(), display::waits(), FRAMES.load(Relaxed).max(1) as f64);
    let own = OWN[0].load(Relaxed).saturating_sub(OWN[1].load(Relaxed)) as f64 / 1e3 / frames;
    let itself = CARD.as_ref().zip(engines).map(|(c, e)| card_itself(c, e));
    let ms = |ticks: u64| ticks as f64 * k.g.caps.timestamps_ns / 1e6;
    let at = l.iter().map(|p| ms(p.ended.saturating_sub(p.begun))).sum::<f64>() / l.len() as f64;
    let rest = l.iter().zip(l.iter().skip(1)).map(|(a, b)| ms(b.begun.saturating_sub(a.ended))).sum::<f64>() / (l.len().max(2) - 1) as f64;
    let parts = by_name(&l);

    // The dearest passes once more, by what they draw with.
    let dear: Vec<&str> = parts.iter().filter(|x| x.0 > 0.06 * at && x.2.starts_with("pass ")).map(|x| &*x.2).take(PASSES).collect();
    let mut drawn = Vec::new();
    if why != Why::Back && !dear.is_empty() {
        *k.split.lock() = dear.iter().map(|d| d.to_string()).collect();
        drawn = timed(k, APART_BY, 2).map_or(Vec::new(), |l| by_name(&l));
    }

    let mut out = Vec::new();
    let rate = |ms: f32| 1e3 / ms.max(0.01);
    let ((w, h), (x, y)) = display::sizes();
    let how = if (w, h) == (x, y) { format!("{w}x{h}") } else { format!("{w}x{h}, drawn at {x}x{y}") };
    out.push(match why {
        Why::Fell => format!("the rate fell from {:.0} to {:.0} frames a second ({how})", rate(was), rate(is)),
        Why::Back => format!("the rate is back at {:.0} frames a second ({how})", rate(is)),
        Why::Asked => format!("frames taken apart ({how})"),
    });
    out.push(format!("  the card: {at:.2} ms at each frame, and {rest:.2} without one before the next"));
    for (t, n, name) in parts.iter().filter(|x| x.0 > 0.02 * at && x.0 > 0.1).take(if why == Why::Back { 4 } else { 8 }) {
        out.push(format!("    {t:.2} ms {}{name}", if *n > 1.5 { format!("{n:.0} times ") } else { String::new() }));
        for (t, n, with) in drawn.iter().filter_map(|(t, n, name2)| name2.split_once('|').filter(|x| x.0 == name).map(|x| (*t, *n, x.1))).filter(|x| x.0 > 0.04 * at.min(4.0)).take(4) {
            out.push(format!("        {t:.2} ms {}{with}", if n > 1.5 { format!("{n:.0} times ") } else { String::new() }));
        }
    }
    let each = long.as_secs_f64() * 1e3 / frames;
    let w = |a: u64, b: u64| b.saturating_sub(a) as f64 / 1e3 / frames;
    out.push(format!(
        "  each frame took {each:.2} ms: the game's main thread worked for {own:.2} and waited {:.2} for the card, the display or a limit, {:.2} of them for the card's last frames",
        w(waits.0, waited.0),
        w(waits.1, waited.1)
    ));
    out.extend(itself);
    Some(out)
}
/// How the card runs, and what of it everybody has had since then.
fn card_itself(c: &sys::card::Card, (before, since): (Vec<sys::card::Engine>, Instant)) -> String {
    use sys::card::Kind;
    let (l, all) = (c.engines(), since.elapsed().as_secs_f64() * 1e7);
    let part = |k: Kind, own: bool| {
        let of = |e: &sys::card::Engine| if own { e.own } else { e.all };
        l.iter().zip(&before).filter(|x| x.0.kind == k).map(|(a, b)| of(a).saturating_sub(of(b)) as f64 / all * 100.0).sum::<f64>()
    };
    let s = c.state();
    let draws = (part(Kind::Draws, true), part(Kind::Draws, false));
    let others: Vec<String> = [(Kind::Calculates, "calculating"), (Kind::Copies, "copying"), (Kind::Packs, "recording"), (Kind::Unpacks, "playing films")]
        .into_iter()
        .map(|(k, what)| (part(k, false), what))
        .filter(|x| x.0 >= 1.0)
        .map(|(p, what)| format!(", {p:.0} % {what}"))
        .collect();
    format!(
        "  the card itself: {} of {} MHz, its memory {} of {}, {:.0} degrees, {:.0} % of its power; {:.0} % busy drawing, {:.0} of them for other programs{}{}",
        s.clock[0],
        s.clock[1],
        s.memory[0],
        s.memory[1],
        s.warm,
        s.power * 100.0,
        draws.1,
        (draws.1 - draws.0).max(0.0),
        others.concat(),
        match s.orders_itself {
            Some(true) => "; it puts its work in order itself",
            Some(false) => "; the system puts its work in order",
            None => "",
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_long_frame_is_no_lower_rate() {
        let mut l: VecDeque<f32> = std::iter::repeat_n(5.0, NOW).collect();
        assert!((without_the_longest(&l) - 5.0).abs() < 1e-4);
        (l[3], l[9]) = (80.0, 40.0);
        assert!((without_the_longest(&l) - 5.0).abs() < 1e-4);
        l.iter_mut().for_each(|t| *t = 9.0);
        assert!((without_the_longest(&l) - 9.0).abs() < 1e-4);
    }
    #[test]
    fn parts_by_their_names() {
        let p = |each: &[(f64, &str)]| Parts { frame: 0, begun: 0, ended: 0, each: each.iter().map(|(t, n)| (*t, n.to_string())).collect() };
        let l = by_name(&[p(&[(1.0, "pass a"), (0.5, "run b"), (2.0, "pass a")]), p(&[(3.0, "pass a"), (0.5, "run b")])]);
        assert_eq!(l, [(3.0, 1.5, "pass a".to_string()), (0.5, 1.0, "run b".to_string())]);
    }
}
