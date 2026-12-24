//! What of the card's block has memory on the processor's side.
//!
//! The block is 3,392 MB of addresses. The game divides it by itself (`memory.rs`): 2 GB of it are places for the parts of packages (slots, all taken once at the start), 174 MB the cubes
//! of the surroundings, which it copies there one by one. On the PS4 that was the memory the card worked with. Here the card has its own: textures as images, everything else in a map
//! of its own with the same distances (`draw::space`). So the processor's side is only what files are read into on their way there, and it needs memory only where something lies that
//! isn't on the card yet, or may be asked for again:
//!
//! - a piece the game takes has it as long as the game keeps it, but for the slots and the cubes,
//! - a part of a package in a slot from when the game gives it that place until it gives the place back (`lies`, `left`),
//! - the pixels of a texture only until they are on the card (`sent`): their pages hold nothing any more then, but may still be read (as zeroes), as nobody knows every corner of the game,
//! - of the cubes what was just copied there, until it is on the card (`needed`).
//!
//! Until 2026-12-24 the whole block was asked of the system at the start. It promises what may be touched, used or not, and a PC with several large programs runs out of promises with memory to
//! spare. (The thought: another port of the author's, `graphics/behind.rs`; that pixels aren't needed twice: his another port.)

use std::collections::BTreeMap;
use std::sync::{Mutex, RwLock};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use sys::{Access, memory};

/// Memory is given and taken in steps of this.
pub const PAGE: usize = draw::space::PAGE;

#[derive(Default)]
struct Side {
    from: usize,
    /// How many things lie on each page.
    users: Vec<u16>,
    /// Pages whose pixels are on the card: nothing stands there any more.
    empty: Vec<bool>,
}
static SIDE: Mutex<Side> = Mutex::new(Side { from: 0, users: Vec::new(), empty: Vec::new() });
/// The parts of packages that have a place in a slot: from, to.
static PARTS: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());
/// Where the pixels of packages' textures lie: from, to; only such as take whole pages.
static PIXELS: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());
/// Held while somebody reads there, wholly by who takes memory away.
static READS: RwLock<()> = RwLock::new(());
/// Pages emptied so far, and how often somebody asked for pixels that were gone.
static EMPTIED: AtomicU64 = AtomicU64::new(0);
pub static MISSED: AtomicU64 = AtomicU64::new(0);

impl Side {
    fn page(&self, at: usize) -> usize {
        (at - self.from) / PAGE
    }
    /// Runs of pages for which `f` says so, as addresses.
    fn runs(&mut self, from: usize, to: usize, mut f: impl FnMut(&mut u16, &mut bool) -> bool) -> Vec<(usize, usize)> {
        if from < self.from || to <= from || self.users.is_empty() {
            return Vec::new();
        }
        let (a, b) = (self.page(from), (to - self.from).div_ceil(PAGE).min(self.users.len()));
        let mut l: Vec<(usize, usize)> = Vec::new();
        for i in a..b {
            if f(&mut self.users[i], &mut self.empty[i]) {
                let at = self.from + i * PAGE;
                match l.last_mut() {
                    Some(r) if r.1 == at => r.1 += PAGE,
                    _ => l.push((at, at + PAGE)),
                }
            }
        }
        l
    }
}

/// The block lies here, without memory so far.
pub fn start(from: usize, size: usize) {
    let n = size.div_ceil(PAGE);
    *SIDE.lock().unwrap() = Side { from, users: vec![0; n], empty: vec![false; n] };
}
/// Something of the game's lies there from now on.
pub fn lies(from: usize, to: usize) {
    let mut s = SIDE.lock().unwrap();
    let new = s.runs(from, to, |n, empty| {
        *n = n.saturating_add(1);
        // (What was given back stands empty until something is read there: the page itself is still there.)
        std::mem::take(empty);
        *n == 1
    });
    for (a, b) in new {
        if !memory::fill(a, b - a, Access::Write) {
            // (The system may still be making its page file larger.)
            let there = (0..100).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                memory::fill(a, b - a, Access::Write)
            });
            if !there {
                crate::stop(config::exit::NO_MEMORY, Err("the PC has no memory left"));
            }
        }
    }
}
/// It doesn't any more, and nobody reads there.
pub fn left(from: usize, to: usize) {
    let mut s = SIDE.lock().unwrap();
    let gone = s.runs(from, to, |n, empty| {
        *n = n.saturating_sub(1);
        if *n == 0 {
            *empty = false;
        }
        *n == 0
    });
    drop(s);
    let _reads = READS.write().unwrap();
    gone.into_iter().for_each(|(a, b)| _ = memory::empty(a, b - a));
}

/// A part of a package has got its place.
pub fn part(at: usize, size: usize) {
    if size == 0 || !inside(at) {
        return;
    }
    // (None should be left there.)
    if PARTS.lock().unwrap().contains_key(&at) {
        part_gone(at, 0);
    }
    lies(at, at + size);
    PARTS.lock().unwrap().insert(at, at + size);
}
/// The game gives a part's place back; the card is through with it. `slot`: how long the place is, where it is longer than what lay there.
pub fn part_gone(at: usize, slot: usize) {
    let Some(to) = PARTS.lock().unwrap().remove(&at) else { return };
    // (Nobody of ours reads there when this is through.)
    if let Some(k) = draw::card() {
        k.left(at, to.max(at + slot));
    }
    {
        let mut p = PIXELS.lock().unwrap();
        let old: Vec<usize> = p.range(at..to).map(|x| *x.0).collect();
        old.iter().for_each(|a| _ = p.remove(a));
    }
    left(at, to);
}
fn inside(at: usize) -> bool {
    let s = SIDE.lock().unwrap();
    at >= s.from && at < s.from + s.users.len() * PAGE
}
/// A texture of a package just loaded: where its pixels lie.
pub fn pixels(from: usize, to: usize) {
    if to - from >= PAGE && inside(from) {
        let mut p = PIXELS.lock().unwrap();
        let e = p.entry(from).or_insert(to);
        *e = (*e).max(to);
    }
}

/// What is made ready for the card together where something in a slot is first read as a buffer: all of the part that lies between the pixels around it; behind a part (where the card
/// itself unpacks meshes) and among pixels just the page. `slot`: the whole of it.
pub fn unit(at: usize, slot: (usize, usize)) -> (usize, usize) {
    let page = at & !(PAGE - 1);
    let alone = (page, page + PAGE);
    let part = PARTS.lock().unwrap().range(..=at).next_back().map(|p| (*p.0, *p.1)).filter(|p| at < p.1);
    let Some((from, to)) = part else { return alone };
    let p = PIXELS.lock().unwrap();
    let from = match p.range(..=at).next_back() {
        Some((_, b)) if *b > at => return alone,
        Some((_, b)) => from.max(*b),
        None => from,
    };
    let to = p.range(at..).next().map_or(to, |n| to.min(*n.0));
    (from & !(PAGE - 1), to.next_multiple_of(PAGE).min(slot.1))
}
/// Those stretches of the block where something stands on the processor's side.
pub fn there(from: usize, to: usize, f: &mut dyn FnMut(usize, usize)) {
    if !inside(from) {
        return f(from, to);
    }
    let _reads = READS.read().unwrap();
    let l = SIDE.lock().unwrap().runs(from, to, |n, empty| *n > 0 && !*empty);
    l.into_iter().for_each(|(a, b)| f(a.max(from), b.min(to)));
}
/// The card has the pixels that lie there: whole pages of them stand empty from now on.
pub fn sent(from: usize, to: usize) {
    let (a, b) = (from.next_multiple_of(PAGE), to & !(PAGE - 1));
    // (Only what a package brought, or was copied among the cubes: another piece may be the game's to write to.)
    if b <= a || !(PARTS.lock().unwrap().range(..=a).next_back().is_some_and(|p| b <= *p.1) || GATHERED.lock().unwrap().is_some_and(|g| a >= g.0 && b <= g.1)) {
        return;
    }
    let _reads = READS.write().unwrap();
    let l = SIDE.lock().unwrap().runs(a, b, |n, empty| *n > 0 && !std::mem::replace(empty, true));
    for (a, b) in l {
        EMPTIED.fetch_add(((b - a) / PAGE) as u64, Relaxed);
        memory::forget(a, b - a);
    }
}
/// Something was read, or is about to be written, there: it stands there again.
pub fn stands(from: usize, to: usize) {
    if inside(from) {
        SIDE.lock().unwrap().runs(from, to, |_, empty| std::mem::take(empty));
    }
}

/// The piece the game copies the cubes of the surroundings into, one by one.
static GATHERED: Mutex<Option<(usize, usize)>> = Mutex::new(None);
pub fn gathers(from: usize, to: usize) {
    *GATHERED.lock().unwrap() = Some((from, to));
}
/// The processor is about to write there: only what of the cubes was copied has memory.
pub fn needed(from: usize, to: usize) {
    if GATHERED.lock().unwrap().is_some_and(|g| from >= g.0 && to <= g.1) {
        let mut s = SIDE.lock().unwrap();
        let new = s.runs(from, to, |n, empty| {
            std::mem::take(empty);
            std::mem::replace(n, 1) == 0
        });
        drop(s);
        new.into_iter().for_each(|(a, b)| _ = memory::fill(a, b - a, Access::Write));
    } else {
        stands(from, to);
    }
}

/// For the log.
pub fn told() -> String {
    let s = SIDE.lock().unwrap();
    let mb = |n: usize| n * PAGE >> 20;
    let (lies, empty) = (s.users.iter().filter(|n| **n > 0).count(), s.empty.iter().filter(|e| **e).count());
    drop(s);
    let (parts, pixels) = (PARTS.lock().unwrap().len(), PIXELS.lock().unwrap().iter().map(|p| p.1 - p.0).sum::<usize>());
    format!("the processor's side of the card's block: {} MB, of which {} MB stand empty ({parts} parts of packages, {} MB of pixels in them); {} MB emptied so far, asked for again {} times", mb(lies), mb(empty), pixels >> 20, mb(EMPTIED.load(Relaxed) as usize), MISSED.load(Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_have_as_many_users_as_lie_there() {
        let mut s = Side { from: 10 * PAGE, users: vec![0; 8], empty: vec![false; 8] };
        let more = |n: &mut u16, _: &mut bool| { *n += 1; *n == 1 };
        let less = |n: &mut u16, _: &mut bool| { *n -= 1; *n == 0 };
        assert_eq!(s.runs(10 * PAGE + 5, 12 * PAGE + 1, more), [(10 * PAGE, 13 * PAGE)]);
        // (Its neighbour shares a page with it.)
        assert_eq!(s.runs(12 * PAGE + 1, 14 * PAGE, more), [(13 * PAGE, 14 * PAGE)]);
        assert_eq!(s.runs(10 * PAGE + 5, 12 * PAGE + 1, less), [(10 * PAGE, 12 * PAGE)]);
        assert_eq!(s.runs(12 * PAGE + 1, 14 * PAGE, less), [(12 * PAGE, 14 * PAGE)]);
        assert_eq!(s.runs(16 * PAGE, 30 * PAGE, more), [(16 * PAGE, 18 * PAGE)]);
    }
    #[test]
    fn what_goes_to_the_card_lies_between_the_pixels() {
        // (Far from where the program has its block.)
        let at = 0x7000_0000_0000usize;
        PARTS.lock().unwrap().insert(at, at + 40 * PAGE + 100);
        PIXELS.lock().unwrap().extend([(at + 4 * PAGE + 50, at + 9 * PAGE), (at + 20 * PAGE, at + 30 * PAGE + 7)]);
        let slot = (at, at + 64 * PAGE);
        assert_eq!(unit(at + 10, slot), (at, at + 5 * PAGE));
        assert_eq!(unit(at + 10 * PAGE, slot), (at + 9 * PAGE, at + 20 * PAGE));
        assert_eq!(unit(at + 35 * PAGE, slot), (at + 30 * PAGE, at + 41 * PAGE));
        // Among pixels, and behind the part.
        assert_eq!(unit(at + 25 * PAGE + 3, slot), (at + 25 * PAGE, at + 26 * PAGE));
        assert_eq!(unit(at + 50 * PAGE + 3, slot), (at + 50 * PAGE, at + 51 * PAGE));
        PARTS.lock().unwrap().remove(&at);
    }
}
