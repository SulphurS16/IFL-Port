//! What the game asks the PS4 about its user, its language and itself; what it does online; and how far it is installed. On a PC:
//! one player, everything there, nobody signed in.

use crate::say;
use host::{for_game, ours};
use std::sync::atomic::{AtomicI32, Ordering::*};
use std::time::Duration;

/// Names and functions for `host::load`, as in `clib`.
#[macro_export]
macro_rules! system {
    ($($name:ident $(= $ours:expr)?),* $(,)?) => {
        pub fn imports() -> Vec<host::Import> {
            vec![$(host::Import { name: stringify!($name), ours: $crate::system!(@ $name $($ours)?) }),*]
        }
    };
    (@ $name:ident) => { $name as *const () as usize };
    (@ $name:ident $ours:expr) => { $ours };
}

/// The one player's number.
pub const PLAYER: i32 = 1;
/// The system's number for a language (1: American English). The game looks in its own files which it has.
pub static LANGUAGE: AtomicI32 = AtomicI32::new(1);

// SAFETY, for all of these: places of the game's own.
for_game! {
    fn sceSystemServiceParamGetInt(what: i32, to: *mut i32) -> i32 {
        // Language; date from the year on, 24 hours, no time zone, no summer time; no parental level.
        let v = match what {
            1 => LANGUAGE.load(Relaxed),
            3 => 1,
            _ => 0,
        };
        unsafe { *to = v };
        0
    }
    fn sceSystemServiceParamGetString(_what: i32, to: *mut u8, room: usize) -> i32 {
        let name = b"PC\0";
        if room >= name.len() {
            unsafe { std::ptr::copy_nonoverlapping(name.as_ptr(), to, name.len()) };
        }
        0
    }
    fn sceUserServiceGetInitialUser(to: *mut i32) -> i32 {
        unsafe { *to = PLAYER };
        0
    }
    fn sceUserServiceGetLoginUserIdList(to: *mut [i32; 4]) -> i32 {
        unsafe { *to = [PLAYER, -1, -1, -1] };
        0
    }
    fn sceUserServiceGetEvent(_to: *mut u64) -> i32 {
        // "No event."
        0x8096_0007u32 as i32
    }
    fn sceSystemServiceGetStatus(to: *mut [u32; 2]) -> i32 {
        // No events waiting, in front.
        unsafe { *to = [0, 0] };
        0
    }
    fn sceSystemServiceGetDisplaySafeAreaInfo(to: *mut f32) -> i32 {
        unsafe { *to = 1.0 };
        0
    }
    fn nothing_to_do() -> i32 {
        0
    }
    /// Whether the player has something that is sold or given apart (its state 4: installed). The first the game asks for is itself: yes, it is their copy. An add-on: where it lies beside the
    /// game (`places::Places::add_ons`).
    fn sceAppContentGetAddcontInfo(_shop: u32, label: *const u8, to: *mut [u8; 24]) -> i32 {
        let label = unsafe { clib::string(label) };
        if label != "UNLOCKAPPLICATIO" {
            let there = crate::places::get().add_ons.contains(&label);
            say!("the game asks for the add-on {label}: {}", if there { "the player has it" } else { "it isn't there" });
            if !there {
                return 0x80D9_0005u32 as i32;
            }
        }
        let a = unsafe { &mut *to };
        *a = [0; 24];
        let n = label.len().min(16);
        a[..n].copy_from_slice(&label.as_bytes()[..n]);
        a[20] = 4;
        0
    }

    // How far the game is installed, part by part: wholly. (The engine reads which parts there are in `playgo.pgm`, and with them who this copy was made for: its region, its languages. Until
    // 2026-12-26 ours stood in the place of all that, and every copy counted as the American one. After another port of the author's.)
    fn scePlayGoOpen(to: *mut i32, _about: usize) -> i32 {
        unsafe { *to = 1 };
        0
    }
    /// Where each of `n` parts lies: on the fastest disk.
    fn scePlayGoGetLocus(_of: i32, _parts: *const u16, n: u32, to: *mut i8) -> i32 {
        (0..n as usize).for_each(|i| unsafe { *to.add(i) = 3 });
        0
    }
    /// How much of them is there, of how much.
    fn scePlayGoGetProgress(_of: i32, _parts: *const u16, _n: u32, to: *mut [u64; 2]) -> i32 {
        unsafe { *to = [1, 1] };
        0
    }
    fn scePlayGoGetEta(_of: i32, _parts: *const u16, _n: u32, to: *mut i64) -> i32 {
        unsafe { *to = 0 };
        0
    }
    /// What is still to be fetched, and in which order: nothing.
    fn scePlayGoGetToDoList(_of: i32, _to: usize, _room: u32, n: *mut u32) -> i32 {
        unsafe { *n = 0 };
        0
    }

    // The engine's clock for files counts in a unit of the system's: billionths of a second here.
    fn file_time() -> i64 {
        clib::time::running().as_nanos() as i64
    }
    fn file_time_of(nanoseconds: i64) -> i64 {
        nanoseconds
    }

    /// Online accounts, leaderboards, the web: not there, and the engine is told so by never hearing of them.
    fn nothing_online() {}
    /// This PC's name and address, for folders on the developers' network: none. (The engine's empty text, which it shares.)
    fn no_address(to: *mut usize) -> *mut usize {
        unsafe { *to = host::at(0x8222810) };
        to
    }

    /// An error the engine would show in a window of the PS4's.
    fn system_error(_list: usize, error: i32, file: *const u8, line: i32) -> usize {
        let f = unsafe { clib::string(file) };
        say!("the game tells an error of the system's: {error:#x} at {}:{line}", f.rsplit('\\').next().unwrap_or_default());
        0
    }
    fn show_errors(_list: usize) {}
    /// Once a frame: whether a file couldn't be read at all. On the PS4 a question comes up that can't be answered.
    fn files_are_fine() {
        let e = unsafe { *(host::at(0xfae3f0) as *const i32) };
        if e != 0 {
            crate::end(Err(&format!("a file of the game's can't be read ({e:#x})")));
        }
    }
    /// Short waits by turning around; on a PC other threads may need the processor meanwhile.
    fn wait_a_little(us: u32) {
        match us {
            0..=3 => std::hint::spin_loop(),
            4..=60 => std::thread::yield_now(),
            _ => std::thread::sleep(Duration::from_micros(us as u64)),
        }
    }
}
ours! {
    start_network: 0x6cf8b0, fn(), nothing_online;
    end_network: 0x6cfb90, fn(), nothing_online;
    name_on_the_network: 0x6e0080, fn(*mut usize) -> *mut usize, no_address;
    address_on_the_network: 0x6e0100, fn(*mut usize) -> *mut usize, no_address;
    start_web: 0x28d760, fn(), nothing_online;
    end_web: 0x28d8a0, fn(), nothing_online;
    start_web_service: 0x677790, fn(), nothing_online;
    start_accounts: 0x479ff0, fn(), nothing_online;
    look_at_accounts: 0x47a570, fn(), nothing_online;
    start_leaderboards: 0x2cdb80, fn(), nothing_online;
    system_error: 0x479e60, fn(usize, i32, *const u8, i32) -> usize, system_error;
    show_errors: 0x479a10, fn(usize), show_errors;
    files_are_fine: 0x2006f0, fn(), files_are_fine;
}
system! {
    sceSystemServiceParamGetInt, sceSystemServiceParamGetString, sceUserServiceGetInitialUser, sceUserServiceGetLoginUserIdList,
    sceUserServiceGetEvent, sceSystemServiceGetStatus, sceSystemServiceGetDisplaySafeAreaInfo, sceAppContentGetAddcontInfo,
    scePlayGoOpen, scePlayGoGetLocus, scePlayGoGetProgress, scePlayGoGetEta, scePlayGoGetToDoList,
    scePlayGoInitialize = nothing_to_do as *const () as usize,
    scePlayGoTerminate = nothing_to_do as *const () as usize,
    scePlayGoClose = nothing_to_do as *const () as usize,
    scePlayGoSetToDoList = nothing_to_do as *const () as usize,
    scePlayGoSetLanguageMask = nothing_to_do as *const () as usize,
    sceUserServiceInitialize = nothing_to_do as *const () as usize,
    sceUserServiceTerminate = nothing_to_do as *const () as usize,
    sceCommonDialogInitialize = nothing_to_do as *const () as usize,
    sceSysmoduleLoadModule = nothing_to_do as *const () as usize,
    sceSysmoduleUnloadModule = nothing_to_do as *const () as usize,
    sceSystemServiceHideSplashScreen = nothing_to_do as *const () as usize,
    sceNpSetNpTitleId = nothing_to_do as *const () as usize,
    sceSaveDataInitialize3 = nothing_to_do as *const () as usize,
    sceKernelIsNeoMode = nothing_to_do as *const () as usize,
    sceFiosTimeGetCurrent = file_time as *const () as usize,
    sceFiosTimeIntervalFromNanoseconds = file_time_of as *const () as usize,
}
/// Where waits are ours, once it is measured whether that pays.
#[allow(dead_code)]
pub fn waits() -> usize {
    wait_a_little as *const () as usize
}
