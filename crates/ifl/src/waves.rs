//! What a wave of pressure goes over (`blasts.rs`), looked for by whoever has nothing to do.
//!
//! With a reach of 50 m, as the Neon Singularity has a wave once a second, that is 26,000 to 41,000 faces of the street and its houses, and the engine asks the physics for all of them in one frame (0x507f30): 13 to
//! 17 ms on the main thread. The physics goes through every body near (0x81eb30), walks the tree of faces of each mesh in it, some 750 (0x807cf0), and goes through each leaf by a call of its own (0x7cc330): it works
//! out the nearest point of every face in it, which is where the time goes, writes nothing but its own stack, and hands each on (0x505540). That one takes two numbers of a hit alone, which body and which face.
//!
//! So here the walks only note their leaves. Then these are gone through by all threads of the job queue that have nothing to do, and the hits are handed on in the order they would have come in: the same ones to the
//! last (`switch waves_checked on` in a list of steps holds both ways against each other; `switch waves off`: the engine's own way).
//!
//! What a leaf's call is told (`Told`) lies on the walk's stack and names more that lies on its callers'. All of it that a leaf reads is copied (`Whose`); what else it reads stays where it is: the mesh, the shape that
//! is looked with, the world, and the list, which is the wave's own. A mesh of which only some faces count has a mask, which may lie on a stack too: its leaves are gone through at once.

use std::cell::{Cell, RefCell};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

pub static SHARED: AtomicBool = AtomicBool::new(true);
/// For tests: each search is also done as the engine does it. How many searches, leaves and hits so far, and in how many searches the two weren't alike.
pub static CHECKED: AtomicBool = AtomicBool::new(false);
static HELD: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];

/// What a leaf's call is told besides which one it is.
#[repr(C, align(16))]
#[derive(Clone, Copy, PartialEq)]
struct Told([u64; 0x130 / 8]);
/// In it: how this is looked for, who looks, with what, whose the mesh is and where, and what that is made of.
mod told {
    pub const HOW: usize = 0xa0 / 8;
    pub const WHO: usize = 0xa8 / 8;
    pub const WITH: usize = 0xb8 / 8;
    pub const INFO: usize = 0xc8 / 8;
    pub const KIND: usize = 0xd8 / 8;
}
/// Those of one mesh, as far as a leaf reads them.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct Whose {
    how: [u64; 2],
    who: [u64; 0x30 / 8],
    with: [u64; 0x60 / 8],
    info: [u64; 0x60 / 8],
    kind: [u64; 2],
    /// `info` names it.
    turn: [u64; 0x40 / 8],
}
/// In `info`: how the mesh is turned, and its mask.
const TURN: usize = 0x20 / 8;
const MASK: usize = 0x28 / 8;
/// Of a hit: which body, which of its faces, and for `CHECKED` where, facing where and how far, in one number.
type Hit = [u32; 3];
mod hit {
    pub const BODY: usize = 0x40;
    pub const FACE: usize = 0x48;
    /// Place, direction and distance.
    pub const WHERE: usize = 0x24 / 4;
}
/// What a search comes by.
#[derive(Default)]
struct Noted {
    whose: Vec<Whose>,
    /// What leaves are told, once for all of a part of a mesh, each with which mesh that is.
    told: Vec<(Told, u32)>,
    /// Each with which of those it is, and its own number.
    leaves: Vec<(u32, u32)>,
    /// Hits that came without a leaf (of bodies that are no meshes): in front of which leaf.
    others: Vec<(u32, Hit)>,
    /// A walk is under way whose leaves are noted, and none of them came yet.
    walks: bool,
    begins: bool,
}
thread_local! {
    /// This thread looks for what a wave goes over.
    static WAVE: Cell<bool> = const { Cell::new(false) };
    /// What it comes by, while that is only noted; memory for it.
    static NOTED: RefCell<Option<Noted>> = const { RefCell::new(None) };
    static ROOM: Cell<Option<Noted>> = const { Cell::new(None) };
    /// Where hits go while leaves are gone through, and which one is.
    static HITS: RefCell<Option<Vec<(u32, Hit)>>> = const { RefCell::new(None) };
    static LEAF: Cell<u32> = const { Cell::new(0) };
}
/// A hit comes (0x505540). Whether it is kept for later.
pub fn kept(at: usize) -> bool {
    // SAFETY: the physics' hit, of its own thread.
    let number = |o: usize| unsafe { *((at + o) as *const u32) };
    let read = || [number(hit::BODY), number(hit::FACE), if CHECKED.load(Relaxed) { (0..hit::WHERE).fold(0, |n: u32, k| n.rotate_left(5) ^ number(k * 4)) } else { 0 }];
    let put = |l: &mut Option<Vec<(u32, Hit)>>| l.as_mut().map(|l| l.push((LEAF.get(), read()))).is_some();
    HITS.with_borrow_mut(put) || NOTED.with_borrow_mut(|n| n.as_mut().map(|n| n.others.push((n.leaves.len() as u32, read()))).is_some())
}
/// As the physics would hand it on, as far as it is looked at.
fn hand_on(list: usize, [body, face, _]: Hit) {
    #[repr(C, align(16))]
    struct Whole([u32; 32]);
    let mut h = Whole([0; 32]);
    (h.0[hit::BODY / 4], h.0[hit::FACE / 4]) = (body, face);
    crate::blasts::found(list, &raw const h as usize);
}
/// For `CHECKED`: what the search left on the stack is gone, so nothing read from there afterwards could be right.
#[inline(never)]
fn wiped() {
    std::hint::black_box(&mut [0xC5u8; 64 << 10]);
}
/// All leaves, by whoever has nothing to do: their hits, in the leaves' order.
fn gone_through(n: &mut Noted) -> Vec<Vec<(u32, Hit)>> {
    // (A leaf takes 0.2 us, having somebody come 10.)
    const AT_ONCE: usize = 300;
    for w in &mut n.whose {
        w.info[TURN] = &raw const w.turn as u64;
    }
    for (Told(t), whose) in &mut n.told {
        let w = &n.whose[*whose as usize];
        t[told::HOW] = &raw const w.how as u64;
        t[told::WHO] = &raw const w.who as u64;
        t[told::WITH] = &raw const w.with as u64;
        t[told::INFO] = &raw const w.info as u64;
        t[told::KIND] = &raw const w.kind as u64;
    }
    let n = &*n;
    let parts: Vec<Mutex<Vec<(u32, Hit)>>> = n.leaves.chunks(AT_ONCE).map(|_| Mutex::default()).collect();
    crate::jobs::share(parts.len(), |i| {
        let was = HITS.replace(Some(Vec::with_capacity(AT_ONCE * 2)));
        let from = i * AT_ONCE;
        for (k, (told, which)) in n.leaves[from..n.leaves.len().min(from + AT_ONCE)].iter().enumerate() {
            LEAF.set((from + k) as u32);
            own::leaf()(&raw const n.told[*told as usize].0 as usize, *which);
        }
        *parts[i].lock().unwrap() = HITS.replace(was).unwrap_or_default();
    });
    parts.into_iter().map(|p| p.into_inner().unwrap()).collect()
}
/// Those and the ones that came without a leaf, as they would have come.
fn in_order(hits: Vec<Vec<(u32, Hit)>>, others: &[(u32, Hit)], mut each: impl FnMut(Hit)) {
    let mut others = others.iter().peekable();
    for (leaf, h) in hits.into_iter().flatten() {
        while let Some((_, o)) = others.next_if(|o| o.0 <= leaf) {
            each(*o);
        }
        each(h);
    }
    others.for_each(|o| each(o.1));
}

host::for_game! {
    /// All a wave goes over.
    fn gathers(a: usize, wave: usize, c: usize, d: usize, e: usize) {
        let was = WAVE.replace(SHARED.load(Relaxed));
        own::gathers()(a, wave, c, d, e);
        WAVE.set(was);
    }
    /// The physics' search for everything near a shape: each it finds goes to `list`.
    fn search(world: usize, what: usize, place: usize, list: usize) {
        if !WAVE.get() {
            return own::search()(world, what, place, list);
        }
        let theirs = CHECKED.load(Relaxed).then(|| {
            let was = HITS.replace(Some(Vec::new()));
            own::search()(world, what, place, list);
            HITS.replace(was).unwrap_or_default()
        });
        NOTED.set(Some(ROOM.take().unwrap_or_default()));
        own::search()(world, what, place, list);
        if theirs.is_some() {
            wiped();
        }
        let mut n = NOTED.take().unwrap_or_default();
        let hits = gone_through(&mut n);
        if let Some(theirs) = theirs {
            let mut ours = Vec::new();
            in_order(hits.clone(), &n.others, |h| ours.push(h));
            let now = [1, n.leaves.len(), ours.len(), !ours.iter().eq(theirs.iter().map(|h| &h.1)) as usize];
            HELD.iter().zip(now).for_each(|(h, n)| _ = h.fetch_add(n as u32, Relaxed));
            let [searches, leaves, hits, wrong] = HELD.each_ref().map(|n| n.load(Relaxed));
            crate::say!("waves: {searches} searches with {leaves} leaves and {hits} hits so far, {wrong} of them not alike; this one: {} meshes, {} hits without a leaf", n.whose.len(), n.others.len());
        }
        in_order(hits, &n.others, |h| hand_on(list, h));
        (n.whose.clear(), n.told.clear(), n.leaves.clear(), n.others.clear());
        ROOM.set(Some(n));
    }
    /// The walk through a mesh; see `Whose`.
    #[allow(clippy::too_many_arguments)]
    fn walk(how: usize, who: usize, with: usize, mesh: usize, kind: usize, info: usize, place: usize, turned: u32, list: usize) {
        NOTED.with_borrow_mut(|n| {
            let Some(n) = n else { return };
            // SAFETY: all of these are the callers'.
            unsafe {
                let info = *(info as *const [u64; 0x60 / 8]);
                n.walks = info[MASK] == 0 && info[TURN] != 0;
                n.begins = true;
                if n.walks {
                    n.whose.push(Whose { how: *(how as *const _), who: *(who as *const _), with: *(with as *const _), info, kind: *(kind as *const _), turn: *(info[TURN] as *const _) });
                }
            }
        });
        own::walk()(how, who, with, mesh, kind, info, place, turned, list);
        NOTED.with_borrow_mut(|n| n.as_mut().map(|n| n.walks = false));
    }
    /// One of its leaves.
    fn leaf(told: usize, which: u32) -> u64 {
        let noted = NOTED.with_borrow_mut(|n| {
            let Some(n) = n.as_mut().filter(|n| n.walks) else { return false };
            // SAFETY: what the walk has on its stack for it.
            let now = unsafe { &*(told as *const Told) };
            if std::mem::take(&mut n.begins) || n.told.last().is_none_or(|t| t.0 != *now) {
                n.told.push((*now, n.whose.len() as u32 - 1));
            }
            n.leaves.push((n.told.len() as u32 - 1, which));
            true
        });
        if noted { 1 } else { own::leaf()(told, which) }
    }
}
host::ours! {
    gathers (also): 0x507f30, fn(usize, usize, usize, usize, usize), gathers;
    search (also): 0x81eb30, fn(usize, usize, usize, usize), search;
    walk (also): 0x807cf0, fn(usize, usize, usize, usize, usize, usize, usize, u32, usize), walk;
    leaf (also): 0x7cc330, fn(usize, u32) -> u64, leaf;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hits_come_in_their_old_order() {
        // (Two without a leaf in front of the first, one between the second and the third, one behind all.)
        let others = [(0, [9, 1, 0]), (0, [9, 2, 0]), (2, [9, 3, 0]), (4, [9, 4, 0])];
        let hits = vec![vec![(0, [1, 0, 0]), (0, [1, 1, 0])], vec![], vec![(1, [1, 2, 0]), (3, [1, 3, 0])]];
        let mut l = Vec::new();
        in_order(hits, &others, |h| l.push([h[0], h[1]]));
        assert_eq!(l, [[9, 1], [9, 2], [1, 0], [1, 1], [1, 2], [9, 3], [1, 3], [9, 4]]);
        l.clear();
        in_order(vec![], &others[..1], |h| l.push([h[0], h[1]]));
        assert_eq!(l, [[9, 1]]);
    }
}
