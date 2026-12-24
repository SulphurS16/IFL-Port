//! Textures sent before anything needs them: those of files just loaded are unpacked and sent by threads of ours, in the order they came.
//! A draw that needs one sooner makes it itself, or waits for the thread that is at it.

use crate::Card;
use gnm::layout;
use gnm::words::Texture;
use parking_lot::{Condvar, Mutex};
use std::collections::VecDeque;
use std::time::Duration;

struct Task {
    words: [u32; 8],
    /// Where its pixels lie in the game's memory.
    from: usize,
    to: usize,
}
#[derive(Default)]
struct Lists {
    todo: VecDeque<Task>,
    /// What is being read just now.
    busy: Vec<(usize, usize)>,
}
#[derive(Default)]
pub struct Ahead {
    l: Mutex<Lists>,
    more: Condvar,
    done: Condvar,
}
/// How many bytes may be on their way to the card before the threads wait for it.
const ON_THE_WAY: u64 = 256 << 20;

/// Where a texture's pixels lie in the game's memory.
pub fn pixels(words: &[u32; 8]) -> Option<(usize, usize)> {
    let t = Texture(*words);
    let (bytes, _) = layout::size(&t).filter(|s| s.0 > 0)?;
    Some((t.place(), t.place() + bytes as usize))
}

impl Ahead {
    /// A texture of a file that is loaded: its description, as draws will have it.
    pub fn texture(&self, words: [u32; 8]) {
        let Some((from, to)) = pixels(&words) else { return };
        self.l.lock().todo.push_back(Task { words, from, to });
        self.more.notify_one();
    }
    /// Other things will lie there: from now on nobody reads it for the card any more.
    pub fn forget(&self, from: usize, to: usize) {
        let meets = |a: usize, b: usize| a < to && b > from;
        let mut l = self.l.lock();
        l.todo.retain(|t| !meets(t.from, t.to));
        while l.busy.iter().any(|b| meets(b.0, b.1)) {
            self.done.wait(&mut l);
        }
    }
    pub fn left(&self) -> usize {
        let l = self.l.lock();
        l.todo.len() + l.busy.len()
    }
    pub(crate) fn run(&self, k: &'static Card) {
        loop {
            let t = {
                let mut l = self.l.lock();
                loop {
                    match l.todo.pop_front() {
                        Some(t) => {
                            l.busy.push((t.from, t.to));
                            break t;
                        }
                        None => self.more.wait(&mut l),
                    }
                }
            };
            while k.g.on_the_way() > ON_THE_WAY && !k.ending() {
                std::thread::sleep(Duration::from_millis(1));
            }
            if !k.ending() {
                k.images.look(&t.words, &k.work);
            }
            let mut l = self.l.lock();
            if let Some(i) = l.busy.iter().position(|b| *b == (t.from, t.to)) {
                l.busy.swap_remove(i);
            }
            drop(l);
            self.done.notify_all();
        }
    }
}
