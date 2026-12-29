//! Where the game's memory lies for the card. Two kinds: memory the card reads where it is (what the processor writes anew all the
//! time), and memory that was the console's card's own. That has a map of its own in video memory, with the same distances between any
//! two things in it (the game may reckon with them), and memory only behind what the card is told to use.
//!
//! Memory is looked up by pages, so finding a buffer takes a few instructions.

use crate::work::Work;
use gpu::{Buffer, Gpu, Wide};
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering::*};

thread_local! {
    /// Set while a package's things are made ready (`ready` counts that apart).
    pub static LOADING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub const PAGE: usize = 64 << 10;

/// A stretch of the game's memory and where the card has it.
pub struct Piece {
    pub from: usize,
    pub to: usize,
    pub buffer: Buffer,
    /// Video memory of its own: what the processor writes must be sent.
    pub twin: bool,
}
impl Piece {
    #[inline]
    pub fn card(&self, address: usize) -> u64 {
        self.buffer.address + (address - self.from) as u64
    }
}

struct Region {
    from: usize,
    to: usize,
    /// Its first page among all.
    page: usize,
    own: bool,
}
impl Region {
    fn pages(&self, from: usize, to: usize) -> std::ops::Range<usize> {
        self.page + (from - self.from) / PAGE..self.page + (to - self.from).div_ceil(PAGE)
    }
}

/// The map of what was the console's card's own memory.
struct Own {
    piece: &'static Piece,
    /// To put memory behind it; None: there is memory behind all of it.
    wide: Option<Wide>,
    /// Pages that have memory.
    backed: Vec<bool>,
    /// Stretches nothing lies in any more: from; to, a number of its own, whether what is behind them is on its way back.
    left: BTreeMap<usize, (usize, u64, bool)>,
    count: u64,
}
/// Once this program uses so much of what the system leaves it of the card (tenths), memory behind what has left goes back. Until then all of it stays, for whatever comes to the same places. (Each time
/// some is put behind pages or taken away the driver takes up to some tens of milliseconds, and whoever asks it for anything else waits meanwhile: the main thread for a picture, the sender for its queue.
/// So it was in another port of the author's, a run through the city stood still for it twenty times in 150 s. From 2026-12-25 to 28 only 256 MB stayed here.)
const TIGHT: u64 = 7;
/// So much of the card is left for all else where all of this memory is taken from the start.
const LEAVES: u64 = 7 << 30;

pub struct Space {
    g: &'static Gpu,
    regions: Vec<Region>,
    /// What each page is part of; none: not there (yet), or the game's bytes there are others now.
    pages: Box<[AtomicPtr<Piece>]>,
    /// Those the card reads where they are, by where they begin.
    pieces: Mutex<BTreeMap<usize, &'static Piece>>,
    /// Pages the card wrote something of, by its programs, that is there still (`written_exactly`).
    written: Box<[AtomicBool]>,
    /// The card's programs wrote bones (never seen).
    pub writes_bones: AtomicBool,
    /// The stretches themselves, from and to: what lies there is never carried along with draws (`List`), until the processor begins that memory anew (`begun_anew`).
    written_exactly: Mutex<Vec<(usize, usize)>>,
    /// How many times a stretch was new there.
    pub written_anew: AtomicU64,
    own: Mutex<Own>,
    /// What is made ready together around an address: from, to, in whole pages. And what of the memory stands on the processor's side.
    taken: fn(usize) -> Option<(usize, usize)>,
    side: crate::Side,
    /// Bytes of video memory behind the map.
    pub twins: AtomicU64,
    /// Bytes of it that went back so far.
    pub returned: AtomicU64,
    /// Microseconds spent making memory ready for the card: while packages were loaded, and when something first drew with it.
    pub readied: [AtomicU64; 2],
}

impl Space {
    /// `shared`, `own`: stretches of addresses. Nothing need be there yet.
    pub fn new(g: &'static Gpu, shared: &[(usize, usize)], own: (usize, usize), taken: fn(usize) -> Option<(usize, usize)>, side: crate::Side) -> Result<Space, String> {
        let mut page = 0;
        let regions: Vec<_> = shared
            .iter()
            .map(|r| (*r, false))
            .chain([(own, true)])
            .map(|((from, to), own)| {
                let r = Region { from, to, page, own };
                page += (to - from).div_ceil(PAGE);
                r
            })
            .collect();
        let size = (own.1 - own.0) as u64;
        // (A card with room for it has all of the memory from the start: nothing of it comes and goes in play. In one piece where its driver hands out pieces that large, some give no more than 2 GiB, else
        // behind the pages of a buffer that begins empty. `IFL_SPREAD`, to compare: `0` in one piece, `all` behind all pages, `1` only where used.)
        let ample = g.memory_budget().is_some_and(|(budget, used)| budget.saturating_sub(used) >= size + LEAVES);
        let (whole, full) = match std::env::var("IFL_SPREAD").as_deref() {
            Ok("0") => (true, true),
            Ok(v) => (false, v == "all"),
            _ => (ample && g.caps.largest >= size, ample),
        };
        let one = if whole { g.buffer(size).inspect_err(|e| gpu::say(1, &format!("the card has no room for all of the game's memory in one piece: {e}"))).ok() } else { None };
        let (buffer, wide) = if let Some(b) = one {
            gpu::say(0, &format!("all {} MiB of the game's memory on the card are there from the start", size >> 20));
            (b, None)
        } else if g.caps.sparse {
            let (b, w) = g.wide(size)?;
            if !(PAGE as u64).is_multiple_of(w.page) {
                return Err(format!("the device's pages are {} KiB", w.page >> 10));
            }
            let pieces: Vec<(u64, u64)> = (0..size.div_ceil(1 << 30)).map(|i| (i << 30, ((i + 1) << 30).min(size) - (i << 30))).collect();
            if full && pieces.iter().all(|(at, n)| g.back(&w, &b, *at, *n).inspect_err(|e| gpu::say(1, &format!("the card has no memory for all of the game's: {e}"))).is_ok()) {
                gpu::say(0, &format!("all {} MiB of the game's memory on the card are there from the start, in {} pieces", size >> 20, pieces.len()));
                Box::leak(Box::new(w));
                (b, None)
            } else {
                (b, Some(w))
            }
        } else {
            // (All of it from the start, where a device can't do with less.)
            gpu::say(1, &format!("the device can't leave parts of buffers empty: {} MiB are taken at once", size >> 20));
            (g.buffer(size)?, None)
        };
        let piece: &'static Piece = Box::leak(Box::new(Piece { from: own.0, to: own.1, buffer, twin: true }));
        let n = (own.1 - own.0).div_ceil(PAGE);
        let backed = vec![wide.is_none(); n];
        Ok(Space { g, regions, pages: (0..page).map(|_| AtomicPtr::new(std::ptr::null_mut())).collect(), written: (0..page).map(|_| AtomicBool::new(false)).collect(), writes_bones: AtomicBool::new(false), written_exactly: Mutex::default(), written_anew: AtomicU64::new(0), pieces: Mutex::default(), own: Mutex::new(Own { piece, wide, backed, left: BTreeMap::new(), count: 0 }), taken, side, twins: AtomicU64::new(0), returned: AtomicU64::new(0), readied: Default::default() })
    }

    fn region(&self, address: usize) -> Option<&Region> {
        self.regions.iter().find(|r| (r.from..r.to).contains(&address))
    }
    /// The card's programs write these bytes, where the card reads memory across the bus. True the first time it is so since that memory was begun anew.
    pub fn card_writes(&self, from: usize, to: usize) -> bool {
        let Some(r) = self.region(from).filter(|r| !r.own) else { return false };
        let mut l = self.written_exactly.lock();
        if l.iter().any(|w| w.0 <= from && to <= w.1) {
            return false;
        }
        l.push((from, to));
        r.pages(from, to.min(r.to)).for_each(|i| self.written[i].store(true, Release));
        self.written_anew.fetch_add(1, Relaxed);
        true
    }
    /// Whether the card's programs wrote any of these bytes since the processor last began that memory anew.
    #[inline]
    pub fn card_wrote(&self, from: usize, to: usize) -> bool {
        self.region(from).is_some_and(|r| r.pages(from, to.min(r.to)).any(|i| self.written[i].load(Acquire))) && self.written_exactly.lock().iter().any(|w| w.0 < to && from < w.1)
    }
    /// The processor writes this memory from its beginning on, as each frame does with its part of the engine's pools: what the card wrote there is nobody's any more. (Until 2026-12-25 whole
    /// pages counted as the card's for good once it had written a few bytes there. In a pool where everything lies elsewhere in each frame those pages became more and more: the first place of
    /// a tour read 609 KB a frame across the bus at its beginning and 1,057 at its end, and in one arena the list of reflection boxes, which every point of the lights' step goes through, was
    /// among them: 2.2 ms of the card's time instead of 0.8.)
    pub fn begun_anew(&self, from: usize, to: usize) {
        let Some(r) = self.region(from).filter(|r| !r.own) else { return };
        let mut l = self.written_exactly.lock();
        let gone: Vec<(usize, usize)> = l.extract_if(.., |w| w.0 >= from && w.1 <= to).collect();
        for g in &gone {
            r.pages(g.0, g.1.min(r.to)).for_each(|i| self.written[i].store(false, Release));
        }
        // (Pages others of them lie on still.)
        if !gone.is_empty() {
            l.iter().filter(|w| self.region(w.0).is_some_and(|x| std::ptr::eq(x, r))).for_each(|w| r.pages(w.0, w.1.min(r.to)).for_each(|i| self.written[i].store(true, Release)));
        }
    }
    /// Whether the card reads there at all (not where targets lie, which have no memory).
    pub fn known(&self, address: usize) -> bool {
        self.region(address).is_some()
    }
    /// Whether memory there was the console's card's own.
    pub fn own(&self, address: usize) -> bool {
        self.region(address).is_some_and(|r| r.own)
    }

    /// The piece an address lies in, made ready if it isn't yet; None: the card can't reach it.
    #[inline]
    pub fn find(&self, address: usize, w: &Work) -> Option<&'static Piece> {
        let r = self.region(address)?;
        let p = self.pages[r.page + (address - r.from) / PAGE].load(Acquire);
        // SAFETY: pieces stay for good.
        if let Some(p) = unsafe { p.as_ref() } {
            return Some(p);
        }
        if r.own { self.ready(address, r, w) } else { None }
    }

    /// The same for so many bytes from there on: they may go on into what is made ready apart.
    #[inline]
    pub fn find_all(&self, address: usize, bytes: usize, w: &Work) -> Option<&'static Piece> {
        let p = self.find(address, w)?;
        // (Longer than anything the game draws with: a description of all there is. What lies there is found by who uses it.)
        const WHOLE: usize = 64 << 20;
        let last = address + bytes.max(1) - 1;
        if p.twin
            && bytes < WHOLE
            && let Some(r) = self.region(address)
        {
            // (Every buffer of every draw comes by here: the region once, then a look at each page.)
            let page = |at: usize| (at - r.from) / PAGE;
            for i in page(address) + 1..=page(last.min(r.to - 1)) {
                if self.pages[r.page + i].load(Acquire).is_null() {
                    self.find(r.from + i * PAGE, w);
                }
            }
        }
        Some(p)
    }

    fn put(&self, r: &Region, p: &'static Piece) {
        self.pages[r.pages(p.from, p.to)].iter().for_each(|x| x.store(p as *const Piece as *mut Piece, Release));
    }
    /// The game's address (or the frame's records') the card has at one of its own.
    pub fn host(&self, card: u64) -> Option<usize> {
        let l = self.pieces.lock();
        let p = l.values().find(|p| (p.buffer.address..p.buffer.address + (p.to - p.from) as u64).contains(&card))?;
        Some(p.from + (card - p.buffer.address) as usize)
    }
    /// All pieces the card reads where they are.
    pub fn all(&self) -> Vec<&'static Piece> {
        self.pieces.lock().values().copied().chain([self.own.lock().piece]).collect()
    }
    /// A piece made elsewhere, in a region of its own.
    pub fn add(&self, p: &'static Piece) {
        if let Some(r) = self.region(p.from) {
            self.pieces.lock().insert(p.from, p);
            self.put(r, p);
        }
    }

    /// Memory the card reads where it lies. Whole pages; nobody writes it while this runs.
    ///
    /// # Safety
    /// It stays as long as the program.
    pub unsafe fn share(&self, from: usize, size: usize) -> Result<(), String> {
        // SAFETY: the caller's promise.
        let buffer = unsafe { self.g.import(from as *mut u8, size as u64) }?;
        self.add(Box::leak(Box::new(Piece { from, to: from + size, buffer, twin: false })));
        Ok(())
    }

    /// Runs of pages of a stretch for which something holds.
    fn runs(&self, r: &Region, from: usize, to: usize, is: impl Fn(usize) -> bool) -> Vec<(usize, usize)> {
        let mut l: Vec<(usize, usize)> = Vec::new();
        for i in r.pages(from, to) {
            let at = r.from + (i - r.page) * PAGE;
            if is(i) {
                match l.last_mut() {
                    Some(x) if x.1 == at => x.1 += PAGE,
                    _ => l.push((at, at + PAGE)),
                }
            }
        }
        l
    }

    /// Everything of what the game took there, sent to the card where it isn't yet.
    #[cold]
    fn ready(&self, address: usize, r: &Region, w: &Work) -> Option<&'static Piece> {
        let t = std::time::Instant::now();
        let p = self.ready_now(address, r, w);
        let us = t.elapsed().as_micros() as u64;
        if LOADING.with(|l| l.get()) { &self.readied[0] } else { &self.readied[1] }.fetch_add(us, Relaxed);
        p
    }
    fn ready_now(&self, address: usize, r: &Region, w: &Work) -> Option<&'static Piece> {
        let mut o = self.own.lock();
        let gone = |i: usize| self.pages[i].load(Acquire).is_null();
        if !gone(r.page + (address - r.from) / PAGE) {
            return Some(o.piece);
        }
        let Some((from, to)) = (self.taken)(address) else {
            gpu::say(1, &format!("a buffer at {address:#x}, which nobody took"));
            return None;
        };
        // (What came there keeps the memory the one before it had.)
        o.left.retain(|a, x| x.0 <= from || *a >= to);
        let backed = &o.backed;
        for (a, b) in self.runs(r, from, to, |i| !backed[i - r.page]) {
            let wide = o.wide.as_ref()?;
            if let Err(e) = self.g.back(wide, &o.piece.buffer, (a - r.from) as u64, (b - a) as u64) {
                gpu::say(2, &format!("{} KB for buffers at {a:#x}: {e}", (b - a) >> 10));
                return None;
            }
            self.twins.fetch_add((b - a) as u64, Relaxed);
        }
        let all = r.pages(from, to);
        o.backed[all.start - r.page..all.end - r.page].fill(true);
        for (a, b) in self.runs(r, from, to, gone) {
            // (Where nothing stands on the processor's side, zeroes: the card itself writes there.)
            let (mut at, b) = (a, b.min(to));
            (self.side.there)(a, b, &mut |x, y| {
                if x > at {
                    w.zero(o.piece, at, x);
                }
                w.send(self.g, o.piece, x, y);
                at = y;
            });
            if b > at {
                w.zero(o.piece, at, b);
            }
        }
        self.pages[all].iter().for_each(|x| x.store(o.piece as *const Piece as *mut Piece, Release));
        Some(o.piece)
    }

    /// What lay there has left for good, and the card is through with it as far as the game knows. Where the card's memory is tight, what stands behind it goes back, once nothing that was
    /// recorded can reach for it any more: pictures between two frames are drawn from a frame's recordings after the game counts it as done. (Until 2026-12-24 it stayed, for whatever came to
    /// the same place: 478 MB in the city, 1.1 GB after nine missions.)
    pub fn leave(&'static self, from: usize, to: usize) {
        self.forget(from, to);
        if self.region(from).is_none_or(|r| !r.own) {
            return;
        }
        let mut o = self.own.lock();
        if o.wide.is_none() {
            return;
        }
        o.count += 1;
        let n = o.count;
        o.left.insert(from, (to, n, false));
        let tight = self.g.memory_budget().is_some_and(|(most, used)| used * 10 > most * TIGHT);
        if !tight {
            return;
        }
        // (All of it: those that left first go first.)
        let mut l: Vec<(u64, usize)> = o.left.iter().filter(|x| !x.1.2).map(|(from, x)| (x.1, *from)).collect();
        l.sort_unstable();
        for (n, from) in l {
            if let Some(x) = o.left.get_mut(&from) {
                x.2 = true;
            }
            self.g.later(Box::new(move || self.give_back(from, n)));
        }
    }
    fn give_back(&self, from: usize, n: u64) {
        let Some(r) = self.region(from) else { return };
        let mut guard = self.own.lock();
        let o = &mut *guard;
        // (Something else came there meanwhile.)
        let Some(&(to, _, _)) = o.left.get(&from).filter(|x| x.1 == n) else { return };
        o.left.remove(&from);
        let Some(wide) = &o.wide else { return };
        let to = (to - r.from).next_multiple_of(PAGE).min(r.to - r.from);
        match self.g.unback(wide, &o.piece.buffer, (from - r.from) as u64, to as u64) {
            Ok(l) => {
                for (at, size) in l {
                    o.backed[at as usize / PAGE..(at + size) as usize / PAGE].fill(false);
                    self.twins.fetch_sub(size, Relaxed);
                    self.returned.fetch_add(size, Relaxed);
                }
            }
            Err(e) => gpu::say(1, &e),
        }
    }
    /// The processor wrote there: the card gets the same, where it has the rest.
    pub fn wrote(&self, from: usize, to: usize, w: &Work) {
        let Some(r) = self.region(from).filter(|r| r.own) else { return };
        let o = self.own.lock();
        for (a, b) in self.runs(r, from, to, |i| !self.pages[i].load(Acquire).is_null()) {
            w.send(self.g, o.piece, a.max(from), b.min(to));
        }
    }
    /// All that lay there is gone, or something else comes: sent anew when it is used.
    pub fn forget(&self, from: usize, to: usize) {
        let Some(r) = self.region(from).filter(|r| r.own) else { return };
        let _o = self.own.lock();
        self.pages[r.pages(from, to)].iter().for_each(|x| x.store(std::ptr::null_mut(), Release));
    }
}
