//! A test player that fights, and what the game writes on the screen meanwhile. (For lists of steps: nothing of this runs for a player.)
//!
//! `fight <seconds> [alive]`: for so long by the game's clock the hero aims at an enemy (L2; the camera is turned as the mouse turns it, as quickly as a hand),
//! fires (R2) while it is in front of her, steps to one side and the other, and goes on to the next one. Whether a shot hits and all that follows is the game's.
//! `play <seconds>`: the same, and where nobody is after her she goes where the mission's sign stands on the map (a leap, not a walk), and does what the prompt there asks for.
//! `alive`: hit points and neon are filled up each frame, so that a fight can go on for all its waves. `alive on|off` does that at any time.
//! `weaken <points>`: nobody who is after her has more hit points than that, so that a fight comes to its end sooner (0: as they are).
//! `face <x>,<y>,<z>` turns the view at a place with the mouse.
//! `words on`: every text and every number of the menus and the HUD goes into the log as it changes, with the game's clock.

use crate::pads::{NOW, Stand, button};
use crate::{menus, mouse, probe, say, steps};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};
use std::time::Instant;

fn get<T: Copy>(at: usize) -> T {
    // SAFETY: a field of an object of the engine's, or a word of its data, on its main thread between two frames.
    unsafe { (at as *const T).read_unaligned() }
}
fn put<T>(at: usize, v: T) {
    // SAFETY: as above.
    unsafe { (at as *mut T).write_unaligned(v) }
}
/// The game's clock 0, in 1/1440 s.
fn clock() -> i32 {
    get(host::at(0xf297a4))
}
/// The people: the engine's list of a class, the next one at +0x88.
pub const PEOPLE: usize = 0x18178 + 7 * 16;
mod at {
    /// In the world; hit points; hostile to the hero (0x3587b0); what it is at (0x358a40: 7 is dead).
    pub const THERE: usize = 0xe5;
    pub const POINTS: usize = 0xc14;
    pub const HOSTILE: usize = 0x1730;
    pub const DOES: usize = 0x1af8;
}
/// Those who are after her, alive, with where they are.
fn enemies() -> Vec<(usize, [f32; 3])> {
    alive(|o, _| get::<u32>(o + at::HOSTILE) & 1 != 0)
}
/// Guards who have done nothing yet, round a place where the mission wants somebody beaten: they are stronger than passers-by (35 hit points).
fn guards(place: [f32; 3]) -> Vec<(usize, [f32; 3])> {
    alive(|o, p| get::<f32>(o + 0xc10) > 50.0 && get::<u32>(o + at::HOSTILE) & 1 == 0 && p.iter().zip(place).map(|(a, b)| (a - b) * (a - b)).sum::<f32>() < 2500.0 * 2500.0)
}
fn alive(which: impl Fn(usize, &[f32; 3]) -> bool) -> Vec<(usize, [f32; 3])> {
    let mut o: usize = get(host::at(0x8187ec0) + PEOPLE);
    let mut l = Vec::new();
    for _ in 0..5000 {
        if o == 0 {
            break;
        }
        if get::<u8>(o + at::THERE) != 0 && get::<i32>(o + at::DOES) != 7 && get::<f32>(o + at::POINTS) > 0.0
            && let Ok(p) = probe::in_world(o)
            && which(o, &p)
        {
            l.push((o, p));
        }
        o = get(o + 0x88);
    }
    l
}

struct Fight {
    /// Seconds left, by the game's clock, and where that stood.
    left: f32,
    clock: i32,
    alive: bool,
    /// Who is aimed at, for how long, and what they had left.
    at: usize,
    on: f32,
    points: f32,
    /// Seconds since the last shot began; of the step to the side.
    shot: f32,
    side: f32,
    downs: u32,
    /// When the game's clock last went on.
    went: Instant,
    /// Whether she goes after the mission too: where its sign stood last, for how long she has been there, and for how long a button is held for a prompt.
    goals: bool,
    goal: [f32; 3],
    there: f32,
    held: f32,
    leaps: u32,
}
impl Fight {
    /// Nobody is near who is after her: what the mission wants.
    fn on(&mut self, hero: usize, me: [f32; 3], step: f32) -> Stand {
        let mut hands = Stand::REST;
        if let Some(asked) = crate::hand::asks() {
            if self.held == 0.0 {
                say!("play: a prompt asks for {asked:x} (frame {})", crate::display::frames());
            }
            self.held += step;
            if self.held % 1.6 < 1.2 {
                hands.buttons |= asked;
            }
            return hands;
        }
        self.held = 0.0;
        // (Looking through a drone's camera: for three seconds, then out of it.)
        if menus::things(FEED).into_iter().any(|o| menus::seen(o) > 0.5) {
            self.there += step;
            if self.there % 3.2 > 3.0 {
                hands.buttons |= button::CIRCLE;
            }
            return hands;
        }
        let Ok(goal) = probe::goal() else { return hands };
        let far = |a: &[f32; 3], b: &[f32; 3]| a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt();
        if far(&goal, &self.goal) > 200.0 {
            say!("play: the goal is at {:.0},{:.0},{:.0}, {:.0} m away (frame {})", goal[0], goal[1], goal[2], far(&goal, &me) / 100.0, crate::display::frames());
            (self.goal, self.there) = (goal, 0.0);
        }
        self.there += step;
        // (A second for whatever begins there; then every twenty seconds once more, from another side. Where something is to be opened or used she stands where it is done.)
        let turn = (self.there / 20.0) as i32;
        let sign = crate::menus::sign_there().filter(|(s, _)| far(s, &goal) < 1500.0);
        let use_at = sign.map(|(s, n)| [s[0] + n[0] * 150.0, s[1] + n[1] * 150.0, me[2] + 5.0]).or_else(|| probe::use_button(goal, 1500.0)).filter(|_| turn % 2 == 0);
        if (use_at.is_some_and(|p| far(&p, &me) > 60.0) || far(&goal, &me) > 400.0) && self.there % 20.0 > 1.0 && self.there % 20.0 < 1.0 + step * 1.5 {
            let to = use_at.unwrap_or([goal[0] + [0.0, 250.0, -250.0, 0.0, 0.0][turn as usize % 5], goal[1] + [0.0, 0.0, 0.0, 250.0, -250.0][turn as usize % 5], goal[2] + 60.0]);
            self.leaps += 1;
            if let Err(e) = probe::put_facing(hero, to, sign.map_or(goal, |s| s.0)) {
                say!("play: {e}");
            }
        }
        // (What may be wanted there, one after another: nothing but to be there, to fire at it, to strike it, the neon's heavy attack.)
        let press = self.there % 0.5 < 0.15;
        match (self.there % 20.0) as i32 {
            8..=10 => {
                (hands.buttons, hands.triggers[0]) = (button::L2, 255);
                self.aim([goal[0], goal[1], goal[2] + 80.0], step);
                if press {
                    hands.buttons |= button::R2;
                    hands.triggers[1] = 255;
                }
            }
            12..=13 if press => hands.buttons |= button::SQUARE,
            15..=16 if press => hands.buttons |= button::R1,
            _ => {}
        }
        hands
    }
    /// Turns the view towards a place, as a hand would.
    fn aim(&self, p: [f32; 3], step: f32) {
        let Some((eye, ahead)) = crate::between::looks() else { return };
        let to: [f64; 3] = std::array::from_fn(|i| p[i] as f64 - eye[i]);
        let across = turned(ahead[1].atan2(ahead[0]), to[1].atan2(to[0]));
        let up = to[2].atan2(to[0].hypot(to[1])) - ahead[2].clamp(-1.0, 1.0).asin();
        let share = 1.0 - (-step as f64 / 0.06).exp();
        let most = 12.0 * step as f64;
        mouse::moved(-(across * share).clamp(-most, most) / 0.0012, -(up * share).clamp(-most, most) / 0.0012);
    }
}
/// What a drone's camera shows, with "Exit Feed" on it.
const FEED: u64 = 0x9ee6_98a0_2ce0_472d;
/// Nobody further away than this (cm) keeps her from the mission.
const NEAR: f32 = 4500.0;
static FIGHT: Mutex<Option<Fight>> = Mutex::new(None);
static OVER: Condvar = Condvar::new();

/// How somebody is, for a list.
pub fn how(o: usize) -> String {
    let (there, hostile, does) = (get::<u8>(o + at::THERE) != 0, get::<u32>(o + at::HOSTILE) & 1 != 0, get::<i32>(o + at::DOES));
    format!("{} of {} hit points{}{}, at {does}", get::<f32>(o + at::POINTS), get::<f32>(o + 0xc10), if hostile { ", hostile" } else { "" }, if there { "" } else { ", not in the world" })
}
/// Whether she keeps her hit points and her neon whatever happens, in a fight or not.
pub static ALIVE: AtomicBool = AtomicBool::new(false);
fn stay_alive(hero: usize) {
    put(hero + at::POINTS, get::<f32>(hero + 0xc10));
    let states: usize = get(host::at(0x1f2a240));
    if states != 0 {
        put(states + 0x1a308, get::<f32>(states + 0x1a310));
    }
}
/// The most hit points an enemy has (the bits of a float; 0: as they are).
static MOST: AtomicU32 = AtomicU32::new(0);
pub fn weaken(points: f32) {
    MOST.store(points.to_bits(), Relaxed);
}
/// Turns the view at a place with the mouse.
pub fn face(place: [f32; 3]) -> Result<(), String> {
    for _ in 0..8 {
        let (eye, ahead) = crate::warp::there(crate::between::looks)?.ok_or("the camera isn't known")?;
        let to: [f64; 3] = std::array::from_fn(|i| place[i] as f64 - eye[i]);
        let across = turned(ahead[1].atan2(ahead[0]), to[1].atan2(to[0]));
        let up = to[2].atan2(to[0].hypot(to[1])) - ahead[2].clamp(-1.0, 1.0).asin();
        if across.hypot(up) < 0.004 {
            break;
        }
        mouse::moved(-across / 0.0012, -up / 0.0012);
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    Ok(())
}

/// Fights for so many seconds of the game's; `goals`: and goes after the mission.
pub fn fight(seconds: f32, alive: bool, goals: bool) {
    let mut f = FIGHT.lock().unwrap();
    *f = Some(Fight {
        left: seconds, clock: clock(), alive, at: 0, on: 0.0, points: 0.0, shot: 0.0, side: 0.0, downs: 0, went: Instant::now(), goals, goal: [0.0; 3], there: 0.0, held: 0.0, leaps: 0,
    });
    let since = Instant::now();
    while f.is_some() && since.elapsed().as_secs_f32() < 60.0 + seconds * 30.0 {
        f = OVER.wait_timeout(f, std::time::Duration::from_secs(1)).unwrap().0;
    }
    if let Some(x) = f.take() {
        say!("fight: {} down, not over after {:.0} s: {:.1} s left", x.downs, since.elapsed().as_secs_f32(), x.left);
    }
    *NOW.lock().unwrap() = Stand::REST;
}
/// What is added to an angle to get to another one, the short way.
fn turned(from: f64, to: f64) -> f64 {
    use std::f64::consts::{PI, TAU};
    (to - from + PI).rem_euclid(TAU) - PI
}
/// The end of a frame.
pub fn frame() {
    words();
    counters();
    let most = f32::from_bits(MOST.load(Relaxed));
    if most > 0.0 && steps::hero() != 0 {
        enemies().iter().filter(|e| get::<f32>(e.0 + at::POINTS) > most).for_each(|e| put(e.0 + at::POINTS, most));
    }
    if ALIVE.load(Relaxed) && steps::hero() != 0 {
        stay_alive(steps::hero() as usize);
    }
    let mut g = FIGHT.lock().unwrap();
    let Some(f) = g.as_mut() else { return };
    let now = clock();
    let step = ((now - f.clock) as f32 / 1440.0).clamp(0.0, 0.1);
    f.clock = now;
    f.left -= step;
    if f.left <= 0.0 {
        say!("fight: over, {} down{}", f.downs, if f.goals { format!(", {} leaps to where the mission wanted her", f.leaps) } else { String::new() });
        *g = None;
        OVER.notify_all();
        return;
    }
    let hero = steps::hero() as usize;
    if step == 0.0 {
        // (The game waits: for a word of the player's, most likely, "Continue" under a help text. Half a second later it gets one, a tenth of a second long.)
        let waited = f.went.elapsed().as_millis();
        *NOW.lock().unwrap() = if waited > 500 && waited % 500 < 100 { Stand { buttons: button::CROSS, ..Stand::REST } } else { Stand::REST };
        return;
    }
    f.went = Instant::now();
    if hero == 0 {
        return;
    }
    if f.alive {
        stay_alive(hero);
    }
    let when = || format!("(frame {}, clock {now})", crate::display::frames());
    let mut all = enemies();
    if f.goals && let Some(place) = probe::to_beat() {
        all.extend(guards(place));
    }
    let Ok(me) = probe::in_world(hero) else { return };
    let far = |p: &[f32; 3]| p.iter().zip(me).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt();
    if f.goals && !all.iter().any(|e| far(&e.1) < NEAR) {
        f.at = 0;
        *NOW.lock().unwrap() = f.on(hero, me, step);
        return;
    }
    // The one that is aimed at: hit, or down, or for too long without either.
    if f.at != 0 {
        match all.iter().find(|e| e.0 == f.at) {
            None => {
                f.downs += 1;
                say!("fight: {:x} is down after {:.3} s, {} so far {}", f.at, f.on, f.downs, when());
                f.at = 0;
            }
            Some(_) => {
                let p: f32 = get(f.at + at::POINTS);
                if p != f.points {
                    say!("fight: {:x} hit after {:.3} s, {} to {p} {}", f.at, f.on, f.points, when());
                    f.points = p;
                    f.on = 0.0;
                }
                f.on += step;
            }
        }
    }
    if (f.at == 0 || f.on > 5.0)
        && let Some((o, p)) = all.iter().filter(|e| e.0 != f.at).min_by(|a, b| far(&a.1).total_cmp(&far(&b.1)))
    {
        (f.at, f.on, f.points) = (*o, 0.0, get(o + at::POINTS));
        say!("fight: at {o:x}, {:.1} m away, {} hit points, of {} {}", far(p) / 100.0, f.points, all.len(), when());
    }
    let mut hands = Stand::REST;
    let view = crate::between::looks();
    if let (Some((_, p)), Some((eye, ahead))) = (all.iter().find(|e| e.0 == f.at), view) {
        // (A person's place is at the hips: the chest is a little higher.)
        let to: [f64; 3] = std::array::from_fn(|i| p[i] as f64 + if i == 2 { 25.0 } else { 0.0 } - eye[i]);
        let across = turned(ahead[1].atan2(ahead[0]), to[1].atan2(to[0]));
        let up = to[2].atan2(to[0].hypot(to[1])) - ahead[2].clamp(-1.0, 1.0).asin();
        // (As a hand goes: quick while far off, slower as it gets there; and never faster than half a turn in a quarter of a second.)
        let share = 1.0 - (-step as f64 / 0.06).exp();
        let most = 12.0 * step as f64;
        mouse::moved(-(across * share).clamp(-most, most) / 0.0012, -(up * share).clamp(-most, most) / 0.0012);
        hands.buttons |= button::L2;
        hands.triggers[0] = 255;
        f.shot += step;
        if across.hypot(up) < 0.05 || f.shot < 0.1 {
            // (A tenth of a second in, a tenth out.)
            if f.shot > 0.2 {
                f.shot = 0.0;
            }
            if f.shot < 0.1 {
                hands.buttons |= button::R2;
                hands.triggers[1] = 255;
            }
        }
        f.side = (f.side + step) % 3.0;
        hands.sticks[0] = if f.side < 1.5 { 200 } else { 56 };
    }
    *NOW.lock().unwrap() = hands;
}

/// What each text said when last looked at; none: nobody wants to know.
static WORDS: Mutex<Option<HashMap<usize, String>>> = Mutex::new(None);
pub fn tell_words(on: bool) {
    *WORDS.lock().unwrap() = on.then(HashMap::new);
    *COUNTERS.lock().unwrap() = on.then(HashMap::new);
}
fn words() {
    let mut g = WORDS.lock().unwrap();
    let Some(last) = g.as_mut() else { return };
    let (mut now, mut said) = (HashMap::new(), Vec::new());
    menus::each_text(|o, t| {
        if get::<i32>(t + 0x170) > 0 && menus::text_seen(o, t) > 0.3 {
            let w = menus::whole_words(t);
            // (The same on many screens of an arena is said once.)
            let k = (menus::name_of(o), w.clone());
            if last.get(&t) != Some(&w) && !w.trim().is_empty() && !said.contains(&k) {
                say!("words {:016x}: {w:?} (frame {}, clock {})", k.0, crate::display::frames(), clock());
                said.push(k);
            }
            now.insert(t, w);
        }
    });
    // (And what is gone: a multiplier that has run out.)
    let mut gone: Vec<&String> = last.iter().filter(|(t, w)| !now.contains_key(*t) && !w.trim().is_empty()).map(|x| x.1).collect();
    gone.sort();
    gone.dedup();
    for w in gone {
        say!("words gone: {w:?} (frame {}, clock {})", crate::display::frames(), clock());
    }
    *last = now;
}

/// The HUD's numbers (`UI_COUNTER`, class 0x2c): what each goes to (+0x5e8), and what it shows on the way there (+0x5e4). None: nobody wants to know.
static COUNTERS: Mutex<Option<HashMap<usize, (i32, bool)>>> = Mutex::new(None);
fn counters() {
    let mut g = COUNTERS.lock().unwrap();
    let Some(last) = g.as_mut() else { return };
    let mut now = HashMap::new();
    let mut o: usize = get(host::at(0x8187ec0) + 0x18178 + 0x2c * 16);
    let when = || format!("(frame {}, clock {})", crate::display::frames(), clock());
    for _ in 0..2000 {
        if o == 0 {
            break;
        }
        if get::<u8>(o + at::THERE) != 0 && menus::seen(o) > 0.3 {
            let (shows, to): (f32, i32) = (get(o + 0x5e4), get(o + 0x5e8));
            let there = shows as i32 == to;
            let was = last.get(&o).copied();
            let name = (menus::name_of(o), menus::name_of(get(o + 0x38)));
            if was.map(|w| w.0) != Some(to) {
                say!("counter {:016x} on {:016x}: {} to {to} {}", name.0, name.1, shows as i32, when());
            } else if there && was == Some((to, false)) {
                say!("counter {:016x} on {:016x}: at {to} {}", name.0, name.1, when());
            }
            now.insert(o, (to, there));
        }
        o = get(o + 0x88);
    }
    *last = now;
}

#[cfg(test)]
mod tests {
    use super::turned;
    #[test]
    fn the_short_way_round() {
        assert!((turned(3.0, -3.0) - 0.283_185).abs() < 1e-4);
        assert!((turned(-3.0, 3.0) + 0.283_185).abs() < 1e-4);
        assert!((turned(0.5, 1.0) - 0.5).abs() < 1e-12);
    }
}
