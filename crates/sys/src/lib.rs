//! What differs between systems, and nothing else: memory, threads, the word a game's thread finds its data through, and a report
//! when the program faults. One part per system with the same functions in each, so that a new system needs only its part. No other
//! crate of the port asks which system it runs on (windows, controllers and sound devices are SDL's).

#[cfg(unix)]
#[path = "unix.rs"]
mod own;
#[cfg(windows)]
#[path = "windows.rs"]
mod own;

/// What may be done with memory.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Access {
    None,
    Read,
    Write,
    Run,
}

/// Memory in pieces of `PAGE`: address space is taken first, and filled where it is used.
pub mod cores;
pub mod pieces;
#[cfg(windows)]
pub mod sound;
pub mod spans;
pub mod web;

pub mod memory {
    use super::{Access, own};

    /// All places and sizes here are multiples of this (the largest of the systems' own: Apple's).
    pub const PAGE: usize = 0x4000;
    pub const fn pages(size: usize) -> usize {
        (size + PAGE - 1) & !(PAGE - 1)
    }
    /// Address space with nothing in it: exactly there, or anywhere for 0. None: something lies there already.
    pub fn take(at: usize, size: usize) -> Option<usize> {
        own::take(at, pages(size))
    }
    /// Puts memory into address space taken before: zeroes, and only as much of it as is touched costs anything.
    pub fn fill(at: usize, size: usize, access: Access) -> bool {
        own::fill(at, pages(size), access)
    }
    pub fn set_access(at: usize, size: usize, access: Access) -> bool {
        own::set_access(at, pages(size), access)
    }
    /// What stands there isn't needed any more: whole pages give their memory back to the PC, but stay, and can be read (whatever then) and written.
    pub fn forget(at: usize, size: usize) {
        own::forget(at, size)
    }
    /// Gives the memory back; the address space stays taken.
    pub fn empty(at: usize, size: usize) -> bool {
        own::empty(at, pages(size))
    }
    /// Gives back all that `take` took there.
    pub fn give_back(at: usize, size: usize) -> bool {
        own::give_back(at, pages(size))
    }
    /// To be called after code was written, before it runs.
    pub fn code_written(at: usize, size: usize) {
        own::code_written(at, size)
    }
    /// Copies what lies at `at` into `to` if all of it can be read now (for looking through the game's memory in test runs: other
    /// threads may give memory back meanwhile).
    pub fn peek(at: usize, to: &mut [u8]) -> bool {
        own::peek(at, to)
    }
    /// What the heap all parts of the program take small pieces from (the graphics driver included) has given out, and what it takes for that. (For development: it is looked through for it.)
    pub fn heap() -> Option<(usize, usize)> {
        own::heap()
    }
    /// How much of the PC's memory this program has now.
    pub fn used() -> Option<u64> {
        own::used()
    }
    /// How much memory the PC has (0: not known).
    pub fn installed() -> u64 {
        own::installed()
    }
    /// How much of it nobody needs just now, in bytes (what the system only keeps files in counts as free).
    pub fn free() -> u64 {
        own::free()
    }
    /// All of this process's memory that is there and may be read and written as ordinary memory, as it is now: where, how long.
    /// For looking through the game's memory in test runs.
    pub fn writable() -> Vec<(usize, usize)> {
        own::writable()
    }
}

/// Libraries in files of their own, loaded while the program runs.
pub mod library {
    use super::own;

    /// Stays loaded for good.
    pub struct Library(usize);
    pub fn open(file: &std::path::Path) -> Option<Library> {
        own::library(file).map(Library)
    }
    impl Library {
        /// Where one of its functions lies.
        pub fn place(&self, name: &str) -> Option<usize> {
            own::library_place(self.0, &std::ffi::CString::new(name).ok()?)
        }
    }
}

/// Puts a window behind all others, without taking the keyboard from any. (`handle`: what the system calls it. Only Windows has a way;
/// elsewhere such a window stays where it is.)
pub fn window_behind(handle: usize) {
    #[cfg(windows)]
    own::window_behind(handle);
    #[cfg(unix)]
    let _ = handle;
}

/// Lets another program put its window in front: one this program started while its own window was. (Windows alone asks for that; without it the new window comes up behind.)
pub fn let_in_front(process: u32) {
    #[cfg(windows)]
    own::let_in_front(process);
    #[cfg(unix)]
    let _ = process;
}

/// A window's frame as light as what is in it, whatever the player's own colours for windows are. (Windows; elsewhere the frame is the system's.)
pub fn light_frame(handle: usize) {
    #[cfg(windows)]
    own::light_frame(handle);
    #[cfg(unix)]
    let _ = handle;
}

/// A program of ours that is to run without a console window of its own.
pub fn quiet(c: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    let _ = c;
}

/// Whether a program with this number runs just now.
pub fn runs(process: u32) -> bool {
    own::runs(process)
}

/// The newest entries of one of Windows' lists of events that a question of its own kind fits, `most` of them, as they are written (XML).
#[cfg(windows)]
pub fn events(list: &str, which: &str, most: usize) -> Vec<String> {
    own::events(list, which, most)
}

/// Words as the system itself writes them in its dialogs: its font, with the player's own settings for text. Only Windows has a way that needs no window's toolkit.
pub struct Words(own::Words);
impl Words {
    pub fn new() -> Option<Words> {
        own::Words::new().map(Words)
    }
    /// How wide a line is in pixels, `k` of them for a ninety-sixth of an inch. `bold`: the words that matter most, a little larger.
    pub fn width(&self, text: &str, k: f32, bold: bool) -> f32 {
        self.0.width(text, k, bold)
    }
    /// Writes a line into a picture (red, green, blue, alpha a pixel, `size` its width and height) from `x` on, its middle at the height `y`, inside `clip`
    /// (left, top, right, bottom).
    #[allow(clippy::too_many_arguments)]
    pub fn write(&self, pixels: &mut [u8], size: [u32; 2], text: &str, [x, y]: [f32; 2], k: f32, bold: bool, colour: [f32; 4], clip: [f32; 4]) {
        assert!(pixels.len() >= size[0] as usize * size[1] as usize * 4);
        self.0.write(pixels, size, text, [x, y], k, bold, colour, clip)
    }
}

pub mod file {
    /// Reads from a place in a file, whoever else reads from it; how much came (nothing: its end).
    pub fn read_at(f: &std::fs::File, to: &mut [u8], at: u64) -> std::io::Result<usize> {
        #[cfg(unix)]
        return std::os::unix::fs::FileExt::read_at(f, to, at);
        #[cfg(windows)]
        // (Windows tells the end by an error when nothing is left.)
        return match std::os::windows::fs::FileExt::seek_read(f, to, at) {
            Err(e) if e.raw_os_error() == Some(38) => Ok(0),
            r => r,
        };
    }
}

pub mod thread {
    use super::own;

    /// Whose turn it is when there are more threads than processors.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum Rank {
        /// Work that can wait.
        Behind,
        Same,
        /// Others wait for it.
        First,
        /// Must never be late, and needs little (sound).
        OnTime,
    }
    /// Starts a thread whose whole stack can be used at once: a game's code goes down its stack without asking.
    pub fn start(name: &str, stack: usize, run: Box<dyn FnOnce() + Send>) -> std::io::Result<()> {
        own::start(name, stack, run)
    }
    pub fn set_rank(rank: Rank) {
        own::set_rank(rank)
    }

    /// Where the calling thread's stack ends (above what is in use).
    pub fn stack_end() -> usize {
        own::stack_end()
    }

    /// The calling thread's word: a game's code reads it with one instruction, `mov <register>, gs:[word_place()]`, where its own
    /// system has the thread's data. None: this processor has no such way (Apple's).
    pub fn word_place() -> Option<u32> {
        own::word_place()
    }
    pub fn set_word(v: usize) {
        own::set_word(v)
    }
    pub fn word() -> usize {
        own::word()
    }
}

/// How long the processor's cores have worked for this program, all together. None: the system doesn't say.
pub fn worked() -> Option<std::time::Duration> {
    own::worked()
}

/// The same for every program together: what others had of the processor meanwhile is that less `worked`. (From the author's First Light port, `crates/sys/src/cores.rs`.)
pub fn worked_by_all() -> Option<std::time::Duration> {
    own::worked_by_all()
}

/// The system's steady clock, the one the graphics card's driver can relate its own clock to.
pub mod time {
    use super::own;

    /// Which clock it is.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum Clock {
        /// Windows' performance counter.
        PerformanceCounter,
        /// The monotonic clock without corrections, in nanoseconds.
        MonotonicRaw,
    }
    /// Its ticks now; `per_second` of them make a second.
    pub fn ticks() -> u64 {
        own::ticks()
    }
    pub fn per_second() -> u64 {
        own::per_second()
    }
    pub fn clock() -> Clock {
        own::clock()
    }
    /// A moment by the clock on the player's wall: year, month, day, hour, minute.
    pub fn on_the_wall(t: std::time::SystemTime) -> Option<[u32; 5]> {
        own::on_the_wall(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs())
    }
    /// Whoever waits in this program is woken as exactly as the system can, whatever it waits for and whether or not its window is covered. False: the system won't.
    ///
    /// Windows wakes by a beat of 15.6 ms unless a program asks for more, and Windows 11 forgets that wish while the window is covered. The port's own waits don't go by it (`sleep_until`), others' in it
    /// do: **NVIDIA's driver, which holds each frame with Reflex**. As soon as the card had a little more to do than fits between two pictures it held a frame for one beat, and the game fell from any rate
    /// to 64 pictures a second (a player of another port of the author's with an RTX 5080: 144 to 63 wherever there was smoke; found there on 2026-12-31).
    pub fn exact() -> bool {
        own::exact()
    }
    /// Seconds of a processor's time the calling thread has had so far, whatever else ran meanwhile. (From one of these to the next; None: not to be had here.)
    pub fn of_this_thread() -> Option<f64> {
        own::of_this_thread()
    }
    /// Sleeps until then, to a few microseconds. (The system's own sleep is good to half a millisecond or so: the rest is waited for awake.)
    pub fn sleep_until(then: std::time::Instant) {
        use std::time::{Duration, Instant};
        loop {
            let left = then.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            if left > Duration::from_micros(1500) {
                std::thread::sleep(left - Duration::from_micros(1000));
            } else {
                std::thread::yield_now();
            }
        }
    }
}

/// Faults aren't a way of working here: they are told, and then the program ends.
pub mod fault {
    use super::own;
    use std::sync::OnceLock;

    /// Ends the program at once, whatever its threads are doing. (Nothing is tidied up: files that matter have to be written before.)
    pub fn leave(code: i32) -> ! {
        own::leave(code)
    }

    /// For development alone: says once which code writes next into each page of a stretch of memory (Windows only; elsewhere nothing
    /// happens).
    pub fn who_writes(from: usize, to: usize, tell: fn(code: u64, address: u64, sp: u64)) {
        own::who_writes(from, to, tell)
    }

    /// For development alone: tells of every write to one word of memory, and with `reads` of every read (4 bytes, at a multiple of 4) by any thread there is now: where the
    /// code goes on behind it, and the calls that led there. One word at a time; 0: no more. (Windows on x86 only.)
    pub fn each_use(word: usize, reads: bool, tell: fn(code: u64, word: usize, way: &[u64])) {
        own::each_use(word, reads, tell)
    }

    /// The file whose code lies at an address, and how far into it.
    pub fn file_of(address: usize) -> Option<(String, usize)> {
        own::file_of(address)
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum Kind {
        Reading(u64),
        Writing(u64),
        Running(u64),
        Instruction,
        Breakpoint,
        Division,
        Stack,
        Other(u32),
    }
    /// The calls that led here, innermost first: where each goes on when it comes back. For this the program is built with frame
    /// pointers (`.cargo/config.toml`), which the game's functions keep too.
    pub fn way(most: usize) -> Vec<u64> {
        own::way(most)
    }
    /// Where every other thread of this program is, by its name, with the calls that led it there where it stands: for the log, when something has stood still too long. (Nothing where the system
    /// has no way to tell.)
    pub fn ways(most: usize) -> Vec<(String, Vec<u64>)> {
        own::ways(most)
    }

    #[derive(Clone, Debug)]
    pub struct Fault {
        pub kind: Kind,
        /// Where the code was.
        pub at: u64,
        /// rax, rcx, rdx, rbx, rsp, rbp, rsi, rdi, r8 to r15 (zeroes on other processors).
        pub registers: [u64; 16],
        /// The calls that led there, as in `way`.
        pub way: Vec<u64>,
    }
    pub(crate) static TELL: OnceLock<fn(&Fault)> = OnceLock::new();
    pub(crate) static CODE: OnceLock<(u64, u64)> = OnceLock::new();

    /// Calls `tell` on the thread that faulted, once, before the program ends.
    pub fn tell(tell: fn(&Fault)) {
        if TELL.set(tell).is_ok() {
            own::watch_faults();
        }
    }
    /// The game's code, from where to where: faults in it are told at once. (Elsewhere a library may have its own way with them.) The system also learns how to follow the stack through it, so
    /// that a fault nobody handles in a library it called is told as well. (Both after another port of the author's, `crates/sys` there, the author's own work.)
    pub fn code(from: u64, to: u64) {
        if CODE.set((from, to)).is_ok() {
            own::follow_through(from as usize, to as usize);
        }
    }

    /// Where a thread goes on that faulted in somebody else's library, by the fault's code and place: its stack pointer and the address. None: the program ends.
    pub type WayBack = fn(u32, u64) -> Option<(u64, u64)>;
    pub(crate) static BACK: OnceLock<WayBack> = OnceLock::new();
    /// Before the program ends by a fault nobody handled, `back` is asked whether that thread has somewhere to go on (a driver that crashed while it compiled something).
    pub fn sent_back(back: WayBack) {
        _ = BACK.set(back);
    }
}

/// Shortcuts to a program, where the player's system has places for them.
pub mod shortcut {
    use super::own;
    use std::path::{Path, PathBuf};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Where {
        Desktop,
        /// The system's menu of programs.
        Menu,
    }
    /// The folder shortcuts lie in; None: this system has no such place.
    pub fn folder(w: Where) -> Option<PathBuf> {
        own::shortcuts(w)
    }
    /// How a shortcut's file is called.
    pub fn file(name: &str) -> String {
        format!("{name}.{}", if cfg!(windows) { "lnk" } else { "desktop" })
    }
    /// Makes one, or makes it anew. (`icon`: a picture's file, for systems that don't take the program's own.)
    pub fn make(at: &Path, name: &str, program: &Path, icon: Option<&Path>) -> Result<(), String> {
        if let Some(d) = at.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        own::shortcut(at, name, program, icon)
    }
}

/// This PC in a line, for a log: processor, memory, system. Nothing that says whose it is.
pub fn about() -> String {
    let threads = std::thread::available_parallelism().map_or(0, |n| n.get());
    format!("{}, {threads} threads, {:.0} GB of memory, {}", processor(), memory::installed() as f64 / (1u64 << 30) as f64, own::system())
}
/// What the processor's maker calls it.
fn processor() -> String {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::__cpuid;
        if __cpuid(0x8000_0000).eax >= 0x8000_0004 {
            let b: Vec<u8> = (0x8000_0002..=0x8000_0004u32).flat_map(|n| { let r = __cpuid(n); [r.eax, r.ebx, r.ecx, r.edx].into_iter().flat_map(u32::to_le_bytes) }).collect();
            return String::from_utf8_lossy(&b).trim_matches(['\0', ' ']).split_whitespace().collect::<Vec<_>>().join(" ");
        }
    }
    std::env::consts::ARCH.into()
}
/// Instructions that code made for the PS4's processor uses and this one doesn't have (none on other kinds of processor, where such code is translated).
pub fn lacks() -> Vec<&'static str> {
    #[cfg(target_arch = "x86_64")]
    return [
        ("AVX", is_x86_feature_detected!("avx")),
        ("F16C", is_x86_feature_detected!("f16c")),
        ("BMI1", is_x86_feature_detected!("bmi1")),
        ("LZCNT", is_x86_feature_detected!("lzcnt")),
        ("POPCNT", is_x86_feature_detected!("popcnt")),
        ("MOVBE", is_x86_feature_detected!("movbe")),
        ("AES", is_x86_feature_detected!("aes")),
    ]
    .into_iter()
    .filter(|x| !x.1)
    .map(|x| x.0)
    .collect();
    #[cfg(not(target_arch = "x86_64"))]
    Vec::new()
}
/// For a program that has no console of its own and is asked something from one: answers appear there. (Where they already go somewhere they stay.)
pub fn console() {
    own::console()
}

/// How many times a second the processor's own counter counts, measured against the system's clock.
pub fn counter_frequency() -> u64 {
    static F: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *F.get_or_init(|| {
        let pair = || {
            // The closest of several: something may come between the two.
            (0..32)
                .map(|_| {
                    let (a, t, b) = (counter(), std::time::Instant::now(), counter());
                    (b - a, t, a + (b - a) / 2)
                })
                .min_by_key(|p| p.0)
                .map(|p| (p.1, p.2))
                .unwrap()
        };
        let (t0, c0) = pair();
        std::thread::sleep(std::time::Duration::from_millis(40));
        let (t1, c1) = pair();
        ((c1 - c0) as f64 / (t1 - t0).as_secs_f64()) as u64
    })
}
/// The processor's own counter, as the game's code reads it.
pub fn counter() -> u64 {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: every x86-64 processor has it.
    unsafe {
        std::arch::x86_64::_rdtsc()
    }
    #[cfg(target_arch = "aarch64")]
    {
        let v: u64;
        // SAFETY: readable by programs on all systems.
        unsafe { std::arch::asm!("mrs {}, cntvct_el0", out(reg) v) };
        v
    }
}

/// Files of the system's fonts that have the letters of a language no font of ours has, which font in it, the best first. (`language`: japanese, korean, chinese as in Taiwan, chinese_s as on the
/// mainland, arabic. After another port of the author's, `crates/launcher/src/words.rs`; Arabic after another port of theirs's `crates/launcher/src/font.rs`.)
pub fn fonts_for(language: &str, bold: bool) -> Vec<(std::path::PathBuf, u32)> {
    let pick = |plain: &'static str, strong: &'static str| if bold { strong } else { plain };
    if cfg!(windows) {
        let folder = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or("C:/Windows".into())).join("Fonts");
        let own = match language {
            "japanese" => pick("YuGothM.ttc", "YuGothB.ttc"),
            "korean" => pick("malgun.ttf", "malgunbd.ttf"),
            "chinese" => pick("msjh.ttc", "msjhbd.ttc"),
            "arabic" => return [pick("segoeui.ttf", "segoeuib.ttf"), pick("tahoma.ttf", "tahomabd.ttf"), pick("arial.ttf", "arialbd.ttf")].iter().map(|f| (folder.join(f), 0)).collect(),
            _ => pick("msyh.ttc", "msyhbd.ttc"),
        };
        return [own, "msyh.ttc", "YuGothM.ttc", "msgothic.ttc", "malgun.ttf"].iter().map(|f| (folder.join(f), 0)).collect();
    }
    if cfg!(target_os = "macos") {
        let own = match language {
            "japanese" => pick("ヒラギノ角ゴシック W3.ttc", "ヒラギノ角ゴシック W6.ttc"),
            "korean" => "AppleSDGothicNeo.ttc",
            "arabic" => "GeezaPro.ttc",
            _ => "PingFang.ttc",
        };
        return [own, "STHeiti Light.ttc", "Hiragino Sans GB.ttc"].iter().map(|f| (std::path::Path::new("/System/Library/Fonts").join(f), 0)).collect();
    }
    if language == "arabic" {
        let name = pick("NotoSansArabic-Regular.ttf", "NotoSansArabic-Bold.ttf");
        return ["truetype/noto", "noto", "google-noto"].iter().map(|d| (std::path::Path::new("/usr/share/fonts").join(d).join(name), 0)).collect();
    }
    // (One file has all four, a font each.)
    let which = ["japanese", "korean", "chinese_s", "chinese"].iter().position(|l| *l == language).unwrap_or(0) as u32;
    let name = pick("NotoSansCJK-Regular.ttc", "NotoSansCJK-Bold.ttc");
    ["opentype/noto", "noto-cjk", "google-noto-cjk", "google-noto-sans-cjk-fonts", "noto"].iter().map(|d| (std::path::Path::new("/usr/share/fonts").join(d).join(name), which)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Threads of whatever start have the room for a report of a full stack, but for those with next to none.
    #[cfg(all(windows, target_env = "msvc"))]
    #[test]
    fn every_thread_keeps_room_for_the_report() {
        use windows_sys::Win32::System::Threading::{CreateThread, INFINITE, SetThreadStackGuarantee, WaitForSingleObject};
        fault::tell(|_| ());
        unsafe extern "system" fn asks(to: *mut std::ffi::c_void) -> u32 {
            // (Asked with nothing: it says what there is.)
            let mut n = 0;
            // SAFETY: the place of whoever waits for this thread.
            unsafe {
                SetThreadStackGuarantee(&mut n);
                *(to as *mut u32) = n;
            }
            0
        }
        for (stack, room) in [(1 << 20, true), (128 << 10, false)] {
            let mut n = u32::MAX;
            // SAFETY: a thread that writes to a place that waits for it. (0x10000: the size is what is put aside, not what is there at once.)
            unsafe {
                let t = CreateThread(std::ptr::null(), stack, Some(asks), &raw mut n as *mut _, 0x10000, std::ptr::null_mut());
                assert!(!t.is_null());
                WaitForSingleObject(t, INFINITE);
            }
            assert_eq!(n >= 64 << 10 && n < u32::MAX, room, "{stack}: {n}");
        }
    }

    #[test]
    fn memory_is_taken_filled_and_given_back() {
        let n = 8 * memory::PAGE;
        let at = memory::take(0, n).unwrap();
        assert!(memory::take(at, n).is_none());
        assert!(memory::fill(at + memory::PAGE, memory::PAGE, Access::Write));
        let p = (at + memory::PAGE) as *mut u64;
        // SAFETY: filled above.
        unsafe {
            assert_eq!(p.read(), 0);
            p.write(7);
        }
        assert!(memory::set_access(at + memory::PAGE, memory::PAGE, Access::Read));
        assert_eq!(unsafe { p.read() }, 7);
        assert!(memory::empty(at + memory::PAGE, memory::PAGE));
        assert!(memory::fill(at + memory::PAGE, memory::PAGE, Access::Write));
        assert_eq!(unsafe { p.read() }, 0);
        assert!(memory::give_back(at, n));
    }

    /// Where threads are is found while they go on, over and over, and one that waits is seen to.
    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn threads_are_found_while_they_run() {
        use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
        fn deep(n: u64) -> u64 {
            let l = std::hint::black_box([n; 9]);
            if n == 0 { l[3] } else { deep(n - 1).wrapping_mul(31) ^ l[(n % 9) as usize] }
        }
        let over = AtomicBool::new(false);
        std::thread::scope(|s| {
            for i in 0..4 {
                let over = &over;
                std::thread::Builder::new().name(format!("runs {i}")).spawn_scoped(s, move || while !over.load(Relaxed) { std::hint::black_box(deep(200)); }).unwrap();
            }
            std::thread::Builder::new().name("waits".into()).spawn_scoped(s, || while !over.load(Relaxed) { std::thread::park_timeout(std::time::Duration::from_secs(5)) }).map(|w| {
                std::thread::sleep(std::time::Duration::from_millis(20));
                let mut longest = 0;
                for _ in 0..60 {
                    let l = crate::fault::ways(24);
                    assert_eq!(l.iter().filter(|t| t.0.starts_with("runs ")).count(), 4);
                    longest = longest.max(l.iter().filter(|t| t.0 == "waits").map(|t| t.1.len()).max().unwrap());
                }
                over.store(true, Relaxed);
                w.thread().unpark();
                assert!(longest > 4, "{longest}");
            }).unwrap();
        });
        assert!(crate::fault::way(16).len() > 3);
    }
    #[test]
    fn threads_use_all_of_their_stack_and_have_their_own_word() {
        thread::set_word(1);
        let (a, b) = std::sync::mpsc::channel();
        thread::start(
            "test",
            4 << 20,
            Box::new(move || {
                thread::set_word(2);
                let here = 0u8;
                // SAFETY: three megabytes down a stack of four, without touching what lies between.
                unsafe { ((&raw const here as usize - (3 << 20)) as *mut u8).write_volatile(1) };
                a.send(read_word()).unwrap();
            }),
        )
        .unwrap();
        assert_eq!(b.recv().unwrap(), 2);
        assert_eq!(read_word(), 1);
    }
    /// As the game's code reads it.
    fn read_word() -> usize {
        #[cfg(target_arch = "x86_64")]
        if let Some(d) = thread::word_place() {
            let v: usize;
            // SAFETY: the place `word_place` names.
            unsafe { std::arch::asm!("mov {v}, gs:[{d}]", v = out(reg) v, d = in(reg) d as u64) };
            assert_eq!(v, thread::word());
            return v;
        }
        thread::word()
    }

    /// The system follows the stack through code of the game's kind once it knows how its frames chain. (Else a fault in a library that code called ends the program without a word.)
    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn the_stack_goes_on_through_the_games_code() {
        use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, RtlCaptureContext, RtlLookupFunctionEntry, RtlVirtualUnwind};
        // (Step by step, as the system goes when something faults.)
        extern "system" fn depth() -> usize {
            #[repr(align(16))]
            struct Aligned(CONTEXT);
            // SAFETY: plain numbers, filled by the system; it follows its own tables up this thread's stack.
            unsafe {
                let mut c: Aligned = std::mem::zeroed();
                RtlCaptureContext(&mut c.0);
                for n in 0..60 {
                    let (mut base, mut data, mut frame) = (0, std::ptr::null_mut(), 0);
                    let e = RtlLookupFunctionEntry(c.0.Rip, &mut base, std::ptr::null_mut());
                    if e.is_null() || c.0.Rip == 0 {
                        return n;
                    }
                    RtlVirtualUnwind(0, base, c.0.Rip, e, &mut c.0, &mut data, &mut frame, std::ptr::null_mut());
                }
                60
            }
        }
        // `push rbp`, `mov rbp, rsp`, `push rbx`, `sub rsp, 0x38`, `mov rax, rcx`, `call rax`, `add rsp, 0x38`, `pop rbx`, `pop rbp`, `ret`.
        const CODE: [u8; 21] = [0x55, 0x48, 0x89, 0xe5, 0x53, 0x48, 0x83, 0xec, 0x38, 0x48, 0x89, 0xc8, 0xff, 0xd0, 0x48, 0x83, 0xc4, 0x38, 0x5b, 0x5d, 0xc3];
        let at = memory::take(0, memory::PAGE).unwrap();
        assert!(memory::fill(at, memory::PAGE, Access::Write));
        // SAFETY: the page just taken; then a function that calls the one it is given.
        let through: extern "system" fn(extern "system" fn() -> usize) -> usize = unsafe {
            (at as *mut [u8; 21]).write(CODE);
            assert!(memory::fill(at, memory::PAGE, Access::Run));
            std::mem::transmute(at)
        };
        let before = through(depth);
        assert!(own::follow_through(at, at + memory::PAGE));
        let after = through(depth);
        assert!(after > before + 2, "{before} steps back before, {after} after");
    }

    #[test]
    fn the_counter_runs_evenly() {
        let f = counter_frequency();
        let (t, c) = (std::time::Instant::now(), counter());
        std::thread::sleep(std::time::Duration::from_millis(50));
        let (dt, dc) = (t.elapsed().as_secs_f64(), counter() - c);
        assert!((dc as f64 / f as f64 - dt).abs() < 0.002, "{f} {dc} {dt}");
    }
}
