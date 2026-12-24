//! The light of the scene on pictures larger than a PS4 Pro's.
//!
//! One program on the card lights everything solid, in tiles of 16 points (0x18f4b0, `0f91cbadbd07d886`). In its constants stand the planes between the tiles'
//! columns, then those between their rows (0x18ed50 works them out), with room for 200 columns and 128 rows: 3200 by 2048 points. Beyond that the engine writes on
//! all the same, columns into the rows' room and rows past the block's end, and the lamps' light at the right and at the lower edge is wrong.
//!
//! Here both have room for the widest picture any card can have, in a block of the port's own, and the program is told where the rows begin in it (`NUMBERS`).
//!
//! The same program writes down which lamps reach each tile, for what is lit as it is drawn (particles, glass, hair): 128 numbers a tile, with room for 200 by
//! 128 tiles again. Those beyond had none. That list grows with the picture (`room_for`); everybody gets it anew for each draw from its one description.

use draw::List;
use gnm::{Buffer, Stage};
use host::{for_game, ours, theirs};
use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// The program, and where its tables lie in its constants (slot 0): the columns' as the engine has them, the rows' behind room for `MOST` of those.
pub const STEP: &str = "0f91cbadbd07d886";
pub const COLUMNS: usize = 0x130;
pub const ROWS: usize = COLUMNS + MOST * 16;
pub const SIZE: usize = ROWS + MOST * 16;
/// So many planes: one more than tiles across 16384 points.
pub const MOST: usize = 1025;
/// The engine's block: where its rows begin, its end, for how many columns and rows it has room.
const ITS_ROWS: usize = 0xdc0;
const ITS_SIZE: u64 = 0x15d0;
const ITS_MOST: [usize; 2] = [201, 129];

/// In the engine's object of the lamps: where the block of the step under way lies. In the block: how many lamps, and how many groups of 256.
const LAMPS: u32 = 0xf2eaa0 + 0x110;
const COUNT: usize = 0x18;
/// The block the step was given in this frame.
static GIVEN: AtomicUsize = AtomicUsize::new(0);
/// A frame's lamps are all there, so many: whether the step hears of them. (Says it if not: such a picture looks well enough by itself, only darker.)
pub fn told_of(lamps: usize) {
    let block = GIVEN.swap(0, Relaxed);
    if block == 0 {
        return;
    }
    // SAFETY: a block of this frame's memory, `SIZE` long.
    let hears = unsafe { *((block + COUNT) as *const u32) } as usize;
    static SAID: std::sync::Once = std::sync::Once::new();
    if hears != lamps {
        SAID.call_once(|| crate::say!("frame {}: FAULT: there are {lamps} lamps, and the step that lights the scene hears of {hears}", crate::display::frames()));
    }
}

/// The one place where the program says where the rows begin.
pub static NUMBERS: [draw::Number; 1] = [draw::Number { program: STEP, word: 0x15c / 4, was: ITS_ROWS as u32, is: ROWS as u32 }];

/// The tiles' lists: their description, how many tiles the engine has room for, the numbers of each and their bytes, the engine's number for that memory.
const LISTS: u32 = 0xf2ec04;
const ITS_TILES: usize = 200 * 128;
const NUMBERS_EACH: usize = 128;
const LIST: usize = NUMBERS_EACH * 2;
const TAG: u32 = 0x36;
/// For how many tiles there is room now (nought: the lists aren't there yet).
static TILES: AtomicUsize = AtomicUsize::new(0);
/// Between two frames, the card at rest: room for the tiles of a picture of this size.
pub fn room_for(width: u32, height: u32) {
    let tiles = width.div_ceil(16) as usize * height.div_ceil(16) as usize;
    let have = TILES.load(Relaxed);
    if have == 0 || tiles <= have {
        return;
    }
    let at = host::at(LISTS) as *mut [u32; 4];
    // SAFETY: the engine's description of its list, which nothing uses now.
    let was = unsafe { at.read_unaligned() };
    theirs::card_give()(host::at(0xf10fc0), was[0] as usize | (was[1] as usize & 0xfff) << 32);
    let new = crate::targets::take(false, (tiles * LIST) as u64, TAG);
    // SAFETY: the same.
    unsafe { at.write_unaligned([new as u32, was[1] & !0xfff | (new >> 32) as u32 & 0xfff, (tiles * NUMBERS_EACH) as u32, was[3]]) };
    TILES.store(tiles, Relaxed);
}

type Plane = [f32; 4];
#[derive(Default)]
struct Tables {
    planes: [Vec<Plane>; 2],
    /// How many of them this step has (nought: it isn't the step that comes next).
    count: [usize; 2],
}
thread_local! {
    static TABLES: RefCell<Tables> = RefCell::new(Tables::default());
}

/// A run of a program on the card: the lights' step right after its tables were made gets a block with those.
pub fn run(c: &mut List, groups: [u32; 3]) {
    let done = TABLES.with(|t| {
        let t = &mut *t.borrow_mut();
        let count = std::mem::take(&mut t.count);
        if count[0] == 0 {
            return false;
        }
        let place = c.stage(Stage::Compute).program;
        // SAFETY: the engine's own record of the program it has just bound.
        if !draw::card().and_then(|k| unsafe { k.programs.of(place) }).is_some_and(|p| p.name == STEP) {
            return false;
        }
        let was = c.stage(Stage::Compute).constants[0];
        if was.size() < ITS_SIZE {
            return false;
        }
        let its = c.memory(SIZE, 256);
        // SAFETY: the engine's own block, as it is bound, and new memory of the frame's, `SIZE` long.
        unsafe {
            std::ptr::write_bytes(its, 0, SIZE);
            std::ptr::copy_nonoverlapping(was.address() as *const u8, its, COLUMNS);
            for (at, (planes, n)) in [COLUMNS, ROWS].into_iter().zip(t.planes.iter().zip(count)) {
                std::ptr::copy_nonoverlapping(planes.as_ptr() as *const u8, its.add(at), n.min(MOST) * 16);
            }
        }
        // How many lamps there are the engine writes into its block only at the frame's end, when all are known (0x1927c0), and goes by its own note of where that
        // block lies: from now on it is this one. (Until 2026-12-24, 19:40 it wasn't: since that night the step had been told of no lamps at all, and nothing solid,
        // no hair and no glass had their light.)
        // SAFETY: the engine's object of the lamps, which the thread that records this step alone uses until the frame's end.
        unsafe {
            let note = host::at(LAMPS) as *mut usize;
            if *note == was.address() as usize {
                *note = its as usize;
            }
        }
        GIVEN.store(its as usize, Relaxed);
        c.stage(Stage::Compute).constants[0] = Buffer::constants(its as u64, SIZE as u32);
        c.run(groups);
        c.stage(Stage::Compute).constants[0] = was;
        true
    });
    if !done {
        c.run(groups);
    }
}

theirs! {
    card_give: 0x62770, fn(usize, usize);
}
for_game! {
    /// The engine's lamps begin: their memory, the tiles' lists among it.
    fn lamps_new(o: usize) {
        own::lamps_new()(o);
        TILES.store(ITS_TILES, Relaxed);
        let (_, (width, height)) = crate::display::sizes();
        room_for(width, height);
    }
    /// The planes between the tiles of a view, columns and rows, and how many tiles there are each way.
    #[allow(clippy::too_many_arguments)]
    fn planes(view: usize, part: usize, side: u32, whole: usize, most_columns: i32, columns: *mut Plane, most_rows: i32, rows: *mut Plane, across: *mut u32, down: *mut u32) {
        let its = [(columns, most_columns), (rows, most_rows)];
        if its.iter().zip(ITS_MOST).any(|(t, n)| t.0.is_null() || t.1 as usize != n) {
            return own::planes()(view, part, side, whole, most_columns, columns, most_rows, rows, across, down);
        }
        TABLES.with(|t| {
            let t = &mut *t.borrow_mut();
            t.planes.iter_mut().for_each(|p| p.resize(MOST, [0.0; 4]));
            let (mut x, mut y) = (0u32, 0u32);
            let [c, r] = &mut t.planes;
            own::planes()(view, part, side, whole, MOST as i32, c.as_mut_ptr(), MOST as i32, r.as_mut_ptr(), &mut x, &mut y);
            t.count = [x as usize + 1, y as usize + 1];
            // SAFETY: the engine's own room, for as many as it says.
            unsafe {
                for ((to, _), (from, n)) in its.into_iter().zip(t.planes.iter().zip(ITS_MOST)) {
                    std::ptr::copy_nonoverlapping(from.as_ptr(), to, n);
                }
                across.as_mut().into_iter().for_each(|a| *a = x);
                down.as_mut().into_iter().for_each(|d| *d = y);
            }
        })
    }
}
ours! {
    lamps_new (also): 0x1905a0, fn(usize), lamps_new;
    planes (also): 0x18ed50, fn(usize, usize, u32, usize, i32, *mut Plane, i32, *mut Plane, *mut u32, *mut u32), planes;
}
