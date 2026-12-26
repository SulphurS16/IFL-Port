//! Stands in for a card where nothing is to be drawn (tests without one, and until the renderer is there): does with a list what it does
//! to memory, at once, and counts the rest. Draws leave no picture, programs run nowhere, so what they would have written stays as it was.

use crate::record::{Op, Place, fits};

/// The card's own counters, in numbers of 32 bits.
const COUNTERS: usize = 16 << 10;

pub struct Nobody {
    counters: Vec<u32>,
    /// The time, as the card counts it.
    time: fn() -> u64,
    pub draws: u64,
    pub runs: u64,
    pub copied: u64,
    /// Waits nothing in the lists so far fulfils.
    pub waits: Vec<(usize, u32, u32)>,
}
impl Nobody {
    pub fn new(time: fn() -> u64) -> Nobody {
        Nobody { counters: vec![0; COUNTERS], time, draws: 0, runs: 0, copied: 0, waits: Vec::new() }
    }
    fn counter(at: u32, i: usize) -> usize {
        (at as usize / 4 + i) % COUNTERS
    }
    /// # Safety
    /// The places named in the list are the game's memory.
    pub unsafe fn play(&mut self, ops: &[Op]) {
        for op in ops {
            match *op {
                Op::Draw { .. } => self.draws += 1,
                Op::Run { .. } | Op::Later { .. } => self.runs += 1,
                // SAFETY, for all of these: the caller's promise. Whoever waits for a mark reads it in one go.
                Op::Mark { at, value, bytes: 8 } => unsafe { std::ptr::write_volatile(at as *mut u64, value) },
                Op::Mark { at, value, .. } => unsafe { std::ptr::write_volatile(at as *mut u32, value as u32) },
                Op::Time { at } => unsafe { std::ptr::write_volatile(at as *mut u64, (self.time)()) },
                Op::Wait { at, mask, how, value } => {
                    let is = unsafe { std::ptr::read_volatile(at as *const u32) };
                    if !fits(how, is & mask, value) && self.waits.len() < 16 {
                        self.waits.push((at, is, value));
                    }
                }
                Op::Copy { to, from, size } => {
                    self.copied += size as u64;
                    let n = size as usize;
                    match (to, from) {
                        (Place::Memory(t), Place::Memory(f)) => unsafe { std::ptr::copy(f as *const u8, t as *mut u8, n) },
                        (Place::Memory(t), Place::Counters(f)) => (0..n / 4).for_each(|i| unsafe { (t as *mut u32).add(i).write_unaligned(self.counters[Self::counter(f, i)]) }),
                        (Place::Counters(t), Place::Memory(f)) => (0..n / 4).for_each(|i| self.counters[Self::counter(t, i)] = unsafe { (f as *const u32).add(i).read_unaligned() }),
                        (Place::Counters(t), Place::Counters(f)) => (0..n / 4).for_each(|i| self.counters[Self::counter(t, i)] = self.counters[Self::counter(f, i)]),
                    }
                }
                // (Without a card nobody counted anything.)
                Op::Gather { .. } | Op::Layers { .. } | Op::Blur { .. } => {}
                Op::Collect { n, to, .. } => unsafe { std::ptr::write_bytes(to as *mut u64, 0, n as usize) },
                Op::Fill { to, value, size } => {
                    let n = size as usize / 4;
                    match to {
                        Place::Memory(t) => (0..n).for_each(|i| unsafe { (t as *mut u32).add(i).write_unaligned(value) }),
                        Place::Counters(t) => (0..n).for_each(|i| self.counters[Self::counter(t, i)] = value),
                    }
                }
                // One sample is seen: nothing hides because nobody looked. (The topmost bit says the number is there.)
                Op::Barrier | Op::Flush { .. } => {}
                Op::Seen { at, end } => (0..8).for_each(|i| unsafe { std::ptr::write_volatile((at as *mut u64).add(i * 2 + end as usize), end as u64 | 1 << 63) }),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arena::Arena;
    use crate::record::Context;

    static ARENA: Arena = Arena::new(|n| Some(Box::leak(vec![0u64; n / 8].into_boxed_slice()).as_ptr() as usize));

    #[test]
    fn marks_waits_copies_and_counters() {
        let mut c = Context::new(&ARENA);
        let mut m = vec![7u64; 32];
        let at = m.as_mut_ptr() as usize;
        let mark = c.memory(4, 16) as usize;
        c.mark(mark, 1, 1);
        c.wait(mark, !0, 3, 1);
        c.mark(at, 2, 0x1_0000_0002);
        c.mark(at + 8, 1, 0x9_0000_0005);
        c.fill(Place::Counters(0x404), 3, 8);
        c.copy(Place::Memory(at + 16), Place::Counters(0x400), 16);
        c.copy(Place::Memory(at + 40), Place::Memory(at), 8);
        c.ops.push(Op::Run { made: 0 });
        c.mark(at + 48, 4, 0);
        let mut n = Nobody::new(|| 99);
        // SAFETY: the places lie in `m` and in the arena.
        unsafe { n.play(&c.ops) };
        assert!(n.waits.is_empty());
        assert_eq!((m[0], m[1] as u32, m[2], m[3], m[5], m[6], m[7]), (0x1_0000_0002, 5, 3 << 32, 3, 0x1_0000_0002, 99, 7));
        assert_eq!((n.draws, n.runs, n.copied), (0, 1, 24));
        c.reset();
        c.wait(mark, !0, 6, 5);
        unsafe { n.play(&c.ops) };
        assert_eq!(n.waits, [(mark, 1, 5)]);
    }
}
