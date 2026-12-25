//! What the engine gives back of its memory while the card may still read there.
//!
//! It gives back once a frame what frames before the last needed: pieces of its pools behind the hand-over (0x1c5bc0), places of packages at the next frame's beginning (0x38bec0). On the PS4 the
//! card was done with those frames by then. Here a frame begins earlier (`begins.rs`), and there is more to do about such memory: nobody of the port's may read there any more, what it held is
//! forgotten, its pages go back to the system. All of that is a thread's of its own, which waits for the card first; the main thread goes on. (Until 2026-12-25 it did both itself: at light speed
//! through the city 5 to 8 ms, several times a second.)
//!
//! A piece of a pool is free for others once the thread has given it back. A place of a package stays in the engine's list until it is empty, then the engine strikes it off as it always does.

use crate::memory;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Condvar, Mutex, Once};

enum Back {
    /// Of which pool, and where.
    Piece(usize, usize),
    /// Places of packages: what each is, and where.
    Places(Vec<(memory::Place, usize)>),
}
struct Line {
    /// Each with the frame the card has to be done with.
    todo: VecDeque<(u64, Back)>,
    busy: bool,
}
static LINE: Mutex<Line> = Mutex::new(Line { todo: VecDeque::new(), busy: false });
static COMES: Condvar = Condvar::new();
static DONE: Condvar = Condvar::new();
/// Places of packages under way here: so many, the first of the engine's list; and whether they are empty.
static PLACES: AtomicUsize = AtomicUsize::new(0);
static EMPTY: AtomicBool = AtomicBool::new(false);
/// Those places, once they are empty, until the engine has struck them off.
static EMPTIED: Mutex<Vec<usize>> = Mutex::new(Vec::new());
/// For the log: pieces and places that went this way.
pub static MANY: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn later(frame: u64, b: Back) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| drop(std::thread::Builder::new().name("gives back".into()).spawn(giver)));
    LINE.lock().unwrap().todo.push_back((frame, b));
    COMES.notify_one();
}
fn giver() {
    sys::cores::mine(sys::cores::Side::Away);
    loop {
        let (frame, b) = {
            let mut l = LINE.lock().unwrap();
            loop {
                match l.todo.pop_front() {
                    Some(x) => {
                        l.busy = true;
                        break x;
                    }
                    None => l = COMES.wait(l).unwrap(),
                }
            }
        };
        // (A card that doesn't answer any more: the main thread finds that out too, and ends the game.)
        if !draw::card().is_some_and(|k| k.wait_for(frame)) {
            return;
        }
        match b {
            Back::Piece(pool, at) => memory::piece_back(pool, at),
            Back::Places(l) => {
                for (p, at) in l.into_iter().filter(|x| x.1 != 0) {
                    memory::empties(p, at);
                    EMPTIED.lock().unwrap().push(at);
                }
                EMPTY.store(true, Release);
            }
        }
        LINE.lock().unwrap().busy = false;
        DONE.notify_all();
    }
}
/// Waits until all is given back that came here.
pub fn all() {
    let mut l = LINE.lock().unwrap();
    while l.busy || !l.todo.is_empty() {
        let (next, late) = DONE.wait_timeout(l, std::time::Duration::from_secs(16)).unwrap();
        l = next;
        if late.timed_out() {
            return;
        }
    }
}
/// A piece of a pool goes back as soon as the card is done with that frame.
pub fn piece(frame: u64, pool: usize, at: usize) {
    MANY[0].fetch_add(1, Relaxed);
    later(frame, Back::Piece(pool, at));
}
/// Whoever finds no room in a pool waits for what is under way. False: nothing was.
pub fn make_room() -> bool {
    {
        let l = LINE.lock().unwrap();
        if !l.busy && l.todo.is_empty() {
            return false;
        }
    }
    all();
    true
}
/// Whether a place is empty already (and is about to be struck off now).
pub fn is_empty(at: usize) -> bool {
    let mut l = EMPTIED.lock().unwrap();
    l.iter().position(|a| *a == at).map(|i| l.swap_remove(i)).is_some()
}
/// Once a frame, before the packages' work: places nobody needs any more. `strike(n)`: the engine strikes the first `n` off its list. `now`: all of them, at once (while a load holds the game).
pub fn places(now: bool, waiting: impl Fn() -> Vec<(memory::Place, usize)>, strike: impl Fn(usize)) {
    let n = PLACES.load(Relaxed);
    if n > 0 {
        if now {
            all();
        }
        if !EMPTY.swap(false, Acquire) {
            return;
        }
        PLACES.store(0, Relaxed);
        strike(n);
    }
    if now {
        return strike(usize::MAX);
    }
    let l = waiting();
    if !l.is_empty() {
        MANY[1].fetch_add(l.len() as u64, Relaxed);
        PLACES.store(l.len(), Relaxed);
        later(crate::display::handed_over().saturating_sub(1), Back::Places(l));
    }
}
