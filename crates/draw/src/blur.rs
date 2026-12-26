//! What the motion blur takes for each point's movement, in a picture of the port's own (`own/blur.comp`): its steps look at that instead of the engine's, which stays as it is for everybody
//! else. Whoever knows the game says where those steps begin and end (`gnm::record::Op::Blur`) and what the picture is worked out with (`Block`).

use crate::Card;
use crate::images::Held;
use crate::list::{Made, NONE};
use gpu::{Access, Format, Image, ImageDesc, ImageKind, Slots, View, ViewDesc, ViewKind, usage};

/// The step that works out how far all that stands still moved, from the depth: it draws into the motion's target and reads the depth.
const STILL: &str = "23f973f6b4ea90b1";
/// As `own/blur.comp` reads it, in the frame's memory: rows of four numbers, so that pictures after a frame can have their own (`again::Rows`).
pub type Block = [[f32; 4]; 7];

/// The two pictures of a frame, and their numbers in the card's table, as the engine's own draws look at them.
#[derive(Clone, Copy)]
pub(crate) struct Moves {
    pub motion: &'static Held,
    pub depth: &'static Held,
    pub entries: [u32; 2],
}
/// The port's own picture.
pub(crate) struct Ours {
    pub image: Image,
    _view: View,
    pub slots: Slots,
}
impl Card {
    /// Where a frame has them, if its lists have such steps.
    pub(crate) fn moves_in(&self, lists: &[Made]) -> Option<Moves> {
        if !lists.iter().any(|m| m.blurs) {
            return None;
        }
        // (Of what a draw's pixel program looks at the first that fits, and its number: the draw's own record has that.)
        fn looks<'a>(m: &'a Made, d: &crate::list::Draw, fits: impl Fn(&crate::list::ImageUse) -> bool) -> Option<(&'a crate::list::Set, &'static Held, u32)> {
            let s = m.sets.get(d.pixel as usize).filter(|_| d.pixel != NONE)?;
            let i = m.images[s.images.0 as usize..s.images.1 as usize].iter().find(|i| !i.writes && fits(i))?;
            let r = m.uniforms.get(s.uniforms.0 as usize)?;
            // SAFETY: the draw's record, there until the card has done the frame.
            Some((s, i.held, unsafe { ((r.piece.from + r.at as usize) as *const u32).add(i.word as usize).read() }))
        }
        let (motion, (_, depth, z)) = lists.iter().find_map(|m| {
            let d = m.draws.iter().find(|d| m.sets.get(d.pixel as usize).and_then(|s| s.program).is_some_and(|p| p.name == STILL))?;
            Some((m.stands[d.stand as usize].colors[0]?.held, looks(m, d, |_| true)?))
        })?;
        let (_, _, n) = lists.iter().filter(|m| m.blurs).find_map(|m| m.draws.iter().find_map(|d| looks(m, d, |i| std::ptr::eq(i.held, motion))))?;
        Some(Moves { motion, depth, entries: [z, n] })
    }
    /// The port's own picture for a motion of that size. (One, for all frames: they are done one after the other. Another size takes its place once the card is done with it.)
    pub(crate) fn own_moves(&self, width: u32, height: u32) -> Result<std::sync::Arc<Ours>, String> {
        let mut l = self.moves.lock();
        if let Some(o) = l.as_ref().filter(|o| (o.image.desc.width, o.image.desc.height) == (width, height)) {
            return Ok(o.clone());
        }
        // (Two halves of a number of 16 bits a point: the motion's format.)
        let (format, usage) = (Format(34), usage::SAMPLED | usage::STORAGE);
        let image = self.g.image(&ImageDesc { kind: ImageKind::D2, format, width, height, depth: 1, layers: 1, mips: 1, samples: 1, usage, cube: false })?;
        let view = self.g.view(&image, &ViewDesc { kind: ViewKind::D2, format, mip: 0, mips: 1, layer: 0, layers: 1, stencil: false, swizzle: gpu::IDENTITY, usage })?;
        let slots = self.g.slots(1)?;
        self.g.put(&[(slots.first, &view, false), (slots.first, &view, true)]);
        let mut c = self.g.commands()?;
        c.image(&image, Access::Nothing, Access::Storage);
        c.barriers();
        self.g.submit(vec![c.finish()], &[], None)?;
        let o = std::sync::Arc::new(Ours { image, _view: view, slots });
        *l = Some(o.clone());
        Ok(o)
    }
}
