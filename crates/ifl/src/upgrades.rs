//! The hero's upgrades, for tests: the game keeps the state of each of its 253 upgrades as flags in one object, a word each
//! (`ENGINE.md`, "Upgrades"). A test gives one through the game's own setter, which tells whoever listens as buying it would, to
//! reach what it unlocks without playing for it first.

use crate::say;
use host::theirs;

theirs! {
    // (A name, where its number goes): an upgrade's number by its name, in any case; 0 if there's none.
    by_name: 0x320890, fn(*const std::ffi::c_char, *mut i32) -> u8;
    // (The upgrades, a number, flags): sets an upgrade's flags and posts the change to whoever listens.
    set: 0x224d30, fn(usize, i32, u32);
    // (The upgrades, a number, 0): whether the hero has the upgrade.
    has: 0x224cd0, fn(usize, i32, u32) -> u8;
}
/// The object holding every upgrade's state: its flags at 0x10c, four bytes each.
const UPGRADES: u32 = 0x1112cf0;
/// Flags that make an upgrade the hero's when it is one of this hero's (as `has` reads them): 1, 2 and 4.
const HAD: u32 = 7;
/// How many upgrades there are.
const COUNT: i32 = 253;

/// Gives the hero an upgrade, by name (as the game names it, `LaserUpgradeBulletTime`) or number (`0x66`), with flags of one's
/// own or else those it has and 7.
pub fn give(name: &str, flags: Option<u32>) {
    let n = name.to_string();
    let r = crate::warp::there(move || -> Result<(i32, u32, u32, bool), String> {
        let id = match n.strip_prefix("0x").map(|h| i32::from_str_radix(h, 16)) {
            Some(Ok(id)) => id,
            Some(Err(_)) => return Err(format!("{n} isn't a number in hex")),
            None => {
                let c = std::ffi::CString::new(n.as_str()).map_err(|_| "no name".to_string())?;
                let mut id = -1;
                if theirs::by_name()(c.as_ptr(), &mut id) == 0 {
                    return Err(format!("the game has no upgrade called {n}"));
                }
                id
            }
        };
        if !(0..COUNT).contains(&id) {
            return Err(format!("no upgrade has the number {id}"));
        }
        let m = host::at(UPGRADES);
        // SAFETY: the game's own object of the upgrades, read on its main thread between frames.
        let read = || unsafe { ((m + 0x10c + 4 * id as usize) as *const u32).read() };
        let old = read();
        theirs::set()(m, id, flags.unwrap_or(old | HAD));
        Ok((id, old, read(), theirs::has()(m, id, 0) != 0))
    });
    match r {
        Ok(Ok((id, old, now, has))) => say!("upgrade {name} ({id:#x}): flags {old:#x} to {now:#x}; the hero has it: {}", if has { "yes" } else { "no" }),
        Ok(Err(e)) | Err(e) => say!("no upgrade: {e}"),
    }
}
