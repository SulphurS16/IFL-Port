//! Memory: constant buffers by their binding, all other buffers by the card's address in their description.
//!
//! A buffer's description is the console's own (base, stride, number of elements, format) with the card's address in place of the
//! console's. It stands in the stage's record, and the registers the program expects it in are filled from there, so the program may
//! pass it around as it likes. Reads past the end, and those of lanes switched off, go to a spot of zeros; writes past the end are
//! left out.

use super::{HashMap, R, T, e, ok};
use crate::slots::{From, Kind};
use crate::{CONSTANT_BYTES, HEAD, SET_DRAW, first_binding};
use gcn::analysis::{Plan, Prov, Ptr, ResKind};
use gcn::{Enc, Inst};
use rspirv::dr::{Instruction, Operand};
use rspirv::spirv::{self, Decoration, GlslStd450Op as GLOp, MemoryAccess, StorageClass, Word};

/// Where the analysis is told the program lies: addresses from here on are the program's own constants.
pub const CODE_BASE: u64 = 0x6C00_0000_0000;

#[derive(Default)]
pub struct Memory {
    record: Word,
    constants: Vec<Word>,
    /// Of a program that does many runs as one: the addresses of the record and of each constant buffer of the run this group belongs to (`many`).
    pub places: Option<Vec<Word>>,
    /// Pointer types: to a run of words nothing in the program writes, to one that may be written, to a single word.
    read_ptr: Word,
    write_ptr: Word,
    word: Word,
    /// Reads a formatted element: (address, the description's last word) -> four register values.
    fetch: Option<Word>,
    /// The program's own bytes from its first table on, where it reads them by address: the constant, which word of them it begins with, how many.
    image: Option<(Word, u32, u32)>,
    /// Block-local: descriptions already taken apart.
    block: Option<usize>,
    sharps: HashMap<[Word; 4], Sharp>,
    /// The program stores to memory.
    pub writes: bool,
    /// Format words (word 3 of a description) as specialization constants: for each constant's number the record word it stands
    /// for, and the constant. (A pipeline made with the words a draw has gets a format reader of one format: see `specialized`.)
    pub formats: Vec<u32>,
    format_constants: Vec<Word>,
}

#[derive(Clone, Copy)]
struct Sharp {
    /// The base: the card's address.
    base: Word,
    /// The base's lowest word (for the place of bytes and shorts in their word).
    low: Word,
    stride: Word,
    records: Word,
    format: Word,
}

fn declare_type(tr: &mut T, op: spirv::Op, operands: Vec<Operand>) -> Word {
    let id = tr.b.id();
    tr.b.module_mut().types_global_values.push(Instruction::new(op, None, Some(id), operands));
    id
}
/// A uniform buffer of `rows` times four words.
fn uniform(tr: &mut T, rows: u32, binding: u32) -> Word {
    let n = tr.u(rows);
    let arr = declare_type(tr, spirv::Op::TypeArray, vec![Operand::IdRef(tr.t.v4u), Operand::IdRef(n)]);
    tr.b.decorate(arr, Decoration::ArrayStride, [Operand::LiteralBit32(16)]);
    let st = declare_type(tr, spirv::Op::TypeStruct, vec![Operand::IdRef(arr)]);
    tr.b.decorate(st, Decoration::Block, []);
    tr.b.member_decorate(st, 0, Decoration::Offset, [Operand::LiteralBit32(0)]);
    let pt = tr.b.type_pointer(None, StorageClass::Uniform, st);
    let v = tr.global_var(pt, StorageClass::Uniform);
    tr.b.decorate(v, Decoration::DescriptorSet, [Operand::LiteralBit32(SET_DRAW)]);
    tr.b.decorate(v, Decoration::Binding, [Operand::LiteralBit32(binding)]);
    v
}

/// The record, the constant buffers, and the types for memory behind an address.
pub fn declare(tr: &mut T) -> R<()> {
    let u = tr.t.u32;
    let rows = tr.map.words.div_ceil(4);
    let bound = !tr.variant.many;
    if bound {
        tr.mem.record = uniform(tr, rows, first_binding(tr.spec.stage));
    }
    for c in tr.map.constants.clone().into_iter().filter(|_| bound) {
        let rows = c.bytes.map_or(CONSTANT_BYTES, |b| b.min(CONSTANT_BYTES)).div_ceil(16).max(1);
        let v = uniform(tr, rows, c.binding);
        tr.mem.constants.push(v);
    }
    // Runs of words behind an address.
    for write in [false, true] {
        let arr = declare_type(tr, spirv::Op::TypeRuntimeArray, vec![Operand::IdRef(u)]);
        tr.b.decorate(arr, Decoration::ArrayStride, [Operand::LiteralBit32(4)]);
        let st = declare_type(tr, spirv::Op::TypeStruct, vec![Operand::IdRef(arr)]);
        tr.b.decorate(st, Decoration::Block, []);
        tr.b.member_decorate(st, 0, Decoration::Offset, [Operand::LiteralBit32(0)]);
        if !write {
            tr.b.member_decorate(st, 0, Decoration::NonWritable, []);
        } else if tr.map.shared {
            tr.b.member_decorate(st, 0, Decoration::Coherent, []);
        }
        let p = tr.b.type_pointer(None, StorageClass::PhysicalStorageBuffer, st);
        if write { tr.mem.write_ptr = p } else { tr.mem.read_ptr = p }
    }
    tr.mem.word = tr.b.type_pointer(None, StorageClass::PhysicalStorageBuffer, u);
    Ok(())
}

fn k64(tr: &mut T, v: u64) -> Word {
    tr.b.constant_bit64(tr.t.u64, v)
}

/// Word `at` of a uniform buffer.
fn uniform_word(tr: &mut T, var: Word, at: u32) -> R<Word> {
    let pt = tr.b.type_pointer(None, StorageClass::Uniform, tr.t.u32);
    let (z, row, k) = (tr.u(0), tr.u(at / 4), tr.u(at % 4));
    let p = e(tr.b.access_chain(pt, None, var, [z, row, k]))?;
    e(tr.b.load(tr.t.u32, None, p, None, []))
}
/// A word of the stage's record.
pub fn record(tr: &mut T, at: u32) -> R<Word> {
    if let Some(a) = tr.mem.places.as_ref().map(|l| l[0]) {
        return Ok(load(tr, a, at, 1, false)?[0]);
    }
    let v = tr.mem.record;
    uniform_word(tr, v, at)
}
/// `n` words from word `first` on behind an address, which no program writes while this one runs.
pub fn read(tr: &mut T, at: Word, first: u32, n: u32) -> R<Vec<Word>> {
    load(tr, at, first, n, false)
}
/// Two words as a 64-bit number.
pub fn two(tr: &mut T, lo: Word, hi: Word) -> R<Word> {
    let v = e(tr.b.composite_construct(tr.t.v2u, None, [lo, hi]))?;
    e(tr.b.bitcast(tr.t.u64, None, v))
}
/// The card's address of a spot of zeros.
fn zeros(tr: &mut T) -> R<Word> {
    let (lo, hi) = (record(tr, 0)?, record(tr, 1)?);
    two(tr, lo, hi)
}
/// The last entry of the image tables.
pub fn last_image(tr: &mut T) -> R<Word> {
    record(tr, 2)
}
const _: () = assert!(HEAD == 4);

/// Word `at` of what the caller hands over: the user registers, from 16 on the words beyond them.
pub fn user_word(tr: &mut T, at: u32) -> R<Word> {
    match tr.map.word(tr.program, at)? {
        From::Record(w) => record(tr, w),
        From::Nothing => Ok(tr.u(0)),
    }
}

/// Loads `n` words at `at` + 4 * `first`; `shared`: memory the program may itself write.
fn load(tr: &mut T, at: Word, first: u32, n: u32, shared: bool) -> R<Vec<Word>> {
    let ty = if shared { tr.mem.write_ptr } else { tr.mem.read_ptr };
    let p = e(tr.b.convert_u_to_ptr(ty, None, at))?;
    let (u, pw) = (tr.t.u32, tr.mem.word);
    let mut out = Vec::with_capacity(n as usize);
    for k in 0..n {
        let (z, i) = (tr.u(0), tr.u(first + k));
        let q = e(tr.b.access_chain(pw, None, p, [z, i]))?;
        out.push(e(tr.b.load(u, None, q, Some(MemoryAccess::ALIGNED), [Operand::LiteralBit32(4)]))?);
    }
    Ok(out)
}

/// A pointer to the word at `at` + 4 * `k`, for stores and atomics.
pub fn word_ptr(tr: &mut T, at: Word, k: u32) -> R<Word> {
    let p = e(tr.b.convert_u_to_ptr(tr.mem.write_ptr, None, at))?;
    let (z, i, pw) = (tr.u(0), tr.u(k), tr.mem.word);
    e(tr.b.access_chain(pw, None, p, [z, i]))
}

fn store(tr: &mut T, p: Word, v: Word) -> R<()> {
    ok(tr.b.store(p, v, Some(MemoryAccess::ALIGNED), [Operand::LiteralBit32(4)]))
}

/// The first `n` words of an element of which something `off` bytes on lies at `at` (elsewhere noughts, for lanes that aren't at work).
pub fn first_words(tr: &mut T, at: Word, off: u32, go: Word, n: u32) -> R<Vec<Word>> {
    let by = k64(tr, off as u64);
    let first = e(tr.b.i_sub(tr.t.u64, None, at, by))?;
    let spot = zeros(tr)?;
    let from = e(tr.b.select(tr.t.u64, None, go, first, spot))?;
    load(tr, from, 0, n, true)
}
/// `n` words at `at`.
pub fn words(tr: &mut T, at: Word, n: u32) -> R<Vec<Word>> {
    load(tr, at, 0, n, true)
}
/// A word stored at `at` + 4 * `k`.
pub fn put(tr: &mut T, at: Word, k: u32, v: Word) -> R<()> {
    tr.mem.writes = true;
    let p = word_ptr(tr, at, k)?;
    store(tr, p, v)
}
/// The place of element `index`, of so many words, in memory whose address stands in the record at `at`.
pub fn beside(tr: &mut T, at: u32, index: Word, words: u32) -> R<Word> {
    let (lo, hi) = (record(tr, at)?, record(tr, at + 1)?);
    let base = two(tr, lo, hi)?;
    let size = tr.u(4 * words);
    let by = e(tr.b.i_mul(tr.t.u32, None, index, size))?;
    offset(tr, base, by)
}

pub fn offset(tr: &mut T, at: Word, by: Word) -> R<Word> {
    let b = e(tr.b.u_convert(tr.t.u64, None, by))?;
    e(tr.b.i_add(tr.t.u64, None, at, b))
}

/// The word of the card's shared memory a counter lies at: its place stands in `m0`, with the instruction's offset added.
pub fn counter(tr: &mut T, by: u32) -> R<Word> {
    let at = tr.map.record.iter().find(|e| e.kind == Kind::Counter).map(|e| e.at as u32).ok_or("a counter no slot names")?;
    let (lo, hi) = (record(tr, at + 1)?, record(tr, at + 2)?);
    let all = two(tr, lo, hi)?;
    let m0 = tr.sreg(gcn::OP_M0 as u32)?;
    let (k16, k) = (tr.u(16), tr.u(by));
    let first = e(tr.b.shift_right_logical(tr.t.u32, None, m0, k16))?;
    let first = e(tr.b.i_add(tr.t.u32, None, first, k))?;
    let at = offset(tr, all, first)?;
    tr.mem.writes = true;
    word_ptr(tr, at, 0)
}

// ---------------------------------------------------------------------------
// Scalar memory

pub fn scalar(tr: &mut T, ins: &Inst) -> R<()> {
    let n = match ins.op & 7 {
        k @ 0..=4 => 1 << k,
        _ => 0,
    };
    if ins.op >= 29 {
        // (s_dcache_inv; s_memtime: no clock here.)
        if ins.op == 30 {
            let z = tr.u(0);
            tr.set_sreg(ins.sdst() as u32, z)?;
            tr.set_sreg(ins.sdst() as u32 + 1, z)?;
        }
        return Ok(());
    }
    let (d, s) = (ins.sdst() as u32, ins.smrd_sbase() as u32);
    if ins.op < 8 {
        // Words beyond the user registers: descriptions, all of them in the record.
        let l = tr.plan.inst_load.get(&ins.pc).map(|&k| &tr.plan.loads[k]);
        let Some(at) = l.filter(|l| matches!(l.ptr, Ptr::User(r) if Some(r) == tr.map.beyond)).map(|l| l.offset) else {
            return Err(format!("{:#x}: {} from somewhere no slot names", ins.pc, ins.name()));
        };
        for k in 0..n {
            let v = user_word(tr, 16 + at / 4 + k)?;
            tr.set_sreg(d + k, v)?;
        }
        return Ok(());
    }
    let (bt, u) = (tr.t.bool_, tr.t.u32);
    if let Some([at, w1, w2, _]) = own_constants(tr.plan, ins) {
        let bytes = tr.u(w2.saturating_mul((w1 >> 16 & 0x3FFF).max(1)));
        let o = match ins.smrd_const_offset() {
            Some(b) => tr.u(b),
            None => tr.sreg(ins.smrd_offset())?,
        };
        let mut v = Vec::new();
        for j in 0..n {
            let (kj, k, two, z) = (tr.u(j * 4), tr.u(at + j * 4), tr.u(2), tr.u(0));
            let within = e(tr.b.i_add(u, None, o, kj))?;
            let inside = e(tr.b.u_less_than(bt, None, within, bytes))?;
            let i = e(tr.b.i_add(u, None, o, k))?;
            let i = e(tr.b.shift_right_logical(u, None, i, two))?;
            let x = own_word(tr, i)?;
            v.push(e(tr.b.select(u, None, inside, x, z))?);
        }
        for (j, x) in v.into_iter().enumerate() {
            tr.set_sreg(d + j as u32, x)?;
        }
        return Ok(());
    }
    // A constant buffer: by its binding. (Past its end the card gives zeros.)
    if let Some(k) = tr.plan.inst_res.get(&ins.pc).and_then(|r| tr.map.constants_of[r.0]) {
        let var = tr.mem.constants.get(k).copied().unwrap_or(0);
        let place = tr.mem.places.as_ref().map(|l| l[1 + k]);
        match ins.smrd_const_offset() {
            Some(b) if let Some(a) = place => {
                for (j, v) in load(tr, a, b / 4, n, false)?.into_iter().enumerate() {
                    tr.set_sreg(d + j as u32, v)?;
                }
            }
            None if place.is_some() => return Err(format!("{:#x}: a computed place in the constants", ins.pc)),
            Some(b) => {
                for j in 0..n {
                    let at = b / 4 + j;
                    let v = if at * 4 < CONSTANT_BYTES { uniform_word(tr, var, at)? } else { tr.u(0) };
                    tr.set_sreg(d + j, v)?;
                }
            }
            None => {
                let o = tr.sreg(ins.smrd_offset())?;
                let (z, k2, k3, last) = (tr.u(0), tr.u(2), tr.u(3), tr.u(CONSTANT_BYTES / 4));
                let first = e(tr.b.shift_right_logical(u, None, o, k2))?;
                let pt = tr.b.type_pointer(None, StorageClass::Uniform, u);
                for j in 0..n {
                    let kj = tr.u(j);
                    let w = e(tr.b.i_add(u, None, first, kj))?;
                    let inside = e(tr.b.u_less_than(bt, None, w, last))?;
                    let w = e(tr.b.select(u, None, inside, w, z))?;
                    let row = e(tr.b.shift_right_logical(u, None, w, k2))?;
                    let c = e(tr.b.bitwise_and(u, None, w, k3))?;
                    let p = e(tr.b.access_chain(pt, None, var, [z, row, c]))?;
                    let v = e(tr.b.load(u, None, p, None, []))?;
                    let v = e(tr.b.select(u, None, inside, v, z))?;
                    tr.set_sreg(d + j, v)?;
                }
            }
        }
        return Ok(());
    }
    // Another buffer, through its description; words past the end are zero.
    let sh = sharp(tr, s)?;
    let bytes = extent(tr, &sh)?;
    let off = match ins.smrd_const_offset() {
        Some(b) => tr.u(b),
        None => tr.sreg(ins.smrd_offset())?,
    };
    let spot = zeros(tr)?;
    for j in 0..n {
        let kj = tr.u(j * 4);
        let o = e(tr.b.i_add(u, None, off, kj))?;
        let inside = e(tr.b.u_less_than(bt, None, o, bytes))?;
        let at = offset(tr, sh.base, o)?;
        let at = e(tr.b.select(tr.t.u64, None, inside, at, spot))?;
        let v = load(tr, at, 0, 1, true)?[0];
        tr.set_sreg(d + j, v)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Buffers

/// What no format word is: a specialization constant left so means "as the record says while running".
pub const ANY_FORMAT: u32 = u32::MAX;

/// A format word that is record word `at`: the word as the record has it while running, unless the pipeline was made with the word
/// the draw has (a specialization constant); then it is that constant, and the driver keeps only that format's way of reading.
fn specialized(tr: &mut T, at: Option<u32>, w3: Word) -> R<Word> {
    let Some(at) = at else { return Ok(w3) };
    let c = match tr.mem.formats.iter().position(|&x| x == at) {
        Some(i) => tr.mem.format_constants[i],
        None => {
            let c = tr.b.spec_constant_bit32(tr.t.u32, ANY_FORMAT);
            tr.b.decorate(c, Decoration::SpecId, [Operand::LiteralBit32(tr.mem.formats.len() as u32)]);
            tr.mem.formats.push(at);
            tr.mem.format_constants.push(c);
            c
        }
    };
    let any = tr.u(ANY_FORMAT);
    let open = e(tr.b.i_equal(tr.t.bool_, None, c, any))?;
    e(tr.b.select(tr.t.u32, None, open, w3, c))
}
/// The record word that holds the format word of the description an instruction uses, where the analysis knows where that comes
/// from on every way to it.
fn format_word(tr: &T, ins: &Inst) -> Option<u32> {
    let &(r, _) = tr.plan.inst_res.get(&ins.pc)?;
    let at = match tr.plan.resources.get(r)?.dwords.get(3)? {
        Prov::User(reg) => *reg as u32,
        Prov::Mem(Ptr::User(b), off) if Some(*b) == tr.map.beyond => 16 + off / 4,
        _ => return None,
    };
    match tr.map.word(tr.program, at).ok()? {
        From::Record(w) => Some(w),
        From::Nothing => None,
    }
}

/// The description in registers `s`..`s + 3`.
fn sharp(tr: &mut T, s: u32) -> R<Sharp> {
    let w = [tr.sreg(s)?, tr.sreg(s + 1)?, tr.sreg(s + 2)?, tr.sreg(s + 3)?];
    let b = tr.block();
    if tr.mem.block != b {
        tr.mem.block = b;
        tr.mem.sharps.clear();
    }
    if let Some(&x) = tr.mem.sharps.get(&w) {
        return Ok(x);
    }
    let u = tr.t.u32;
    let (k16, k14, ffff) = (tr.u(16), tr.u(14), tr.u(0xFFFF));
    let hi = e(tr.b.bitwise_and(u, None, w[1], ffff))?;
    let base = two(tr, w[0], hi)?;
    let stride = e(tr.b.bit_field_u_extract(u, None, w[1], k16, k14))?;
    let x = Sharp { base, low: w[0], stride, records: w[2], format: w[3] };
    tr.mem.sharps.insert(w, x);
    Ok(x)
}

/// An element of a vertex buffer (`at`: its description's place in the record), to the registers a fetch program fills.
pub fn vertex(tr: &mut T, at: u32, vertex: Word, instance: Word, first: u32, n: u32) -> R<()> {
    let (u, bt) = (tr.t.u32, tr.t.bool_);
    let w = [record(tr, at)?, record(tr, at + 1)?, record(tr, at + 2)?, record(tr, at + 3)?];
    let (k16, k14, k31, ffff, one) = (tr.u(16), tr.u(14), tr.u(31), tr.u(0xFFFF), tr.u(1));
    let hi = e(tr.b.bitwise_and(u, None, w[1], ffff))?;
    let base = two(tr, w[0], hi)?;
    let stride = e(tr.b.bit_field_u_extract(u, None, w[1], k16, k14))?;
    let by = e(tr.b.shift_right_logical(u, None, w[3], k31))?;
    let by_instance = e(tr.b.i_equal(bt, None, by, one))?;
    let i = e(tr.b.select(u, None, by_instance, instance, vertex))?;
    // (Without a stride all vertices read the same element.)
    let z = tr.u(0);
    let plain = e(tr.b.i_equal(bt, None, stride, z))?;
    let inside = e(tr.b.u_less_than(bt, None, i, w[2]))?;
    let there = e(tr.b.i_not_equal(bt, None, w[2], z))?;
    let inside = e(tr.b.select(bt, None, plain, there, inside))?;
    let o = e(tr.b.i_mul(u, None, i, stride))?;
    let place = offset(tr, base, o)?;
    let spot = zeros(tr)?;
    let from = e(tr.b.select(tr.t.u64, None, inside, place, spot))?;
    let f = tr.mem.fetch.ok_or("the format reader is missing")?;
    let w3 = specialized(tr, Some(at + 3), w[3])?;
    let v = e(tr.b.function_call(tr.t.v4u, None, f, [from, w3]))?;
    for k in 0..n {
        let x = e(tr.b.composite_extract(u, None, v, [k]))?;
        tr.set_vreg_raw(first + k, x)?;
    }
    Ok(())
}

/// A buffer's size in bytes (elements count in strides where there is one), no more than 4 GiB - 1.
fn extent(tr: &mut T, s: &Sharp) -> R<Word> {
    let (u, bt) = (tr.t.u32, tr.t.bool_);
    let one = tr.u(1);
    let k = tr.glsl2(u, GLOp::UMax, s.stride, one)?;
    let st = tr.b.type_struct([u, u]);
    let m = e(tr.b.u_mul_extended(st, None, s.records, k))?;
    let lo = e(tr.b.composite_extract(u, None, m, [0]))?;
    let hi = e(tr.b.composite_extract(u, None, m, [1]))?;
    let z = tr.u(0);
    let fits = e(tr.b.i_equal(bt, None, hi, z))?;
    let all = tr.u(u32::MAX);
    e(tr.b.select(u, None, fits, lo, all))
}

/// What a word of a V# is where the program makes it out of its own address and plain numbers. (The analysis keeps such an address as a pointer with what is added to it. Until 2026-12-31 only plain
/// numbers were taken here, and the one table of this game's that is found so was read as zeros. Found in another port of the author's, where 102 programs have one.)
fn own_number(p: &Prov) -> Option<u32> {
    match p {
        Prov::Const(c) => Some(*c),
        Prov::PtrLo(Ptr::Abs(a), by) => Some(a.wrapping_add(*by as u64) as u32),
        Prov::PtrHi(Ptr::Abs(a), by) => Some((a.wrapping_add(*by as u64) >> 32) as u32),
        Prov::Op(o, ab) => Some(o.apply(own_number(&ab.0)?, own_number(&ab.1)?)),
        _ => None,
    }
}

/// Of an instruction whose V# the program made from the program counter: the place in the program's own bytes it names, and its other three words.
fn own_constants(plan: &Plan, ins: &Inst) -> Option<[u32; 4]> {
    let &(r, _) = plan.inst_res.get(&ins.pc)?;
    let res = plan.resources.get(r).filter(|r| r.kind == ResKind::Buffer)?;
    let word = |k: usize| own_number(res.dwords.get(k)?);
    let w1 = word(1)?;
    let at = word(0)? as u64 | ((w1 & 0xFFFF) as u64) << 32;
    (CODE_BASE..CODE_BASE + (1 << 24)).contains(&at).then_some([(at - CODE_BASE) as u32, w1, word(2)?, word(3)?])
}

/// A word of the program's own bytes.
fn own_word(tr: &mut T, i: Word) -> R<Word> {
    let (var, first, n) = tr.mem.image.ok_or("the program reads its own bytes, but they weren't set up")?;
    let u = tr.t.u32;
    let (first, last) = (tr.u(first), tr.u(n - 1));
    let i = e(tr.b.i_sub(u, None, i, first))?;
    let i = tr.glsl2(u, GLOp::UMin, i, last)?;
    let pt = tr.b.type_pointer(None, StorageClass::Private, u);
    let p = e(tr.b.access_chain(pt, None, var, [i]))?;
    e(tr.b.load(u, None, p, None, []))
}

/// Words a plain load or store of this number moves (12 to 15, 28 to 31: one, two, four, three).
fn plain_words(op: u16) -> u32 {
    [1, 2, 4, 3][op as usize & 3]
}

pub fn buffer(tr: &mut T, ins: &Inst) -> R<()> {
    let (u, bt) = (tr.t.u32, tr.t.bool_);
    if ins.buf_lds() || ins.buf_tfe() || ins.buf_addr64() {
        return Err(format!("{:#x}: {} with lds, tfe or addr64", ins.pc, ins.name()));
    }
    let typed = ins.enc == Enc::Mtbuf;
    let op = ins.op;
    if !typed && matches!(op, 112 | 113) {
        return Ok(()); // (cache writes: the engine's waits order memory)
    }
    tr.buffer_sync(ins, matches!(op, 4..=7) || !typed && matches!(op, 24 | 26 | 28..=31))?;
    let vd = ins.mem_vdata() as u32;
    let mut vreg = ins.mem_vaddr() as u32;
    let index = if ins.buf_idxen() {
        vreg += 1;
        Some(tr.vreg(vreg - 1)?)
    } else {
        None
    };
    let moved = if ins.buf_offen() { Some(tr.vreg(vreg)?) } else { None };
    let so = tr.operand(ins, ins.buf_soffset())?;
    // Bytes from the element's beginning.
    let mut off = tr.u(ins.buf_offset());
    if so != tr.u(0) {
        off = e(tr.b.i_add(u, None, off, so))?;
    }
    if let Some(m) = moved {
        off = e(tr.b.i_add(u, None, off, m))?;
    }
    if let Some(own) = own_constants(tr.plan, ins) {
        return own_buffer(tr, ins, own, index, off, vd, typed);
    }
    let sh = sharp(tr, ins.mem_srsrc() as u32)?;
    let mut at = off;
    let inside = match index {
        // (An index names an element: inside while it is one of them. Without a stride there are no elements, all indices name
        // the same bytes, and the count is of bytes: so a mesh reads one value for a stream it lacks.)
        Some(i) => {
            let m = e(tr.b.i_mul(u, None, i, sh.stride))?;
            let by_element = e(tr.b.u_less_than(bt, None, i, sh.records))?;
            let by_byte = e(tr.b.u_less_than(bt, None, at, sh.records))?;
            at = e(tr.b.i_add(u, None, at, m))?;
            let z = tr.u(0);
            let plain = e(tr.b.i_equal(bt, None, sh.stride, z))?;
            e(tr.b.select(bt, None, plain, by_byte, by_element))?
        }
        None => {
            let n = extent(tr, &sh)?;
            e(tr.b.u_less_than(bt, None, at, n))?
        }
    };
    let go = if tr.all_active() {
        inside
    } else {
        let act = tr.active()?;
        e(tr.b.logical_and(bt, None, act, inside))?
    };
    let place = offset(tr, sh.base, at)?;
    if op <= 3 || matches!(op, 8..=15) {
        // Elsewhere: a spot of zeros.
        let spot = zeros(tr)?;
        let from = e(tr.b.select(tr.t.u64, None, go, place, spot))?;
        if op <= 3 {
            let format = if typed { tr.u((ins.mtbuf_dfmt() << 15) | (ins.mtbuf_nfmt() << 12) | 0xFAC) } else { specialized(tr, format_word(tr, ins), sh.format)? };
            let f = tr.mem.fetch.ok_or("the format reader is missing")?;
            let v = e(tr.b.function_call(tr.t.v4u, None, f, [from, format]))?;
            for k in 0..=op as u32 {
                let x = e(tr.b.composite_extract(u, None, v, [k]))?;
                tr.set_vreg(vd + k, x)?;
            }
            return Ok(());
        }
        if op <= 11 {
            // Bytes and shorts: their word, and their shift in it.
            let shift = byte_shift(tr, sh.low, at)?;
            let mask = k64(tr, !3);
            let word = e(tr.b.bitwise_and(tr.t.u64, None, from, mask))?;
            let v = load(tr, word, 0, 1, true)?[0];
            let w = tr.u(if op <= 9 { 8 } else { 16 });
            let x = if op == 9 || op == 11 { e(tr.b.bit_field_s_extract(u, None, v, shift, w))? } else { e(tr.b.bit_field_u_extract(u, None, v, shift, w))? };
            return tr.set_vreg(vd, x);
        }
        let words = load(tr, from, 0, plain_words(op), true)?;
        super::moves::read(tr, ins, &words, place, go, index)?;
        for (k, v) in words.into_iter().enumerate() {
            tr.set_vreg(vd + k as u32, v)?;
        }
        return Ok(());
    }
    if !matches!(op, 4..=7 | 24 | 26 | 28..=31 | 48..=51 | 53..=59) {
        return Err(format!("{:#x}: {}", ins.pc, ins.name()));
    }
    tr.mem.writes = true;
    super::lanes::guarded(tr, go, &mut |tr| {
        match op {
            4..=7 => {
                let format = if typed { tr.u((ins.mtbuf_dfmt() << 15) | (ins.mtbuf_nfmt() << 12)) } else { specialized(tr, format_word(tr, ins), sh.format)? };
                store_formatted(tr, place, vd, (op & 3) as u32 + 1, format)
            }
            24 | 26 => {
                let shift = byte_shift(tr, sh.low, at)?;
                let mask = k64(tr, !3);
                let word = e(tr.b.bitwise_and(tr.t.u64, None, place, mask))?;
                let p = word_ptr(tr, word, 0)?;
                let km = tr.u(if op == 24 { 0xFF } else { 0xFFFF });
                let v = tr.vreg(vd)?;
                let v = e(tr.b.bitwise_and(u, None, v, km))?;
                let v = e(tr.b.shift_left_logical(u, None, v, shift))?;
                let mask = e(tr.b.shift_left_logical(u, None, km, shift))?;
                let keep = e(tr.b.not(u, None, mask))?;
                let (scope, sem) = (tr.u(spirv::Scope::Device as u32), tr.u(0));
                e(tr.b.atomic_and(u, None, p, scope, sem, keep))?;
                e(tr.b.atomic_or(u, None, p, scope, sem, v))?;
                Ok(())
            }
            28..=31 => {
                let mut words = Vec::with_capacity(4);
                for k in 0..plain_words(op) {
                    let p = word_ptr(tr, place, k)?;
                    let v = tr.vreg(vd + k)?;
                    store(tr, p, v)?;
                    words.push(v);
                }
                super::moves::written(tr, ins, &words, index)
            }
            _ => {
                let p = word_ptr(tr, place, 0)?;
                let v = tr.vreg(vd)?;
                let (s, z) = (tr.u(spirv::Scope::Device as u32), tr.u(0));
                let old = match op {
                    48 => e(tr.b.atomic_exchange(u, None, p, s, z, v))?,
                    49 => {
                        let cmp = tr.vreg(vd + 1)?;
                        e(tr.b.atomic_compare_exchange(u, None, p, s, z, z, v, cmp))?
                    }
                    50 => e(tr.b.atomic_i_add(u, None, p, s, z, v))?,
                    51 => e(tr.b.atomic_i_sub(u, None, p, s, z, v))?,
                    53 => e(tr.b.atomic_s_min(u, None, p, s, z, v))?,
                    54 => e(tr.b.atomic_u_min(u, None, p, s, z, v))?,
                    55 => e(tr.b.atomic_s_max(u, None, p, s, z, v))?,
                    56 => e(tr.b.atomic_u_max(u, None, p, s, z, v))?,
                    57 => e(tr.b.atomic_and(u, None, p, s, z, v))?,
                    58 => e(tr.b.atomic_or(u, None, p, s, z, v))?,
                    _ => e(tr.b.atomic_xor(u, None, p, s, z, v))?,
                };
                if ins.buf_glc() {
                    tr.set_vreg_raw(vd, old)?;
                }
                Ok(())
            }
        }
    })
}

/// The shift of a byte or short in its word.
fn byte_shift(tr: &mut T, low: Word, at: Word) -> R<Word> {
    let u = tr.t.u32;
    let k3 = tr.u(3);
    let a = e(tr.b.i_add(u, None, low, at))?;
    let byte = e(tr.b.bitwise_and(u, None, a, k3))?;
    e(tr.b.shift_left_logical(u, None, byte, k3))
}

/// A load from the program's own constants.
fn own_buffer(tr: &mut T, ins: &Inst, [at, w1, w2, w3]: [u32; 4], index: Option<Word>, off: Word, vd: u32, typed: bool) -> R<()> {
    let u = tr.t.u32;
    let k = tr.u(at);
    let mut a = e(tr.b.i_add(u, None, off, k))?;
    let stride = (w1 >> 16) & 0x3FFF;
    // (An index counts elements, without one the count is of bytes: as in `buffer`.)
    let (which, n) = match index {
        Some(i) if stride != 0 => {
            let s = tr.u(stride);
            let m = e(tr.b.i_mul(u, None, i, s))?;
            a = e(tr.b.i_add(u, None, a, m))?;
            (i, w2)
        }
        _ => (off, w2.saturating_mul(stride.max(1))),
    };
    let n = tr.u(n);
    let inside = Some(e(tr.b.u_less_than(tr.t.bool_, None, which, n))?);
    let two = tr.u(2);
    let first = e(tr.b.shift_right_logical(u, None, a, two))?;
    let (dfmt, nfmt, sel) = if typed { (ins.mtbuf_dfmt(), ins.mtbuf_nfmt(), 0xFAC) } else { ((w3 >> 15) & 15, (w3 >> 12) & 7, w3 & 0xFFF) };
    let formatted = ins.op <= 3;
    let (n, has) = match ins.op {
        0..=3 => (
            ins.op as u32 + 1,
            match dfmt {
                4 => 1,
                11 => 2,
                13 => 3,
                14 => 4,
                _ => return Err(format!("{:#x}: the program's own constants in format {dfmt}/{nfmt}", ins.pc)),
            },
        ),
        12..=15 => (plain_words(ins.op), plain_words(ins.op)),
        _ => return Err(format!("{:#x}: {} of the program's own constants", ins.pc, ins.name())),
    };
    let one = tr.u(if nfmt == 4 || nfmt == 5 { 1 } else { 1.0f32.to_bits() });
    let zero = tr.u(0);
    let mut v = Vec::new();
    for k in 0..4 {
        v.push(if k < has {
            let kk = tr.u(k);
            let i = e(tr.b.i_add(u, None, first, kk))?;
            own_word(tr, i)?
        } else if k == 3 {
            one
        } else {
            zero
        });
    }
    for k in 0..n {
        let x = if !formatted {
            v[k as usize]
        } else {
            match (sel >> (3 * k)) & 7 {
                0 => zero,
                1 => one,
                s => v[(s & 3) as usize],
            }
        };
        let x = match inside {
            Some(c) => e(tr.b.select(u, None, c, x, zero))?,
            None => x,
        };
        tr.set_vreg(vd + k, x)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Formats, as a description names them while running

/// A constant table in the program.
fn table(tr: &mut T, element: Word, rows: Vec<Word>) -> Word {
    // (A type of its own: the uniform buffers' arrays say how their rows lie, which this one must not.)
    let n = tr.u(rows.len() as u32);
    let arr = declare_type(tr, spirv::Op::TypeArray, vec![Operand::IdRef(element), Operand::IdRef(n)]);
    let c = tr.b.constant_composite(arr, rows);
    let pt = tr.b.type_pointer(None, StorageClass::Private, arr);
    let id = tr.b.id();
    tr.b.module_mut().types_global_values.push(Instruction::new(spirv::Op::Variable, Some(pt), Some(id), vec![Operand::StorageClass(StorageClass::Private), Operand::IdRef(c)]));
    id
}

/// What the program needs beside its entry point: the reader of formatted elements, its own bytes.
pub fn functions(tr: &mut T, code: &[Inst]) -> R<()> {
    // (Of its own bytes: from its first table on.)
    if let Some(first) = code.iter().filter(|i| matches!(i.enc, Enc::Mubuf | Enc::Smrd | Enc::Mtbuf)).filter_map(|i| own_constants(tr.plan, i)).map(|own| own[0] / 4).min() {
        let words: Vec<Word> = tr.program.image.get(first as usize..).filter(|w| !w.is_empty()).ok_or("a table beyond the program's own bytes")?.iter().map(|&w| tr.u(w)).collect();
        let n = words.len() as u32;
        tr.mem.image = Some((table(tr, tr.t.u32, words), first, n));
    }
    if tr.map.record.iter().any(|e| e.kind == Kind::Vertices) || code.iter().any(|i| matches!(i.enc, Enc::Mubuf | Enc::Mtbuf) && i.op <= 3) {
        tr.mem.fetch = Some(fetch(tr)?);
    }
    Ok(())
}

/// Data formats by their number: the place of each channel in the element's first or second word (shift, then width). Those
/// with channels of 32 bits (4, 11, 13, 14) are read as they are.
const CHANNELS: [[(u32, u32); 4]; 16] = [
    [(0, 0); 4],
    [(0, 8), (0, 0), (0, 0), (0, 0)],
    [(0, 16), (0, 0), (0, 0), (0, 0)],
    [(0, 8), (8, 8), (0, 0), (0, 0)],
    [(0, 0); 4],
    [(0, 16), (16, 16), (0, 0), (0, 0)],
    [(0, 11), (11, 11), (22, 10), (0, 0)],
    [(0, 10), (10, 11), (21, 11), (0, 0)],
    [(0, 2), (2, 10), (12, 10), (22, 10)],
    [(0, 10), (10, 10), (20, 10), (30, 2)],
    [(0, 8), (8, 8), (16, 8), (24, 8)],
    [(0, 0); 4],
    [(0, 16), (16, 16), (0, 16), (16, 16)],
    [(0, 0); 4],
    [(0, 0); 4],
    [(0, 0); 4],
];

fn bits(tr: &mut T, v: Word, lo: u32, n: u32) -> R<Word> {
    let (a, b) = (tr.u(lo), tr.u(n));
    e(tr.b.bit_field_u_extract(tr.t.u32, None, v, a, b))
}
fn is(tr: &mut T, v: Word, k: u32) -> R<Word> {
    let kk = tr.u(k);
    e(tr.b.i_equal(tr.t.bool_, None, v, kk))
}
fn or(tr: &mut T, a: Word, b: Word) -> R<Word> {
    e(tr.b.logical_or(tr.t.bool_, None, a, b))
}
fn pick(tr: &mut T, c: Word, a: Word, b: Word) -> R<Word> {
    e(tr.b.select(tr.t.u32, None, c, a, b))
}
/// 2^w - 1 and 2^(w-1) - 1, as whole numbers.
fn largest(tr: &mut T, w: Word) -> R<(Word, Word)> {
    let u = tr.t.u32;
    let o = tr.u(1);
    let full = e(tr.b.shift_left_logical(u, None, o, w))?;
    let full = e(tr.b.i_sub(u, None, full, o))?;
    Ok((full, e(tr.b.shift_right_logical(u, None, full, o))?))
}

/// uvec4 fetch(uint64 at, uint format): the element at `at` as four register values, by the V#'s data format, number format
/// and channel order.
fn fetch(tr: &mut T) -> R<Word> {
    let (u, f, i, bt, u64t, v4u) = (tr.t.u32, tr.t.f32, tr.t.i32, tr.t.bool_, tr.t.u64, tr.t.v4u);
    let ft = tr.b.type_function(v4u, [u64t, u]);
    // (Taken into its callers: there the format is a constant for most, and all of this falls together to a shift and a mask.)
    let id = e(tr.b.begin_function(v4u, None, spirv::FunctionControl::INLINE, ft))?;
    let at = e(tr.b.function_parameter(u64t))?;
    let w3 = e(tr.b.function_parameter(u))?;
    e(tr.b.begin_block(None))?;
    let dfmt = bits(tr, w3, 15, 4)?;
    let nfmt = bits(tr, w3, 12, 3)?;
    let (one_f, one_i, zero) = (tr.u(1.0f32.to_bits()), tr.u(1), tr.u(0));
    let (uint, sint) = (is(tr, nfmt, 4)?, is(tr, nfmt, 5)?);
    let whole = or(tr, uint, sint)?;
    let one = pick(tr, whole, one_i, one_f)?;
    let (is4, is11, is12, is13, is14) = (is(tr, dfmt, 4)?, is(tr, dfmt, 11)?, is(tr, dfmt, 12)?, is(tr, dfmt, 13)?, is(tr, dfmt, 14)?);
    let three = or(tr, is13, is14)?;
    let two = or(tr, is11, three)?;
    let wide = or(tr, is4, two)?;
    let (b_wide, b_packed, b_end) = (tr.b.id(), tr.b.id(), tr.b.id());
    ok(tr.b.selection_merge(b_end, spirv::SelectionControl::NONE))?;
    ok(tr.b.branch_conditional(wide, b_wide, b_packed, []))?;
    // Channels of 32 bits, as they are. (Those the element doesn't have are read from its first word, and dropped.)
    e(tr.b.begin_block(Some(b_wide)))?;
    let mut v = vec![load(tr, at, 0, 1, true)?[0]];
    for (k, has) in [(1u64, two), (2, three), (3, is14)] {
        let (w, z) = (k64(tr, 4 * k), k64(tr, 0));
        let by = e(tr.b.select(u64t, None, has, w, z))?;
        let p = e(tr.b.i_add(u64t, None, at, by))?;
        let x = load(tr, p, 0, 1, true)?[0];
        v.push(pick(tr, has, x, if k == 3 { one } else { zero })?);
    }
    let wide_v = e(tr.b.composite_construct(v4u, None, v))?;
    ok(tr.b.branch(b_end))?;
    // Packed channels.
    e(tr.b.begin_block(Some(b_packed)))?;
    let mask = k64(tr, !3);
    let word = e(tr.b.bitwise_and(u64t, None, at, mask))?;
    let low = e(tr.b.u_convert(u, None, at))?;
    let k3 = tr.u(3);
    let byte = e(tr.b.bitwise_and(u, None, low, k3))?;
    let shift = e(tr.b.shift_left_logical(u, None, byte, k3))?;
    let first = load(tr, word, 0, 1, true)?[0];
    let first = e(tr.b.shift_right_logical(u, None, first, shift))?;
    let (w4, w0) = (k64(tr, 4), k64(tr, 0));
    let by = e(tr.b.select(u64t, None, is12, w4, w0))?;
    let p2 = e(tr.b.i_add(u64t, None, word, by))?;
    let second = load(tr, p2, 0, 1, true)?[0];
    // Where each channel lies, two channels in a word, chosen by the format. (No table: where the format is only known while running, NVIDIA's driver had every lane write the whole table
    // into memory first. In another port of the author's the skinning of characters took 190 microseconds with two such tables and 70 without, 2026-12-24.)
    let pair = |r: &[(u32, u32); 4], k: usize| r[k].0 | r[k].1 << 8 | r[k + 1].0 << 16 | r[k + 1].1 << 24;
    let mut row = [tr.u(0), tr.u(0)];
    for (d, r) in CHANNELS.iter().enumerate().filter(|(_, r)| r[0].1 != 0) {
        let c = is(tr, dfmt, d as u32)?;
        for (k, x) in row.iter_mut().enumerate() {
            let v = tr.u(pair(r, 2 * k));
            *x = pick(tr, c, v, *x)?;
        }
    }
    let (unorm, snorm, uscaled, sscaled, snorm_gl) = (is(tr, nfmt, 0)?, is(tr, nfmt, 1)?, is(tr, nfmt, 2)?, is(tr, nfmt, 3)?, is(tr, nfmt, 6)?);
    let snorm = or(tr, snorm, snorm_gl)?;
    let mut packed = Vec::new();
    for c in 0..4u32 {
        let (d, half) = (row[c as usize / 2], c % 2 * 16);
        let (off, wid) = (bits(tr, d, half, 8)?, bits(tr, d, half + 8, 8)?);
        let w = if c >= 2 { pick(tr, is12, second, first)? } else { first };
        let raw = e(tr.b.bit_field_u_extract(u, None, w, off, wid))?;
        let ext = e(tr.b.bit_field_s_extract(u, None, w, off, wid))?;
        let ext_i = e(tr.b.bitcast(i, None, ext))?;
        let rf = e(tr.b.convert_u_to_f(f, None, raw))?;
        let sf = e(tr.b.convert_s_to_f(f, None, ext_i))?;
        // unorm: raw / (2^w - 1); snorm: raw / (2^(w-1) - 1), not below -1. (Times a share, chosen by the width: a driver divides by a number it knows beforehand in another way than by one
        // it doesn't, and a corner has to come out the same to the last bit whether its format is a constant of the pipeline's or read while running, as later passes draw where the
        // depth is equal. The largest comes out as 1 for every width.)
        let share = |w: u32| (1.0 / ((1u32 << w) - 1) as f64) as f32;
        let (mut full, mut half) = (tr.f(share(16)), tr.f(share(15)));
        for w in [2u32, 8, 10, 11] {
            let c = is(tr, wid, w)?;
            let (a, b) = (tr.f(share(w)), tr.f(share(w - 1)));
            full = e(tr.b.select(f, None, c, a, full))?;
            half = e(tr.b.select(f, None, c, b, half))?;
        }
        let un = e(tr.b.f_mul(f, None, rf, full))?;
        let sn = e(tr.b.f_mul(f, None, sf, half))?;
        let m1 = tr.f(-1.0);
        let sn = tr.glsl2(f, GLOp::NMax, sn, m1)?;
        // float: 16 bits, or 11 and 10 without a sign (the same exponent: shifted up to a half's place).
        let (is16, is_11) = (is(tr, wid, 16)?, is(tr, wid, 11)?);
        let (k4, k5) = (tr.u(4), tr.u(5));
        let up = pick(tr, is_11, k4, k5)?;
        let small = e(tr.b.shift_left_logical(u, None, raw, up))?;
        let h = pick(tr, is16, raw, small)?;
        let fl = tr.glsl1(tr.t.v2f, GLOp::UnpackHalf2x16, h)?;
        let fl = e(tr.b.composite_extract(f, None, fl, [0]))?;
        let mut v = e(tr.b.bitcast(u, None, fl))?;
        for (c, x) in [(unorm, un), (snorm, sn), (uscaled, rf), (sscaled, sf)] {
            let xu = e(tr.b.bitcast(u, None, x))?;
            v = pick(tr, c, xu, v)?;
        }
        v = pick(tr, uint, raw, v)?;
        v = pick(tr, sint, ext, v)?;
        let none = is(tr, wid, 0)?;
        packed.push(pick(tr, none, if c == 3 { one } else { zero }, v)?);
    }
    let packed_v = e(tr.b.composite_construct(v4u, None, packed))?;
    ok(tr.b.branch(b_end))?;
    e(tr.b.begin_block(Some(b_end)))?;
    let v = e(tr.b.phi(v4u, None, [(wide_v, b_wide), (packed_v, b_packed)]))?;
    // The channel order: 0 and 1 are constants, 4 to 7 the channels. (Format 0: nothing there, all zero.)
    let none = is(tr, dfmt, 0)?;
    let mut out = Vec::new();
    for c in 0..4 {
        let s = bits(tr, w3, 3 * c, 3)?;
        let x = e(tr.b.bitwise_and(u, None, s, k3))?;
        let x = e(tr.b.vector_extract_dynamic(u, None, v, x))?;
        let (z, o) = (is(tr, s, 0)?, is(tr, s, 1)?);
        let x = pick(tr, o, one, x)?;
        let z = e(tr.b.logical_or(bt, None, z, none))?;
        out.push(pick(tr, z, zero, x)?);
    }
    let r = e(tr.b.composite_construct(v4u, None, out))?;
    ok(tr.b.ret_value(r))?;
    ok(tr.b.end_function())?;
    Ok(id)
}

/// Stores `n` registers from `vd` on as an element in the format the V# names while running.
fn store_formatted(tr: &mut T, at: Word, vd: u32, n: u32, w3: Word) -> R<()> {
    let (u, f, bt) = (tr.t.u32, tr.t.f32, tr.t.bool_);
    let dfmt = bits(tr, w3, 15, 4)?;
    let nfmt = bits(tr, w3, 12, 3)?;
    let v: Vec<Word> = (0..4).map(|k| if k < n { tr.vreg(vd + k) } else { Ok(tr.u(0)) }).collect::<R<_>>()?;
    // Channels of 32 bits: as many as both the element and the instruction have.
    let (is4, is11, is13, is14) = (is(tr, dfmt, 4)?, is(tr, dfmt, 11)?, is(tr, dfmt, 13)?, is(tr, dfmt, 14)?);
    let three = or(tr, is13, is14)?;
    let two = or(tr, is11, three)?;
    let wide = or(tr, is4, two)?;
    super::lanes::guarded(tr, wide, &mut |tr| {
        let p = word_ptr(tr, at, 0)?;
        store(tr, p, v[0])?;
        for (k, has) in [(1, two), (2, three), (3, is14)] {
            if k < n {
                super::lanes::guarded(tr, has, &mut |tr| {
                    let p = word_ptr(tr, at, k)?;
                    store(tr, p, v[k as usize])
                })?;
            }
        }
        Ok(())
    })?;
    // Packed ones: of whole words (16:16, 10:11:11 both ways, 10:10:10:2 both ways, 8:8:8:8, 16:16:16:16), or of one or two
    // bytes (8, 16, 8:8), which change only their part of a word.
    let packed = e(tr.b.logical_not(bt, None, wide))?;
    super::lanes::guarded(tr, packed, &mut |tr| {
        let is12 = is(tr, dfmt, 12)?;
        let fl = is(tr, nfmt, 7)?;
        let (whole_u, whole_s) = (is(tr, nfmt, 4)?, is(tr, nfmt, 5)?);
        let whole = or(tr, whole_u, whole_s)?;
        let snorm = is(tr, nfmt, 1)?;
        let (zero, lo, hi, m1) = (tr.u(0), tr.f(0.0), tr.f(1.0), tr.f(-1.0));
        let mut words = [zero, zero];
        for c in 0..4usize {
            // This channel's place, by the format.
            let mut place = zero;
            for d in [1usize, 2, 3, 5, 6, 7, 8, 9, 10, 12] {
                let (o, w) = CHANNELS[d][c];
                let k = tr.u(o | w << 8);
                let c = is(tr, dfmt, d as u32)?;
                place = pick(tr, c, k, place)?;
            }
            let (off, wid) = (bits(tr, place, 0, 8)?, bits(tr, place, 8, 8)?);
            let x = e(tr.b.bitcast(f, None, v[c]))?;
            let (full, half) = largest(tr, wid)?;
            let (ff, hf) = (e(tr.b.convert_u_to_f(f, None, full))?, e(tr.b.convert_u_to_f(f, None, half))?);
            let un = tr.glsl3(f, GLOp::NClamp, x, lo, hi)?;
            let un = e(tr.b.f_mul(f, None, un, ff))?;
            let un = tr.glsl1(f, GLOp::RoundEven, un)?;
            let un = e(tr.b.convert_f_to_u(u, None, un))?;
            let sn = tr.glsl3(f, GLOp::NClamp, x, m1, hi)?;
            let sn = e(tr.b.f_mul(f, None, sn, hf))?;
            let sn = tr.glsl1(f, GLOp::RoundEven, sn)?;
            let sn = e(tr.b.convert_f_to_s(tr.t.i32, None, sn))?;
            let sn = e(tr.b.bitcast(u, None, sn))?;
            // float: a half; for 11 and 10 bits its upper bits, negative values zero.
            let pair = e(tr.b.composite_construct(tr.t.v2f, None, [x, lo]))?;
            let half_v = tr.glsl1(u, GLOp::PackHalf2x16, pair)?;
            let (is16, is_11) = (is(tr, wid, 16)?, is(tr, wid, 11)?);
            let (k4, k5) = (tr.u(4), tr.u(5));
            let down = pick(tr, is_11, k4, k5)?;
            let small = e(tr.b.shift_right_logical(u, None, half_v, down))?;
            let sign = bits(tr, half_v, 15, 1)?;
            let pos = is(tr, sign, 0)?;
            let small = pick(tr, pos, small, zero)?;
            let h = pick(tr, is16, half_v, small)?;
            let mut r = un;
            for (c, x) in [(snorm, sn), (fl, h), (whole, v[c])] {
                r = pick(tr, c, x, r)?;
            }
            let r = e(tr.b.bitwise_and(u, None, r, full))?;
            let r = e(tr.b.shift_left_logical(u, None, r, off))?;
            let (first, second) = if c < 2 { (r, zero) } else { (pick(tr, is12, zero, r)?, pick(tr, is12, r, zero)?) };
            words[0] = e(tr.b.bitwise_or(u, None, words[0], first))?;
            words[1] = e(tr.b.bitwise_or(u, None, words[1], second))?;
        }
        let (is1, is2, is3) = (is(tr, dfmt, 1)?, is(tr, dfmt, 2)?, is(tr, dfmt, 3)?);
        let two_bytes = or(tr, is2, is3)?;
        let small = or(tr, is1, two_bytes)?;
        let large = e(tr.b.logical_not(bt, None, small))?;
        super::lanes::guarded(tr, large, &mut |tr| {
            let p = word_ptr(tr, at, 0)?;
            store(tr, p, words[0])
        })?;
        super::lanes::guarded(tr, is12, &mut |tr| {
            let p = word_ptr(tr, at, 1)?;
            store(tr, p, words[1])
        })?;
        super::lanes::guarded(tr, small, &mut |tr| {
            let mask = k64(tr, !3);
            let word = e(tr.b.bitwise_and(tr.t.u64, None, at, mask))?;
            let low = e(tr.b.u_convert(u, None, at))?;
            let k3 = tr.u(3);
            let byte = e(tr.b.bitwise_and(u, None, low, k3))?;
            let shift = e(tr.b.shift_left_logical(u, None, byte, k3))?;
            let (k16, k8) = (tr.u(0xFFFF), tr.u(0xFF));
            let part = pick(tr, two_bytes, k16, k8)?;
            let part = e(tr.b.shift_left_logical(u, None, part, shift))?;
            let keep = e(tr.b.not(u, None, part))?;
            let v = e(tr.b.shift_left_logical(u, None, words[0], shift))?;
            let p = word_ptr(tr, word, 0)?;
            let (scope, sem) = (tr.u(spirv::Scope::Device as u32), tr.u(0));
            e(tr.b.atomic_and(u, None, p, scope, sem, keep))?;
            e(tr.b.atomic_or(u, None, p, scope, sem, v))?;
            Ok(())
        })
    })
}
