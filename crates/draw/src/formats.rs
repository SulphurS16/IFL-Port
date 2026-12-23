//! The console's formats, samplers and words of state as ours.

use gnm::record::State;
use gpu::{Compare, Filter, Format, RasterState, Rect, SamplerDesc, StencilFace, Topology, Viewport, Wrap};

/// A layout and a kind of number as one of our formats (DXGI's numbers). Biased numbers (0 to the largest for -1 to 1) are those with a
/// sign once the top bit of each is turned over: `biased`.
#[rustfmt::skip]
pub fn format(f: gnm::Format) -> Option<Format> {
    Some(Format(match (f.data(), f.number()) {
        (1, 0 | 9) => 61, (1, 1 | 10) => 63, (1, 4) => 62, (1, 5) => 64,
        (2, 0) => 56, (2, 1 | 10) => 58, (2, 4) => 57, (2, 5) => 59, (2, 7) => 54,
        (3, 0 | 9) => 49, (3, 1 | 10) => 51, (3, 4) => 50, (3, 5) => 52,
        (4, 4) => 42, (4, 5) => 43, (4, 7) => 41,
        (5, 0) => 35, (5, 1 | 10) => 37, (5, 4) => 36, (5, 5) => 38, (5, 7) => 34,
        (6 | 7, 7) => 26,
        (9, 0) => 24, (9, 4) => 25,
        (10, 0) => 28, (10, 1 | 10) => 31, (10, 4) => 30, (10, 5) => 32, (10, 9) => 29,
        (11, 4) => 17, (11, 5) => 18, (11, 7) => 16,
        (12, 0) => 11, (12, 1 | 10) => 13, (12, 4) => 12, (12, 5) => 14, (12, 7) => 10,
        (14, 4) => 3, (14, 5) => 4, (14, 7) => 2,
        (16, 0) => 85, (34, 7) => 67,
        (35, 9) => 72, (35, _) => 71, (36, 9) => 75, (36, _) => 74, (37, 9) => 78, (37, _) => 77,
        (38, 1) => 81, (38, _) => 80, (39, 1) => 84, (39, _) => 83,
        (40, 1) => 96, (40, _) => 95, (41, 9) => 99, (41, _) => 98,
        _ => return None,
    }))
}

/// How many bytes each number of a texture takes whose numbers count from the middle of their range: its pixels are sent with the top bit
/// of each turned over. 0: any other.
pub fn biased(f: gnm::Format) -> usize {
    match (f.data(), f.number()) {
        (1 | 3 | 10, 10) => 1,
        (2 | 5 | 12, 10) => 2,
        _ => 0,
    }
}

/// Which channel each component reads: 0 to 3, 4 nothing, 5 one.
pub fn swizzle(f: gnm::Format) -> [u8; 4] {
    std::array::from_fn(|i| match f.channel(i as u32) {
        0 => 4,
        1 => 5,
        o => o as u8 & 3,
    })
}

/// An S# as our sampler.
pub fn sampler(w: &[u32; 4]) -> SamplerDesc {
    let wrap = |v: u32| match v & 7 {
        0 => Wrap::Repeat,
        1 => Wrap::Mirror,
        2 => Wrap::Clamp,
        3 | 5 | 7 => Wrap::MirrorOnce,
        _ => Wrap::Border,
    };
    // Filters: bit 0 bilinear, bit 1 anisotropic.
    let linear = |v: u32| if v & 1 != 0 { Filter::Linear } else { Filter::Nearest };
    let ratio = 1u8 << (w[0] >> 9 & 7).min(4);
    let min = w[2] >> 22 & 3;
    let compare = w[0] >> 12 & 7;
    let bias = ((w[2] & 0x3FFF) as i32) << 18 >> 18;
    let border: [f32; 4] = match w[3] >> 30 {
        1 => [0.0, 0.0, 0.0, 1.0],
        2 => [1.0; 4],
        _ => [0.0; 4],
    };
    SamplerDesc {
        min: linear(min),
        mag: linear(w[2] >> 20 & 3),
        // (Z and mip filter: 0 none, 1 nearest, 2 linear.)
        mip: if w[2] >> 26 & 3 == 2 { Filter::Linear } else { Filter::Nearest },
        wrap: [wrap(w[0]), wrap(w[0] >> 3), wrap(w[0] >> 6)],
        anisotropy: if min & 2 != 0 { ratio } else { 1 },
        compare: (compare != 0).then(|| Compare::from_index(compare)),
        bias: (bias as f32 / 256.0).to_bits(),
        min_lod: ((w[1] & 0xFFF) as f32 / 256.0).to_bits(),
        max_lod: ((w[1] >> 12 & 0xFFF) as f32 / 256.0).to_bits(),
        border: border.map(f32::to_bits),
    }
}

/// The stencil's operations and values, front and back, from DB_STENCIL_CONTROL and DB_STENCILREFMASK; `own_back`: back faces have operations of their own;
/// `compares`: whether the test looks at the value at all.
///
/// The console compares with one value (the word's first byte) and writes that one, all ones, or a value of the operation's own (its last byte), as each
/// operation says. A PC's card has one value for both. So it gets the one that is written where the test doesn't look, and the test's where it does; only
/// where the same bits are compared with one value and written as another there is no way (said once; the game has no such draw).
/// (After two other ports of the author's. Until 2026-12-23 the test's value was written every time: no mark of an object ever reached the stencil, so
/// Fetch's hair, whose last draw looks for its own mark, stayed black.)
fn stencil(ops: u32, refs: u32, own_back: bool, compares: bool) -> ([[u8; 3]; 2], [u8; 3]) {
    let [test, read, write, own] = refs.to_le_bytes();
    let (mut written, mut odd): (Option<u8>, bool) = (None, false);
    // (The words name them: fails, passes, hidden.)
    let mut face = |w: u32| {
        [w, w >> 8, w >> 4].map(|v| {
            let (op, value) = match v & 15 {
                0 => (0, None),
                1 => (1, None),
                2 => (2, Some(0xFF)),
                3 => (2, Some(test)),
                4 => (2, Some(own)),
                // (Up and down to the end, turned round, up and down around: by one here, by the operation's own value there.)
                v @ 5..=9 => {
                    odd |= v != 7 && own != 1;
                    (v as u8 - 2, None)
                }
                _ => {
                    odd = true;
                    (0, None)
                }
            };
            if let Some(v) = value {
                odd |= written.is_some_and(|w| (w ^ v) & write != 0);
                written = Some(v);
            }
            op
        })
    };
    let front = face(ops);
    let back = if own_back { face(ops >> 12) } else { front };
    let value = match written {
        None => test,
        Some(v) if !compares => v,
        Some(v) => {
            odd |= (v ^ test) & read & write != 0;
            test & read | v & write & !read
        }
    };
    if odd {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| gpu::say(1, &format!("a stencil no card of a PC has: operations {ops:#x}, values {refs:#x}")));
    }
    ([front, back], [value, read, write])
}

/// Depth, stencil, culling and bias.
pub fn raster(s: &State) -> RasterState {
    let d = s.depth_control;
    let own_back = d & 0x80 != 0;
    let (front, back) = ((d >> 8 & 7) as u8, (if own_back { d >> 20 } else { d >> 8 } & 7) as u8);
    let (ops, [value, read, write]) = if d & 1 != 0 { stencil(s.stencil_ops, s.stencil_refs[0], own_back, [front, back].iter().any(|c| !matches!(c, 0 | 7))) } else { Default::default() };
    let on = s.raster >> 11 & 3;
    let bias = s.bias[if on & 1 != 0 { 0 } else { 1 }];
    RasterState {
        cull_front: s.raster & 1 != 0,
        cull_back: s.raster & 2 != 0,
        front_ccw: s.raster & 4 == 0,
        // (Constant, none of a limit, slope: the console counts the slope in sixteenths of a pixel.)
        bias: if on != 0 { [bias[1], 0.0, bias[0] / 16.0] } else { [0.0; 3] },
        depth_test: d & 2 != 0,
        depth_write: d & 4 != 0,
        depth_compare: Compare::from_index(d >> 4 & 7),
        stencil: d & 1 != 0,
        stencil_read: read,
        stencil_write: write,
        front: StencilFace { ops: ops[0], compare: front },
        back: StencilFace { ops: ops[1], compare: back },
        stencil_ref: value,
        depth_bounds: (d & 8 != 0).then_some(s.depth_bounds),
    }
}

/// What is drawn to: the view, cut by both scissors.
pub fn view(s: &State) -> (Viewport, Rect) {
    let [l, t, r, b] = s.view;
    let [scale, offset] = s.view_depth;
    let cut = |i: usize| s.scissor[i].max(s.scissor2[i]).max(0);
    let end = |i: usize| s.scissor[i].min(s.scissor2[i]);
    let (x, y) = (cut(0), cut(1));
    (
        Viewport { x: l as f32, y: t as f32, width: (r - l) as f32, height: (b - t) as f32, min: offset, max: offset + scale },
        Rect { x, y, width: (end(2) - x).max(0) as u32, height: (end(3) - y).max(0) as u32 },
    )
}

/// How corners make shapes; beside it whether they come in fours, two triangles each. None: there is no such way.
pub fn topology(kind: u32) -> Option<(Topology, bool)> {
    Some(match kind {
        1 => (Topology::Points, false),
        2 => (Topology::Lines, false),
        3 => (Topology::LineStrip, false),
        4 => (Topology::Triangles, false),
        5 => (Topology::TriangleFan, false),
        6 => (Topology::TriangleStrip, false),
        0x13 => (Topology::Triangles, true),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_stencil_writes() {
        // The hair's mark: always, writes the operation's own value 8 (0x248dd0). Its last draw: where that is, compared with 0 and taken away.
        assert_eq!(stencil(0x040, 0x0808_FF00, false, false), ([[0, 0, 2]; 2], [8, 0xFF, 8]));
        assert_eq!(stencil(0x030, 0x0008_0800, false, true), ([[0, 0, 2]; 2], [0, 8, 8]));
        // An object's marks among the others, all ones, and the test's own value written.
        assert_eq!(stencil(0x040, 0x10BF_FF00, false, false).1, [0x10, 0xFF, 0xBF]);
        assert_eq!(stencil(0x020, 0x00FF_FF00, false, false).1[0], 0xFF);
        assert_eq!(stencil(0x030, 0x00FF_FF40, false, false).1[0], 0x40);
        // Compared in some bits, written in others: both fit.
        assert_eq!(stencil(0x040, 0x2020_1010, false, true).1[0], 0x30);
        // Back faces with operations of their own.
        assert_eq!(stencil(0x001_040, 0x0808_FF00, true, false).0, [[0, 0, 2], [1, 0, 0]]);
    }
}
