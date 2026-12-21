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

/// Programs and textures seen, microseconds spent on finding them, buffers.
pub static SEEN: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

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
        let (mut list, mut n, mut textures, mut buffers) = (unsafe { l.add(1 + 2 * kinds) } as *const u8, 0, 0, 0);
        for i in 0..kinds {
            let end = unsafe { list.add(at(2 + 2 * i) as usize * 2) };
            // (The others: pointers.)
            let kind = at(1 + 2 * i);
            if kind == 2 && !no_buffers_ahead() {
                // Buffers: what the memory they lie in holds goes to the card now, with the next list handed over.
                draw::space::LOADING.with(|l| l.set(true));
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
                    // SAFETY: a buffer's description the engine has just put its address into.
                    let w = unsafe { (address as *const [u32; 2]).read_unaligned() };
                    let base = w[0] as usize | (w[1] as usize & 0xfff) << 32;
                    if base != 0 && k.space.own(base) && k.space.find(base, &k.work).is_some() {
                        buffers += 1;
                    }
                }
                draw::space::LOADING.with(|l| l.set(false));
            }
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
                    // SAFETY: what the engine has just put an address into: a texture's description or a program's record.
                    let mut w = unsafe { (address as *const [u32; 8]).read_unaligned() };
                    if kind == 1 || is_texture(&w) {
                        // (Complete, since its address is right.) Its number goes into the last word, which the card doesn't read, so
                        // that draws naming it find it at once.
                        w[7] = k.images.number(&w);
                        // SAFETY: the package's own memory, as above.
                        unsafe { ((address + 28) as *mut u32).write_unaligned(w[7]) };
                        k.ahead.texture(w);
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
        SEEN[3].fetch_add(buffers, Relaxed);
        let us = t.elapsed().as_micros() as u64;
        SEEN[2].fetch_add(us, Relaxed);
        if us > 20_000 {
            say!("a package with {n} programs, {textures} textures and {buffers} buffers took {} ms more", us / 1000);
        }
    }
}
/// For comparisons (IFL_NO_BUFFERS_AHEAD=1): buffers are made ready only when first drawn with.
fn no_buffers_ahead() -> bool {
    static NO: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *NO.get_or_init(|| std::env::var("IFL_NO_BUFFERS_AHEAD").is_ok())
}
/// Kind 4 puts the address shifted by 8 into a word: the first of a texture's description or the third of a program's record.
fn is_texture(w: &[u32; 8]) -> bool {
    let t = gnm::Texture(*w);
    (gnm::words::kind::D1..=gnm::words::kind::SAMPLES_ARRAY).contains(&t.kind()) && t.format().data() != 0 && w[5..] == [0; 3]
}
ours! {
    put_right (also): 0x38e260, fn(usize, *const i32), put_right;
}
