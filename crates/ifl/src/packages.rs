//! What a package of the game's files brings for the card, seen when the engine has loaded it and puts its addresses right: the shader
//! programs in it are made then and its textures sent, long before something is drawn with them.

use crate::say;
use host::{for_game, ours, theirs};
use std::sync::atomic::{AtomicU64, Ordering::*};
use std::time::Instant;

theirs! {
    // Goes through a list of places; less than 0 at its end.
    next_place: 0x6b5840, fn(*mut Places) -> i32;
    // Where a place of a package lies in memory.
    in_memory: 0x6d0e20, fn(usize, i32, *mut usize) -> usize;
}
/// Where the engine is in such a list.
#[repr(C)]
struct Places {
    next: *const u8,
    end: *const u8,
    base: i32,
    last: i32,
    again: i32,
}

/// Programs and textures seen, and microseconds spent on finding them.
pub static SEEN: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

// SAFETY: the engine's own lists, as its function has just read them.
for_game! {
    /// `package`: the engine's; `l`: how many kinds of things to put right, each kind with the size of its list, then the lists.
    fn put_right(package: usize, l: *const i32) {
        own::put_right()(package, l);
        let Some(k) = draw::card() else { return };
        let t = Instant::now();
        let word = |at: usize| unsafe { (at as *const usize).read_unaligned() };
        let about = word(package + 0x80);
        let parts = if about == 0 { 0 } else { word(about + 0xb8) };
        if parts == 0 {
            return;
        }
        let at = |i: usize| unsafe { *l.add(i) };
        let kinds = at(0).max(0) as usize;
        let (mut list, mut n, mut textures) = (unsafe { l.add(1 + 2 * kinds) } as *const u8, 0, 0);
        for i in 0..kinds {
            let end = unsafe { list.add(at(2 + 2 * i) as usize * 2) };
            // (The others: pointers, buffers.)
            let kind = at(1 + 2 * i);
            if kind == 1 || kind == 4 {
                let (mut p, mut hint) = (Places { next: list, end, base: -1, last: -1, again: 0 }, 0usize);
                loop {
                    let o = theirs::next_place()(&mut p);
                    if o < 0 {
                        break;
                    }
                    let address = theirs::in_memory()(parts + 0x30, o, &mut hint);
                    if address == 0 {
                        continue;
                    }
                    if kind == 1 {
                        // SAFETY: a texture's description, complete since its address is right.
                        k.ahead.texture(unsafe { (address as *const [u32; 8]).read_unaligned() });
                        textures += 1;
                    } else if let Some(p) = unsafe { k.programs.of(address - 8) } {
                        // (The address of the code is the third word of a program's record.)
                        k.programs.soon(p);
                        n += 1;
                    }
                }
            }
            list = end;
        }
        SEEN[0].fetch_add(n, Relaxed);
        SEEN[1].fetch_add(textures, Relaxed);
        let us = t.elapsed().as_micros() as u64;
        SEEN[2].fetch_add(us, Relaxed);
        if us > 20_000 {
            say!("a package with {n} programs and {textures} textures took {} ms more", us / 1000);
        }
    }
}
ours! {
    put_right (also): 0x38e260, fn(usize, *const i32), put_right;
}
