//! A step of the port's own in the place of some of a frame's: an upscaler where the game has its anti-aliasing.
//!
//! Whoever knows the game names the steps by their programs (`Places`). While that is on (`Card::instead_on`), draws with the programs left out
//! aren't made, and at the one that ends them the frame's recording is cut in two: what comes in their place is recorded by itself, between
//! the halves. So a frame that is run again for the pictures after it (`again`) gets it anew for each of them: such a step keeps something from
//! one picture to the next (`Instead::record`, `place`), which commands that are run twice couldn't.

use crate::images::Held;
use crate::list::{Made, NONE};
use crate::programs::Program;
use crate::{Card, Frame};
use std::sync::atomic::Ordering::Relaxed;

/// The steps by the names of their pixel programs, and where among what they read the step in their place finds what it needs.
pub struct Places {
    pub out: Vec<&'static str>,
    /// The last one of them: its target gets the result, and its depth is the scene's.
    pub at: &'static str,
    /// The picture before them, and how far each point of it moved: of which program, and which of the images it reads that were drawn to.
    pub color: (&'static str, usize),
    pub motion: (&'static str, usize),
}
/// What a frame gives the step.
#[derive(Clone, Copy)]
pub struct Found {
    pub color: &'static Held,
    pub motion: &'static Held,
    pub depth: &'static Held,
    pub to: &'static Held,
}
/// The step itself.
pub trait Instead: Send {
    /// Its commands. `place`: 0 for the frame, else which of the pictures after it: each place's follow one another a frame apart.
    fn record(&mut self, k: &'static Card, c: &mut gpu::Commands, s: &Found, place: usize, f: &Frame) -> Result<(), String>;
}

/// The same places with the programs found: compared by where they lie, for each draw.
#[derive(Default)]
pub(crate) struct Known {
    out: Vec<*const Program>,
    at: Vec<*const Program>,
}
// SAFETY: programs stay for good; only their addresses are compared.
unsafe impl Send for Known {}
unsafe impl Sync for Known {}
/// What a draw is to the step.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum What {
    Drawn,
    LeftOut,
    Here,
}
impl Known {
    pub fn what(&self, m: &Made, set: u32) -> What {
        let Some(p) = m.sets.get(set as usize).and_then(|s| s.program) else { return What::Drawn };
        let p = p as *const Program;
        if self.at.contains(&p) {
            What::Here
        } else if self.out.contains(&p) {
            What::LeftOut
        } else {
            What::Drawn
        }
    }
}

impl Card {
    /// Puts a step in the place of some of the frame's, from the next frame on; None: the game's own again. What was there before (the card may
    /// still be at it).
    pub fn put_instead(&self, places: Places, step: Option<Box<dyn Instead>>) -> Option<Box<dyn Instead>> {
        self.instead_on.store(step.is_some(), Relaxed);
        std::mem::replace(&mut *self.instead.lock(), step.map(|s| (places, s))).map(|x| x.1)
    }

    /// Whether a frame has all the step needs: what that is, and its programs. (Looked for from the frame's end: it is one of the last.)
    pub(crate) fn instead_in(&self, lists: &[Made]) -> Option<(Found, Known)> {
        if !self.instead_on.load(Relaxed) {
            return None;
        }
        let i = self.instead.lock();
        let (p, _) = i.as_ref()?;
        let (mut known, mut color, mut motion, mut to) = (Known::default(), None, None, None);
        for m in lists.iter().rev() {
            for d in m.draws.iter().rev() {
                let Some(s) = m.sets.get(d.pixel as usize).filter(|_| d.pixel != NONE) else { continue };
                let Some(program) = s.program else { continue };
                let name = program.name.as_str();
                let read = |n: usize| m.images[s.images.0 as usize..s.images.1 as usize].iter().filter(|i| !i.writes).nth(n).map(|i| i.held);
                if name == p.at {
                    let stand = &m.stands[d.stand as usize];
                    to = to.or(stand.colors[0].zip(stand.depth).map(|(c, z)| (c.held, z.held)));
                    known.at.push(program);
                } else if p.out.contains(&name) {
                    known.out.push(program);
                }
                if name == p.color.0 {
                    color = color.or(read(p.color.1));
                }
                if name == p.motion.0 {
                    motion = motion.or(read(p.motion.1));
                }
            }
            // (All of them lie in one list, or in ones next to each other.)
            if to.is_some() && color.is_some() && motion.is_some() {
                break;
            }
        }
        let (to, depth) = to?;
        Some((Found { color: color?, motion: motion?, depth, to }, known))
    }

    /// The step's commands for a frame or a picture after it.
    pub(crate) fn instead_of(&'static self, s: &Found, place: usize, f: &Frame) -> Result<gpu::Submission, String> {
        let mut c = self.g.commands()?;
        c.buffers(gpu::Access::All, gpu::Access::All);
        c.barriers();
        let r = match self.instead.lock().as_mut() {
            Some((_, step)) => step.record(self, &mut c, s, place, f),
            None => Err("the step is gone".into()),
        };
        if let Err(e) = r {
            // (The picture as it was before the steps left out, where it is as large.)
            static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if SAID.fetch_add(1, Relaxed) < 8 {
                gpu::say(1, &format!("a step in the place of the frame's own: {e}"));
            }
            let (a, b) = (s.color.image.desc, s.to.image.desc);
            if (a.width, a.height) == (b.width, b.height) {
                let r = gpu::Region { size: [a.width, a.height, 1], layers: 1, ..Default::default() };
                c.copy_image(s.color.image, &r, s.to.image, &r);
            }
        }
        c.buffers(gpu::Access::All, gpu::Access::All);
        c.barriers();
        Ok(c.finish())
    }
}
