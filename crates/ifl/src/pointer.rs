//! The mouse's pointer in the game's own menus.
//!
//! The engine's menus know items and a focus, but this game's scripts keep both for themselves: they get "up", "down", "yes" and the like as events
//! (0x1c171790263761f2, by 0x2e89d0) and move a mark. So the pointer works them the same way, by what can be seen of them:
//!
//! * **What a button's sign stands on can be clicked** ("(X) Confirm", "(O) Back", the pages beside a page): every text of the open menu that has a sign in it is
//!   that button.
//! * **Rows**: what is under the pointer becomes the chosen one by as many "up"s or "down"s as lie between it and the mark, all at once. The mark is a colour (the
//!   title: orange among half white ones), a cut-out that slides over the rows (the page of options, whose rows are there twice), or a thing of its own
//!   (`ui_cursor`: the upgrades and the challenges).
//! * A click on the chosen one confirms it; on a value it takes the next one, on a bar it sets it.
//!
//! The scripts do at once what they are told, but their mark takes 0.15 to 0.2 s to slide to where it belongs. So what the pointer chose last is remembered (`Chosen`), and the mark is put there right
//! away (`placed`): the choice follows the pointer from frame to frame. (Until 2026-12-26 nothing new was chosen before the mark had come to rest, and the author saw it trail behind the mouse.) Only
//! where somebody else chose, by keys or a controller, does the mark itself say which one it is. Everything here runs on the game's main thread, before the engine works its menu.

use crate::pads;
use crate::{menus, sounds};
use host::{for_game, ours, theirs};
use pages::Rect;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

fn get<T: Copy>(at: usize) -> T {
    // SAFETY: a field of an object of the engine's, or a word of its data.
    unsafe { (at as *const T).read_unaligned() }
}
// (`event`: runs an object's script for something that happened: the object, what, nought, how many things to tell, those, nought.)
theirs! {
    event: 0xbca80, fn(usize, u64, u32, u32, *const [*const u64; 2], usize) -> usize;
    strong: 0x637f50, fn(usize, i32) -> f32;
    stands: 0x68d7f0, fn(*mut [[f32; 4]; 4], usize) -> usize;
}
const PRESSED: u64 = 0x1c17_1790_2637_61f2;
/// What the scripts call what was pressed (the engine's number of a word: times 101 for each letter).
const fn word(w: &str) -> u64 {
    let (b, mut n, mut i) = (w.as_bytes(), 0u64, 0);
    while i < b.len() {
        n = n.wrapping_mul(101).wrapping_add(b[i] as u64);
        i += 1;
    }
    n
}
const UP: u64 = word("up");
const DOWN: u64 = word("down");
const LEFT: u64 = word("left");
const RIGHT: u64 = word("right");
const YES: u64 = word("yes");
/// Tells the menu's script that these were pressed, one after another; only the last one is heard.
fn press(menu: usize, what: &[u64]) {
    for (i, w) in what.iter().enumerate() {
        sounds::QUIET.store(i + 1 < what.len(), Relaxed);
        // (From any item: this game's menus have none.)
        let from = u64::MAX;
        let told: [*const u64; 2] = [w, &from];
        theirs::event()(menu, PRESSED, 0, 2, &told, 0);
    }
    sounds::QUIET.store(false, Relaxed);
}

/// The same as buttons that are tapped, for a page whose script looks at the pad itself instead of waiting to be told (the page of options).
fn tap(what: &[u64]) {
    use pads::button;
    let one = |w: &u64| match *w {
        UP => button::UP,
        DOWN => button::DOWN,
        LEFT => button::LEFT,
        RIGHT => button::RIGHT,
        _ => pads::confirm(),
    };
    pads::tap(&what.iter().map(one).collect::<Vec<_>>());
}
/// Names of things on the pause menu's pages.
const MAP: u64 = 0xd398_e167_ac26_a293;
const POWERS: u64 = 0xdbd7_d69b_8dd6_39e9;
const CHALLENGES: u64 = 0x3ba8_2530_f95f_9a65;
/// The page of options: the rows that are cut out where the mark is; a row to press, one with values, one with a bar.
pub const MARKED: u64 = 0x7b45_253d_e5e0_1045;
const ROWS: [(u64, Kind); 3] = [(0x8283_4ad6_9c0b_64b8, Kind::Press), (0x7dcc_9708_afae_190b, Kind::Values), (word("ui_options_slider"), Kind::Bar)];
/// The mark that is a thing; the fields of the upgrades; the places among the challenges.
const MARK: u64 = 0x11bd_7097_35e9_3de7;
const FIELD: u64 = 0x3b4a_197f_2322_c6b7;
const PLACE: u64 = 0x0948_ab55_2965_53bb;
/// The text of a place nobody has been to yet: it can't be chosen.
const UNKNOWN: u64 = word("u_pause_training_unknown");
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Press,
    Values,
    Bar,
}

/// The pointer: where, whether it moved since a row was last chosen by it, its button (went down just now; is down).
struct Pointer {
    at: Option<[f32; 2]>,
    moved: bool,
    click: bool,
    held: bool,
    /// The mark at the last look, and how many looks it has stood still.
    mark: [f32; 2],
    still: u32,
    chosen: Option<Chosen>,
    /// The bar that is being pulled (its row's thing), and the step it was set to last.
    pulls: Option<(usize, i32)>,
    /// The map: the place in the world that was taken hold of, where the pointer was then, and whether it has moved since (else it is a click).
    grabs: Option<([f32; 2], [f32; 2], bool)>,
    /// The place in the world the map's cursor is on its way to.
    goes: Option<[f32; 2]>,
}
static POINTER: Mutex<Pointer> =
    Mutex::new(Pointer { at: None, moved: false, click: false, held: false, mark: [0.0; 2], still: 0, chosen: None, pulls: None, grabs: None, goes: None });
/// What the scripts were told to choose last, for the pointer: on which page, among how many, which one (from the top), and when.
#[derive(Clone, Copy, Debug)]
struct Chosen {
    page: usize,
    of: usize,
    row: usize,
    since: std::time::Instant,
}
/// So long the mark may still be on its way after that. (In rest somewhere else later on, it was somebody else, or the script didn't do it.)
const SLIDES: std::time::Duration = std::time::Duration::from_millis(400);
impl Chosen {
    /// Which row is the chosen one: as it was told, unless the mark, by itself, has come to rest at another one since. None: that can't be said now.
    fn row(this: &mut Option<Chosen>, page: usize, of: usize, rests_at: Option<usize>) -> Option<usize> {
        if let Some(c) = this
            && (c.page, c.of) == (page, of)
            && (c.since.elapsed() < SLIDES || rests_at.is_none_or(|r| r == c.row))
        {
            return Some(c.row);
        }
        *this = None;
        rests_at
    }
}
/// The thing that is the mark on the page that is open, and the row it is to be at while the pointer chooses.
#[derive(Clone, Copy)]
struct Mark {
    thing: usize,
    row: usize,
    /// Where that row was when it was last brought up to date, and in which frame. (Nobody looks at the row by itself: it may be gone.)
    at: [f32; 2],
    frame: u64,
    /// It is the cut-out over the row (its lower and its upper edge, in parts of half the screen's height); else it stands where the row does.
    cut: bool,
    /// It stands beside its row, as far to the side as the script has it (the challenges); else on it (the upgrades, whose rows stand beside each other too).
    beside: bool,
    /// Where the script had it last, and what was put there instead.
    wants: [f32; 2],
    put: [f32; 2],
}
static MARKS: Mutex<Option<Mark>> = Mutex::new(None);
impl Mark {
    /// Where those two numbers stand: of the cut-out in the thing itself, else in its first joint, which the engine has just worked out and draws it by.
    fn field(thing: usize, cut: bool) -> [usize; 2] {
        let joints: usize = get(thing + 0x288);
        match cut {
            true => [thing + 0x514, thing + 0x51c],
            false if joints != 0 && get::<i32>(thing + 0x290) > 0 => [joints + 48, joints + 52],
            false => [thing + 0x190, thing + 0x194],
        }
    }
    /// It has been brought up to date: what the script wants is remembered, and it stands at its row.
    fn placed(&mut self) {
        let at = Mark::field(self.thing, self.cut);
        let now = at.map(get::<f32>);
        if (0..2).any(|k| now[k].to_bits() != self.put[k].to_bits()) {
            self.wants = now;
        }
        let row = self.at;
        self.put = if self.cut {
            let half = (self.wants[1] - self.wants[0]) * 0.5;
            [row[1] / 540.0 - half, row[1] / 540.0 + half]
        } else {
            [if self.beside { self.wants[0] } else { row[0] }, row[1]]
        };
        // (All of its joints go along.)
        let joints = if self.cut { 0 } else { get::<i32>(self.thing + 0x290).clamp(0, 64) as usize };
        let by: [f32; 2] = std::array::from_fn(|k| self.put[k] - now[k]);
        for j in 1..joints {
            (0..2).for_each(|k| put(at[k] + j * 64, get::<f32>(at[k] + j * 64) + by[k]));
        }
        (0..2).for_each(|k| put(at[k], self.put[k]));
    }
    /// Where the script has the mark: its own, where another place was put in there.
    fn wanted(thing: usize, cut: bool) -> [f32; 2] {
        let now = Mark::field(thing, cut).map(get::<f32>);
        match &*MARKS.lock().unwrap() {
            Some(m) if m.thing == thing && (0..2).all(|k| now[k].to_bits() == m.put[k].to_bits()) => m.wants,
            _ => now,
        }
    }
}
pub fn point(at: Option<[f32; 2]>) {
    let mut p = POINTER.lock().unwrap();
    p.moved |= at.is_some() && at != p.at;
    p.at = at;
}
pub fn click(down: bool) {
    let mut p = POINTER.lock().unwrap();
    p.click |= down;
    p.held = down;
}

/// Where a thing is, in the units of the menu it hangs on: as if that had the game's own size.
fn place_of(o: usize) -> [f32; 2] {
    let size = menus::size_of(o);
    get::<[f32; 2]>(o + 0x190).map(|v| v / size)
}
/// The things on `on` (at any depth) with one of these names.
fn on(top: usize, name: u64) -> Vec<usize> {
    let hangs = |o: usize| std::iter::successors(Some(o), |o| Some(get::<usize>(o + 0x38)).filter(|p| *p != 0)).take(12).any(|o| o == top);
    menus::things(name).into_iter().filter(|o| hangs(*o)).collect()
}

/// A text of the open menu that can be seen.
struct Seen {
    at: Rect,
    colour: u32,
    size: f32,
    /// The console's button whose sign is in it; nothing but that sign.
    sign: Option<u32>,
    alone: bool,
}
/// All of them, on the menu `top` and what hangs on it, in its units.
fn seen(top: usize) -> Vec<Seen> {
    let mut out = Vec::new();
    let whole = menus::size_of(top);
    menus::each_text(|o, text| {
        let lines: i32 = get(text + 0x170);
        if lines < 1 || !std::iter::successors(Some(o), |o| Some(get::<usize>(o + 0x38)).filter(|p| *p != 0)).take(12).any(|o| o == top) {
            return;
        }
        if theirs::strong()(o, get(text + 0xec)) < 0.3 {
            return;
        }
        let mut m = [[0f32; 4]; 4];
        theirs::stands()(&mut m, text);
        let [left, low, right, high]: [f32; 4] = get(text + 0x214);
        let (wide, line, size): (f32, f32, f32) = (get(text + 0x188), get(text + 0x190), get(text + 0x194));
        let x = match get::<i32>(text + 0x1cc) {
            0 => left,
            1 => (left + right - wide) * 0.5,
            _ => right - wide,
        };
        let tall = (line * lines as f32).max(high - low);
        let y = (low + high) * 0.5;
        let words = menus::words(text);
        let signs: Vec<u32> = words.chars().map(|c| c as u32).filter(|c| (0xf080..0xf0f0).contains(c)).collect();
        let at = |p: [f32; 2]| [p[0] * m[0][0] + p[1] * m[1][0] + m[3][0], p[0] * m[0][1] + p[1] * m[1][1] + m[3][1]];
        let [a, b] = [at([x, y - tall * 0.5]), at([x + wide, y + tall * 0.5])].map(|p| p.map(|v| v / whole));
        out.push(Seen {
            at: Rect::new(a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])),
            colour: get(text + 0x1dc),
            size,
            // (Two signs are whichever button confirms and goes back in this copy.)
            sign: signs.first().and_then(|c| match c {
                0xf08e => Some(crate::pads::confirm()),
                0xf08f => Some(crate::pads::back()),
                c => crate::signs::button_of(*c),
            }),
            alone: words.chars().filter(|c| !c.is_whitespace()).count() == signs.len(),
        });
    });
    out
}
/// The button whose sign's text is under `p`. (A sign that stands alone takes the text beside it on its line along.)
fn button_under(l: &[Seen], p: [f32; 2]) -> Option<u32> {
    let wider = |r: &Rect, by: f32| Rect::new(r.left - by, r.bottom, r.right + by, r.top);
    l.iter().filter_map(|t| t.sign.map(|b| (t, b))).find_map(|(t, b)| {
        let mut hit = wider(&t.at, 10.0).has(p);
        if t.alone && !hit {
            let middle = (t.at.top + t.at.bottom) * 0.5;
            let near = |o: &&Seen| o.sign.is_none() && (o.at.bottom..o.at.top).contains(&middle) && !wider(&t.at, 60.0).and(&o.at).is_empty();
            hit = l.iter().filter(near).any(|o| wider(&o.at, 10.0).has(p));
        }
        hit.then_some(b)
    })
}

/// So many "up"s or "down"s.
fn steps(from: usize, to: usize) -> Vec<u64> {
    vec![if to > from { DOWN } else { UP }; from.abs_diff(to)]
}
/// The way from one field to another as the scripts go: up and down within a column, sideways to the nearest one of the next column.
fn way(fields: &[[f32; 2]], from: usize, to: usize) -> Option<Vec<u64>> {
    let near = |a: f32, b: f32| (a - b).abs() < 20.0;
    let next = |i: usize, way: u64| -> Option<usize> {
        let p = fields[i];
        let sideways = way == LEFT || way == RIGHT;
        let sign = if way == LEFT || way == DOWN { -1.0 } else { 1.0 };
        let ahead = |q: &[f32; 2]| if sideways { (q[0] - p[0]) * sign > 20.0 } else { near(q[0], p[0]) && (q[1] - p[1]) * sign > 20.0 };
        let l: Vec<(usize, [f32; 2])> = fields.iter().copied().enumerate().filter(|(_, q)| ahead(q)).collect();
        if !sideways {
            return l.into_iter().min_by(|a, b| (a.1[1] - p[1]).abs().total_cmp(&(b.1[1] - p[1]).abs())).map(|x| x.0);
        }
        let column = l.iter().map(|x| x.1[0]).min_by(|a, b| (a - p[0]).abs().total_cmp(&(b - p[0]).abs()))?;
        l.into_iter().filter(|x| near(x.1[0], column)).min_by(|a, b| (a.1[1] - p[1]).abs().total_cmp(&(b.1[1] - p[1]).abs())).map(|x| x.0)
    };
    let mut came: Vec<Option<(usize, u64)>> = vec![None; fields.len()];
    let mut line = std::collections::VecDeque::from([from]);
    while let Some(i) = line.pop_front() {
        if i == to {
            let mut l = Vec::new();
            let mut k = to;
            while k != from {
                let (b, w) = came[k]?;
                l.push(w);
                k = b;
            }
            l.reverse();
            return Some(l);
        }
        for w in [LEFT, RIGHT, UP, DOWN] {
            if let Some(k) = next(i, w).filter(|k| *k != from && came[*k].is_none()) {
                came[k] = Some((i, w));
                line.push_back(k);
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// The list on the page of options. Its script scrolls so that the chosen row is about in the middle, so under a pointer the rows would run away: choosing one moves
// the list, which puts another one under the pointer. While the pointer is in use the list stays where it is, and goes by the wheel; keys and a controller have
// it as it was.

/// The list (its second joint goes up with the script's scrolling), and the page (its third joint is the mark at the side that says how far down it is).
const LIST: u64 = 0xffbd_6b92_06f5_3740;
struct Scroll {
    /// How far the list has gone up for the pointer. None: as the script has it.
    mine: Option<f32>,
    /// What the script wants, and what was put there last, on the screen: of the list, and of the mark at the side. (The cut-out over the chosen row the script brings to where
    /// that row is, so it comes right by itself.)
    list: [f32; 2],
    side: [f32; 2],
    /// How far it can go up.
    most: f32,
}
static SCROLL: Mutex<Scroll> = Mutex::new(Scroll { mine: None, list: [0.0; 2], side: [0.0; 2], most: 464.0 });
/// The mark at the side: where it is while the list is at its beginning, and by how much it goes down for each unit the list goes up (measured: 266.8 for 163).
const SIDE: [f32; 2] = [378.0, -1.637];
fn put<T>(at: usize, v: T) {
    // SAFETY: a field of an object of the engine's, on its main thread.
    unsafe { (at as *mut T).write_unaligned(v) }
}
/// What the script wants, if somebody else than us has written it since.
fn wanted(now: f32, kept: &mut [f32; 2]) -> f32 {
    if now.to_bits() != kept[1].to_bits() {
        kept[0] = now;
    }
    kept[0]
}
/// An object of the menus has been brought up to date (every one of them, each frame): the list and the mark at its side are put where the pointer wants them.
pub fn placed(o: usize) {
    {
        let mut l = MARKS.lock().unwrap();
        let now = crate::display::frames();
        if let Some(m) = &mut *l {
            if m.row == o {
                (m.at, m.frame) = (get(o + 0x190), now);
            }
            if m.thing == o {
                // (Another page: the row isn't there any more.)
                if now > m.frame + 3 { *l = None } else { m.placed() }
            }
        }
    }
    let mut s = SCROLL.lock().unwrap();
    let name = menus::name_of(o);
    let joint = |n: usize| get::<usize>(o + 0x288) + n * 64 + 52;
    let size = menus::size_of(o);
    if name == LIST {
        let wants = wanted(get(joint(1)), &mut s.list);
        let to = s.mine.map_or(wants, |m| m * size);
        s.list[1] = to;
        put(joint(1), to);
    } else if name == menus::OPTIONS && get::<i32>(o + 0x290) > 2 {
        SEEN.store(place_of(o)[0].abs() < 4.0, Relaxed);
        let wants = wanted(get(joint(2)), &mut s.side);
        let to = s.mine.map_or(wants, |m| (SIDE[0] + m * SIDE[1]) * size);
        s.side[1] = to;
        put(joint(2), to);
    }
}
/// The page of options is the one that is seen.
static SEEN: AtomicBool = AtomicBool::new(false);
/// Whether the wheel is for what is seen, and no key like the others: the port's own pages; the page of options while the pointer is in use on it; the long list beside the challenges; the map.
pub fn takes_wheel() -> bool {
    let theirs = || SEEN.load(Relaxed) && SCROLL.lock().unwrap().mine.is_some() || shown(1);
    (crate::pages::open() || menus::open() && theirs() || zoomable()) && !pads::waits()
}
/// The wheel over one of the game's own.
pub fn wheel(by: f32) {
    if zoomable() {
        let mut z = ZOOMS.lock().unwrap();
        *z = (*z + by * NOTCH).clamp(-6.0 * NOTCH, 6.0 * NOTCH);
        return;
    }
    if shown(1) {
        LISTED_NOW.lock().unwrap().wheel -= by * ENTRY;
        return;
    }
    let mut s = SCROLL.lock().unwrap();
    if let Some(m) = s.mine {
        s.mine = Some((m - by * 92.0).clamp(0.0, s.most));
    }
}
/// Keys or a controller choose another row: the list is the script's again, and so is the mark.
pub fn let_go() {
    SCROLL.lock().unwrap().mine = None;
    *MARKS.lock().unwrap() = None;
    if let Ok(mut p) = POINTER.try_lock() {
        p.chosen = None;
    }
}

// ---------------------------------------------------------------------------
// The long list of what there is to achieve, beside the page of challenges. Its script puts it on by a speed of its own that follows the right stick, in units *a frame*: right at the console's 30, and
// the only loop in all of the game's scripts that goes by the frame instead of by time (`tools/re/byframe.py`). It takes that speed from a function of the game's (0x30e870, a number that goes on towards
// another) with four numbers nobody else gives it; there it gets as much of its way as the frame is long. The wheel moves the list as well.

/// Those numbers: how much quicker it may get in a second, and how soon it follows.
const LISTED: [f32; 4] = [100.0, 0.0, 0.05, 0.0];
/// How far a notch of the wheel moves it: an entry.
const ENTRY: f32 = 122.0;
struct Listed {
    /// Its speed in units for a thirtieth of a second, and what the script was given last.
    speed: f32,
    gave: f32,
    /// What the wheel still wants, in units down.
    wheel: f32,
}
static LISTED_NOW: Mutex<Listed> = Mutex::new(Listed { speed: 0.0, gave: 0.0, wheel: 0.0 });
impl Listed {
    /// Its next step in units, for a frame so long: from what the script holds of the last one, by the game's own next speed.
    fn step(&mut self, holds: f32, long: f32, next: impl FnOnce(f32) -> f32) -> f32 {
        let share = (long * 30.0).max(1e-4);
        // (What isn't the step it was given: it has begun anew.)
        let speed = if holds.to_bits() == self.gave.to_bits() { self.speed } else { holds / share };
        self.speed = next(speed);
        let by = self.wheel * (1.0 - (-long / 0.06).exp());
        self.wheel -= by;
        self.gave = self.speed * share + by;
        self.gave
    }
}

// ---------------------------------------------------------------------------
// The map. Its cursor stays in the middle and the map goes by under it, by the left stick: the script adds the stick's way to the place it looks at. So it is
// brought to a place by a stick that is pushed as far as that is away, further than a hand could.

/// For how many seconds the wheel still pushes the right stick, which zooms the map: up (closer) is more. And how long a notch does.
static ZOOMS: Mutex<f32> = Mutex::new(0.0);
const NOTCH: f32 = 0.12;
/// The frame in which the map was last seen, and the page of challenges. (Looked for in every eighth: it means going through all things of the menus and the HUD.)
static ON: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(u64::MAX) }; 2];
fn shown(page: usize) -> bool {
    ON[page].load(Relaxed).checked_add(20).is_some_and(|f| crate::display::frames() < f)
}
fn zoomable() -> bool {
    shown(0)
}
fn look_for_pages() {
    let now = crate::display::frames();
    if now % 8 == 0 && menus::top_name() == menus::PAUSE {
        for (page, on) in [MAP, CHALLENGES].into_iter().zip(&ON) {
            if menus::thing(page).is_some_and(|o| place_of(o)[0].abs() < 4.0) {
                on.store(now, Relaxed);
            }
        }
    }
}
/// The left stick for the next look, if the map is to go somewhere (right and up are more; 1 is all the way in).
static STICK: Mutex<Option<[f32; 2]>> = Mutex::new(None);
/// What the map's middle goes in a second with the stick all the way in, in the menus' units (measured: 39,000 cm at 37,500 to half its width); it comes to that
/// speed, and to rest again, in a tenth of a second.
const MAP_SPEED: f32 = 730.0;
/// How fast it is to go with so much of the way left: so that it can come to rest in time, and no quicker than a part of the way a second near the end.
fn map_quick(left: f32) -> f32 {
    const BRAKES: f32 = 4500.0;
    (2.0 * BRAKES * left).sqrt().min(9.0 * left)
}
/// Where the map can be seen.
const MAP_AT: Rect = Rect::new(-903.0, -392.0, 494.0, 408.0);
/// The map that is shown: which way is up on it, how many units a centimetre takes, and the place in its middle.
struct Map {
    way: f32,
    scale: f32,
    middle: [f32; 2],
    cursor: [f32; 2],
}
impl Map {
    fn now() -> Option<Map> {
        let map: usize = get(host::at(0x8220878));
        let cursor = menus::thing(word("ui_pause_map_cursor"))?;
        (map != 0).then(|| Map { way: get(map + 0x5e4), scale: get::<i32>(map + 0x5fc) as f32 / (2.0 * get::<f32>(map + 0x5e0)), middle: get(map + 0x5d0), cursor: place_of(cursor) })
    }
    /// From a way on the screen to the same in the world, and back.
    fn world(&self, d: [f32; 2]) -> [f32; 2] {
        let (s, c) = self.way.sin_cos();
        [(d[0] * s + d[1] * c) / self.scale, (-d[0] * c + d[1] * s) / self.scale]
    }
    fn screen(&self, w: [f32; 2]) -> [f32; 2] {
        let (s, c) = self.way.sin_cos();
        [(w[0] * s - w[1] * c) * self.scale, (w[0] * c + w[1] * s) * self.scale]
    }
    fn place(&self, at: [f32; 2]) -> [f32; 2] {
        let d = self.world([at[0] - self.cursor[0], at[1] - self.cursor[1]]);
        [self.middle[0] + d[0], self.middle[1] + d[1]]
    }
}
/// The place in the world under a point of the open map (in the units of the screen's height).
pub fn on_the_map(at: [f32; 2]) -> Option<[f32; 2]> {
    Map::now().map(|m| m.place(at.map(|v| v / menus::size())))
}
fn map_goes(p: &mut Pointer, at: [f32; 2], click: bool) {
    let Some(m) = Map::now() else { return };
    if click && MAP_AT.has(at) {
        p.grabs = Some((m.place(at), at, false));
        p.goes = None;
    }
    if let Some((place, from, moved)) = p.grabs {
        let far = (at[0] - from[0]).hypot(at[1] - from[1]) > 8.0;
        if !p.held {
            p.grabs = None;
            if !moved {
                // A click: on the cursor it is the button that confirms, elsewhere the cursor comes there.
                if (at[0] - m.cursor[0]).hypot(at[1] - m.cursor[1]) < 24.0 { tap(&[YES]) } else { p.goes = Some(place) }
            }
        } else if far || moved {
            p.grabs = Some((place, from, true));
            // What was taken hold of stays under the pointer.
            let under = m.place(at);
            p.goes = Some([m.middle[0] + place[0] - under[0], m.middle[1] + place[1] - under[1]]);
        }
    }
    if let Some(to) = p.goes {
        let d = m.screen([to[0] - m.middle[0], to[1] - m.middle[1]]);
        let left = d[0].hypot(d[1]);
        if left < 1.5 {
            p.goes = None;
        } else {
            *STICK.lock().unwrap() = Some(d.map(|v| v / left * map_quick(left) / MAP_SPEED));
        }
    }
}
for_game! {
    /// A pad's bytes become the engine's numbers: of the left stick, right at +8, up at +0xc, how far at +0x10.
    fn sticks(pad: usize) {
        own::sticks()(pad);
        look_for_pages();
        if let Some([x, y]) = STICK.lock().unwrap().take() {
            // SAFETY: the engine's own pad, on the thread that has just written it.
            unsafe { ((pad + 8) as *mut [f32; 3]).write_unaligned([x, y, x.hypot(y)]) };
        }
        let mut z = ZOOMS.lock().unwrap();
        if *z != 0.0 {
            let way = z.signum();
            // (By the clock that goes on in menus; the last of it in as much of a frame as is left.)
            let long = get::<f32>(host::at(0xf297d8)).max(1e-4);
            let share = (z.abs() / long).min(1.0);
            *z = if share < 1.0 || !zoomable() { 0.0 } else { *z - way * long };
            put(pad + 0x14, [0.0, way * share, share]);
        }
    }
}
ours! {
    sticks (also): 0x2a7780, fn(usize), sticks;
    smooth (also): 0x30e870, fn(usize, usize), smooth;
}
for_game! {
    /// A script's number goes on towards another: the answer, then what it is, what it is to be, how long the frame lasts, and four numbers for how.
    fn smooth(script: usize, told: usize) {
        let [_, holds, _, long, how @ ..]: [f32; 8] = get(told);
        if how != LISTED {
            return own::smooth()(script, told);
        }
        let mut l = LISTED_NOW.lock().unwrap();
        let step = l.step(holds, long, |speed| {
            put(told + 4, speed);
            own::smooth()(script, told);
            get(told)
        });
        put(told, step);
    }
}

/// Before the engine works its menu.
pub fn look(menu: usize) {
    let mut p = POINTER.lock().unwrap();
    // (Everything here goes by the units of the menu that is open: as if it had the game's own size.)
    let size = menus::size_of(menu);
    let Some(at) = p.at.map(|p| p.map(|v| v / size)) else { return };
    let click = std::mem::take(&mut p.click);
    if !(p.moved || click || p.held || p.goes.is_some() || p.grabs.is_some()) || get::<i32>(menu + 0x670) > 0 {
        return;
    }
    // (What was tapped for it is still under way.)
    if pads::taps() {
        p.click = click;
        return;
    }
    let here = |name: u64| menus::thing(name).filter(|o| place_of(*o)[0].abs() < 4.0);
    // (Another page came before the map had got there.)
    if (p.grabs.is_some() || p.goes.is_some()) && here(MAP).is_none() {
        (p.grabs, p.goes) = (None, None);
    }
    // (The map first, once it was taken hold of or is on its way.)
    if (p.grabs.is_some() || p.goes.is_some()) && menus::top_name() == menus::PAUSE && here(MAP).is_some() {
        map_goes(&mut p, at, false);
        if !click {
            p.moved = false;
            return;
        }
    }
    let l = seen(menu);
    // (For tests, with `IFL_POINTER=1`: what it sees.)
    static TELLS: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("IFL_POINTER").is_ok_and(|v| v == "1"));
    let tells = *TELLS;
    if let Some(b) = button_under(&l, at) {
        if tells {
            crate::say!("pointer at {at:?}: the button {b:x}");
        }
        p.moved = false;
        if click {
            pads::tap(&[b]);
        }
        return;
    }
    // Which rows there are, which is marked, and which one is under the pointer.
    let (mut rows, mut mark, mut kinds): (Vec<[f32; 2]>, Option<[f32; 2]>, Vec<(usize, Kind)>) = (Vec::new(), None, Vec::new());
    // (The things that are the rows, the one that is the mark, and what they are all on.)
    let (mut things, mut mark_is, mut all_on): (Vec<usize>, Option<(usize, bool)>, usize) = (Vec::new(), None, menu);
    // (How far from a row's middle the pointer may be.)
    let mut half = [60.0f32, 23.0];
    let mut fields = false;
    if menus::top_name() == menus::PAUSE {
        if let Some(page) = here(menus::OPTIONS) {
            if let Some(m) = on(page, MARKED).first() {
                for (name, kind) in ROWS {
                    for o in on(*m, name) {
                        rows.push([place_of(o)[0], place_of(o)[1]]);
                        kinds.push((o, kind));
                        things.push(o);
                    }
                }
                // (From here on the list is the pointer's; its last row comes up to 340 below the middle, as the script has it.)
                {
                    let mut s = SCROLL.lock().unwrap();
                    if p.moved && s.mine.is_none() {
                        s.mine = Some(s.list[1] / size);
                    }
                    let lowest = rows.iter().map(|r| r[1]).fold(0.0f32, f32::min) - s.list[1] / size;
                    s.most = (-lowest - 340.0).max(0.0);
                }
                // (The cut-out, in parts of the screen's height from its middle.)
                let [low, high] = Mark::wanted(*m, true);
                mark = Some([rows.first().map_or(0.0, |r| r[0]), (low + high) * 270.0 / size]);
                (mark_is, all_on) = (Some((*m, true)), page);
                half = [430.0, 23.0];
            }
        } else if let Some(page) = here(POWERS) {
            things = on(page, FIELD);
            rows = things.iter().map(|o| place_of(*o)).collect();
            mark_is = on(page, MARK).first().map(|o| (*o, false));
            mark = mark_is.map(|m| Mark::wanted(m.0, false).map(|v| v / size));
            all_on = page;
            half = [40.0, 50.0];
            fields = true;
        } else if let Some(page) = here(CHALLENGES) {
            let unknown = |o: usize| menus::texts_of(o).iter().any(|t| get::<u64>(*t + 0x1a0) == UNKNOWN);
            things = on(page, PLACE).into_iter().filter(|o| !unknown(*o)).collect();
            rows = things.iter().map(|o| place_of(*o)).collect();
            mark_is = on(page, MARK).first().map(|o| (*o, false));
            mark = mark_is.map(|m| Mark::wanted(m.0, false).map(|v| v / size)).map(|m| [rows.first().map_or(m[0], |r| r[0]), m[1]]);
            all_on = page;
            half = [130.0, 22.0];
        } else if here(MAP).is_some() {
            map_goes(&mut p, at, click);
            p.moved = false;
            return;
        }
    } else {
        // The title and the like: rows of one size, the chosen one orange.
        const CHOSEN: u32 = 0xff0c_b2ff;
        const OTHER: u32 = 0x80ff_ffff;
        if let Some(c) = l.iter().find(|t| t.colour == CHOSEN && l.iter().any(|o| o.colour == OTHER && o.size == t.size)) {
            let of: Vec<&Seen> = l.iter().filter(|t| t.size == c.size && matches!(t.colour, CHOSEN | OTHER)).collect();
            let m = |t: &Seen| [(t.at.left + t.at.right) * 0.5, (t.at.top + t.at.bottom) * 0.5];
            rows = of.iter().map(|t| m(t)).collect();
            mark = Some(m(c));
            half = [130.0, 30.0];
        }
    }
    let Some(mark) = mark.filter(|_| !rows.is_empty()) else {
        p.moved = false;
        return;
    };
    if !fields {
        let mut order: Vec<usize> = (0..rows.len()).collect();
        order.sort_by(|a, b| rows[*b][1].total_cmp(&rows[*a][1]));
        rows = order.iter().map(|i| rows[*i]).collect();
        if !kinds.is_empty() {
            kinds = order.iter().map(|i| kinds[*i]).collect();
        }
        if !things.is_empty() {
            things = order.iter().map(|i| things[*i]).collect();
        }
    }
    // (It slides: only at rest it says by itself which one is chosen.)
    p.still = if (0..2).all(|k| (p.mark[k] - mark[k]).abs() < 0.6) { p.still + 1 } else { 0 };
    p.mark = mark;
    let nearest = |q: [f32; 2], most: [f32; 2]| {
        rows.iter().enumerate().filter(|(_, r)| (0..2).all(|k| (r[k] - q[k]).abs() <= most[k])).min_by(|a, b| {
            let far = |r: &[f32; 2]| (0..2).map(|k| (r[k] - q[k]).powi(2)).sum::<f32>();
            far(a.1).total_cmp(&far(b.1))
        }).map(|x| x.0)
    };
    // A bar that is pulled goes on wherever the pointer is.
    if let Some((o, was)) = p.pulls {
        if !p.held {
            p.pulls = None;
        } else if kinds.iter().any(|k| k.0 == o) {
            let to = bar_step(at[0]);
            if to != was {
                p.pulls = Some((o, to));
                tap(&vec![if to > was { RIGHT } else { LEFT }; to.abs_diff(was) as usize]);
            }
            return;
        }
    }
    if tells {
        crate::say!("pointer at {at:?}: mark {mark:?} still {}, rows {rows:?}, on {:?}, under {:?}, chosen {:?}", p.still, nearest(mark, [30.0, 4.0]), nearest(at, half), p.chosen.map(|c| c.row));
    }
    let rests_at = if p.still >= 2 { nearest(mark, [30.0, 4.0]) } else { None };
    let under = nearest(at, half);
    let Some(now) = Chosen::row(&mut p.chosen, all_on, rows.len(), rests_at) else {
        // (On its way for somebody else: the click waits for it.)
        p.click = click;
        return;
    };
    let Some(to) = under else {
        p.moved = false;
        return;
    };
    // (A row that is only seen in part at the list's edge, or not at all, isn't under the pointer.)
    if !kinds.is_empty() && !(-392.0..406.0).contains(&at[1]) {
        p.moved = false;
        return;
    }
    if to != now && (p.moved || click) {
        p.moved = false;
        p.click = click;
        p.chosen = Some(Chosen { page: all_on, of: rows.len(), row: to, since: std::time::Instant::now() });
        // (The mark goes there at once.)
        if let Some((thing, cut)) = mark_is && let Some(&row) = things.get(to) {
            let mut l = MARKS.lock().unwrap();
            let (at, frame) = (get(row + 0x190), crate::display::frames());
            match &mut *l {
                Some(m) if m.thing == thing => (m.row, m.at, m.frame) = (row, at, frame),
                l => {
                    let is = Mark::field(thing, cut).map(get::<f32>);
                    *l = Some(Mark { thing, row, at, frame, cut, beside: !fields, wants: is, put: is });
                }
            }
        }
        let l = if fields { way(&rows, now, to).unwrap_or_default() } else { steps(now, to) };
        if kinds.is_empty() { press(menu, &l) } else { tap(&l) }
        return;
    }
    p.moved = false;
    if click && to == now {
        match kinds.get(now) {
            Some((_, Kind::Values)) => {
                // (The sign for left and right at the row's end is both.)
                tap(&[if (-84.0..-61.0).contains(&at[0]) { LEFT } else { RIGHT }])
            }
            Some((o, Kind::Bar)) => {
                // (Where it is now nobody says: down to nothing, then up.)
                let to = bar_step(at[0]);
                let mut l = vec![LEFT; BAR_STEPS as usize];
                l.extend(vec![RIGHT; to as usize]);
                tap(&l);
                p.pulls = Some((*o, to));
            }
            Some((_, Kind::Press)) => tap(&[YES]),
            None => press(menu, &[YES]),
        }
    }
}
/// The game's bars have ten steps, over a stretch of 256 units that ends 105 left of the middle.
const BAR_STEPS: i32 = 10;
fn bar_step(x: f32) -> i32 {
    (((x + 361.0) / 256.0 * BAR_STEPS as f32).round() as i32).clamp(0, BAR_STEPS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pads::button;
    #[test]
    fn words_have_the_engines_numbers() {
        assert_eq!((UP, DOWN, LEFT, RIGHT, YES), (0x2e99, 0x63593cc, 0x6b1c38b, 0x2c9982f82, 0x12fddd));
    }
    #[test]
    fn the_long_list_goes_as_far_at_every_rate() {
        // The game's own next speed, near enough: it follows what is wanted, and gets quicker by a hundred a second at most.
        let next = |speed: f32, wanted: f32, long: f32| speed + ((wanted - speed) * (1.0 - (-long / 0.05).exp())).clamp(-100.0 * long, 100.0 * long);
        let goes = |rate: u32, wheel: f32| {
            let mut l = Listed { speed: 0.0, gave: 0.0, wheel };
            let (mut at, mut holds, long) = (0.0, 0.0, 1.0 / rate as f32);
            for i in 0..2 * rate {
                // (The stick for a second.)
                let wanted = if wheel == 0.0 && i < rate { 38.0 } else { 0.0 };
                holds = l.step(holds, long, |s| next(s, wanted, long));
                at += holds;
            }
            at
        };
        let at_30 = goes(30, 0.0);
        assert!((1000.0..1300.0).contains(&at_30), "{at_30}");
        for rate in [60, 144, 240, 450] {
            assert!((goes(rate, 0.0) / at_30 - 1.0).abs() < 0.03, "{rate}: {}", goes(rate, 0.0));
        }
        // Three notches of the wheel, three entries.
        for rate in [30, 60, 240] {
            assert!((goes(rate, 3.0 * ENTRY) - 3.0 * ENTRY).abs() < 1.0, "{rate}: {}", goes(rate, 3.0 * ENTRY));
        }
    }
    #[test]
    fn a_way_through_the_fields() {
        // Three columns, the middle one shorter (as the upgrades are).
        let l = [[-818.0, 321.0], [-818.0, 210.0], [-818.0, 100.0], [-654.0, 321.0], [-654.0, 210.0], [-490.0, 321.0], [-490.0, 210.0], [-490.0, 100.0]];
        assert_eq!(way(&l, 0, 2), Some(vec![DOWN, DOWN]));
        assert_eq!(way(&l, 0, 3), Some(vec![RIGHT]));
        // Over the shorter column one comes out higher and goes down again.
        assert_eq!(way(&l, 2, 7).map(|w| w.len()), Some(3));
        assert_eq!(way(&l, 4, 4), Some(vec![]));
    }
    #[test]
    fn a_sign_alone_takes_the_text_beside_it_along() {
        let t = |l: f32, r: f32, sign: Option<u32>, alone: bool| Seen { at: Rect::new(l, 480.0, r, 520.0), colour: 0, size: 50.0, sign, alone };
        let l = [t(-900.0, -866.0, Some(button::L2), true), t(-840.0, -650.0, None, false), t(700.0, 760.0, Some(button::CIRCLE), false)];
        assert_eq!(button_under(&l, [-880.0, 500.0]), Some(button::L2));
        assert_eq!(button_under(&l, [-700.0, 500.0]), Some(button::L2));
        assert_eq!(button_under(&l, [-300.0, 500.0]), None);
        assert_eq!(button_under(&l, [730.0, 500.0]), Some(button::CIRCLE));
    }
    #[test]
    fn the_map_there_and_back() {
        // As measured: with the way 3.14 the stick to the right takes the middle to more y, down to more x.
        let m = Map { way: 3.14, scale: 1393.0 / 75_000.0, middle: [-47_111.0, -14_643.0], cursor: [-204.0, 7.0] };
        let right = m.world([100.0, 0.0]);
        assert!(right[1] > 5000.0 && right[0].abs() < 20.0, "{right:?}");
        assert!(m.world([0.0, -100.0])[0] > 5000.0);
        let back = m.screen(m.world([30.0, -70.0]));
        assert!((back[0] - 30.0).abs() < 0.01 && (back[1] + 70.0).abs() < 0.01);
        assert_eq!(m.place([-204.0, 7.0]), m.middle);
    }
    #[test]
    fn the_map_comes_to_rest() {
        // As the script goes on by the stick: to its speed within a tenth of a second, at frames of a thirtieth and of a hundredth of a second.
        for time in [1.0 / 30.0, 0.01] {
            let (mut left, mut speed, mut over) = (500.0f32, 0.0f32, 0.0f32);
            let mut frames = 0;
            while left.abs() > 1.5 || speed.abs() > 20.0 {
                let wants = map_quick(left.abs()) * left.signum();
                let most = MAP_SPEED / 0.1 * time;
                speed += (wants - speed).clamp(-most, most);
                left -= speed * time;
                over = over.max(-left);
                frames += 1;
                assert!(frames < 400, "{left} {speed}");
            }
            assert!(over < 6.0 && frames as f32 * time < 1.2, "{over} {frames}");
        }
    }
    #[test]
    fn a_bar_has_eleven_places() {
        assert_eq!((bar_step(-500.0), bar_step(-361.0), bar_step(-233.0), bar_step(-105.0), bar_step(0.0)), (0, 0, 5, 10, 10));
    }
}
