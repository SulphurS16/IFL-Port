//! For development: a frame's lists written down whole, with everything its draws and runs were given: which constants in which slot,
//! small buffers, images, targets. A line of JSON for each step (`<name>.jsonl`), and the bytes themselves, each place once
//! (`<name>.bin`, by the `blob` lines). `tools/constants.py` compares two of them.

use crate::Card;
use crate::list::{Corners, Groups, Made, NONE, Set};
use crate::programs::Program;
use crate::space::Piece;
use gnm::record::Op;
use shaders::Kind;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;

/// Bytes of a buffer that are written down at most.
const MOST: u64 = 1 << 20;

/// Programs whose draws are written down with all they read: shapes and tables of the game's too, which the card has copies of (as the game has them now), up to 16 MB each.
pub static WHOLE: parking_lot::Mutex<Vec<String>> = parking_lot::Mutex::new(Vec::new());

struct Teller<'a> {
    k: &'static Card,
    pieces: Vec<&'static Piece>,
    /// Places and how long, and where they lie in the file.
    blobs: BTreeMap<(usize, usize), u64>,
    bytes: Vec<u8>,
    m: &'a Made,
}
impl Teller<'_> {
    fn blob(&mut self, at: usize, size: usize) {
        if !self.blobs.contains_key(&(at, size)) {
            self.blobs.insert((at, size), self.bytes.len() as u64);
            // SAFETY: memory the card reads for this frame, as large as the draw says; it stays until the card is done with it.
            self.bytes.extend_from_slice(unsafe { std::slice::from_raw_parts(at as *const u8, size) });
        }
    }
    /// The same where it may be gone meanwhile.
    fn copy(&mut self, at: usize, size: usize) {
        let mut b = vec![0u8; size];
        if !self.blobs.contains_key(&(at, size)) && sys::memory::peek(at, &mut b) {
            self.blobs.insert((at, size), self.bytes.len() as u64);
            self.bytes.append(&mut b);
        }
    }
    /// What a stage was given.
    fn set(&mut self, p: &'static Program, s: &Set, whole: bool) -> String {
        let mut l = format!("{{\"program\":\"{}\"", p.name);
        let Some(shader) = self.k.programs.translated(p) else { return l + "}" };
        let u = &self.m.uniforms[s.uniforms.0 as usize..s.uniforms.1 as usize];
        let mut record = Vec::new();
        if let Some(r) = u.first() {
            let at = r.piece.from + r.at as usize;
            // SAFETY: the record this port wrote for the stage.
            record = unsafe { std::slice::from_raw_parts(at as *const u32, r.size as usize / 4) }.to_vec();
        }
        l += ",\"constants\":[";
        for (i, (c, u)) in shader.constants.iter().zip(u.iter().skip(1)).enumerate() {
            let at = u.piece.from + u.at as usize;
            let size = if u.piece.from == 0 { 0 } else { u.size as usize };
            let _ = write!(l, "{}[{},{at},{size}]", if i > 0 { "," } else { "" }, c.slot);
            if size > 0 {
                self.blob(at, size);
            }
        }
        l += "],\"given\":[";
        for (i, e) in shader.record.iter().enumerate() {
            let w = &record[(e.at as usize).min(record.len())..(e.at as usize + e.kind.words() as usize).min(record.len())];
            let _ = write!(l, "{}[\"{:?}\",{},{w:?}", if i > 0 { "," } else { "" }, e.kind, e.slot);
            if matches!(e.kind, Kind::Buffer | Kind::WrittenBuffer | Kind::Vertices | Kind::Constants) && w.len() == 4 {
                let card = w[0] as u64 | ((w[1] & 0xFFFF) as u64) << 32;
                let stride = (w[1] >> 16 & 0x3FFF) as u64;
                let size = w[2] as u64 * stride.max(1);
                if let Some(x) = self.pieces.iter().find(|x| (x.buffer.address..x.buffer.address + (x.to - x.from) as u64).contains(&card)) {
                    let at = x.from + (card - x.buffer.address) as usize;
                    let _ = write!(l, ",{at},{size},{}", x.twin);
                    if !x.twin && size <= MOST && size > 0 && at + size as usize <= x.to {
                        self.blob(at, size as usize);
                    } else if whole && x.twin && size <= 16 * MOST && size > 0 && at + size as usize <= x.to {
                        self.copy(at, size as usize);
                    }
                }
            }
            l += "]";
        }
        l += "],\"images\":[";
        for (i, x) in self.m.images[s.images.0 as usize..s.images.1 as usize].iter().enumerate() {
            let _ = write!(l, "{}[{},{}]", if i > 0 { "," } else { "" }, x.held.number, x.writes);
        }
        l + "]}"
    }
}

/// Writes a frame's lists down: `<to>.jsonl` and `<to>.bin`.
pub(crate) fn frame(k: &'static Card, lists: &[Made], to: &Path) -> std::io::Result<()> {
    let mut out = std::io::BufWriter::new(std::fs::File::create(to.with_extension("jsonl"))?);
    let none = Made::default();
    let named = std::mem::take(&mut *WHOLE.lock());
    let whole = |p: &Program| named.iter().any(|n| *n == p.name);
    let mut t = Teller { k, pieces: k.space.all(), blobs: BTreeMap::new(), bytes: Vec::new(), m: &none };
    // (Images by their numbers: where they lie, how large they are.)
    for (at, number, what) in k.images.drawn() {
        writeln!(out, "{{\"image\":{number},\"at\":{at},\"what\":{what:?}}}")?;
    }
    for (li, m) in lists.iter().enumerate() {
        t.m = m;
        for (oi, op) in m.ops.iter().enumerate() {
            let head = format!("\"list\":{li},\"op\":{oi}");
            match *op {
                Op::Draw { made } if made != NONE => {
                    let d = &m.draws[made as usize];
                    let s = &m.stands[d.stand as usize];
                    let (v, p) = d.pipeline.programs();
                    let all = whole(v) || p.is_some_and(whole);
                    let vertex = t.set(v, &m.sets[d.vertex as usize], all);
                    let pixel = p.zip(m.sets.get(d.pixel as usize)).map_or("null".into(), |(p, s)| t.set(p, s, all));
                    if let Corners::Indices { count, piece, at, wide } = d.corners
                        && all
                    {
                        t.copy(piece.from + at as usize, count as usize * if wide { 4 } else { 2 });
                    }
                    let corners = match d.corners {
                        Corners::Count(n) => format!("{n}"),
                        Corners::Indices { count, piece, at, wide } => format!("[{count},{},{}]", piece.from + at as usize, if wide { 4 } else { 2 }),
                        Corners::Indirect { piece, at, .. } => format!("\"indirect {:#x}\"", piece.from + at as usize),
                    };
                    let targets: Vec<u32> = s.colors.iter().flatten().map(|t| t.held.number).collect();
                    let (w, r) = s.view;
                    writeln!(out, "{{{head},\"draw\":{corners},\"instances\":{},\"quads\":{},\"targets\":{targets:?},\"depth\":{},\"clears\":{},\"view\":[{},{},{},{},{},{}],\"cut\":[{},{},{},{}],\"test\":[{},{},\"{:?}\"],\"stencil\":{},\"blend\":\"{}\",\"vertex\":{vertex},\"pixel\":{pixel}}}",
                        d.instances, s.quads, s.depth.map_or(-1, |t| t.held.number as i64), s.clears != (None, None), w.x, w.y, w.width, w.height, w.min, w.max, r.x, r.y, r.width, r.height, s.raster.depth_test, s.raster.depth_write, s.raster.depth_compare, s.raster.stencil, d.pipeline.blending().replace('"', "'"))?;
                }
                Op::Run { made } if made != NONE => {
                    let r = &m.runs[made as usize];
                    let set = t.set(r.program, &m.sets[r.set as usize], whole(r.program));
                    let groups = match r.groups {
                        Groups::Count(n) => format!("{n:?}"),
                        Groups::Indirect(p, at) => format!("\"indirect {:#x}\"", p.from + at as usize),
                    };
                    writeln!(out, "{{{head},\"run\":{groups},\"compute\":{set}}}")?;
                }
                _ => writeln!(out, "{{{head},\"other\":\"{op:?}\"}}")?,
            }
        }
    }
    for ((at, size), offset) in &t.blobs {
        writeln!(out, "{{\"blob\":{at},\"size\":{size},\"offset\":{offset}}}")?;
    }
    out.flush()?;
    std::fs::write(to.with_extension("bin"), &t.bytes)
}
