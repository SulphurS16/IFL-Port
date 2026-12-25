//! Where flat particles (rain, smoke, fire, dust) changed the lit picture, and by how much: for an upscaler, which has no other way to know of them (`own/mask.comp`).
//!
//! The lit picture is kept as it is before the first of them is drawn into it (`keep`) and held against what it is behind the last (`find`); both are recorded among the frame's
//! own draws, so a picture between two frames, which draws them anew, has its own.

use gpu::{Access, Buffer, Commands, Format, Gpu, Image, ImageDesc, ImageKind, Pipeline, Region, Slots, View, ViewDesc, ViewKind, usage};
use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

/// How much of a change they make counts, in hundredths. (0: an upscaler isn't told, as before 2026-12-25.)
pub static STRONG: AtomicU32 = AtomicU32::new(400);

/// (For tests, `mask tell <name>`: the next mask made goes into this file, and what it holds into the log.)
pub static TELL: Mutex<Option<PathBuf>> = Mutex::new(None);

struct Own {
    image: Image,
    view: View,
    slot: Slots,
}
pub struct Flat {
    g: &'static Gpu,
    pub size: (u32, u32),
    program: Pipeline,
    kept: Own,
    mask: Own,
    /// The images are as they were made.
    new: AtomicBool,
    /// The lit pictures' entries in the card's table, by their images.
    seen: Mutex<Vec<(usize, View, Slots)>>,
    /// A mask on its way into a file: in how many more masks it is there for sure.
    told: Mutex<Option<(Buffer, PathBuf, u32)>>,
}
impl Flat {
    /// For scenes of this size.
    pub fn new(g: &'static Gpu, size: (u32, u32)) -> Result<Flat, String> {
        let own = |format: Format, written: bool| -> Result<Own, String> {
            let u = usage::SAMPLED | usage::STORAGE;
            let image = g.image(&ImageDesc { kind: ImageKind::D2, format, width: size.0, height: size.1, depth: 1, layers: 1, mips: 1, samples: 1, usage: u, cube: false })?;
            let view = g.view(&image, &whole(format, u))?;
            let slot = g.slots(1)?;
            g.put(&[(slot.first, &view, written)]);
            Ok(Own { image, view, slot })
        };
        const R8: Format = Format(61);
        let words: Vec<u32> = include_bytes!("own/mask.comp.spv").chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect();
        Ok(Flat { g, size, program: g.compute(&g.module(&words)?, 0)?, kept: own(Format::RGBA16F, false)?, mask: own(R8, true)?, new: AtomicBool::new(true), seen: Mutex::default(), told: Mutex::default() })
    }
    /// The mask, for whoever is to look at it.
    pub fn mask(&self) -> (&Image, &View) {
        (&self.mask.image, &self.mask.view)
    }
    /// Whether a target is the lit picture of a scene this is made for.
    pub fn fits(&self, i: &Image) -> bool {
        (i.desc.width, i.desc.height) == self.size && i.desc.format == Format::RGBA16F
    }
    fn ready(&self, c: &mut Commands) {
        if self.new.swap(false, Relaxed) {
            [&self.kept, &self.mask].iter().for_each(|o| c.image(&o.image, Access::Nothing, Access::All));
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
    /// Outside of any pass, behind the last of the particles: what they changed.
    pub(crate) fn find(&self, c: &mut Commands, lit: &'static Image) {
        let at = lit as *const Image as usize;
        let mut l = self.seen.lock();
        if !l.iter().any(|s| s.0 == at) {
            let new = self.g.view(lit, &whole(lit.desc.format, usage::SAMPLED)).and_then(|v| Ok((v, self.g.slots(1)?)));
            match new {
                Ok((v, s)) => {
                    self.g.put(&[(s.first, &v, false)]);
                    l.push((at, v, s));
                }
                Err(e) => return gpu::say(2, &format!("the mask for the upscaler: {e}")),
            }
        }
        let lit = l.iter().find(|s| s.0 == at).map_or(0, |s| s.2.first);
        self.ready(c);
        self.write(c, lit, STRONG.load(Relaxed) as f32 / 100.0);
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
    /// For a frame without any: nothing was changed.
    pub fn clear(&self, c: &mut Commands) {
        self.ready(c);
        self.write(c, self.kept.slot.first, 0.0);
    }
    fn write(&self, c: &mut Commands, lit: u32, strong: f32) {
        c.compute(&self.program, &[self.size.0, self.size.1, self.kept.slot.first, lit, self.mask.slot.first, strong.to_bits()], self.size.0.div_ceil(8), self.size.1.div_ceil(8), 1);
        wait(c);
    }
}
fn whole(format: Format, usage: u32) -> ViewDesc {
    ViewDesc { kind: ViewKind::D2, format, mip: 0, mips: 1, layer: 0, layers: 1, stencil: false, swizzle: gpu::IDENTITY, usage }
}
fn wait(c: &mut Commands) {
    c.buffers(Access::All, Access::All);
    c.barriers();
}
