//! The game's own sounds of its menus, for the port's pages.
//!
//! A sound that comes from nowhere in the world is started by its number (the hash of its name): 0x530b10, as the engine's menus do it; scripts go through
//! 0x530bf0 (such a one) and 0x530ff0 (one of an object's). Which one belongs to what was heard with `sounds on` in a list of steps (`TELL`).

use crate::say;
use host::{for_game, ours, theirs};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// For tests: every sound that starts is told, with its number.
pub static TELL: AtomicBool = AtomicBool::new(false);

theirs! {
    start: 0x530b10, fn(usize, *const *const [u32; 2], u64);
}
/// Starts one. For the game's main thread.
pub fn play(number: u64) {
    // (A text of the engine's kind with nothing in it, held by nobody.)
    static NOTHING: [u32; 2] = [0; 2];
    let nothing: *const [u32; 2] = &NOTHING;
    if number != 0 {
        theirs::start()(0, &nothing, number);
    }
}
for_game! {
    fn plain(out: usize, a: usize, b: usize, number: u64) -> usize {
        if TELL.load(Relaxed) {
            say!("sound {number:016x}");
        }
        own::plain()(out, a, b, number)
    }
    // (`loud` goes in a register of its own, whatever it is to the engine.)
    fn of_one(loud: f64, out: usize, who: usize, a: usize, number: u64, b: usize, c: u32) -> usize {
        if TELL.load(Relaxed) {
            say!("sound {number:016x} of {who:x}");
        }
        own::of_one()(loud, out, who, a, number, b, c)
    }
}
ours! {
    plain (also): 0x530bf0, fn(usize, usize, usize, u64) -> usize, plain;
    of_one (also): 0x530ff0, fn(f64, usize, usize, usize, u64, usize, u32) -> usize, of_one;
}
