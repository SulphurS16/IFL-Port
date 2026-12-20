//! What has to be done on the card in front of the next lists: new images made ready, pixels and buffers sent; and what may be freed
//! once no list names it any more.

use crate::space::Piece;
use gpu::{Access, Buffer, Commands, FormatClass, Gpu, Image, Region, usage};
use parking_lot::Mutex;
use std::any::Any;
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};

pub struct Pixels {
    pub image: &'static Image,
    pub region: Region,
    pub from: Arc<Buffer>,
    pub at: u64,
}
struct Bytes {
    to: &'static Piece,
    offset: u64,
    size: u64,
    from: Arc<Buffer>,
}

#[derive(Default)]
struct Waiting {
    new: Vec<&'static Image>,
    pixels: Vec<Pixels>,
    bytes: Vec<Bytes>,
    /// Few bytes: they go along with the commands.
    few: Vec<(&'static Piece, u64, Vec<u32>)>,
}

/// Bytes that go along with the commands.
const FEW: usize = 16 << 10;
/// Frames something taken out is kept for: lists recorded before may name it.
const KEPT: u64 = 6;

#[derive(Default)]
pub struct Work {
    waiting: Mutex<Waiting>,
    frame: AtomicU64,
    /// With the frame each was taken out in.
    old: Mutex<VecDeque<(u64, Box<dyn Any + Send>)>>,
    pub sent: AtomicU64,
    pub check: Check,
}

/// Looks for what the processor writes into memory the card has copies of, without anybody saying so (for development): remembers what
/// the pages looked like when they were sent.
#[derive(Default)]
pub struct Check {
    pub on: AtomicBool,
    pages: Mutex<BTreeMap<usize, u64>>,
}
impl Check {
    const PAGE: usize = 4096;
    fn look(at: usize) -> u64 {
        // SAFETY: a page of the game's memory.
        unsafe { std::slice::from_raw_parts(at as *const u64, Self::PAGE / 8) }.iter().fold(0x9E37_79B9_7F4A_7C15u64, |h, w| (h ^ w).wrapping_mul(0x100_0000_01B3).rotate_left(29))
    }
    /// All of these bytes were sent.
    pub fn sent(&self, from: usize, to: usize) {
        if self.on.load(Relaxed) {
            let mut l = self.pages.lock();
            for p in (from & !(Self::PAGE - 1)..to).step_by(Self::PAGE) {
                // (Of a page only sent in part, the rest must have been sent before.)
                if p >= from && p + Self::PAGE <= to || l.contains_key(&p) {
                    l.insert(p, Self::look(p));
                }
            }
        }
    }
    pub fn forget(&self, from: usize, to: usize) {
        if self.on.load(Relaxed) {
            let mut l = self.pages.lock();
            let gone: Vec<usize> = l.range(from.saturating_sub(Self::PAGE - 1)..to).map(|x| *x.0).collect();
            gone.iter().for_each(|p| {
                l.remove(p);
            });
        }
    }
    /// Stretches that aren't what they were, as of now they are.
    pub fn changed(&self) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = Vec::new();
        for (p, h) in self.pages.lock().iter_mut() {
            let now = Self::look(*p);
            if now != *h {
                *h = now;
                match out.last_mut() {
                    Some(l) if l.1 == *p => l.1 += Self::PAGE,
                    _ => out.push((*p, p + Self::PAGE)),
                }
            }
        }
        out
    }
}

/// A thing that was leaked to be named freely.
struct Leaked<T: 'static + Sync>(&'static T);
impl<T: Sync> Drop for Leaked<T> {
    fn drop(&mut self) {
        // SAFETY: made by `Box::leak`; taken out long enough ago that nobody names it.
        drop(unsafe { Box::from_raw(self.0 as *const T as *mut T) });
    }
}

impl Work {
    pub fn new_image(&self, i: &'static Image) {
        self.waiting.lock().new.push(i);
    }
    pub fn pixels(&self, l: Vec<Pixels>) {
        self.waiting.lock().pixels.extend(l);
    }
    /// Memory of the game's on its way to its twin, as it is now.
    pub fn send(&self, g: &'static Gpu, p: &'static Piece, from: usize, to: usize) {
        let n = to - from;
        self.check.sent(from, to);
        if n <= FEW && (from | n).is_multiple_of(4) {
            // SAFETY: the game's memory.
            let words = unsafe { std::slice::from_raw_parts(from as *const u32, n / 4) }.to_vec();
            self.waiting.lock().few.push((p, (from - p.from) as u64, words));
            return;
        }
        let b = match g.staging_buffer(n as u64) {
            Ok(b) => Arc::new(b),
            Err(e) => return gpu::say(2, &format!("{} KB can't be sent: {e}", n >> 10)),
        };
        // SAFETY: the game's memory; the buffer is new and as large.
        unsafe { std::ptr::copy_nonoverlapping(from as *const u8, b.ptr(), n) };
        self.sent.fetch_add(n as u64, Relaxed);
        self.waiting.lock().bytes.push(Bytes { to: p, offset: (from - p.from) as u64, size: n as u64, from: b });
    }

    /// Something leaked that nobody finds any more.
    pub fn retire<T: 'static + Send + Sync>(&self, x: &'static T) {
        self.old.lock().push_back((self.frame.load(Relaxed), Box::new(Leaked(x))));
    }
    /// A frame has ended.
    pub fn next(&self) {
        let now = self.frame.fetch_add(1, Relaxed) + 1;
        let mut l = self.old.lock();
        let n = l.iter().take_while(|x| x.0 + KEPT <= now).count();
        let gone: Vec<_> = l.drain(..n).collect();
        drop(l);
        drop(gone);
    }

    /// Records all that waits.
    pub fn play(&self, c: &mut Commands) {
        let w = std::mem::take(&mut *self.waiting.lock());
        if w.new.is_empty() && w.pixels.is_empty() && w.bytes.is_empty() && w.few.is_empty() {
            return;
        }
        c.buffers(Access::All, Access::CopyTo);
        for i in &w.new {
            c.image(i, Access::Nothing, Access::CopyTo);
        }
        c.barriers();
        // (What isn't drawn or loaded yet is black, not what lay there before.)
        let sent = |i: &Image| w.pixels.iter().any(|p| std::ptr::eq(p.image, i));
        for i in w.new.iter().filter(|i| !sent(i)) {
            let d = i.desc;
            for mip in 0..d.mips {
                if d.usage & usage::DEPTH != 0 {
                    c.clear_depth(i, mip, 0, d.layers, Some(0.0), Some(0));
                } else if d.format.class() != FormatClass::Block {
                    c.clear_image(i, mip, 0, d.layers, [0.0; 4], false);
                }
            }
        }
        for p in &w.pixels {
            c.copy_to_image(&p.from, p.at, 0, 0, p.image, &p.region, false);
        }
        for b in &w.bytes {
            c.copy_buffer(&b.from, 0, &b.to.buffer, b.offset, b.size);
        }
        if !w.few.is_empty() && !w.bytes.is_empty() {
            c.buffers(Access::CopyTo, Access::CopyTo);
            c.barriers();
        }
        for (p, at, words) in &w.few {
            c.write_buffer(&p.buffer, *at, words);
        }
        c.buffers(Access::CopyTo, Access::All);
        c.barriers();
    }
}
