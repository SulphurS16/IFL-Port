//! What is written down when the game stops by a fault: what happened, where in whose code, and the way there.

use crate::say;
use sys::fault::{Fault, Kind};

/// An address as a place: "game+0x…" as in the engine notes, else the file its code is from and how far into it.
pub fn place(a: u64) -> String {
    let base = host::base() as u64;
    if base != 0 && (base..base + host::program().size as u64 + (1 << 20)).contains(&a) {
        return format!("game+{:#x}", host::known(a as usize));
    }
    match sys::fault::file_of(a as usize) {
        Some((name, at)) => format!("{name}+{at:#x}"),
        None => format!("{a:#x}"),
    }
}
/// Places in anybody's code the calling thread's stack holds from `sp` on, innermost first: as good as the way there where the code
/// isn't the game's.
fn others(sp: u64, most: usize) -> Vec<String> {
    let (first, end) = (sp & !7, sys::thread::stack_end() as u64);
    (0..(end.saturating_sub(first) / 8).min(2000))
        // SAFETY: the calling thread's stack, up to its end.
        .map(|i| unsafe { ((first + i * 8) as *const u64).read_volatile() })
        .filter(|v| *v > 1 << 32)
        .filter_map(|v| sys::fault::file_of(v as usize))
        .take(most)
        .map(|(name, at)| format!("{name}+{at:#x}"))
        .collect()
}
/// Calls in one line: the game's as in the engine notes, others by the file they are in.
pub fn line(way: &[u64]) -> String {
    let (base, size) = (host::base() as u64, if host::base() != 0 { host::program().code.1 as u64 } else { 0 });
    way.iter().map(|a| if size != 0 && (base..base + size).contains(a) { format!("{:x}", host::known(*a as usize)) } else { place(*a) }).collect::<Vec<_>>().join(" ")
}
/// Where every thread of the program stands, a line each: for something that has stood still too long.
pub fn threads() {
    for (name, way) in sys::fault::ways(14) {
        crate::say!("  {}: {}", if name.is_empty() { "a thread without a name" } else { &name }, line(&way));
    }
}
/// The calls the calling thread's stack holds from `sp` on, innermost first: words that point behind a call in the game's code. (Some may be left from earlier.)
pub fn callers(sp: u64, most: usize) -> Vec<u64> {
    let Some(base) = (host::base() != 0).then(|| host::base() as u64) else { return Vec::new() };
    let code = host::program().code;
    let mut l = Vec::new();
    let (first, end) = (sp & !7, sys::thread::stack_end() as u64);
    for i in 0..(end.saturating_sub(first) / 8).min(1500) {
        // SAFETY: the calling thread's stack, up to its end.
        let v = unsafe { ((first + i * 8) as *const u64).read_volatile() };
        if v > base + 8 && v < base + code.1 as u64 {
            // SAFETY: the game's code.
            let b = unsafe { std::slice::from_raw_parts((v - 7) as *const u8, 7) };
            if b[2] == 0xE8 || b[5] == 0xFF || b[4] == 0xFF || b[1] == 0xFF || b[0] == 0xFF {
                l.push(host::known(v as usize) as u64);
                if l.len() == most {
                    break;
                }
            }
        }
    }
    l
}
pub fn fault(f: &Fault) {
    let what = match f.kind {
        Kind::Reading(a) => format!("read at {}", place(a)),
        Kind::Writing(a) => format!("wrote at {}", place(a)),
        Kind::Running(a) => format!("ran at {}", place(a)),
        Kind::Instruction => "came to an instruction that can't run".into(),
        Kind::Breakpoint => "came to code that isn't used any more".into(),
        Kind::Division => "divided by zero".into(),
        Kind::Stack => "ran out of stack".into(),
        Kind::Other(n) => format!("stopped ({n:#x})"),
    };
    say!("FAULT: the code at {} {what}", place(f.at));
    const NAMES: [&str; 16] = ["rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15"];
    for l in NAMES.iter().zip(&f.registers).collect::<Vec<_>>().chunks(4) {
        say!("  {}", l.iter().map(|(n, v)| format!("{n} {:<22}", place(**v))).collect::<String>().trim_end());
    }
    say!("  by way of: {}", line(&f.way));
    let l = callers(f.registers[4], 24);
    say!("  called from: {}", l.iter().map(|a| format!("{a:x}")).collect::<Vec<_>>().join(" "));
    say!("  on the stack: {}", others(f.registers[4], 60).join(" "));
    // (What the registers point at: for whoever looks for the cause of a rare one afterwards. In test runs alone.)
    if crate::window::TEST.load(std::sync::atomic::Ordering::Relaxed) {
        for (n, v) in NAMES.iter().zip(&f.registers) {
            let mut b = [0u8; 128];
            if *v > 1 << 16 && sys::memory::peek((*v & !7) as usize, &mut b) {
                let l: Vec<String> = b.chunks_exact(8).map(|w| format!("{:x}", u64::from_le_bytes(w.try_into().unwrap()))).collect();
                say!("  at {n}: {}", l.join(" "));
            }
        }
        let mut b = vec![0u8; 1024];
        if sys::memory::peek((f.registers[4] & !7) as usize, &mut b) {
            for (i, c) in b.chunks_exact(128).enumerate() {
                say!("  at rsp+{:#x}: {}", i * 128, c.chunks_exact(8).map(|w| format!("{:x}", u64::from_le_bytes(w.try_into().unwrap()))).collect::<Vec<_>>().join(" "));
            }
        }
    }
    crate::tell_the_player(config::exit::CRASH);
    crate::runs(false);
    std::process::exit(config::exit::CRASH as i32);
}
