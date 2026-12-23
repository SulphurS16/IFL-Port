//! From registers to slots: a program's file says for each slot in which registers, or where in the words beyond them, its
//! description arrives. Here each slot gets its place in the stage's record, and the registers are filled from there.

use crate::program::{Program, Stage, Usage, usage};
use crate::{BY_INSTANCE, HEAD, STAGE_BINDINGS, first_binding};
use gcn::analysis::{Plan, Prov, Ptr, ResKind};
use gcn::{Enc, Inst};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// A buffer that is read: its description (four words, the first two with the card's address).
    Buffer,
    /// One that is written, or only added to.
    WrittenBuffer,
    /// A vertex buffer, likewise; its slot is the place in the list of vertex buffers.
    Vertices,
    /// A constant buffer read by something else than scalar loads: its description.
    Constants,
    /// The number of a texture, or of one that is written.
    Image,
    WrittenImage,
    Sampler,
    /// A counter of the card's: its place (first byte << 16 | bytes), then the address of the memory all counters lie in (two words).
    Counter,
    /// Programs that move things (`Moves`; the slot is the records'): the address of the memory beside the records (two words), four words
    /// for each of them, and the number of this step. A program writes there for each record how far its thing went (three floats) and
    /// that number.
    Moves,
    /// Of a vertex program whose triangles are cut (`Variant::cut`): the plane, four numbers in the picture's space; what lies behind it goes.
    Plane,
}
impl Kind {
    pub(crate) const ALL: &[Kind] = &[Kind::Buffer, Kind::WrittenBuffer, Kind::Vertices, Kind::Constants, Kind::Image, Kind::WrittenImage, Kind::Sampler, Kind::Counter, Kind::Moves, Kind::Plane];
    pub fn words(self) -> u32 {
        match self {
            Kind::Buffer | Kind::WrittenBuffer | Kind::Vertices | Kind::Constants | Kind::Plane => 4,
            Kind::Counter | Kind::Moves => 3,
            _ => 1,
        }
    }
    pub fn writes(self) -> bool {
        matches!(self, Kind::WrittenBuffer | Kind::WrittenImage | Kind::Counter | Kind::Moves)
    }
}
/// A slot's place in the record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Entry {
    pub kind: Kind,
    pub slot: u8,
    /// Its first word.
    pub at: u16,
    /// Written buffers: every store goes to a place of its own (it comes from a counter's answer), or everything is only added: several
    /// such runs need no order among themselves.
    pub loose: bool,
}
/// A constant buffer: its slot and its binding in set 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Constants {
    pub slot: u8,
    pub binding: u32,
    /// The bytes it reads of it, from the beginning; None: it works places out while running.
    pub bytes: Option<u32>,
    /// Which words it reads, a bit for each of the first 256 (all of them where it works places out).
    pub reads: [u64; 4],
}
impl Constants {
    /// Whether it reads any of the words `from` up to `to`.
    pub fn reads_any(&self, from: usize, to: usize) -> bool {
        self.bytes.is_none() || (from..to.min(256)).any(|w| self.reads[w / 64] >> (w % 64) & 1 != 0)
    }
}

pub(crate) struct Map {
    pub record: Vec<Entry>,
    pub words: u32,
    pub constants: Vec<Constants>,
    /// By the analysis' number of a resource: its constant buffer.
    pub constants_of: Vec<Option<usize>>,
    /// And its slot.
    pub slot_of: Vec<Option<u8>>,
    /// The user register that holds the address of the words beyond the registers.
    pub beyond: Option<u16>,
    /// Of a program that moves things: where it does.
    pub moves: Option<crate::emit::moves::Found>,
    /// The instructions that read or write a buffer the lanes of a group hand something to each other through (`emit::handed`).
    pub handed: std::collections::BTreeSet<u32>,
    /// Lanes may read in a buffer what others of the group wrote: in such a buffer, or behind a barrier of the program's own.
    pub shared: bool,
}

/// What a word of a description comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum From {
    /// A word of the record.
    Record(u32),
    Nothing,
}

/// Whether a slot's description is a texture's (eight words) rather than a buffer's.
fn is_image(u: &Usage) -> bool {
    u.flags & 3 != 0
}
fn kind_of(u: &Usage) -> Option<Kind> {
    Some(match u.kind {
        usage::RESOURCE => if is_image(u) { Kind::Image } else { Kind::Buffer },
        usage::RW_RESOURCE => if is_image(u) { Kind::WrittenImage } else { Kind::WrittenBuffer },
        usage::SAMPLER => Kind::Sampler,
        usage::CONSTANTS => Kind::Constants,
        usage::COUNTER_RANGE => Kind::Counter,
        _ => return None,
    })
}
/// The words of a description, as the program's registers get them.
fn size(k: Kind) -> u32 {
    match k {
        Kind::Image | Kind::WrittenImage => 8,
        Kind::Counter => 1,
        _ => 4,
    }
}

impl Map {
    /// One more thing the program is given.
    pub fn add(&mut self, kind: Kind, slot: u8) {
        self.record.push(Entry { kind, slot, at: self.words as u16, loose: true });
        self.words += kind.words();
    }
    /// The slot whose description's first word has this origin.
    pub(crate) fn slot<'a>(p: &'a Program, beyond: Option<u16>, first: &Prov) -> Option<&'a Usage> {
        let at = match first {
            Prov::User(r) => *r as u32,
            Prov::Mem(Ptr::User(b), off) if Some(*b) == beyond => 16 + off / 4,
            _ => return None,
        };
        p.usage.iter().find(|u| u.register as u32 == at && kind_of(u).is_some())
    }

    pub fn of(p: &Program, plan: &Plan, code: &[Inst]) -> Result<Map, String> {
        let beyond = p.usage.iter().find(|u| u.kind == usage::EXTENDED).map(|u| u.register as u16);
        let mut m = Map { record: Vec::new(), words: HEAD, constants: Vec::new(), constants_of: vec![None; plan.resources.len()], slot_of: vec![None; plan.resources.len()], beyond, moves: None, handed: Default::default(), shared: false };
        let appended = crate::emit::appended(plan, code);
        // Constant buffers that only scalar loads read need no description.
        let scalar = |r: usize| code.iter().filter(|i| plan.inst_res.get(&i.pc).is_some_and(|x| x.0 == r)).all(|i| i.enc == Enc::Smrd);
        let mut described = Vec::new();
        let mut loose = Vec::new();
        for (r, x) in plan.resources.iter().enumerate() {
            let Some(u) = Self::slot(p, beyond, &x.dwords[0]) else { continue };
            m.slot_of[r] = Some(u.slot);
            if u.kind == usage::CONSTANTS && x.kind == ResKind::Buffer {
                if scalar(r) {
                    let k = m.constants.iter().position(|c| c.slot == u.slot).unwrap_or_else(|| {
                        m.constants.push(Constants { slot: u.slot, binding: first_binding(p.stage) + 1 + m.constants.len() as u32, bytes: Some(0), reads: [0; 4] });
                        m.constants.len() - 1
                    });
                    m.constants_of[r] = Some(k);
                    for i in code.iter().filter(|i| plan.inst_res.get(&i.pc).is_some_and(|x| x.0 == r)) {
                        let from = i.smrd_const_offset();
                        let to = from.map(|o| o + (4 << (i.op & 7)));
                        let c = &mut m.constants[k];
                        c.bytes = c.bytes.zip(to).map(|(a, b)| a.max(b));
                        match from.zip(to) {
                            Some((a, b)) => (a / 4..b.div_ceil(4).min(256)).for_each(|w| c.reads[w as usize / 64] |= 1 << (w % 64)),
                            None => c.reads = [u64::MAX; 4],
                        }
                    }
                } else {
                    described.push(u.slot);
                }
            }
            if u.kind == usage::RW_RESOURCE && x.kind == ResKind::Buffer {
                let added = code.iter().filter(|i| plan.inst_res.get(&i.pc).is_some_and(|x| x.0 == r)).all(|i| i.enc == Enc::Mubuf && matches!(i.op, 50 | 51));
                loose.push((u.slot, added || appended.contains(&r)));
            }
        }
        if m.constants.len() as u32 >= STAGE_BINDINGS {
            return Err(format!("{} constant buffers", m.constants.len()));
        }
        // Descriptions first (each a row of four words), then single words.
        let mut put = |kind: Kind, slot: u8, loose: bool| {
            if !m.record.iter().any(|e| e.kind == kind && e.slot == slot) {
                m.record.push(Entry { kind, slot, at: m.words as u16, loose });
                m.words += kind.words();
            }
        };
        let mut l: Vec<(Kind, u8)> = p.usage.iter().filter_map(|u| Some((kind_of(u)?, u.slot))).collect();
        l.retain(|(k, s)| *k != Kind::Constants || described.contains(s));
        if p.usage.iter().any(|u| u.kind == usage::FETCH_SHADER) {
            l.extend(p.vertex_inputs.iter().map(|i| (Kind::Vertices, i.semantic)));
        }
        l.sort_by_key(|(k, s)| (k.words() != 4, *k, *s));
        l.iter().filter(|(k, _)| k.words() == 4).for_each(|(k, s)| put(*k, *s, loose.iter().any(|x| x.0 == *s) && loose.iter().all(|x| x.0 != *s || x.1) && *k == Kind::WrittenBuffer));
        l.iter().filter(|(k, _)| k.words() != 4).for_each(|(k, s)| put(*k, *s, *k == Kind::Counter));
        Ok(m)
    }
    pub fn entry(&self, kind: Kind, slot: u8) -> Option<&Entry> {
        self.record.iter().find(|e| e.kind == kind && e.slot == slot)
    }
    /// What word `at` of the user's words (registers, from 16 on those beyond) holds.
    pub fn word(&self, p: &Program, at: u32) -> Result<From, String> {
        let hit = p.usage.iter().find_map(|u| {
            let (k, from) = (kind_of(u)?, u.register as u32);
            (from..from + size(k)).contains(&at).then_some((k, u.slot, at - from))
        });
        if let Some((k, slot, w)) = hit {
            let Some(e) = self.entry(k, slot) else { return Ok(From::Nothing) };
            return Ok(match k {
                // (Of a texture's description only its last word means something here: the number. Of a sampler's too.)
                Kind::Image | Kind::WrittenImage if w == 7 => From::Record(e.at as u32),
                Kind::Sampler if w == 3 => From::Record(e.at as u32),
                Kind::Image | Kind::WrittenImage | Kind::Sampler => From::Nothing,
                _ => From::Record(e.at as u32 + w),
            });
        }
        // Addresses the program doesn't follow here: of the words beyond, of the fetch program and its table.
        let known = p.usage.iter().any(|u| matches!(u.kind, usage::EXTENDED | usage::FETCH_SHADER | usage::VERTEX_TABLE) && (u.register as u32..u.register as u32 + 2).contains(&at));
        if known || at < 16 { Ok(From::Nothing) } else { Err(format!("word {at} of the user's isn't any slot's")) }
    }
}

/// What a program must know of a vertex buffer, beside its description: see `BY_INSTANCE`.
pub fn vertices(description: [u32; 4], by_instance: bool) -> [u32; 4] {
    let [a, b, c, d] = description;
    [a, b, c, d & 0x7_FFFF | if by_instance { BY_INSTANCE } else { 0 }]
}
/// A buffer's description for a record: the console's own words with the card's address in them (48 bits).
pub fn description(words: [u32; 4], address: u64) -> [u32; 4] {
    [address as u32, (address >> 32) as u32 & 0xFFFF | words[1] & 0x3FFF_0000, words[2], words[3] & 0x7_FFFF]
}
/// (Vertex and compute programs have their own bindings' beginning; here so that the two stay together.)
pub const fn binding_of_record(stage: Stage) -> u32 {
    first_binding(stage)
}
