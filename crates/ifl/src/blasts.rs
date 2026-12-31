//! A wave of pressure that shows on what it goes over (`SHOCKWAVE_EFFECT`, made by 0x50bde0 and the scripts' `triggershockwave`): for each solid thing near, the engine takes the faces that look at it
//! (0x505540, called by the physics for each thing it finds). Where none does, as inside a thing, it takes the nearest one and looks once more from in front of that.
//!
//! **Where nothing it measures is a number** (its own place wasn't one yet) there is no nearest face either, and the engine asks a thing with a size of its own for its face -1: it reads what stands in
//! front of its faces, takes the numbers of corners from there and goes for corners up to 64 KB further on. On the PS4 all of that is memory of the game's, and nothing comes of it; here it ended the
//! owner's game after six minutes (2026-12-26, in the docks: a read 49 KB behind the thing, where nothing lies). So the answer to that is what it should be: no corners. Who has such a place, and how
//! often, stands in the log.
//!
//! **What a wave goes over is looked for in one frame** (`waves.rs` shares that out).

use crate::say;
use host::{for_game, ours};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

thread_local! {
    /// Who asks for faces now: the blast's list, and what it was handed.
    static NOW: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}
/// For tests: things found by them, and how often one had no face.
static FOUND: AtomicU32 = AtomicU32::new(0);
static NONE: AtomicU32 = AtomicU32::new(0);

type Four = [f32; 4];
fn floats(at: usize, n: usize) -> Vec<f32> {
    let mut b = vec![0u8; n * 4];
    if !sys::memory::peek(at, &mut b) {
        return vec![];
    }
    b.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect()
}
fn words(at: usize, n: usize) -> Vec<u64> {
    let mut b = vec![0u8; n * 8];
    if !sys::memory::peek(at, &mut b) {
        return vec![];
    }
    b.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect()
}

for_game! {
    pub fn found(list: usize, hit: usize) {
        if crate::waves::kept(hit) {
            return;
        }
        FOUND.fetch_add(1, Relaxed);
        NOW.set((list, hit));
        own::found()(list, hit);
        NOW.set((0, 0));
    }
    /// The nth face of a solid thing with a size of its own: its plane, its corners, and how many these are.
    fn face(shape: usize, n: i32, plane: *mut Four, corners: *mut Four) -> i32 {
        if n < 0 {
            let (list, hit) = NOW.get();
            if NONE.fetch_add(1, Relaxed) < 8 {
                say!("blast: no face of {shape:#x}, size {:?}, moved {:?}, of {:x?}", floats(shape + 0x30, 4), floats(shape + 0x40, 4), words(shape, 6));
                if list != 0 {
                    say!("blast:   at {:?}, turned {:?}, {:x?}", floats(list + 0x30, 4), floats(list + 0x40, 16), words(list + 0x80, 4));
                    let w = words(hit, 12);
                    say!("blast:   hit {w:x?}, {:?}", floats(hit, 24));
                    let mut b = [0; 4];
                    sys::memory::peek(hit + 0x40, &mut b);
                    if let Some(world) = words(list + 0x90, 1).first() {
                        let body = words(*world as usize + 0x20, 1).first().map_or(0, |b| *b as usize) + i32::from_le_bytes(b) as usize * 0x90;
                        say!("blast:   body {} at {:?}, {:x?}", i32::from_le_bytes(b), floats(body, 16), words(body + 0x40, 10));
                    }
                }
                let child = words(shape + 0x28, 1).first().map_or(0, |c| *c as usize);
                say!("blast:   itself {:x?}", words(child, 24));
            }
            // SAFETY: the caller's room for a face.
            unsafe { *plane = [0.0; 4] };
            return 0;
        }
        own::face()(shape, n, plane, corners)
    }
}
host::theirs! {
    sized: 0x857fe0, fn(*mut u8, usize, *const Four, i32);
}
ours! {
    found (also): 0x505540, fn(usize, usize), found;
    face (also): 0x858450, fn(usize, i32, *mut Four, *mut Four) -> i32, face;
}

/// For development: every solid thing in the world is looked at after this frame, whether each of its faces says where it looks (`solids`).
pub static LOOK: AtomicBool = AtomicBool::new(false);
/// The end of a frame, on the game's main thread.
pub fn frame() {
    if LOOK.swap(false, Relaxed) {
        solids();
    }
}
fn solids() {
    #[repr(align(16))]
    struct Room([u8; 256]);
    // SAFETY: the physics' world between two of its steps, on the game's main thread (`physics.rs`).
    unsafe {
        let world = *(host::at(0x81ee270) as *const usize);
        if world == 0 {
            return say!("solids: no world");
        }
        let (bodies, n) = (*((world + 0x20) as *const usize), *((world + 0x28) as *const i32));
        let call = |s: usize, at: usize| *((*(s as *const usize) + at) as *const usize);
        // (A place nobody uses keeps what was there: a thing that is gone hasn't a class any more.)
        let is_one = |s: usize| {
            let table = if s < 0x10000 { 0 } else { words(s, 1).first().map_or(0, |t| *t as usize) };
            (host::base()..host::base() + 0x100_0000).contains(&table)
        };
        let kind = |s: usize| if is_one(s) { (std::mem::transmute::<usize, host::game_fn!(fn(usize) -> i32)>(call(s, 0x20)))(s) } else { -1 };
        let mut kinds = std::collections::BTreeMap::<i32, usize>::new();
        let (mut sized, mut faces, mut wrong, mut lost, mut least) = (0, 0, 0, 0, f32::MAX);
        let mut look = |s: usize, scale: Four, mode: i32, who: &str| {
            let mut room = Room([0; 256]);
            theirs::sized()(room.0.as_mut_ptr(), s, &scale, mode);
            let r = room.0.as_ptr() as usize;
            sized += 1;
            least = least.min(scale[0].abs()).min(scale[1].abs()).min(scale[2].abs());
            let count = (std::mem::transmute::<usize, host::game_fn!(fn(usize) -> i32)>(call(r, 0x60)))(r);
            let mut good = 0;
            for f in 0..count {
                let (mut plane, mut corners) = (Room([0; 256]), [[[0.0f32; 4]; 16]; 17]);
                let at = (corners.as_mut_ptr() as usize + 15 & !15) as *mut Four;
                own::face()(r, f, plane.0.as_mut_ptr().cast(), at);
                let p = *(plane.0.as_ptr() as *const Four);
                faces += 1;
                if p.iter().all(|v| v.is_finite()) { good += 1 } else { wrong += 1 }
            }
            if good < count.max(1) {
                lost += (good == 0) as usize;
                if wrong < 40 || good == 0 {
                    say!("solids: {who}: {good} of {count} faces of {s:#x} good, size {scale:?} (then {:?}, moved {:?}), mode {mode}, {:x?}", floats(r + 0x30, 4), floats(r + 0x40, 4), words(s, 8));
                }
            }
        };
        let mut unplaced = 0;
        for i in 0..n.clamp(0, 65536) as usize {
            let b = bodies + i * 0x90;
            let s = *((b + 0x50) as *const usize);
            if !is_one(s) || *((b + 0x58) as *const u32) == 0 {
                continue;
            }
            if !(*(b as *const [f32; 16])).iter().all(|v| v.is_finite()) {
                unplaced += 1;
                say!("solids: body {i} is nowhere: {:?}", floats(b, 16));
            }
            let k = kind(s);
            *kinds.entry(k).or_default() += 1;
            if k == 7 || k == 8 {
                let (l, m) = (*((s + 0x60) as *const usize), *((s + 0x68) as *const i32));
                for j in 0..m.clamp(0, 32768) as usize {
                    let e = l + j * 0x80;
                    if *((e + 0x5e) as *const u8) != 0 {
                        continue;
                    }
                    let c = *((e + 0x50) as *const usize);
                    let scale = *((e + 0x40) as *const Four);
                    let ck = kind(c);
                    *kinds.entry(100 + ck).or_default() += 1;
                    if ck >= 0 && *((c + 0x13) as *const u8) == 0 && *((c + 0x10) as *const u8) & 1 != 0 && scale[..3] != [1.0; 3] {
                        look(c, scale, (*((e + 0xc) as *const u32) >> 5 & 1 ^ 1) as i32, &format!("body {i}, part {j}"));
                    }
                }
            } else if k == 1 {
                look(s, [1.0; 4], 0, &format!("body {i}"));
            }
        }
        say!("solids: {n} bodies, kinds (in others: 100 on) {kinds:?}; {sized} looked at, {faces} faces, {wrong} of them nowhere, {lost} things without any, the least size {least}, {unplaced} bodies nowhere; blasts found {} things, {} times no face", FOUND.load(Relaxed), NONE.load(Relaxed));
    }
}
