//! Rays in the place of some of a frame's steps: how open each point is, whether the sun sees it, asked of the triangles the frame has drawn.
//!
//! Whoever knows the game names a step by its pixel program (`Places`) and gives the program that sends rays instead. Where the step comes, what it is about is run
//! once more as compute by its own vertex programs (`shaders::Variant::corners`): what bends, sways or stands there many times is where it is in the picture,
//! or on the map. Those triangles are sorted for rays, anew for each frame, and the step's pixels ask them. Everything else about the step stays: where it
//! draws, what it is given, how it is mixed.
//!
//! All of it is recorded in the step's place, by address, and keeps nothing: a frame that is run again for the pictures after it does it again for their camera.

use crate::Card;
use crate::images::{Held, OwnMap, Target};
use crate::list::{Corners, Made, NONE, Uniform};
use crate::play::Player;
use crate::programs::Planned;
use gnm::record::Op;
use gpu::{Access, Buffer, Pipeline, Topology, Tree, Triangles};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

/// What a step's rays meet, by the images the step reads (its number among those that were drawn).
#[derive(Clone, Copy)]
pub enum Of {
    /// All that was drawn into this one before: where it stands in the picture.
    Picture(usize),
    /// All that was drawn into this depth map since it was cleared: where it stands on the map, which looks straight along one axis. What has holes isn't
    /// there: it is drawn into a map of its own, for the step's program to look at as the step looked at the whole one.
    Map(usize),
}
/// The steps whose place they take.
pub struct Places {
    /// Their pixel programs, by name.
    pub steps: Vec<&'static str>,
    pub of: Of,
    /// So many of a frame's steps at most, the first ones that come; the others stay the game's.
    pub most: usize,
    /// The program that sends the rays: it is given all that the step's own is given, and in its push constants the tree's address, how many rays, and the entry
    /// of the map of what has holes (`NONE`: there is none).
    pub program: Vec<u32>,
    pub rays: u32,
}
/// Two kinds at most: how open things are, and what the sun sees.
pub const KINDS: usize = 2;

struct Kind {
    places: Places,
    /// Its pipelines, by the steps' own.
    made: Vec<(*const Planned, Arc<Pipeline>)>,
}
// SAFETY: a step's pipeline is only compared by where it lies.
unsafe impl Send for Kind {}
/// What is kept from one frame to the next, to be taken again.
pub(crate) struct Rays {
    kinds: [Option<Kind>; KINDS],
    corners: Option<Arc<Buffer>>,
    work: Option<Arc<Buffer>>,
    /// A bottom tree and a top one for each of a frame's steps, and the places in the top ones.
    trees: Vec<(Option<Arc<Tree>>, Arc<Tree>)>,
    places: Arc<Buffer>,
    holes: Option<OwnMap>,
    /// For the log: triangles, draws, and draws that weren't there yet.
    last: (u32, u32, u32),
}
/// One of the frame's draws, to be run for its corners.
struct Cast {
    program: &'static Pipeline,
    uniforms: Vec<Uniform>,
    /// The address of its indices (0: none), its bits (`shaders::emit::corners`), corners of one instance, instances, and its first corner's place among all.
    indices: u64,
    bits: u32,
    each: u32,
    instances: u32,
    first: u32,
}
/// What takes the place of one step.
struct Sending {
    /// The step's draw: the list, the draw's number.
    at: (usize, u32),
    casts: Vec<Cast>,
    /// Its first corner's place, corners that nothing shines through, and behind them those of things with holes.
    from: u32,
    whole: u32,
    holed: u32,
    /// Draws that go into the map of what has holes.
    holes: Vec<(*const Made, u32)>,
    map: Option<(&'static Target, u32)>,
    /// The map was made for this frame.
    fresh: bool,
    rays: u32,
    pipeline: Arc<Pipeline>,
    tree: Arc<Tree>,
    top: Arc<Tree>,
    place: u64,
}
/// All of a frame's.
pub(crate) struct Casts {
    sendings: Vec<Sending>,
    corners: Arc<Buffer>,
    work: (Arc<Buffer>, u64),
    places: Arc<Buffer>,
}
// SAFETY: the lists it names stay where they are while the frame's commands are made, which is as long as it is used.
unsafe impl Send for Casts {}
unsafe impl Sync for Casts {}
/// More corners than this aren't sorted for one frame (what comes after them is left out).
const MOST: u32 = 15 << 20;
/// Steps a frame has at most, and the bytes of a place in a top tree.
const STEPS: usize = 8;
const PLACE: u64 = 64;
/// Lanes a run of a corners' program has, and how many groups one run may have.
const LANES: u32 = 64;
const GROUPS: u32 = 65535;

impl Rays {
    fn new(g: &'static gpu::Gpu) -> Result<Rays, String> {
        if !g.caps.rays {
            return Err("the graphics card or its driver sends no rays".into());
        }
        Ok(Rays { kinds: [None, None], corners: None, work: None, trees: Vec::new(), places: Arc::new(g.buffer(STEPS as u64 * PLACE)?), holes: None, last: (0, 0, 0) })
    }
    /// What the frame's steps meet, and memory for what is made of it. None: it has none of them.
    fn of(&mut self, k: &'static Card, lists: &[Made]) -> Option<Casts> {
        let mut found: Vec<Sending> = Vec::new();
        self.last = (0, 0, 0);
        // What was drawn with colours so far, and what was drawn into each map since it was cleared: the list, the draw.
        let mut drawn: Vec<(usize, u32)> = Vec::new();
        let mut maps: Vec<(*const Held, Vec<(usize, u32)>)> = Vec::new();
        let mut next = 0;
        // (How many of each kind's steps have come.)
        let mut came = [0; KINDS];
        for (l, m) in lists.iter().enumerate() {
            for op in &m.ops {
                let Op::Draw { made } = *op else { continue };
                if made == NONE {
                    continue;
                }
                let d = &m.draws[made as usize];
                let s = &m.stands[d.stand as usize];
                if matches!(d.corners, Corners::Count(3)) && found.len() < STEPS && let Some(p) = m.sets.get(d.pixel as usize).and_then(|s| s.program)
                    && let Some(kind) = self.kinds.iter().position(|x| x.as_ref().is_some_and(|x| x.places.steps.contains(&p.name.as_str())))
                    && { came[kind] += 1; came[kind] <= self.kinds[kind].as_ref()?.places.most }
                {
                    let set = &m.sets[d.pixel as usize];
                    let reads = |n: usize| m.images[set.images.0 as usize..set.images.1 as usize].iter().filter(|i| !i.writes).nth(n).map(|i| i.held);
                    let of = self.kinds[kind].as_ref()?.places.of;
                    let sending = match of {
                        Of::Picture(n) => reads(n).and_then(|h| {
                            let into = |x: &(usize, u32)| {
                                let m = &lists[x.0];
                                m.stands[m.draws[x.1 as usize].stand as usize].colors.iter().flatten().any(|t| std::ptr::eq(t.held, h))
                            };
                            let l: Vec<_> = drawn.iter().copied().filter(into).collect();
                            self.sending(k, lists, kind, d.pipeline, &l, &mut next, found.len())
                        }),
                        Of::Map(n) => reads(n).and_then(|h| {
                            let i = maps.iter().position(|x| std::ptr::eq(x.0, h))?;
                            let l = maps.swap_remove(i).1;
                            self.sending(k, lists, kind, d.pipeline, &l, &mut next, found.len())
                        }),
                    };
                    if let Some(mut x) = sending {
                        x.at = (m as *const Made as usize, made);
                        found.push(x);
                    }
                    continue;
                }
                let Some(z) = s.depth else { continue };
                if s.clears.0.is_some() {
                    maps.retain(|x| !std::ptr::eq(x.0, z.held));
                } else if s.clears.1.is_none() && s.raster.depth_test && s.raster.depth_write {
                    if s.colors.iter().any(Option::is_some) {
                        drawn.push((l, made));
                    } else {
                        match maps.iter_mut().find(|x| std::ptr::eq(x.0, z.held)) {
                            Some(x) => x.1.push((l, made)),
                            None => maps.push((z.held, vec![(l, made)])),
                        }
                    }
                }
            }
        }
        if found.is_empty() {
            return None;
        }
        let corners = grown(k.g, &mut self.corners, next as u64 * 12)?;
        // (The trees are as large as theirs need: asked once the corners' addresses don't matter.)
        let work = self.work.clone()?;
        let at = work.address.next_multiple_of(k.g.caps.scratch_align);
        Some(Casts { sendings: found, corners, work: (work, at), places: self.places.clone() })
    }
    /// One step's: its draws' corners get their places behind those of the steps before, its trees are there.
    #[allow(clippy::too_many_arguments)]
    fn sending(&mut self, k: &'static Card, lists: &[Made], kind: usize, step: &'static Planned, draws: &[(usize, u32)], next: &mut u32, number: usize) -> Option<Sending> {
        let on_map = matches!(self.kinds[kind].as_ref()?.places.of, Of::Map(_));
        let (mut whole, mut holed, mut holes) = (Vec::new(), Vec::new(), Vec::new());
        let mut like = None;
        for &(l, made) in draws {
            let m = &lists[l];
            let d = &m.draws[made as usize];
            let s = &m.stands[d.stand as usize];
            let has_holes = m.sets.get(d.pixel as usize).and_then(|s| s.program).is_some_and(|p| p.source.leaves_out());
            if on_map {
                like = s.depth;
                if has_holes {
                    holes.push((m as *const Made, made));
                    continue;
                }
            }
            if s.topology != Topology::Triangles || s.quads {
                continue;
            }
            let (indices, wide, each) = match d.corners {
                Corners::Count(n) => (0, false, n),
                Corners::Indices { piece, at, count, wide } => (piece.buffer.address + at, wide, count),
                Corners::Indirect { .. } => continue,
            };
            let v = &m.sets[d.vertex as usize];
            let Some(program) = v.program.and_then(|p| k.programs.corners(p)) else {
                self.last.2 += 1;
                continue;
            };
            if each < 3 || d.instances == 0 {
                continue;
            }
            let uniforms = m.uniforms[v.uniforms.0 as usize..v.uniforms.1 as usize].to_vec();
            let c = Cast { program, uniforms, indices, bits: wide as u32 | (on_map as u32) << 1, each: each / 3 * 3, instances: d.instances, first: 0 };
            if has_holes { &mut holed } else { &mut whole }.push(c);
        }
        let from = *next;
        let mut give = |l: &mut Vec<Cast>| {
            let from = *next;
            l.retain_mut(|c| {
                let n = c.each as u64 * c.instances as u64;
                let fits = *next as u64 + n <= MOST as u64;
                if fits {
                    c.first = *next;
                    *next += n as u32;
                }
                fits
            });
            *next - from
        };
        let (a, b) = (give(&mut whole), give(&mut holed));
        whole.append(&mut holed);
        self.last.0 += (a + b) / 3;
        self.last.1 += whole.len() as u32;
        // Trees and memory to work in, larger where this frame needs more than any before it.
        let g = k.g;
        let said = |e: String| gpu::say(1, &e);
        while self.trees.len() <= number {
            self.trees.push((None, Arc::new(g.tree(g.size_of_top(1).tree, true).map_err(said).ok()?)));
        }
        let need = g.size_of(&triangles(0, a, b));
        let t = &mut self.trees[number];
        if t.0.as_ref().is_none_or(|t| t.size < need.tree) {
            t.0 = Some(Arc::new(g.tree(need.tree + need.tree / 2, false).map_err(said).ok()?));
        }
        let (tree, top) = (t.0.clone()?, t.1.clone());
        grown(g, &mut self.work, need.scratch.max(g.size_of_top(1).scratch) + g.caps.scratch_align)?;
        // The map of what has holes.
        let (mut map, mut fresh) = (None, false);
        if !holes.is_empty() && let Some(t) = like {
            if self.holes.as_ref().is_none_or(|h| (h.target.width, h.target.height) != (t.width, t.height)) {
                self.holes = Some(k.images.map_like(t).map_err(said).ok()?);
                fresh = true;
            }
            map = self.holes.as_ref().map(|h| (h.target, h.entry));
        }
        let kind = self.kinds[kind].as_mut()?;
        let pipeline = match kind.made.iter().find(|x| std::ptr::eq(x.0, step)) {
            Some(x) => x.1.clone(),
            None => {
                let p = Arc::new(k.programs.with_pixel(step, &kind.places.program).map_err(said).ok()?);
                kind.made.push((step, p.clone()));
                p
            }
        };
        Some(Sending { at: (0, 0), casts: whole, from, whole: a, holed: b, holes, map, fresh, rays: kind.places.rays, pipeline, tree, top, place: number as u64 * PLACE })
    }
}
/// Memory that is as large as it has to be.
fn grown(g: &'static gpu::Gpu, b: &mut Option<Arc<Buffer>>, n: u64) -> Option<Arc<Buffer>> {
    if b.as_ref().is_none_or(|b| b.size < n) {
        *b = Some(Arc::new(g.buffer((n + n / 2).max(1 << 16)).map_err(|e| gpu::say(1, &e)).ok()?));
    }
    b.clone()
}
/// The two kinds, in memory one behind the other.
fn triangles(from: u64, whole: u32, holed: u32) -> [Triangles; 2] {
    [Triangles { corners: from, count: whole / 3, opaque: true }, Triangles { corners: from + whole as u64 * 12, count: holed / 3, opaque: false }]
}

impl Card {
    /// Rays in the place of some of the frame's steps from the next frame on (`which` of the `KINDS`); None: the steps themselves again.
    pub fn send_rays(&self, which: usize, places: Option<Places>) -> Result<(), String> {
        let new = places.map(|p| Kind { places: p, made: Vec::new() });
        let mut r = self.rays.lock();
        if r.is_none() && new.is_some() {
            *r = Some(Rays::new(self.g)?);
        }
        if let Some(x) = r.as_mut() {
            x.kinds[which] = new;
            let any = x.kinds.iter().any(Option::is_some);
            self.rays_on.store(any, Relaxed);
            self.programs.want_corners(any);
            if !any {
                *r = None;
            }
        }
        Ok(())
    }
    /// For the log: triangles that rays could meet in the last frame, draws they came from, and draws whose program wasn't made yet.
    pub fn rays_met(&self) -> Option<(u32, u32, u32)> {
        self.rays.lock().as_ref().map(|r| r.last)
    }
    /// What a frame's lists have of it, for those who make their commands (`Player::new`).
    pub(crate) fn cast(&'static self, lists: Option<&[Made]>) {
        let c = lists.filter(|_| self.rays_on.load(Relaxed)).and_then(|l| self.rays.lock().as_mut()?.of(self, l));
        *self.casts.lock() = c.map(Arc::new);
    }
}

impl Casts {
    /// Which of them takes the place of a draw.
    pub fn is_at(&self, list: usize, made: u32) -> Option<usize> {
        self.sendings.iter().position(|x| x.at == (list, made))
    }
}
impl Player {
    /// The step's draw comes: the triangles are run and sorted, and its pixels are drawn by rays.
    pub(crate) fn send(&mut self, m: &Made, made: u32, all: &Casts, which: usize) {
        let x = &all.sendings[which];
        if let Some((to, _)) = x.map {
            if x.fresh {
                self.commands().image(to.held.image, Access::Nothing, Access::Depth);
            }
            let l: Vec<(&Made, u32)> = x.holes
                .iter()
                // SAFETY: the frame's lists, which stay where they are while its commands are made.
                .map(|(m, n)| (unsafe { &**m }, *n))
                .collect();
            self.into_map(&l, to);
        }
        // (All that was drawn and run before is done, and the frame before this one with the same memory.)
        let c = self.commands();
        c.write_buffer(&all.places, x.place, &gpu::place(x.tree.address));
        let mut last = None;
        for t in &x.casts {
            if last != Some(t.program as *const Pipeline) {
                last = Some(t.program as *const Pipeline);
                c.pipeline(t.program);
            }
            let l: Vec<(&Buffer, u64, u64)> = t.uniforms.iter().map(|u| (&u.piece.buffer, u.at, u.size.min(u.piece.buffer.size - u.at))).collect();
            c.uniforms(true, 0, &l);
            let (n, to) = (t.each * t.instances, all.corners.address + t.first as u64 * 12);
            let mut from = 0;
            while from < n {
                c.words(0, &[t.indices as u32, (t.indices >> 32) as u32, t.bits, t.each, n, from, to as u32, (to >> 32) as u32]);
                let groups = (n - from).div_ceil(LANES).min(GROUPS);
                c.dispatch(groups, 1, 1);
                from += groups * LANES;
            }
        }
        c.buffers(Access::Storage, Access::Build);
        c.buffers(Access::CopyTo, Access::Build);
        c.barriers();
        c.build(&x.tree, &triangles(all.corners.address + x.from as u64 * 12, x.whole, x.holed), all.work.1);
        c.buffers(Access::Build, Access::Build);
        c.barriers();
        c.build_top(&x.top, all.places.address + x.place, 1, all.work.1);
        c.buffers(Access::Build, Access::Trace);
        c.barriers();
        let map = x.map.map_or(NONE, |m| m.1);
        self.step_with(m, made, &x.pipeline, &[x.top.address as u32, (x.top.address >> 32) as u32, x.rays, map]);
        self.sent(|| format!("rays: {} triangles of {} draws, {} draws with holes", (x.whole + x.holed) / 3, x.casts.len(), x.holes.len()));
    }
}
