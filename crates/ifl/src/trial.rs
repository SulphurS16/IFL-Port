//! Two ways of doing something, by turns from one frame to the next, for tests: `trial <one step of a list> | <another>`, `trial switch small on | switch small off` say, and `trial off` at the end.
//!
//! Beside other programs whole runs differ by a tenth and more, and so do stretches of one run. Neighbouring frames don't. So of every two frames one goes each way, and the log tells what both took: the main thread's own
//! time, from one frame to the next, and how long the card was at a frame, in the middle and on the mean. Which of the two goes first is left to chance: the game does some things every other frame only, and with the ways
//! strictly by turns two that are the same came out 8 % apart. (Only for what may change from frame to frame. After another port of the author's, `crates/iss/src/trial.rs`, eec1d8f; the card's time and chance are of this
//! port alone.)
use crate::say;
use crate::script::Turn;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Instant;

struct Trial {
    names: [String; 2],
    ways: [Turn; 2],
    at: usize,
    last: Option<(f64, Instant)>,
    /// Which way the last frames went, by their number.
    of: [(u64, usize); 64],
    /// Milliseconds: the main thread's, the frame's, the card's.
    took: [[Vec<f32>; 3]; 2],
}
static TRIAL: Mutex<Option<Trial>> = Mutex::new(None);
static ON: AtomicBool = AtomicBool::new(false);

/// `None` ends one: what came out goes to the log.
pub fn set(next: Option<([String; 2], [Turn; 2])>) {
    let next = next.map(|(names, ways)| Trial { names, ways, at: 0, last: None, of: [(u64::MAX, 0); 64], took: Default::default() });
    ON.store(next.is_some(), Relaxed);
    let smoke = std::mem::replace(&mut *draw::blocks::EACH.lock(), next.is_some().then(Vec::new)).unwrap_or_default();
    let Some(mut t) = std::mem::replace(&mut *TRIAL.lock().unwrap(), next) else { return };
    say!("trial of {} frames each: {} | {}", t.took[0][1].len().min(t.took[1][1].len()), t.names[0], t.names[1]);
    for (k, what) in ["the main thread's own", "the frame", "the card at it"].into_iter().enumerate() {
        let [a, b] = [0, 1].map(|w| {
            let l = &mut t.took[w][k];
            l.sort_by(f32::total_cmp);
            // (The mean without the longest hundredth: a load or another program's doing.)
            let n = l.len() - l.len() / 100;
            [l.get(l.len() / 2).copied().unwrap_or(0.0), l[..n].iter().sum::<f32>() / n.max(1) as f32]
        });
        let than = |i: usize| if a[i] > 0.0 { (b[i] / a[i] - 1.0) * 100.0 } else { 0.0 };
        say!("  {what}: the middle one {:.3} ms | {:.3} ms, {:+.1} %; on the mean {:.3} | {:.3}, {:+.1} %", a[0], b[0], than(0), a[1], b[1], than(1));
    }
    for (way, name) in ["by the game's program", "by the port's", "by blocks of points"].into_iter().enumerate() {
        let mut l: Vec<(f32, f32)> = smoke.iter().filter(|x| x.0 as usize == way).map(|x| (x.1 + x.2, x.1)).collect();
        l.sort_by(|a, b| a.0.total_cmp(&b.0));
        if let (Some(m), Some(a)) = (l.get(l.len() / 2), l.get(l.len() / 10)) {
            say!("  smoke {name}: {:.3} ms of the card, the middle one of {}, {:.3} of it for outlines; a tenth under {:.3}", m.0, l.len(), m.1, a.0);
        }
    }
}
/// A frame is over (on the main thread); `next` is the number of the one that begins, as the card's are counted.
pub fn frame(next: u64) {
    if !ON.load(Relaxed) {
        return;
    }
    let mut t = TRIAL.lock().unwrap();
    let Some(t) = t.as_mut() else { return };
    let (own, now) = (sys::time::of_this_thread().unwrap_or(0.0), Instant::now());
    if let Some((o, n)) = t.last.replace((own, now)) {
        t.took[t.at][0].push((own - o) as f32 * 1e3);
        t.took[t.at][1].push((now - n).as_secs_f32() * 1e3);
    }
    t.at = if next % 2 == 0 {
        // (Knuth's numbers by steps of the golden section, a high bit of them.)
        ((next / 2).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 61) as usize & 1
    } else {
        t.at ^ 1
    };
    t.of[next as usize % 64] = (next, t.at);
    t.ways[t.at].go();
}
/// The card was at this frame for so long.
pub fn passed(frame: u64, ms: f64) {
    if !ON.load(Relaxed) {
        return;
    }
    if let Some(t) = TRIAL.lock().unwrap().as_mut()
        && let (n, way) = t.of[frame as usize % 64]
        && n == frame
    {
        t.took[way][2].push(ms as f32);
    }
}
