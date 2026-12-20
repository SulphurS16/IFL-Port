//! Where the game's memory lies for the card. Two kinds: memory the card reads where it is (what the processor writes anew all the
//! time), and memory that was the console's card's own: of that, the buffers the card is told to use get a twin in its video memory.
//!
//! Memory is looked up by pages, so finding a buffer takes a few instructions.

use crate::work::Work;
use gpu::{Buffer, Gpu};
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering::*};

pub const PAGE: usize = 32 << 10;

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

pub struct Space {
    g: &'static Gpu,
    regions: Vec<Region>,
    pages: Box<[AtomicPtr<Piece>]>,
    /// By where they begin.
    pieces: Mutex<BTreeMap<usize, &'static Piece>>,
    /// What the game took its memory in: from, to. Whole pages, where the card has twins.
    taken: fn(usize) -> Option<(usize, usize)>,
    pub twins: AtomicU64,
}

impl Space {
    /// `shared`, `own`: stretches of addresses. Nothing need be there yet.
    pub fn new(g: &'static Gpu, shared: &[(usize, usize)], own: &[(usize, usize)], taken: fn(usize) -> Option<(usize, usize)>) -> Space {
        let mut page = 0;
        let regions: Vec<_> = shared
            .iter()
            .map(|r| (*r, false))
            .chain(own.iter().map(|r| (*r, true)))
            .map(|((from, to), own)| {
                let r = Region { from, to, page, own };
                page += (to - from).div_ceil(PAGE);
                r
            })
            .collect();
        Space { g, regions, pages: (0..page).map(|_| AtomicPtr::new(std::ptr::null_mut())).collect(), pieces: Mutex::default(), taken, twins: AtomicU64::new(0) }
    }

    fn region(&self, address: usize) -> Option<&Region> {
        self.regions.iter().find(|r| (r.from..r.to).contains(&address))
    }
    /// Whether memory there was the console's card's own.
    pub fn own(&self, address: usize) -> bool {
        self.region(address).is_some_and(|r| r.own)
    }

    /// The piece an address lies in, made if it isn't there yet; None: the card can't reach it.
    #[inline]
    pub fn find(&self, address: usize, w: &Work) -> Option<&'static Piece> {
        let r = self.region(address)?;
        let p = self.pages[r.page + (address - r.from) / PAGE].load(Acquire);
        // SAFETY: pieces stay for some frames after they are taken out.
        if let Some(p) = unsafe { p.as_ref() } {
            return Some(p);
        }
        if r.own { self.twin(address, r, w) } else { None }
    }

    fn put(&self, r: &Region, p: &'static Piece) {
        for i in (p.from - r.from) / PAGE..(p.to - r.from).div_ceil(PAGE) {
            self.pages[r.page + i].store(p as *const Piece as *mut Piece, Release);
        }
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
        let r = self.region(from).ok_or("memory outside of what was said")?;
        // SAFETY: the caller's promise.
        let buffer = unsafe { self.g.import(from as *mut u8, size as u64) }?;
        let p = Box::leak(Box::new(Piece { from, to: from + size, buffer, twin: false }));
        self.pieces.lock().insert(from, p);
        self.put(r, p);
        Ok(())
    }

    #[cold]
    fn twin(&self, address: usize, r: &Region, w: &Work) -> Option<&'static Piece> {
        let mut l = self.pieces.lock();
        let here = self.pages[r.page + (address - r.from) / PAGE].load(Acquire);
        // SAFETY: as in `find`.
        if let Some(p) = unsafe { here.as_ref() } {
            return Some(p);
        }
        let Some((from, to)) = (self.taken)(address) else {
            gpu::say(1, &format!("a buffer at {address:#x}, which nobody took"));
            return None;
        };
        let buffer = self.g.buffer((to - from) as u64).map_err(|e| gpu::say(2, &format!("{} KB for buffers at {from:#x}: {e}", (to - from) >> 10))).ok()?;
        let p: &'static Piece = Box::leak(Box::new(Piece { from, to, buffer, twin: true }));
        self.twins.fetch_add((to - from) as u64, Relaxed);
        w.send(self.g, p, from, to);
        l.insert(from, p);
        self.put(r, p);
        Some(p)
    }

    /// The processor wrote there: the card's twin gets the same.
    pub fn wrote(&self, from: usize, to: usize, w: &Work) {
        let l = self.pieces.lock();
        for p in l.range(..to).rev().map(|x| *x.1).take_while(|p| p.to > from) {
            if p.twin {
                w.send(self.g, p, from.max(p.from), to.min(p.to));
            }
        }
    }
    /// All that lay there is gone, or something else comes: twins go.
    pub fn forget(&self, from: usize, to: usize, w: &Work) {
        let mut l = self.pieces.lock();
        let gone: Vec<&'static Piece> = l.range(..to).rev().map(|x| *x.1).take_while(|p| p.to > from).filter(|p| p.twin).collect();
        for p in gone {
            l.remove(&p.from);
            let Some(r) = self.region(p.from) else { continue };
            for i in (p.from - r.from) / PAGE..(p.to - r.from).div_ceil(PAGE) {
                self.pages[r.page + i].store(std::ptr::null_mut(), Release);
            }
            self.twins.fetch_sub((p.to - p.from) as u64, Relaxed);
            w.retire(p);
        }
    }
}
