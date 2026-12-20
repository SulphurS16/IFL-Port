//! The window's images, and a picture's way onto the next of them.

use crate::{Look, Screen, place};
use gpu::{Access, Gpu, Image, Present, Surface, Swapchain, View};

pub struct Window {
    g: &'static Gpu,
    images: Swapchain,
    screen: Screen,
    /// The size the window has now, in pixels.
    size: fn() -> (u32, u32),
    mode: Present,
    hdr: bool,
    /// The images are of another size than the window, or wrong otherwise.
    stale: bool,
}

/// What is shown: an image of a frame, its number in the device's table, its size.
pub struct Shown<'a> {
    pub image: &'a Image,
    pub number: u32,
    pub size: (u32, u32),
}

impl Window {
    pub fn new(g: &'static Gpu, s: Surface, size: fn() -> (u32, u32), mode: Present, hdr: bool) -> Result<Window, String> {
        Ok(Window { g, images: g.swapchain(s, size(), mode, hdr)?, screen: Screen::new(g)?, size, mode, hdr, stale: false })
    }
    /// How frames wait for the display from now on, and whether an HDR display gets HDR.
    pub fn set(&mut self, mode: Present, hdr: bool) {
        self.stale |= (mode, hdr) != (self.mode, self.hdr);
        (self.mode, self.hdr) = (mode, hdr);
    }
    /// Shows a picture that was drawn by what the device already has to do. False: there is nothing to show it on (minimized).
    pub fn show(&mut self, p: &Shown, look: &Look) -> Result<bool, String> {
        let size = (self.size)();
        if size.0 == 0 || size.1 == 0 {
            return Ok(false);
        }
        self.stale |= size != (self.images.width, self.images.height);
        // (A window that just changed can be wrong again at once: twice, then not this time.)
        for _ in 0..3 {
            if self.stale && !self.images.resize(size, self.mode, self.hdr)? {
                return Ok(false);
            }
            self.stale = false;
            let Some(next) = self.images.acquire()? else {
                self.stale = true;
                continue;
            };
            let (to, view): (&Image, &View) = (&self.images.images[next.index], &self.images.views[next.index]);
            let window = (self.images.width, self.images.height);
            let mut c = self.g.commands()?;
            c.image(p.image, Access::All, Access::Read);
            c.image(to, Access::Taken, Access::Color);
            c.barriers();
            self.screen.draw(&mut c, p.number, p.size, view, window, place(p.size, window, true), look)?;
            c.image(to, Access::Color, Access::Present);
            c.barriers();
            self.g.submit(vec![c.finish()], &[next.wait], Some(next.signal))?;
            self.stale = !self.images.present(next)?;
            return Ok(true);
        }
        Ok(false)
    }
}
