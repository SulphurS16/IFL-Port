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
    from: Source,
}
enum Source {
    Buffer(Arc<Buffer>),
    /// Few: they go along with the commands.
    Words(Vec<u32>),
    Zeroes,
}
impl Bytes {
    /// Where they go, by the card's addresses.
    fn span(&self) -> (u64, u64) {
        let from = self.to.buffer.address + self.offset;
        (from, from + self.size)
    }
}

/// Stretches of the card's memory, put together where they meet.
#[derive(Default)]
struct Spans(BTreeMap<u64, u64>);
impl Spans {
    fn meets(&self, (from, to): (u64, u64)) -> bool {
        self.0.range(..to).next_back().is_some_and(|x| *x.1 > from)
    }
    fn add(&mut self, (mut from, mut to): (u64, u64)) {
        while let Some((a, z)) = self.0.range(..=to).next_back().map(|x| (*x.0, *x.1)).filter(|x| x.1 >= from) {
            self.0.remove(&a);
            (from, to) = (from.min(a), to.max(z));
        }
        self.0.insert(from, to);
    }
}

/// Where what waits goes: the first and the last place of the card's memory, and whether images are among it.
#[derive(Clone, Copy)]
pub struct Bounds {
    pub from: u64,
    pub to: u64,
    pub images: bool,
}
impl Bounds {
    pub fn meet(&self, from: u64, to: u64) -> bool {
        from < self.to && self.from < to
    }
}
/// What a list reads and writes on the card, of what may meet something that waits: stretches of its memory, images; `all`: it may reach for anything.
#[derive(Default)]
pub struct Needs {
    pub bytes: Vec<(u64, u64)>,
    pub images: Vec<usize>,
    pub all: bool,
}

/// Things to be done on the card, taken to be recorded.
#[derive(Default)]
pub struct Waiting {
    new: Vec<&'static Image>,
    pixels: Vec<Pixels>,
    /// In the order the processor wrote them.
    bytes: Vec<Bytes>,
}

impl Waiting {
    /// What recording it writes: stretches of the card's memory, and images.
    pub fn targets(&self) -> (Vec<(u64, u64)>, Vec<usize>) {
        let b = self.bytes.iter().map(|x| x.span()).collect();
        let i = self.new.iter().map(|i| *i as *const Image as usize).chain(self.pixels.iter().map(|p| p.image as *const Image as usize)).collect();
        (b, i)
    }
    fn is_empty(&self) -> bool {
        self.new.is_empty() && self.pixels.is_empty() && self.bytes.is_empty()
    }
    /// Whether there is anything, and the bytes that go into memory of the game's.
    pub fn has(&self) -> (bool, u64) {
        (!self.is_empty(), self.bytes.iter().map(|b| b.size).sum())
    }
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
    /// Sent in lists on the main queue the card may not have done yet: stretches of its memory (from, to, 0) or images (0, 0, the
    /// image), each with the list's number. Work on the other queue that needs one waits for it.
    flying: Mutex<Vec<Flying>>,
}
/// Something on its way to the card in a list on the main queue (numbered as they are handed over).
#[derive(Clone, Copy)]
pub struct Flying {
    pub from: u64,
    pub to: u64,
    pub image: usize,
    pub job: u64,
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
    /// None: the page isn't there any more. (Places packages lay in let go of theirs.)
    fn look(at: usize) -> Option<u64> {
        let mut page = [0u8; Self::PAGE];
        let there = sys::memory::peek(at, &mut page);
        there.then(|| page.as_chunks::<8>().0.iter().fold(0x9E37_79B9_7F4A_7C15u64, |h, w| (h ^ u64::from_le_bytes(*w)).wrapping_mul(0x100_0000_01B3).rotate_left(29)))
    }
    /// All of these bytes were sent.
    pub fn sent(&self, from: usize, to: usize) {
        if self.on.load(Relaxed) {
            let mut l = self.pages.lock();
            for p in (from & !(Self::PAGE - 1)..to).step_by(Self::PAGE) {
                // (Of a page only sent in part, the rest must have been sent before.)
                if p >= from && p + Self::PAGE <= to || l.contains_key(&p) {
                    match Self::look(p) {
                        Some(h) => l.insert(p, h),
                        None => l.remove(&p),
                    };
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
        let mut l = self.pages.lock();
        l.retain(|p, h| {
            let Some(now) = Self::look(*p) else { return false };
            if now != *h {
                *h = now;
                match out.last_mut() {
                    Some(l) if l.1 == *p => l.1 += Self::PAGE,
                    _ => out.push((*p, p + Self::PAGE)),
                }
            }
            true
        });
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
            self.waiting.lock().bytes.push(Bytes { to: p, offset: (from - p.from) as u64, size: n as u64, from: Source::Words(words) });
            return;
        }
        let b = match g.staging_buffer(n as u64) {
            Ok(b) => Arc::new(b),
            Err(e) => return gpu::say(2, &format!("{} KB can't be sent: {e}", n >> 10)),
        };
        // SAFETY: the game's memory; the buffer is new and as large.
        unsafe { std::ptr::copy_nonoverlapping(from as *const u8, b.ptr(), n) };
        self.sent.fetch_add(n as u64, Relaxed);
        self.waiting.lock().bytes.push(Bytes { to: p, offset: (from - p.from) as u64, size: n as u64, from: Source::Buffer(b) });
    }

    /// Memory of the card's that is to hold zeroes.
    pub fn zero(&self, p: &'static Piece, from: usize, to: usize) {
        self.waiting.lock().bytes.push(Bytes { to: p, offset: (from - p.from) as u64, size: (to - from) as u64, from: Source::Zeroes });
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

    /// Where what waits goes, if anything does.
    pub fn waits(&self) -> Option<Bounds> {
        let l = self.waiting.lock();
        let (from, to) = l.bytes.iter().map(|b| b.span()).fold((u64::MAX, 0), |a, b| (a.0.min(b.0), a.1.max(b.1)));
        (!l.is_empty()).then_some(Bounds { from, to, images: !l.new.is_empty() || !l.pixels.is_empty() })
    }
    /// Records all that waits.
    pub fn play(&self, c: &mut Commands) {
        let w = std::mem::take(&mut *self.waiting.lock());
        self.record(c, w);
    }
    /// Takes all that waits for a list on the main queue, numbered `job` when it was handed over, and notes what it touches.
    pub fn take_on_main(&self, job: u64) -> Waiting {
        let mut l = self.waiting.lock();
        let w = std::mem::take(&mut *l);
        let mut f = self.flying.lock();
        f.extend(w.bytes.iter().map(|b| b.span()).map(|(from, to)| Flying { from, to, image: 0, job }));
        f.extend(w.new.iter().map(|i| Flying { from: 0, to: 0, image: *i as *const Image as usize, job }));
        f.extend(w.pixels.iter().map(|p| Flying { from: 0, to: 0, image: p.image as *const Image as usize, job }));
        w
    }
    /// Takes, for the main queue's list `job` while it is being made, what makes these images ready and sends them their pixels.
    pub fn take_images(&self, images: &[usize], job: u64) -> Waiting {
        let mut l = self.waiting.lock();
        let of = |i: &Image| images.contains(&(i as *const Image as usize));
        let w = Waiting { new: l.new.extract_if(.., |i| of(i)).collect(), pixels: l.pixels.extract_if(.., |p| of(p.image)).collect(), bytes: Vec::new() };
        let mut f = self.flying.lock();
        f.extend(w.new.iter().map(|i| Flying { from: 0, to: 0, image: *i as *const Image as usize, job }));
        f.extend(w.pixels.iter().map(|p| Flying { from: 0, to: 0, image: p.image as *const Image as usize, job }));
        w
    }
    /// Takes what a list on the other queue, handed over just now, needs of what waits, with what is still on its way in lists on the main queue
    /// (those up to `done` are finished). All else stays for the main queue's next list: that comes after the frame before, and after the
    /// pictures that follow it, whose programs still read what lies there now. (Until 2026-12-24 it took everything, and what the processor had
    /// written for the next frame could reach the card while a picture between was still drawn from the last one's memory: once the snow lay in the dark
    /// for one picture.) Where that queue can't write depth or stencil, what does so stays too: None if the list needs one of those images (it goes to
    /// the main queue then).
    /// (`needs`: None where nothing waited when the list was handed over.)
    pub fn take_apart(&self, done: u64, compute_only: bool, needs: Option<Needs>) -> Option<(Waiting, Vec<Flying>)> {
        let mut l = self.waiting.lock();
        let mut w = Waiting::default();
        if let Some(n) = needs {
            let depth = |i: &Image| compute_only && i.desc.usage & usage::DEPTH != 0;
            let wanted = |i: &Image| n.images.contains(&(i as *const Image as usize));
            if l.new.iter().copied().chain(l.pixels.iter().map(|p| p.image)).any(|i| depth(i) && wanted(i)) {
                return None;
            }
            let of = |i: &Image| (n.all || wanted(i)) && !depth(i);
            w.new = l.new.extract_if(.., |i| of(i)).collect();
            w.pixels = l.pixels.extract_if(.., |p| of(p.image)).collect();
            // (From the last written to the first: what an earlier one shares with a later one that goes has to go before it. Mostly little waits and less is
            // needed of it: then one look at each pair is quicker than putting the needs in order.)
            let mut going = Spans::default();
            let few = n.bytes.len() * l.bytes.len() <= 1 << 15;
            if !few {
                n.bytes.iter().for_each(|b| going.add(*b));
            }
            let mut goes = vec![false; l.bytes.len()];
            for (b, goes) in l.bytes.iter().zip(&mut goes).rev() {
                let s = b.span();
                if n.all || few && n.bytes.iter().any(|x| s.0 < x.1 && x.0 < s.1) || going.meets(s) {
                    *goes = true;
                    going.add(s);
                }
            }
            let mut goes = goes.into_iter();
            w.bytes = l.bytes.extract_if(.., |_| goes.next().unwrap_or(false)).collect();
        }
        let mut f = self.flying.lock();
        f.retain(|x| x.job > done);
        Some((w, f.clone()))
    }
    /// Records what was taken.
    pub fn record(&self, c: &mut Commands, w: Waiting) {
        if w.is_empty() {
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
        // (What goes to the same place twice goes in the order the processor wrote it.)
        let mut spans = Spans::default();
        for b in &w.bytes {
            if spans.meets(b.span()) {
                c.buffers(Access::CopyTo, Access::CopyTo);
                c.barriers();
                spans = Spans::default();
            }
            spans.add(b.span());
            match &b.from {
                Source::Buffer(from) => c.copy_buffer(from, 0, &b.to.buffer, b.offset, b.size),
                Source::Words(words) => c.write_buffer(&b.to.buffer, b.offset, words),
                Source::Zeroes => c.fill_buffer(&b.to.buffer, b.offset, b.size, 0),
            }
        }
        // (Those with a layout of their own go back into it.)
        w.new.iter().filter(|i| i.apart()).for_each(|i| c.image(i, Access::CopyTo, Access::All));
        c.buffers(Access::CopyTo, Access::All);
        c.barriers();
    }
}

#[cfg(test)]
mod tests {
    use super::Spans;

    #[test]
    fn stretches_put_together() {
        let mut s = Spans::default();
        [(10, 20), (40, 50), (30, 35)].into_iter().for_each(|x| s.add(x));
        assert_eq!([(0, 10), (0, 11), (20, 30), (19, 25), (34, 60), (50, 99)].map(|x| s.meets(x)), [false, true, false, true, true, false]);
        // (Those that touch become one, those within vanish.)
        [(20, 30), (12, 14), (49, 70)].into_iter().for_each(|x| s.add(x));
        assert_eq!(s.0.into_iter().collect::<Vec<_>>(), [(10, 35), (40, 70)]);
    }
}
