//! Where flat particles (rain, smoke, fire, dust) change the lit picture from one frame to the next: for an upscaler, which has no other way to know of them (`own/mask.comp`).
//!
//! The lit picture is kept as it is before the first of them is drawn into it (`keep`) and held against what it is behind the last (`find`, `own/share.comp`); both are recorded among the
//! frame's own draws, so a picture between two frames, which draws them anew, has its own. Before the upscaler begins (`weigh`), what they changed is held against the frame before's, along
//! the scene's motion.

use gpu::{Access, Buffer, Commands, Format, Gpu, Image, ImageDesc, ImageKind, Pipeline, Region, Slots, View, ViewDesc, ViewKind, usage};
use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

/// How much of a change they make counts, in hundredths. (0: an upscaler isn't told.)
pub static STRONG: AtomicU32 = AtomicU32::new(400);

/// (For tests, `mask tell <name>`: the next mask made goes into this file, and what it holds into the log.)
pub static TELL: Mutex<Option<PathBuf>> = Mutex::new(None);
/// (The same step: the next frame says what it has of such particles.)
pub static ASKED: AtomicBool = AtomicBool::new(false);

pub(crate) struct Own {
    pub image: Image,
    view: View,
    pub slot: Slots,
}
/// An image of the port's own, read by the same number in the card's table as it is written by.
pub(crate) fn own(g: &'static Gpu, size: (u32, u32), format: Format, written: bool) -> Result<Own, String> {
    let image = g.image(&desc(size, format))?;
    let view = g.view(&image, &whole(format, usage::SAMPLED | usage::STORAGE))?;
    let slot = g.slots(1)?;
    g.put(&[(slot.first, &view, false)]);
    if written {
        g.put(&[(slot.first, &view, true)]);
    }
    Ok(Own { image, view, slot })
}
pub(crate) fn desc(size: (u32, u32), format: Format) -> ImageDesc {
    ImageDesc { kind: ImageKind::D2, format, width: size.0, height: size.1, depth: 1, layers: 1, mips: 1, samples: 1, usage: usage::SAMPLED | usage::STORAGE, cube: false }
}
/// A step of the port's own.
pub(crate) fn program(g: &'static Gpu, code: &[u8]) -> Result<Pipeline, String> {
    let words: Vec<u32> = code.chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect();
    g.compute(&g.module(&words)?, 0)
}
/// The number in the card's table that another's picture is read by. (`seen`: those that have one.)
pub(crate) fn entry(g: &'static Gpu, seen: &Mutex<Vec<(usize, View, Slots)>>, i: &'static Image, format: Format) -> Option<u32> {
    let at = i as *const Image as usize;
    let mut l = seen.lock();
    if !l.iter().any(|s| s.0 == at) {
        match g.view(i, &whole(format, usage::SAMPLED)).and_then(|v| Ok((v, g.slots(1)?))) {
            Ok((v, s)) => {
                g.put(&[(s.first, &v, false)]);
                l.push((at, v, s));
            }
            Err(e) => {
                gpu::say(2, &format!("a step of the port's own in the scene: {e}"));
                return None;
            }
        }
    }
    l.iter().find(|s| s.0 == at).map(|s| s.2.first)
}
pub struct Flat {
    g: &'static Gpu,
    pub size: (u32, u32),
    share: Pipeline,
    program: Pipeline,
    /// The lit picture before them; how much they changed it in this picture; what the upscaler is told.
    kept: Own,
    now: Own,
    mask: Own,
    /// How much they had changed it the frame before: for the game's own pictures, and for each place among those between.
    last: Vec<Own>,
    /// Which of those are there (a bit each).
    known: AtomicU32,
    /// The images are as they were made.
    new: AtomicBool,
    /// Others' pictures' entries in the card's table, by their images.
    seen: Mutex<Vec<(usize, View, Slots)>>,
    /// A mask on its way into a file: in how many more masks it is there for sure.
    told: Mutex<Option<(Buffer, PathBuf, u32)>>,
}
impl Flat {
    /// For scenes of this size, and so many places among the pictures (`Instead::record`).
    pub fn new(g: &'static Gpu, size: (u32, u32), places: usize) -> Result<Flat, String> {
        let own = |format: Format, written: bool| own(g, size, format, written);
        const R8: Format = Format(61);
        Ok(Flat {
            g,
            size,
            share: program(g, include_bytes!("own/share.comp.spv"))?,
            program: program(g, include_bytes!("own/mask.comp.spv"))?,
            kept: own(Format::RGBA16F, false)?,
            now: own(R8, true)?,
            mask: own(R8, true)?,
            last: (0..places).map(|_| own(R8, true)).collect::<Result<_, _>>()?,
            known: AtomicU32::new(0),
            new: AtomicBool::new(true),
            seen: Mutex::default(),
            told: Mutex::default(),
        })
    }
    /// The mask, for whoever is to look at it.
    pub fn mask(&self) -> (&Image, &View) {
        (&self.mask.image, &self.mask.view)
    }
    /// Whether a target is the lit picture of a scene this is made for. (Its numbers are floats of 16 bits; as an image it is of the kind that can be read in several ways, too.)
    pub fn fits(&self, i: &Image) -> bool {
        const EITHER_WAY: Format = Format(9);
        (i.desc.width, i.desc.height) == self.size && (i.desc.format == Format::RGBA16F || i.desc.format == EITHER_WAY)
    }
    fn ready(&self, c: &mut Commands) {
        if self.new.swap(false, Relaxed) {
            [&self.kept, &self.now, &self.mask].into_iter().chain(&self.last).for_each(|o| c.image(&o.image, Access::Nothing, Access::All));
        }
        wait(c);
    }
    /// Outside of any pass: the lit picture as it is now.
    pub(crate) fn keep(&self, c: &mut Commands, lit: &'static Image) {
        self.ready(c);
        let all = Region { size: [self.size.0, self.size.1, 1], layers: 1, ..Default::default() };
        c.copy_image(lit, &all, &self.kept.image, &all);
        wait(c);
    }
    fn seen(&self, i: &'static Image, format: Format) -> Option<u32> {
        entry(self.g, &self.seen, i, format)
    }
    /// The number in the card's table by which it is read how much flat particles changed this picture: right once they have been drawn into it.
    pub(crate) fn shares_now(&self) -> u32 {
        self.now.slot.first
    }
    fn groups(&self) -> (u32, u32) {
        (self.size.0.div_ceil(8), self.size.1.div_ceil(8))
    }
    /// Outside of any pass, behind the last of the particles: what they changed.
    pub(crate) fn find(&self, c: &mut Commands, lit: &'static Image) {
        let Some(behind) = self.seen(lit, Format::RGBA16F) else { return };
        self.ready(c);
        self.shares(c, behind, true);
    }
    fn shares(&self, c: &mut Commands, behind: u32, any: bool) {
        let (x, y) = self.groups();
        c.compute(&self.share, &[self.size.0, self.size.1, self.kept.slot.first, behind, self.now.slot.first, any as u32], x, y, 1);
        wait(c);
    }
    /// Before the upscaler makes the picture of a place: the mask. `any`: there were such particles in it; `motion`: how far each point moved; `cut`: the frame before is of somewhere else.
    pub fn weigh(&self, c: &mut Commands, any: bool, motion: &'static Image, place: usize, cut: bool) {
        self.ready(c);
        if !any {
            self.shares(c, self.kept.slot.first, false);
        }
        let place = place.min(self.last.len() - 1);
        let last = &self.last[place];
        let known = self.known.fetch_or(1 << place, Relaxed) >> place & 1 != 0 && !cut;
        let Some(motion) = self.seen(motion, motion.desc.format) else { return };
        let strong = STRONG.load(Relaxed) as f32 / 100.0;
        let (x, y) = self.groups();
        c.compute(&self.program, &[self.size.0, self.size.1, self.now.slot.first, last.slot.first, motion, self.mask.slot.first, strong.to_bits(), known as u32], x, y, 1);
        wait(c);
        let all = Region { size: [self.size.0, self.size.1, 1], layers: 1, ..Default::default() };
        c.copy_image(&self.now.image, &all, &last.image, &all);
        wait(c);
        self.tell(c);
    }
    fn tell(&self, c: &mut Commands) {
        let mut told = self.told.lock();
        let size = self.size.0 as u64 * self.size.1 as u64;
        if let Some((b, to, left)) = told.as_mut() {
            *left -= 1;
            if *left == 0 {
                // SAFETY: as large as the mask, and the card has been through with it for frames.
                let v = unsafe { std::slice::from_raw_parts(b.ptr(), size as usize) };
                let share = |least: u8| v.iter().filter(|&&x| x >= least).count() as f64 * 100.0 / size as f64;
                gpu::say(1, &format!("the mask for the upscaler: {:.2} % of the picture told at all, {:.2} % above a quarter, {:.2} % above three quarters; {}x{} into {}", share(1), share(64), share(192), self.size.0, self.size.1, to.display()));
                let mut file = format!("P5 {} {} 255\n", self.size.0, self.size.1).into_bytes();
                file.extend_from_slice(v);
                if let Err(e) = std::fs::write(&*to, file) {
                    gpu::say(2, &format!("the mask for the upscaler: {e}"));
                }
                *told = None;
            }
        } else if let Some(to) = TELL.lock().take() {
            match self.g.readback_buffer(size) {
                Ok(b) => {
                    let all = Region { size: [self.size.0, self.size.1, 1], layers: 1, ..Default::default() };
                    c.copy_from_image(&self.mask.image, &all, &b, 0, false);
                    wait(c);
                    *told = Some((b, to, 8));
                }
                Err(e) => gpu::say(2, &format!("the mask for the upscaler: {e}")),
            }
        }
    }
}
pub(crate) fn whole(format: Format, usage: u32) -> ViewDesc {
    ViewDesc { kind: ViewKind::D2, format, mip: 0, mips: 1, layer: 0, layers: 1, stencil: false, swizzle: gpu::IDENTITY, usage }
}
pub(crate) fn wait(c: &mut Commands) {
    c.buffers(Access::All, Access::All);
    c.barriers();
}
