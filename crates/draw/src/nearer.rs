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
//! The change is made in the translated program (`programs.rs`, `by_hand`), in front of its end. The two numbers that lead from a depth to a distance stand in constants it reads anyway. (From other ports of the author's
//! port, `crates/gnm/src/nearer.rs`, 3627d8f, 2026-12-31, whose game has the same program.)

use rspirv::binary::Assemble;
use rspirv::dr::{Builder, Loader, Operand};
use rspirv::spirv::{BuiltIn, Capability, Decoration, Op, StorageClass};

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

/// The program changed; None: it isn't built as this one is. `binding`: of those constants in set 1.
pub fn nearer(words: &[u32], binding: u32) -> Option<Vec<u32>> {
    let mut l = Loader::new();
    rspirv::binary::parse_words(words, &mut l).ok()?;
    let mut b = Builder::new_from_module(l.module());
    let of = |b: &Builder, class: StorageClass| -> Vec<u32> {
        let m = b.module_ref();
        m.types_global_values.iter().filter(|i| i.class.opcode == Op::Variable && i.operands.first() == Some(&Operand::StorageClass(class))).filter_map(|i| i.result_id).collect()
    };
    let (outputs, uniforms) = (of(&b, StorageClass::Output), of(&b, StorageClass::Uniform));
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
    b.ret().ok()?;
    Some(b.module().assemble())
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
