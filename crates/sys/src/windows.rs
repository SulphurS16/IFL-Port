//! Windows' part.

use crate::fault::{CODE, Fault, Kind, TELL};
use crate::{Access, thread::Rank};
use std::ffi::c_void;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Diagnostics::Debug::*;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::Threading::*;

fn protection(a: Access) -> u32 {
    match a {
        Access::None => PAGE_NOACCESS,
        Access::Read => PAGE_READONLY,
        Access::Write => PAGE_READWRITE,
        Access::Run => PAGE_EXECUTE_READ,
    }
}
pub fn take(at: usize, size: usize) -> Option<usize> {
    // SAFETY: only address space that is free is taken.
    let p = unsafe { VirtualAlloc(at as *const c_void, size, MEM_RESERVE, PAGE_NOACCESS) } as usize;
    if p == 0 {
        return None;
    }
    if at != 0 && p != at {
        give_back(p, size);
        return None;
    }
    Some(p)
}
pub fn fill(at: usize, size: usize, access: Access) -> bool {
    // SAFETY: the caller's own address space.
    unsafe { !VirtualAlloc(at as *const c_void, size, MEM_COMMIT, protection(access)).is_null() }
}
pub fn set_access(at: usize, size: usize, access: Access) -> bool {
    let mut old = 0;
    // SAFETY: as above.
    unsafe { VirtualProtect(at as *const c_void, size, protection(access), &mut old) != 0 }
}
pub fn forget(at: usize, size: usize) {
    // SAFETY: the caller's own memory, whose contents don't matter any more.
    unsafe { DiscardVirtualMemory(at as *mut c_void, size) };
}
pub fn empty(at: usize, size: usize) -> bool {
    // SAFETY: as above.
    unsafe { VirtualFree(at as *mut c_void, size, MEM_DECOMMIT) != 0 }
}
pub fn heap() -> Option<(usize, usize)> {
    // SAFETY: asks alone; the structure is the function's own, its length in it.
    unsafe {
        let mut s: HEAP_SUMMARY = std::mem::zeroed();
        s.cb = size_of::<HEAP_SUMMARY>() as u32;
        (HeapSummary(GetProcessHeap(), 0, &mut s) != 0).then_some((s.cbAllocated, s.cbCommitted))
    }
}
pub fn used() -> Option<u64> {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    // SAFETY: this program's own numbers, into a structure of the function's.
    unsafe {
        let mut c: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        c.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        (K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) != 0).then_some(c.WorkingSetSize as u64)
    }
}
pub fn installed() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: filled by the system, which goes by the length in it.
    unsafe {
        let mut m: MEMORYSTATUSEX = std::mem::zeroed();
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut m) != 0 { m.ullTotalPhys } else { 0 }
    }
}
pub fn free() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: as above.
    unsafe {
        let mut m: MEMORYSTATUSEX = std::mem::zeroed();
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut m) != 0 { m.ullAvailPhys } else { 0 }
    }
}
/// "Windows 10.0.26300", as it calls itself.
pub fn system() -> String {
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
    // SAFETY: as the system's headers declare it; filled by the system.
    unsafe {
        let mut v: OSVERSIONINFOW = std::mem::zeroed();
        v.dwOSVersionInfoSize = size_of::<OSVERSIONINFOW>() as u32;
        if windows_sys::Wdk::System::SystemServices::RtlGetVersion(&mut v) != 0 {
            return "Windows".into();
        }
        format!("Windows {}.{}.{}", v.dwMajorVersion, v.dwMinorVersion, v.dwBuildNumber)
    }
}
pub fn console() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE};
    // SAFETY: plain calls; without a console they do nothing.
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        if h.is_null() || h == INVALID_HANDLE_VALUE {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}
pub fn give_back(at: usize, _size: usize) -> bool {
    // SAFETY: as above.
    unsafe { VirtualFree(at as *mut c_void, 0, MEM_RELEASE) != 0 }
}
pub fn code_written(at: usize, size: usize) {
    // SAFETY: no effect but on what the processor remembers of the code.
    unsafe { FlushInstructionCache(GetCurrentProcess(), at as *const c_void, size) };
}
pub fn peek(at: usize, to: &mut [u8]) -> bool {
    let mut n = 0;
    // SAFETY: the system itself looks whether it can be read.
    unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const c_void, to.as_mut_ptr().cast(), to.len(), &mut n) != 0 && n == to.len() }
}
pub fn writable() -> Vec<(usize, usize)> {
    let (mut out, mut a) = (Vec::new(), 0x10000usize);
    while a < 0x7fff_ffff_0000 {
        let mut i: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: only asks about the address.
        if unsafe { VirtualQuery(a as *const c_void, &mut i, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
            break;
        }
        let (start, size) = (i.BaseAddress as usize, i.RegionSize);
        if i.State == MEM_COMMIT && i.Protect == PAGE_READWRITE {
            out.push((start, size));
        }
        a = (start + size).max(a + 0x1000);
    }
    out
}

pub fn start(name: &str, stack: usize, run: Box<dyn FnOnce() + Send>) -> std::io::Result<()> {
    unsafe extern "system" fn first(p: *mut c_void) -> u32 {
        // SAFETY: made below, for this thread alone.
        let run = unsafe { Box::from_raw(p as *mut Box<dyn FnOnce() + Send>) };
        run();
        0
    }
    let p = Box::into_raw(Box::new(run)) as *mut c_void;
    // (Without STACK_SIZE_PARAM_IS_A_RESERVATION the size is what is filled from the start: nothing to grow, nothing to ask.)
    // SAFETY: `first` takes what `p` points to.
    let h = unsafe { CreateThread(std::ptr::null(), (stack + 0xFFFF) & !0xFFFF, Some(first), p, 0, std::ptr::null_mut()) };
    if h.is_null() {
        let e = std::io::Error::last_os_error();
        // SAFETY: no thread took it.
        drop(unsafe { Box::from_raw(p as *mut Box<dyn FnOnce() + Send>) });
        return Err(e);
    }
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: the handle of the thread just made.
    unsafe {
        SetThreadDescription(h, name.as_ptr());
        CloseHandle(h);
    }
    Ok(())
}
pub fn set_rank(rank: Rank) {
    let p = match rank {
        Rank::Behind => THREAD_PRIORITY_BELOW_NORMAL,
        Rank::Same => THREAD_PRIORITY_NORMAL,
        Rank::First => THREAD_PRIORITY_ABOVE_NORMAL,
        Rank::OnTime => THREAD_PRIORITY_TIME_CRITICAL,
    };
    // SAFETY: the calling thread's own.
    unsafe { SetThreadPriority(GetCurrentThread(), p) };
}

pub fn leave(code: i32) -> ! {
    // SAFETY: this very program.
    unsafe { TerminateProcess(GetCurrentProcess(), code as u32) };
    std::process::abort()
}
pub fn stack_end() -> usize {
    let (mut low, mut high) = (0, 0);
    // SAFETY: two places of ours.
    unsafe { GetCurrentThreadStackLimits(&mut low, &mut high) };
    high
}

/// One of the 64 slots that lie in the thread's own block, where `gs` points.
fn slot() -> u32 {
    static SLOT: OnceLock<u32> = OnceLock::new();
    *SLOT.get_or_init(|| {
        // SAFETY: a slot of our own.
        let s = unsafe { TlsAlloc() };
        assert!(s < 64, "no free slot for the game threads' word ({s})");
        s
    })
}
pub fn word_place() -> Option<u32> {
    cfg!(target_arch = "x86_64").then(|| 0x1480 + slot() * 8)
}
pub fn set_word(v: usize) {
    // SAFETY: our own slot.
    unsafe { TlsSetValue(slot(), v as *const c_void) };
}
pub fn word() -> usize {
    // SAFETY: our own slot.
    unsafe { TlsGetValue(slot()) as usize }
}

/// Whether a program with this number runs just now.
pub fn runs(process: u32) -> bool {
    // SAFETY: a question about a program, its handle closed.
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        if p.is_null() {
            return false;
        }
        let mut code = 0;
        let there = GetExitCodeProcess(p, &mut code) != 0 && code == STILL_ACTIVE as u32;
        CloseHandle(p);
        there
    }
}

pub fn events(list: &str, which: &str, most: usize) -> Vec<String> {
    use windows_sys::Win32::System::EventLog::{EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath, EvtQueryReverseDirection, EvtRender, EvtRenderEventXml};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (list, which, mut out) = (wide(list), wide(which), Vec::new());
    // SAFETY: the system's own calls with buffers of the sizes told; every handle is closed.
    unsafe {
        let q = EvtQuery(0, list.as_ptr(), which.as_ptr(), EvtQueryChannelPath | EvtQueryReverseDirection);
        if q == 0 {
            return out;
        }
        let (mut e, mut n) = (0, 0);
        while out.len() < most && EvtNext(q, 1, &mut e, 1000, 0, &mut n) != 0 {
            let (mut used, mut parts) = (0, 0);
            EvtRender(0, e, EvtRenderEventXml, 0, std::ptr::null_mut(), &mut used, &mut parts);
            let mut b = vec![0u16; used as usize / 2 + 1];
            if used > 0 && EvtRender(0, e, EvtRenderEventXml, 2 * b.len() as u32, b.as_mut_ptr().cast(), &mut used, &mut parts) != 0 {
                out.push(String::from_utf16_lossy(&b).trim_end_matches('\0').to_string());
            }
            EvtClose(e);
        }
        EvtClose(q);
    }
    out
}

/// Every thread keeps so much of its stack back for the report of having used it up. Without it that runs on the page Windows leaves, faults there, and the program is gone without a word: so a player's session of the
/// other ports of the author's ended, whatever its cause was. The threads the graphics driver starts are among them. (After that port, ee2faa7f.)
const ROOM_FOR_THE_REPORT: u32 = 64 << 10;
/// Windows calls this at the start of each thread, on it.
#[cfg(target_env = "msvc")]
#[used]
#[unsafe(link_section = ".CRT$XLD")]
static AT_A_THREADS_START: unsafe extern "system" fn(*mut c_void, u32, *mut c_void) = {
    unsafe extern "system" fn begins(_: *mut c_void, why: u32, _: *mut c_void) {
        const THREAD: u32 = 2;
        if why == THREAD {
            keep_room();
        }
    }
    begins
};
/// (Not on small stacks: they were made for little, and have no use for it.)
fn keep_room() {
    let (mut low, mut high, mut room) = (0, 0, ROOM_FOR_THE_REPORT);
    // SAFETY: this thread's own stack.
    unsafe {
        GetCurrentThreadStackLimits(&mut low, &mut high);
        if high - low >= 8 * ROOM_FOR_THE_REPORT as usize {
            SetThreadStackGuarantee(&mut room);
        }
    }
}

pub fn watch_faults() {
    // (Named here, or the linker leaves it out.)
    #[cfg(target_env = "msvc")]
    // SAFETY: a place of ours.
    std::hint::black_box(unsafe { std::ptr::read_volatile(&raw const AT_A_THREADS_START) });
    keep_room();
    // SAFETY: both only look at what they are given.
    unsafe {
        AddVectoredExceptionHandler(1, Some(at_once));
        SetUnhandledExceptionFilter(Some(nobody_else));
    }
}
/// Every fault comes here first: those in the game's code are told now. (Windows would look for the caller's way to deal with it,
/// and the game's functions have none it knows.)
unsafe extern "system" fn at_once(p: *mut EXCEPTION_POINTERS) -> i32 {
    if word_written(p) || written(p) {
        return -1; // (go on)
    }
    // SAFETY: as the system gives it.
    let r = unsafe { &*(*p).ExceptionRecord };
    let at = r.ExceptionAddress as u64;
    let ours = CODE.get().is_some_and(|(lo, hi)| (*lo..*hi).contains(&at));
    // (Nobody's code lies in the lowest megabyte: a call through a pointer that was never set.)
    // (What breaks the process's own heap never comes back; neither does code of the system's that stops itself.)
    let broken = r.ExceptionCode as u32 == 0xC000_0374 || r.ExceptionCode as u32 == 0xC000_0409;
    // (The port's own code and what copies memory for it never wait for a fault either. The driver's does, and deals with it.)
    let port = || file_of(at as usize).is_some_and(|f| f.0.ends_with(".exe") || f.0.starts_with("VCRUNTIME"));
    if r.ExceptionCode as u32 & 0xC000_0000 == 0xC000_0000 && (ours || at < 0x10_0000 || port()) || r.ExceptionCode == EXCEPTION_BREAKPOINT || r.ExceptionCode == EXCEPTION_STACK_OVERFLOW || broken {
        told(p);
    }
    EXCEPTION_CONTINUE_SEARCH
}
/// Tells the system how the stack goes on through code it knows nothing of: every function there keeps its caller's frame in rbp, as the console's compiler makes them. When something faults in
/// a library that code called (the graphics driver, the C library), the system looks for whoever handles it up the stack. It found no way past the game's code, and ended the program before it
/// asked `nobody_else`: without a word in the log, and none for the player.
#[cfg(target_arch = "x86_64")]
pub fn follow_through(from: usize, to: usize) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::{IMAGE_RUNTIME_FUNCTION_ENTRY, RtlAddFunctionTable};
    // (Its description has to lie less than 4 GB from the code, both behind one address: a page of its own in front of it.)
    // SAFETY: free memory of ours, or none.
    let Some(page) = (1..0x4000).filter_map(|k| from.checked_sub(k << 16)).find_map(|at| {
        let p = unsafe { VirtualAlloc((at & !0xffff) as *const c_void, 4096, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        (p != 0).then_some(p)
    }) else {
        return false;
    };
    if to - page >= 1 << 32 {
        return false;
    }
    // `push rbp`, `mov rbp, rsp`: version 1, four bytes of prologue, two notes, rbp as the frame, then the notes, the last first.
    const HOW: [u8; 8] = [1, 4, 2, 5, 4, 3, 1, 5 << 4];
    // SAFETY: the page just taken, which stays; the entry names the code and the note beside it.
    unsafe {
        let mut e: IMAGE_RUNTIME_FUNCTION_ENTRY = std::mem::zeroed();
        (e.BeginAddress, e.EndAddress, e.Anonymous.UnwindInfoAddress) = ((from - page) as u32, (to - page) as u32, 64);
        ((page + 64) as *mut [u8; 8]).write(HOW);
        (page as *mut IMAGE_RUNTIME_FUNCTION_ENTRY).write(e);
        RtlAddFunctionTable(page as *const IMAGE_RUNTIME_FUNCTION_ENTRY, 1, page as u64)
    }
}
#[cfg(not(target_arch = "x86_64"))]
pub fn follow_through(_from: usize, _to: usize) -> bool {
    false
}
unsafe extern "system" fn nobody_else(p: *const EXCEPTION_POINTERS) -> i32 {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: as the system gives it; what is changed there holds when the thread goes on.
    unsafe {
        let (r, c) = (&*(*p).ExceptionRecord, &mut *(*p).ContextRecord);
        let kind = matches!(r.ExceptionCode, EXCEPTION_ACCESS_VIOLATION | EXCEPTION_ILLEGAL_INSTRUCTION | EXCEPTION_PRIV_INSTRUCTION | EXCEPTION_INT_DIVIDE_BY_ZERO);
        if let Some((stack, at)) = crate::fault::BACK.get().filter(|_| kind).and_then(|f| f(r.ExceptionCode as u32, r.ExceptionAddress as u64)) {
            (c.Rsp, c.Rip, c.EFlags) = (stack, at, c.EFlags & !0x400);
            return EXCEPTION_CONTINUE_EXECUTION;
        }
    }
    told(p);
    EXCEPTION_CONTINUE_SEARCH
}
fn told(p: *const EXCEPTION_POINTERS) {
    static ONCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if ONCE.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    // SAFETY: as the system gives it.
    let (r, c) = unsafe { (&*(*p).ExceptionRecord, &*(*p).ContextRecord) };
    let kind = match r.ExceptionCode {
        EXCEPTION_ACCESS_VIOLATION => match r.ExceptionInformation[0] {
            0 => Kind::Reading(r.ExceptionInformation[1] as u64),
            8 => Kind::Running(r.ExceptionInformation[1] as u64),
            _ => Kind::Writing(r.ExceptionInformation[1] as u64),
        },
        EXCEPTION_ILLEGAL_INSTRUCTION | EXCEPTION_PRIV_INSTRUCTION => Kind::Instruction,
        EXCEPTION_BREAKPOINT => Kind::Breakpoint,
        EXCEPTION_INT_DIVIDE_BY_ZERO => Kind::Division,
        EXCEPTION_STACK_OVERFLOW => Kind::Stack,
        n => Kind::Other(n as u32),
    };
    #[cfg(target_arch = "x86_64")]
    let registers = [c.Rax, c.Rcx, c.Rdx, c.Rbx, c.Rsp, c.Rbp, c.Rsi, c.Rdi, c.R8, c.R9, c.R10, c.R11, c.R12, c.R13, c.R14, c.R15];
    #[cfg(not(target_arch = "x86_64"))]
    let registers = {
        let _ = c;
        [0; 16]
    };
    if let Some(tell) = TELL.get() {
        tell(&Fault { kind, at: r.ExceptionAddress as u64, registers, way: way_from(c, stack_end() as u64, 32) });
    }
}

#[repr(C, align(16))]
struct Aligned(CONTEXT);
pub fn way(most: usize) -> Vec<u64> {
    // SAFETY: filled with where this thread is.
    let mut c = unsafe { std::mem::zeroed::<Aligned>() };
    unsafe { RtlCaptureContext(&mut c.0) };
    way_from(&c.0, stack_end() as u64, most)
}
/// Where every other thread of this program is, by its name, with the calls that led it there: for the log, when something has stood still too long.
#[cfg(target_arch = "x86_64")]
pub fn ways(most: usize) -> Vec<(String, Vec<u64>)> {
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    let mut l = Vec::new();
    // SAFETY: threads of this program, each held only while its registers and its stack are copied, and nothing is asked of the system's heap meanwhile.
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        let mut t: THREADENTRY32 = std::mem::zeroed();
        t.dwSize = size_of::<THREADENTRY32>() as u32;
        let mut more = Thread32First(all, &mut t);
        while more != 0 {
            if t.th32OwnerProcessID == GetCurrentProcessId() && t.th32ThreadID != GetCurrentThreadId() {
                let h = OpenThread(THREAD_GET_CONTEXT | THREAD_QUERY_LIMITED_INFORMATION | THREAD_SUSPEND_RESUME, 0, t.th32ThreadID);
                if !h.is_null() {
                    let mut name = std::ptr::null_mut();
                    GetThreadDescription(h, &mut name);
                    let mut n = 0;
                    while !name.is_null() && *name.add(n) != 0 {
                        n += 1;
                    }
                    let name = if name.is_null() { String::new() } else { String::from_utf16_lossy(std::slice::from_raw_parts(name, n)) };
                    let mut c = std::mem::zeroed::<Aligned>();
                    c.0.ContextFlags = CONTEXT_FULL_AMD64;
                    let mut stack = None;
                    SuspendThread(h);
                    if GetThreadContext(h, &mut c.0) != 0 {
                        let mut m: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
                        VirtualQuery(c.0.Rsp as *const c_void, &mut m, size_of::<MEMORY_BASIC_INFORMATION>());
                        stack = (m.State == MEM_COMMIT && m.Protect & (PAGE_NOACCESS | PAGE_GUARD) == 0).then(|| Copied::of(c.0.Rsp, m.BaseAddress as u64 + m.RegionSize as u64)).flatten();
                    }
                    ResumeThread(h);
                    if let Some(s) = stack {
                        l.push((name, std::iter::once(c.0.Rip).chain(s.way(&c.0, most)).collect()));
                    }
                    CloseHandle(h);
                }
            }
            more = Thread32Next(all, &mut t);
        }
        CloseHandle(all);
    }
    l
}
#[cfg(not(target_arch = "x86_64"))]
pub fn ways(_most: usize) -> Vec<(String, Vec<u64>)> {
    Vec::new()
}
#[cfg(target_arch = "x86_64")]
fn way_from(c: &CONTEXT, end: u64, most: usize) -> Vec<u64> {
    // SAFETY: the calling thread's own stack, from where it stands up to its end.
    unsafe {
        let mut m: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
        VirtualQuery(c.Rsp as *const c_void, &mut m, size_of::<MEMORY_BASIC_INFORMATION>());
        let whole = m.State == MEM_COMMIT && m.Protect & (PAGE_NOACCESS | PAGE_GUARD) == 0 && end <= m.BaseAddress as u64 + m.RegionSize as u64;
        if whole { Copied::of(c.Rsp, end).map_or(Vec::new(), |s| s.way(c, most)) } else { Vec::new() }
    }
}
/// A stack as it was at one moment, from where its thread stood to its end: the way back is looked for in that. In the stack itself it can't be: its thread goes on meanwhile, and a call's record read
/// half new sends the search anywhere (it ended a run that way, a test run).
#[cfg(target_arch = "x86_64")]
struct Copied {
    from: u64,
    size: u64,
    at: u64,
}
#[cfg(target_arch = "x86_64")]
impl Drop for Copied {
    fn drop(&mut self) {
        // SAFETY: taken in `of`.
        unsafe { VirtualFree(self.at as *mut c_void, 0, MEM_RELEASE) };
    }
}
#[cfg(target_arch = "x86_64")]
impl Copied {
    /// Zeroes behind the end, for what goes beyond.
    const BEYOND: u64 = 1 << 20;
    /// # Safety
    /// All of it can be read. (Asks nothing of the heap.)
    unsafe fn of(from: u64, end: u64) -> Option<Copied> {
        let size = end.checked_sub(from).filter(|n| (8..64 << 20).contains(n))?;
        // SAFETY: new memory, as large.
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), (size + Copied::BEYOND) as usize, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
            if at.is_null() {
                return None;
            }
            std::ptr::copy_nonoverlapping(from as *const u8, at.cast(), size as usize);
            Some(Copied { from, size, at: at as u64 })
        }
    }
    /// The calls, innermost first. Functions of ours and of the system's have tables that say how to get back from them, or touch no stack; the game's keep frames.
    fn way(&self, c: &CONTEXT, most: usize) -> Vec<u64> {
        let mut c = Aligned(*c);
        let end = self.at + self.size;
        let inside = |v: u64| v & 7 == 0 && v >= self.at && v + 16 <= end;
        c.0.Rsp = self.at;
        let mut l = Vec::new();
        while l.len() < most {
            // (What points into the stack points into the copy.)
            let r = &mut c.0;
            for v in [&mut r.Rbx, &mut r.Rbp, &mut r.Rsi, &mut r.Rdi, &mut r.R12, &mut r.R13, &mut r.R14, &mut r.R15] {
                if (self.from..self.from + self.size).contains(v) {
                    *v = *v - self.from + self.at;
                }
            }
            let before = c.0.Rsp;
            let mut base = 0;
            // SAFETY: the system's tables; whatever is read of a stack lies in the copy or shortly behind it.
            unsafe {
                let f = RtlLookupFunctionEntry(c.0.Rip, &mut base, std::ptr::null_mut());
                if !f.is_null() {
                    // (A function that finds its record by a register: that has to lie in the copy.)
                    let r = &c.0;
                    let by = [0, r.Rcx, r.Rdx, r.Rbx, r.Rsp, r.Rbp, r.Rsi, r.Rdi, r.R8, r.R9, r.R10, r.R11, r.R12, r.R13, r.R14, r.R15];
                    let which = *((base + (*f).Anonymous.UnwindData as u64 + 3) as *const u8) & 15;
                    if which != 0 && !inside(by[which as usize] & !7) {
                        break;
                    }
                    let (mut data, mut frame) = (std::ptr::null_mut(), 0);
                    RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, c.0.Rip, f, &mut c.0, &mut data, &mut frame, std::ptr::null_mut());
                } else if !RtlPcToFileHeader(c.0.Rip as *const c_void, &mut std::ptr::null_mut()).is_null() {
                    (c.0.Rip, c.0.Rsp) = ((before as *const u64).read(), before + 8);
                } else {
                    let at = c.0.Rbp;
                    if at < before || !inside(at) {
                        break;
                    }
                    (c.0.Rbp, c.0.Rip, c.0.Rsp) = ((at as *const u64).read(), (at as *const u64).add(1).read(), at + 16);
                }
            }
            if c.0.Rip == 0 || c.0.Rsp <= before || c.0.Rsp > end {
                break;
            }
            l.push(c.0.Rip);
        }
        l
    }
}
#[cfg(not(target_arch = "x86_64"))]
fn way_from(_c: &CONTEXT, _end: u64, _most: usize) -> Vec<u64> {
    Vec::new()
}

/// The word `each_use` is about, and whom to tell.
static WORD: std::sync::Mutex<Option<(usize, fn(u64, usize, &[u64]))>> = std::sync::Mutex::new(None);
/// The processor itself watches the word: each thread has registers for that, which another thread sets while it stands still.
#[cfg(target_arch = "x86_64")]
pub fn each_use(word: usize, reads: bool, tell: fn(u64, usize, &[u64])) {
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    *WORD.lock().unwrap() = (word != 0).then_some((word, tell));
    let set = move || {
        // SAFETY: threads of this process, held only while their two registers are changed.
        unsafe {
            let l = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            let mut t: THREADENTRY32 = std::mem::zeroed();
            t.dwSize = size_of::<THREADENTRY32>() as u32;
            let mut more = Thread32First(l, &mut t);
            while more != 0 {
                if t.th32OwnerProcessID == GetCurrentProcessId() && t.th32ThreadID != GetCurrentThreadId() {
                    let h = OpenThread(THREAD_GET_CONTEXT | THREAD_SET_CONTEXT | THREAD_SUSPEND_RESUME, 0, t.th32ThreadID);
                    if !h.is_null() {
                        SuspendThread(h);
                        let mut c = std::mem::zeroed::<Aligned>();
                        c.0.ContextFlags = CONTEXT_DEBUG_REGISTERS_AMD64;
                        if GetThreadContext(h, &mut c.0) != 0 {
                            (c.0.Dr0, c.0.Dr6) = (word as u64, 0);
                            // (The first of four: on, when written or when read too, four bytes.)
                            c.0.Dr7 = if word == 0 { 0 } else { 1 | if reads { 0b1111 } else { 0b1101 } << 16 };
                            SetThreadContext(h, &c.0);
                        }
                        ResumeThread(h);
                        CloseHandle(h);
                    }
                }
                more = Thread32Next(l, &mut t);
            }
            CloseHandle(l);
        }
    };
    let _ = std::thread::spawn(set).join();
}
#[cfg(not(target_arch = "x86_64"))]
pub fn each_use(_word: usize, _reads: bool, _tell: fn(u64, usize, &[u64])) {}
#[cfg(target_arch = "x86_64")]
fn word_written(p: *mut EXCEPTION_POINTERS) -> bool {
    // SAFETY: as the system gives it.
    let (r, c) = unsafe { (&*(*p).ExceptionRecord, &mut *(*p).ContextRecord) };
    if r.ExceptionCode != EXCEPTION_SINGLE_STEP || c.Dr6 & 1 == 0 {
        return false;
    }
    c.Dr6 = 0;
    let w = *WORD.lock().unwrap();
    if let Some((word, tell)) = w {
        tell(c.Rip, word, &way_from(c, stack_end() as u64, 24));
    }
    true
}
#[cfg(not(target_arch = "x86_64"))]
fn word_written(_p: *mut EXCEPTION_POINTERS) -> bool {
    false
}

/// Pages whose next write is told (development alone).
static WATCHED: std::sync::RwLock<Vec<(usize, usize, fn(u64, u64, u64))>> = std::sync::RwLock::new(Vec::new());
pub fn who_writes(from: usize, to: usize, tell: fn(u64, u64, u64)) {
    WATCHED.write().unwrap().push((from & !0xFFF, (to + 0xFFF) & !0xFFF, tell));
    set_access(from & !0xFFF, to - (from & !0xFFF), Access::Read);
}
fn written(p: *mut EXCEPTION_POINTERS) -> bool {
    // SAFETY: as the system gives it.
    let (r, c) = unsafe { (&*(*p).ExceptionRecord, &*(*p).ContextRecord) };
    if r.ExceptionCode != EXCEPTION_ACCESS_VIOLATION || r.ExceptionInformation[0] != 1 {
        return false;
    }
    let at = r.ExceptionInformation[1];
    let Some(w) = WATCHED.read().unwrap().iter().find(|w| (w.0..w.1).contains(&at)).copied() else { return false };
    set_access(at & !0xFFF, 0x1000, Access::Write);
    #[cfg(target_arch = "x86_64")]
    (w.2)(r.ExceptionAddress as u64, at as u64, c.Rsp);
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = c;
        (w.2)(r.ExceptionAddress as u64, at as u64, 0);
    }
    true
}

pub fn file_of(address: usize) -> Option<(String, usize)> {
    use windows_sys::Win32::System::LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW};
    let (mut m, mut name) = (std::ptr::null_mut(), [0u16; 512]);
    // SAFETY: only asks; the name fits or is cut.
    let n = unsafe {
        if GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, address as *const u16, &mut m) == 0 {
            return None;
        }
        GetModuleFileNameW(m, name.as_mut_ptr(), name.len() as u32)
    };
    let name = String::from_utf16_lossy(&name[..n as usize]);
    Some((name.rsplit(['\\', '/']).next().unwrap_or("?").to_string(), address - m as usize))
}

pub fn library(file: &std::path::Path) -> Option<usize> {
    use std::os::windows::ffi::OsStrExt;
    let name: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a name with its end. What it needs itself is looked for beside it and with the system, nowhere else.
    let l = unsafe { windows_sys::Win32::System::LibraryLoader::LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), windows_sys::Win32::System::LibraryLoader::LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | windows_sys::Win32::System::LibraryLoader::LOAD_LIBRARY_SEARCH_SYSTEM32) };
    (!l.is_null()).then_some(l as usize)
}
pub fn library_place(l: usize, name: &std::ffi::CStr) -> Option<usize> {
    // SAFETY: a library that stays, a name with its end.
    unsafe { windows_sys::Win32::System::LibraryLoader::GetProcAddress(l as *mut _, name.as_ptr() as *const u8) }.map(|f| f as usize)
}

pub fn window_behind(handle: usize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{HWND_BOTTOM, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos};
    // SAFETY: a window of this program's.
    unsafe { SetWindowPos(handle as _, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE) };
}

pub fn let_in_front(process: u32) {
    // SAFETY: a number.
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(process) };
}

pub fn light_frame(handle: usize) {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    let dark = 0i32;
    // SAFETY: a window of this program's; a number as large as it is said to be.
    unsafe { DwmSetWindowAttribute(handle as _, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, &dark as *const i32 as *const _, 4) };
}

// --- Words ----------------------------------------------------------------------------------------------------------------

/// Windows' own, by GDI. (After another port of the author's, `crates/launcher/src/words.rs`.)
pub struct Words {
    dc: windows_sys::Win32::Graphics::Gdi::HDC,
    /// The picture a line is written on before it goes back to where it belongs.
    bits: *mut u8,
    fonts: std::cell::RefCell<std::collections::HashMap<(i32, bool), windows_sys::Win32::Graphics::Gdi::HFONT>>,
}
impl Words {
    const WIDE: i32 = 2048;
    const HIGH: i32 = 128;

    pub fn new() -> Option<Words> {
        use windows_sys::Win32::Graphics::Gdi::*;
        // SAFETY: a drawing place in memory and a picture for it, kept until the program ends.
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            let mut about: BITMAPINFO = std::mem::zeroed();
            about.bmiHeader =
                BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: Self::WIDE, biHeight: -Self::HIGH, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
            let mut bits = std::ptr::null_mut();
            let b = CreateDIBSection(dc, &about, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            if dc.is_null() || b.is_null() || bits.is_null() {
                return None;
            }
            SelectObject(dc, b as _);
            SetBkMode(dc, TRANSPARENT as _);
            Some(Words { dc, bits: bits as *mut u8, fonts: Default::default() })
        }
    }
    /// The font of the system's dialogs, as large as the desktop has it there; the bold one a tenth larger.
    fn font(&self, k: f32, bold: bool) -> windows_sys::Win32::Graphics::Gdi::HFONT {
        use windows_sys::Win32::UI::HiDpi::SystemParametersInfoForDpi;
        use windows_sys::Win32::UI::WindowsAndMessaging::{NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS};
        let dpi = (k * 96.0).round() as i32;
        *self.fonts.borrow_mut().entry((dpi, bold)).or_insert_with(|| {
            // SAFETY: a record of the size it says it has.
            unsafe {
                let mut m: NONCLIENTMETRICSW = std::mem::zeroed();
                m.cbSize = std::mem::size_of::<NONCLIENTMETRICSW>() as u32;
                SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS, m.cbSize, &mut m as *mut _ as *mut _, 0, dpi as u32);
                let mut f = m.lfMessageFont;
                if bold {
                    f.lfHeight = f.lfHeight * 110 / 100;
                    f.lfWeight = 600;
                }
                windows_sys::Win32::Graphics::Gdi::CreateFontIndirectW(&f)
            }
        })
    }
    /// A line's letters, with the font for them chosen, and how much room they take.
    fn line(&self, text: &str, k: f32, bold: bool) -> (Vec<u16>, [i32; 2]) {
        use windows_sys::Win32::Graphics::Gdi::{GetTextExtentPoint32W, SelectObject};
        let w: Vec<u16> = text.encode_utf16().collect();
        let mut e = windows_sys::Win32::Foundation::SIZE { cx: 0, cy: 0 };
        // SAFETY: a font made above; the text's letters and their number.
        unsafe {
            SelectObject(self.dc, self.font(k, bold) as _);
            GetTextExtentPoint32W(self.dc, w.as_ptr(), w.len() as i32, &mut e);
        }
        (w, [e.cx, e.cy])
    }
    pub fn width(&self, text: &str, k: f32, bold: bool) -> f32 {
        self.line(text, k, bold).1[0] as f32
    }
    #[allow(clippy::too_many_arguments)]
    pub fn write(&self, pixels: &mut [u8], size: [u32; 2], text: &str, [x, y]: [f32; 2], k: f32, bold: bool, c: [f32; 4], clip: [f32; 4]) {
        use windows_sys::Win32::Graphics::Gdi::{GdiFlush, SetTextAlign, SetTextColor, TA_RTLREADING, TextOutW};
        let (w, [wide, high]) = self.line(text, k, bold);
        // (Arabic is read from the right; a folder's name or "60 FPS" in it isn't. From another port of the author's, `crates/launcher/src/font.rs`.)
        let right = text.chars().any(|c| ('\u{600}'..='\u{6FF}').contains(&c));
        // SAFETY: the drawing place made above.
        unsafe { SetTextAlign(self.dc, if right { TA_RTLREADING } else { 0 }) };
        let (left, top) = (x.round() as i32, (y - high as f32 / 2.0).round() as i32);
        // (With a margin: letters may reach beyond their own width.)
        let (from, high, wide) = (left - 4, high.min(Self::HIGH), (wide + 8).min(Self::WIDE));
        let px = |v: f32| v.round() as i32;
        let area = [from.max(px(clip[0])).max(0), top.max(px(clip[1])).max(0), (from + wide).min(px(clip[2])).min(size[0] as i32), (top + high).min(px(clip[3])).min(size[1] as i32)];
        if area[2] <= area[0] || area[3] <= area[1] {
            return;
        }
        let n = (area[2] - area[0]) as usize * 4;
        let mut each = |f: &dyn Fn(&mut [u8], &mut [u8])| {
            for v in area[1]..area[3] {
                let at = (v as usize * size[0] as usize + area[0] as usize) * 4;
                // SAFETY: a part of a row of the picture made above: `area` is inside of what the line covers.
                let row = unsafe { std::slice::from_raw_parts_mut(self.bits.add(((v - top) * Self::WIDE + area[0] - from) as usize * 4), n) };
                f(&mut pixels[at..at + n], row);
            }
        };
        // (Its blue comes first.)
        each(&|p, q| p.chunks_exact(4).zip(q.chunks_exact_mut(4)).for_each(|(p, q)| q.copy_from_slice(&[p[2], p[1], p[0], 255])));
        // SAFETY: the text's letters; everything drawn is done before the bits are read.
        unsafe {
            let b = c.map(|v| (v * 255.0).round() as u32);
            SetTextColor(self.dc, b[0] | b[1] << 8 | b[2] << 16);
            TextOutW(self.dc, 4, 0, w.as_ptr(), w.len() as i32);
            GdiFlush();
        }
        each(&|p, q| p.chunks_exact_mut(4).zip(q.chunks_exact(4)).for_each(|(p, q)| p.copy_from_slice(&[q[2], q[1], q[0], 255])));
    }
}

pub fn worked_by_all() -> Option<std::time::Duration> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::GetSystemTimes;
    let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 3];
    let [idle, kernel, user] = &mut t;
    // SAFETY: room for each of the three it writes.
    let ok = unsafe { GetSystemTimes(idle, kernel, user) };
    let ticks = |t: &FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
    // (100 ns each. Being idle counts among the system's own.)
    (ok != 0).then(|| std::time::Duration::from_nanos((ticks(&t[1]) + ticks(&t[2])).saturating_sub(ticks(&t[0])) * 100))
}
pub fn worked() -> Option<std::time::Duration> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::GetProcessTimes;
    let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
    let [a, b, c, d] = &mut t;
    // SAFETY: room for each of the four it writes: begun, ended, in the system, in the program (100 ns each).
    let ok = unsafe { GetProcessTimes(GetCurrentProcess(), a, b, c, d) };
    let of = |f: &FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    (ok != 0).then(|| std::time::Duration::from_nanos((of(&t[2]) + of(&t[3])) * 100))
}

// --- The steady clock -----------------------------------------------------------------------------------------------------

/// (After another port of the author's, `crates/runtime/src/hle/kernel/time.rs`.)
pub fn exact() -> bool {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling,
        SetProcessInformation,
    };
    let asked = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
        StateMask: 0,
    };
    // SAFETY: a record of the size it says it has, for this program's own process. (Windows 10 knows no such thing as the second: it forgets nothing.)
    unsafe {
        SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, &raw const asked as *const _, size_of_val(&asked) as u32);
        windows_sys::Win32::Media::timeBeginPeriod(1) == 0
    }
}
pub fn ticks() -> u64 {
    let mut t = 0i64;
    // SAFETY: a place of ours.
    unsafe { windows_sys::Win32::System::Performance::QueryPerformanceCounter(&mut t) };
    t as u64
}
/// (The system counts it in the processor's steady ticks; how many of those make a second is learned from its clock, over at least a twentieth of one.)
#[cfg(target_arch = "x86_64")]
pub fn of_this_thread() -> Option<f64> {
    static FROM: std::sync::OnceLock<(u64, u64)> = std::sync::OnceLock::new();
    // SAFETY: a counter every such processor has, and the system's own question about the calling thread.
    let now = || (unsafe { std::arch::x86_64::_rdtsc() }, ticks());
    let from = *FROM.get_or_init(now);
    let (mut a, mut t) = now();
    while (t - from.1) * 20 < per_second() {
        std::thread::yield_now();
        (a, t) = now();
    }
    let mut used = 0;
    if unsafe { windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime(GetCurrentThread(), &mut used) } == 0 {
        return None;
    }
    let second = (a - from.0) as f64 / ((t - from.1) as f64 / per_second() as f64);
    Some(used as f64 / second)
}
#[cfg(not(target_arch = "x86_64"))]
pub fn of_this_thread() -> Option<f64> {
    None
}
pub fn per_second() -> u64 {
    static PER_SECOND: OnceLock<u64> = OnceLock::new();
    *PER_SECOND.get_or_init(|| {
        let mut f = 0i64;
        // SAFETY: a place of ours.
        unsafe { windows_sys::Win32::System::Performance::QueryPerformanceFrequency(&mut f) };
        f.max(1) as u64
    })
}
pub fn clock() -> crate::time::Clock {
    crate::time::Clock::PerformanceCounter
}

/// Seconds since 1970 by the clock on the wall here.
pub fn on_the_wall(seconds: u64) -> Option<[u32; 5]> {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    // (Tenths of a microsecond since 1601.)
    let t = (seconds + 11_644_473_600).checked_mul(10_000_000)?;
    let f = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    // SAFETY: plain records, filled by the system.
    unsafe {
        let (mut all, mut here): (SYSTEMTIME, SYSTEMTIME) = (std::mem::zeroed(), std::mem::zeroed());
        if FileTimeToSystemTime(&f, &mut all) == 0 || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &all, &mut here) == 0 {
            return None;
        }
        Some([here.wYear, here.wMonth, here.wDay, here.wHour, here.wMinute].map(|n| n as u32))
    }
}

/// The folder of the player's the system keeps for that.
pub fn shortcuts(w: crate::shortcut::Where) -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Programs, SHGetKnownFolderPath};
    let id = if w == crate::shortcut::Where::Desktop { FOLDERID_Desktop } else { FOLDERID_Programs };
    // SAFETY: the system's own text, copied and given back.
    unsafe {
        let mut p = std::ptr::null_mut();
        let ok = SHGetKnownFolderPath(&id, 0, std::ptr::null_mut(), &mut p) >= 0;
        let r = (ok && !p.is_null()).then(|| {
            let n = (0..).take_while(|i| *p.add(*i) != 0).count();
            std::ffi::OsString::from_wide(std::slice::from_raw_parts(p, n)).into()
        });
        CoTaskMemFree(p as *const c_void);
        r
    }
}
/// Windows makes its shortcuts by objects of its own ("IShellLinkW", "IPersistFile"): their functions by their places in the tables the system's headers give.
pub fn shortcut(at: &std::path::Path, name: &str, program: &std::path::Path, _icon: Option<&std::path::Path>) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx};
    use windows_sys::core::GUID;
    const fn id(first: u32) -> GUID {
        GUID { data1: first, data2: 0, data3: 0, data4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46] }
    }
    const LINK: GUID = id(0x0002_1401);
    const LINK_FUNCTIONS: GUID = id(0x0002_14F9);
    const FILE_FUNCTIONS: GUID = id(0x0000_010B);
    const ASK: usize = 0;
    const LET_GO: usize = 2;
    const SET_ABOUT: usize = 7;
    const SET_FOLDER: usize = 9;
    const SET_PATH: usize = 20;
    const SAVE: usize = 6;
    type Text = unsafe extern "system" fn(*mut c_void, *const u16) -> i32;
    let wide = |t: &std::ffi::OsStr| t.encode_wide().chain([0]).collect::<Vec<u16>>();
    // SAFETY: the objects are used on this thread alone and let go; every function is called as the headers declare it.
    unsafe {
        let function = |o: *mut c_void, n: usize| *(*(o as *const *const usize)).add(n);
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let mut link = std::ptr::null_mut();
        let r = CoCreateInstance(&LINK, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &LINK_FUNCTIONS, &mut link);
        if r < 0 || link.is_null() {
            return Err(format!("Windows can't make one ({r:#x})"));
        }
        let set = |n: usize, t: &std::ffi::OsStr| std::mem::transmute::<usize, Text>(function(link, n))(link, wide(t).as_ptr());
        let mut r = set(SET_PATH, program.as_os_str());
        if let Some(d) = program.parent() {
            r = r.min(set(SET_FOLDER, d.as_os_str()));
        }
        r = r.min(set(SET_ABOUT, name.as_ref()));
        let mut file = std::ptr::null_mut();
        r = r.min(std::mem::transmute::<usize, unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32>(function(link, ASK))(link, &FILE_FUNCTIONS, &mut file));
        let let_go = |o: *mut c_void| std::mem::transmute::<usize, unsafe extern "system" fn(*mut c_void) -> u32>(function(o, LET_GO))(o);
        if !file.is_null() {
            r = r.min(std::mem::transmute::<usize, unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32>(function(file, SAVE))(file, wide(at.as_os_str()).as_ptr(), 1));
            let_go(file);
        }
        let_go(link);
        if r < 0 { Err(format!("Windows can't make one ({r:#x})")) } else { Ok(()) }
    }
}
