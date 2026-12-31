//! What goes into the maps of shadows: a run of things of one kind of material, sorted (0x4dafd0). Those that share a mesh and a material are one draw, given where each of them stands as the light sees it.
//!
//! A crowded street has thousands of these draws in every frame, a quarter of all that is written down. The engine's own loop asked the memory of each thing as it came to it, and told the list of each draw by ten
//! small calls. Here a loop of the port's own asks for the next things' memory ahead, and goes straight to the list. (After another port of the author's, `graphics/calls/each.rs`, 1a80d94.)
//!
//! `switch casters on|off` in a list of steps: the engine's own loop, to compare.

use crate::graphics;
use draw::List;
use gnm::record::Shape;
use gnm::{Buffer, Stage};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

pub static ON: AtomicBool = AtomicBool::new(true);

host::theirs! {
    // Constants that were set by name since the last draw.
    constants_set: 0x140910, fn(usize);
    // A material's constants, textures and samplers, for the kind of material and pass that draws it.
    material: 0x4e7f80, fn(usize, usize, usize);
    // What a thing's own numbers and the view's make of some of its material's: for each thing, for all of a draw.
    of_thing: 0x4f12f0, fn(usize, usize, usize, usize, usize, usize);
    of_draw: 0x4f0e80, fn(usize, usize, usize, usize, usize, usize);
}

/// Of a kind of material in a pass: whether its things share draws, a list of what is made anew for each draw and each thing, in which slot things are given.
mod kind {
    pub const SHARES: usize = 0x1f;
    pub const FLAGS: usize = 0x21;
    pub const NAMES: usize = 0x28;
    pub const MADE: usize = 0x94;
    pub const THINGS: usize = 0x129;
}
/// Of a piece of a mesh: whether it is there, where its indices and its buffers are, how many of each.
mod mesh {
    pub const THERE: usize = 0x18;
    pub const INDICES: usize = 0x58;
    pub const BUFFERS: usize = 0x60;
    pub const COUNT: usize = 0x68;
    pub const MANY: usize = 0x6c;
}
/// Of a view of the world: its list of things, each 0x80 bytes, and in which order they are drawn: a number of eight bytes, whose lowest two say which thing, the others what it has in common.
mod seen {
    pub const THINGS: usize = 0xa04 * 8;
    pub const ORDER: usize = 0xa05 * 8;
    pub const NUMBERS: usize = 0x8e6 * 8;
    pub const EACH: usize = 0x80;
}
/// Of the light a view is of: how it sees the world.
const SEES: usize = 0x200;
const SEES_FROM_ITSELF: usize = 0x430;
/// Of a context: its constants set by name, how many bytes, whether they were told, where they went.
mod context {
    pub const COMMANDS: usize = 8;
    pub const NUMBERS: usize = 0xda18;
    pub const SIZE: usize = 0xde18;
    pub const NEW: usize = 0xde1c;
    pub const TOLD: usize = 0xde20;
}
/// What a thing is given in a map of shadows: where it stands as the light sees it (four times four), and two numbers of its own.
const GIVEN: usize = 0x48;
/// How detailed the engine draws, and what that means for these: how many things of a thousand it leaves out by chance.
const DETAIL: u32 = 0x1153f78;
const LEFT_OUT: u32 = 0xe9c900;
/// Which stage a kind of material means by its first.
const STAGE: u32 = 0xa6c3f0;

/// A field of an object of the engine's.
///
/// # Safety
/// It is there.
#[inline(always)]
unsafe fn rd<T: Copy>(at: usize) -> T {
    // SAFETY: the caller's word.
    unsafe { (at as *const T).read_unaligned() }
}
/// For things some way ahead: each lies somewhere else, and each was a wait for memory.
#[inline(always)]
fn soon(at: usize) {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: a hint: nothing is read, whatever lies there.
    unsafe {
        std::arch::x86_64::_mm_prefetch(at as *const i8, std::arch::x86_64::_MM_HINT_T0);
    }
    #[cfg(not(target_arch = "x86_64"))]
    let _ = at;
}

host::for_game! {
    /// `given`: the context, the view, and which things of its list.
    fn casters(of: usize, given: *const usize) {
        // SAFETY: the engine's objects, on the thread that writes the context's list.
        unsafe {
            let (c, view, run) = (*given, *given.add(1), *given.add(3));
            let detail = rd::<i32>(host::at(DETAIL)) as usize;
            if !ON.load(Relaxed) || rd::<u8>(of + kind::SHARES) == 0 || rd::<i32>(host::at(LEFT_OUT) + detail * 0x14) != 0 {
                return own::casters()(of, given);
            }
            let (from, to) = (run as u32 as i32, (run >> 32) as i32);
            if from >= to {
                return;
            }
            let m: [[f32; 4]; 4] = rd(rd::<usize>(view) + if rd::<u8>(of + kind::FLAGS) & 2 != 0 { SEES_FROM_ITSELF } else { SEES });
            let (things, order): (usize, *const u64) = (rd(view + seen::THINGS), rd(view + seen::ORDER));
            let thing = |i: usize| things + (order.add(i).read() as u16) as usize * seen::EACH;
            let more = rd::<i32>(of + kind::MADE + 4) > 0;
            let to = to as usize;
            let (mut i, mut last) = (from as usize, 0);
            while i < to {
                let what = order.add(i).read();
                let mut end = i + 1;
                while end < to && order.add(end).read() ^ what < 0x10000 {
                    end += 1;
                }
                // (What the next ones will ask for: the thing, behind it what it consists of, behind that the mesh.)
                for k in [end + 5, end + 6] {
                    if k < to {
                        soon(thing(k));
                        soon(thing(k) + 0x40);
                    }
                }
                if end + 3 < to {
                    soon(rd::<usize>(thing(end + 3) + 0x18));
                }
                if end + 1 < to {
                    let p = rd::<usize>(rd::<usize>(thing(end + 1) + 0x18));
                    soon(p);
                    soon(p + 0x40);
                }
                let n = end - i;
                let [piece, material]: [usize; 2] = rd(rd::<usize>(thing(i) + 0x18));
                let at = if rd::<u16>(piece + mesh::THERE) == 0 { 0 } else { crate::display::memory_of_frame(n * GIVEN, 16) };
                if at == 0 {
                    i = end;
                    continue;
                }
                for k in 0..n {
                    let t = thing(i + k);
                    let w: [[f32; 4]; 4] = rd(t + 0x40);
                    // (In the engine's order, to the last bit: the same thing stands in several maps.)
                    let by = |v: [f32; 4]| -> [f32; 4] { std::array::from_fn(|c| m[1][c] * v[1] + m[0][c] * v[0] + m[2][c] * v[2]) };
                    let (to, stands) = (at + k * GIVEN, by(w[3]));
                    (to as *mut [[f32; 4]; 4]).write_unaligned([by(w[0]), by(w[1]), by(w[2]), std::array::from_fn(|c| stands[c] + m[3][c])]);
                    ((to + 0x40) as *mut u64).write_unaligned(0);
                    if more {
                        theirs::of_thing()(of + kind::MADE, to, of + kind::NAMES, view + seen::NUMBERS, rd(material + 0x28), rd(t + 0x18));
                    }
                }
                if material != last {
                    theirs::material()(of, c, material);
                    last = material;
                }
                if rd::<i32>(of + kind::MADE) > 0 {
                    theirs::of_draw()(of + kind::MADE, c + context::NUMBERS, of + kind::NAMES, view + seen::NUMBERS, rd(material + 0x28), piece);
                }
                // (Nothing was set by name, or it has been told.)
                if rd::<i32>(c + context::SIZE) != 0 && (rd::<usize>(c + context::TOLD) == 0 || rd::<u8>(c + context::NEW) != 0) {
                    theirs::constants_set()(c);
                }
                cast(graphics::of(c + context::COMMANDS), rd::<u8>(of + kind::THINGS) as u32, at, n as u32, piece);
                i = end;
            }
        }
    }
}
/// One draw of those: a piece of a mesh for `n` things (0x4daec0).
///
/// # Safety
/// The engine's piece of a mesh; the thread that writes the list.
#[inline]
unsafe fn cast(l: &mut List, slot: u32, at: usize, n: u32, piece: usize) {
    // SAFETY: by the caller's word.
    unsafe {
        let stage = graphics::stage_of(rd(host::at(STAGE)));
        let things = Buffer::pieces(at as u64, GIVEN as u32, n);
        if graphics::put_buffers(&mut l.stage_as_it_is(stage).read, slot, 1, &things.0) {
            l.new_for(stage);
        }
        if graphics::put(&mut l.stage_as_it_is(Stage::Vertex).vertices, 0, rd::<u8>(piece + mesh::MANY) as u32, rd::<*const Buffer>(piece + mesh::BUFFERS)) {
            l.new_for(Stage::Vertex);
        }
        const TRIANGLES: u32 = 4;
        l.tell(|s| &mut s.primitive, TRIANGLES);
        let s = l.numbers();
        (s.instances, s.wide_indices) = (n, false);
        l.draw(Shape::Indices { count: rd(piece + mesh::COUNT), at: rd(piece + mesh::INDICES) });
    }
}
host::ours! {
    casters (also): 0x4dafd0, fn(usize, *const usize), casters;
}
