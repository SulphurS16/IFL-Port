//! A script that waits for a button in the world (`VOLUME_BUTTON`, the places where a prompt says what can be done there): the engine's waiter (0x48 bytes, made by 0x66c520) points at the button and
//! writes into it once the wait is over.
//!
//! **When a place is left the button goes first**, a frame later its memory goes back, and only then the script's wait is ended: the waiter read the button's marks from memory that was no longer the
//! button's and put a zero into it. By then it may be anybody's. (Found with `IFL_HEAP=check` on 2026-12-26, three times at one change of place. On the PS4 it is the same.) So the waiter counts among
//! those who hold the button, as everybody else does who keeps one of the engine's things (`+8`), and whoever lets go last gives it back.

use host::{for_game, ours};

/// In a button: its waiter. In a waiter: the button.
const WAITER: usize = 0x310;
const BUTTON: usize = 0x38;

for_game! {
    fn wait(button: usize, takes_it_away: bool) {
        // SAFETY: the engine's button and its waiter, on the game's main thread, here and below.
        unsafe {
            let waiter = (button + WAITER) as *const usize;
            let had = *waiter != 0;
            own::wait()(button, takes_it_away);
            if !had && *waiter != 0 {
                *((button + 8) as *mut i32) += 1;
            }
        }
    }
    fn over(waiter: usize) {
        unsafe {
            let button = *((waiter + BUTTON) as *const usize);
            own::over()(waiter);
            let_go(button);
        }
    }
    fn ended(waiter: usize) {
        unsafe {
            let button = *((waiter + BUTTON) as *const usize);
            own::ended()(waiter);
            let_go(button);
        }
    }
}
unsafe fn let_go(button: usize) {
    unsafe {
        let held = (button + 8) as *mut i32;
        *held -= 1;
        if *held == 0 {
            theirs::give_back()(button);
        }
    }
}
host::theirs! {
    give_back: 0xbc930, fn(usize);
}
ours! {
    wait (also): 0x66c520, fn(usize, bool), wait;
    over (also): 0x66c940, fn(usize), over;
    ended (also): 0x66c980, fn(usize), ended;
}
