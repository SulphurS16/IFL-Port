//! Smoke's large squares worked out by blocks of points (`nearer.rs`), but where an outline runs through such a block.
//!
//! Smoke fades out towards what stands in it or behind it, and how far that is differs from one side of an outline to the other. Worked out once for both, the edges of a head and of every splinter in front of a burning car
//! went up and down in steps of two points, by up to 200 of 255 beside fire. So in front of the draw a small step looks for outlines in the scene's depths and writes down for each tile of 8 or 16 points, as the card has
//! them, whether blocks may be used in it (`own/outlines.comp`), and of that and what a square says of itself the card takes the smaller. Where an outline is everything goes point by point, as before, and elsewhere the
//! picture is the same within what the card makes of a picture many times enlarged. (From another port of the author's, `crates/gnm/src/blocks.rs`, a965ec4, 2027-01-01.)
//!
//! It costs a look at every point of the picture and a pass of its own, so it is done only where smoke costs more than that, by what both took the card in the last frames (`Costs`): a clear sky's few sparks stay as they were.

use crate::Card;
use gpu::{Access, Commands, Filter, Format, Gpu, Image, ImageDesc, ImageKind, Pipeline, SamplerDesc, Slots, View, ViewDesc, ViewKind, Wrap, usage};
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, OnceLock};

/// Whether it is done: 0 never, 1 where it pays, 2 always. (`blocks off|on|always` in a list of steps, `IFL_BLOCKS=<number>`: to compare.)
pub static ON: LazyLock<AtomicU32> = LazyLock::new(|| AtomicU32::new(std::env::var("IFL_BLOCKS").ok().and_then(|v| v.parse().ok()).unwrap_or(1)));
/// Frames since this was last asked that drew smoke at all, and those of them that did it by blocks.
pub static DRAWN: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
/// For tests: what smoke took the card at least in each of the last three frames, in microseconds (at least: another program's turn on the card in one of them doesn't count); and while somebody wants to know, what each took, by the way it was drawn (0 the game's own program, 1 the port's, 2 by blocks): the look for outlines and
/// the draw (milliseconds).
pub static LAST: AtomicU32 = AtomicU32::new(0);
pub static EACH: Mutex<Option<Vec<(u8, f32, f32)>>> = Mutex::new(None);

/// An image with a number for each tile of a picture of that size.
pub(crate) struct Rates {
    size: (u32, u32),
    pub image: Image,
    pub view: View,
    _store: View,
    slots: Slots,
}
#[derive(Default)]
pub(crate) struct Blocks {
    held: Mutex<Option<Arc<Rates>>>,
    step: OnceLock<Option<Pipeline>>,
    plain: OnceLock<u32>,
    pub costs: Mutex<Costs>,
}

/// What smoke took the card lately (milliseconds), and whether it is drawn by blocks by that.
#[derive(Default)]
pub(crate) struct Costs {
    /// Of a frame drawn point by point; of one by blocks, the draw and the look for outlines.
    plain: f64,
    drawn: f64,
    looked: f64,
    on: bool,
    /// Questions on their way: when the look began, when the draw did, when it was over. (The first is none where nobody looked.)
    asked: VecDeque<(bool, [Option<u32>; 3])>,
    last: [u32; 3],
}
impl Costs {
    /// Blocks save some 40 % of what large smoke costs. So they are worth it from so many looks on, and not any more once what is left of the draw is less than so many.
    const FROM: f64 = 3.0;
    const UNTIL: f64 = 1.3;
    /// As long as nobody knows what a look costs: where a draw takes so long it is tried.
    const TRIED: f64 = 0.15;
    fn told(&mut self, looked: Option<f64>, drawn: f64) {
        let on = |was: &mut f64, ms: f64| *was += (ms - *was) * if *was == 0.0 { 1.0 } else { 0.15 };
        match looked {
            Some(l) => {
                on(&mut self.looked, l);
                on(&mut self.drawn, drawn);
                if self.drawn < self.looked * Self::UNTIL {
                    (self.on, self.plain, self.drawn) = (false, 0.0, 0.0);
                }
            }
            None => {
                on(&mut self.plain, drawn);
                // (What the look cost when it was last done says less and less: then it may have been the card's slow moment.)
                self.looked *= 0.998;
                if self.plain > (self.looked * Self::FROM).max(if self.looked == 0.0 { Self::TRIED } else { 0.0 }) {
                    (self.on, self.plain, self.drawn) = (true, 0.0, 0.0);
                }
            }
        }
    }
    /// What the card has answered since.
    fn learn(&mut self, g: &Gpu) {
        while let Some(&(ours, [a, b, c])) = self.asked.front() {
            // (The last one's answer says that the others are there.)
            let Some(end) = c.and_then(|q| g.answer(gpu::Query::Time, q)) else { return };
            self.asked.pop_front();
            let of = |q: Option<u32>| q.and_then(|q| g.answer(gpu::Query::Time, q));
            let (begun, drew) = (of(a), of(b));
            let ms = |from: u64, to: u64| to.saturating_sub(from) as f64 * g.caps.timestamps_ns / 1e6;
            if let Some(d) = drew {
                self.last.rotate_left(1);
                self.last[2] = (ms(d, end) * 1e3) as u32;
                LAST.store(self.last.into_iter().min().unwrap_or(0), Relaxed);
                if let Some(l) = EACH.lock().as_mut() {
                    l.push((if !ours { 0 } else { 1 + begun.is_some() as u8 }, begun.map_or(0.0, |x| ms(x, d)) as f32, ms(d, end) as f32));
                }
                if ours {
                    self.told(begun.map(|x| ms(x, d)), ms(d, end));
                }
            }
        }
    }
    /// Whether the next smoke is drawn by blocks.
    pub fn by_blocks(&mut self, g: &Gpu) -> bool {
        self.learn(g);
        match ON.load(Relaxed) {
            0 => false,
            1 => self.on,
            _ => true,
        }
    }
    /// `ours`: drawn by the port's own programs.
    pub fn ask(&mut self, g: &Gpu, ours: bool, l: [Option<u32>; 3]) {
        // (A frame whose commands were thrown away never answers.)
        if self.asked.len() > 64 {
            self.asked.pop_front().into_iter().flat_map(|a| a.1).flatten().for_each(|q| g.forget(gpu::Query::Time, q));
        }
        if l[2].is_some() {
            self.asked.push_back((ours, l));
        } else {
            l.into_iter().flatten().for_each(|q| g.forget(gpu::Query::Time, q));
        }
    }
    /// For the log: what smoke takes the card, and the look for outlines in front of it.
    pub fn now(&self) -> (f64, f64) {
        (self.plain.max(self.drawn), self.looked)
    }
}

impl Blocks {
    /// Made at the start, where squares can be worked out by blocks: no frame waits for it.
    pub fn prepare(&self, g: &'static Gpu) -> Option<&Pipeline> {
        let make = || {
            let words: Vec<u32> = include_bytes!("own/outlines.comp.spv").chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect();
            g.compute(&g.module(&words)?, 0)
        };
        self.step.get_or_init(|| make().map_err(|e: String| gpu::say(2, &format!("outlines for smoke: {e}"))).ok()).as_ref()
    }
    /// The image for a scene of that size. None: it can't be had.
    pub fn rates(&self, g: &'static Gpu, size: (u32, u32)) -> Option<Arc<Rates>> {
        let mut held = self.held.lock();
        if let Some(r) = held.as_ref().filter(|r| r.size == size) {
            return Some(r.clone());
        }
        let make = || -> Result<Rates, String> {
            // (One number of eight bits.)
            let (format, tile) = (Format(62), g.caps.coarse);
            // (A step takes 16 x 16 points at a time, so there may be a tile more than the picture has.)
            let image = g.image(&ImageDesc { kind: ImageKind::D2, format, width: size.0.next_multiple_of(16) / tile, height: size.1.next_multiple_of(16) / tile, depth: 1, layers: 1, mips: 1, samples: 1, usage: usage::STORAGE | usage::RATE, cube: false })?;
            let view = |usage| g.view(&image, &ViewDesc { kind: ViewKind::D2, format, mip: 0, mips: 1, layer: 0, layers: 1, stencil: false, swizzle: gpu::IDENTITY, usage });
            let (view, store, slots) = (view(usage::RATE)?, view(usage::STORAGE)?, g.slots(1)?);
            g.put(&[(slots.first, &store, true)]);
            Ok(Rates { size, image, view, _store: store, slots })
        };
        *held = make().map(Arc::new).map_err(|e| gpu::say(2, &format!("outlines for smoke: {e}"))).ok();
        held.clone()
    }
    /// Looks for outlines, outside any pass. `depth`: the scene's in the card's table; `way`: the two numbers that lead from a depth to a distance.
    pub fn look(&self, k: &'static Card, c: &mut Commands, depth: u32, to: &Rates, way: [u32; 2]) {
        let Some(p) = self.prepare(k.g) else { return };
        let plain = *self.plain.get_or_init(|| {
            let s = SamplerDesc { min: Filter::Nearest, mag: Filter::Nearest, mip: Filter::Nearest, wrap: [Wrap::Clamp; 3], anisotropy: 1, compare: None, bias: 0, min_lod: 0, max_lod: 0, border: [0; 4] };
            k.g.sampler(&s).unwrap_or(0)
        });
        // (What was in it doesn't matter: every tile is written. The pass that read it last is waited for.)
        c.image(&to.image, Access::Nothing, Access::Storage);
        c.buffers(Access::Rate, Access::Storage);
        c.barriers();
        c.pipeline(p);
        let per = [1.0 / to.size.0 as f32, 1.0 / to.size.1 as f32].map(f32::to_bits);
        c.words(0, &[depth, plain, to.slots.first, k.g.caps.coarse, way[0], way[1], per[0], per[1], crate::nearer::TWO_BY_TWO]);
        c.dispatch(to.size.0.div_ceil(16), to.size.1.div_ceil(16), 1);
        c.buffers(Access::Storage, Access::Rate);
        c.buffers(Access::Read, Access::Depth);
    }
}

#[cfg(test)]
mod tests {
    use super::Costs;
    #[test]
    fn blocks_only_where_smoke_costs_more_than_the_look_for_outlines() {
        let mut c = Costs::default();
        // A few sparks: as they are.
        (0..50).for_each(|_| c.told(None, 0.02));
        assert!(!c.on);
        // A cloud right in front of the camera: by blocks, for as long as it is there.
        (0..50).for_each(|_| if c.on { c.told(Some(0.05), 0.4) } else { c.told(None, 0.7) });
        assert!(c.on);
        // It goes: point by point again, and it stays so.
        (0..50).for_each(|_| if c.on { c.told(Some(0.05), 0.03) } else { c.told(None, 0.04) });
        assert!(!c.on);
        // On a small card the look itself takes long: what it saves has to be more.
        let mut c = Costs::default();
        let mut turns = 0;
        for _ in 0..200 {
            let was = c.on;
            if c.on { c.told(Some(0.8), 0.5) } else { c.told(None, 0.9) }
            turns += (was != c.on) as u32;
        }
        assert!(!c.on && turns == 2, "{turns}");
    }
}
