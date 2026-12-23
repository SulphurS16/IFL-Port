//! Programs that move things (`Moves`): each lane reads one from a list, moves it, writes it into another and appends records of it for
//! the draws. Beside each record they note how far its thing went in this step, so that a picture between two frames can show it a part
//! of that way further. Programs that copy records to other places among them (to bring a ribbon's pieces in order) take the note along.

use super::{R, T, e, ok};
use crate::program::{Program, usage};
use crate::slots::{Kind, Map};
use crate::Moves;
use gcn::analysis::Plan;
use gcn::{Enc, Inst};
use rspirv::spirv::Word;
use std::collections::BTreeSet;

/// The instructions that matter, by their place in the program: those that read a thing's place, write its new one, write a record's.
#[derive(Clone, Default, Debug)]
pub(crate) struct Found {
    pub read: BTreeSet<u32>,
    /// Those that read something else of a thing first, where its place isn't read at all (it is worked out anew each time, as for
    /// what sits on something that moves): with them it is read all the same.
    pub beside: BTreeSet<u32>,
    pub now: BTreeSet<u32>,
    pub into: BTreeSet<u32>,
    /// Of a program that copies records: those that read a record's place.
    pub copied: BTreeSet<u32>,
}

/// The operand that is nought.
const NOUGHT: u16 = 128;

/// None: it isn't such a program.
pub(crate) fn find(p: &Program, plan: &Plan, code: &[Inst], beyond: Option<u16>, m: Moves) -> Option<Found> {
    let mut f = Found::default();
    // (For each of the two lists things are read from: the first read of anything, whether one is of the place.)
    let mut lists = [(None, false); 2];
    for i in code {
        // (Plain words of an element by its number.)
        if i.enc != Enc::Mubuf || !i.buf_idxen() || i.buf_offen() || i.buf_soffset() != NOUGHT {
            continue;
        }
        let Some(u) = plan.inst_res.get(&i.pc).and_then(|r| Map::slot(p, beyond, &plan.resources[r.0].dwords[0])) else { continue };
        let place = i.buf_offset() < 12;
        let list = match (u.kind, u.slot) {
            (usage::RESOURCE, s) if s == m.before => 0,
            (usage::RW_RESOURCE, s) if s == m.now => 1,
            (usage::RW_RESOURCE, s) if s == m.into && i.buf_offset() == 0 && matches!(i.op, 28..=31) => {
                f.into.insert(i.pc);
                continue;
            }
            (usage::RW_RESOURCE, s) if s == m.into && i.buf_offset() == 0 && matches!(i.op, 14 | 15) => {
                f.copied.insert(i.pc);
                continue;
            }
            _ => continue,
        };
        match i.op {
            12..=15 => {
                let (first, whole) = &mut lists[list];
                first.get_or_insert(i.pc);
                *whole |= place;
                if place {
                    f.read.insert(i.pc);
                }
            }
            28..=31 if list == 1 && place => {
                f.now.insert(i.pc);
            }
            _ => {}
        }
    }
    f.beside = lists.iter().filter(|l| !l.1).filter_map(|l| l.0).collect();
    let moves = lists[0].0.is_some() && !f.now.is_empty();
    if moves {
        f.copied.clear();
    }
    ((moves || !f.copied.is_empty() && f.now.is_empty()) && !f.into.is_empty()).then_some(f)
}

/// What a lane keeps: the place its thing was read with and the one it was written with, whether that has been.
pub(crate) struct Vars {
    pub found: Found,
    was: [Word; 3],
    now: [Word; 3],
    moved: Word,
    /// The number of the record whose place was read last.
    from: Word,
}

pub(crate) fn declare(tr: &mut T, found: Found) {
    let ty = tr.t.fn_u32;
    let zero = tr.u(0);
    let mut var = |_| tr.b.variable(ty, None, rspirv::spirv::StorageClass::Function, Some(zero));
    let (was, now, moved, from) = (std::array::from_fn(&mut var), std::array::from_fn(&mut var), var(0), var(0));
    tr.moves = Some(Vars { found, was, now, moved, from });
}

/// Words of an element were read, at `at` on the card: where they are of its place they are kept, by the lanes at work (`go`).
pub(crate) fn read(tr: &mut T, ins: &Inst, words: &[Word], at: Word, go: Word, index: Option<Word>) -> R<()> {
    let Some(v) = &tr.moves else { return Ok(()) };
    let (was, u) = (v.was, tr.t.u32);
    if let Some(i) = index.filter(|_| v.found.copied.contains(&ins.pc)) {
        let p = v.from;
        let old = e(tr.b.load(u, None, p, None, []))?;
        let new = e(tr.b.select(u, None, go, i, old))?;
        return ok(tr.b.store(p, new, None, []));
    }
    let (from, words) = if v.found.read.contains(&ins.pc) {
        (ins.buf_offset() as usize / 4, words.to_vec())
    } else if v.found.beside.contains(&ins.pc) {
        (0, super::memory::first_words(tr, at, ins.buf_offset(), go, 3)?)
    } else {
        return Ok(());
    };
    for (k, w) in words.iter().enumerate() {
        let Some(&p) = was.get(from + k) else { break };
        let old = e(tr.b.load(u, None, p, None, []))?;
        let new = e(tr.b.select(u, None, go, *w, old))?;
        ok(tr.b.store(p, new, None, []))?;
    }
    Ok(())
}

/// A lane writes words into an element of number `index` (it is at work, and the element is there): its thing's new place, or a record's.
pub(crate) fn written(tr: &mut T, ins: &Inst, words: &[Word], index: Option<Word>) -> R<()> {
    let Some(v) = &tr.moves else { return Ok(()) };
    let u = tr.t.u32;
    if v.found.now.contains(&ins.pc) {
        let (now, moved) = (v.now, v.moved);
        for (k, w) in words.iter().enumerate() {
            let Some(&p) = now.get(ins.buf_offset() as usize / 4 + k) else { break };
            ok(tr.b.store(p, *w, None, []))?;
        }
        let one = tr.u(1);
        return ok(tr.b.store(moved, one, None, []));
    }
    let Some(index) = index.filter(|_| v.found.into.contains(&ins.pc)) else { return Ok(()) };
    let (was, now, moved) = (v.was, v.now, v.moved);
    let at = tr.map.record.iter().find(|x| x.kind == Kind::Moves).map(|x| x.at as u32).ok_or("no memory beside the records")?;
    let place = super::memory::beside(tr, at, index, 4)?;
    if !v_copied(tr) {
        return way(tr, at, place, was, now, moved);
    }
    // (The whole note, its step's number too: what was noted in another step stays old.)
    let from = tr.moves.as_ref().unwrap().from;
    let from = e(tr.b.load(u, None, from, None, []))?;
    let from = super::memory::beside(tr, at, from, 4)?;
    for (k, w) in super::memory::words(tr, from, 4)?.into_iter().enumerate() {
        super::memory::put(tr, place, k as u32, w)?;
    }
    Ok(())
}
fn v_copied(tr: &T) -> bool {
    tr.moves.as_ref().is_some_and(|v| !v.found.copied.is_empty())
}
/// A thing's way, the new place less the old, and the step's number.
fn way(tr: &mut T, at: u32, place: Word, was: [Word; 3], now: [Word; 3], moved: Word) -> R<()> {
    let (u, f) = (tr.t.u32, tr.t.f32);
    let zero = tr.u(0);
    let m = e(tr.b.load(u, None, moved, None, []))?;
    let m = e(tr.b.i_not_equal(tr.t.bool_, None, m, zero))?;
    for k in 0..3 {
        let (a, b) = (e(tr.b.load(u, None, now[k], None, []))?, e(tr.b.load(u, None, was[k], None, []))?);
        let (a, b) = (e(tr.b.bitcast(f, None, a))?, e(tr.b.bitcast(f, None, b))?);
        let d = e(tr.b.f_sub(f, None, a, b))?;
        let d = e(tr.b.bitcast(u, None, d))?;
        let d = e(tr.b.select(u, None, m, d, zero))?;
        super::memory::put(tr, place, k as u32, d)?;
    }
    let step = super::memory::record(tr, at + 2)?;
    super::memory::put(tr, place, 3, step)
}
