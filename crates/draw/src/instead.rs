//! A step of the port's own in the place of some of a frame's: an upscaler where the game has its anti-aliasing.
//!
//! Whoever knows the game names the steps by their programs (`Places`). While that is on (`Card::instead_on`), draws with the programs left out
//! aren't made, and at the one that ends them the frame's recording is cut in two: what comes in their place is recorded by itself, between
//! the halves. So a frame that is run again for the pictures after it (`again`) gets it anew for each of them: such a step keeps something from
//! one picture to the next (`Instead::record`, `place`), which commands that are run twice couldn't.
//!
//! The scene can be drawn smaller (or larger) than what is shown: then the frame goes on, from the step on, in a target of the size shown
//! (`Larger`) instead of the one the step's result was for: what the engine draws there after (its interface), and what looks at it.

use crate::images::{Held, Target};
use crate::flat::Flat;
use crate::list::{Corners, Made, NONE, Stand};
use crate::programs::Program;
use crate::steady::Steady;
use crate::{Card, Frame};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// The steps by the names of their pixel programs, and where among what they read the step in their place finds what it needs.
pub struct Places {
    /// Those that aren't made.
    pub out: Vec<&'static str>,
    /// The last one of them: its target gets the result. (`kept`: it is made all the same, and the step comes after it.)
    pub at: &'static str,
    pub kept: bool,
    /// The picture before them, and how far each point of it moved: of which program, and which of the images it reads that were drawn to.
    pub color: (&'static str, usize),
    pub motion: (&'static str, usize),
    /// A program whose draws have the scene's depth for their own.
    pub depth: &'static str,
    /// Where the frame goes on from the step on.
    pub larger: Option<Larger>,
    /// The step wants to know where flat particles changed the lit picture.
    pub flat: Option<Arc<Flat>>,
    /// The glow is steadied (`steady`).
    pub glow: Option<Glow>,
}
/// The pixel program that takes the bright parts out of the lit picture (which is the one of the images it reads that is as large as the scene and has colours), and whether a frame's notes say that the one
/// before was of somewhere else.
pub struct Glow {
    pub at: &'static str,
    pub steady: Arc<Steady>,
    pub cut: fn(&[u8]) -> bool,
}
/// The same in a frame: its draw (the list, by where that lies, and its number there), what it draws to, the scene and how that moved.
pub(crate) struct Shine {
    pub steady: Arc<Steady>,
    pub at: (usize, u32),
    pub target: &'static Held,
    pub lit: &'static Held,
    pub motion: &'static Held,
    pub shares: u32,
    pub cut: bool,
}
/// A target of the size that is shown, with a depth of its own, and its number in the card's table for those who look at it.
#[derive(Clone, Copy)]
pub struct Larger {
    pub color: &'static Target,
    pub depth: &'static Target,
    pub entry: u32,
}
/// What a frame gives the step.
#[derive(Clone)]
pub struct Found {
    pub color: &'static Held,
    pub motion: &'static Held,
    pub depth: &'static Held,
    /// Where the result goes: the target of the last of the steps, or the larger one the frame goes on in.
    pub to: &'static Held,
    /// The target of the last of the steps, with what that drew where it is kept.
    pub was: &'static Held,
    /// Where the steps would have left this frame's picture for the next frame's to take for the one before.
    pub before: Option<&'static Held>,
    /// Where flat particles changed the lit picture (`Places::flat`), and whether there were any: else what it says is of a frame before.
    pub flat: Option<(Arc<Flat>, bool)>,
    /// What the glow's step keeps from frame to frame.
    pub glow: Option<&'static Held>,
}
/// While a step of ours is on: how many frames had all it needs, how many didn't (the engine smoothed those itself, or they had no scene), and in how many flat particles were found.
pub static FRAMES: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];

/// The flat particles of a frame: the first and the last draw of them (its list, by where that lies, and its number there), and the lit picture they are drawn into.
pub(crate) struct Particles {
    pub flat: Arc<Flat>,
    pub first: (usize, u32),
    pub last: (usize, u32),
    pub lit: &'static Held,
}
/// Another step (None: the game's own again), waiting for a frame's end, and where the one before goes then.
pub(crate) struct Next {
    new: Option<(Places, Box<dyn Instead>)>,
    back: std::sync::mpsc::Sender<Option<Box<dyn Instead>>>,
    /// A frame that knew of the change has left its picture where the frame's own steps go on from (`Card::instead_of`).
    left: bool,
}
/// A step that was wished for and hasn't come yet (`Card::wish_instead`).
pub struct Wish(std::sync::mpsc::Receiver<Option<Box<dyn Instead>>>);
impl Next {
    /// The frame's own steps are made again from then on.
    fn theirs(&self) -> bool {
        self.new.as_ref().is_none_or(|x| x.0.kept)
    }
}
/// The step itself.
pub trait Instead: Send {
    /// Its commands. `place`: 0 for the frame, else which of the pictures after it: each place's follow one another a frame apart.
    fn record(&mut self, k: &'static Card, c: &mut gpu::Commands, s: &Found, place: usize, f: &Frame) -> Result<(), String>;
}

/// The same places with the programs found: compared by where they lie, for each draw.
pub(crate) struct Known {
    out: Vec<*const Program>,
    at: Vec<*const Program>,
    kept: bool,
    /// The list the last of the steps is in: the lists of a frame lie one after another.
    list: *const Made,
    pub moved: Option<Moved>,
    pub particles: Option<Particles>,
    pub glow: Option<Shine>,
}
/// From the step on, what draws to a target draws to another, and what looks at it looks at that.
#[derive(Clone, Copy)]
pub(crate) struct Moved {
    pub from: &'static Held,
    pub to: Larger,
}
// SAFETY: programs stay for good; only their addresses are compared.
unsafe impl Send for Known {}
unsafe impl Sync for Known {}
/// What a draw is to the step.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum What {
    Drawn,
    LeftOut,
    /// The step comes in its place, or behind it.
    Here,
    Behind,
}
impl Known {
    pub fn what(&self, m: &Made, set: u32) -> What {
        let Some(p) = m.sets.get(set as usize).and_then(|s| s.program) else { return What::Drawn };
        let p = p as *const Program;
        if self.at.contains(&p) {
            if self.kept { What::Behind } else { What::Here }
        } else if self.out.contains(&p) {
            What::LeftOut
        } else {
            What::Drawn
        }
    }
    /// Whether all of a list comes after the step.
    pub fn after(&self, m: &Made) -> bool {
        m as *const Made > self.list
    }
}
impl Moved {
    /// How things stand for a draw to the one, for the other: its view and what is cut away are as much larger.
    pub fn stand(&self, s: &Stand) -> Option<Stand> {
        let t = s.colors[0].filter(|t| std::ptr::eq(t.held, self.from))?;
        let mut n = s.clone();
        n.colors[0] = Some(self.to.color);
        n.depth = s.depth.map(|_| self.to.depth);
        let by = (self.to.color.width as f32 / t.width as f32, self.to.color.height as f32 / t.height as f32);
        let (v, r) = &mut n.view;
        (v.x, v.y, v.width, v.height) = (v.x * by.0, v.y * by.1, v.width * by.0, v.height * by.1);
        // (Outwards to whole points.)
        let (x, y) = ((r.x as f32 * by.0).floor(), (r.y as f32 * by.1).floor());
        let (x1, y1) = (((r.x as f32 + r.width as f32) * by.0).ceil(), ((r.y as f32 + r.height as f32) * by.1).ceil());
        *r = gpu::Rect { x: x as i32, y: y as i32, width: (x1 - x) as u32, height: (y1 - y) as u32 };
        Some(n)
    }
}

/// The draws of a frame that put flat particles into its lit picture: each a four of corners for as many as the card counted.
fn particles(lists: &[Made], flat: &Arc<Flat>) -> Option<Particles> {
    let (mut first, mut last) = (None, None);
    for m in lists {
        for (i, d) in m.draws.iter().enumerate().filter(|x| matches!(x.1.corners, Corners::Indirect { indices: None, .. }) && x.1.pixel != NONE) {
            if let Some(t) = m.stands[d.stand as usize].colors[0].filter(|t| flat.fits(t.held.image)) {
                let at = (m as *const Made as usize, i as u32, t.held);
                first = first.or(Some(at));
                // (All of them into one: another picture's would say nothing of this one.)
                last = Some(at).filter(|l| std::ptr::eq(l.2, first.unwrap().2)).or(last);
            }
        }
    }
    if crate::flat::ASKED.swap(false, Relaxed) {
        // (For tests: what draws there are whose numbers the card counted, and what they are drawn into.)
        let mut into: std::collections::BTreeMap<String, u32> = Default::default();
        for m in lists {
            for d in m.draws.iter().filter(|d| matches!(d.corners, Corners::Indirect { .. })) {
                let plain = matches!(d.corners, Corners::Indirect { indices: None, .. });
                let t = m.stands[d.stand as usize].colors[0].map_or("no colour".to_string(), |t| format!("{}x{} format {}", t.held.image.desc.width, t.held.image.desc.height, t.held.image.desc.format.0));
                *into.entry(format!("{} into {t}{}", if plain { "plain" } else { "by indices" }, if d.pixel == NONE { ", no pixel program" } else { "" })).or_default() += 1;
            }
        }
        gpu::say(1, &format!("the mask for the upscaler, for scenes of {}x{}: {}; draws by numbers of the card's: {into:?}", flat.size.0, flat.size.1, if first.is_some() { "particles found" } else { "none found" }));
    }
    let (f, l) = (first?, last?);
    Some(Particles { flat: flat.clone(), first: (f.0, f.1), last: (l.0, l.1), lit: f.2 })
}

/// The step of a frame that takes its bright parts out. (Looked for from the end: it is one of the last.) `shares`: by which number it is read what flat particles changed, if there were any.
fn shine(lists: &[Made], g: &Glow, motion: &'static Held, shares: Option<u32>, notes: &[u8]) -> Option<Shine> {
    let size = (motion.image.desc.width, motion.image.desc.height);
    for m in lists.iter().rev() {
        for (i, d) in m.draws.iter().enumerate().rev().filter(|x| x.1.pixel != NONE) {
            let s = m.sets.get(d.pixel as usize).filter(|s| s.program.is_some_and(|p| p.name == g.at));
            let (Some(s), Some(t)) = (s, m.stands[d.stand as usize].colors[0]) else { continue };
            let lit = m.images[s.images.0 as usize..s.images.1 as usize].iter().map(|i| i.held).find(|h| !h.is_depth() && (h.image.desc.width, h.image.desc.height) == size)?;
            g.steady.keeps(t.held.image)?;
            g.steady.frame();
            return Some(Shine { steady: g.steady.clone(), at: (m as *const Made as usize, i as u32), target: t.held, lit, motion, shares: shares.unwrap_or(u32::MAX), cut: (g.cut)(notes) });
        }
    }
    None
}

impl Card {
    /// Puts a step in the place of some of the frame's, from the next frame on; None: the game's own again. What was there before (the card may
    /// still be at it). Waits for the end of a frame: one that was begun with a step is ended with it.
    pub fn put_instead(&self, places: Places, step: Option<Box<dyn Instead>>) -> Option<Box<dyn Instead>> {
        self.instead_came(self.wish_instead(places, step))
    }
    /// The first half of it, which waits for nothing: the wish stands. With what comes back `instead_came` waits.
    pub fn wish_instead(&self, places: Places, step: Option<Box<dyn Instead>>) -> Wish {
        let (back, was) = std::sync::mpsc::channel();
        *self.instead_next.lock() = Some(Next { new: step.map(|s| (places, s)), back, left: false });
        Wish(was)
    }
    /// Waits until the wish has come true, and gives what was there before.
    pub fn instead_came(&self, w: Wish) -> Option<Box<dyn Instead>> {
        use std::sync::mpsc::RecvTimeoutError::*;
        match w.0.recv_timeout(std::time::Duration::from_millis(500)) {
            Ok(was) => was,
            // (Another wish took its place before it came true: what this one brought is gone, no frame ever had it.)
            Err(Disconnected) => None,
            // (No frames come, or none with a scene: at once.)
            Err(Timeout) => {
                self.instead_changes(true);
                w.0.try_recv().ok().flatten()
            }
        }
    }
    /// The same at once, between two frames: for when the pictures get another size. Whoever calls it has waited for all before (`Card::all_through`).
    pub fn put_instead_now(&self, places: Places, step: Option<Box<dyn Instead>>) -> Option<Box<dyn Instead>> {
        let (back, was) = std::sync::mpsc::channel();
        *self.instead_next.lock() = Some(Next { new: step.map(|s| (places, s)), back, left: false });
        self.instead_changes(true);
        was.try_recv().ok().flatten()
    }
    /// A frame is over, the pictures after it too: a change that waits takes effect. Back to the frame's own steps only once a frame has left them its
    /// picture: with the pictures after it a frame is long on its way, and a change that came while it was knew nothing of that yet. (The frame's own
    /// smoothing then went on from what it had kept last, minutes ago and in another street, for one frame.) `at_once`: whatever is missing.
    pub(crate) fn instead_changes(&self, at_once: bool) {
        let n = {
            let mut l = self.instead_next.lock();
            let ours = self.instead.lock().as_ref().is_some_and(|x| !x.0.kept);
            match l.as_ref() {
                None => return,
                Some(n) if n.theirs() && ours && !n.left && !at_once => return,
                _ => l.take().unwrap(),
            }
        };
        self.instead_on.store(n.new.is_some(), Relaxed);
        let was = std::mem::replace(&mut *self.instead.lock(), n.new).map(|x| x.1);
        let _ = n.back.send(was);
    }

    /// Whether a frame has all the step needs: what that is, and its programs. (Looked for from the frame's end: it is one of the last.)
    pub(crate) fn instead_in(&self, lists: &[Made], notes: &[u8]) -> Option<(Found, Known)> {
        if !self.instead_on.load(Relaxed) {
            return None;
        }
        let i = self.instead.lock();
        let (p, _) = i.as_ref()?;
        let mut known = Known { out: Vec::new(), at: Vec::new(), kept: p.kept, list: std::ptr::null(), moved: None, particles: None, glow: None };
        let (mut color, mut motion, mut depth, mut was, mut before) = (None, None, None, None, None);
        for m in lists.iter().rev() {
            for d in m.draws.iter().rev() {
                let Some(s) = m.sets.get(d.pixel as usize).filter(|_| d.pixel != NONE) else { continue };
                let Some(program) = s.program else { continue };
                let name = program.name.as_str();
                let read = |n: usize| m.images[s.images.0 as usize..s.images.1 as usize].iter().filter(|i| !i.writes).nth(n).map(|i| i.held);
                let stand = &m.stands[d.stand as usize];
                if name == p.at {
                    if was.is_none() {
                        was = stand.colors[0].map(|c| c.held);
                        known.list = m;
                    }
                    known.at.push(program);
                } else if p.out.contains(&name) {
                    known.out.push(program);
                }
                if name == p.color.0 {
                    color = color.or(read(p.color.1));
                    before = before.or(stand.colors[0].map(|c| c.held));
                }
                if name == p.motion.0 {
                    motion = motion.or(read(p.motion.1));
                }
                if name == p.depth {
                    depth = depth.or(stand.depth.map(|z| z.held));
                }
            }
            // (All of them lie in one list, or in ones next to each other.)
            if was.is_some() && color.is_some() && motion.is_some() && depth.is_some() {
                break;
            }
        }
        let all = was.is_some() && color.is_some() && motion.is_some() && depth.is_some();
        FRAMES[!all as usize].fetch_add(1, Relaxed);
        let was = was?;
        known.moved = p.larger.map(|to| Moved { from: was, to });
        known.particles = p.flat.as_ref().and_then(|f| particles(lists, f));
        FRAMES[2].fetch_add(known.particles.is_some() as u32, Relaxed);
        let flat = p.flat.clone().map(|f| (f, known.particles.is_some()));
        if let (Some(g), Some(motion)) = (p.glow.as_ref().filter(|_| crate::steady::ON.load(Relaxed)), motion) {
            known.glow = shine(lists, g, motion, flat.as_ref().filter(|f| f.1).map(|f| f.0.shares_now()), notes);
        }
        let glow = known.glow.as_ref().and_then(|g| g.steady.keeps(g.target.image));
        Some((Found { color: color?, motion: motion?, depth: depth?, to: p.larger.map_or(was, |l| l.color.held), was, before, flat, glow }, known))
    }

    /// The step's commands for a frame or a picture after it.
    pub(crate) fn instead_of(&'static self, s: &Found, place: usize, f: &Frame) -> Result<gpu::Submission, String> {
        let mut c = self.g.commands()?;
        c.buffers(gpu::Access::All, gpu::Access::All);
        c.barriers();
        // (The frame's own steps from the next frame on, after a while without them: they take the picture before this one from where they left it
        // last. Unless this one is put there, the next frame is mixed with one from back then.)
        let theirs_next = place == 0
            && self.instead_next.lock().as_mut().filter(|n| n.theirs()).is_some_and(|n| {
                n.left = true;
                true
            });
        let r = match self.instead.lock().as_mut() {
            Some((places, step)) => {
                if theirs_next && !places.kept && let Some(before) = s.before {
                    let (a, b) = (s.color.image.desc, before.image.desc);
                    let whole = |d: gpu::ImageDesc| gpu::Region { size: [d.width, d.height, 1], layers: 1, ..Default::default() };
                    if a.format.family() == b.format.family() && (a.width, a.height) == (b.width, b.height) {
                        c.copy_image(s.color.image, &whole(a), before.image, &whole(b));
                    } else {
                        c.blit(s.color.image, &whole(a), before.image, &whole(b), false);
                    }
                    c.buffers(gpu::Access::All, gpu::Access::All);
                    c.barriers();
                }
                step.record(self, &mut c, s, place, f)
            }
            None => Err("the step is gone".into()),
        };
        if let Err(e) = r {
            // (The picture as it was before the steps left out, where it is as large.)
            static SAID: AtomicU32 = AtomicU32::new(0);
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
