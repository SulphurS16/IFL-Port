//! Makes a finished picture crisper where it lies, before anything is drawn over it.

use gpu::{Access, Commands, Format, Gpu, Image, ImageDesc, ImageKind, Pipeline, Region, Slots, View, ViewDesc, ViewKind, usage};

/// An image of its own, read or written.
struct Own {
    image: Image,
    _view: View,
    slot: Slots,
}
pub struct Sharpen {
    g: &'static Gpu,
    program: Pipeline,
    /// The picture as it was, and as it becomes.
    own: Option<[Own; 2]>,
}
impl Sharpen {
    pub fn new(g: &'static Gpu) -> Result<Sharpen, String> {
        let words: Vec<u32> = include_bytes!("own/sharpen.comp.spv").chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect();
        Ok(Sharpen { g, program: g.compute(&g.module(&words)?, 0)?, own: None })
    }
    fn image(&self, (width, height): (u32, u32), written: bool) -> Result<Own, String> {
        let u = usage::SAMPLED | usage::STORAGE;
        // (The picture's numbers as they are shown, whatever its own format makes of them when it is read.)
        let format = Format::RGBA8;
        let image = self.g.image(&ImageDesc { kind: ImageKind::D2, format, width, height, depth: 1, layers: 1, mips: 1, samples: 1, usage: u, cube: false })?;
        let view = self.g.view(&image, &ViewDesc { kind: ViewKind::D2, format, mip: 0, mips: 1, layer: 0, layers: 1, stencil: false, swizzle: gpu::IDENTITY, usage: u })?;
        let slot = self.g.slots(1)?;
        self.g.put(&[(slot.first, &view, written)]);
        Ok(Own { image, _view: view, slot })
    }
    /// Records it for `picture` (four bytes a point, red first), `by` from 0 to 1. What came before is waited for by the caller, and so is this by
    /// what follows.
    pub fn over(&mut self, c: &mut Commands, picture: &Image, by: f32) -> Result<(), String> {
        let d = picture.desc;
        let size = (d.width, d.height);
        if d.format.family() != Format::RGBA8.family() {
            return Err(format!("a picture of {} can't be sharpened", d.format.name()));
        }
        if self.own.as_ref().is_none_or(|o| (o[0].image.desc.width, o[0].image.desc.height) != size) {
            let own = [self.image(size, false)?, self.image(size, true)?];
            own.iter().for_each(|o| c.image(&o.image, Access::Nothing, Access::All));
            self.own = Some(own);
        }
        let [was, becomes] = self.own.as_ref().unwrap();
        let all = Region { size: [size.0, size.1, 1], layers: 1, ..Default::default() };
        let wait = |c: &mut Commands| {
            c.buffers(Access::All, Access::All);
            c.barriers();
        };
        wait(c);
        c.copy_image(picture, &all, &was.image, &all);
        wait(c);
        c.compute(&self.program, &[size.0, size.1, was.slot.first, becomes.slot.first, by.clamp(0.0, 1.0).to_bits()], size.0.div_ceil(8), size.1.div_ceil(8), 1);
        wait(c);
        c.copy_image(&becomes.image, &all, picture, &all);
        wait(c);
        Ok(())
    }
}
