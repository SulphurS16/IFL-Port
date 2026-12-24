//! The engine's targets: one function makes them all. Ours have none of the console's compression and lie in rows; what is drawn into
//! them lies in the card's own memory, theirs is only for what the game itself reads or writes there.

use crate::graphics::number;
use gnm::words::{self, Color, Depth};
use gnm::{Format, Texture};
use host::{for_game, ours, theirs};
use std::sync::Mutex;

/// One target, or the depth buffer, of an object.
#[repr(C)]
pub struct Target {
    pub color: Color,
    color_sizes: [u32; 3],
    pub depth: Depth,
    depth_sizes: [u32; 3],
    /// What programs read it by.
    pub read: Texture,
    pub read_stencil: Texture,
    pub flags: u32,
}
/// Targets that are bound together.
#[repr(C)]
pub struct Targets {
    pub width: u32,
    pub height: u32,
    /// Which of the engine's sizes (none: -1).
    kind: i32,
    pub layers: u32,
    depth_layers: u32,
    /// The part of them that is used, from -1 to 1.
    part: [f32; 4],
    mask: u32,
    pub all: [Target; 9],
    pub count: i32,
    colors: i32,
    shared: i32,
    pub depth: i32,
    tag: u32,
}
const _: () = assert!(std::mem::size_of::<Target>() == 0xd0 && std::mem::offset_of!(Targets, count) == 0x778 && std::mem::size_of::<Targets>() == 0x78c);

/// What a target is, by its flags.
mod flag {
    pub const DEPTH: u32 = 2;
    /// Shares the memory of the display's target, or of another.
    pub const THE_DISPLAYS: u32 = 8;
    pub const ANOTHERS: u32 = 0x10;
    /// In the memory the processor and the card share.
    pub const NEAR: u32 = 0x10_0000;
    /// With the console's compression: ours never have it.
    pub const PRESSED: u32 = 0x100_0000;
    pub const STENCIL: u32 = 0x400_0000;
    pub const CUBE: u32 = 0x800_0000;
}

/// The engine's number for the shadow maps' memory, and how fine one can become each way (`effects.rs`): their places have room for that from the start.
const SHADOWS: u32 = 0x2b;
const FINEST: u32 = 8192;
/// A set of depth maps is made anew in the place it has, so many points each way. (Between two frames, the card at rest.)
pub fn maps_again(o: *mut Targets, size: u32) {
    // SAFETY: the engine's own object.
    let o = unsafe { &mut *o };
    let Some(k) = draw::card() else { return };
    let layers = o.depth_layers;
    for t in o.all.iter_mut().take(o.count.max(0) as usize).filter(|t| t.flags & flag::DEPTH != 0) {
        let place = t.depth.address();
        k.images.forget((place as usize) << 8, ((place as usize) << 8) + 1, &k.work);
        t.depth_sizes[0] = (gnm::layout::rows(size, size, 32).slice * layers as u64) as u32;
        t.depth = Depth::new(size, size, layers, place, None);
        t.read = words::of_target(size, size, layers, Format::of_depth(3), place, false);
        if let Err(e) = k.images.depth(&t.depth, &k.work) {
            crate::say!("a shadow map can't be made: {e}");
        }
        number(&mut t.read);
        (o.width, o.height) = (size, size);
    }
}

/// While the sets of the engine's sizes are gone through before a change: where their targets lie.
static LISTED: Mutex<Option<Vec<usize>>> = Mutex::new(None);
/// All sets of the engine's sizes are made anew: `each` goes through them, twice. First the images there are go, then `change` sets the new sizes, then others
/// come in their places.
pub fn again(each: impl Fn(), change: impl FnOnce()) {
    *LISTED.lock().unwrap() = Some(Vec::new());
    each();
    let mut l = LISTED.lock().unwrap().take().unwrap_or_default();
    l.sort();
    l.dedup();
    if let Some(k) = draw::card() {
        // (Several can share a place.)
        l.iter().for_each(|at| k.images.forget(*at, *at + 1, &k.work));
    }
    change();
    each();
}

theirs! {
    format_of_flags: 0x382200, fn(u32) -> Format;
    heap_take: 0x61ee0, fn(usize, usize, usize, u32) -> usize;
}
/// Memory of the engine's: for the card, or shared.
pub fn take(near: bool, size: u64, tag: u32) -> usize {
    let at = theirs::heap_take()(host::at(if near { 0xf10f00 } else { 0xf10fc0 }), size as usize, 256, tag);
    if at == 0 {
        crate::end(Err("there is no memory left for a target"));
    }
    at
}

/// A format read without the curve of sRGB (the engine turns it into light itself).
fn plain(f: Format) -> Format {
    if f.number() == gnm::format::number::SRGB { Format(f.0 & !0xF00) } else { f }
}

// SAFETY, for these: the engine's own objects.
for_game! {
    fn make_targets(o: *mut Targets, width: u32, height: u32, count: i32, wishes: *const u32, tag: u32, others: *const *const Target, others_depth: *const Depth, layers: u32, depth_layers: u32) {
        let o = unsafe { &mut *o };
        (o.width, o.height, o.layers, o.depth_layers, o.tag) = (width, height, layers, depth_layers, tag);
        // (The engine makes its sets as large as they can become, for their places, and at once again as large as they are now: `make_again`.)
        let largest = crate::display::is_largest([width, height]);
        for i in 0..count.max(0) as usize {
            let f = unsafe { *wishes.add(i) };
            let n = o.count;
            if f & flag::DEPTH != 0 {
                o.depth = n;
            } else {
                if f & flag::THE_DISPLAYS != 0 {
                    o.shared = n;
                }
                o.colors += 1;
            }
            let t = &mut o.all[n as usize];
            (t.color, t.color_sizes, t.depth, t.depth_sizes) = Default::default();
            t.flags = f & !flag::PRESSED;
            o.count = n + 1;
        }
        let display = unsafe { &*(host::at(0x1137ab0) as *const Targets) };
        for i in 0..o.count.max(0) as usize {
            let t = &mut o.all[i];
            let f = t.flags;
            let (near, cube) = (f & flag::NEAR != 0, f & flag::CUBE != 0);
            let shares = matches!(f & 0x1c, flag::THE_DISPLAYS | flag::ANOTHERS);
            let place = |shared: u32, bits: u32, layers: u32, size: &mut u32| {
                let n = gnm::layout::rows(width, height, bits).slice * layers as u64;
                if shares {
                    if !largest {
                        crate::memory::target_memory((shared as usize) << 8, n as usize);
                    }
                    return shared;
                }
                *size = n as u32;
                // (Shadow maps go there too, with room for finer ones than the PS4's.)
                let maps = tag == SHADOWS && f & flag::DEPTH != 0;
                let room = if maps { gnm::layout::rows(FINEST, FINEST, bits).slice * layers as u64 } else { n };
                let own = if (largest || maps) && !near { crate::memory::for_target(room as usize) } else { None };
                (own.unwrap_or_else(|| take(near, n, tag)) >> 8) as u32
            };
            if f & flag::DEPTH == 0 {
                let format = theirs::format_of_flags()(f);
                let from = if f & flag::THE_DISPLAYS != 0 { &display.all[0] } else if shares { unsafe { &**others.add(i) } } else { &*t };
                let (shared, sizes) = (from.color.address(), from.color_sizes);
                if shares {
                    t.color_sizes = sizes;
                }
                let at = place(shared, format.bits(), layers, &mut t.color_sizes[0]);
                t.color = Color::new(width, height, layers, format, at);
                t.read = words::of_target(width, height, layers, plain(format), at, cube);
                if largest {
                    continue;
                }
                if let Some(Err(e)) = draw::card().map(|k| k.images.color(&t.color, &k.work)) {
                    crate::say!("a target can't be made: {e}");
                }
                number(&mut t.read);
            } else {
                let stencil = f & flag::STENCIL != 0;
                let (mut z, mut s) = (0, 0);
                if shares {
                    let d = if f & flag::THE_DISPLAYS != 0 { &raw const display.all[display.depth as usize].depth } else { others_depth };
                    (z, s) = unsafe { ((*d).address(), (*d).stencil_address()) };
                    // (Their sizes stand behind the words.)
                    t.depth_sizes = unsafe { d.add(1).cast::<[u32; 3]>().read_unaligned() };
                }
                z = place(z, 32, depth_layers, &mut t.depth_sizes[0]);
                if stencil {
                    s = place(s, 8, depth_layers, &mut t.depth_sizes[1]);
                }
                t.depth = Depth::new(width, height, depth_layers, z, stencil.then_some(s));
                t.read = words::of_target(width, height, depth_layers, Format::of_depth(3), z, cube);
                if largest {
                    continue;
                }
                if let Some(Err(e)) = draw::card().map(|k| k.images.depth(&t.depth, &k.work)) {
                    crate::say!("a depth target can't be made: {e}");
                }
                number(&mut t.read);
                if stencil {
                    t.read_stencil = words::of_target(width, height, depth_layers, Format::of_stencil(true, gnm::format::number::UINT), s, cube);
                    number(&mut t.read_stencil);
                }
            }
        }
        o.mask = (1u32 << ((o.colors & 7) << 2)).wrapping_sub(1);
        o.kind = -1;
    }
    /// A set of one of the engine's sizes is made anew in the memory it has, as large as that size is now.
    fn make_again(o: *mut Targets) {
        if let Some(l) = &mut *LISTED.lock().unwrap() {
            let o = unsafe { &*o };
            if o.kind >= 0 {
                for t in &o.all[..o.count.clamp(0, 9) as usize] {
                    let at = if t.flags & flag::DEPTH == 0 { [t.color.address(), 0] } else { [t.depth.address(), if t.flags & flag::STENCIL != 0 { t.depth.stencil_address() } else { 0 }] };
                    l.extend(at.iter().filter(|a| **a != 0).map(|a| (*a as usize) << 8));
                }
            }
            return;
        }
        own::make_again()(o)
    }
    /// A level of a texture, to be drawn into.
    fn target_of_texture(o: *mut Targets, t: *const Texture, level: u32, slice: u32) {
        let (o, t) = unsafe { (&mut *o, &*t) };
        let s = |v: u32| (v >> level).max(1);
        (o.width, o.height, o.tag, o.colors, o.mask) = (s(t.width()), s(t.height()), !0, 1, 0xF);
        let one = &mut o.all[o.count as usize];
        (one.color, one.color_sizes, one.depth, one.depth_sizes) = Default::default();
        one.flags = 0x20_0011;
        o.count += 1;
        let Some((c, n)) = Color::of_level(t, level, slice) else { crate::end(Err("a texture's level that isn't there is to be drawn into")) };
        one.color = c;
        one.color_sizes[0] = n as u32;
        one.read = *t;
        // (The texture has to be there before one of its levels is drawn into.)
        if let Some(k) = draw::card() {
            k.images.look(&t.0, &k.work);
        }
    }
}
ours! {
    make_targets: 0x3817d0, fn(*mut Targets, u32, u32, i32, *const u32, u32, *const *const Target, *const Depth, u32, u32), make_targets;
    make_again (also): 0x382420, fn(*mut Targets), make_again;
    target_of_texture: 0x382800, fn(*mut Targets, *const Texture, u32, u32), target_of_texture;
}
