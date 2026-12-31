//! The port's settings on pages of the game's own menu: in its place, with its letters and colours, worked like it. Everything stands in `settings` once; here
//! is which page has what, what a value is called, and what the player's hands do meanwhile (`pads`: while a page is open the game's menu hears nothing).

use crate::pads::{Stand, button};
use crate::paper::Theirs;
use config::list;
use config::texts::{fill, say, upper};
use crate::{menus, settings};
use ::pages::{Book, Done, Draw, Input, Letters, Look, Page, Rect, Row, Style, What};
use ::settings::Setting;
use std::sync::{Condvar, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::Instant;

/// The rows and the letters as the game's own page of options has them (its things and texts listed by the step `menu`, and measured on a picture: 46 from row
/// to row, 67 to the next heading; the help as its page of upgrades has it).
fn look() -> Look {
    let heading = Style { font: 1, size: 46.0 };
    let row = Style { font: 0, size: 37.0 };
    Look {
        list: Rect::new(-908.0, -396.0, -10.0, 410.0),
        help: Rect::new(46.0, -380.0, 876.0, 392.0),
        heading,
        row,
        help_title: Style { font: 1, size: 50.0 },
        help_text: Style { font: 0, size: 28.0 },
        step: 46.0,
        apart: 67.0,
        first: 51.0,
        heading_in: 25.0,
        label_in: 64.0,
        value_in: 95.0,
        chosen_in: [45.0, 28.0],
        chosen_high: 44.0,
        bar: [256.0, 17.0],
        scroll: [0.0, 14.0, 50.0],
        text: [1.0, 1.0, 1.0, 0.5],
        headings: [1.0, 1.0, 1.0, 1.0],
        dim: [1.0, 1.0, 1.0, 0.22],
        chosen: [1.0, 1.0, 1.0, 0.53],
        on_chosen: [0.0, 0.0, 0.0, 1.0],
        accent: [1.0, 0.698, 0.047, 1.0],
        track: [1.0, 1.0, 1.0, 0.22],
    }
}

/// A question of the game's: a title, a text (or none), and what can be answered.
pub struct Question {
    pub title: String,
    pub text: String,
    pub answers: Vec<Answer>,
}
pub struct Answer {
    pub label: String,
    /// What stands at its right.
    pub right: String,
    pub help: String,
}
/// The question that is on the screen, with where the player is on it, and what was answered (none in it: the player went back).
static QUESTION: Mutex<Option<(Question, Book, Option<Option<usize>>)>> = Mutex::new(None);
static ANSWERED: Condvar = Condvar::new();
/// Asks the player on a page of its own, over everything else, and waits: for whoever of the game's threads needs to know (never its main thread, which draws
/// the page). Where nothing is drawn it can't be asked: the first answer then.
pub fn ask(q: Question) -> Option<usize> {
    // (What is held now, the button that led here, answers nothing.)
    STATE.lock().unwrap().before = Stand { buttons: !0, ..Stand::REST };
    let mut l = QUESTION.lock().unwrap();
    while l.is_some() {
        l = ANSWERED.wait(l).unwrap();
    }
    let b = Book::new(&question_page(&q));
    *l = Some((q, b, None));
    let (mut frame, mut since) = (crate::display::frames(), Instant::now());
    loop {
        l = ANSWERED.wait_timeout(l, std::time::Duration::from_millis(250)).unwrap().0;
        let now = crate::display::frames();
        if now != frame {
            (frame, since) = (now, Instant::now());
        }
        let answer = l.as_ref().and_then(|q| q.2);
        if answer.is_some() || since.elapsed().as_secs() > 4 {
            *l = None;
            ANSWERED.notify_all();
            if answer.is_none() {
                crate::say!("a question that can't be shown: answered with the first there is");
            }
            return answer.unwrap_or(Some(0));
        }
    }
}
fn question_page(q: &Question) -> Page {
    // (A text stands over the answers, in lines of the list's width, and needs no heading.)
    let mut rows = if q.text.is_empty() { vec![Row::heading(&upper(&q.title))] } else { Vec::new() };
    rows.extend(q.answers.iter().enumerate().map(|(i, a)| Row::new(&i.to_string(), &a.label, &a.help, What::Press(a.right.clone()))));
    Page { name: "question".into(), title: q.title.clone(), rows }
}
/// The question's page for this frame, if one is asked: over everything, with a shade behind it.
fn question(s: &mut State, input: &Input) -> Option<Vec<Draw>> {
    let mut l = QUESTION.lock().unwrap();
    let (q, book, answer) = l.as_mut().filter(|q| q.2.is_none())?;
    let page = question_page(q);
    let mut look = look();
    // (A text pushes the answers down.)
    let lines = if q.text.is_empty() { Vec::new() } else { ::pages::draw::wrapped(&Theirs, look.row, &q.text, look.list.right - look.list.left - 90.0) };
    look.first += lines.len() as f32 * 44.0 + if lines.is_empty() { 0.0 } else { 26.0 };
    let mut sound = 0;
    for d in book.work(&page, &look, input) {
        match d {
            Done::Press(id) => {
                *answer = Some(id.parse().ok());
                sound = crate::sounds::PAGE;
            }
            Done::Back => {
                *answer = Some(None);
                sound = crate::sounds::BACK;
            }
            Done::Chose => sound = crate::sounds::ROW,
            _ => {}
        }
    }
    crate::sounds::play(sound);
    // (The game's own page isn't to be seen through this one.)
    if s.hid.is_none() {
        s.hid = here().and_then(|p| p.under());
    }
    // (It may go while the question stands, with the whole menu: then it is nobody's memory any more.)
    s.hid = s.hid.filter(|h| still_there(h.0));
    if let Some((page, _)) = s.hid {
        menus::set_strength(page, 0.0);
    }
    if answer.is_some() {
        ANSWERED.notify_all();
        s.shown_again();
        // (What answered it does nothing else until it is let go.)
        s.before = Stand { buttons: !0, ..Stand::REST };
        LET_GO.store(s.now.buttons, Relaxed);
    }
    let mut out = panels(1.0, true);
    for (i, t) in lines.iter().enumerate() {
        let y = look.list.top - 51.0 - i as f32 * 44.0;
        out.push(Draw::Text { x: look.list.left + look.heading_in, y, style: look.row, colour: look.headings, text: t.clone(), clip: look.list });
    }
    out.extend(book.draw(&page, &look, &Theirs, 1.0));
    prompts(&[(crate::pads::confirm(), "Select"), (crate::pads::back(), "Back")], 760.0, -476.0, 1.0, &mut out);
    Some(out)
}
/// The two panels, as the game's page has them; over other things than the pause menu with a shade behind them.
/// (`shade`: over a scene, which goes dark behind them, not in the place of the game's own page, whose panels these are then: those stand from the first moment on, or the scene behind them would
/// flash up while they come.)
fn panels(strength: f32, shade: bool) -> Vec<Draw> {
    let strength = if shade { strength } else { 1.0 };
    let dark = |a: f32| [0.03, 0.028, 0.028, a * strength];
    let mut out = Vec::new();
    if shade {
        // (All of the picture, however small the pages are.)
        let all = WHOLE.sized(1.0 / menus::size());
        out.push(Draw::Box { at: all, colour: [0.0, 0.0, 0.0, 0.55 * strength], clip: all });
        out.push(Draw::Box { at: Rect::new(-4000.0, -508.0, 4000.0, -452.0), colour: dark(0.7), clip: WHOLE });
    }
    out.push(Draw::Box { at: Rect::new(-914.0, -402.0, -4.0, 416.0), colour: dark(if shade { 0.93 } else { 0.84 }), clip: WHOLE });
    out.push(Draw::Box { at: Rect::new(10.0, -402.0, 914.0, 416.0), colour: dark(if shade { 0.93 } else { 0.84 }), clip: WHOLE });
    out
}
/// Where the pages lie: over the game's own page of options in the pause menu or over the title's menu (that thing, and how strong it was), or anywhere (tests).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Place {
    Pause { page: usize, strength: f32 },
    Title { menu: usize, strength: f32 },
    Anywhere,
}
impl Place {
    /// What isn't drawn while the pages lie over it.
    fn under(&self) -> Option<(usize, f32)> {
        match *self {
            Place::Pause { page, strength } => Some((page, strength)),
            Place::Title { menu, strength } => Some((menu, strength)),
            Place::Anywhere => None,
        }
    }
}
/// What is open: the pages from the first one on, with where the player is on each.
struct State {
    open: Vec<(&'static str, Book)>,
    place: Place,
    /// How strong they are drawn: they come and go in a moment.
    strength: f32,
    /// When it was last drawn.
    last: Option<Instant>,
    /// How the controller stood at the last look, and now.
    before: Stand,
    now: Stand,
    /// The pointer, in the menus' units, whether it moved, its button and the wheel.
    pointer: Option<[f32; 2]>,
    moved: bool,
    click: bool,
    held: bool,
    wheel: f32,
    /// Where the sign stands that opens the pages.
    sign: Option<Rect>,
    /// Which row waits for a key or a button.
    asked: Option<String>,
    /// When it last made a sound.
    ticked: Option<Instant>,
    /// The game's page that isn't drawn while a question is asked, and how strong it was.
    hid: Option<(usize, f32)>,
}
static STATE: Mutex<State> = Mutex::new(State {
    open: Vec::new(),
    place: Place::Anywhere,
    strength: 0.0,
    last: None,
    before: Stand::REST,
    now: Stand::REST,
    pointer: None,
    moved: false,
    click: false,
    held: false,
    wheel: 0.0,
    sign: None,
    asked: None,
    ticked: None,
    hid: None,
});
/// Buttons that were held when a page closed: the game doesn't hear them until they are let go.
static LET_GO: AtomicU32 = AtomicU32::new(0);
/// The sign for the pages stands on the screen now: its button opens them. And: it was pressed.
static OFFERED: AtomicBool = AtomicBool::new(false);
static WANTED: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicBool = AtomicBool::new(false);
/// The player doesn't want DLSS's file fetched in this run.
static LATER: AtomicBool = AtomicBool::new(false);
/// The upscaler the device was made without, whose question stands there now (`upscaler::left_out`); and the player doesn't want one tried again in this run.
static ASKED_FOR: Mutex<Option<upscale::Method>> = Mutex::new(None);
static NOT_AGAIN: AtomicBool = AtomicBool::new(false);

/// Opens a page (over the one that is open), or, without a name, closes all.
pub fn show(name: Option<&str>) -> Result<(), String> {
    let mut s = STATE.lock().unwrap();
    match name {
        None => s.close(),
        Some(n) => {
            let n = NAMES.iter().find(|x| **x == n).ok_or_else(|| format!("no page is called {n}; there are {}", NAMES.join(", ")))?;
            let at = if s.open.is_empty() { Place::Anywhere } else { s.place };
            s.go(n, at);
        }
    }
    Ok(())
}
impl State {
    fn go(&mut self, name: &'static str, place: Place) {
        if self.open.is_empty() {
            self.strength = 0.0;
        }
        self.open.push((name, Book::new(&page(name))));
        self.place = place;
        // (What is held now opened them: it does nothing on them.)
        self.before = Stand { buttons: !0, ..Stand::REST };
        OPEN.store(true, Relaxed);
    }
    /// What the player did since the last frame.
    fn input(&mut self, time: f32) -> Input {
        let (now, before) = (self.now, std::mem::replace(&mut self.before, self.now));
        let down = |b: u32| now.buttons & b != 0;
        let pressed = |b: u32| down(b) && before.buttons & b == 0;
        // (The stick counts from halfway on, one direction at a time.)
        let stick = |k: usize, way: i32| (now.sticks[k] as i32 - 128) * way > 70 && (now.sticks[k] as i32 - 128).abs() >= (now.sticks[1 - k] as i32 - 128).abs();
        Input {
            time,
            up: down(button::UP) || stick(1, -1),
            down: down(button::DOWN) || stick(1, 1),
            left: down(button::LEFT) || stick(0, -1),
            right: down(button::RIGHT) || stick(0, 1),
            ok: pressed(crate::pads::confirm()),
            back: pressed(crate::pads::back()),
            reset: pressed(button::TRIANGLE),
            pointer: self.pointer.map(|p| p.map(|v| v / menus::size())),
            moved: std::mem::take(&mut self.moved),
            click: std::mem::take(&mut self.click),
            held: self.held,
            wheel: std::mem::take(&mut self.wheel),
        }
    }
    /// The game's own page is drawn again, if it is still there.
    fn shown_again(&mut self) {
        if let Some((page, strength)) = self.hid.take().filter(|h| still_there(h.0)) {
            menus::set_strength(page, strength);
        }
    }
    fn close(&mut self) {
        self.open.clear();
        self.asked = None;
        crate::pads::catch(None);
        if let Some(under) = self.place.under() {
            self.hid = Some(under);
            self.shown_again();
        }
        LET_GO.store(self.now.buttons, Relaxed);
        self.place = Place::Anywhere;
        OPEN.store(false, Relaxed);
    }
}
pub fn open() -> bool {
    OPEN.load(Relaxed) || QUESTION.lock().unwrap().is_some()
}
/// What the player's hands do, on its way to the game: while a page is open it is the page's, and the game sees them at rest.
pub fn hands(mut stand: Stand) -> Stand {
    static HELD: AtomicBool = AtomicBool::new(false);
    if !open() {
        let still = LET_GO.load(Relaxed) & stand.buttons;
        LET_GO.store(still, Relaxed);
        stand.buttons &= !still;
        for (i, bit) in [button::L2, button::R2].into_iter().enumerate() {
            if still & bit != 0 {
                stand.triggers[i] = 0;
            }
        }
        // The pages' own button, until it is let go.
        let pressed = stand.buttons & button::TRIANGLE != 0;
        let was = HELD.load(Relaxed);
        if pressed && (was || OFFERED.load(Relaxed)) {
            HELD.store(true, Relaxed);
            if !was {
                WANTED.store(true, Relaxed);
            }
            return Stand { buttons: stand.buttons & !button::TRIANGLE, ..stand };
        }
        HELD.store(false, Relaxed);
        return stand;
    }
    let mut s = STATE.lock().unwrap();
    s.now = stand;
    // (The pages beside this one, and the button that ends the pause: the game goes there, and these close.)
    let on = button::L2 | button::R2 | button::OPTIONS;
    if OPEN.load(Relaxed)
        && QUESTION.lock().unwrap().is_none()
        && stand.buttons & on != 0 && s.before.buttons & on == 0 && matches!(s.place, Place::Pause { .. }) && s.asked.is_none() {
        s.close();
        return stand;
    }
    Stand::REST
}
/// The mouse's pointer in the menus' units (none: it is gone), its left button and the wheel (up is more).
pub fn point(at: Option<[f32; 2]>) {
    crate::pointer::point(at);
    let mut s = STATE.lock().unwrap();
    s.moved |= at.is_some();
    s.pointer = at;
}
pub fn click(down: bool) {
    let mut s = STATE.lock().unwrap();
    if s.open.is_empty() && QUESTION.lock().unwrap().is_none() {
        // (On the sign that opens the pages, or on the game's own menu.)
        match s.pointer.filter(|p| s.sign.is_some_and(|r| r.has(*p))) {
            Some(_) if down => WANTED.store(true, Relaxed),
            Some(_) => {}
            None => {
                drop(s);
                crate::pointer::click(down);
            }
        }
        return;
    }
    s.click |= down;
    s.held = down;
}
pub fn wheel(by: f32) {
    if open() {
        STATE.lock().unwrap().wheel += by;
    } else {
        crate::pointer::wheel(by);
    }
}

const NAMES: [&str; 19] = [
    "pc", "display", "graphics", "effects", "audio", "interface", "controls", "bindings", "keys", "controller", "saves", "backups", "bring", "import", "told", "trophies", "quit", "dlss", "again",
];
/// A page as it is now, in the player's language. (Which settings stand on which: `config::list::PAGES`, the same in the launcher. Its pages, names and order are those of another port of the author's,
/// `crates/iss/src/pages.rs`, 41b49cc, as in all of their ports.)
fn page(name: &'static str) -> Page {
    let heading = |t: &str| Row::heading(&upper(say(t)));
    let press = |id: &str, label: &str, help: &str| Row::new(id, say(label), help, What::Press(String::new()));
    let to = |id: &str, label: &str, help: &str| press(&format!("page {id}"), label, say(help));
    let section = |s: &str| settings::get().list().iter().filter(|x| x.key.split_once('.').is_some_and(|k| k.0 == s)).map(row).collect::<Vec<_>>();
    let (title, rows) = match name {
        n if let Some(p) = list::PAGES.iter().find(|p| p.name.eq_ignore_ascii_case(n)) => {
            let one = |k: &&str| if *k == list::QUALITY_PRESET { Some(config::shown::quality_row(settings::get())) } else { settings::get().about(k).map(row) };
            let mut rows = vec![heading(p.name)];
            rows.extend(p.keys.iter().filter_map(one));
            if n == "saves" {
                rows.extend([
                    to("backups", "Restore a Backup", "Restores your saves from a backup."),
                    press("page import", "Import PS4 Save", &fill("Put decrypted PS4 saves in {}.", &[&crate::keeping::import_folder()])),
                ]);
            }
            (p.name, rows)
        }
        "bindings" => (
            list::BINDINGS.0,
            vec![
                heading(list::BINDINGS.0),
                to("keys", "Keyboard & Mouse", "Choose an action, then press its new key or mouse button."),
                to("controller", "Controller", "Choose an action, then press its new controller button."),
            ],
        ),
        "keys" => ("Keyboard & Mouse", [vec![heading("Keyboard & Mouse")], section("keys"), vec![all_default("keys", "Puts all keys and mouse buttons back to default.")]].concat()),
        "controller" => ("Controller", [vec![heading("Controller")], section("controller"), vec![all_default("controller", "Puts all controller buttons back to default.")]].concat()),
        "dlss" => ("Upscaling", dlss_rows()),
        // (One the device couldn't be made with this time: only the next start can bring it.)
        "again" => {
            let name = ASKED_FOR.lock().unwrap().unwrap_or(upscale::Method::Dlss).vendor_name();
            let ask = fill("{} couldn't start. Try it again at the next start?", &[name.rsplit(' ').next().unwrap_or(name)]);
            ("Upscaling", vec![Row::heading(name), press("try_again", "Try Again", &ask), press("not_again", "Not Now", "")])
        }
        "backups" => ("Restore a Backup", listed("Restore a Backup", "bring", crate::keeping::backups(), say("There are no backups yet."))),
        "import" => ("Import PS4 Save", listed("Import PS4 Save", "take", crate::keeping::others(), &fill("There is no PS4 save in {}.", &[&crate::keeping::import_folder()]))),
        "bring" => {
            let c = crate::keeping::chosen();
            let help = format!("{}\n{}\n\n{}", c.label, c.help, say("Your current saves are backed up first."));
            ("Restore a Backup", vec![heading("Restore this backup?"), press("back", "No", ""), press("restore", "Yes", &help)])
        }
        "told" => ("Saves", vec![heading("Saves"), press("back", "OK", &crate::keeping::said())]),
        "trophies" => {
            let l = crate::trophies::all();
            let earned = l.iter().filter(|t| t.earned.is_some()).count();
            let mut rows = vec![Row::heading(&format!("{}  {earned}/{}", upper(say("Trophies")), l.len()))];
            rows.extend(l.into_iter().enumerate().map(|(i, t)| {
                let when = t.earned.map_or(String::new(), crate::keeping::when);
                Row::new(&format!("trophy {i}"), &t.name, &t.asks, What::Press(when))
            }));
            ("Trophies", rows)
        }
        "quit" => ("Quit Game", vec![heading("Quit Game"), press("back", "Keep Playing", ""), press("quit", "Quit to Desktop", say("Back to the desktop. Unsaved progress is lost."))]),
        _ => {
            let mut rows = vec![heading("PC Settings")];
            // (Keys and buttons in front of the last, as in the launcher.)
            let (last, first) = list::PAGES.split_last().expect("pages");
            rows.extend(first.iter().map(|p| to(&p.name.to_ascii_lowercase(), p.name, p.help)));
            rows.push(to("bindings", list::BINDINGS.0, list::BINDINGS.1));
            rows.push(to(&last.name.to_ascii_lowercase(), last.name, last.help));
            let (earned, all) = crate::trophies::count();
            rows.push(heading("Game"));
            rows.push(press("page trophies", "Trophies", &fill("{} of {} trophies earned.", &[&earned.to_string(), &all.to_string()])));
            rows.push(to("quit", "Quit Game", "Back to the desktop. Unsaved progress is lost."));
            ("PC Settings", rows)
        }
    };
    Page { name: name.into(), title: say(title).into(), rows }
}

/// DLSS was chosen without NVIDIA's file for it: the question whether to fetch that, how far it is, what came of it.
fn dlss_rows() -> Vec<Row> {
    use crate::fetch::Stands;
    let press = |id: &str, label: &str, help: &str| Row::new(id, say(label), help, What::Press(String::new()));
    let ask = say("DLSS needs a file from NVIDIA. Download it now? By doing so you accept NVIDIA's license.");
    let rows = match crate::fetch::stands() {
        Stands::Not => vec![press("fetch", "Download", ask), press("later", "Not Now", "")],
        Stands::Going(n) => vec![press("back", "Back", &fill("Downloading DLSS, {} %", &[&n.to_string()]))],
        Stands::There => vec![press("back", "OK", say("DLSS is ready."))],
        Stands::Wrong(e) => vec![press("fetch", "Download", &e), press("later", "Not Now", "")],
    };
    // (A name, not a text to be translated.)
    const NAME: &str = "DLSS";
    [vec![Row::heading(NAME)], rows].concat()
}
/// A row that sets a whole page back (its settings: a part of their names).
fn all_default(part: &str, help: &str) -> Row {
    Row::new(&format!("default {part}"), say("Reset Bindings"), say(help), What::Press(String::new()))
}
/// The graphics' quality at one stroke, so many steps further, or as on the PS4.
fn turn_quality(by: Option<i32>) {
    for (key, value) in config::shown::quality_turned(settings::get(), by) {
        if let Err(e) = settings::set(key, value) {
            crate::say!("pages: {e}");
        }
    }
}

/// A list of saves or backups: each row with what pressing it does.
fn listed(title: &str, id: &str, l: Vec<crate::keeping::Shown>, none: &str) -> Vec<Row> {
    let mut rows = vec![Row::heading(&upper(say(title)))];
    if l.is_empty() {
        rows.push(Row::new("back", say("OK"), none, What::Press(String::new())));
    }
    rows.extend(l.into_iter().enumerate().map(|(i, s)| Row::new(&format!("{id} {i}"), &s.label, &s.help, What::Press(s.right))));
    rows
}

/// What the pages need to know of this device.
struct Device;
impl config::shown::Here for Device {
    fn sizes(&self) -> Vec<[u32; 2]> {
        crate::window::screen_sizes()
    }
    fn rates(&self) -> Vec<u32> {
        crate::window::screen_rates()
    }
    fn screens(&self) -> Vec<String> {
        crate::window::screen_names()
    }
    fn sounds(&self) -> Vec<String> {
        sdl::sounds().into_iter().map(|d| d.1).collect()
    }
    fn own_size(&self) -> Option<[u32; 2]> {
        crate::window::own_size()
    }
    fn framed(&self) -> bool {
        crate::window::framed()
    }
    fn can(&self, key: &str, value: &str) -> bool {
        match key {
            // (DLSS without NVIDIA's file for it, too: the page offers to fetch that.)
            "graphics.upscaling" if value == "dlss" => crate::first::has_dlss(),
            "game.language" => value == "auto" || crate::places::languages().is_empty() || crate::places::languages().iter().any(|l| l == value),
            k if k.starts_with("graphics.ray_traced") => crate::first::can("rays"),
            _ => crate::first::can(value),
        }
    }
    fn rate(&self) -> u32 {
        crate::window::display_rate()
    }
    fn hdr(&self) -> Option<bool> {
        crate::window::screen_in_hdr()
    }
}
fn row(s: &Setting) -> Row {
    config::shown::row(s, settings::get().get(s.key), settings::get(), &Device)
}
fn turned(s: &Setting, by: i32) -> String {
    config::shown::turned(s, settings::get().get(s.key), by, &Device)
}

/// What buttons do here, one after another to the left of `right`, as the game writes them on its bar at the bottom.
fn prompts(list: &[(u32, &str)], right: f32, y: f32, strength: f32, out: &mut Vec<Draw>) -> Rect {
    let style = Style { font: 0, size: 36.0 };
    let colour = [0.88, 0.88, 0.88, strength];
    let mut x = right;
    for (b, text) in list.iter().rev() {
        let text = say(text);
        x -= Theirs.width(style, text);
        out.push(Draw::Text { x, y, style, colour, text: text.to_string(), clip: WHOLE });
        // (The game's own letters for them; with a keyboard or another controller in hand something else stands there: `signs`.)
        let sign = match *b {
            button::CIRCLE => "\u{f080}",
            button::TRIANGLE => "\u{f082}",
            _ => "\u{f083}",
        };
        x -= Theirs.width(style, sign) + 6.0;
        out.push(Draw::Text { x, y, style, colour, text: sign.into(), clip: WHOLE });
        x -= 34.0;
    }
    Rect::new(x + 24.0, y - 20.0, right + 10.0, y + 20.0)
}
const WHOLE: Rect = Rect::new(-4000.0, -540.0, 4000.0, 540.0);

/// Where the pages can be opened from just now: the pause menu while its page of options is the one that is seen, and the title.
fn here() -> Option<Place> {
    match menus::top_name() {
        menus::PAUSE => {
            let page = menus::thing(menus::OPTIONS)?;
            // (Its pages wait beside the screen; one that comes or goes doesn't count yet.)
            let x = crate::probe::in_world(page).ok()?[0];
            (x.abs() < 4.0).then(|| Place::Pause { page, strength: menus::strength(page) })
        }
        menus::TITLE => {
            let menu = menus::top();
            Some(Place::Title { menu, strength: menus::strength(menu) })
        }
        _ => None,
    }
}
/// The game's own page of options is open.
pub fn on_the_games_options() -> bool {
    matches!(here(), Some(Place::Pause { .. }))
}
/// Whether what the pages lie over is still the game's: its page of options, or the title's menu.
fn still_there(o: usize) -> bool {
    menus::thing(menus::OPTIONS) == Some(o) || menus::top_name() == menus::TITLE && menus::top() == o
}
/// Everything for this frame, as large as the player has the menus.
pub fn draw() -> Vec<Draw> {
    let size = menus::size();
    let (l, on_title) = drawn();
    if on_title || size == 1.0 { l } else { l.into_iter().map(|d| d.sized(size)).collect() }
}
/// What the player did since the last frame, then the page as it is, and whether that is only the sign on the title (which goes with the title's own).
fn drawn() -> (Vec<Draw>, bool) {
    let mut s = STATE.lock().unwrap();
    let time = s.last.replace(Instant::now()).map_or(0.0, |t| t.elapsed().as_secs_f32().min(0.1));
    let mut out = Vec::new();
    if QUESTION.lock().unwrap().is_some() {
        let input = s.input(time);
        if let Some(l) = question(&mut s, &input) {
            return (l, false);
        }
    }
    let place = here();
    if s.open.is_empty() {
        OFFERED.store(place.is_some(), Relaxed);
        s.sign = None;
        let Some(p) = place else {
            WANTED.store(false, Relaxed);
            return (out, false);
        };
        if !WANTED.swap(false, Relaxed) {
            let on_title = !matches!(p, Place::Pause { .. });
            s.sign = Some(if on_title {
                prompts(&[(button::TRIANGLE, "Settings")], 140.0, -476.0, 1.0, &mut out)
            } else {
                prompts(&[(button::TRIANGLE, "PC Settings")], 640.0, -476.0, 1.0, &mut out).sized(menus::size())
            });
            return (out, on_title);
        }
        crate::sounds::play(crate::sounds::PAGE);
        s.go("pc", p);
    }
    OFFERED.store(false, Relaxed);
    // (The menu they were opened from is gone: so are they.)
    match (s.place, place) {
        (Place::Pause { page, .. }, Some(Place::Pause { page: now, .. })) if page == now => menus::set_strength(page, 0.0),
        (Place::Title { menu, .. }, Some(Place::Title { menu: now, .. })) if menu == now => menus::set_strength(menu, 0.0),
        (Place::Pause { .. } | Place::Title { .. }, _) => {
            s.close();
            return (out, false);
        }
        _ => {}
    }
    s.strength = (s.strength + time * 8.0).min(1.0);

    let input = s.input(time);
    let set = |id: &str, v: String| {
        if let Err(e) = settings::set(id, &v) {
            crate::say!("pages: {e}");
        }
    };
    let look = look();
    // A key or a button that was waited for.
    if let Some(id) = s.asked.clone()
        && let Some(name) = crate::pads::caught()
    {
        if !name.is_empty() {
            only_there(&id, &name);
        }
        s.asked = None;
        // (It was pressed for this, and does nothing else until it is let go.)
        s.before = Stand { buttons: !0, ..Stand::REST };
        s.open.last_mut().unwrap().1.ask(None);
    }
    let name = s.open.last().unwrap().0;
    let done = s.open.last_mut().unwrap().1.work(&page(name), &look, &input);
    let mut sound = 0;
    let mut last = None;
    for d in &done {
        let of = |id: &str| settings::get().about(id);
        sound = match d {
            Done::Chose => crate::sounds::ROW,
            Done::Turn(id, _) if of(id).is_some_and(config::shown::is_bar) => crate::sounds::STEP,
            Done::Pull(..) => crate::sounds::STEP,
            Done::Turn(..) | Done::Reset(_) | Done::Ask(_) => crate::sounds::VALUE,
            Done::Press(_) => crate::sounds::PAGE,
            Done::Back => crate::sounds::BACK,
            // (Silent where a bar or a list of values ends, as the game's are.)
            Done::Refuse => 0,
        };
        match d {
            Done::Turn(id, by) if id == list::QUALITY_PRESET => turn_quality(Some(*by)),
            Done::Reset(id) if id == list::QUALITY_PRESET => turn_quality(None),
            Done::Turn(id, by) => {
                if let Some(x) = of(id) {
                    let v = turned(x, *by);
                    // (Without NVIDIA's file for it DLSS is offered to be fetched; whoever doesn't want that now goes on past it.)
                    if id == "graphics.upscaling" && let Some(m) = crate::upscaler::left_out(&v) {
                        if NOT_AGAIN.load(Relaxed) {
                            set(id, turned(x, by * 2));
                        } else {
                            *ASKED_FOR.lock().unwrap() = Some(m);
                            let place = s.place;
                            s.go("again", place);
                        }
                    } else if id == "graphics.upscaling" && v == "dlss" && crate::first::dlss_lacks_its_file() {
                        if LATER.load(Relaxed) {
                            set(id, turned(x, by * 2));
                        } else {
                            let place = s.place;
                            s.go("dlss", place);
                        }
                    } else {
                        set(id, v);
                    }
                }
            }
            Done::Pull(id, full) => {
                if let Some(v) = of(id).and_then(|x| config::shown::pulled(x, *full)) {
                    set(id, v);
                }
            }
            Done::Reset(id) => {
                if let Some(x) = of(id) {
                    set(id, x.default.into());
                }
            }
            Done::Press(id) if id.starts_with("default ") => {
                let l: Vec<_> = settings::get().list().iter().filter(|x| x.key.split('.').next() == id.strip_prefix("default ")).map(|x| (x.key, x.default)).collect();
                l.into_iter().for_each(|(key, first)| set(key, first.into()));
            }
            Done::Press(id) if id == "quit" => crate::window::quit(),
            Done::Press(id) if id == "back" => last = s.open.pop(),
            Done::Press(id) if id == "fetch" => crate::fetch::begin(),
            Done::Press(id) if id == "later" => {
                LATER.store(true, Relaxed);
                last = s.open.pop();
            }
            Done::Press(id) if id == "try_again" => {
                if let Some(m) = *ASKED_FOR.lock().unwrap() {
                    crate::upscaler::next_time(m);
                    set("graphics.upscaling", if m == upscale::Method::Xess { "xess" } else { "dlss" }.into());
                }
                last = s.open.pop();
            }
            Done::Press(id) if id == "not_again" => {
                NOT_AGAIN.store(true, Relaxed);
                last = s.open.pop();
            }
            Done::Press(id) if id == "restore" => {
                crate::keeping::bring_back();
                // (Back to the page of saves, with what came of it over that.)
                let left = s.open.len().saturating_sub(2).max(1);
                s.open.truncate(left);
                let place = s.place;
                s.go("told", place);
            }
            Done::Press(id) => {
                let place = s.place;
                let which = |id: &str, of: &str| id.strip_prefix(of).and_then(|n| n.parse::<usize>().ok());
                if let Some(i) = which(id, "bring ") {
                    if crate::keeping::choose(i) {
                        s.go("bring", place);
                    }
                } else if let Some(i) = which(id, "take ") {
                    crate::keeping::take_over(i);
                    s.open.pop();
                    s.go("told", place);
                } else if let Some(n) = id.strip_prefix("page ").and_then(|n| NAMES.iter().find(|x| **x == n)) {
                    if ["backups", "import"].contains(n) {
                        crate::keeping::look();
                    }
                    s.go(n, place);
                }
            }
            Done::Ask(id) => {
                let pad = id.starts_with("controller.");
                crate::pads::catch(Some(pad));
                s.asked = Some(id.clone());
                s.open.last_mut().unwrap().1.ask(Some(say(if pad { "Press a button" } else { "Press a key" })));
            }
            Done::Back => last = s.open.pop(),
            Done::Chose | Done::Refuse => {}
        }
        if s.open.is_empty() {
            crate::sounds::play(sound);
            let (strength, shade) = (s.strength, !matches!(s.place, Place::Pause { .. }));
            s.close();
            // (The game's own page is drawn again from the next frame on, so this one still has ours. Until 2026-12-27 it had neither, and the bright scene behind them flashed up.)
            if let Some((name, book)) = last {
                out.extend(panels(strength, shade));
                out.extend(book.draw(&page(name), &look, &Theirs, strength));
            }
            return (out, false);
        }
    }
    // (A bar that is pulled ticks at most so often.)
    if sound != 0 && (sound != crate::sounds::STEP || s.ticked.is_none_or(|t| t.elapsed().as_millis() > 70)) {
        s.ticked = Some(Instant::now());
        crate::sounds::play(sound);
    }
    let (strength, place) = (s.strength, s.place);
    let (name, book) = s.open.last().unwrap();
    out.extend(panels(strength, !matches!(place, Place::Pause { .. })));
    let p = page(name);
    out.extend(book.draw(&p, &look, &Theirs, strength));
    let mut l = Vec::new();
    match p.rows.get(book.row).map(|r| &r.what) {
        Some(What::Press(_)) => l.push((crate::pads::confirm(), "Select")),
        Some(What::Keys(_)) if !book.waits() => l.extend([(crate::pads::confirm(), "Change"), (button::TRIANGLE, "Default")]),
        Some(What::Choice { .. } | What::Bar { .. }) => l.push((button::TRIANGLE, "Default")),
        _ => {}
    }
    // (In the pause menu the game's own bar says how to go back.)
    let right = if matches!(place, Place::Pause { .. }) {
        640.0
    } else {
        l.push((crate::pads::back(), "Back"));
        760.0
    };
    prompts(&l, right, -476.0, strength, &mut out);
    (out, false)
}
/// A key or a button is this control's now, and no other's.
fn only_there(id: &str, name: &str) {
    for (key, value) in config::controls::only_there(settings::get(), id, name) {
        if let Err(e) = settings::set(key, &value) {
            crate::say!("pages: {e}");
        }
    }
}
