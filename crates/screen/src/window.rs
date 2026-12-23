//! The window's images, a picture's way onto the next of them, and when it is shown: a thread of its own hands each picture to the display
//! at its moment, so whoever draws never waits for that.

use crate::{Look, Screen, place};
use gpu::{Access, Gpu, Image, Present, Presented, Surface, Swapchain, View};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub struct Window {
    g: &'static Gpu,
    shared: Arc<Shared>,
    screen: Screen,
    /// The size the window has now, in pixels.
    size: fn() -> (u32, u32),
    mode: Present,
    hdr: bool,
    more: u32,
    /// The images are of another size than the window, or wrong otherwise.
    stale: bool,
}

/// What the thread that shows shares with who draws.
struct Shared {
    images: Mutex<Swapchain>,
    /// Pictures drawn, in their order, each with its moment, and whether it is one between two frames.
    drawn: Mutex<VecDeque<(Presented, Instant, bool)>>,
    more: Condvar,
    stale: AtomicBool,
    /// Pictures shown (the frames, those between), those between that came late (their moment had passed by a millisecond when they were
    /// drawn, or the next frame was there already), and microseconds between one picture and the next: the sum of how far each step was from
    /// the one before it.
    counts: [AtomicU64; 4],
    last: Mutex<(Option<Instant>, f64)>,
}

/// What is shown: an image of a frame, its number in the device's table, its size.
pub struct Shown<'a> {
    pub image: &'a Image,
    pub number: u32,
    pub size: (u32, u32),
}

impl Shared {
    /// Hands the pictures over, each at its moment. (One whose moment is still to come goes at once when the next frame's picture is there.)
    fn run(&self) {
        loop {
            let (p, when, between) = {
                let mut q = self.drawn.lock().unwrap();
                loop {
                    let Some(&(_, when, _)) = q.front() else {
                        q = self.more.wait(q).unwrap();
                        continue;
                    };
                    let left = when.saturating_duration_since(Instant::now());
                    if left.is_zero() || q.iter().skip(1).any(|x| !x.2) {
                        break q.pop_front().unwrap();
                    }
                    // (The system's sleep is good to half a millisecond or so; the rest is waited for awake.)
                    drop(q);
                    if left > Duration::from_micros(1500) {
                        std::thread::sleep((left - Duration::from_millis(1)).min(Duration::from_millis(1)));
                    } else {
                        std::thread::yield_now();
                    }
                    q = self.drawn.lock().unwrap();
                }
            };
            let now = Instant::now();
            let r = self.images.lock().unwrap().present(p);
            match r {
                Ok(true) => {}
                Ok(false) => self.stale.store(true, Relaxed),
                Err(e) => gpu::say(1, &format!("the window: {e}")),
            }
            self.counts[between as usize].fetch_add(1, Relaxed);
            if between && now.saturating_duration_since(when) > Duration::from_millis(1) {
                self.counts[2].fetch_add(1, Relaxed);
            }
            let mut l = self.last.lock().unwrap();
            if let Some(t) = l.0 {
                let step = (now - t).as_secs_f64() * 1e6;
                self.counts[3].fetch_add((step - l.1).abs() as u64, Relaxed);
                l.1 = step;
            }
            l.0 = Some(now);
        }
    }
}

impl Window {
    pub fn new(g: &'static Gpu, s: Surface, size: fn() -> (u32, u32), mode: Present, hdr: bool) -> Result<Window, String> {
        let shared = Arc::new(Shared { images: Mutex::new(g.swapchain(s, size(), mode, hdr)?), drawn: Mutex::default(), more: Condvar::new(), stale: AtomicBool::new(false), counts: Default::default(), last: Mutex::default() });
        let to = shared.clone();
        std::thread::Builder::new()
            .name("shows".into())
            .spawn(move || to.run())
            .map_err(|e| e.to_string())?;
        Ok(Window { g, shared, screen: Screen::new(g)?, size, mode, hdr, more: 0, stale: false })
    }
    /// How frames wait for the display from now on, whether an HDR display gets HDR, how many pictures between two frames there may be.
    pub fn set(&mut self, mode: Present, hdr: bool, more: u32) {
        self.stale |= (mode, hdr, more) != (self.mode, self.hdr, self.more);
        (self.mode, self.hdr, self.more) = (mode, hdr, more);
    }
    /// Pictures shown since this was last asked: frames, pictures between them, how many of these came late; and how uneven the steps from
    /// one to the next were, in microseconds.
    pub fn shown(&self) -> (u64, u64, u64, u64) {
        let [a, b, c, d] = std::array::from_fn(|i| self.shared.counts[i].swap(0, Relaxed));
        (a, b, c, d / (a + b).max(1))
    }
    /// Shows a picture that was drawn by what the device already has to do, at a moment (`between`: a picture between two frames, left out where
    /// no image is free). False: there is nothing to show it on (minimized).
    pub fn show(&mut self, p: &Shown, look: &Look, when: Instant, between: bool) -> Result<bool, String> {
        let size = (self.size)();
        if size.0 == 0 || size.1 == 0 {
            return Ok(false);
        }
        self.stale |= self.shared.stale.swap(false, Relaxed);
        // (A window that just changed can be wrong again at once: twice, then not this time.)
        for _ in 0..3 {
            let mut images = self.shared.images.lock().unwrap();
            self.stale |= size != (images.width, images.height);
            if self.stale {
                // (What was drawn into the old images goes with them.)
                self.shared.drawn.lock().unwrap().clear();
                images.more = self.more;
                if !images.resize(size, self.mode, self.hdr)? {
                    return Ok(false);
                }
            }
            self.stale = false;
            let next = if between { images.acquire_now()? } else { images.acquire()? };
            let Some(next) = next else {
                if between {
                    return Ok(false);
                }
                self.stale = true;
                continue;
            };
            let (to, view): (&Image, &View) = (&images.images[next.index], &images.views[next.index]);
            let window = (images.width, images.height);
            let mut c = self.g.commands()?;
            c.image(p.image, Access::All, Access::Read);
            c.image(to, Access::Taken, Access::Color);
            c.barriers();
            self.screen.draw(&mut c, p.number, p.size, view, window, place(p.size, window, true), look)?;
            c.image(to, Access::Color, Access::Present);
            c.barriers();
            self.g.submit(vec![c.finish()], &[next.wait], Some(next.signal))?;
            drop(images);
            self.shared.drawn.lock().unwrap().push_back((next, when, between));
            self.shared.more.notify_one();
            return Ok(true);
        }
        Ok(false)
    }
}
