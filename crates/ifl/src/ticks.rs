//! Waits the game holds still stay still: they go by its clock's ticks, not by the frame's time rounded alone.
//!
//! The game's clock (Clock_Update 0x14bd60, its object at 0xf297a0) counts whole ticks of 1/1440 s. Each frame it adds the frame's
//! time and what didn't make a whole tick the frame before, rounded, and keeps what is left over, so it keeps real time at every rate.
//! Where the game holds a wait still, it moves the wait's time on with the clock each frame, but by the frame's time rounded alone,
//! nothing carried: the hero's recovery after a hit (its deadline, +0x1fa5c of the hero's skills, in some of their states; 0x255de0)
//! and two times of 0x58d90's object (+0xe8 and +0xec, while its +0xf0 is set). Where a frame lasts a whole number of ticks (30, 60,
//! 90, 120, 144, 240 and 360 frames a second) that is exact; at other rates the wait goes on or back while it should stand still: at
//! 450 on by 0.2 tick a frame (6 % of real time), at 165 and 300 back by 3 to 4 %.
//!
//! At those three places the instructions that round the frame's time become a call of ours (`host::Swap`), which leaves the
//! registers as they did but hands over what the clock added this frame: a held wait stays still to the tick, as at the PS4's 30
//! frames a second. Found and mended so in another port of the author's of the same engine (`crates/iss/src/ticks.rs` there, the author's
//! own work); the same code stands here at other places.
//!
//! The game's scripts wait "until the next frame" (their wait of 0 seconds, 0xfaa60) by sleeping until clock 0 is a tick further than
//! now (0x1ea370; the scripts' scheduler 0x1ea400, once a frame, wakes a sleeping script when clock 0's time has reached its wake time).
//! That is the next frame only while a frame lasts a tick or more. In the slow motion while aiming a frame lasts 0.3 of its time for
//! clock 0 (0.2 with the "slower" upgrade): above 432 frames a second (288) frames are shorter than a tick, and such scripts skipped
//! frames. The slow motion's own script counts the time its frames last, so it lasted 3.1 s instead of 3.0 at 450 frames a second and
//! 6.0 s at 1,000 (measured 2026-12-22, `tools/slowmo.py`). Before each of the scheduler's passes ours makes every sleeping script due
//! (only that wait puts a script in that state), so each runs once a frame, however short the frame; within a pass the game's own
//! tick further stays, as the scheduler can meet a script again further down its list (a wake time of now there ran it on and on).
//!
//! `IFL_TICKS=0`: the game's own way for all of these.

use host::{Swap, ours};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering::Relaxed};

/// Whether the game's own way was asked for.
static THEIRS: LazyLock<bool> = LazyLock::new(|| std::env::var("IFL_TICKS").is_ok_and(|v| v == "0"));

/// The scripts' threads: the first, each one's next at +0xf8, its state at +0xc0 (3: sleeping) and its wake time at +0xd8.
const SCRIPTS: u32 = 0xfab670;

ours! {
    scripts_pass(also): 0x1ea400, fn(), scripts_pass_;
}
host::for_game! {
    fn scripts_pass_() {
        scripts_pass()
    }
}
/// The scripts' scheduler, once a frame: scripts that sleep until the next frame are due now, then the game's own pass.
fn scripts_pass() {
    if !*THEIRS {
        // SAFETY: the game's list of script threads and its clock, on the game's main thread, where the scheduler runs, right before
        // it walks the same list.
        unsafe {
            let now = (host::at(CLOCK + NOW as u32) as *const i32).read();
            let mut t = (host::at(SCRIPTS) as *const usize).read();
            let mut n = 0;
            while t != 0 && n < 1 << 20 {
                let wake = (t + 0xd8) as *mut i32;
                if ((t + 0xc0) as *const i32).read() == 3 && now < wake.read() {
                    wake.write(now);
                }
                t = ((t + 0xf8) as *const usize).read();
                n += 1;
            }
        }
    }
    own::scripts_pass()()
}

/// The game's clock: its object; clock 0's time in ticks and its step (a float, in seconds) in that.
const CLOCK: u32 = 0xf297a0;
const NOW: usize = 4;
const FRAME: usize = 8;

/// What the game's clock added this frame, in ticks.
static ADDED: AtomicI32 = AtomicI32::new(0);
/// The frame's time the clock went by, as the bits of a float in seconds.
static FRAME_TIME: AtomicU32 = AtomicU32::new(0);
/// What the game's instructions multiplied the frame's time by and added to it before cutting off the fraction.
#[cfg(target_arch = "x86_64")]
static TIMES: f32 = 1440.0;
#[cfg(target_arch = "x86_64")]
static HALF: f32 = 0.5;

/// Called around Clock_Update (`steps.rs`): clock 0's time before it, and the clock's object.
pub fn clock_moved(before: i32, clock: *mut u8) {
    if clock as usize == host::at(CLOCK) {
        // SAFETY: the clock's object, which Clock_Update is handed each frame on the game's main thread.
        let (now, frame) = unsafe { ((clock.add(NOW) as *const i32).read(), (clock.add(FRAME) as *const u32).read()) };
        ADDED.store(now.wrapping_sub(before), Relaxed);
        FRAME_TIME.store(frame, Relaxed);
    }
}
/// Clock 0's time in ticks, read before Clock_Update.
pub fn now(clock: *mut u8) -> i32 {
    // SAFETY: as above.
    unsafe { (clock.add(NOW) as *const i32).read() }
}

/// The ticks the clock added this frame into a register, and into xmm0 what the game's instructions left there (the frame's time
/// times 1440 plus a half); nothing else changes, the flags neither.
#[cfg(target_arch = "x86_64")]
macro_rules! ticks_into {
    ($name:ident, $register:literal) => {
        #[unsafe(naked)]
        extern "sysv64" fn $name() {
            core::arch::naked_asm!(
                "vmovss xmm0, dword ptr [rip + {frame}]",
                "vmulss xmm0, xmm0, dword ptr [rip + {times}]",
                "vaddss xmm0, xmm0, dword ptr [rip + {half}]",
                concat!("mov ", $register, ", dword ptr [rip + {added}]"),
                "ret",
                frame = sym FRAME_TIME,
                times = sym TIMES,
                half = sym HALF,
                added = sym ADDED,
            );
        }
    };
}
#[cfg(target_arch = "x86_64")]
ticks_into!(ticks_into_ecx, "ecx");
#[cfg(target_arch = "x86_64")]
ticks_into!(ticks_into_edx, "edx");

/// What the clock added this frame, in ticks, for a translator of the game's code on other processors, which puts it where the
/// instructions put theirs.
#[cfg(not(target_arch = "x86_64"))]
extern "C" fn added_for_game() -> i32 {
    ADDED.load(Relaxed)
}

/// The three places where the game moves a held wait on; none with `IFL_TICKS=0`.
pub fn swaps() -> Vec<Swap> {
    if *THEIRS {
        return vec![];
    }
    #[cfg(target_arch = "x86_64")]
    let (ecx, edx) = (ticks_into_ecx as *const () as usize, ticks_into_edx as *const () as usize);
    #[cfg(not(target_arch = "x86_64"))]
    let (ecx, edx) = (added_for_game as *const () as usize, added_for_game as *const () as usize);
    vec![
        // 0x58d90's two times: the clock's address into rcx, its step from it into xmm0, the ticks into ecx.
        Swap { at: 0x58dd6, len: 32, sha256: "9e88a0ff56d477893a89adf13f49f7617c0342f68e7e7ace0d5cab59c79fe0bf", ours: ecx },
        Swap { at: 0x58e0b, len: 32, sha256: "d7ec25f7562075ac62ce17d1604860fcd49fa72ce6770d4c7b8694122f312b47", ours: ecx },
        // The hero's recovery (0x255de0): clock 0's step already in xmm0, the ticks into edx.
        Swap { at: 0x255ea6, len: 20, sha256: "ad6d600ae81e637ccb875c4589c5dceb81893a265646d94e072028671c5d16d9", ours: edx },
    ]
}
