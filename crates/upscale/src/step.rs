//! An upscaler as one step of a frame: what it needs of its own (the depth as single numbers, an image to write), and one instance for the
//! frame and for each picture between it and the next: an instance keeps the last picture it made, so each place's pictures are a
//! sequence of their own, as the game's frames are.
//!
//! **XeSS's picture is softer than the game's own**, and is made as fine as that (`finer`). DLSS's and FSR's need nothing of the kind here.

use crate::{Backend, Frame, Img, Key, Method};
use gpu::{Access, Commands, Format, Gpu, Image, ImageDesc, ImageKind, Pipeline, Region, Slots, View, ViewDesc, ViewKind, usage};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// How far a maker's picture is made finer behind it, in hundredths, instead of as `finer` has it. (`finer <hundredths>` in a list of steps, to compare.)
pub static FINER: AtomicU32 = AtomicU32::new(u32::MAX);

pub struct Step {
    g: &'static Gpu,
    pub method: Method,
    pub key: Key,
    program: Pipeline,
    /// The depth as the libraries take it; the picture they make. Whether they were used yet.
    depth: (Image, View, Slots),
    /// How far each point went, without what is no number (`own/depth.comp`).
    moved: (Image, View, Slots),
    out: (Image, View, Slots),
    /// The same made finer (`own/finer.comp`), from the first picture on that needs it.
    fine: Option<(Image, View, Slots)>,
    makes_finer: Pipeline,
    begun: bool,
    places: Vec<Place>,
    /// Views of the game's images, by where the image is kept.
    seen: Vec<(usize, View, Slots)>,
}
struct Place {
    with: Box<dyn Backend>,
    /// The frame it made a picture for last.
    last: Option<u64>,
}
/// What one picture is made of. (The game's images stay as long as the program.)
pub struct Ask<'a> {
    pub color: &'static Image,
    /// How far each point went; times `mv_scale` in points of the picture, from where it is to where it was.
    pub motion: &'static Image,
    pub mv_scale: (f32, f32),
    /// Reversed: 1 near, 0 far.
    pub depth: &'static Image,
    /// Where the present picture is to count more than those before it, from 0 to 1, as large as the picture.
    pub mask: (&'a Image, &'a View),
    pub to: &'static Image,
    /// 0: the frame, else which picture after it.
    pub place: usize,
    pub frame: u64,
    /// How far the picture was drawn from where it belongs, in points, x to the right, y down.
    pub jitter: (f32, f32),
    /// What was before says nothing about this one.
    pub cut: bool,
    pub dt_ms: f32,
    /// In metres; radians from top to bottom.
    pub near: f32,
    pub far: f32,
    pub fov_y: f32,
}

/// How far a maker's picture is made finer, so that it has the fine contrast of the game's own. `ratio`: how many times as high the picture shown is as the one drawn.
///
/// Measured on 2026-12-31 at 2560x1440 in three places standing still (a test run), against the same view drawn at twice the size. Of that one's fine contrast the game's own smoothing leaves
/// 1.00, 0.94 and 0.92 at full size, DLSS and FSR as much (0.98 to 1.01, 0.94), XeSS 0.95, 0.87 and 0.83. Made finer by a half it has 0.98, 0.94 and 0.89, by a whole 0.99, 0.99 and 0.94. Drawn at two
/// thirds it needs half as much again. Above that it gains no detail, only contrast.
fn finer(m: Method, ratio: f32) -> f32 {
    if m == Method::Xess { 0.75 * ratio } else { 0.0 }
}

fn flat(format: Format) -> ViewDesc {
    ViewDesc { kind: ViewKind::D2, format, mip: 0, mips: 1, layer: 0, layers: 1, stencil: false, swizzle: gpu::IDENTITY, usage: usage::SAMPLED }
}

impl Step {
    /// For pictures of `render` made to `output`, in so many places. It takes a while (the libraries start, and make their programs): for a
    /// thread of its own.
    pub fn new(g: &'static Gpu, method: Method, render: (u32, u32), output: (u32, u32), places: usize, preset: u32) -> Result<Step, String> {
        crate::attach(g);
        crate::available(method)?;
        // (The finished picture, as it would be shown but for the HUD.)
        let key = Key { render, output, ldr: true, exposed: false, masked: true, preset };
        let image = |format: Format, (width, height): (u32, u32)| g.image(&ImageDesc { kind: ImageKind::D2, format, width, height, depth: 1, layers: 1, mips: 1, samples: 1, usage: usage::SAMPLED | usage::STORAGE, cube: false });
        let both = |i: &Image, format: Format| g.view(i, &ViewDesc { usage: usage::SAMPLED | usage::STORAGE, ..flat(format) });
        const R32F: Format = Format(41);
        let depth = image(R32F, render)?;
        let depth_view = both(&depth, R32F)?;
        let slots = g.slots(1)?;
        g.put(&[(slots.first, &depth_view, true)]);
        const RG16F: Format = Format(34);
        let moved = image(RG16F, render)?;
        let moved_view = both(&moved, RG16F)?;
        let moved_slots = g.slots(1)?;
        g.put(&[(moved_slots.first, &moved_view, true)]);
        let out = image(Format::RGBA8, output)?;
        let out_view = both(&out, Format::RGBA8)?;
        let out_slots = g.slots(1)?;
        g.put(&[(out_slots.first, &out_view, false)]);
        let program = |b: &[u8]| {
            let words: Vec<u32> = b.chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect();
            g.compute(&g.module(&words)?, 0)
        };
        let (program, makes_finer) = (program(include_bytes!("own/depth.comp.spv"))?, program(include_bytes!("own/finer.comp.spv"))?);
        let mut l = Vec::new();
        for _ in 0..places {
            l.push(Place { with: crate::make(method, key)?, last: None });
        }
        let c = g.commands()?;
        for p in &mut l {
            p.with.prepare(c.raw())?;
        }
        let n = g.submit(vec![c.finish()], &[], None)?;
        if !g.wait(n) {
            return Err("the card doesn't answer".into());
        }
        Ok(Step { g, method, key, program, depth: (depth, depth_view, slots), moved: (moved, moved_view, moved_slots), out: (out, out_view, out_slots), fine: None, makes_finer, begun: false, places: l, seen: Vec::new() })
    }

    fn view(&mut self, i: &'static Image) -> Result<usize, String> {
        let at = i as *const Image as usize;
        if let Some(n) = self.seen.iter().position(|s| s.0 == at) {
            return Ok(n);
        }
        // (The display is given the numbers as they are: no curve in between.)
        let format = if i.desc.format == Format::RGBA8_SRGB { Format::RGBA8 } else { i.desc.format };
        let view = self.g.view(i, &flat(format))?;
        let slots = self.g.slots(1)?;
        self.g.put(&[(slots.first, &view, false)]);
        self.seen.push((at, view, slots));
        Ok(self.seen.len() - 1)
    }

    /// Records it. What came before is waited for by the caller, and so is this by what follows.
    pub fn record(&mut self, c: &mut Commands, a: &Ask<'_>) -> Result<(), String> {
        let size = |i: &Image| (i.desc.width, i.desc.height);
        if size(a.color) != self.key.render || size(a.to) != self.key.output || a.place >= self.places.len() {
            return Err(format!("made for {:?} to {:?}, not {:?} to {:?}", self.key.render, self.key.output, size(a.color), size(a.to)));
        }
        let (color, motion, depth) = (self.view(a.color)?, self.view(a.motion)?, self.view(a.depth)?);
        if !std::mem::replace(&mut self.begun, true) {
            c.image(&self.depth.0, Access::Nothing, Access::All);
            c.image(&self.moved.0, Access::Nothing, Access::All);
            c.image(&self.out.0, Access::Nothing, Access::All);
            c.barriers();
        }
        let (w, h) = self.key.render;
        c.compute(&self.program, &[w, h, self.seen[depth].2.first, self.depth.2.first, self.seen[motion].2.first, self.moved.2.first], w.div_ceil(8), h.div_ceil(8), 1);
        c.buffers(Access::All, Access::All);
        c.barriers();
        let img = |i: &Image, v: &View| Img::of(i, v);
        let p = &mut self.places[a.place];
        let reset = a.cut || p.last.is_none_or(|l| l + 1 != a.frame);
        p.last = Some(a.frame);
        let frame = Frame {
            color: &img(a.color, &self.seen[color].1),
            mv: &img(&self.moved.0, &self.moved.1),
            depth: &img(&self.depth.0, &self.depth.1),
            mask: Some(&img(a.mask.0, a.mask.1)),
            exposure: None,
            output: &img(&self.out.0, &self.out.1),
            size: self.key.render,
            out_size: self.key.output,
            jitter: a.jitter,
            mv_scale: a.mv_scale,
            reset,
            dt_ms: a.dt_ms,
            near: a.near,
            far: a.far,
            fov_y: a.fov_y,
        };
        // (The makers' libraries take them in the general layout.)
        let apart: Vec<&Image> = [a.color].into_iter().filter(|i| i.apart()).collect();
        apart.iter().for_each(|i| c.image(i, Access::All, Access::Storage));
        c.barriers();
        let done = p.with.evaluate(c.raw(), &frame);
        apart.iter().for_each(|i| c.image(i, Access::Storage, Access::All));
        c.barriers();
        done?;
        c.buffers(Access::All, Access::All);
        c.barriers();
        let (w, h) = self.key.output;
        let by = match FINER.load(Relaxed) {
            u32::MAX => finer(self.method, h as f32 / self.key.render.1.max(1) as f32),
            hundredths => hundredths as f32 / 100.0,
        };
        if by > 0.0 && self.fine.is_none() {
            let image = self.g.image(&self.out.0.desc)?;
            let view = self.g.view(&image, &ViewDesc { usage: usage::SAMPLED | usage::STORAGE, ..flat(image.desc.format) })?;
            let slots = self.g.slots(1)?;
            self.g.put(&[(slots.first, &view, true)]);
            c.image(&image, Access::Nothing, Access::All);
            c.barriers();
            self.fine = Some((image, view, slots));
        }
        let made = match &self.fine {
            Some(fine) if by > 0.0 => {
                c.compute(&self.makes_finer, &[w, h, self.out.2.first, fine.2.first, by.to_bits()], w.div_ceil(8), h.div_ceil(8), 1);
                c.buffers(Access::All, Access::All);
                c.barriers();
                &fine.0
            }
            _ => &self.out.0,
        };
        let r = Region { size: [w, h, 1], layers: 1, ..Default::default() };
        c.copy_image(made, &r, a.to, &r);
        Ok(())
    }
}
