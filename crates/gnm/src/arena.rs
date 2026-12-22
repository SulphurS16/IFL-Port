//! Memory for what a frame brings along: constants, small vertices, marks. The processor writes it once, the card reads it, and a few
//! frames later it is used again. Contexts take pieces and cut them up themselves, so threads rarely meet here.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// So many frames old is what may be used again.
pub const KEPT: usize = 4;
const BLOCK: usize = 4 << 20;
const PIECE: usize = 64 << 10;

#[derive(Clone, Copy)]
struct Block {
    at: usize,
    size: usize,
}
#[derive(Default)]
struct Inner {
    /// What each of the last frames took; the last of them is being cut.
    frames: [Vec<Block>; KEPT],
    cut: usize,
    free: Vec<Block>,
    all: usize,
}
pub struct Arena {
    /// Where blocks come from: never given back.
    make: fn(usize) -> Option<usize>,
    inner: Mutex<Inner>,
    frame: AtomicU64,
}
/// The part of it a context is cutting up.
#[derive(Clone, Copy, Default, Debug)]
pub struct Piece {
    at: usize,
    end: usize,
    frame: u64,
}

impl Arena {
    pub const fn new(make: fn(usize) -> Option<usize>) -> Arena {
        Arena { make, inner: Mutex::new(Inner { frames: [const { Vec::new() }; KEPT], cut: 0, free: Vec::new(), all: 0 }), frame: AtomicU64::new(1) }
    }
    /// `align`: a power of two.
    #[inline]
    pub fn take(&self, p: &mut Piece, size: usize, align: usize) -> *mut u8 {
        let at = p.at.next_multiple_of(align);
        if p.frame == self.frame.load(Ordering::Relaxed) && at + size <= p.end {
            p.at = at + size;
            return at as *mut u8;
        }
        self.fresh(p, size, align)
    }
    #[cold]
    fn fresh(&self, p: &mut Piece, size: usize, align: usize) -> *mut u8 {
        let mut i = self.inner.lock().unwrap();
        let frame = self.frame.load(Ordering::Relaxed);
        let now = frame as usize % KEPT;
        let wanted = (size + align).next_multiple_of(256).max(PIECE);
        if i.frames[now].last().is_none_or(|b| i.cut + wanted > b.size) {
            let b = match i.free.iter().position(|b| b.size >= wanted) {
                Some(n) => i.free.swap_remove(n),
                None => {
                    let size = wanted.next_multiple_of(BLOCK);
                    let at = (self.make)(size).expect("no memory left for a frame's data");
                    i.all += size;
                    Block { at, size }
                }
            };
            i.frames[now].push(b);
            i.cut = 0;
        }
        let at = i.frames[now].last().unwrap().at + i.cut;
        i.cut += wanted;
        *p = Piece { at, end: at + wanted, frame };
        let a = at.next_multiple_of(align);
        p.at = a + size;
        a as *mut u8
    }
    /// A new frame begins: what the one `KEPT` before took is free again.
    pub fn next(&self) {
        let mut i = self.inner.lock().unwrap();
        let f = self.frame.load(Ordering::Relaxed) + 1;
        let old = std::mem::take(&mut i.frames[f as usize % KEPT]);
        i.free.extend(old);
        i.cut = 0;
        self.frame.store(f, Ordering::Relaxed);
    }
    /// The frame being cut (it changes with `next`).
    pub fn frame(&self) -> u64 {
        self.frame.load(Ordering::Relaxed)
    }
    /// Bytes taken in all.
    pub fn size(&self) -> usize {
        self.inner.lock().unwrap().all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn make(n: usize) -> Option<usize> {
        Some(Box::leak(vec![0u64; n / 8].into_boxed_slice()).as_ptr() as usize)
    }
    #[test]
    fn pieces_never_overlap_and_come_back_after_some_frames() {
        static A: Arena = Arena::new(make);
        let mut seen: Vec<HashSet<usize>> = Vec::new();
        for frame in 0..20u32 {
            A.next();
            let mut parts: Vec<(usize, usize)> = std::thread::scope(|s| {
                let hands: Vec<_> = (0..4u32)
                    .map(|t| {
                        s.spawn(move || {
                            let (mut p, mut out) = (Piece::default(), Vec::new());
                            for i in 0..400u32 {
                                let (size, align) = ((i * 37 + t * 11 + frame) as usize % 3000 + 1, 1 << (i % 9));
                                let size = if i == 200 { 5 << 20 } else { size };
                                let at = A.take(&mut p, size, align) as usize;
                                assert!(at.is_multiple_of(align));
                                out.push((at, size));
                            }
                            out
                        })
                    })
                    .collect();
                hands.into_iter().flat_map(|h| h.join().unwrap()).collect()
            });
            parts.sort();
            assert!(parts.windows(2).all(|w| w[0].0 + w[0].1 <= w[1].0));
            let here: HashSet<usize> = parts.iter().map(|p| p.0 & !0xFFFF).collect();
            for old in seen.iter().rev().take(KEPT - 1) {
                assert!(old.is_disjoint(&here), "memory of one of the last frames was given out again");
            }
            seen.push(here);
        }
        let all = A.size();
        assert!(all < 200 << 20, "{all}");
    }
}
