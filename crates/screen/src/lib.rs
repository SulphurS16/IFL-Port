//! A finished picture on its way to the window: where it goes, how it is scaled, sharpened and bent by a gamma table, what lies
//! over it, and an HDR display's terms. One draw (`shaders/screen.frag`), into whatever image the window offers next (`Window`).

pub mod even;
pub mod line;
pub mod moments;
pub mod outside;
pub mod window;

use gpu::{Commands, Filter, Format, Gpu, Load, Module, Pass, Pipeline, PipelineDesc, Rect, SamplerDesc, Topology, View, Viewport, Wrap};
pub use window::{Shows, Window};

/// A display that shows more than white.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hdr {
    /// The window takes light in linear units of 80 nits (scRGB) instead of HDR10's curve.
    pub linear: bool,
    /// Nits of the picture's white, and of the brightest the scene may become (at most white: 0).
    pub paper: f32,
    pub peak: f32,
}

/// How bright the picture is to be: a curve (the game's own brightness; in HDR it keeps 100 nits where they are). In HDR also so many times its light, and no more nits
/// than the display has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub scale: f32,
    pub power: f32,
    pub peak: f32,
}
impl Default for Light {
    fn default() -> Light {
        Light { scale: 1.0, power: 1.0, peak: 10_000.0 }
    }
}

/// How the picture is to look. Numbers are places in the device's table.
#[derive(Clone, Copy, Debug, Default)]
pub struct Look {
    /// 0 to 1.5: how far each point moves away from its neighbours.
    pub sharpen: f32,
    /// Enlarged with a sharper curve than the smooth one.
    pub bicubic: bool,
    /// Where a table lies in the card's memory: 1025 steps of red, green and blue.
    pub gamma: Option<u64>,
    /// A picture of the window's shape that lies over it, with alpha.
    pub over: Option<u32>,
    pub hdr: Option<Hdr>,
    /// The picture before the game drew its HUD and menus, which keep the paper white.
    pub before: Option<u32>,
    /// Nothing but menus this time.
    pub only_menus: bool,
    /// The picture is in HDR10's terms itself (its curve, its colours).
    pub coded: bool,
    /// It goes out as the console's video output sends it: in the coding of televisions, darker in its dark and middle parts than the numbers it was drawn in say on a computer's display.
    pub television: bool,
    pub light: Light,
}

/// Light (of 1) above which the scene is brought up on an HDR display.
const KNEE: f32 = 0.55;

pub struct Screen {
    gpu: &'static Gpu,
    vertex: Module,
    pixel: Module,
    made: Vec<(Format, Pipeline)>,
    smoothed: u32,
}

fn words(b: &[u8]) -> Vec<u32> {
    b.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect()
}

/// Where a picture goes in a window: all of it, or (`keep`) the largest rectangle of its shape, centred.
pub fn place(size: (u32, u32), window: (u32, u32), keep: bool) -> Rect {
    if !keep || size.0 == 0 || size.1 == 0 {
        return Rect { x: 0, y: 0, width: window.0, height: window.1 };
    }
    let s = (window.0 as f64 / size.0 as f64).min(window.1 as f64 / size.1 as f64);
    let w = ((size.0 as f64 * s).round() as u32).clamp(1, window.0.max(1));
    let h = ((size.1 as f64 * s).round() as u32).clamp(1, window.1.max(1));
    Rect { x: (window.0.saturating_sub(w) / 2) as i32, y: (window.1.saturating_sub(h) / 2) as i32, width: w, height: h }
}

impl Screen {
    pub fn new(gpu: &'static Gpu) -> Result<Screen, String> {
        let smoothed = gpu.sampler(&SamplerDesc {
            min: Filter::Linear,
            mag: Filter::Linear,
            mip: Filter::Nearest,
            wrap: [Wrap::Clamp; 3],
            anisotropy: 1,
            compare: None,
            bias: 0,
            min_lod: 0,
            max_lod: 0f32.to_bits(),
            border: [0; 4],
        })?;
        Ok(Screen { gpu, vertex: gpu.module(&words(include_bytes!("own/screen.vert.spv")))?, pixel: gpu.module(&words(include_bytes!("own/screen.frag.spv")))?, made: Vec::new(), smoothed })
    }

    fn pipeline(&mut self, f: Format) -> Result<usize, String> {
        if let Some(i) = self.made.iter().position(|m| m.0 == f) {
            return Ok(i);
        }
        let mut d = PipelineDesc { vertex: Some(&self.vertex), pixel: Some(&self.pixel), samples: 1, ..Default::default() };
        d.colors[0] = f;
        d.blend[0].mask = 15;
        let p = self.gpu.graphics(&d)?;
        self.made.push((f, p));
        Ok(self.made.len() - 1)
    }

    /// Draws a picture (its place in the table, readable now) into an image of the window that can be drawn to now, black around
    /// it. Not within a pass.
    pub fn draw(&mut self, c: &mut Commands, picture: u32, size: (u32, u32), to: &View, window: (u32, u32), at: Rect, look: &Look) -> Result<(), String> {
        let p = self.pipeline(to.desc.format)?;
        let mut pass = Pass { colors: [None; 8], depth: None, width: window.0, height: window.1, layers: 1 };
        pass.colors[0] = Some((to, Load::Clear([0.0, 0.0, 0.0, 1.0])));
        c.begin(&pass);
        c.pipeline(&self.made[p].1);
        c.topology(Topology::Triangles);
        c.plain_state();
        c.viewports(&[Viewport { x: at.x as f32, y: at.y as f32, width: at.width as f32, height: at.height as f32, min: 0.0, max: 1.0 }], &[at]);
        let enlarged = at.width > size.0 || at.height > size.1;
        let mut flags = (look.bicubic && enlarged) as u32 | (look.gamma.is_some() as u32) << 1 | (look.over.is_some() as u32) << 2 | (look.before.is_some() as u32) << 5 | (look.only_menus as u32) << 6 | (look.coded as u32) << 7 | (look.television as u32) << 8;
        let (mut paper, mut ratio) = (200.0, 1.0);
        if let Some(h) = look.hdr {
            flags |= if h.linear { 16 } else { 8 };
            paper = h.paper.max(1.0);
            ratio = (h.peak / paper).max(1.0);
        }
        let f = f32::to_bits;
        let gamma = look.gamma.unwrap_or(0);
        c.words(0, &[size.0, size.1, picture, self.smoothed, look.over.unwrap_or(0), look.before.unwrap_or(0), gamma as u32, (gamma >> 32) as u32, flags, f(look.sharpen), f(paper), f(ratio), f(KNEE), f(look.light.power), f(look.light.scale), f(look.light.peak)]);
        c.draw(3, 1, 0, 0);
        c.end();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::place;
    #[test]
    fn a_picture_keeps_its_shape() {
        let r = place((1920, 1080), (1280, 1024), true);
        assert_eq!((r.x, r.y, r.width, r.height), (0, 152, 1280, 720));
        let r = place((1920, 1080), (3440, 1440), true);
        assert_eq!((r.x, r.y, r.width, r.height), (440, 0, 2560, 1440));
        assert_eq!(place((1920, 1080), (800, 800), false).height, 800);
    }
}
