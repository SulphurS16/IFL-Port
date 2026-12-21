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

/// Depth, stencil, culling and bias.
pub fn raster(s: &State) -> RasterState {
    let d = s.depth_control;
    let op = |v: u32| match v & 15 {
        // (Direct3D's order, less one. Ones, adding and and-ing another number aren't there.)
        0 => 0u8,
        1 => 1,
        3 | 4 => 2,
        5 => 3,
        6 => 4,
        7 => 5,
        8 => 6,
        9 => 7,
        _ => 2,
    };
    // (The words name them: fails, passes, hidden.)
    let face = |shift: u32, compare: u32| StencilFace { ops: [op(s.stencil_ops >> shift), op(s.stencil_ops >> (shift + 8)), op(s.stencil_ops >> (shift + 4))], compare: (compare & 7) as u8 };
    let front = face(0, d >> 8);
    let refs = s.stencil_refs[0];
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
        stencil_read: (refs >> 8) as u8,
        stencil_write: (refs >> 16) as u8,
        front,
        back: if d & 0x80 != 0 { face(12, d >> 20) } else { front },
        stencil_ref: refs as u8,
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
