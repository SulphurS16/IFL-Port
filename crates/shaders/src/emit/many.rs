//! A compute program in the form that does many of its runs as one (`Variant::many`).
//!
//! An engine starts hundreds of small runs of the same few programs, and each costs the card half a microsecond to begin and to end, whatever it does. Those that need no order among themselves
//! can go as one: the program looks up which of them a group belongs to and which of its groups it is, and finds that run's record and constants by their addresses, where a run of its own has
//! them bound. (The way of another port of the author's; another port's saved its card a fifth of the work by it.)

use super::{R, T, e};
use crate::HEAD;
use rspirv::dr::Operand;
use rspirv::spirv::{BuiltIn, Decoration, StorageClass};

/// Its push constants: the address of the table, then that of the list with a word for each group: which run it belongs to, and above 16 bits its number in that run.
pub const WORDS: u32 = 4;
/// Words of a run's row in the table: the address of its record, then of each of its constant buffers, in the order of `Shader::constants`.
pub const fn row(constants: usize) -> usize {
    2 * (1 + constants)
}

/// Lets the program begin as the group of the run it is.
pub fn begin(tr: &mut T) -> R<()> {
    const _: () = assert!(HEAD == 4);
    if tr.map.constants.iter().any(|c| c.bytes.is_none()) {
        return Err("it works out places in its constants while running".into());
    }
    let u = tr.t.u32;
    let n = tr.u(WORDS);
    let arr = tr.b.type_array(u, n);
    tr.b.decorate(arr, Decoration::ArrayStride, [Operand::LiteralBit32(4)]);
    let block = tr.b.type_struct([arr]);
    tr.b.decorate(block, Decoration::Block, []);
    tr.b.member_decorate(block, 0, Decoration::Offset, [Operand::LiteralBit32(0)]);
    let pt = tr.b.type_pointer(None, StorageClass::PushConstant, block);
    let var = tr.global_var(pt, StorageClass::PushConstant);
    let mut at = [0; 2];
    for (i, a) in at.iter_mut().enumerate() {
        let mut half = [0; 2];
        for (k, h) in half.iter_mut().enumerate() {
            let pw = tr.b.type_pointer(None, StorageClass::PushConstant, u);
            let (z, k) = (tr.u(0), tr.u((2 * i + k) as u32));
            let p = e(tr.b.access_chain(pw, None, var, [z, k]))?;
            *h = e(tr.b.load(u, None, p, None, []))?;
        }
        *a = super::memory::two(tr, half[0], half[1])?;
    }
    let [table, list] = at;
    let wid = tr.input(tr.t.v3u, Some(BuiltIn::WorkgroupId), None);
    let w = e(tr.b.load(tr.t.v3u, None, wid, None, []))?;
    let i = e(tr.b.composite_extract(u, None, w, [0]))?;
    let (four, low, half) = (tr.u(4), tr.u(0xFFFF), tr.u(16));
    let i = e(tr.b.i_mul(u, None, i, four))?;
    let p = super::memory::offset(tr, list, i)?;
    let which = super::memory::read(tr, p, 0, 1)?[0];
    tr.group = Some(e(tr.b.shift_right_logical(u, None, which, half))?);
    let which = e(tr.b.bitwise_and(u, None, which, low))?;
    let words = row(tr.map.constants.len()) as u32;
    let bytes = tr.u(words * 4);
    let i = e(tr.b.i_mul(u, None, which, bytes))?;
    let p = super::memory::offset(tr, table, i)?;
    let l = super::memory::read(tr, p, 0, words)?;
    let mut places = Vec::with_capacity(l.len() / 2);
    for x in l.chunks_exact(2) {
        places.push(super::memory::two(tr, x[0], x[1])?);
    }
    tr.mem.places = Some(places);
    Ok(())
}
