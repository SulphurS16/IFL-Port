//! Textures and targets: images made from the console's descriptions, found again by where they lie in the game's memory.
//!
//! An **image** stands for a stretch of that memory. A **look** is one way to read it: a T#, whose last word holds the look's number
//! from the moment the game gives it an address, so that a program's textures are found without searching. What the game changes in a
//! T# afterwards makes it another look, found by its words.

use crate::places::{Lies, Places};
use crate::formats;
use crate::work::{Pixels, Work};
use gnm::words::{Color, Depth, Texture, kind};
use gnm::{layout, tiling};
use gpu::{FormatClass, Gpu, IDENTITY, Image, ImageDesc, ImageKind, Region, Slots, View, ViewDesc, ViewKind, usage};
use parking_lot::{Condvar, Mutex, RwLock};
use shaders::{Class, Shape};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering::*};

/// How many looks there can be at a time.
const LOOKS: usize = 1 << 16;

/// What an image stands for.
pub struct Held {
    /// (Leaked: whoever names it names the other.)
    pub image: &'static Image,
    /// Where it lies in the game's memory.
    pub from: usize,
    pub to: usize,
    /// Where its stencil lies there (0: it has none).
    pub stencil: usize,
    /// The card draws or writes it; else its pixels came from the game's memory.
    pub drawn: bool,
    /// Which channel of the game's memory each of the image's holds (the numbers of the console's formats): some targets have red and
    /// blue the other way round there, ours never.
    order: [u32; 4],
    /// Its numbers count from the middle of their range in the game's memory (`formats::biased`).
    biased: usize,
    /// So many of the texture's largest levels aren't there (`Images::reduced`): the image's first one is this one of the game's.
    less: u32,
    /// Its pixels from the game's memory are on their way (whoever wants it before waits for that).
    sent: AtomicBool,
    pub number: u32,
    /// For the ones who make the commands, one for each (`play::SLOTS`): between which of its waits it was last read and written.
    pub read: [AtomicU32; crate::play::SLOTS],
    pub written: [AtomicU32; crate::play::SLOTS],
    targets: Mutex<Vec<(TargetKey, &'static Target)>>,
}
type TargetKey = (u32, u32, u32, gpu::Format);
/// Channels in their own places.
const PLAIN: [u32; 4] = [4, 5, 6, 7];

impl Drop for Held {
    fn drop(&mut self) {
        for (_, t) in self.targets.lock().drain(..) {
            // SAFETY: made by `Box::leak`, named only beside the image.
            drop(unsafe { Box::from_raw(t as *const Target as *mut Target) });
        }
        drop(unsafe { Box::from_raw(self.image as *const Image as *mut Image) });
    }
}
impl Held {
    /// One of the port's own, which no address of the game's leads to: for what goes with the frame's histories (`again`). It stays for good.
    pub(crate) fn ours(image: &'static Image, number: u32) -> &'static Held {
        Box::leak(Box::new(Held { image, from: 0, to: 0, stencil: 0, drawn: true, order: PLAIN, biased: 0, less: 0, sent: AtomicBool::new(true), number, read: std::array::from_fn(|_| AtomicU32::new(0)), written: std::array::from_fn(|_| AtomicU32::new(0)), targets: Mutex::default() }))
    }
    /// So many of its largest levels aren't there.
    pub fn less(&self) -> u32 {
        self.less
    }
    pub fn is_depth(&self) -> bool {
        self.image.desc.usage & usage::DEPTH != 0
    }
    /// How the game has it: how wide, how high, how many levels.
    fn own(&self) -> (u32, u32, u32) {
        let d = self.image.desc;
        (d.width << self.less, d.height << self.less, d.mips + self.less)
    }
}

/// A level of an image, to be drawn into.
pub struct Target {
    pub held: &'static Held,
    pub view: View,
    pub format: gpu::Format,
    pub width: u32,
    pub height: u32,
    pub layers: u32,
}

/// A depth map of the port's own (`Images::map_like`), and its entry in the card's table.
pub struct OwnMap {
    pub target: &'static Target,
    pub entry: u32,
    _view: View,
    _slots: Slots,
}
impl Drop for OwnMap {
    fn drop(&mut self) {
        // SAFETY: made by `Box::leak`; whoever drops it names it no more. (The card's own part goes once the card is done with it.)
        drop(unsafe { Box::from_raw(self.target.held as *const Held as *mut Held) });
    }
}

pub struct Look {
    words: [u32; 7],
    /// Its entry in the card's table.
    pub entry: u32,
    pub held: Option<&'static Held>,
    kind: u32,
    class: Class,
    _slots: Option<Slots>,
    _views: Vec<View>,
}
impl Look {
    /// What a program's image has to be taken for; `shape`, `storage`: what the program suggests.
    pub fn suits(&self, shape: Shape, storage: bool) -> (Shape, Class) {
        // (Whether an instruction names a layer stands in the code, so "array" stays as it is; an array read without one gives its
        // first layer.)
        let layered = matches!(shape, Shape::D2Array | Shape::Cube | Shape::CubeArray | Shape::D1Array);
        let s = match self.kind {
            kind::D3 => Shape::D3,
            kind::D1 | kind::D1_ARRAY => shape,
            kind::CUBE => match shape {
                Shape::D3 if storage => Shape::D2Array,
                Shape::D3 => Shape::Cube,
                Shape::D2Array if !storage => Shape::Cube,
                s => s,
            },
            _ if layered => Shape::D2Array,
            _ => Shape::D2,
        };
        (s, self.class)
    }
}

#[derive(Default)]
struct All {
    images: Places<&'static Held>,
    /// Depth images by where their stencil lies.
    stencils: BTreeMap<usize, &'static Held>,
    number: u32,
}
impl Lies for &'static Held {
    fn lies(&self) -> (usize, usize) {
        (self.from, self.to)
    }
    fn is(&self, other: &Self) -> bool {
        std::ptr::eq(*self, *other)
    }
}

pub struct Images {
    g: &'static Gpu,
    /// Addresses of targets, where there is nothing to read: what lies there is only ever drawn.
    targets: (usize, usize),
    /// Formats of targets that are read by their own passes (`Layout::looped`), and those found to be so without standing there, each told once.
    looped: &'static [gpu::Format],
    /// What of the pixels stands on the processor's side.
    side: crate::Side,
    found: Mutex<Vec<gpu::Format>>,
    all: RwLock<All>,
    looks: Box<[AtomicPtr<Look>]>,
    by_words: RwLock<crate::quick::QuickMap<[u32; 7], u32>>,
    /// The same by where their pixels lie.
    by_place: Mutex<BTreeMap<usize, Vec<([u32; 7], u32)>>>,
    /// Numbers of looks being made, each by one thread.
    making: Mutex<Vec<u32>>,
    /// A look is made, or an image's pixels are on their way.
    made: Condvar,
    /// Numbers given back.
    free: Mutex<Vec<u32>>,
    next: AtomicU32,
    /// There is no number left, and it was told.
    full: AtomicBool,
    /// What a T# of nothing leads to.
    nothing: &'static Look,
    pub bytes: AtomicU64,
    /// Large textures come without their largest level, for cards with little memory: what is loaded from then on. (Block-compressed ones with levels down to small
    /// ones, seen on surfaces: what the interface is made of has no such levels, and what reflections are taken from is read by the levels' numbers.)
    pub reduced: AtomicBool,
    /// Where textures begin that are put together on the card (`put_together`).
    together: Mutex<Vec<usize>>,
    /// Counts each image added to the table or taken out of it: a target found before stands while this is the same (`List`).
    pub changes: AtomicU64,
}

/// From which of its levels on a texture may be read, in steps of a 256th: these bits of a T#'s second word.
const LEAST: u32 = 0xFFF << 8;

/// What a look is found by: a T#'s words but for the least level, which no look goes by (each shows all the levels there are). The engine moves that in every frame for half a
/// second when a place's larger textures come or go (0x11a510: from 1 down to 0, or back up). Until 2026-12-29 each step made another look that showed the same, up to
/// 256 for each texture and more the faster the frames came: after some minutes of running through the city all 65,536 were taken, and textures that came then stayed blank.
fn words7(w: &[u32; 8]) -> [u32; 7] {
    [w[0], w[1] & !LEAST, w[2], w[3], w[4], w[5], w[6]]
}

impl Images {
    pub fn new(g: &'static Gpu, targets: (usize, usize), looped: &'static [gpu::Format], side: crate::Side) -> Images {
        g.empty_slots(0, g.table_size());
        let slots = g.slots(2).ok();
        let nothing: &'static Look = Box::leak(Box::new(Look { words: [0; 7], entry: slots.as_ref().map_or(0, |s| s.first), held: None, kind: kind::D2, class: Class::Float, _slots: slots, _views: Vec::new() }));
        let looks: Box<[AtomicPtr<Look>]> = (0..LOOKS).map(|_| AtomicPtr::new(std::ptr::null_mut())).collect();
        Images { g, targets, looped, side, found: Mutex::default(), all: RwLock::default(), looks, by_words: RwLock::default(), by_place: Mutex::default(), making: Mutex::default(), made: Condvar::new(), free: Mutex::default(), next: AtomicU32::new(1), full: AtomicBool::new(false), nothing, bytes: AtomicU64::new(0),
            reduced: AtomicBool::new(false), together: Mutex::default(), changes: AtomicU64::new(0) }
    }

    /// What an image that is drawn to is used for besides: read by its own passes too, if it is one of those (`usage::OWN`).
    fn own(&self, format: gpu::Format) -> u32 {
        if self.g.caps.loops && self.looped.contains(&format) { usage::OWN } else { 0 }
    }
    /// A draw reads what it draws to, and the image wasn't made for that: told once for each format, so that it gets into `Layout::looped`.
    #[cold]
    pub fn found_looped(&self, h: &Held, by: &str) {
        let f = h.image.desc.format;
        let mut l = self.found.lock();
        if !l.contains(&f) {
            l.push(f);
            gpu::say(1, &format!("targets of the format {f:?} are read by their own passes ({}x{}, by {by})", h.image.desc.width, h.image.desc.height));
        }
    }

    /// The textures that begin there are put together on the card (`gnm::record::Piecework`): the game's memory has nothing for them.
    pub fn put_together(&self, places: &[usize]) {
        *self.together.lock() = places.to_vec();
    }
    /// The number of a T#, for its last word. Nothing is made of it yet.
    pub fn number(&self, w: &[u32; 8]) -> u32 {
        let k = words7(w);
        if let Some(n) = self.by_words.read().get(&k) {
            return *n;
        }
        let mut l = self.by_words.write();
        if let Some(n) = l.get(&k) {
            return *n;
        }
        let n = self.free.lock().pop().unwrap_or_else(|| self.next.fetch_add(1, Relaxed));
        if n as usize >= LOOKS {
            // (Told once until some go: a frame asks for them hundreds of times.)
            if !self.full.swap(true, Relaxed) {
                gpu::say(2, &format!("there are more textures than there is room for ({LOOKS}): those that come now stay blank until others go"));
            }
            return 0;
        }
        l.insert(k, n);
        self.by_place.lock().entry(Texture(*w).place()).or_default().push((k, n));
        n
    }

    /// What a T# shows.
    #[inline]
    pub fn look(&self, w: &[u32; 8], k: &Work) -> &'static Look {
        if let Some(p) = self.looks.get(w[7] as usize) {
            // SAFETY: looks stay for some frames after they are taken out.
            if let Some(l) = unsafe { p.load(Acquire).as_ref() } {
                if l.words == words7(w) {
                    return l;
                }
            }
        }
        self.search(w, k)
    }
    #[cold]
    fn search(&self, w: &[u32; 8], k: &Work) -> &'static Look {
        // (A texture that has no memory yet, as a movie's before its first picture, shows nothing: there is nothing to read.)
        if w[..7] == [0; 7] || Texture(*w).format().data() == 0 || Texture(*w).kind() < kind::D1 || Texture(*w).place() == 0 {
            return self.nothing;
        }
        let n = self.number(w);
        // (No room for it: made all the same it would keep its places in the card's table for good, as nobody could find it again to take it out.)
        if n == 0 {
            return self.nothing;
        }
        // SAFETY: as above.
        if let Some(l) = unsafe { self.looks[n as usize].load(Acquire).as_ref() } {
            return l;
        }
        // One thread makes it; whoever wants the same one waits for that, and nobody else.
        {
            let mut m = self.making.lock();
            while m.contains(&n) {
                self.made.wait(&mut m);
            }
            m.push(n);
        }
        struct Done<'a>(&'a Images, u32);
        impl Drop for Done<'_> {
            fn drop(&mut self) {
                let mut m = self.0.making.lock();
                if let Some(i) = m.iter().position(|n| *n == self.1) {
                    m.swap_remove(i);
                }
                drop(m);
                self.0.made.notify_all();
            }
        }
        let _done = Done(self, n);
        if let Some(l) = unsafe { self.looks[n as usize].load(Acquire).as_ref() } {
            return l;
        }
        let l = match self.make(w, k) {
            Ok(l) => l,
            Err(e) => {
                gpu::say(1, &format!("a texture {w:08x?} can't be shown: {e}"));
                Look { words: words7(w), entry: self.nothing.entry, held: None, kind: Texture(*w).kind(), class: Class::Float, _slots: None, _views: Vec::new() }
            }
        };
        let l: &'static Look = Box::leak(Box::new(l));
        self.looks[n as usize].store(l as *const Look as *mut Look, Release);
        l
    }

    /// Waits until an image's pixels are on their way.
    fn wait_sent(&self, x: &Held) {
        if !x.sent.load(Acquire) {
            let mut m = self.making.lock();
            while !x.sent.load(Acquire) {
                self.made.wait(&mut m);
            }
        }
    }

    fn make(&self, w: &[u32; 8], k: &Work) -> Result<Look, String> {
        let t = Texture(*w);
        let f = t.format();
        let format = formats::format(f).ok_or_else(|| format!("format {}/{}", f.data(), f.number()))?;
        let at = t.place();
        let deep = t.kind() == kind::D3;
        let of_depth = if f.data() == 1 { self.all.read().stencils.get(&at).copied() } else { None };
        let (held, stencil) = match of_depth {
            Some(h) => (h, true),
            None => (self.behind(&t, format, at, k)?, false),
        };
        let d = held.image.desc;
        // (Its own entry, and one for samplers that take sRGB's curve off.)
        let slots = self.g.slots(2)?;
        self.g.empty_slots(slots.first, 2);
        let curved = format.srgb_pair().filter(|p| p.0 == format).map_or(format, |p| p.1);
        let [first, last] = t.shown_slices();
        let (first, last) = if t.kind() == kind::CUBE || t.kind() >= kind::D1_ARRAY { (first.min(d.layers - 1), last.min(d.layers - 1)) } else { (first.min(d.layers - 1), first.min(d.layers - 1)) };
        let cube = t.kind() == kind::CUBE && d.cube;
        let layers = if cube { (last.max(first) + 1 - first).max(6).min(d.layers) / 6 * 6 } else { last.max(first) + 1 - first };
        let (mip, last_mip) = (t.first_level().saturating_sub(held.less).min(d.mips - 1), (t.mips() - 1).saturating_sub(held.less).min(d.mips - 1));
        let mips = last_mip.max(mip) + 1 - mip;
        let kinds: &[(ViewKind, u32)] = if deep {
            &[(ViewKind::D3, 1)]
        } else if cube && layers >= 6 {
            &[(ViewKind::Cube, 6), (ViewKind::CubeArray, layers)]
        } else {
            &[(ViewKind::D2, 1), (ViewKind::D2Array, layers)]
        };
        let (mut views, mut stores) = (Vec::new(), Vec::new());
        let depth = held.is_depth();
        // What a component reads of the game's memory, as a channel of ours.
        let swizzle = formats::swizzle(f).map(|c| if c > 3 { c } else { held.order.iter().position(|o| *o == 4 + c as u32).unwrap_or(c as usize) as u8 });
        for &(kind, n) in kinds {
            let v = ViewDesc { kind, format: if depth { d.format } else { format }, mip, mips, layer: first, layers: n, stencil, swizzle, usage: usage::SAMPLED };
            views.push((0, self.g.view(held.image, &v)?));
            let v = ViewDesc { format: if depth { d.format } else { curved }, ..v };
            views.push((1, self.g.view(held.image, &v)?));
        }
        if d.usage & usage::STORAGE != 0 && !depth {
            // (No card stores to sRGB: the same bytes without it.)
            let plain = format.srgb_pair().map_or(format, |p| p.0);
            for &kind in if deep { &[ViewKind::D3][..] } else { &[ViewKind::D2, ViewKind::D2Array] } {
                let n = if kind == ViewKind::D2Array { layers } else { 1 };
                stores.push(self.g.view(held.image, &ViewDesc { kind, format: plain, mip, mips: 1, layer: first, layers: n, stencil: false, swizzle: IDENTITY, usage: usage::STORAGE })?);
            }
        }
        let l: Vec<_> = views.iter().map(|(i, v)| (slots.first + i, v, false)).chain(stores.iter().map(|v| (slots.first, v, true))).collect();
        self.g.put(&l);
        let views = views.into_iter().map(|v| v.1).chain(stores).collect();
        let class = match f.number() {
            gnm::format::number::UINT => Class::Uint,
            gnm::format::number::SINT => Class::Int,
            _ => Class::Float,
        };
        Ok(Look { words: words7(w), entry: slots.first, held: Some(held), kind: t.kind(), class, _slots: Some(slots), _views: views })
    }

    /// The image a T# shows: one that is there, or a new one with its pixels on their way.
    fn behind(&self, t: &Texture, format: gpu::Format, at: usize, k: &Work) -> Result<&'static Held, String> {
        let mut all = self.all.write();
        let deep = t.kind() == kind::D3;
        let (w, h, slices, mips) = (t.width(), t.height(), t.slices(), t.mips());
        let l = all.images.at(at);
        if !l.is_empty() {
            let family = |f: gpu::Format| if f.class() == FormatClass::Block { f.srgb_pair().map_or(f, |p| p.0) } else { f.family() };
            let fits = |x: &&Held| {
                let d = x.image.desc;
                let same = if x.is_depth() { format.0 == 41 } else { family(d.format) == family(format) && x.biased == formats::biased(t.format()) };
                let own = x.own();
                (own.0, own.1) == (w, h) && same && own.2 >= mips.min(t.first_level() + 1) && (deep == (d.kind == ImageKind::D3)) && (deep || d.layers >= t.shown_slices()[0] + 1)
            };
            // (The latest: what was made last at a place is what is meant.)
            if let Some(x) = l.iter().rev().find(|x| fits(x)).copied() {
                drop(all);
                self.wait_sent(x);
                return Ok(x);
            }
            if let Some(x) = l.iter().rev().find(|x| x.drawn) {
                let d = x.image.desc;
                gpu::say(1, &format!("image {}, {}x{} {}, is read as {w}x{h} {}", x.number, d.width, d.height, d.format.name(), format.name()));
            }
        }
        let block = format.is_block();
        // (Others look at the same bytes as another kind of number, with or without sRGB's curve: the whole family is allowed.)
        let biased = formats::biased(t.format());
        let made = if format.srgb_pair().is_none() && (block || format.family() == format || biased != 0) { format } else { format.family() };
        // (Its sides whole pairs of blocks, so that the smaller level is exactly half.)
        let flat = matches!(t.kind(), kind::D2 | kind::D2_ARRAY);
        let together = self.together.lock().contains(&at);
        let less = (self.reduced.load(Relaxed) && block && flat && mips >= 5 && (w.max(h) >= 1024 || together) && w % 8 == 0 && h % 8 == 0 && t.first_level() == 0) as u32;
        let d = ImageDesc {
            kind: if deep { ImageKind::D3 } else { ImageKind::D2 },
            format: made,
            width: w >> less,
            height: h >> less,
            depth: t.depth(),
            layers: if deep { 1 } else { slices },
            mips: mips - less,
            samples: 1,
            usage: usage::SAMPLED | if block || format.0 == 67 || biased != 0 { 0 } else { usage::STORAGE | usage::COLOR },
            cube: t.kind() == kind::CUBE,
        };
        let (bytes, _) = layout::size(t).ok_or("no such layout")?;
        if (self.targets.0..self.targets.1).contains(&at) {
            // (A look from before the picture got another size, or one that comes before the target itself.)
            return self.add(ImageDesc { width: w, height: h, mips, ..d }, at, at + bytes as usize, 0, Some(PLAIN), biased, 0, &mut all, k);
        }
        let x = self.add(d, at, at + bytes as usize, 0, None, biased, less, &mut all, k)?;
        // (Unpacking takes its time: others find their images meanwhile.)
        drop(all);
        // SAFETY: the game's memory, as long as it names the texture.
        let r = if together { self.black(x, k) } else { unsafe { self.send(x, t, at, k, None) } };
        let m = self.making.lock();
        x.sent.store(true, Release);
        drop(m);
        self.made.notify_all();
        r.map(|_| x)
    }

    #[allow(clippy::too_many_arguments)]
    fn add(&self, d: ImageDesc, from: usize, to: usize, stencil: usize, drawn: Option<[u32; 4]>, biased: usize, less: u32, all: &mut All, k: &Work) -> Result<&'static Held, String> {
        let image: &'static Image = Box::leak(Box::new(self.g.image(&d)?));
        self.bytes.fetch_add(image.bytes(), Relaxed);
        self.changes.fetch_add(1, Release);
        all.number += 1;
        let (drawn, order) = (drawn.is_some(), drawn.unwrap_or(PLAIN));
        let x: &'static Held = Box::leak(Box::new(Held { image, from, to, stencil, drawn, order, biased, less, sent: AtomicBool::new(drawn), number: all.number, read: Default::default(), written: Default::default(), targets: Mutex::default() }));
        k.new_image(image);
        if let Some(o) = all.images.before(to).iter().rev().find(|o| o.to > from && (o.drawn || drawn) && to - from >= 64 << 10) {
            let say = |x: &Held| format!("{} ({}x{}x{} {} at {:#x}{})", x.number, x.image.desc.width, x.image.desc.height, x.image.desc.layers, x.image.desc.format.name(), x.from, if x.drawn { "" } else { ", from a file" });
            gpu::say(1, &format!("image {} shares memory with {}", say(x), say(o)));
        }
        all.images.put(x);
        if stencil != 0 {
            all.stencils.insert(stencil, x);
        }
        Ok(x)
    }

    /// Pixels of a texture from the game's memory. `parts`: only those of its levels and layers that lie in these stretches of it.
    ///
    /// (The surroundings a place mirrors are one texture of 256 cubes, 174 MB. The game copies them there one by one, as packages bring them; until 2026-12-24 all of it was
    /// unpacked and sent again for each.)
    unsafe fn send(&self, x: &'static Held, t: &Texture, at: usize, k: &Work, parts: Option<&[(usize, usize)]>) -> Result<(), String> {
        let f = t.format();
        let (bits, side) = (f.bits_together(), if f.is_block() { 4 } else { 1 });
        let (bytes, deep) = (bits as usize / 8, t.kind() == kind::D3);
        let slices = if deep { 1 } else { x.image.desc.layers };
        let size = |v: u32, mip: u32| (v >> mip).max(1);
        // (All of it stands there but where the game copies cubes together one by one, and where pixels are asked for a second time.)
        let whole = |from: usize, to: usize| {
            let mut l = Vec::new();
            (self.side.there)(from, to, &mut |a, b| l.push((a, b)));
            l == [(from, to)]
        };
        let all_there = parts.is_none() && whole(at, at + x.to - x.from);
        if parts.is_none() && !all_there {
            self.black(x, k)?;
            if !(t.kind() == kind::CUBE && slices > 6) {
                (self.side.missed)(x.from, x.to);
                gpu::say(1, &format!("the pixels of a texture of {}x{}x{} {} at {at:#x} are asked for again, and aren't all there any more", x.image.desc.width, x.image.desc.height, slices, x.image.desc.format.name()));
            }
        }
        // Where each run of a level's layers goes.
        let (mut levels, mut all) = (Vec::new(), 0u64);
        for mip in x.less..x.image.desc.mips + x.less {
            let l = layout::level(t, mip).ok_or("no such level")?;
            let (w, h, d) = (size(t.width(), mip).div_ceil(side), size(t.height(), mip).div_ceil(side), if deep { size(t.depth(), mip) } else { 1 });
            let (base, one) = layout::place(t, mip, 0).ok_or("no such level")?;
            let wanted = |s: u32| {
                let from = at + (base + one * s as u64) as usize;
                let to = from + one as usize;
                parts.is_none_or(|p| p.iter().any(|p| p.0 < to && from < p.1)) && (all_there || whole(from, to))
            };
            let mut s = 0;
            while s < slices {
                let first = s;
                while s < slices && wanted(s) {
                    s += 1;
                }
                if s > first {
                    levels.push((mip, first, s - first, l, w, h, d, all));
                    all = (all + (w * h * d) as u64 * bytes as u64 * (s - first) as u64).next_multiple_of(16);
                } else {
                    s += 1;
                }
            }
        }
        if all == 0 {
            return Ok(());
        }
        let b = Arc::new(self.g.staging_buffer(all)?);
        // SAFETY: the buffer is new and mapped.
        let out = unsafe { std::slice::from_raw_parts_mut(b.ptr(), all as usize) };
        let mut l = Vec::new();
        for &(mip, first, layers, laid, w, h, d, to) in &levels {
            // (The image's own number for the level.)
            let own = mip - x.less;
            let flat = (w * h) as usize * bytes;
            let (pitch, rows) = (laid.pitch / side, laid.height / side);
            let thick = if deep { tiling::thickness(laid.mode as u8) } else { 1 };
            for s in 0..layers {
                let (from, n) = layout::place(t, mip, first + s).ok_or("no such slice")?;
                // SAFETY: the caller's promise.
                let src = unsafe { std::slice::from_raw_parts((at + from as usize) as *const u8, n as usize) };
                let dst = &mut out[to as usize + flat * (d * s) as usize..][..flat * d as usize];
                let mode = tiling::tile_mode(laid.mode as u8);
                if thick > 1 {
                    if !matches!(mode.array, tiling::ArrayMode::Tiled1D) {
                        return Err(format!("thick tiles of mode {}", laid.mode));
                    }
                    tiling::detile_thick_1d(src, dst, w, h, d, pitch, rows, bits, thick);
                } else {
                    let one = (pitch * rows) as usize * bytes;
                    for z in 0..d as usize {
                        tiling::detile_slice(&src[(one * z).min(src.len())..], &mut dst[flat * z..flat * (z + 1)], w, h, pitch, rows, bits, mode);
                    }
                }
            }
            // (Little-endian: the last byte of each number holds its top bit.)
            if x.biased != 0 {
                let n = flat * (d * layers) as usize;
                out[to as usize..][..n].iter_mut().skip(x.biased - 1).step_by(x.biased).for_each(|b| *b ^= 0x80);
            }
            let px = [size(t.width(), mip), size(t.height(), mip), d];
            l.push(Pixels { image: x.image, region: Region { mip: own, layer: first, layers, offset: [0; 3], size: px }, from: b.clone(), at: to });
        }
        k.sent.fetch_add(all, Relaxed);
        k.check.sent(x.from, x.to);
        k.pixels(l);
        // (A single cube of a package is copied among the others by the processor later on.)
        match parts {
            Some(p) => p.iter().for_each(|p| (self.side.sent)(p.0, p.1)),
            None if t.kind() == kind::CUBE => {}
            None => (self.side.sent)(x.from, x.to),
        }
        Ok(())
    }
    /// All of an image is black until something is sent. (Those in blocks can't be cleared as others can, and new ones hold what lay there before.)
    fn black(&self, x: &'static Held, k: &Work) -> Result<(), String> {
        let d = x.image.desc;
        if d.format.class() != gpu::FormatClass::Block {
            return Ok(());
        }
        let size = |v: u32, mip: u32| (v >> mip).max(1);
        let b = Arc::new(self.g.staging_buffer(d.width.div_ceil(4) as u64 * d.height.div_ceil(4) as u64 * 16)?);
        // SAFETY: the buffer is new and mapped.
        unsafe { std::ptr::write_bytes(b.ptr(), 0, b.size as usize) };
        let one = |mip: u32, layer: u32| Pixels { image: x.image, region: Region { mip, layer, layers: 1, offset: [0; 3], size: [size(d.width, mip), size(d.height, mip), 1] }, from: b.clone(), at: 0 };
        k.pixels((0..d.mips).flat_map(|m| (0..d.layers).map(move |l| (m, l))).map(|(m, l)| one(m, l)).collect());
        Ok(())
    }

    /// The image of a colour target; made if it isn't there.
    pub fn color(&self, c: &Color, k: &Work) -> Result<&'static Target, String> {
        let f = c.format();
        let format = formats::format(f).ok_or_else(|| format!("format {}/{}", f.data(), f.number()))?;
        let [w, h] = c.size();
        let [first, last] = c.slices();
        let at = (c.address() as usize) << 8;
        // Where each channel that is drawn goes. (What has fewer than four keeps them in their places; another channel than the first in
        // the only place there is would need other programs.)
        let order: [u32; 4] = if f.channel(3) >= 4 && f.channel(2) >= 4 { std::array::from_fn(|i| f.channel(i as u32)) } else { PLAIN };
        if order == PLAIN && f.channel(0) != 4 {
            return Err(format!("channels {}{}{}{} of format {}", f.channel(0), f.channel(1), f.channel(2), f.channel(3), f.data()));
        }
        let mut all = self.all.write();
        let fits = |x: &&'static Held| {
            let d = x.image.desc;
            x.drawn && !x.is_depth() && (d.width, d.height) == (w, h) && d.format.family() == format.family() && d.layers > last && x.order == order
        };
        if let Some(x) = all.images.at(at).iter().rev().find(|x| fits(x)) {
            return self.target(x, 0, first, last + 1 - first, format);
        }
        // A level of a texture.
        for x in all.images.over(at, at + 1).rev().filter(|x| !x.drawn && x.image.desc.usage & usage::COLOR != 0 && x.image.desc.format.family() == format.family()) {
            if let Some((mip, layer)) = self.place(x, c, at) {
                return self.target(x, mip, layer, 1, format);
            }
        }
        let made = if format.srgb_pair().is_none() && format.family() == format { format } else { format.family() };
        let bytes = layout::rows(w, h, f.bits()).slice as usize * (last + 1) as usize;
        let d = ImageDesc { kind: ImageKind::D2, format: made, width: w, height: h, depth: 1, layers: last + 1, mips: 1, samples: 1, usage: usage::SAMPLED | usage::COLOR | usage::STORAGE | self.own(made), cube: (last + 1) % 6 == 0 && w == h };
        let x = self.add(d, at, at + bytes, 0, Some(order), 0, 0, &mut all, k)?;
        self.target(x, 0, first, last + 1 - first, format)
    }
    /// Which level and layer of a texture a target's words name.
    fn place(&self, x: &Held, c: &Color, at: usize) -> Option<(u32, u32)> {
        let d = x.image.desc;
        let [w, h] = c.size();
        let mip = (0..d.mips).find(|m| ((d.width >> m).max(1), (d.height >> m).max(1)) == (w, h))?;
        // (Its T# isn't kept: how the texture lies follows from what any look at it says.)
        let t = self.described(x.from, d.width, d.height, d.mips)?;
        // (A level's layers lie one behind the other, all alike. Until 2026-12-25 each layer's place was worked out in turn, all levels before it too: where the engine puts the particles' pictures
        // together anew, thousands of targets one after the other, a frame waited 12 to 15 ms for that.)
        let (base, one) = layout::place(&t, mip, 0)?;
        let s = at.checked_sub(x.from + base as usize)? as u64;
        let layer = (one > 0 && s % one == 0).then(|| (s / one) as u32).filter(|l| *l < d.layers)?;
        layout::place(&t, mip, layer).map(|_| (mip, layer))
    }
    pub fn depth(&self, t: &Depth, k: &Work) -> Result<&'static Target, String> {
        let [w, h] = t.size();
        let [first, last] = t.slices();
        let at = (t.address() as usize) << 8;
        let stencil = if t.has_stencil() { (t.stencil_address() as usize) << 8 } else { 0 };
        let mut all = self.all.write();
        let fits = |x: &&'static Held| x.is_depth() && (x.image.desc.width, x.image.desc.height) == (w, h) && x.image.desc.layers > last && (stencil == 0 || x.stencil == stencil);
        let x = match all.images.at(at).iter().rev().find(|x| fits(x)) {
            Some(x) => *x,
            None => {
                let format = if stencil != 0 { gpu::Format(20) } else { gpu::Format::D32F };
                let bytes = layout::rows(w, h, 32).slice as usize * (last + 1) as usize;
                let d = ImageDesc { kind: ImageKind::D2, format, width: w, height: h, depth: 1, layers: last + 1, mips: 1, samples: 1, usage: usage::SAMPLED | usage::DEPTH | self.own(format), cube: (last + 1) % 6 == 0 && w == h };
                self.add(d, at, at + bytes, stencil, Some(PLAIN), 0, 0, &mut all, k)?
            }
        };
        self.target(x, 0, first, last + 1 - first, x.image.desc.format)
    }

    fn target(&self, x: &'static Held, mip: u32, layer: u32, layers: u32, format: gpu::Format) -> Result<&'static Target, String> {
        let key = (mip, layer, layers, format);
        let mut l = x.targets.lock();
        if let Some(t) = l.iter().find(|t| t.0 == key) {
            return Ok(t.1);
        }
        let d = x.image.desc;
        let v = ViewDesc { kind: if layers > 1 { ViewKind::D2Array } else { ViewKind::D2 }, format, mip, mips: 1, layer, layers, stencil: false, swizzle: IDENTITY, usage: if x.is_depth() { usage::DEPTH } else { usage::COLOR } | if d.usage & usage::OWN != 0 { usage::OWN | usage::SAMPLED } else { 0 } };
        let t: &'static Target = Box::leak(Box::new(Target { held: x, view: self.g.view(x.image, &v)?, format, width: (d.width >> mip).max(1), height: (d.height >> mip).max(1), layers }));
        l.push((key, t));
        Ok(t)
    }

    /// A depth map as large as one of the game's, that lies nowhere in its memory. (New: whoever uses it first makes it ready, from `Access::Nothing`.)
    pub fn map_like(&self, t: &Target) -> Result<OwnMap, String> {
        let d = ImageDesc { kind: ImageKind::D2, format: gpu::Format::D32F, width: t.width, height: t.height, depth: 1, layers: 1, mips: 1, samples: 1, usage: usage::SAMPLED | usage::DEPTH, cube: false };
        let image: &'static Image = Box::leak(Box::new(self.g.image(&d)?));
        let held: &'static Held = Box::leak(Box::new(Held {
            image, from: 0, to: 0, stencil: 0, drawn: true, order: PLAIN, biased: 0, less: 0, sent: AtomicBool::new(true), number: 0, read: Default::default(), written: Default::default(), targets: Mutex::default(),
        }));
        let target = self.target(held, 0, 0, 1, d.format)?;
        let slots = self.g.slots(1)?;
        let view = self.g.view(image, &ViewDesc { kind: ViewKind::D2, format: d.format, mip: 0, mips: 1, layer: 0, layers: 1, stencil: false, swizzle: IDENTITY, usage: usage::SAMPLED })?;
        self.g.put(&[(slots.first, &view, false)]);
        Ok(OwnMap { target, entry: slots.first, _view: view, _slots: slots })
    }

    /// All that is drawn: where it lies, its number, what it is.
    pub fn drawn(&self) -> Vec<(usize, u32, String)> {
        let all = self.all.read();
        all.images.all().filter(|x| x.drawn).map(|x| (x.from, x)).map(|(at, x)| (at, x.number, format!("{at:x}-{}x{}x{}-{}", x.image.desc.width, x.image.desc.height, x.image.desc.layers, x.image.desc.format.name()))).collect()
    }
    /// The image drawn last at a place, for showing it.
    pub fn at(&self, address: usize) -> Option<&'static Held> {
        self.all.read().images.at(address).iter().rev().find(|x| x.drawn).copied()
    }

    /// The textures from the game's memory that lie in a stretch of it.
    pub fn over(&self, from: usize, to: usize) -> Vec<&'static Held> {
        self.all.read().images.over(from, to).filter(|x| !x.drawn).collect()
    }
    /// A texture gets its pixels from the game's memory again: the processor wrote there (`parts`: just in these stretches).
    pub fn renew(&self, x: &'static Held, k: &Work, parts: Option<&[(usize, usize)]>) {
        let (width, height, mips) = x.own();
        let Some(t) = self.described(x.from, width, height, mips) else { return };
        // (Later pixels must not be overtaken by earlier ones.)
        self.wait_sent(x);
        // SAFETY: the game's memory, as long as it names the texture.
        if let Err(e) = unsafe { self.send(x, &t, x.from, k, parts) } {
            gpu::say(1, &format!("a texture's new pixels: {e}"));
        }
    }

    /// What the game says of the texture that begins there.
    fn described(&self, at: usize, width: u32, height: u32, mips: u32) -> Option<Texture> {
        let l = self.by_place.lock();
        l.get(&at)?.iter().map(|(k, _)| Texture([k[0], k[1], k[2], k[3], k[4], k[5], k[6], 0])).find(|t| (t.width(), t.height(), t.mips()) == (width, height, mips))
    }

    /// All that lay there is gone, or something else comes.
    pub fn forget(&self, from: usize, to: usize, k: &Work) {
        // (Mostly nothing lay there: the game gives memory back several times a frame, and writing's lock waits for all who read.)
        if self.all.read().images.over(from, to).next().is_none() && self.by_place.lock().range(from..to).next().is_none() {
            return;
        }
        let mut all = self.all.write();
        let gone: Vec<&'static Held> = all.images.over(from, to).collect();
        gone.iter().for_each(|x| all.images.take(x));
        if !gone.is_empty() {
            self.changes.fetch_add(1, Release);
        }
        // (Whoever reads the pixels just now must be done before something else lies there.)
        gone.iter().for_each(|x| self.wait_sent(x));
        // The looks at all that: those that begin there, and those at the images that go.
        let places: Vec<(usize, usize)> = std::iter::once((from, to)).chain(gone.iter().map(|g| (g.from, g.to))).chain(gone.iter().filter(|g| g.stencil != 0).map(|g| (g.stencil, g.stencil + 1))).collect();
        let mut looks = Vec::new();
        {
            let mut l = self.by_place.lock();
            for (a, b) in places {
                let there: Vec<usize> = l.range(a..b).map(|x| *x.0).collect();
                looks.extend(there.iter().filter_map(|p| l.remove(p)).flatten());
            }
        }
        if !looks.is_empty() {
            let mut l = self.by_words.write();
            for (w, _) in &looks {
                l.remove(w);
            }
            drop(l);
            for (_, n) in looks {
                let p = self.looks[n as usize].swap(std::ptr::null_mut(), AcqRel);
                // SAFETY: made by `Box::leak`.
                if let Some(x) = unsafe { p.as_ref() } {
                    k.retire(x);
                }
                self.free.lock().push(n);
            }
            self.full.store(false, Relaxed);
        }
        for x in gone {
            if x.stencil != 0 {
                all.stencils.remove(&x.stencil);
            }
            self.bytes.fetch_sub(x.image.bytes(), Relaxed);
            k.retire(x);
        }
    }
    /// What there is, by kind and size, the most memory first (for development): how many, and their megabytes.
    pub fn told(&self) -> Vec<String> {
        let mut by: BTreeMap<(bool, u32, String), (usize, u64)> = BTreeMap::new();
        for x in self.all.read().images.all() {
            let d = x.image.desc;
            let side = d.width.max(d.height);
            let e = by.entry((x.drawn, side.next_power_of_two(), format!("{}{}", d.format.name(), if d.layers > 1 { " in layers" } else if d.kind == ImageKind::D3 { " deep" } else { "" }))).or_default();
            (e.0, e.1) = (e.0 + 1, e.1 + x.image.bytes());
        }
        let mut l: Vec<_> = by.into_iter().collect();
        l.sort_by_key(|x| std::cmp::Reverse(x.1.1));
        // (And the looks: there is one for most images. Those that lie at the same place differ in these bits of their words.)
        let (mut looks, mut several, mut differ) = (0, 0, [0u32; 7]);
        let places = self.by_place.lock();
        for at in places.values() {
            looks += at.len();
            several += (at.len() > 1) as usize;
            at.iter().for_each(|x| (0..7).for_each(|i| differ[i] |= x.0[i] ^ at[0].0[i]));
        }
        let looks = format!("{looks} looks at {} places, several at {several} of them, which differ in the bits {differ:08x?}", places.len());
        std::iter::once(looks).chain(l.into_iter().map(|((drawn, side, kind), (n, b))| format!("{} up to {side}: {n} of {kind}, {} MB", if drawn { "drawn" } else { "from files" }, b >> 20))).collect()
    }
    pub fn count(&self) -> (usize, usize) {
        (self.all.read().images.all().count(), self.by_words.read().len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A texture that comes in step by step is one look at every step; what shows something else is another.
    #[test]
    fn found_by_what_it_shows() {
        // (Out of a log: BC4, 512 by 512, ten levels.)
        let t = [0x5026_f08cu32, 0x0260_0000, 0x003f_c1ff, 0x96d9_0324, 0x003f_e000, 0, 0, 0];
        let at = |least: u32| [t[0], t[1] | least << 8, t[2], t[3], t[4], t[5], t[6], 7];
        assert!((0..=0xFFF).all(|l| words7(&at(l)) == words7(&t)));
        let (a, b) = (Texture(at(0x100)), Texture([words7(&t)[0], words7(&t)[1], t[2], t[3], t[4], t[5], t[6], 0]));
        assert_eq!((a.place(), a.format(), a.kind(), a.width(), a.height(), a.mips(), a.first_level()), (b.place(), b.format(), b.kind(), b.width(), b.height(), b.mips(), b.first_level()));
        // Every other bit still counts.
        for i in 0..7 {
            for bit in (0..32).filter(|b| i != 1 || !(8..20).contains(b)) {
                let mut o = t;
                o[i] ^= 1 << bit;
                assert_ne!(words7(&o), words7(&t), "word {i}, bit {bit}");
            }
        }
    }
}
