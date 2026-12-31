//! The part for Linux and macOS.

use crate::fault::{Fault, Kind, TELL};
use crate::{Access, thread::Rank};
use std::ffi::c_void;

/// Whether a program with this number runs just now.
pub fn runs(process: u32) -> bool {
    // SAFETY: asks alone (no signal is sent).
    unsafe { libc::kill(process as i32, 0) == 0 }
}

fn protection(a: Access) -> i32 {
    match a {
        Access::None => libc::PROT_NONE,
        Access::Read => libc::PROT_READ,
        Access::Write => libc::PROT_READ | libc::PROT_WRITE,
        Access::Run => libc::PROT_READ | libc::PROT_EXEC,
    }
}
#[cfg(target_os = "linux")]
const NOTHING_IN_IT: i32 = libc::MAP_NORESERVE;
#[cfg(not(target_os = "linux"))]
const NOTHING_IN_IT: i32 = 0;

pub fn take(at: usize, size: usize) -> Option<usize> {
    // SAFETY: without MAP_FIXED nothing that is there already is touched.
    let p = unsafe { libc::mmap(at as *mut c_void, size, libc::PROT_NONE, libc::MAP_PRIVATE | libc::MAP_ANON | NOTHING_IN_IT, -1, 0) };
    if p == libc::MAP_FAILED {
        return None;
    }
    if at != 0 && p as usize != at {
        give_back(p as usize, size);
        return None;
    }
    Some(p as usize)
}
pub fn fill(at: usize, size: usize, access: Access) -> bool {
    set_access(at, size, access)
}
pub fn set_access(at: usize, size: usize, access: Access) -> bool {
    // SAFETY: the caller's own address space.
    unsafe { libc::mprotect(at as *mut c_void, size, protection(access)) == 0 }
}
pub fn forget(at: usize, size: usize) {
    // SAFETY: the caller's own memory, whose contents don't matter any more.
    unsafe { libc::madvise(at as *mut c_void, size, if cfg!(target_os = "linux") { libc::MADV_DONTNEED } else { libc::MADV_FREE }) };
}
pub fn empty(at: usize, size: usize) -> bool {
    // SAFETY: as above; a fresh mapping in its place, so that what was there is gone on every system.
    unsafe { libc::mmap(at as *mut c_void, size, libc::PROT_NONE, libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_FIXED | NOTHING_IN_IT, -1, 0) != libc::MAP_FAILED }
}
pub fn heap() -> Option<(usize, usize)> {
    None
}
pub fn used() -> Option<u64> {
    // (Linux tells it in pages: all of it, then what is there.)
    let there: u64 = std::fs::read_to_string("/proc/self/statm").ok()?.split_whitespace().nth(1)?.parse().ok()?;
    // SAFETY: asks alone.
    Some(there * unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64)
}
pub fn installed() -> u64 {
    // SAFETY: plain questions.
    let [pages, size] = unsafe { [libc::sysconf(libc::_SC_PHYS_PAGES), libc::sysconf(libc::_SC_PAGESIZE)] };
    pages.max(0) as u64 * size.max(0) as u64
}
pub fn free() -> u64 {
    // (macOS tells a share, in percent.)
    #[cfg(target_os = "macos")]
    {
        let (mut share, mut size) = (0i32, size_of::<i32>());
        // SAFETY: a number of the system's, as long as it says.
        let r = unsafe { libc::sysctlbyname(c"kern.memorystatus_level".as_ptr(), (&raw mut share).cast(), &mut size, std::ptr::null_mut(), 0) };
        if r == 0 { installed() / 100 * share.clamp(0, 100) as u64 } else { installed() / 2 }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let l = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
        l.lines().find_map(|l| l.strip_prefix("MemAvailable:")?.trim().strip_suffix("kB")?.trim().parse::<u64>().ok()).map_or(installed() / 2, |k| k << 10)
    }
}
/// The system as it calls itself.
pub fn system() -> String {
    let l = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let name = l.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).map(|n| n.trim_matches('"').to_string());
    name.unwrap_or_else(|| if cfg!(target_os = "macos") { "macOS".into() } else { std::env::consts::OS.into() })
}
pub fn console() {}
pub fn give_back(at: usize, size: usize) -> bool {
    // SAFETY: as above.
    unsafe { libc::munmap(at as *mut c_void, size) == 0 }
}
pub fn code_written(at: usize, size: usize) {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn sys_icache_invalidate(at: *mut c_void, size: usize);
        }
        // SAFETY: no effect but on what the processor remembers of the code.
        unsafe { sys_icache_invalidate(at as *mut c_void, size) };
    }
    // (x86 sees to it itself.)
    let _ = (at, size);
}
pub fn peek(at: usize, to: &mut [u8]) -> bool {
    // (One call where there is one for it; where it isn't allowed, in some closed-off surroundings, the way for every system.)
    #[cfg(target_os = "linux")]
    {
        let (here, there) = (libc::iovec { iov_base: to.as_mut_ptr().cast(), iov_len: to.len() }, libc::iovec { iov_base: at as *mut c_void, iov_len: to.len() });
        // SAFETY: the system itself looks whether it can be read; what it copies goes into `to`.
        let n = unsafe { libc::process_vm_readv(libc::getpid(), &here, 1, &there, 1, 0) };
        if n >= 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EFAULT) {
            return n == to.len() as isize;
        }
    }
    let mut p = [0; 2];
    // SAFETY: the system itself looks whether it can be read: what can't isn't written to the pipe.
    unsafe {
        if libc::pipe(p.as_mut_ptr()) != 0 {
            return false;
        }
        let ok = to.chunks_mut(4096).scan(at, |a, c| Some((std::mem::replace(a, *a + c.len()), c))).all(|(a, c)| {
            libc::write(p[1], a as *const c_void, c.len()) == c.len() as isize && libc::read(p[0], c.as_mut_ptr().cast(), c.len()) == c.len() as isize
        });
        libc::close(p[0]);
        libc::close(p[1]);
        ok
    }
}
/// (Linux tells it in /proc; elsewhere nothing is listed yet.)
pub fn writable() -> Vec<(usize, usize)> {
    let l = std::fs::read_to_string("/proc/self/maps").unwrap_or_default();
    l.lines()
        .filter_map(|line| {
            let mut w = line.split_whitespace();
            let (range, access) = (w.next()?, w.next()?);
            if !access.starts_with("rw") {
                return None;
            }
            let (a, b) = range.split_once('-')?;
            let (a, b) = (usize::from_str_radix(a, 16).ok()?, usize::from_str_radix(b, 16).ok()?);
            Some((a, b - a))
        })
        .collect()
}

pub fn start(name: &str, stack: usize, run: Box<dyn FnOnce() + Send>) -> std::io::Result<()> {
    std::thread::Builder::new().name(name.into()).stack_size(stack).spawn(run).map(drop)
}
pub fn set_rank(rank: Rank) {
    // Only "behind" can be had by any program; the others need rights or a service of the desktop's: with the Linux build.
    #[cfg(target_os = "linux")]
    // SAFETY: the calling thread's own.
    unsafe {
        let n = if rank == Rank::Behind { 5 } else { 0 };
        libc::setpriority(libc::PRIO_PROCESS, libc::gettid() as libc::id_t, n);
    }
    #[cfg(target_os = "macos")]
    // SAFETY: the calling thread's own.
    unsafe {
        let q = match rank {
            Rank::Behind => libc::qos_class_t::QOS_CLASS_UTILITY,
            Rank::Same => libc::qos_class_t::QOS_CLASS_USER_INITIATED,
            Rank::First | Rank::OnTime => libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE,
        };
        libc::pthread_set_qos_class_self_np(q, 0);
    }
}

pub fn leave(code: i32) -> ! {
    // SAFETY: ends this very program.
    unsafe { libc::_exit(code) }
}
pub fn stack_end() -> usize {
    #[cfg(target_os = "macos")]
    // SAFETY: the calling thread's own.
    return unsafe { libc::pthread_get_stackaddr_np(libc::pthread_self()) as usize };
    #[cfg(not(target_os = "macos"))]
    // SAFETY: as above, with places of ours.
    unsafe {
        let (mut a, mut at, mut size) = (std::mem::zeroed(), std::ptr::null_mut(), 0);
        if libc::pthread_getattr_np(libc::pthread_self(), &mut a) != 0 {
            return 0;
        }
        libc::pthread_attr_getstack(&a, &mut at, &mut size);
        libc::pthread_attr_destroy(&mut a);
        at as usize + size
    }
}

thread_local! {
    static WORD: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
/// Nothing on Linux uses `gs`: it can point at the word itself.
pub fn word_place() -> Option<u32> {
    cfg!(all(target_os = "linux", target_arch = "x86_64")).then_some(0)
}
pub fn set_word(v: usize) {
    WORD.set(v);
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    WORD.with(|w| {
        const ARCH_SET_GS: i32 = 0x1001;
        // SAFETY: the thread's own word, which lives as long as the thread.
        unsafe { libc::syscall(libc::SYS_arch_prctl, ARCH_SET_GS, w.as_ptr()) };
    });
}
pub fn word() -> usize {
    WORD.get()
}

/// (A signal comes to `told` wherever the fault was.)
pub fn follow_through(_from: usize, _to: usize) -> bool {
    false
}
pub fn ways(_most: usize) -> Vec<(String, Vec<u64>)> {
    Vec::new()
}
pub fn watch_faults() {
    for s in [libc::SIGSEGV, libc::SIGBUS, libc::SIGILL, libc::SIGFPE, libc::SIGTRAP] {
        // SAFETY: `told` only looks at what it is given. (On the thread's other stack where it has one.)
        unsafe {
            let mut a: libc::sigaction = std::mem::zeroed();
            a.sa_sigaction = told as *const () as usize;
            a.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK | libc::SA_RESETHAND;
            libc::sigaction(s, &a, std::ptr::null_mut());
        }
    }
}
extern "C" fn told(signal: i32, info: *mut libc::siginfo_t, context: *mut c_void) {
    // SAFETY: as the system gives it.
    let address = unsafe { (*info).si_addr() } as u64;
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    let (at, registers, write) = {
        // SAFETY: as the system gives it.
        let g = unsafe { &(*(context as *const libc::ucontext_t)).uc_mcontext.gregs };
        use libc::*;
        let l = [REG_RAX, REG_RCX, REG_RDX, REG_RBX, REG_RSP, REG_RBP, REG_RSI, REG_RDI, REG_R8, REG_R9, REG_R10, REG_R11, REG_R12, REG_R13, REG_R14, REG_R15];
        (g[REG_RIP as usize] as u64, l.map(|r| g[r as usize] as u64), g[REG_ERR as usize] & 2 != 0)
    };
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    let (at, registers, write) = {
        let _ = context;
        (0, [0; 16], false)
    };
    let kind = match signal {
        libc::SIGSEGV | libc::SIGBUS if address == at => Kind::Running(address),
        libc::SIGSEGV | libc::SIGBUS if write => Kind::Writing(address),
        libc::SIGSEGV | libc::SIGBUS => Kind::Reading(address),
        libc::SIGILL => Kind::Instruction,
        libc::SIGTRAP => Kind::Breakpoint,
        libc::SIGFPE => Kind::Division,
        n => Kind::Other(n as u32),
    };
    if let Some(tell) = TELL.get() {
        tell(&Fault { kind, at, registers, way: way_from(registers[5], 32) });
    }
}

pub fn file_of(address: usize) -> Option<(String, usize)> {
    // SAFETY: only asks.
    unsafe {
        let mut i: libc::Dl_info = std::mem::zeroed();
        if libc::dladdr(address as *const c_void, &mut i) == 0 || i.dli_fname.is_null() {
            return None;
        }
        let name = std::ffi::CStr::from_ptr(i.dli_fname).to_string_lossy().into_owned();
        Some((name.rsplit('/').next().unwrap_or("?").to_string(), address - i.dli_fbase as usize))
    }
}

pub fn way(most: usize) -> Vec<u64> {
    let f: u64;
    #[cfg(target_arch = "x86_64")]
    // SAFETY: reads a register.
    unsafe {
        std::arch::asm!("mov {}, rbp", out(reg) f, options(nomem, nostack, preserves_flags))
    };
    #[cfg(target_arch = "aarch64")]
    // SAFETY: as above.
    unsafe {
        std::arch::asm!("mov {}, x29", out(reg) f, options(nomem, nostack, preserves_flags))
    };
    way_from(f, most)
}
/// From frame to frame: each holds where the next lies, then where the call goes on.
fn way_from(mut frame: u64, most: usize) -> Vec<u64> {
    let end = stack_end() as u64;
    let low = &raw const end as u64;
    let mut l = Vec::new();
    while l.len() < most && frame & 7 == 0 && frame >= low && frame + 16 <= end {
        // SAFETY: two words of the calling thread's stack.
        let (next, back) = unsafe { ((frame as *const u64).read_volatile(), (frame as *const u64).add(1).read_volatile()) };
        if back == 0 {
            break;
        }
        l.push(back);
        if next <= frame {
            break;
        }
        frame = next;
    }
    l
}

pub fn each_use(_word: usize, _reads: bool, _tell: fn(u64, usize, &[u64])) {}
pub fn who_writes(_from: usize, _to: usize, _tell: fn(u64, u64, u64)) {}

pub fn library(file: &std::path::Path) -> Option<usize> {
    let name = std::ffi::CString::new(std::os::unix::ffi::OsStrExt::as_bytes(file.as_os_str())).ok()?;
    // SAFETY: a name with its end.
    let l = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    (!l.is_null()).then_some(l as usize)
}
pub fn library_place(l: usize, name: &std::ffi::CStr) -> Option<usize> {
    // SAFETY: a library that stays, a name with its end.
    let p = unsafe { libc::dlsym(l as *mut _, name.as_ptr()) };
    (!p.is_null()).then_some(p as usize)
}

pub fn worked_by_all() -> Option<std::time::Duration> {
    // (`cpu`, then hundredths of a second: at work for programs, for polite ones, for the system, idle, waiting for a disk, interrupts of both kinds, ...)
    let l = std::fs::read_to_string("/proc/stat").ok()?;
    let n: Vec<u64> = l.lines().next()?.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
    (n.len() >= 5).then(|| std::time::Duration::from_millis((n.iter().take(8).sum::<u64>() - n[3] - n[4]) * 10))
}
pub fn worked() -> Option<std::time::Duration> {
    // SAFETY: plain numbers in and out.
    unsafe {
        let mut t: libc::timespec = std::mem::zeroed();
        (libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut t) == 0).then(|| std::time::Duration::new(t.tv_sec as u64, t.tv_nsec as u32))
    }
}

// --- The steady clock -----------------------------------------------------------------------------------------------------

/// (These systems wake whoever waits when it is due.)
pub fn exact() -> bool {
    true
}
pub fn ticks() -> u64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: a place of ours.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC_RAW, &mut t) };
    t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
}
pub fn of_this_thread() -> Option<f64> {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: the system fills it.
    (unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) } == 0).then_some(t.tv_sec as f64 + t.tv_nsec as f64 / 1e9)
}
pub fn per_second() -> u64 {
    1_000_000_000
}
pub fn clock() -> crate::time::Clock {
    crate::time::Clock::MonotonicRaw
}

/// Seconds since 1970 by the clock on the wall here.
pub fn on_the_wall(seconds: u64) -> Option<[u32; 5]> {
    let t = seconds as libc::time_t;
    // SAFETY: a plain record, filled by the system.
    unsafe {
        let mut m: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut m).is_null() {
            return None;
        }
        Some([m.tm_year + 1900, m.tm_mon + 1, m.tm_mday, m.tm_hour, m.tm_min].map(|n| n as u32))
    }
}

/// The desktops of Linux list the programs that have a file in this folder; macOS has its own way, a program that is a folder.
pub fn shortcuts(w: crate::shortcut::Where) -> Option<std::path::PathBuf> {
    if cfg!(target_os = "macos") || w == crate::shortcut::Where::Desktop {
        return None;
    }
    let var = |n: &str| std::env::var_os(n).filter(|v| !v.is_empty()).map(std::path::PathBuf::from);
    var("XDG_DATA_HOME").or_else(|| var("HOME").map(|h| h.join(".local/share"))).map(|d| d.join("applications"))
}
pub fn shortcut(at: &std::path::Path, name: &str, program: &std::path::Path, icon: Option<&std::path::Path>) -> Result<(), String> {
    let folder = program.parent().unwrap_or(std::path::Path::new("/"));
    let icon = icon.map_or(String::new(), |i| format!("Icon={}\n", i.display()));
    let text = format!("[Desktop Entry]\nType=Application\nName={name}\nExec=\"{}\"\nPath={}\n{icon}Categories=Game;\nTerminal=false\n", program.display(), folder.display());
    std::fs::write(at, text).map_err(|e| e.to_string())
}

/// (No words of the system's own that a program could have without a toolkit: whoever writes brings a font.)
pub struct Words;
impl Words {
    pub fn new() -> Option<Words> {
        None
    }
    pub fn width(&self, _: &str, _: f32, _: bool) -> f32 {
        0.0
    }
    #[allow(clippy::too_many_arguments)]
    pub fn write(&self, _: &mut [u8], _: [u32; 2], _: &str, _: [f32; 2], _: f32, _: bool, _: [f32; 4], _: [f32; 4]) {}
}
