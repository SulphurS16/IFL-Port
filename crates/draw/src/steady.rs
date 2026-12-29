//! The glow of small bright things, steadied while the scene is drawn a little off its place in every frame: for an upscaler, which comes behind the glow in this engine's frame and can't mend what jumped
//! before it. The step is the frame's own (`own/steady.comp`), recorded right behind the game's step that takes out the bright parts, and what it keeps goes with the frame's other histories: a picture
//! between two frames has its own (`again`).
//!
//! (Found 2026-12-29: with DLSS the watch marked the red glow over a house front in 2,137 pictures, five times as strongly as without. The author had said that such marks aren't always the game's own look.)

use crate::flat::{self, Own};
use crate::images::Held;
use gpu::{Commands, Format, Gpu, Image, Pipeline, Region, Slots, View, usage};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::Instant;

/// (`switch steady on|off` in a list of steps, to compare.)
pub static ON: AtomicBool = AtomicBool::new(true);
/// So long, in seconds, and so many frames at least and at most what was bright counts on: the places an upscaler wants come round within some eight to thirty frames.
const LONG: f32 = 0.1;
const FRAMES: (f32, f32) = (6.0, 16.0);

/// (Made anew whenever the pictures get another size, as `Flat` is: it knows the scene's images by where they lie, and others may lie there afterwards.)
pub struct Steady {
    g: &'static Gpu,
    program: Pipeline,
    all: Mutex<Vec<Sized>>,
    /// Others' pictures' entries in the card's table, by their images.
    seen: Mutex<Vec<(usize, View, Slots)>>,
    last: Mutex<Option<Instant>>,
    most: AtomicU32,
}
/// For bright parts of one size.
struct Sized {
    size: (u32, u32),
    to: Own,
    keeps: Own,
    /// What the frame before left.
    before: &'static Held,
    entry: (View, Slots),
    new: AtomicBool,
}
impl Drop for Sized {
    fn drop(&mut self) {
        // SAFETY: made by `Held::ours`; who names it is a frame's recording, and this goes only between two of them (`Card::instead_changes`). (The image itself waits until the card is through with it.)
        drop(unsafe { Box::from_raw(self.before as *const Held as *mut Held) });
    }
}
impl Steady {
    pub fn new(g: &'static Gpu) -> Result<Steady, String> {
        Ok(Steady { g, program: flat::program(g, include_bytes!("own/steady.comp.spv"))?, all: Mutex::default(), seen: Mutex::default(), last: Mutex::new(None), most: AtomicU32::new(FRAMES.1 as u32) })
    }
    /// A frame begins to be made: how long the last one was settles how many of them count.
    pub(crate) fn frame(&self) {
        let now = Instant::now();
        if let Some(t) = self.last.lock().replace(now) {
            let n = LONG / (now - t).as_secs_f32().max(1e-4);
            let was = self.most.load(Relaxed) as f32;
            self.most.store((was + (n.clamp(FRAMES.0, FRAMES.1) - was) * 0.25).round() as u32, Relaxed);
        }
    }
    /// What it keeps for bright parts of this size, for those who see to the frame's histories. (Made the first time.)
    pub(crate) fn keeps(&self, i: &Image) -> Option<&'static Held> {
        let size = (i.desc.width, i.desc.height);
        let mut l = self.all.lock();
        if let Some(s) = l.iter().find(|s| s.size == size) {
            return Some(s.before);
        }
        // (Its numbers are floats of 16 bits; as an image it may be of the kind that can be read in several ways.)
        const EITHER_WAY: Format = Format(9);
        if i.desc.format != Format::RGBA16F && i.desc.format != EITHER_WAY {
            return None;
        }
        let make = || -> Result<Sized, String> {
            let own = || flat::own(self.g, size, Format::RGBA16F, true);
            let image: &'static Image = Box::leak(Box::new(self.g.image(&flat::desc(size, Format::RGBA16F))?));
            let view = self.g.view(image, &flat::whole(Format::RGBA16F, usage::SAMPLED))?;
            let slot = self.g.slots(1)?;
            self.g.put(&[(slot.first, &view, false)]);
            // (Numbers from the end, where none of the game's images comes.)
            static NUMBER: AtomicU32 = AtomicU32::new(u32::MAX - 1);
            Ok(Sized { size, to: own()?, keeps: own()?, before: Held::ours(image, NUMBER.fetch_sub(1, Relaxed)), entry: (view, slot), new: AtomicBool::new(true) })
        };
        match make() {
            Ok(s) => {
                l.push(s);
                l.last().map(|s| s.before)
            }
            Err(e) => {
                gpu::say(2, &format!("the glow can't be steadied: {e}"));
                None
            }
        }
    }
    fn entry(&self, i: &'static Image) -> Option<u32> {
        flat::entry(self.g, &self.seen, i, i.desc.format)
    }
    /// Outside of any pass, right behind the step that drew the bright parts into `target`. `lit`: the scene they are of; `motion`: how far each point of it moved; `particles`: what flat ones changed of it;
    /// `cut`: the frame before was of somewhere else.
    pub(crate) fn mix(&self, c: &mut Commands, target: &'static Image, lit: &'static Image, motion: &'static Image, particles: u32, cut: bool) {
        let size = (target.desc.width, target.desc.height);
        let (Some(now), Some(lit), Some(motion)) = (flat::entry(self.g, &self.seen, target, Format::RGBA16F), flat::entry(self.g, &self.seen, lit, Format::RGBA16F), self.entry(motion)) else { return };
        let l = self.all.lock();
        let Some(s) = l.iter().find(|s| s.size == size) else { return };
        let new = s.new.swap(false, Relaxed);
        if new {
            [&s.to.image, &s.keeps.image, s.before.image].into_iter().for_each(|i| c.image(i, gpu::Access::Nothing, gpu::Access::All));
        }
        flat::wait(c);
        let words = [size.0, size.1, now, s.entry.1.first, lit, motion, particles, s.to.slot.first, s.keeps.slot.first, self.most.load(Relaxed), !(new || cut) as u32];
        c.compute(&self.program, &words, size.0.div_ceil(8), size.1.div_ceil(8), 1);
        flat::wait(c);
        let all = Region { size: [size.0, size.1, 1], layers: 1, ..Default::default() };
        c.copy_image(&s.to.image, &all, target, &all);
        c.copy_image(&s.keeps.image, &all, s.before.image, &all);
        flat::wait(c);
    }
}
