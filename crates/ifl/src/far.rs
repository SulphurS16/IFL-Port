//! Who of the game's copies out of the card's own memory, which the processor reads at a crawl (`clib::text::far`). `IFL_FETCHES=1`: the log names them with every row of frames.

use std::collections::HashMap;
use std::sync::Mutex;

/// By the two calls that led there: how often, how many bytes, since last told.
static WHO: Mutex<Option<HashMap<[u64; 2], [u64; 2]>>> = Mutex::new(None);

/// The renderer is there.
pub fn start(k: &draw::Card) {
    let Some((from, len)) = k.far else { return };
    clib::text::far(from, len);
    if std::env::var_os("IFL_FETCHES").is_some() {
        *WHO.lock().unwrap() = Some(HashMap::new());
        let _ = clib::text::HEARS.set(hears);
    }
}
fn hears(_from: usize, n: usize) {
    let here = 0u8;
    let l = crate::report::callers(&raw const here as u64, 2);
    if let Some(w) = WHO.lock().unwrap().as_mut() {
        let one = w.entry([l.first().copied().unwrap_or(0), l.get(1).copied().unwrap_or(0)]).or_default();
        *one = [one[0] + 1, one[1] + n as u64];
    }
}
/// For the log, of so many frames.
pub fn tell(of: u64) {
    let [n, bytes] = clib::text::fetched();
    if n == 0 {
        return;
    }
    crate::say!("  the game copied {:.1} KB a frame out of the card's own memory, {:.1} times", bytes as f64 / 1024.0 / of as f64, n as f64 / of as f64);
    if let Some(w) = WHO.lock().unwrap().as_mut() {
        let mut l: Vec<_> = w.drain().collect();
        l.sort_by_key(|x| std::cmp::Reverse(x.1[1]));
        for ([a, b], [n, bytes]) in l.into_iter().take(8) {
            crate::say!("    by the code before {a:x} (from {b:x}): {n} times, {:.1} KB", bytes as f64 / 1024.0);
        }
    }
}
