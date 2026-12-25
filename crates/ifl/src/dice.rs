//! For test runs: who throws the game's dice (0x6f3e20, asked at 223 places), and how often. What is left to chance once a frame happens more often the more frames there are: lamps that
//! flicker, sparks, people's whims. `dice on` in a list of steps begins to count, `dice <name>` writes what came together since into `<name>.txt`, `dice off` ends it: how often, by whom (the
//! game's offsets, the innermost first). Two such files, from two pretended rates, side by side: `tools/chance.py`.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static ON: AtomicBool = AtomicBool::new(false);
#[derive(Default)]
struct Seen {
    by: HashMap<[u32; 3], u64>,
    /// The game's clock and the frame when it began.
    since: (i32, u64),
}
static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

host::ours! {
    throw(also): 0x6f3e20, fn(usize) -> u32, throw;
}
host::for_game! {
    fn throw(o: usize) -> u32 {
        if ON.load(Relaxed) {
            note();
        }
        own::throw()(o)
    }
}
#[inline(never)]
fn note() {
    let base = host::at(0) as u64;
    let mut by = [0; 3];
    let there = sys::fault::way(12).into_iter().filter(|a| (base..base + 0xa0_0000).contains(a));
    by.iter_mut().zip(there).for_each(|(b, a)| *b = (a - base) as u32);
    if let Some(s) = SEEN.lock().unwrap().as_mut() {
        *s.by.entry(by).or_default() += 1;
    }
}
fn now() -> (i32, u64) {
    // SAFETY: the game's clock.
    (unsafe { *(host::at(0xf297a4) as *const i32) }, crate::display::frames())
}
/// `dice on|off|<name>`.
pub fn step(word: &str) -> Result<(), String> {
    match word {
        "on" => {
            *SEEN.lock().unwrap() = Some(Seen { since: now(), ..Default::default() });
            ON.store(true, Relaxed);
        }
        "off" => ON.store(false, Relaxed),
        name => {
            let now = now();
            let s = SEEN.lock().unwrap().replace(Seen { since: now, ..Default::default() }).ok_or("dice on first")?;
            let mut l: Vec<_> = s.by.into_iter().collect();
            l.sort_by_key(|x| std::cmp::Reverse(x.1));
            let mut out = format!("{:.3} s, {} frames\n", now.0.wrapping_sub(s.since.0) as f32 / 1440.0, now.1 - s.since.1);
            for (by, n) in l {
                out += &format!("{n} {:x} {:x} {:x}\n", by[0], by[1], by[2]);
            }
            std::fs::write(crate::places::own().join(format!("{name}.txt")), out).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
