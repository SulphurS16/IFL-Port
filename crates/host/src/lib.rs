//! Puts a PS4 program's code into memory so that it runs as it is: checked, at a place of its own, with its thread data where this
//! system has it, and with functions of ours in place of the system's and of some of its own. Which those are stands in tables; all
//! that writes x86 code is in `x86` (a translator for other processors can read the same tables).
//!
//! Nothing here knows a certain game.

#[cfg(target_arch = "x86_64")]
pub mod kin;
mod table;
#[cfg(target_arch = "x86_64")]
pub mod x86;

pub use table::{Call, Frames, Register, Replace, Since, Swap, Watched};

use sce_elf::{Module, reloc};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use sys::{Access, memory};

/// A program this port knows, to the byte.
pub struct Known {
    /// `Module::identity`: SHA-256 over what it loads, whatever its file is wrapped in.
    pub identity: &'static str,
    /// Places where it reads its thread's data, all `mov <register>, fs:[0]`.
    pub thread_reads: usize,
    /// Functions with instructions only AMD's processors have (SSE4a): where from, where to.
    pub sse4a: &'static [(u32, u32)],
    /// For programs that are almost this one, built for another region say: where everything lies in this one (`kin`). Empty: another program is taken where all lies in it as in this one
    /// (`lies_alike`).
    pub kin: &'static [u8],
}

/// A function or a value of the system's that the program asks for, and ours.
#[derive(Clone, Copy)]
pub struct Import {
    pub name: &'static str,
    pub ours: usize,
}

pub struct Program {
    pub base: usize,
    /// Its own memory, from `base` on.
    pub size: usize,
    /// Its code, as offsets.
    pub code: (usize, usize),
    pub entry: usize,
    thread_data: Vec<u8>,
    thread_size: usize,
    /// What it asks for and nobody has (a call ends the program with a report).
    pub missing: Vec<String>,
}

static BASE: AtomicUsize = AtomicUsize::new(0);
/// The program isn't the known one, and parts of it lie elsewhere.
static MOVED: AtomicBool = AtomicBool::new(false);
#[cfg(target_arch = "x86_64")]
static MOVES: OnceLock<kin::Moves> = OnceLock::new();
/// The program isn't the known one, but all lies in it where it does there.
static ALIKE: AtomicBool = AtomicBool::new(false);
/// Whether the functions the port stands for lie in this program where they do in the known one. Seven in ten of them begin as compilers begin a function that calls others (`push rbp`, `mov rbp, rsp`);
/// where anything before one of them is a byte longer or shorter, one in fifty does by chance. So nothing of the game has to be known here to tell. (Those at the end count by themselves: a
/// change right before them would hardly show among all.)
fn lies_alike(image: &[u8], table: &[Replace]) -> bool {
    let mut l: Vec<usize> = table.iter().map(|r| r.at as usize).collect();
    l.sort_unstable();
    l.dedup();
    let begin = |l: &[usize]| l.iter().filter(|&&a| image.get(a..a + 4) == Some(&[0x55, 0x48, 0x89, 0xe5])).count();
    let last = &l[l.len().saturating_sub(16)..];
    l.len() >= 100 && begin(&l) * 100 >= l.len() * 62 && begin(last) * 2 >= last.len()
}
static PROGRAM: OnceLock<Program> = OnceLock::new();

/// Where the program lies (0 before it is loaded).
#[inline]
pub fn base() -> usize {
    BASE.load(Relaxed)
}
/// The address of something of the program's, by its offset in the known program.
#[inline]
pub fn at(offset: u32) -> usize {
    if MOVED.load(Relaxed) {
        return base() + moved(offset, true) as usize;
    }
    base() + offset as usize
}
/// The other way round: the offset an address has in the known program (whatever comes out where it lies outside).
#[inline]
pub fn known(address: usize) -> usize {
    let offset = address.wrapping_sub(base());
    if MOVED.load(Relaxed) && offset < 1 << 31 {
        return moved(offset as u32, false) as usize;
    }
    offset
}
#[cold]
fn moved(offset: u32, to: bool) -> u32 {
    #[cfg(target_arch = "x86_64")]
    if let Some(m) = MOVES.get() {
        return if to { m.to(offset) } else { m.back(offset) };
    }
    let _ = to;
    offset
}
/// For the log, where the program isn't the known one: how it lies against that.
pub fn kinship() -> Option<String> {
    if ALIKE.load(Relaxed) {
        return Some("another program, in which all lies where it does there".into());
    }
    #[cfg(target_arch = "x86_64")]
    return MOVES.get().map(kin::Moves::told);
    #[cfg(not(target_arch = "x86_64"))]
    None
}
pub fn program() -> &'static Program {
    PROGRAM.get().expect("no program loaded")
}
pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// What may go wrong, in words a player can do something with.
#[derive(Debug)]
pub enum Error {
    /// Not a program file that can be read: still encrypted, or damaged.
    Unreadable(String),
    /// A program, but not one this port knows; its checksum.
    Unknown(String),
    /// Should not happen with the right file.
    Broken(String),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Unreadable(e) => write!(f, "the program file can't be read: {e}"),
            Error::Unknown(h) => write!(f, "this is not the version of the program the port is made for (its checksum: {h})"),
            Error::Broken(e) => write!(f, "{e}"),
        }
    }
}
impl std::error::Error for Error {}
type Result<T> = std::result::Result<T, Error>;
fn broken<T>(e: impl Into<String>) -> Result<T> {
    Err(Error::Broken(e.into()))
}

/// Room behind the program, within reach of its jumps, for what `x86` writes.
const NEAR: usize = 1 << 20;

/// Loads the program: checks it, places it at the first of `places` that is free, gives it `imports` and puts `table` in, and `calls`:
/// single calls that go to ours; `sinces`: ticks that become the time as it was.
/// `missing` is called with the name of a function nobody has, should the program call it. An object nobody has is an error at once: the
/// program would read whatever stands in its place, and nothing would say so.
pub fn load(file: Vec<u8>, known: &Known, places: &[usize], imports: &[Import], table: &[Replace], calls: &[Call], swaps: &[Swap], sinces: &[Since], missing: fn(&str) -> !) -> Result<&'static Program> {
    let m = Module::parse(file).map_err(|e| Error::Unreadable(e.0))?;
    let sum = m.identity().ok_or_else(|| Error::Unreadable("a part of it is missing".into()))?;
    let other = sum != known.identity;
    let dynamic = m.dynamic().map_err(|e| Error::Broken(e.0))?;
    let size = m.image_span(memory::PAGE as u64) as usize;
    let Some(base) = places.iter().find_map(|p| memory::take(*p, size + NEAR)) else { return broken("no room for the program in memory") };
    if !memory::fill(base, size + NEAR, Access::Write) {
        return broken("not enough memory for the program");
    }
    // SAFETY: taken and filled just now, and nobody else knows of it.
    let (image, near) = unsafe { std::slice::from_raw_parts_mut(base as *mut u8, size + NEAR) }.split_at_mut(size);

    let (mut code, mut thread_data, mut thread_size) = ((0, 0), Vec::new(), 0);
    for (i, p) in m.phdrs.iter().enumerate() {
        let at = p.p_vaddr as usize;
        match p.p_type {
            sce_elf::PT_LOAD | sce_elf::PT_SCE_RELRO => {
                let Some(d) = m.segment_data(i) else { return Err(Error::Unreadable("a part of it is missing".into())) };
                image[at..at + d.len()].copy_from_slice(d);
                if p.p_flags & sce_elf::PF_X != 0 {
                    code = (at, at + p.p_memsz as usize);
                }
            }
            sce_elf::PT_TLS => {
                thread_data = m.segment_data(i).unwrap_or_default().to_vec();
                thread_size = sce_elf::align_up(p.p_memsz, p.p_align.max(16)) as usize;
            }
            _ => {}
        }
    }

    // Another one than the known: whether all that the port takes hold of is in it, and where.
    let alike = other && known.kin.is_empty();
    if alike && !lies_alike(image, table) {
        return Err(Error::Unknown(sum));
    }
    ALIKE.store(alike, SeqCst);
    let other = other && !alike;
    #[cfg(target_arch = "x86_64")]
    if other {
        let m = kin::Kin(known.kin).find(image, code).map_err(|e| Error::Unknown(format!("{sum}; {e}")))?;
        // (A function that was changed isn't what ours were written for.)
        let taken = table.iter().map(|r| (r.at, r.name)).chain(calls.iter().map(|c| (c.at, "a call"))).chain(swaps.iter().map(|s| (s.at, "a swap"))).chain(sinces.iter().map(|s| (s.at, "ticks"))).chain(known.sse4a.iter().map(|s| (s.0, "an instruction of the console's")));
        if let Some((at, name)) = taken.filter(|t| !m.sure(t.0)).next() {
            return Err(Error::Unknown(format!("{sum}; {name} ({at:#x}) is another function in it")));
        }
        let _ = MOVES.set(m);
        MOVED.store(true, SeqCst);
    }
    #[cfg(not(target_arch = "x86_64"))]
    if other {
        return Err(Error::Unknown(sum));
    }
    let there = |at: u32| if other { moved(at, true) } else { at };

    // What it asks for.
    let ours: HashMap<String, &Import> = imports.iter().map(|i| (sce_elf::nid::nid_for_name(i.name), i)).collect();
    let mut x = Writer::new(base, image, near);
    let (mut values, mut nobody, mut no_object) = (HashMap::new(), Vec::new(), Vec::new());
    for r in dynamic.relas.iter().chain(&dynamic.plt_relas) {
        let value = match r.r_type() {
            reloc::NONE => continue,
            reloc::RELATIVE => base as u64 + r.addend as u64,
            reloc::R64 | reloc::GLOB_DAT | reloc::JUMP_SLOT => {
                let v = match values.get(&r.sym()) {
                    Some(v) => *v,
                    None => {
                        let Some(s) = dynamic.symbols.get(r.sym()) else { return broken("it asks for something without a name") };
                        let v = if s.is_defined() {
                            base as u64 + s.value
                        } else {
                            let parts = sce_elf::nid::split_symbol(&s.name);
                            let nid = parts.map_or(s.name.as_str(), |n| n.0);
                            match ours.get(nid) {
                                Some(i) if s.sym_type() == sce_elf::STT_FUNC => x.hop(i.ours as usize, true)? as u64,
                                Some(i) => i.ours as u64,
                                None => {
                                    let lib = parts.and_then(|n| dynamic.import_lib_by_id(n.1)).map_or("?", |l| l.name.as_str());
                                    let name = format!("{nid} of {lib}");
                                    if s.sym_type() == sce_elf::STT_OBJECT {
                                        no_object.push(name);
                                        0
                                    } else {
                                        nobody.push(name);
                                        x.nobody(nobody.len() - 1, called_nobody as *const () as usize)? as u64
                                    }
                                }
                            }
                        };
                        values.insert(r.sym(), v);
                        v
                    }
                };
                if r.r_type() == reloc::R64 { v.wrapping_add(r.addend as u64) } else { v }
            }
            t => return broken(format!("a kind of reference nobody knows ({t})")),
        };
        let o = r.offset as usize;
        x.image[o..o + 8].copy_from_slice(&value.to_le_bytes());
    }

    if !no_object.is_empty() {
        return broken(format!("it reads objects of its system's that nobody has: {}", no_object.join(", ")));
    }
    x.thread_reads(code, (!other).then_some(known.thread_reads))?;
    x.sse4a(&known.sse4a.iter().map(|(from, to)| (there(*from), there(*from) + (to - from))).collect::<Vec<_>>())?;
    for r in table {
        x.replace(&Replace { at: there(r.at), ..*r })?;
    }
    for c in calls {
        x.redirect(&Call { at: there(c.at), from: there(c.from), ..*c })?;
    }
    for s in swaps {
        // (Distances to other places are among those bytes: where they moved, the function's print has said that it is the right one.)
        x.swap(&Swap { at: there(s.at), sha256: if other { "" } else { s.sha256 }, ..*s })?;
    }
    for s in sinces {
        x.since(&Since { at: there(s.at), ..*s })?;
    }

    for p in &m.phdrs {
        let access = match p.p_type {
            sce_elf::PT_LOAD if p.p_flags & sce_elf::PF_X != 0 => Access::Run,
            sce_elf::PT_SCE_RELRO => Access::Read,
            _ => continue,
        };
        if !memory::set_access(base + p.p_vaddr as usize, p.p_memsz as usize, access) {
            return broken("the program's memory can't be protected");
        }
    }
    if !memory::set_access(base + size, NEAR, Access::Run) {
        return broken("the program's memory can't be protected");
    }
    memory::code_written(base, size + NEAR);
    sys::fault::code(base as u64, (base + size + NEAR) as u64);
    MISSING.set(missing).ok();
    BASE.store(base, SeqCst);
    let p = Program { base, size, code, entry: m.ehdr.e_entry as usize, thread_data, thread_size, missing: nobody };
    if PROGRAM.set(p).is_err() {
        return broken("a program is loaded already");
    }
    Ok(program())
}

/// Behind a function of the game's on a thread that goes on with work of ours: the upper halves of the wide registers are emptied (`Writer::hop` says why).
pub fn rest_wide() {
    #[cfg(target_arch = "x86_64")]
    {
        #[target_feature(enable = "avx")]
        fn empty() {
            std::arch::x86_64::_mm256_zeroupper()
        }
        // SAFETY: the program that was loaded needs AVX itself.
        unsafe { empty() }
    }
}

static MISSING: OnceLock<fn(&str) -> !> = OnceLock::new();
/// How many functions of the program go without the instructions only AMD's processors have: none on those, unless a test asks for it.
pub static WITHOUT_SSE4A: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
for_game! {
    fn called_nobody(i: u32) {
        MISSING.get().expect("set before the program runs")(&program().missing[i as usize])
    }
}

/// Sets the calling thread's arithmetic as each of the console's threads begins with it: numbers too small to be held exactly count as
/// zero, going in as well as coming out. The program relies on it: what it would divide by such a number it takes for nothing instead,
/// and where they were kept, its physics came to infinite places. (Systems on PCs begin with both switched off.)
pub fn console_arithmetic() {
    #[cfg(target_arch = "x86_64")]
    {
        // To the nearest, no exceptions, 0x8000: results, 0x40: what goes in. The old unit: 64 bits.
        let (modes, old): (u32, u16) = (0x9FC0, 0x037F);
        // SAFETY: sets the modes of this thread's arithmetic.
        unsafe { std::arch::asm!("ldmxcsr [{}]", "fldcw [{}]", in(reg) &modes, in(reg) &old, options(nostack, readonly)) };
    }
    #[cfg(target_arch = "aarch64")]
    {
        // Bit 24 does both.
        // SAFETY: as above.
        unsafe { std::arch::asm!("mrs {0}, fpcr", "orr {0}, {0}, #0x1000000", "msr fpcr, {0}", out(reg) _, options(nostack, nomem)) };
    }
}

/// Gives the calling thread the data the program's code expects each thread to have. (Given back when the thread ends.)
pub fn enter_thread() {
    console_arithmetic();
    thread_local!(static DATA: RefCell<Vec<u128>> = const { RefCell::new(Vec::new()) });
    let p = program();
    DATA.with(|d| {
        let mut d = d.borrow_mut();
        if d.is_empty() {
            // Its variables lie below the place its own system points at; there stands that place itself.
            let n = p.thread_size / 16;
            *d = vec![0; n + 16];
            let start = d.as_mut_ptr() as *mut u8;
            // SAFETY: within the block just made.
            unsafe {
                std::ptr::copy_nonoverlapping(p.thread_data.as_ptr(), start, p.thread_data.len());
                let word = start.add(n * 16) as usize;
                (word as *mut usize).write(word);
                sys::thread::set_word(word);
            }
        }
    });
}
/// Whether the calling thread has been given its data.
pub fn is_games_thread() -> bool {
    sys::thread::word() != 0
}

#[cfg(target_arch = "x86_64")]
use x86::Writer;
/// Other processors: the program's code has to be translated first (the last step of the plan).
#[cfg(not(target_arch = "x86_64"))]
struct Writer<'a> {
    image: &'a mut [u8],
}
#[cfg(not(target_arch = "x86_64"))]
impl<'a> Writer<'a> {
    fn new(_: usize, image: &'a mut [u8], _: &'a mut [u8]) -> Writer<'a> {
        Writer { image }
    }
    fn hop(&mut self, to: usize, _: bool) -> Result<usize> {
        Ok(to)
    }
    fn nobody(&mut self, _: usize, _: usize) -> Result<usize> {
        Ok(0)
    }
    fn thread_reads(&mut self, _: (usize, usize), _: Option<usize>) -> Result<()> {
        broken("the program's code isn't translated for this processor yet")
    }
    fn sse4a(&mut self, _: &[(u32, u32)]) -> Result<()> {
        Ok(())
    }
    fn replace(&mut self, _: &Replace) -> Result<()> {
        Ok(())
    }
    fn redirect(&mut self, _: &Call) -> Result<()> {
        Ok(())
    }
    fn swap(&mut self, _: &Swap) -> Result<()> {
        Ok(())
    }
    fn since(&mut self, _: &Since) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_program_that_lies_otherwise_is_told() {
        // Functions of nobody's, seven in ten with the usual beginning.
        let mut image = vec![0u8; 400 * 64];
        let table: Vec<super::Replace> = (0..400u32).map(|i| super::Replace { at: i * 64, name: "one", ours: 0, own: None }).collect();
        for r in table.iter().filter(|r| r.at / 64 % 10 < 7) {
            image[r.at as usize..][..4].copy_from_slice(&[0x55, 0x48, 0x89, 0xe5]);
        }
        assert!(super::lies_alike(&image, &table));
        // Something longer by eight bytes, early, in the middle and right before the last ones.
        for from in [640, 12_800, 390 * 64] {
            let mut other = image.clone();
            other.splice(from..from, [0x90; 8]);
            assert!(!super::lies_alike(&other, &table), "{from}");
        }
    }
    /// A number below 1.2e-38 counts as zero, whether it comes out of a calculation or goes into one.
    #[test]
    fn tiny_numbers_count_as_zero() {
        std::thread::spawn(|| {
            let (small, tiny, large) = std::hint::black_box((1e-30f32, f32::from_bits(1000), 1e30f32));
            assert!(std::hint::black_box(small * 1e-10) != 0.0 && std::hint::black_box(tiny * large) != 0.0);
            super::console_arithmetic();
            assert_eq!(std::hint::black_box(std::hint::black_box(small) * std::hint::black_box(1e-10)), 0.0);
            assert_eq!(std::hint::black_box(std::hint::black_box(tiny) * std::hint::black_box(large)), 0.0);
        })
        .join()
        .unwrap();
    }
}
