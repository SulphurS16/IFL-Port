//! For development: what the card reads where the game has it, and when the game writes there again (`ahead <frames>` in a list of steps). A frame's work may begin while the card is still at
//! the frame before the last only if nothing that one reads is written over by then.

use crate::say;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};

/// So many frames are still looked at.
pub static LEFT: AtomicU32 = AtomicU32::new(0);
struct Kept {
    frame: u64,
    all: BTreeMap<(usize, usize, u8), Vec<u8>>,
}
static KEPT: Mutex<Vec<Kept>> = Mutex::new(Vec::new());
/// What was found: at which point, by how many frames the reader was before, what is read there, in whose memory; how often, how many bytes, the first place.
#[allow(clippy::type_complexity)]
static FOUND: Mutex<BTreeMap<(&'static str, u64, u8, &'static str), (u32, usize, BTreeMap<(usize, usize), u32>)>> = Mutex::new(BTreeMap::new());
static LOOKED: AtomicUsize = AtomicUsize::new(0);

fn now(at: usize, n: usize) -> Vec<u8> {
    // SAFETY: the game's memory, which a draw of its own names.
    unsafe { std::slice::from_raw_parts(at as *const u8, n) }.to_vec()
}
/// Whose memory a place lies in.
fn whose(at: usize) -> &'static str {
    let d = host::at(0x11362d0);
    for (i, (p, size, _)) in crate::display::parts().into_iter().enumerate() {
        // SAFETY: a field of the engine's one display.
        let from = unsafe { *((d + p) as *const usize) };
        if (from..from + 2 * size).contains(&at) {
            return ["the engine's first part", "the engine's second part", "the engine's third part"][i];
        }
    }
    let k = draw::card().unwrap();
    if at >= k.both && at < k.both + (1 << 28) {
        return "the particles' pool";
    }
    let [near, frames, card] = crate::memory::blocks();
    let inside = |b: (usize, usize)| (b.0..b.0 + b.1).contains(&at);
    if inside(frames) {
        "the port's frames"
    } else if inside(near) {
        "near"
    } else if inside(card) {
        "the card's"
    } else {
        "elsewhere"
    }
}
/// What has changed of what is kept.
fn compare(point: &'static str, next: u64) {
    let mut l = KEPT.lock().unwrap();
    let mut found = FOUND.lock().unwrap();
    for k in l.iter_mut() {
        k.all.retain(|&(at, n, what), was| {
            let is = now(at, n);
            if is == *was {
                return true;
            }
            let f = found.entry((point, next - k.frame, what, whose(at))).or_default();
            f.0 += 1;
            f.1 += is.iter().zip(was.iter()).filter(|(a, b)| a != b).count();
            *f.2.entry((at, n)).or_default() += 1;
            false
        });
    }
}
/// A frame is handed over (the card is done with the one before it).
pub fn handed(frame: u64) {
    if LEFT.load(Relaxed) == 0 {
        return;
    }
    let mut l = std::mem::take(&mut *draw::list::READ.lock());
    if !draw::list::READ_ON.swap(true, Relaxed) {
        return;
    }
    compare("as the next was handed over", frame + 1);
    l.sort();
    l.dedup();
    LOOKED.fetch_add(l.iter().map(|x| x.1).sum(), Relaxed);
    let all = l.into_iter().filter(|x| x.1 <= 8 << 20 && whose(x.0) != "elsewhere").map(|(at, n, what)| ((at, n, what), now(at, n))).collect();
    let mut k = KEPT.lock().unwrap();
    k.push(Kept { frame, all });
    if k.len() > 2 {
        k.remove(0);
    }
    drop(k);
    if LEFT.fetch_sub(1, Relaxed) == 1 {
        draw::list::READ_ON.store(false, Relaxed);
        KEPT.lock().unwrap().clear();
        say!("ahead: what frames read where the game has it, and what was written there again ({} KB looked at)", LOOKED.swap(0, Relaxed) >> 10);
        for ((point, by, what, whose), (n, bytes, at)) in std::mem::take(&mut *FOUND.lock().unwrap()) {
            let what = ["indices", "vertices", "buffers", "constants"].get(what as usize).copied().unwrap_or(if what == 9 { "written by the card" } else { "?" });
            let mut l: Vec<_> = at.into_iter().collect();
            l.sort_by_key(|x| std::cmp::Reverse(x.1));
            let most: Vec<String> = l.iter().take(12).map(|((a, n), k)| format!("{a:#x} {n} x{k}")).collect();
            say!("  {point}: read by the frame {by} before, {what} in {whose}: {n} times, {bytes} bytes, {} places: {}", l.len(), most.join(", "));
        }
    }
}

host::for_game! {
    fn people_begin(o: usize, a: i32) {
        point("before its people move");
        let _s = sys::spans::span("people and bodies", a as u64);
        own::people_begin()(o, a);
        point("behind its people");
    }
    fn world_begin(o: usize) {
        point("before its world moves");
        let _s = sys::spans::span("the world's things", 0);
        own::world_begin()(o);
        point("behind its world");
    }
    // (For `spans`: the main loop's other long calls.)
    fn particles(o: usize, a: usize) {
        let _s = sys::spans::span("the particles' lists", 0);
        crate::runs::while_at(crate::compute::queue(), || own::particles()(o, a));
    }
    fn passes(o: usize) {
        let _s = sys::spans::span("the passes", 0);
        own::passes()(o);
    }
    fn finish(o: usize) {
        let _s = sys::spans::span("the frame's end", 0);
        own::finish()(o);
    }
}
/// The next frame has come so far.
pub fn point(what: &'static str) {
    if LEFT.load(Relaxed) != 0 {
        // SAFETY: how many frames the engine's display has handed over.
        let handed = unsafe { *((host::at(0x11362d0) + 0x128) as *const u64) };
        compare(what, handed + 1);
    }
}
host::ours! {
    people_begin (also): 0x52aaa0, fn(usize, i32), people_begin;
    world_begin (also): 0x649ad0, fn(usize), world_begin;
    particles (also): 0x481280, fn(usize, usize), particles;
    passes (also): 0x4b3430, fn(usize), passes;
    finish (also): 0x1c5bc0, fn(usize), finish;
}
