//! A depth for flat particles, so that the card itself throws away what is hidden.
//!
//! The game draws all of a frame's flat particles (smoke, steam, dust, sparks) without a test of depth: each point asks the picture of depths what is there and fades out where that is close,
//! up to a little behind it (`own/flat.frag`). So whatever smoke lies behind a wall is worked out point by point and then thrown away. The card tests depths before it works anything out, whole
//! blocks of points at a time.
//!
//! Here the vertex program hands the card another depth than the particle's own: that of a place nearer by the way over which it fades out, and a little more. What the test throws away then is
//! exactly what would have come to nothing in the end. Only that depth is another. What is handed on to the pixel program, where on the screen the particle lies and how it fades stays as it is.
//!
//! **Close to the camera** a corner can lie nearer than that way, or behind the camera. There is no such place for it, and whatever depth stood for it, the triangle was cut elsewhere than the game's: wisps right in
//! front of the camera went missing at the picture's edges (found 2026-12-31 by drawing both on the same picture, `programs::BOTH`; as faint as they are, up to 16 steps of 255). So what the card cuts by is told
//! apart from the depth: the game's own two planes as distances, and the depth is held within its range by the card (`list.rs` switches that on for these draws). A corner without such a place gets a depth far beyond
//! the nearest, and nothing hides what lies between it and the others.
//!
//! **Large soft squares by blocks of 2 x 2 points** (2027-01-01). Where a car blows up right in front of her its smoke and fire lie many layers deep over the whole picture, each square many hundreds of points wide with a
//! picture of 128 to 512 on it: what one point of that picture covers on the screen is four points wide and more, and between two of them the card only goes evenly from one to the other. So its pixel program runs once for
//! four points there, and everywhere else, sparks, small puffs and whatever is fine, for each: the vertex program says so of every square by itself, by its size on the screen against that of its picture (`COARSE`). What
//! covers them, and what hides them, goes by points all the same, and along outlines everything does (`blocks.rs`). On cards that can't do that (`Caps::coarse`) everything is worked out for each point, as before. (From
//! another port too, a965ec4.)
//!
//! The change is made in the translated program (`programs.rs`, `by_hand`), in front of its end. The two numbers that lead from a depth to a distance stand in constants it reads anyway. (From other ports of the author's
//! port, `crates/gnm/src/nearer.rs`, 3627d8f, 2026-12-31, whose game has the same program.)

use rspirv::binary::Assemble;
use rspirv::dr::{Builder, Loader, Operand};
use rspirv::spirv::{BuiltIn, Capability, Decoration, MemoryAccess, Op, StorageClass};

/// The slot of the constants the two numbers stand in, for both programs, and their words: a distance is one through the first and the second times the depth. (The second nought: the depth stays its own.)
pub const EYE: u8 = 12;
pub const WORDS: [u32; 2] = [8, 9];
/// How much further than it fades out it still counts as seen, for depths are worked out a little differently on each side.
const MORE: f32 = 1.05;
/// By the console's numbers of what it hands on: 15 has one through the way it fades over (its fourth), 16 its depth (its third).
const FADES: u32 = 15;
const DEPTH: u32 = 16;
/// Beyond any depth on the way to a corner that has none: what lies between is hidden by nothing, however steep it goes. (No more than that: the card works out what lies between by differences.)
const BEYOND: f32 = 1e5;
/// 21: which part of its picture is seen (its third and fourth: how wide, how high).
const PART: u32 = 21;
/// So many points of the screen one of a square's picture has to be wide and high, and the square itself, for four of them to be worked out at once. (Sixteen at once with twice as many took a tenth less, and a faint mosaic
/// showed in smoke right in front of the camera.)
pub const COARSE: [f32; 2] = [4.0, 96.0];
/// Blocks of two by two, in the card's words: the first two bits for how often the height is doubled, the next two for the width.
pub const TWO_BY_TWO: u32 = 1 | 1 << 2;

/// Where a stage's numbers lie in set 1: the bindings of its constants (`EYE`; `CAMERA`), and where in its record (binding 0) the buffers stand, in words: the squares, the list of what comes first, the materials.
pub struct Places {
    pub eye: u32,
    pub camera: u32,
    pub squares: u32,
    pub order: u32,
    pub materials: u32,
}
/// The slot of the camera's rows, and of those three buffers.
pub const CAMERA: u8 = 0;
pub const BUFFERS: [u8; 3] = [10, 13, 14];

/// The program changed; None: it isn't built as this one is. `binding`: of those constants in set 1.
pub fn nearer(words: &[u32], binding: u32) -> Option<Vec<u32>> {
    change(words, binding, None)
}
/// The same, and it says which squares are worked out by blocks, for a pipeline made for that (`gpu::PipelineDesc::coarse`). Of the words a draw brings (`Commands::words`) the first is half the height of the picture in
/// points then, as a number with a point; nought: every square is worked out point by point.
pub fn nearer_by_blocks(words: &[u32], p: &Places) -> Option<Vec<u32>> {
    change(words, p.eye, Some(p))
}
fn change(words: &[u32], binding: u32, blocks: Option<&Places>) -> Option<Vec<u32>> {
    let mut l = Loader::new();
    rspirv::binary::parse_words(words, &mut l).ok()?;
    let mut b = Builder::new_from_module(l.module());
    let of = |b: &Builder, class: StorageClass| -> Vec<u32> {
        let m = b.module_ref();
        m.types_global_values.iter().filter(|i| i.class.opcode == Op::Variable && i.operands.first() == Some(&Operand::StorageClass(class))).filter_map(|i| i.result_id).collect()
    };
    let (outputs, inputs, uniforms) = (of(&b, StorageClass::Output), of(&b, StorageClass::Input), of(&b, StorageClass::Uniform));
    let decorated = |b: &Builder, among: &[u32], what: Decoration, value: Operand| {
        let l = b.module_ref().annotations.iter().filter(|i| i.class.opcode == Op::Decorate && i.operands.get(1) == Some(&Operand::Decoration(what)) && i.operands.get(2) == Some(&value));
        l.filter_map(|i| if let Some(Operand::IdRef(id)) = i.operands.first() { Some(*id) } else { None }).find(|id| among.contains(id))
    };
    let place = decorated(&b, &outputs, Decoration::BuiltIn, Operand::BuiltIn(BuiltIn::Position))?;
    let fades = decorated(&b, &outputs, Decoration::Location, Operand::LiteralBit32(FADES))?;
    let depth = decorated(&b, &outputs, Decoration::Location, Operand::LiteralBit32(DEPTH))?;
    let eye = decorated(&b, &uniforms, Decoration::Binding, Operand::LiteralBit32(binding))?;
    if decorated(&b, &outputs, Decoration::BuiltIn, Operand::BuiltIn(BuiltIn::ClipDistance)).is_some() {
        return None;
    }
    // Its one end.
    let Some(Operand::IdRef(main)) = b.module_ref().entry_points.first()?.operands.get(1).cloned() else { return None };
    let function = b.module_ref().functions.iter().position(|f| f.def_id() == Some(main))?;
    let ends: Vec<usize> = (b.module_ref().functions[function].blocks.iter().enumerate()).filter(|(_, x)| x.instructions.last().is_some_and(|i| i.class.opcode == Op::Return)).map(|x| x.0).collect();
    let [end] = ends[..] else { return None };
    let (f, u, truth) = (b.type_float(32, None), b.type_int(32, 0), b.type_bool());
    let (to_f, to_u) = (b.type_pointer(None, StorageClass::Output, f), b.type_pointer(None, StorageClass::Uniform, u));
    let [k0, k2, k3] = [0, 2, 3].map(|n| b.constant_bit32(u, n));
    let at = WORDS.map(|w| [w / 4, w % 4].map(|n| b.constant_bit32(u, n)));
    let [none, one, more, beyond] = [0.0f32, 1.0, MORE, BEYOND].map(|n| b.constant_bit32(f, n.to_bits()));
    let k1 = b.constant_bit32(u, 1);
    let both = b.type_array(f, k2);
    let to_both = b.type_pointer(None, StorageClass::Output, both);
    let cuts = b.variable(to_both, None, StorageClass::Output, None);
    b.capability(Capability::ClipDistance);
    b.decorate(cuts, Decoration::BuiltIn, [Operand::BuiltIn(BuiltIn::ClipDistance)]);
    b.module_mut().entry_points[0].operands.push(Operand::IdRef(cuts));
    let sized = match blocks {
        Some(p) => {
            if !of(&b, StorageClass::PushConstant).is_empty() {
                return None;
            }
            let record = decorated(&b, &uniforms, Decoration::Binding, Operand::LiteralBit32(0))?;
            let camera = decorated(&b, &uniforms, Decoration::Binding, Operand::LiteralBit32(p.camera))?;
            // (The draw's own words: one number.)
            let block = b.type_struct([f]);
            b.decorate(block, Decoration::Block, []);
            b.member_decorate(block, 0, Decoration::Offset, [Operand::LiteralBit32(0)]);
            let to_block = b.type_pointer(None, StorageClass::PushConstant, block);
            let words = b.variable(to_block, None, StorageClass::PushConstant, None);
            let to_rate = b.type_pointer(None, StorageClass::Output, u);
            let rate = b.variable(to_rate, None, StorageClass::Output, None);
            b.capability(Capability::FragmentShadingRateKHR);
            b.extension("SPV_KHR_fragment_shading_rate");
            b.decorate(rate, Decoration::BuiltIn, [Operand::BuiltIn(BuiltIn::PrimitiveShadingRateKHR)]);
            b.module_mut().entry_points[0].operands.extend([Operand::IdRef(words), Operand::IdRef(rate)]);
            let part = decorated(&b, &outputs, Decoration::Location, Operand::LiteralBit32(PART))?;
            let vertex = decorated(&b, &inputs, Decoration::BuiltIn, Operand::BuiltIn(BuiltIn::VertexIndex))?;
            let base = decorated(&b, &inputs, Decoration::BuiltIn, Operand::BuiltIn(BuiltIn::BaseVertex))?;
            Some((Square { place, part, vertex, base, record, eye, camera, words, at: [p.squares, p.order, p.materials] }, rate))
        }
        None => None,
    };
    b.select_function(Some(function)).ok()?;
    b.select_block(Some(end)).ok()?;
    b.pop_instruction().ok()?;
    let read = |b: &mut Builder, from: u32, i: u32| {
        let p = b.access_chain(to_f, None, from, [i]).ok()?;
        b.load(f, None, p, None, []).ok()
    };
    let number = |b: &mut Builder, i: usize| {
        let p = b.access_chain(to_u, None, eye, [k0, at[i][0], at[i][1]]).ok()?;
        let w = b.load(u, None, p, None, []).ok()?;
        b.bitcast(f, None, w).ok()
    };
    // (A distance is one through first + second * depth.)
    let (first, second) = (number(&mut b, 0)?, number(&mut b, 1)?);
    let (depth, fades, w) = (read(&mut b, depth, k2)?, read(&mut b, fades, k3)?, read(&mut b, place, k3)?);
    let through = b.f_mul(f, None, second, depth).ok()?;
    let through = b.f_add(f, None, first, through).ok()?;
    let far = b.f_div(f, None, one, through).ok()?;
    let way = b.f_div(f, None, more, fades).ok()?;
    let near = b.f_sub(f, None, far, way).ok()?;
    let back = b.f_div(f, None, one, near).ok()?;
    let back = b.f_sub(f, None, back, first).ok()?;
    let back = b.f_div(f, None, back, second).ok()?;
    // (Nearer than the eye, or by an endless way: there is none. Depths go from 1, near, to 0.)
    let ahead = b.f_ord_greater_than(truth, None, near, none).ok()?;
    let less = b.f_ord_less_than(truth, None, back, one).ok()?;
    let fine = b.logical_and(truth, None, ahead, less).ok()?;
    let above = b.f_ord_greater_than(truth, None, back, none).ok()?;
    let back = b.select(f, None, above, back, none).ok()?;
    let back = b.f_mul(f, None, back, w).ok()?;
    let new = b.select(f, None, fine, back, beyond).ok()?;
    let on = b.f_unord_not_equal(truth, None, second, none).ok()?;
    let old = read(&mut b, place, k2)?;
    let new = b.select(f, None, on, new, old).ok()?;
    // (What the card cuts by: nearer than the near plane, further than the far one, as the game has it.)
    let before = b.f_sub(f, None, w, old).ok()?;
    for (i, v) in [(k0, before), (k1, old)] {
        let p = b.access_chain(to_f, None, cuts, [i]).ok()?;
        b.store(p, v, None, []).ok()?;
    }
    let p = b.access_chain(to_f, None, place, [k2]).ok()?;
    b.store(p, new, None, []).ok()?;
    if let Some((s, to)) = sized {
        let large = s.large(&mut b, f, u, truth)?;
        let two = b.constant_bit32(u, TWO_BY_TWO);
        let v = b.select(u, None, large, two, k0).ok()?;
        b.store(to, v, None, []).ok()?;
    }
    b.ret().ok()?;
    Some(b.module().assemble())
}

/// What tells how large a square is on the screen, and its picture on it: the program's own variables.
struct Square {
    place: u32,
    part: u32,
    vertex: u32,
    base: u32,
    record: u32,
    eye: u32,
    camera: u32,
    words: u32,
    /// Of the record: where the three buffers stand (`Places`).
    at: [u32; 3],
}
impl Square {
    /// Whether the square this corner belongs to is worked out by blocks. Its record lies in the game's memory (0x60 bytes: its middle, then at +0x10 and +0x20 the ways to its edge, with its material in the upper half of
    /// +0x2c), found as the program itself does: by the corner's number over how many corners each has (the eye's word 11), through the list of what comes first (8 bytes each, the square's number the second word). Of a
    /// material the word at +0x28 says that its squares hang together as ribbons, and the one at +0x2c which of four sizes its picture has (512, 256, 128, 64).
    fn large(&self, b: &mut Builder, f: u32, u: u32, truth: u32) -> Option<u32> {
        let (long, three) = (b.type_int(64, 0), b.type_vector(f, 3));
        let (to_word, to_uniform) = (b.type_pointer(None, StorageClass::PhysicalStorageBuffer, u), b.type_pointer(None, StorageClass::Uniform, u));
        let (to_own, to_out) = (b.type_pointer(None, StorageClass::PushConstant, f), b.type_pointer(None, StorageClass::Output, f));
        let glsl = b.ext_inst_import("GLSL.std.450");
        let k = |b: &mut Builder, n: u32| b.constant_bit32(u, n);
        let x = |b: &mut Builder, n: f32| b.constant_bit32(f, n.to_bits());
        // A word of a uniform buffer.
        let told = |b: &mut Builder, from: u32, n: u32| {
            let i = [k(b, 0), k(b, n / 4), k(b, n % 4)];
            let p = b.access_chain(to_uniform, None, from, i).ok()?;
            b.load(u, None, p, None, []).ok()
        };
        let word = |b: &mut Builder, at: u32, n: u32| {
            let n = b.constant_bit64(long, n as u64);
            let at = b.i_add(long, None, at, n).ok()?;
            let p = b.convert_u_to_ptr(to_word, None, at).ok()?;
            b.load(u, None, p, Some(MemoryAccess::ALIGNED), [Operand::LiteralBit32(4)]).ok()
        };
        let number = |b: &mut Builder, at: u32, n: u32| {
            let w = word(b, at, n)?;
            b.bitcast(f, None, w).ok()
        };
        // The `i`th thing of one of the record's buffers: where it begins for the card, in 48 bits, how many bytes each has, how many there are (as `own/flat.frag` reads them: beyond them stands the first).
        let thing = |b: &mut Builder, buffer: u32, i: u32| {
            let (low, high, many) = (told(b, self.record, buffer)?, told(b, self.record, buffer + 1)?, told(b, self.record, buffer + 2)?);
            let (k0, half, by, bits) = (k(b, 0), k(b, 0xFFFF), k(b, 16), k(b, 14));
            let there = b.u_less_than(truth, None, i, many).ok()?;
            let i = b.select(u, None, there, i, k0).ok()?;
            let above = b.bitwise_and(u, None, high, half).ok()?;
            let each = b.bit_field_u_extract(u, None, high, by, bits).ok()?;
            let far = b.i_mul(u, None, each, i).ok()?;
            let (low, above, far) = (b.u_convert(long, None, low).ok()?, b.u_convert(long, None, above).ok()?, b.u_convert(long, None, far).ok()?);
            let up = b.constant_bit64(long, 32);
            let above = b.shift_left_logical(long, None, above, up).ok()?;
            let at = b.bitwise_or(long, None, above, low).ok()?;
            b.i_add(long, None, at, far).ok()
        };
        // (The corner's number, whatever kind of whole number it is told as, less the first one's: as the program takes it.)
        let whole = |b: &mut Builder, from: u32| {
            let m = b.module_ref();
            let of = |id: u32| m.types_global_values.iter().find(|i| i.result_id == Some(id));
            let Some(Operand::IdRef(kind)) = of(of(from)?.result_type?)?.operands.get(1).cloned() else { return None };
            let v = b.load(kind, None, from, None, []).ok()?;
            if kind == u { Some(v) } else { b.bitcast(u, None, v).ok() }
        };
        let (corner, from) = (whole(b, self.vertex)?, whole(b, self.base)?);
        let corner = b.i_sub(u, None, corner, from).ok()?;
        let many = told(b, self.eye, 11)?;
        let which = b.u_div(u, None, corner, many).ok()?;
        let which = { let at = thing(b, self.at[1], which)?; word(b, at, 4)? };
        let square = thing(b, self.at[0], which)?;
        let material = { let w = word(b, square, 0x2c)?; let by = k(b, 16); b.shift_right_logical(u, None, w, by).ok()? };
        let material = thing(b, self.at[2], material)?;
        let (ribbon, picture) = (word(b, material, 0x28)?, word(b, material, 0x2c)?);
        // Points of the screen for a centimetre as far away as this corner is: how the camera enlarges (the length of its second row), half the picture's height, over the distance.
        let length = |b: &mut Builder, l: [u32; 3]| {
            let v = b.composite_construct(three, None, l).ok()?;
            b.ext_inst(f, None, glsl, 66, [Operand::IdRef(v)]).ok()
        };
        let enlarges = {
            let l = [told(b, self.camera, 1)?, told(b, self.camera, 5)?, told(b, self.camera, 9)?];
            let l = [b.bitcast(f, None, l[0]).ok()?, b.bitcast(f, None, l[1]).ok()?, b.bitcast(f, None, l[2]).ok()?];
            length(b, l)?
        };
        let high = { let k0 = k(b, 0); let p = b.access_chain(to_own, None, self.words, [k0]).ok()?; b.load(f, None, p, None, []).ok()? };
        let handed = |b: &mut Builder, from: u32, i: u32| {
            let i = k(b, i);
            let p = b.access_chain(to_out, None, from, [i]).ok()?;
            b.load(f, None, p, None, []).ok()
        };
        let away = handed(b, self.place, 3)?;
        let (points, none) = (b.f_mul(f, None, enlarges, high).ok()?, x(b, 0.0));
        // (Both sides of the test times the distance: behind the camera nothing is large.)
        let (side, least) = (k(b, 512), x(b, COARSE[1]));
        let side = b.shift_right_logical(u, None, side, picture).ok()?;
        let side = b.convert_u_to_f(f, None, side).ok()?;
        let wide = x(b, COARSE[0]);
        let mut all = {
            let k0 = k(b, 0);
            let single = b.i_equal(truth, None, ribbon, k0).ok()?;
            let ahead = b.f_ord_greater_than(truth, None, away, none).ok()?;
            let on = b.f_ord_greater_than(truth, None, high, none).ok()?;
            let l = b.logical_and(truth, None, single, ahead).ok()?;
            b.logical_and(truth, None, l, on).ok()?
        };
        let twice = x(b, 2.0);
        for (at, i) in [(0x10, 2), (0x20, 3)] {
            let l = [number(b, square, at)?, number(b, square, at + 4)?, number(b, square, at + 8)?];
            let half = length(b, l)?;
            let size = b.f_mul(f, None, half, twice).ok()?;
            let size = b.f_mul(f, None, size, points).ok()?;
            let seen = { let v = handed(b, self.part, i)?; b.ext_inst(f, None, glsl, 4, [Operand::IdRef(v)]).ok()? };
            let of_picture = b.f_mul(f, None, seen, side).ok()?;
            let want = b.f_mul(f, None, of_picture, wide).ok()?;
            let want = b.ext_inst(f, None, glsl, 40, [Operand::IdRef(want), Operand::IdRef(least)]).ok()?;
            let want = b.f_mul(f, None, want, away).ok()?;
            let large = b.f_ord_greater_than_equal(truth, None, size, want).ok()?;
            all = b.logical_and(truth, None, all, large).ok()?;
        }
        Some(all)
    }
}

#[cfg(test)]
mod tests {
    /// What the program works out, by hand: a place as far behind another as a particle fades out over is just not hidden by it, whatever the lens.
    #[test]
    fn what_is_thrown_away_had_faded_out() {
        for (near, end) in [(10.0f64, 0.0f64), (4.0, 0.0001), (25.0, 0.001)] {
            // (Depth is end + near / distance, so a distance is 1 / (depth / near - end / near).)
            let (first, second) = (-end / near, 1.0 / near);
            for at in [50.0f64, 300.0, 5_000.0, 60_000.0] {
                for way in [1.0f64, 20.0, 400.0] {
                    let depth = end + near / at;
                    let far = 1.0 / (first + second * depth);
                    let nearer = far - 1.05 * way;
                    let given = if nearer > 0.0 { (1.0 / nearer - first) / second } else { 1.0 };
                    let given = if (0.0..1.0).contains(&given) || nearer > 0.0 && given < 1.0 { given.max(0.0) } else { 1.0 };
                    // Things in front of it by less than the way, and by more than that and the margin.
                    for (ahead, stays) in [(0.0, true), (0.5, true), (0.999, true), (1.2, false), (3.0, false)] {
                        let there = at - ahead * way;
                        if there > near * 1.01 {
                            let of_thing = end + near / there;
                            assert!((given >= of_thing) == stays || (given - of_thing).abs() < 1e-9 || given == 1.0 && stays, "{near} {end}: {at} fading over {way}, {ahead} of it ahead");
                        }
                    }
                }
            }
        }
    }
    /// The same for what lies between two corners, of which one may be right in front of the camera or behind it: whatever is nearer than a point of it by less than it fades out over doesn't hide it.
    #[test]
    fn nothing_between_two_corners_is_hidden_too_early() {
        let near = 10.0f64;
        for way in [1.0f64, 20.0, 400.0] {
            // (How far a corner is from the camera along its axis, behind it below nought, and the depth it is given, times that.)
            let given = |at: f64| if at - 1.05 * way > near { at * near / (at - 1.05 * way) } else { super::BEYOND as f64 };
            for (a, b) in [(-300.0f64, 500.0f64), (-5.0, 60.0), (12.0, 1_000.0), (30.0, 450.0), (425.0, 9_000.0), (900.0, 950.0), (-2_000.0, 40_000.0)] {
                let (za, zb) = (given(a), given(b));
                for i in 0..=400 {
                    let t = i as f64 / 400.0;
                    let (at, z) = (a + t * (b - a), za + t * (zb - za));
                    // (What the game cuts off isn't there; the card holds the depth within its range.)
                    if at < near {
                        continue;
                    }
                    let depth = (z / at).clamp(0.0, 1.0);
                    for ahead in [0.0, 0.5, 0.999] {
                        let there = (at - ahead * way).max(near);
                        assert!(depth >= near / there - 1e-9, "from {a} to {b}, fading over {way}: at {at} {depth}, hidden by what is at {there}");
                    }
                }
            }
        }
    }
}
