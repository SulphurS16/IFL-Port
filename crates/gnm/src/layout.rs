//! Where the parts of a surface lie in memory: its levels, its slices, how wide its rows are. The console's own rules: what a game's
//! files hold was laid out by them.

use crate::format::Format;
use crate::tiling;
use crate::words::{Texture, kind};

/// Rows behind one another.
pub const ROWS: u32 = 8;
/// Small tiles of 8 x 8, as the console calls the ways they lie in.
pub const SMALL_TILES: u32 = 13;
/// Whether a surface is laid out in large tiles, over all of the memory's banks.
pub fn in_large_tiles(mode: u32) -> bool {
    mode < 32 && 0x07F7_DCDF >> mode & 1 != 0
}

#[derive(Clone, Copy, Debug)]
pub struct Wish {
    pub mode: u32,
    /// Of the level itself; how wide the first is says `base_pitch`.
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub samples: u32,
    pub base_pitch: u32,
    pub mip: u32,
    pub format: Format,
    pub volume: bool,
    /// Width, height and depth are powers of two in memory: so it is with every texture of several levels.
    pub whole: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Laid {
    /// In texels.
    pub pitch: u32,
    pub height: u32,
    pub depth: u32,
    /// Bytes of one slice, all of its depth.
    pub slice: u64,
    pub align: u32,
    /// How it is tiled in the end: small levels aren't laid out in large tiles.
    pub mode: u32,
}

/// Rows behind one another, for targets of ours: whole tiles of 8 rows, as the words of a target count them.
pub fn rows(width: u32, height: u32, bits: u32) -> Laid {
    let bytes = (bits / 8).max(1);
    let (pitch, height) = (width.max(1).next_multiple_of(64.max(256 / bytes)), height.max(1).next_multiple_of(8));
    Laid { pitch, height, depth: 1, slice: pitch as u64 * height as u64 * bytes as u64, align: 256, mode: ROWS }
}

/// One level of a surface. None: there is no such surface.
pub fn surface(w: &Wish) -> Option<Laid> {
    let bits = w.format.bits_together();
    if w.width == 0 || w.height == 0 || w.depth == 0 || bits == 0 || bits > 128 || w.mode > 31 {
        return None;
    }
    let rows = w.mode == ROWS || w.mode == 31;
    let side = if w.format.is_block() { 4 } else { 1 };
    if rows && side > 1 {
        return None;
    }
    // Elements: texels, or blocks of them.
    let whole = |v: u32| if w.whole { v.next_power_of_two() } else { v };
    let width = whole(if w.mip > 0 && w.base_pitch > 0 { (w.base_pitch >> w.mip).max(1) } else { w.width }.div_ceil(side));
    let (height, depth) = (whole(w.height.div_ceil(side)), whole(w.depth));
    let bytes = bits / 8;
    // The pitch grows until what `n` rows take is a number of whole groups.
    let filled = |mut p: u32, step: u32, rows: u32, group: u32| {
        while !(p as u64 * rows as u64).is_multiple_of(group as u64) {
            p += step;
        }
        p
    };
    let laid = |p: u32, h: u32, d: u32, align, mode| Some(Laid { pitch: p * side, height: h * side, depth: d, slice: p as u64 * h as u64 * d as u64 * (bytes * w.samples) as u64, align, mode });
    if rows {
        let step = 8.max(64 / bytes);
        return laid(filled(width.next_multiple_of(step), step, height, 64.max(256 / bytes)), height, depth, 256, w.mode);
    }
    let mut mode = w.mode;
    if in_large_tiles(mode) {
        let (tw, th) = tiling::macro_tile_dims(bits);
        if w.mip == 0 || width >= tw && height >= th {
            let m = tiling::ps4_macro_params(bits);
            let align = m.num_pipes * m.num_banks * m.bank_width * m.bank_height * 64 * bytes;
            return laid(width.next_multiple_of(tw), height.next_multiple_of(th), depth, align, mode);
        }
        // As small tiles of the same order within.
        mode = match mode {
            0..=4 | 6 | 7 => 5,
            10..=12 => 9,
            _ => SMALL_TILES,
        };
    }
    let thick = if w.volume { tiling::thickness(mode as u8) } else { 1 };
    let (h, d) = (height.next_multiple_of(8), depth.next_multiple_of(thick));
    laid(filled(width.next_multiple_of(8), 8, h * bytes * w.samples * thick, 256), h, d, 256, mode)
}

/// How one level of a texture lies.
pub fn level(t: &Texture, mip: u32) -> Option<Laid> {
    let s = |v: u32| (v >> mip).max(1);
    let volume = t.kind() == kind::D3;
    surface(&Wish { mode: t.mode(), width: s(t.width()), height: s(t.height()), depth: s(t.depth()), samples: 1 << t.samples(), base_pitch: t.pitch(), mip, format: t.format(), volume, whole: t.is_whole() })
}
/// How many bytes a texture takes, and at which steps it has to begin.
pub fn size(t: &Texture) -> Option<(u64, u32)> {
    let (mut n, mut align) = (0, 1);
    for mip in 0..t.mips() {
        let l = level(t, mip)?;
        n += l.slice * t.slices() as u64;
        align = align.max(l.align);
        if (t.width() | t.height() | t.depth()) >> mip <= 1 {
            break;
        }
    }
    Some((n, align))
}
/// Where a slice of a level lies, and how many bytes it takes.
pub fn place(t: &Texture, mip: u32, slice: u32) -> Option<(u64, u64)> {
    if slice >= t.slices() {
        return None;
    }
    let mut at = 0;
    for m in 0..mip {
        at += level(t, m)?.slice * t.slices() as u64;
    }
    let l = level(t, mip)?;
    Some((at + l.slice * slice as u64, l.slice))
}
