//! The particles' pictures, kept where they are.
//!
//! Every particle's picture lies in one of four textures of layers (sides of 512, 256 and 128 points, packed, and one of 64 for all that fits none), one behind the other in 32 MB that
//! never move. Whenever a piece of the city brings or takes materials the engine gives the layers out anew (0x47d250, a job the passes wait for), from the last material to the first: a new one
//! moves all the others, the textures get other sizes, and every level of every layer is filled again. On the console the card copies them in no time. Here it was some 4 ms in one frame, about
//! once in ten seconds of light speed through the city, and as many copies on the card.
//!
//! So a picture keeps its layers as long as its material is there, the textures have some room to spare, and only what is new is filled. The engine's own function does it all; ours stand in the
//! calls it makes: who gives a texture its size also gives the numbers out, and who copies or draws leaves out what is there. Only when there is no room left are all laid out anew.
//! (`switch looks_stay off` in a script: the engine's way, to compare.)
//!
//! Made in another port of the author's for the same function (`crates/iss/src/graphics/looks.rs` there, the author's own work); here the pictures go from texture to texture on the card
//! (`graphics.rs`, `Puzzle`), so a layer that is there already is one nobody asks the place of.

use host::{Call, for_game, theirs};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

/// Of the engine's object of effects: its materials (their places) and how many, what each looks like, the four textures, the memory for them.
const MATERIALS: usize = 0x170;
const MANY: usize = 0x188;
const LOOKS: usize = 0x190;
const TEXTURES: usize = 0x19c;
const AREA: usize = 0x220;
const AREA_BYTES: u64 = 0x200_0000;
/// Of a look: which of the textures, the first of its layers.
const LOOK: usize = 0x34;
const KIND: usize = 0x2c;
const FIRST: usize = 0x30;
/// Of a material: where its picture's name stands, how many pictures lie side by side in it and one below the other.
const NAME: usize = 0xf0;
const ACROSS: usize = 0xc8;
const DOWN: usize = 0xe0;
/// The engine's textures by name, the one it takes where there is none, a texture's description in its object.
const BY_NAME: u32 = 0x7fb0748;
const NONE: u32 = 0x7fb0c30;
const WORDS: usize = 0x18;
/// Of the words a texture is made by: how many layers.
const LAYERS: usize = 6;

struct Held {
    kind: usize,
    first: u32,
    n: u32,
    /// Its picture as the engine describes it, but for our number in it.
    source: [u32; 6],
}
#[derive(Default)]
struct Kept {
    area: u64,
    /// How many layers each texture has, where it lies.
    room: [u32; 4],
    at: [u64; 4],
    held: HashMap<u64, Held>,
}
static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
pub static KEEP: AtomicBool = AtomicBool::new(true);
/// Layers filled, of how many, and how often all were laid out anew, for the log.
static FILLED: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
pub fn told() -> Option<String> {
    let [new, all, anew] = FILLED.each_ref().map(|n| n.swap(0, Relaxed));
    (all > 0).then(|| format!("  the particles' pictures: {new} of {all} layers filled, laid out anew {anew} times"))
}

fn rd<T: Copy>(at: usize) -> T {
    // SAFETY: the engine's own objects, in its job that works on them.
    unsafe { (at as *const T).read_unaligned() }
}

/// The engine's function under way on this thread.
struct Run {
    e: usize,
    /// None before the numbers are given out; then for each texture the layers that are to be filled. Empty: the engine's own way.
    new: Option<[Vec<bool>; 4]>,
    skip: bool,
    /// The engine's question where a level of the picture itself lies, not answered yet: it asks before it names the layer, and for a layer that is there the answer is of no use.
    asked: Option<(*mut u64, *mut u64, usize, u32, u32)>,
}
thread_local!(static RUN: RefCell<Option<Run>> = const { RefCell::new(None) });

/// The engine's function runs. What `forget` does is due before a layer is filled where another set lay: at once the engine's way, here only when all are laid out anew.
pub fn run(e: usize, engine: impl FnOnce()) {
    let keep = KEEP.load(Relaxed);
    if !keep {
        *KEPT.lock().unwrap() = None;
        forget(rd(e + AREA));
    }
    RUN.set(keep.then_some(Run { e, new: None, skip: false, asked: None }));
    engine();
    RUN.set(None);
}
/// The pictures that lay in the engine's memory for them are no more.
fn forget(area: usize) {
    if let Some(k) = draw::card().filter(|_| area != 0) {
        k.forget(area, area + AREA_BYTES as usize);
    }
}

theirs! {
    make: 0x71b3c0, fn(usize, *mut [i32; 11]) -> u32;
    size: 0x71b940, fn(usize) -> u64;
    find: 0x4e9e50, fn(usize, usize, u64, u32) -> usize;
    put: 0x71c8c0, fn(usize, u32);
    // (Which of the engine's forms of points it is, the ninth or the first.)
    form: 0x29170, fn(u32) -> i32;
    offset: 0x88cb50, fn(*mut u64, *mut u64, usize, u32, u32) -> i32;
    copy: 0x104e0, fn(usize, usize, usize, u32);
    level: 0x382800, fn(usize, usize, u32, u32);
    bind: 0x3814b0, fn(usize, usize, usize);
    unbind: 0x381590, fn(usize);
    draw: 0x4f8520, fn(usize, usize, usize, usize, usize, u32, u32, u32);
}

/// Which of the four textures a description belongs to.
fn kind_of(e: usize, t: usize) -> Option<usize> {
    let o = t.wrapping_sub(e + TEXTURES);
    (o < 4 * 32 && o.is_multiple_of(32)).then_some(o / 32)
}
/// Where layers in a row are free.
fn free(held: &HashMap<u64, Held>, kind: usize, room: u32, n: u32) -> Option<u32> {
    let mut l: Vec<(u32, u32)> = held.values().filter(|h| h.kind == kind).map(|h| (h.first, h.n)).collect();
    l.sort_unstable();
    let mut at = 0;
    for (first, many) in l {
        if first - at >= n {
            return Some(at);
        }
        at = first + many;
    }
    (at + n <= room).then_some(at)
}
/// Gives the numbers out: whoever has some keeps them. None: the engine's own way.
///
/// # Safety
/// `e` is the engine's object of effects, whose function has just said which texture each picture goes to; `spec` the words it makes the first of the textures by.
unsafe fn number(e: usize, spec: &[i32; 11]) -> Option<[Vec<bool>; 4]> {
    let (looks, all) = {
        let (n, materials, looks) = (rd::<i32>(e + MANY).max(0) as usize, rd::<usize>(e + MATERIALS), rd::<usize>(e + LOOKS));
        let mut all: Vec<(u64, Held)> = Vec::new();
        let mut known = std::collections::HashSet::new();
        let mut names = Vec::with_capacity(n);
        // (From the last to the first, as the engine goes: where two have the same picture the first it meets says how it is cut.)
        for i in (0..n).rev() {
            let m = rd::<usize>(materials + i * 8);
            let name = rd::<u64>(rd::<usize>(m + NAME));
            names.push((i, name));
            if !known.insert(name) {
                continue;
            }
            let found = if name == u64::MAX { 0 } else { theirs::find()(host::at(BY_NAME), rd(m), name, 3) };
            let t = if found == 0 { rd::<usize>(host::at(NONE)) } else { found };
            let n = (rd::<i32>(m + ACROSS).max(1) * rd::<i32>(m + DOWN).max(1)) as u32;
            all.push((name, Held { kind: rd::<u32>(looks + i * LOOK + KIND) as usize & 3, first: 0, n, source: rd(t + WORDS) }));
        }
        ((looks, names), all)
    };
    let mut g = KEPT.lock().unwrap();
    let k = g.get_or_insert_default();
    let area = rd::<u64>(e + AREA);
    if k.area != area {
        *k = Kept { area, ..Default::default() };
    }
    let now: HashMap<u64, &Held> = all.iter().map(|(name, h)| (*name, h)).collect();
    k.held.retain(|name, h| now.get(name).is_some_and(|x| (x.kind, x.n, x.source) == (h.kind, h.n, h.source)));
    let place = |k: &mut Kept| -> Option<[Vec<bool>; 4]> {
        let mut new = k.room.map(|n| vec![false; n as usize]);
        // (The largest first: what is left over between them then does for the small ones.)
        let mut l: Vec<&(u64, Held)> = all.iter().filter(|x| !k.held.contains_key(&x.0)).collect();
        l.sort_by_key(|x| std::cmp::Reverse(x.1.n));
        for (name, h) in l {
            let first = free(&k.held, h.kind, k.room[h.kind], h.n)?;
            new[h.kind][first as usize..(first + h.n) as usize].fill(true);
            k.held.insert(*name, Held { first, ..*h });
        }
        Some(new)
    };
    let new = match place(k) {
        Some(new) => new,
        None => {
            k.held.clear();
            let mut need = [0; 4];
            all.iter().for_each(|x| need[x.1.kind] += x.1.n);
            // How large a texture of so many layers is, by the engine's own reckoning.
            let bytes = |kind: usize, n: u32| {
                let (mut t, mut s) = ([0u32; 8], *spec);
                const SIDES: [i32; 4] = [512, 256, 128, 64];
                const LEVELS: [i32; 4] = [7, 6, 5, 6];
                (s[1], s[2], s[5], s[LAYERS]) = (SIDES[kind], SIDES[kind], LEVELS[kind], n as i32);
                s[7] = theirs::form()(if kind == 3 { 0 } else { 8 });
                // (The engine's functions, which only work the words out.)
                theirs::make()(t.as_mut_ptr() as usize, &mut s);
                let v = theirs::size()(t.as_ptr() as usize);
                ((v & 0xFFFF_FFFF).next_multiple_of(0x1_0000), v >> 32)
            };
            // (Room for half as many again; less where that is too much for all together.)
            let room = [2, 4, 8, 32, 1 << 20].map(|part| need.map(|n| if n == 0 { 8 } else { n + n / part + (part < 32) as u32 * 8 }));
            let fits = |room: &[u32; 4]| (0..4).map(|i| bytes(i, room[i]).0 + 0x1_0000).sum::<u64>() < AREA_BYTES;
            forget(area as usize);
            let Some(room) = room.into_iter().find(fits) else {
                *g = None;
                return None;
            };
            k.room = room;
            let mut at = area;
            for i in 0..4 {
                let (size, align) = bytes(i, room[i]);
                at = at.next_multiple_of(align.max(0x100));
                k.at[i] = at;
                at += size;
            }
            FILLED[2].fetch_add(1, Relaxed);
            place(k)?
        }
    };
    // SAFETY: the engine's looks, which this function is filling in.
    unsafe {
        for (i, name) in looks.1 {
            let h = &k.held[&name];
            *((looks.0 + i * LOOK + FIRST) as *mut u32) = h.first;
        }
    }
    FILLED[0].fetch_add(new.iter().flatten().filter(|n| **n).count() as u32, Relaxed);
    FILLED[1].fetch_add(all.iter().map(|x| x.1.n).sum(), Relaxed);
    Some(new)
}

/// Whether what comes next for this layer is to be left out.
fn left_out(t: usize, layer: u32) -> bool {
    RUN.with_borrow_mut(|r| {
        let Some(r) = r else { return false };
        r.skip = match (&r.new, kind_of(r.e, t)) {
            (Some(new), Some(kind)) => new[kind].get(layer as usize) == Some(&false),
            _ => false,
        };
        r.skip
    })
}
fn skips() -> bool {
    RUN.with_borrow(|r| r.as_ref().is_some_and(|r| r.skip))
}

for_game! {
    /// One of the textures is given its size.
    fn made(t: usize, spec: *mut [i32; 11]) -> u32 {
        // SAFETY: the engine's words for it.
        unsafe {
            let kind = RUN.with_borrow_mut(|r| {
                let r = r.as_mut()?;
                if r.new.is_none() {
                    r.new = Some(number(r.e, &*spec).unwrap_or_default());
                }
                kind_of(r.e, t)
            });
            if let Some(kind) = kind
                && let Some(k) = &*KEPT.lock().unwrap()
            {
                (*spec)[LAYERS] = k.room[kind] as i32;
            }
            theirs::make()(t, spec)
        }
    }
    /// And its place.
    fn based(t: *mut [u32; 8], at: u32) {
        let kind = RUN.with_borrow(|r| kind_of(r.as_ref()?.e, t as usize));
        let g = KEPT.lock().unwrap();
        let at = kind.zip(g.as_ref()).map_or(at, |(kind, k)| (k.at[kind] >> 8) as u32);
        theirs::put()(t as usize, at);
    }
    /// Where a level of the picture itself lies: answered as soon as it is known that somebody wants it.
    fn source(at: *mut u64, bytes: *mut u64, t: usize, level: u32, layer: u32) -> i32 {
        if RUN.with_borrow_mut(|r| r.as_mut().map(|r| r.asked = Some((at, bytes, t, level, layer))).is_some()) { 0 } else { theirs::offset()(at, bytes, t, level, layer) }
    }
    /// And where the layer lies it goes to.
    fn offset(at: *mut u64, bytes: *mut u64, t: usize, level: u32, layer: u32) -> i32 {
        if left_out(t, layer) {
            return 0;
        }
        if let Some((at, bytes, t, level, layer)) = RUN.with_borrow_mut(|r| r.as_mut()?.asked.take()) {
            theirs::offset()(at, bytes, t, level, layer);
        }
        theirs::offset()(at, bytes, t, level, layer)
    }
    fn copy(c: usize, to: usize, from: usize, bytes: u32) {
        if !skips() {
            theirs::copy()(c, to, from, bytes);
        }
    }
    fn level(targets: usize, t: usize, level: u32, layer: u32) {
        if !left_out(t, layer) {
            theirs::level()(targets, t, level, layer);
        }
    }
    fn bind(before: usize, c: usize, targets: usize) {
        if !skips() {
            theirs::bind()(before, c, targets);
        }
    }
    fn draw(o: usize, c: usize, t: usize, to: usize, from: usize, color: u32, a: u32, b: u32) {
        if !skips() {
            theirs::draw()(o, c, t, to, from, color, a, b);
        }
    }
    fn unbind(before: usize) {
        if !skips() {
            theirs::unbind()(before);
        }
    }
}
/// The calls in the engine's function these stand in.
pub fn calls() -> Vec<Call> {
    let c = |at, from, ours: *const ()| Call { at, from, ours: ours as usize, hand: &[] };
    vec![
        c(0x47d62a, 0x71b3c0, made as *const ()),
        c(0x47d679, 0x71c8c0, based as *const ()),
        c(0x47dbca, 0x88cb50, source as *const ()),
        c(0x47dbee, 0x88cb50, offset as *const ()),
        c(0x47dca6, 0x104e0, copy as *const ()),
        c(0x47dda3, 0x104e0, copy as *const ()),
        c(0x47dae5, 0x382800, level as *const ()),
        c(0x47db04, 0x3814b0, bind as *const ()),
        c(0x47db90, 0x4f8520, draw as *const ()),
        c(0x47db98, 0x381590, unbind as *const ()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_layers_are_found_between_and_behind() {
        let mut held = HashMap::new();
        let h = |kind, first, n| Held { kind, first, n, source: [0; 6] };
        assert_eq!(free(&held, 0, 16, 16), Some(0));
        assert_eq!(free(&held, 0, 16, 17), None);
        held.insert(1, h(0, 0, 4));
        held.insert(2, h(0, 8, 4));
        held.insert(3, h(1, 0, 16));
        assert_eq!(free(&held, 0, 16, 4), Some(4));
        assert_eq!(free(&held, 0, 16, 5), None);
        assert_eq!(free(&held, 0, 24, 5), Some(12));
        assert_eq!(free(&held, 1, 16, 1), None);
        assert_eq!(free(&held, 2, 8, 8), Some(0));
    }
}
