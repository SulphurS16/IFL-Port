//! The port's settings on pages of the game's own menu: in its place, with its letters and colours, worked like it. Everything stands in `settings` once; here
//! is which page has what, what a value is called, and what the player's hands do meanwhile (`pads`: while a page is open the game's menu hears nothing).

use crate::pads::{Stand, button};
use crate::paper::Theirs;
use crate::{menus, say, settings};
use ::pages::{Book, Done, Draw, Input, Letters, Look, Page, Rect, Row, Style, What};
use ::settings::{Kind, Setting};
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
                say!("a question that can't be shown: answered with the first there is");
            }
            return answer.unwrap_or(Some(0));
        }
    }
}
fn question_page(q: &Question) -> Page {
    // (A text stands over the answers, in lines of the list's width, and needs no heading.)
    let mut rows = if q.text.is_empty() { vec![Row::heading(&q.title.to_uppercase())] } else { Vec::new() };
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
    if s.hid.is_none()
        && let Some(Place::Pause { page, strength }) = here()
    {
        s.hid = Some((page, strength));
    }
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
    prompts(&[(button::CROSS, "Select"), (button::CIRCLE, "Back")], 760.0, -476.0, 1.0, &mut out);
    Some(out)
}
/// The two panels, as the game's page has them; over other things than the pause menu with a shade behind them.
fn panels(strength: f32, shade: bool) -> Vec<Draw> {
    let dark = |a: f32| [0.03, 0.028, 0.028, a * strength];
    let mut out = Vec::new();
    if shade {
        out.push(Draw::Box { at: WHOLE, colour: [0.0, 0.0, 0.0, 0.55 * strength], clip: WHOLE });
        out.push(Draw::Box { at: Rect::new(-4000.0, -508.0, 4000.0, -452.0), colour: dark(0.7), clip: WHOLE });
    }
    out.push(Draw::Box { at: Rect::new(-914.0, -402.0, -4.0, 416.0), colour: dark(if shade { 0.93 } else { 0.84 }), clip: WHOLE });
    out.push(Draw::Box { at: Rect::new(10.0, -402.0, 914.0, 416.0), colour: dark(if shade { 0.93 } else { 0.84 }), clip: WHOLE });
    out
}
/// Where the pages lie: over the game's own page of options in the pause menu (that thing, and how strong it was), over the title, or anywhere (tests).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Place {
    Pause { page: usize, strength: f32 },
    Title,
    Anywhere,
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
            ok: pressed(button::CROSS),
            back: pressed(button::CIRCLE),
            reset: pressed(button::TRIANGLE),
            pointer: self.pointer,
            moved: std::mem::take(&mut self.moved),
            click: std::mem::take(&mut self.click),
            held: self.held,
            wheel: std::mem::take(&mut self.wheel),
        }
    }
    /// The game's own page is drawn again, if it is still there.
    fn shown_again(&mut self) {
        if let Some((page, strength)) = self.hid.take().filter(|p| menus::thing(menus::OPTIONS) == Some(p.0)) {
            menus::set_strength(page, strength);
        }
    }
    fn close(&mut self) {
        self.open.clear();
        self.asked = None;
        crate::pads::catch(None);
        if let Place::Pause { page, strength } = self.place {
            self.hid = Some((page, strength));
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

const NAMES: [&str; 8] = ["pc", "display", "mouse", "keys", "controller", "sound", "game", "quit"];
/// A page as it is now.
fn page(name: &'static str) -> Page {
    let to = |id: &str, label: &str, help: &str| Row::new(&format!("page {id}"), label, help, What::Press(String::new()));
    let of = |keys: &[&str]| keys.iter().filter_map(|k| settings::get().about(k)).map(row).collect::<Vec<_>>();
    let section = |s: &str| settings::get().list().iter().filter(|x| x.key.split_once('.').is_some_and(|k| k.0 == s)).map(row).collect::<Vec<_>>();
    let (title, rows) = match name {
        "display" => (
            "Display and Graphics",
            [
                vec![Row::heading("DISPLAY")],
                of(&["display.resolution", "display.frame_limit", "display.v_sync", "display.low_latency", "display.pictures_between"]),
                vec![Row::heading("GRAPHICS")],
                of(&["graphics.render_scale", "graphics.smoothing", "graphics.sharpening"]),
            ]
            .concat(),
        ),
        "mouse" => ("Mouse", [vec![Row::heading("MOUSE")], section("controls")].concat()),
        "keys" => ("Keyboard and Mouse Buttons", [vec![Row::heading("KEYBOARD AND MOUSE BUTTONS")], section("keys")].concat()),
        "controller" => ("Controller", [vec![Row::heading("CONTROLLER")], section("controller")].concat()),
        "quit" => (
            "Quit Game",
            vec![
                Row::heading("QUIT GAME"),
                Row::new("back", "Go on playing", "", What::Press(String::new())),
                Row::new("quit", "Quit to the desktop", "What was not saved is lost. The game saves by itself at every checkpoint, and you can save on the page of options.", What::Press(String::new())),
            ],
        ),
        "game" => ("Interface", [vec![Row::heading("INTERFACE")], section("game")].concat()),
        "sound" => ("Sound", [vec![Row::heading("SOUND")], section("sound")].concat()),
        _ => (
            "PC Settings",
            vec![
                Row::heading("PC SETTINGS"),
                to("display", "Display and Graphics", "Resolution, frame rate, V-Sync, pictures between frames, DLSS, FSR and XeSS."),
                to("mouse", "Mouse", "How the mouse turns the camera."),
                to("keys", "Keyboard and Mouse Buttons", "Which key does what."),
                to("controller", "Controller", "Which of the controller's buttons does what."),
                to("sound", "Sound", "The device that plays, speakers, and volume."),
                to("game", "Interface", "Button prompts, and what happens while another program is in front."),
                Row::heading("GAME"),
                to("quit", "Quit Game", "Ends the game and goes back to the desktop."),
            ],
        ),
    };
    Page { name: name.into(), title: title.into(), rows }
}

/// The values the page offers for a setting that may be many things, in their order: the player's own always among them.
fn offered(s: &Setting, now: &str) -> Vec<String> {
    let mut l: Vec<String> = match (s.kind, s.key) {
        (Kind::Switch, _) => vec!["off".into(), "on".into()],
        (Kind::Choice(l), _) => l.iter().map(|w| w.to_string()).collect(),
        (Kind::Number(words, ..), "display.frame_limit") => {
            words.iter().map(|w| w.to_string()).chain([30, 60, 90, 120, 144, 165, 240].map(|n| n.to_string())).collect()
        }
        (Kind::Size(words), _) => {
            const SIZES: [[u32; 2]; 14] = [
                [1280, 720], [1280, 800], [1600, 900], [1920, 1080], [1920, 1200], [2560, 1080], [2560, 1440], [2560, 1600], [3440, 1440], [3840, 1080], [3840, 1600], [3840, 2160], [5120, 1440], [5120, 2160],
            ];
            words.iter().map(|w| w.to_string()).chain(SIZES.iter().map(|[w, h]| format!("{w}x{h}"))).collect()
        }
        (Kind::Text, "sound.device") => std::iter::once(String::new()).chain(sdl::sounds().into_iter().map(|d| d.1)).collect(),
        _ => Vec::new(),
    };
    if !l.iter().any(|v| v == now) {
        // (Among numbers and sizes at its place, else last.)
        let size = |v: &str| v.split('x').filter_map(|n| n.parse::<u64>().ok()).product::<u64>();
        let at = l.iter().position(|v| size(v) > size(now) && size(now) > 1).unwrap_or(l.len());
        l.insert(at, now.into());
    }
    l
}
/// What a value is called on the page.
fn called(s: &Setting, value: &str) -> String {
    match (s.key, value) {
        ("display.resolution", "display") => crate::window::screen_size().map_or("The screen's".into(), |[w, h]| format!("The screen's ({w} x {h})")),
        ("display.resolution", v) => v.replace('x', " x "),
        ("display.frame_limit", "display") => match crate::window::display_rate() {
            0 => "The screen's".into(),
            n => format!("The screen's ({})", (n as f64 / 1e3).round()),
        },
        ("display.v_sync", "fast") => "Fast".into(),
        ("display.pictures_between", "1") => "One".into(),
        ("display.pictures_between", "2") => "Two".into(),
        ("display.pictures_between", "3") => "Three".into(),
        ("game.prompts", "keyboard") => "Keyboard and mouse".into(),
        ("game.prompts", "xbox") => "Xbox".into(),
        ("game.prompts", "playstation") => "PlayStation".into(),
        ("graphics.smoothing", "game") => "The game's own".into(),
        ("graphics.smoothing", "dlss") => "NVIDIA DLSS".into(),
        ("graphics.smoothing", "fsr") => "AMD FSR".into(),
        ("graphics.smoothing", "xess") => "Intel XeSS".into(),
        ("sound.device", "") => "The system's choice".into(),
        (_, "same") => "As sideways".into(),
        (_, "none") => "None".into(),
        (_, v) if is_bar(s) => format!("{v} %"),
        (_, v) => {
            let mut c = v.chars();
            c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
        }
    }
}
fn is_bar(s: &Setting) -> bool {
    matches!(s.kind, Kind::Number(..)) && s.key != "display.frame_limit"
}
fn row(s: &Setting) -> Row {
    let now = settings::get().get(s.key);
    let what = match s.kind {
        Kind::Checked(_) => What::Keys(if now.is_empty() { "-".into() } else { now }),
        Kind::Number(_, from, to) if is_bar(s) => {
            let full = now.parse::<i32>().map_or(0.0, |n| (n - from) as f32 / (to - from) as f32);
            What::Bar { full, text: called(s, &now) }
        }
        _ => {
            let l = offered(s, &now);
            let at = l.iter().position(|v| *v == now).unwrap_or(0);
            What::Choice { text: called(s, &now), before: at > 0, after: at + 1 < l.len() }
        }
    };
    let help = if s.next_start { format!("{}\n\nTakes effect at the next start.", s.help) } else { s.help.to_string() };
    Row::new(s.key, s.label, &help, what)
}
/// The value so many further than now (at the end the first one again, if only one step is asked for and there is no more).
fn turned(s: &Setting, by: i32) -> String {
    let now = settings::get().get(s.key);
    match s.kind {
        Kind::Number(words, from, to) if is_bar(s) => match now.parse::<i32>() {
            Ok(n) if n == from && by < 0 && !words.is_empty() => words[0].into(),
            Ok(n) => (n + by).clamp(from, to).to_string(),
            Err(_) if by > 0 => from.to_string(),
            Err(_) => now,
        },
        _ => {
            let l = offered(s, &now);
            let at = l.iter().position(|v| *v == now).unwrap_or(0) as i32 + by;
            l[if at >= l.len() as i32 { 0 } else { at.max(0) as usize }].clone()
        }
    }
}
fn pulled(s: &Setting, full: f32) -> Option<String> {
    let Kind::Number(_, from, to) = s.kind else { return None };
    Some((from + ((to - from) as f32 * full).round() as i32).to_string())
}

/// What buttons do here, one after another to the left of `right`, as the game writes them on its bar at the bottom.
fn prompts(list: &[(u32, &str)], right: f32, y: f32, strength: f32, out: &mut Vec<Draw>) -> Rect {
    let style = Style { font: 0, size: 36.0 };
    let colour = [0.88, 0.88, 0.88, strength];
    let mut x = right;
    for (b, text) in list.iter().rev() {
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
        menus::TITLE => Some(Place::Title),
        _ => None,
    }
}
/// Everything for this frame: what the player did since the last one, then the page as it is.
pub fn draw() -> Vec<Draw> {
    let mut s = STATE.lock().unwrap();
    let time = s.last.replace(Instant::now()).map_or(0.0, |t| t.elapsed().as_secs_f32().min(0.1));
    let mut out = Vec::new();
    if QUESTION.lock().unwrap().is_some() {
        let input = s.input(time);
        if let Some(l) = question(&mut s, &input) {
            return l;
        }
    }
    let place = here();
    if s.open.is_empty() {
        OFFERED.store(place.is_some(), Relaxed);
        s.sign = None;
        let Some(p) = place else {
            WANTED.store(false, Relaxed);
            return out;
        };
        if !WANTED.swap(false, Relaxed) {
            s.sign = Some(match p {
                Place::Pause { .. } => prompts(&[(button::TRIANGLE, "PC Settings")], 640.0, -476.0, 1.0, &mut out),
                _ => prompts(&[(button::TRIANGLE, "Settings")], 140.0, -476.0, 1.0, &mut out),
            });
            return out;
        }
        crate::sounds::play(crate::sounds::PAGE);
        s.go("pc", p);
    }
    OFFERED.store(false, Relaxed);
    // (The menu they were opened from is gone: so are they.)
    match (s.place, place) {
        (Place::Pause { page, .. }, Some(Place::Pause { page: now, .. })) if page == now => menus::set_strength(page, 0.0),
        (Place::Pause { .. }, _) | (Place::Title, None | Some(Place::Pause { .. })) => {
            s.close();
            return out;
        }
        _ => {}
    }
    s.strength = (s.strength + time * 8.0).min(1.0);

    let input = s.input(time);
    let set = |id: &str, v: String| {
        if let Err(e) = settings::set(id, &v) {
            say!("pages: {e}");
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
    for d in &done {
        let of = |id: &str| settings::get().about(id);
        sound = match d {
            Done::Chose => crate::sounds::ROW,
            Done::Turn(id, _) if of(id).is_some_and(is_bar) => crate::sounds::STEP,
            Done::Pull(..) => crate::sounds::STEP,
            Done::Turn(..) | Done::Reset(_) | Done::Ask(_) => crate::sounds::VALUE,
            Done::Press(_) => crate::sounds::PAGE,
            Done::Back => crate::sounds::BACK,
            // (Silent where a bar or a list of values ends, as the game's are.)
            Done::Refuse => 0,
        };
        match d {
            Done::Turn(id, by) => {
                if let Some(x) = of(id) {
                    set(id, turned(x, *by));
                }
            }
            Done::Pull(id, full) => {
                if let Some(v) = of(id).and_then(|x| pulled(x, *full)) {
                    set(id, v);
                }
            }
            Done::Reset(id) => {
                if let Some(x) = of(id) {
                    set(id, x.default.into());
                }
            }
            Done::Press(id) if id == "quit" => crate::window::quit(),
            Done::Press(id) if id == "back" => drop(s.open.pop()),
            Done::Press(id) => {
                if let Some(n) = id.strip_prefix("page ").and_then(|n| NAMES.iter().find(|x| **x == n)) {
                    let place = s.place;
                    s.go(n, place);
                }
            }
            Done::Ask(id) => {
                let pad = id.starts_with("controller.");
                crate::pads::catch(Some(pad));
                s.asked = Some(id.clone());
                s.open.last_mut().unwrap().1.ask(Some(if pad { "Press a button" } else { "Press a key" }));
            }
            Done::Back => drop(s.open.pop()),
            Done::Chose | Done::Refuse => {}
        }
        if s.open.is_empty() {
            crate::sounds::play(sound);
            s.close();
            return out;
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
        Some(What::Press(_)) => l.push((button::CROSS, "Select")),
        Some(What::Keys(_)) if !book.waits() => l.extend([(button::CROSS, "Change"), (button::TRIANGLE, "Default")]),
        Some(What::Choice { .. } | What::Bar { .. }) => l.push((button::TRIANGLE, "Default")),
        _ => {}
    }
    // (In the pause menu the game's own bar says how to go back.)
    let right = if matches!(place, Place::Pause { .. }) {
        640.0
    } else {
        l.push((button::CIRCLE, "Back"));
        760.0
    };
    prompts(&l, right, -476.0, strength, &mut out);
    out
}
/// A key or a button is this control's now, and no other's: what else had it loses it.
fn only_there(id: &str, name: &str) {
    let s = settings::get();
    let section = id.split('.').next().unwrap_or_default();
    for x in s.list().iter().filter(|x| x.key != id && x.key.split('.').next() == Some(section)) {
        let now = s.get(x.key);
        let left: Vec<&str> = now.split(',').map(str::trim).filter(|n| !n.eq_ignore_ascii_case(name)).collect();
        if left.join(", ") != now {
            let _ = settings::set(x.key, &left.join(", "));
        }
    }
    if let Err(e) = settings::set(id, name) {
        say!("pages: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn about(key: &str) -> Setting {
        *settings::all().iter().find(|s| s.key == key).unwrap()
    }
    #[test]
    fn a_value_of_the_players_own_stands_among_the_others() {
        let l = offered(&about("display.frame_limit"), "100");
        assert_eq!(l, ["display", "none", "30", "60", "90", "100", "120", "144", "165", "240"]);
        let l = offered(&about("display.resolution"), "2048x1152");
        assert_eq!(l.iter().position(|v| v == "2048x1152"), Some(6), "{l:?}");
        assert_eq!(offered(&about("display.v_sync"), "on"), ["on", "fast", "off"]);
    }
    #[test]
    fn values_have_names() {
        assert_eq!(called(&about("graphics.render_scale"), "67"), "67 %");
        assert_eq!(called(&about("display.frame_limit"), "144"), "144");
        assert_eq!(called(&about("display.v_sync"), "off"), "Off");
        assert_eq!(called(&about("display.resolution"), "2560x1440"), "2560 x 1440");
        assert_eq!(pulled(&about("sound.volume"), 0.5).as_deref(), Some("50"));
    }
}
