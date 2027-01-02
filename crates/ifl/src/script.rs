//! Plays from a list of steps (for development): the game runs unseen, and somebody has to press its buttons. A step a line, one after
//! another; `#` begins a note:
//!
//!   wait <seconds>                 press <button>[+<button>...] [<seconds>]     hold <button>...     let <button>...
//!   left <x> <y>   right <x> <y>   (sticks, -1 to 1, up is 1)                   until <part of a file's name> [<seconds at most>]
//!   said <seconds at most> <text>  (until a text with that in it stands on the screen: menus, HUD, prompts)
//!   picture <name>                 targets <name> (a picture of every target)    say <text> (with the frame and clock)   end
//!   images                         (what images the card holds, by kind and size: into the log)
//!   trophy <number>                (as if the game had given it)
//!   alone <seconds at most>        (for measuring: until nobody else is at work on this PC, which `tools/alone.ps1` tells by the file `alone` in the port's folder)
//!   still                          (whether it stayed so since then: into the log)
//!   begins <name> [<frames>] [<draws>]   (every target of the first 3 frames, or so many, that have 100 draws or more, or so many)
//!   stop   go                      (the game stands still between two frames, and goes on)
//!   trail on   trail off           (as `--trail`: pictures get a list of all their frame's steps)
//!   skip <program>,... | none      (as `--skip`)
//!   empty off | pixels | corners   (for measuring: draws keep all their commands but give no pixels, or nor any corners)
//!   formats on | off               (for comparing: draws take pipelines made for their buffers' formats, or read them while running)
//!   records card | frames          (for comparing: records of draws in memory the card has itself, or in the frames' memory as before)
//!   carry on | off                 (for comparing: what draws read of memory the card reads across the bus goes along with them, or not)
//!   makers one | all               (for comparing: big frames made on one thread, or on all that make them)
//!   look <program> <name> <bright> [<x>,<y> ...]   (a frame's draws with a program: pictures of their targets before and after each,
//!                                   and in the log what these points hold)
//!   pick <name> <x> <y>            (every draw of the next frame that changes this point of what it draws to: <own folder>/<name>.txt)
//!   more                           (the list goes on while the game runs: what is written behind is played as it comes; tools/do.sh)
//!   pretend <frames a second>      (each frame lasts so long for the game's clock however long it takes; 0: as long as it takes;
//!                                   meanwhile every time in seconds here, `wait` and how long `press` holds, is the game's)
//!   heavy <ms>                     (as soon as smoke and sparks take the card so long in a frame, a blast right before the camera say, the game's time is held as by `pretend 100000`, and
//!                                  the list goes on behind its next `held` or `more`; `heavy <ms> go`: the same with time going on)
//!   slowed off | on | now          (what the card was busy with where the rate falls far, into the log as in play: not, or now: `slowed.rs`)
//!   limiter <pictures a second>    (as if RivaTuner or the graphics driver held them to so many; 0: nobody does)
//!   frames <n>                     limit <frames a second> (0: none)      follow <n> (the hero's place into the log every n frames; 0: not)
//!   steps <name> [<low> <high>]    (what goes on by the frame instead of by time, at two pretended rates: <own folder>/<name>.txt)
//!   find start|fell|rose|same|changed|near [%<within>] <number>...   (a number found by how it changes: into the log)
//!   writes|uses <place> [<frames>] (who writes four bytes there, or reads them too: into the log; a place in the program as +<offset>, an address in hex, or `object0+120`)
//!   track <place> <frames>         (how far the float there goes a frame and a second of the game's: into the log)
//!   spoken                         (which languages the game's own letters are enough for: into the log)
//!   tongue <language> | off        (the port's own words in a language this copy hasn't got: japanese, korean, chinese, chinese_s, russian, ...)
//!   where                          (where every thread of the program stands: into the log)
//!   clock                          (the clock's factors that aren't 1 and its pulse of slow motion: into the log)
//!   upgrade <name>|0x<number> [<flags>]   (gives the hero an upgrade through the game's own setter: its flags and 7, or those given)
//!   peek <place> [x|q|d|f|b|s] [<how many>]     poke <place> <kind> <values>...     call <function> <arguments>...
//!   play <seconds>                 (the test player goes after the mission: fights, goes where its sign stands, does what prompts ask for; hit points and neon kept full)
//!   fight <seconds> [alive [<how many>]]     words on|off     (a test player that aims and fires at who is after the hero, by the game's clock, until so many are down; `alive`: hit
//!                                  points and neon are kept full. The texts of menus and HUD into the log as they change)
//!   spans <name> [<frames>]        (who did what when in so many frames, 20 if not said: <own folder>/<name>-spans.txt, `tools/spans.py`)
//!   bodies [<metres>]     throw <thing> <x> <y> <z>     (what the physics can throw about near the hero, `object0` the nearest; a thing gets a speed, in
//!                                  centimetres a second, by the engine's own function)
//!   log <every n frames> <place> [<kind>] [<how many>]   (into the log with the frame and the game's clock; `log 0`: no more)
//!                                  (places and arguments as `probe.rs` says: `player+1a308 f` is the hero's neon)
//!   sources                        (the power sources in the world, nearest first: `source<n>` in a place)
//!   particles [records]            (every particle system, the fullest first: into the log and <own folder>/particles<n>.txt; with the
//!                                  records they are drawn from: particles<n>.bin)
//!   particles watch <frames> <cm>  (over so many frames: drawn pieces of ribbons longer than that, into the log)
//!   menus                          (everything of the menus and the HUD, as it hangs together: <own folder>/menus<n>.txt)
//!   objects <table> [<offset>...]  (every object of a class, nearest first: `object<n>` in a place; `log <n> objects+120 f 3` logs each)
//!   near <metres>                  (the classes of what stands so near the hero, by their tables, the most first)
//!   mark <name> <x> <y>            (the open map: the place in the world under that point of a 1920x1080 picture gets a name)
//!   land <name> [<cm up>]          (the hero put over it, 6000 cm above the world's zero if not said, to come down by herself)
//!   goto <place> [<ahead> [<up>]]  (the hero put so many cm in front of it, facing it; `goal`: where the task's sign stands on the map; or <x>,<y>,<z>)
//!   signs <name>                   (every sign of the map: <own folder>/signs-<name>.txt)     people [<metres>]   (who is about, `object<n>` in a place)
//!   kind <number> [<metres>]       (everything of one of the engine's kinds, nearest first: `probe.rs`)
//!   alive on | off                 (the hero's hit points and neon stay full)     weaken <points>   (nobody after her has more hit points; 0: as they are)
//!   face <x>,<y>,<z> | <place> [<cm up>]   (the view turned there with the mouse; `object0` as the last `objects` told them)
//!   blocks off | on | always      (smoke's large squares by blocks of points: never, where it pays, in any case: `draw::blocks`)
//!   trial <one step> | <another>   (two ways by turns from frame to frame, switches and the like; `trial off`: what both took goes into the log, `trial.rs`)
//!   put <x> <y> <z> [<heading> [<pitch>]]  (the hero put there; both the hero and the camera turned so, in radians)
//!   moving [<metres>] [<frames>] [<table>]  (what moves near the hero, seen twice so many frames apart, the farthest first: `object<n>` in a place)
//!   stand <table> [<metres>]  (the hero put where the nearest thing of a class is, by its table as `near` tells it: +e6fc10 the signs where races and the like start)
//!   film <name> <pictures> [<every n frames>] [<shrink>]   (pictures of frames shown: <own folder>/<name>/, with times.txt)
//!   rest <seconds>                (as `wait`, but real seconds even while a rate is pretended)
//!   lap <name>                    (how the frames were since the last one of these, `laps.rs`)
//!   watch on|off                  (the watch over the pictures shown, on in test runs: `watching.rs`)
//!   lost                          (as if the card stopped answering now: the port has to end in order, with code 1)
//!   mistake [aside]               (the port makes a mistake, in something the game calls or on a thread of its own: the log has to say which)
//!   slice <ms>                    (the main thread's share of a load a frame, 0: as the game has it, `packages.rs`)
//!   between auto | off | 0 to 3    (pictures between the game's frames: as many as there is room for, none, so many; and for tests
//!                                  same <name>, keep <name>, with <name>, rules <file>: `between.rs`)
//!   upscale off | dlss | fsr | xess   (in the place of the game's anti-aliasing: `upscaler.rs`)
//!   sharpen <0 to 100>            (the picture crisper behind the smoothing or the upscaler, the interface not)
//!   mask <0 to 1000>              (how much of a change by rain, smoke and fire counts for the upscalers, in hundredths: 400; 0: they aren't told)
//!   shows wait | newest | at once  (how frames wait for the display, for comparing)       asleep on | off   (as if it took no pictures)
//!   walk <x>,<y> [<cm>] [<seconds>]   (on foot, or with what is held, until so near or so long over: `fighter.rs`)
//!   mouse <dx> <dy>                (the mouse moves so many counts, right and down more: mouse look, `mouse.rs`)

use crate::pads::NOW;
use crate::{display, files, say};
use std::path::Path;
use std::time::{Duration, Instant};

const BUTTONS: [(&str, u32); 17] = [
    ("l3", 0x2),
    ("r3", 0x4),
    ("options", 0x8),
    ("up", 0x10),
    ("right", 0x20),
    ("down", 0x40),
    ("left", 0x80),
    ("l2", 0x100),
    ("r2", 0x200),
    ("l1", 0x400),
    ("r1", 0x800),
    ("triangle", 0x1000),
    ("circle", 0x2000),
    ("cross", 0x4000),
    ("square", 0x8000),
    ("touchpad", 0x10_0000),
    ("none", 0),
];

/// What a trial's two ways may do between two frames (`trial.rs`): one number put somewhere.
pub enum Turn {
    Switch(&'static std::sync::atomic::AtomicBool, bool),
    Helpers([u32; 2]),
    Skip(Vec<String>),
    Blocks(u32),
}
impl Turn {
    fn of(s: Step) -> Option<Turn> {
        match s {
            Step::Switch(s, on) => Some(Turn::Switch(s, on)),
            Step::ByHand(on) => Some(Turn::Switch(&draw::programs::HANDS, on)),
            Step::Blocks(how) => Some(Turn::Blocks(how)),
            Step::Skip(l) => Some(Turn::Skip(l)),
            Step::Early(on) => Some(Turn::Switch(&crate::begins::EARLY, on)),
            Step::Helpers(n) => Some(Turn::Helpers(n)),
            _ => None,
        }
    }
    pub fn go(&self) {
        match self {
            Turn::Switch(s, on) => s.store(*on, std::sync::atomic::Ordering::Relaxed),
            Turn::Helpers(n) => crate::jobs::help(*n),
            Turn::Blocks(how) => draw::blocks::ON.store(*how, std::sync::atomic::Ordering::Relaxed),
            Turn::Skip(l) => drop(draw::card().map(|k| k.skip.lock().clone_from(l))),
        }
    }
}
/// Ways of the port's own that can be turned off within a run, to compare: their names, and what says whether they are on.
static SWITCHES: [(&str, &std::sync::atomic::AtomicBool); 36] = [
    ("strands", &draw::play::STRANDS_ON),
    ("voices", &crate::scenes::VOICES),
    ("runs_later", &crate::runs::ON),
    ("joins", &draw::play::JOINS),
    ("share", &crate::jobs::SHARES),
    ("leads", &crate::jobs::LEADS),
    ("cuts_runs", &display::CUTS_RUNS),
    ("even_steps", &crate::evenly::ON),
    ("even_shown", &crate::window::EVENLY),
    ("loads_wait", &display::WAITS_FOR_LOADS),
    ("signs_go", &crate::marks::ON),
    ("places_by_blocks", &crate::sounds::BY_BLOCKS),
    ("sounds_timed", &crate::sounds::TIMED),
    ("whole_time", &crate::ticks::WHOLE),
    ("boom", &crate::boom::ON),
    ("looks_stay", &crate::looks::KEEP),
    ("shutter", &crate::shutter::ON),
    ("minds", &crate::often::MINDFUL),
    ("ways", &crate::often::WAYS_IN_TURN),
    ("obstacles", &crate::obstacles::OURS),
    ("casters", &crate::casters::ON),
    ("waves", &crate::waves::SHARED),
    ("waves_checked", &crate::waves::CHECKED),
    ("both", &draw::programs::BOTH),
    ("asks_ahead", &draw::list::ASKS_AHEAD),
    ("small", &display::SMALL),
    ("finished_lists", &display::FINISHED),
    ("flights", &crate::flights::ON),
    ("steady", &draw::steady::ON),
    ("turns", &crate::window::TURNS),
    ("television", &crate::window::TELEVISION),
    ("finished", &screen::window::FINISHED),
    ("outside", &screen::outside::ON),
    ("hits_brought", &crate::compute::BRINGS),
    ("hits_back", &crate::compute::BACK_AGAIN),
    ("hits_split", &crate::compute::SPLITS),
];
enum Step {
    Wait(f64),
    Rest(f64),
    Press(u32, f64),
    Hold(u32),
    Let(u32),
    Stick(usize, f64, f64),
    Images,
    Trophy(u32),
    Mark(String, f32, f32),
    Land(String, f32),
    Drop(f32),
    Alone(f64),
    StillAlone,
    Until(String, f64),
    Said(f64, String),
    Drawn(u32, f64),
    Picture(String, bool),
    Begins(String, u32, usize),
    Say(String),
    Lap(String),
    Still(bool),
    Trail(bool),
    Skip(Vec<String>),
    Empty(u8),
    Formats(bool),
    Records(bool),
    RecordsNear(bool),
    Carry(bool),
    OneMaker(bool),
    CardMarks(bool),
    /// Whether what the card found out about the particles is taken in once the frame is handed over, or where the game has it; whether their lights are checked (`compute`).
    Settles((bool, bool)),
    /// Whether programs of packages stay on the disk until they are asked for, where play isn't known to use them.
    Programs(u8),
    /// How many draws one of the engine's jobs writes down at most (0: as the game has it).
    Early(bool),
    Lookouts(bool),
    ByHand(bool),
    Blocks(u32),
    Ahead(u32),
    Split(u32, bool),
    /// How many further threads help with the game's jobs, with its own and beside them (`jobs::help`).
    Helpers([u32; 2]),
    /// One of the port's own ways of doing something, on or off, to compare (`SWITCHES`).
    /// Places of `IFL_SINCE` (`ticks::since`).
    Since(Vec<String>),
    /// Where every thread stands, into the log.
    Where,
    /// Which languages the game's own letters are enough for, into the log.
    Spoken,
    /// The port's own words in another language.
    Tongue(String),
    Switch(&'static std::sync::atomic::AtomicBool, bool),
    NamesAll(bool),
    Apart(u8),
    Trace(bool),
    Constants(String, u32, Vec<String>),
    Layer(String, u32, String),
    Shows(gpu::Present),
    Asleep(bool),
    Upscale(String),
    Sharpen(u32),
    Mask(u32),
    Dice(String),
    Spans(String, u32),
    Bench(String, Vec<(u32, u32)>),
    About(bool),
    Sway(f32),
    MaskTell(String),
    World(u32),
    Solids,
    Cloth(Vec<String>),
    Between(Vec<String>),
    Eye(Vec<String>),
    Cores(sys::cores::Plan),
    Look(draw::LookAt),
    Tasks,
    Warp(u64, Option<u64>, u32, Option<String>),
    Pretend(Vec<u32>),
    Frames(u64),
    Limit(f64),
    /// As if a program outside held the pictures to so many a second.
    Limiter(f64),
    Finer(u32),
    /// Programs used for the first time are noted from here on (`begin`), or go into a file.
    Firsts(String),
    Set(String, String),
    /// Pressed, let go.
    Key(Vec<keys::Bound>, (bool, bool)),
    /// As if the window were in front, or behind (`window::ACTS`).
    Front(u32),
    Follow(u32),
    Steps(String, u32, u32),
    Find(String),
    Writes(String, u32, bool),
    Track(String, u32),
    Upgrade(String, Option<u32>),
    Clock,
    Peek(String, String, u32),
    Poke(String, String, Vec<String>),
    /// The test player fights for so many seconds of the game's; the texts on the screen into the log as they change (`fighter`).
    Fight(f32, bool, bool, u32),
    Words(bool),
    Signs(String),
    People(f32),
    Kind(usize, f32),
    Alive(bool),
    Weaken(f32),
    Blow(Option<f32>),
    Face(String, f32),
    Heavy(f64, bool),
    Slowed(String),
    Held,
    Trial(Option<([String; 2], [Turn; 2])>),
    /// What the physics can throw about within so many metres.
    Bodies(f32),
    /// A thing gets a speed, in centimetres a second.
    Throw(String, [f32; 3]),
    Call(String, Vec<String>),
    Log(u32, String, String, u32),
    Sources,
    Particles(bool),
    WatchParticles(u32, f32),
    Menus,
    Menu(String),
    Page(String),
    Shapes(String),
    Sounds(bool),
    Point(f32, f32),
    Click,
    Notch(f32),
    Letters(bool),
    Objects(String),
    Near(f32),
    Stand(String, f32),
    Moving(f32, u32, Option<u64>),
    Goto(String, f32, f32),
    Put([f32; 3], Option<[f32; 2]>),
    Film(String, u32, u32, u32),
    Watch(bool),
    Cuts(bool),
    Slice(f64),
    Pool(String),
    /// The scripts' collector: often, or as the game has it.
    Collect(String),
    /// The game's HDR, whatever the display takes.
    Hdr(String),
    Lost,
    Mistake(bool),
    Mouse(f64, f64),
    Walk([f32; 2], f32, f32),
    Hand(f64, f64, u64),
    More,
    End,
}
fn buttons(text: &str) -> Result<u32, String> {
    text.split('+').map(|b| BUTTONS.iter().find(|x| x.0 == b).map(|x| x.1).ok_or(format!("no button is called {b}"))).try_fold(0, |a, b| Ok(a | b?))
}
/// How the program's threads are laid out on the processor's cores, by its word (`sys::cores`).
pub fn cores(word: &str) -> Result<sys::cores::Plan, String> {
    Ok(match word {
        "all" => sys::cores::Plan::All,
        "home" => sys::cores::Plan::Home,
        "split" => sys::cores::Plan::Split,
        "near" => sys::cores::Plan::Near,
        w => return Err(format!("cores all, home, split or near, not {w}")),
    })
}
fn step(line: &str) -> Result<Step, String> {
    let w: Vec<&str> = line.split_whitespace().collect();
    let number = |i: usize, or: Option<f64>| match w.get(i) {
        Some(t) => t.parse::<f64>().map_err(|_| format!("{t} isn't a number")),
        None => or.ok_or("a number is missing".to_string()),
    };
    let word = |i: usize| w.get(i).copied().ok_or("something is missing".to_string());
    let rest = || w[1..].join(" ");
    Ok(match w[0] {
        "wait" => Step::Wait(number(1, None)?),
        "rest" => Step::Rest(number(1, None)?),
        "press" => Step::Press(buttons(word(1)?)?, number(2, Some(0.12))?),
        "hold" => Step::Hold(buttons(word(1)?)?),
        "let" => Step::Let(buttons(word(1)?)?),
        "left" => Step::Stick(0, number(1, None)?, number(2, None)?),
        "right" => Step::Stick(2, number(1, None)?, number(2, None)?),
        "until" => Step::Until(word(1)?.into(), number(2, Some(60.0))?),
        "said" => Step::Said(number(1, None)?, word(2).map(|_| w[2..].join(" "))?),
        "drawn" => Step::Drawn(number(1, None)? as u32, number(2, Some(90.0))?),
        "picture" => Step::Picture(rest(), false),
        "targets" => Step::Picture(rest(), true),
        "begins" => Step::Begins(word(1)?.into(), number(2, Some(3.0))? as u32, number(3, Some(100.0))? as usize),
        "say" => Step::Say(rest()),
        "lap" => Step::Lap(rest()),
        "images" => Step::Images,
        "trophy" => Step::Trophy(number(1, None)? as u32),
        "alone" => Step::Alone(number(1, Some(600.0))?),
        "still" => Step::StillAlone,
        "stop" => Step::Still(true),
        "go" => Step::Still(false),
        "trail" => Step::Trail(word(1)? == "on"),
        "formats" => Step::Formats(word(1)? == "on"),
        "carry" => Step::Carry(word(1)? == "on"),
        "trace" => Step::Trace(word(1)? == "on"),
        "apart" => Step::Apart(match word(1)? { "all" => draw::APART_ALL, "one" => draw::APART_ONE, "batch" => draw::APART_BATCH, "hold" => draw::APART_HOLD, "none" => draw::APART_NONE, w => return Err(format!("apart all, one, batch, hold or none, not {w}")) }),
        "by_hand" => Step::ByHand(word(1)? == "on"),
        "blocks" => Step::Blocks(["off", "on", "always"].iter().position(|x| w.get(1) == Some(x)).ok_or("blocks off, on or always")? as u32),
        "switch" => {
            let on = matches!(word(2)?, "on");
            match (word(1)?, SWITCHES.iter().find(|s| s.0 == w[1])) {
                ("waits_name_all", _) => Step::NamesAll(on),
                (_, Some((_, s))) => Step::Switch(s, on),
                (n, _) => return Err(format!("no switch {n}: waits_name_all, {}", SWITCHES.map(|s| s.0).join(", "))),
            }
        }
        "where" => Step::Where,
        "spoken" => Step::Spoken,
        "tongue" => Step::Tongue(word(1)?.into()),
        "since" => Step::Since(w[1..].iter().map(|x| x.to_string()).collect()),
        "lookouts" => Step::Lookouts(word(1)? == "on"),
        "early" => Step::Early(match word(1)? { "on" => true, "off" => false, w => return Err(format!("early on or off, not {w}")) }),
        "ahead" => Step::Ahead(number(1, None)? as u32),
        "helpers" => Step::Helpers(crate::jobs::many(word(1)?).ok_or("helpers <n>+<m>, 8 of each at most")?),
        "split" => Step::Split(number(1, None)? as u32, w.get(2) == Some(&"each")),
        "programs" => Step::Programs(match word(1)? { "all" => 0, "used" => 1, "asked" => 2, w => return Err(format!("programs all, used or asked, not {w}")) }),
        "settles" => Step::Settles(match word(1)? { "later" => (true, false), "check" => (true, true), "own" => (false, false), w => return Err(format!("settles later, own or check, not {w}")) }),
        "marks" => Step::CardMarks(match word(1)? { "card" => true, "thread" => false, w => return Err(format!("marks card or thread, not {w}")) }),
        "constants" => Step::Constants(word(1)?.into(), number(2, Some(1.0))? as u32, w.get(3).map_or(Vec::new(), |l| l.split(',').map(str::to_string).collect())),
        "layer" => Step::Layer(word(1)?.into(), number(2, None)? as u32, word(3)?.into()),
        "asleep" => Step::Asleep(word(1)? == "on"),
        "shows" => {
            Step::Shows(match w[1..] {
                ["wait"] => gpu::Present::Wait,
                ["newest"] => gpu::Present::Newest,
                ["at", "once"] => gpu::Present::Immediate,
                _ => return Err("shows wait | newest | at once".into()),
            })
        }
        "upscale" => Step::Upscale(word(1)?.into()),
        "sharpen" => Step::Sharpen(number(1, None)? as u32),
        "sway" => Step::Sway(number(1, None)? as f32),
        "mask" if w.get(1) == Some(&"tell") => Step::MaskTell(word(2)?.into()),
        "mask" => Step::Mask(number(1, None)? as u32),
        "dice" => Step::Dice(word(1)?.into()),
        "spans" => Step::Spans(word(1)?.into(), number(2, Some(20.0))? as u32),
        "bench" => {
            let hex = |x: &str| u32::from_str_radix(x.trim_start_matches("0x"), 16).ok();
            Step::Bench(word(1)?.into(), w[2..].iter().filter_map(|x| x.split_once(':')).filter_map(|(a, b)| Some((hex(a)?, hex(b)?))).collect())
        }
        "about" => Step::About(word(1)? == "on"),
        "solids" => Step::Solids,
        "world" if w.get(1) == Some(&"mark") => Step::World(u32::MAX),
        "world" => Step::World(number(1, None)? as u32),
        "between" => Step::Between(w[1..].iter().map(|x| x.to_string()).collect()),
        "eye" => Step::Eye(w[1..].iter().map(|x| x.to_string()).collect()),
        "cores" => Step::Cores(cores(word(1)?)?),
        "makers" => Step::OneMaker(match word(1)? { "one" => true, "all" => false, w => return Err(format!("makers one or all, not {w}")) }),
        "records" if matches!(w.get(1), Some(&"near") | Some(&"over")) => Step::RecordsNear(word(1)? == "near"),
        "records" => Step::Records(match word(1)? { "card" => true, "frames" => false, w => return Err(format!("records card, frames, near or over, not {w}")) }),
        "empty" => Step::Empty(match word(1)? { "off" => 0, "pixels" => 1, "corners" => 2, w => return Err(format!("empty off, pixels or corners, not {w}")) }),
        "skip" => Step::Skip(word(1)?.split(',').filter(|w| *w != "none").map(str::to_string).collect()),
        "look" => {
            let point = |t: &&str| t.split_once(',').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?))).ok_or(format!("{t} isn't a point"));
            let points = w.iter().skip(4).map(|t| point(t)).collect::<Result<_, _>>()?;
            Step::Look(draw::LookAt { program: word(1)?.into(), name: crate::places::own().join(word(2)?), bright: number(3, Some(1.0))? as f32, points })
        }
        "pick" => {
            let point = (number(2, None)? as u32, number(3, None)? as u32);
            Step::Look(draw::LookAt { program: "*".into(), name: crate::places::own().join(word(1)?), bright: 1.0, points: vec![point] })
        }
        "tasks" => Step::Tasks,
        "warp" => {
            let hex = |t: &str| u64::from_str_radix(t.trim_start_matches("0x"), 16).map_err(|_| format!("{t} isn't a number in hex"));
            let checkpoint = match w.get(2) {
                None | Some(&"-") => None,
                Some(t) => Some(hex(t)?),
            };
            let flags = w.get(3).map(|t| hex(t)).transpose()?.map_or(crate::warp::DEVELOPERS, |f| f as u32);
            Step::Warp(hex(word(1)?)?, checkpoint, flags, w.get(4).map(|t| t.to_string()))
        }
        "slowed" => Step::Slowed(word(1)?.into()),
        "heavy" => Step::Heavy(number(1, None)?, w.get(2) != Some(&"go")),
        "held" => Step::Held,
        "pretend" => Step::Pretend(w[1..].iter().map(|r| r.parse().map_err(|_| format!("pretend <rate>..., not {r}"))).collect::<Result<_, _>>()?),
        "cloth" => Step::Cloth(w[1..].iter().map(|x| x.to_string()).collect()),
        "frames" => Step::Frames(number(1, None)? as u64),
        "limit" => Step::Limit(number(1, None)?),
        "limiter" => Step::Limiter(number(1, None)?),
        "firsts" => Step::Firsts(word(1)?.into()),
        "finer" => Step::Finer(number(1, None)? as u32),
        // (Settings as the player changes them: at once, and in the run's own file.)
        "set" => Step::Set(word(1)?.into(), w[2..].join(" ")),
        // (Keys, mouse buttons and the wheel as the window tells them: `key down W`, `key up W`, `key press Mouse1`, `key press WheelUp`.)
        "key" => {
            let how = match word(1)? { "down" => (true, false), "up" => (false, true), "press" => (true, true), w => return Err(format!("key down, up or press, not {w}")) };
            Step::Key(keys::bound(word(2)?)?, how)
        }
        "front" => Step::Front(match word(1)? { "on" => 1, "off" => 2, w => return Err(format!("front on or off, not {w}")) }),
        "follow" => Step::Follow(number(1, None)? as u32),
        "steps" => Step::Steps(w.get(1).unwrap_or(&"steps").to_string(), number(2, Some(30.0))? as u32, number(3, Some(120.0))? as u32),
        "find" => Step::Find(rest()),
        "writes" | "uses" | "track" => {
            let t = word(1)?.to_string();
            if w[0] != "track" { Step::Writes(t, number(2, Some(60.0))? as u32, w[0] == "uses") } else { Step::Track(t, number(2, Some(120.0))? as u32) }
        }
        "upgrade" => Step::Upgrade(word(1)?.into(), w.get(2).map(|t| u32::from_str_radix(t.trim_start_matches("0x"), 16).map_err(|_| format!("{t} isn't a number in hex"))).transpose()?),
        "clock" => Step::Clock,
        "peek" => Step::Peek(word(1)?.into(), w.get(2).unwrap_or(&"x").to_string(), number(3, Some(1.0))? as u32),
        "poke" => Step::Poke(word(1)?.into(), word(2)?.into(), w[3..].iter().map(|x| x.to_string()).collect()),
        "fight" => Step::Fight(number(1, None)? as f32, match w.get(2) {
            None => false,
            Some(&"alive") => true,
            Some(w) => return Err(format!("fight <seconds> [alive [<how many>]], not {w}")),
        }, false, number(3, Some(f64::MAX))? as u32),
        "play" => Step::Fight(number(1, None)? as f32, true, true, u32::MAX),
        "words" => Step::Words(word(1)? == "on"),
        "bodies" => Step::Bodies(number(1, Some(40.0))? as f32),
        "throw" => Step::Throw(word(1)?.into(), [number(2, None)? as f32, number(3, None)? as f32, number(4, None)? as f32]),
        "call" => Step::Call(word(1)?.into(), w[2..].iter().map(|x| x.to_string()).collect()),
        "log" => match number(1, None)? as u32 {
            0 => Step::Log(0, String::new(), String::new(), 0),
            n => Step::Log(n, word(2)?.into(), w.get(3).unwrap_or(&"x").to_string(), number(4, Some(1.0))? as u32),
        },
        "sources" => Step::Sources,
        "particles" if w.get(1) == Some(&"watch") => Step::WatchParticles(number(2, Some(300.0))? as u32, number(3, Some(300.0))? as f32),
        "particles" => Step::Particles(w.get(1) == Some(&"records")),
        "menus" => Step::Menus,
        "menu" => Step::Menu(word(1)?.into()),
        "page" => Step::Page(word(1)?.into()),
        "shapes" => Step::Shapes(word(1)?.into()),
        "sounds" => Step::Sounds(word(1)? == "on"),
        "point" => Step::Point(number(1, None)? as f32, number(2, None)? as f32),
        "click" => Step::Click,
        "notch" => Step::Notch(number(1, Some(1.0))? as f32),
        "letters" => Step::Letters(word(1)? == "on"),
        "objects" => Step::Objects(rest()),
        "signs" => Step::Signs(word(1)?.into()),
        "people" => Step::People(number(1, Some(60.0))? as f32),
        "kind" => Step::Kind(number(1, None)? as usize, number(2, Some(300.0))? as f32),
        "alive" => Step::Alive(word(1)? == "on"),
        "weaken" => Step::Weaken(number(1, None)? as f32),
        "blow" => Step::Blow(if w.len() > 1 { Some(number(1, None)? as f32) } else { None }),
        "face" => Step::Face(word(1)?.into(), number(2, Some(0.0))? as f32),
        "trial" if w.get(1) == Some(&"off") => Step::Trial(None),
        "trial" => {
            let (a, b) = line.trim().strip_prefix("trial").and_then(|l| l.split_once('|')).ok_or("trial <one step> | <another>, or trial off")?;
            let turn = |l: &str| Turn::of(step(l.trim())?).ok_or(format!("{} isn't for a trial", l.trim()));
            Step::Trial(Some(([a, b].map(|l| l.trim().into()), [turn(a)?, turn(b)?])))
        }
        "near" => Step::Near(number(1, Some(30.0))? as f32),
        "mark" => Step::Mark(word(1)?.into(), number(2, None)? as f32, number(3, None)? as f32),
        "drop" => Step::Drop(number(1, None)? as f32 * 100.0),
        "land" => Step::Land(word(1)?.into(), number(2, Some(6000.0))? as f32),
        "moving" => Step::Moving(
            number(1, Some(60.0))? as f32,
            number(2, Some(15.0))? as u32,
            w.get(3).map(|t| u64::from_str_radix(t.trim_start_matches('+'), 16).map_err(|_| format!("{t} isn't a table"))).transpose()?,
        ),
        "stand" => Step::Stand(word(1)?.into(), number(2, Some(60.0))? as f32),
        "put" => Step::Put([number(1, None)? as f32, number(2, None)? as f32, number(3, None)? as f32], if w.len() > 4 { Some([number(4, None)? as f32, number(5, Some(0.0))? as f32]) } else { None }),
        "goto" => Step::Goto(word(1)?.into(), number(2, Some(150.0))? as f32, number(3, Some(0.0))? as f32),
        "walk" => {
            let p: Vec<f32> = word(1)?.split(',').filter_map(|n| n.parse().ok()).collect();
            Step::Walk(p.try_into().map_err(|_| "walk <x>,<y> [<cm>] [<seconds>]")?, number(2, Some(600.0))? as f32, number(3, Some(30.0))? as f32)
        }
        "hand" => Step::Hand(number(1, None)?, number(2, Some(1.0))?, number(3, Some(1.0))? as u64),
        "mouse" => Step::Mouse(number(1, None)?, number(2, Some(0.0))?),
        "lost" => Step::Lost,
        "mistake" => Step::Mistake(w.len() > 1),
        "slice" => Step::Slice(number(1, None)?),
        "pool" => Step::Pool(word(1)?.into()),
        "collect" => Step::Collect(word(1)?.into()),
        "hdr" => Step::Hdr(word(1)?.into()),
        "watch" => Step::Watch(matches!(word(1)?, "on")),
        "cuts" => Step::Cuts(matches!(word(1)?, "on")),
        "film" => Step::Film(word(1)?.into(), number(2, None)? as u32, number(3, Some(1.0))? as u32, number(4, Some(2.0))? as u32),
        "more" => Step::More,
        "end" => Step::End,
        other => return Err(format!("{other} isn't a step")),
    })
}

/// A place for `writes` and `track`: `+<offset>` in the program, an address, or by a thing's name as in the other steps (`object0+120`).
fn address(text: &str) -> Result<u64, String> {
    match text.strip_prefix('+') {
        Some(o) => u32::from_str_radix(o, 16).map(|o| host::at(o) as u64).map_err(|_| format!("{text} isn't a place")),
        None => match u64::from_str_radix(text.trim_start_matches("0x"), 16) {
            Ok(a) => Ok(a),
            Err(_) => crate::probe::place(text).map(|a| a as u64),
        },
    }
}
/// Whether nobody else is at work here now, as `tools/alone.ps1` sees it.
fn alone() -> bool {
    crate::places::own().join("alone").is_file()
}
/// Others came since the last `alone`; and which of the looks at it is the last.
static OTHERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ROUND: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Whether every step of a list can be read.
pub fn check(file: &Path) -> Result<(), String> {
    read(file, 0).map(|_| ())
}
/// Reads the list and begins playing it.
pub fn start(file: &Path) -> Result<(), String> {
    let steps = read(file, 0)?.1;
    files::SEEN.lock().unwrap().0 = true;
    crate::pads::BY_SCRIPT.store(true, std::sync::atomic::Ordering::Relaxed);
    let file = file.to_path_buf();
    let run = move || {
        let more = matches!(steps.last(), Some((_, Step::More)));
        let mut done = read(&file, 0).map_or(0, |r| r.0);
        for (l, s) in steps {
            // (`heavy` has held the game's time: what was to lead there is left out.)
            if matches!(s, Step::Held | Step::More) {
                crate::laps::HELD.store(false, std::sync::atomic::Ordering::Relaxed);
            } else if crate::laps::HELD.load(std::sync::atomic::Ordering::Relaxed) {
                continue;
            }
            play(&l, s);
        }
        while more {
            match read(&file, done) {
                Ok((n, steps)) => {
                    done = n;
                    for (l, s) in steps {
                        play(&l, s);
                        say!("done: {l}");
                    }
                }
                // (A slip in what was written behind: none of it is played, and the list goes on after it.)
                Err(e) => {
                    say!("refused: {e}");
                    done = std::fs::read_to_string(&file).map_or(done, |t| t.matches('\n').count());
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    std::thread::Builder::new().name("player".into()).spawn(run).map_err(|e| e.to_string())?;
    Ok(())
}
/// The steps behind the first `from` lines, and how many lines there are. (A line counts once its end is written.)
fn read(file: &Path, from: usize) -> Result<(usize, Vec<(String, Step)>), String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("the list of steps can't be read: {e}"))?;
    let all: Vec<&str> = text[..text.rfind('\n').map_or(0, |i| i + 1)].lines().collect();
    let lines = all.iter().enumerate().skip(from).map(|(i, l)| (i, l.split('#').next().unwrap_or("").trim())).filter(|l| !l.1.is_empty());
    let steps = lines.map(|(i, l)| Ok((l.to_string(), step(l).map_err(|e| format!("line {}: {e}", i + 1))?))).collect::<Result<_, String>>()?;
    Ok((all.len(), steps))
}
/// Waits until the game's frames reach `until`. (Not while the game is held: no frame would come.)
fn frames_until(until: u64) {
    if display::STILL.load(std::sync::atomic::Ordering::Relaxed) {
        say!("  the game is held (`stop`): no frames come until `go`");
        return;
    }
    while display::frames() < until {
        std::thread::sleep(Duration::from_millis(1));
    }
}
/// Has `tools/alone.ps1` watch what else is at work on this PC, from the first `alone` on until no copy of the port runs any more. (Where that script isn't, nobody
/// watches, and a run is never alone.)
fn looks_for_others() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let script = Path::new("tools/alone.ps1");
        if script.is_file() {
            let mut c = std::process::Command::new("powershell");
            c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(script).arg(crate::places::own());
            #[cfg(windows)]
            std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // (no window of its own)
            let _ = c.spawn();
        }
    });
}
/// Waits until the game has begun two frames since the one `from`: on a busy PC a frame may take longer than a button is held, and the game would never see it.
/// (Not where it draws none: while it loads, or stands still.)
fn seen_since(from: u64) {
    let since = Instant::now();
    while from != 0 && crate::display::frames() < from + 2 && since.elapsed().as_millis() < 700 {
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}
/// Buttons go in or come out; the triggers go all the way with their bits, as a controller's do (the game reads how far they are in).
fn press(b: u32, down: bool) {
    let mut n = NOW.lock().unwrap();
    if down { n.buttons |= b } else { n.buttons &= !b }
    for (i, bit) in [0x100, 0x200].into_iter().enumerate() {
        if b & bit != 0 {
            n.triggers[i] = if down { 255 } else { 0 };
        }
    }
}
fn play(line: &str, s: Step) {
    // (While a rate is pretended, seconds of the game's time: so many frames. Holding a button for real seconds would hold it for a
    // different time at each rate.)
    // (Not where its time all but stands still, `heavy`.)
    let sleep = |n: f64| match crate::steps::pretended().filter(|r| *r < 10_000.0) {
        Some(rate) => frames_until(display::frames() + (n.max(0.0) * rate).round().max(1.0) as u64),
        None => std::thread::sleep(Duration::from_secs_f64(n.max(0.0))),
    };
    if !matches!(s, Step::Wait(_)) {
        say!("step: {line}");
    }
    match s {
        Step::Wait(n) => sleep(n),
        Step::Rest(n) => std::thread::sleep(Duration::from_secs_f64(n.max(0.0))),
        Step::Press(b, n) => {
            static LET_GO: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            seen_since(LET_GO.load(std::sync::atomic::Ordering::Relaxed));
            let from = crate::display::frames();
            press(b, true);
            sleep(n);
            seen_since(from);
            LET_GO.store(crate::display::frames(), std::sync::atomic::Ordering::Relaxed);
            press(b, false);
        }
        Step::Hold(b) => press(b, true),
        Step::Let(b) => press(b, false),
        Step::Stick(i, x, y) => {
            let to = |v: f64| (128.0 + v * 127.5).clamp(0.0, 255.0) as u8;
            let mut n = NOW.lock().unwrap();
            (n.sticks[i], n.sticks[i + 1]) = (to(x), to(-y));
        }
        Step::Until(name, most) => {
            let t = Instant::now();
            loop {
                if files::SEEN.lock().unwrap().1.iter().any(|f| f.contains(&name)) {
                    say!("  {name} after {:.1} s", t.elapsed().as_secs_f64());
                    break;
                }
                if t.elapsed().as_secs_f64() > most {
                    say!("  {name} never came");
                    break;
                }
                sleep(0.05);
            }
            files::SEEN.lock().unwrap().1.clear();
        }
        Step::Said(most, text) => {
            let t = Instant::now();
            crate::fighter::follow_words();
            while !crate::fighter::says(&text) {
                if t.elapsed().as_secs_f64() > most {
                    say!("  nobody said \"{text}\"");
                    return;
                }
                sleep(0.05);
            }
            say!("  \"{text}\" after {:.1} s", t.elapsed().as_secs_f64());
        }
        // (A place is there once its frames have so many draws for a second: quicker and surer than a wait of so many seconds.)
        Step::Drawn(draws, most) => {
            let t = Instant::now();
            let mut since = Instant::now();
            while since.elapsed().as_secs_f64() < 1.0 {
                if draw::card().is_none_or(|k| k.last_draws.load(std::sync::atomic::Ordering::Relaxed) < draws) {
                    since = Instant::now();
                }
                if t.elapsed().as_secs_f64() > most {
                    say!("  never so many draws");
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            say!("  so many draws after {:.1} s", t.elapsed().as_secs_f64());
        }
        // (What comes next isn't to show in it: it goes on when a frame has taken it with it, but doesn't wait for a game that stands still.)
        Step::Picture(name, all) => {
            let t = Instant::now();
            display::WANTED.lock().unwrap().push((name, all));
            while !display::STILL.load(std::sync::atomic::Ordering::Relaxed) && !display::WANTED.lock().unwrap().is_empty() && t.elapsed().as_secs() < 5 {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        Step::Begins(name, frames, draws) => *display::BEGINS.lock().unwrap() = Some((name, 0, frames, draws)),
        // (With the frame and the game's clock 0 in 1/1440 s, to line a log or a film up with what the list did.)
        Step::Images => draw::card().into_iter().flat_map(|k| k.images.told()).take(60).for_each(|l| say!("  {l}")),
        Step::Trophy(n) => crate::trophies::as_if(n),
        Step::Alone(most) => {
            looks_for_others();
            let (t, mut since) = (Instant::now(), None::<Instant>);
            while since.is_none_or(|s| s.elapsed().as_secs_f64() < 4.0) && t.elapsed().as_secs_f64() < most {
                since = if alone() { since.or(Some(Instant::now())) } else { None };
                std::thread::sleep(Duration::from_millis(250));
            }
            say!("  {} after {:.0} s", if since.is_some() { "alone" } else { "never alone" }, t.elapsed().as_secs_f64());
            OTHERS.store(since.is_none(), std::sync::atomic::Ordering::Relaxed);
            // (Looked at from now on, on a thread of its own, until it is asked.)
            let round = ROUND.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            std::thread::spawn(move || {
                while ROUND.load(std::sync::atomic::Ordering::Relaxed) == round {
                    if !alone() {
                        OTHERS.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
            });
        }
        Step::StillAlone => {
            ROUND.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            say!("  {}", if OTHERS.load(std::sync::atomic::Ordering::Relaxed) { "others were at work meanwhile: these numbers don't count" } else { "alone all the while" });
        }
        Step::Lap(name) => crate::laps::lap(&name),
        Step::Say(text) => {
            if text.starts_with("==") {
                crate::watching::part();
            }
            say!("{text} (frame {}, clock {})", display::frames(), crate::film::clock())
        }
        Step::Still(on) => display::STILL.store(on, std::sync::atomic::Ordering::Relaxed),
        Step::Trail(on) => drop(draw::card().map(|k| k.trail.store(on, std::sync::atomic::Ordering::Relaxed))),
        Step::Skip(l) => drop(draw::card().map(|k| *k.skip.lock() = l)),
        Step::Empty(e) => drop(draw::card().map(|k| k.bare.store(e, std::sync::atomic::Ordering::Relaxed))),
        Step::Formats(on) => drop(draw::card().map(|k| k.programs.formats_on.store(on, std::sync::atomic::Ordering::Relaxed))),
        Step::RecordsNear(on) => {
            if !draw::card().is_some_and(|k| k.read_near(on)) {
                say!("  records aren't copied over here");
            }
        }
        Step::Records(on) => drop(draw::card().map(|k| k.records_on.store(on, std::sync::atomic::Ordering::Relaxed))),
        Step::Carry(on) => drop(draw::card().map(|k| k.carry_on.store(on, std::sync::atomic::Ordering::Relaxed))),
        Step::OneMaker(on) => drop(draw::card().map(|k| k.one_maker.store(on, std::sync::atomic::Ordering::Relaxed))),
        Step::Trace(on) => drop(draw::card().map(|k| if on { k.tracing.store(true, std::sync::atomic::Ordering::Relaxed) } else { k.trace_off() })),
        Step::Layer(at, n, file) => {
            if let Err(e) = crate::probe::layer(&at, n, &file) {
                say!("layer: {e}");
            }
        }
        Step::Constants(name, n, whole) => {
            *draw::tell::WHOLE.lock() = whole;
            *display::TELL.lock().unwrap() = Some((name, 0, n));
            while display::TELL.lock().unwrap().is_some() {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        Step::Cloth(words) => {
            if let Err(e) = crate::cloth::look::told(&words) {
                say!("  {line}: {e}");
            }
        }
        Step::Solids => crate::blasts::LOOK.store(true, std::sync::atomic::Ordering::Relaxed),
        Step::World(u32::MAX) => crate::physics::MARK.store(true, std::sync::atomic::Ordering::Relaxed),
        Step::World(n) => crate::physics::TOLD.store(n, std::sync::atomic::Ordering::Relaxed),
        Step::MaskTell(name) => {
            *draw::flat::TELL.lock() = Some(crate::places::own().join(name + ".pgm"));
            draw::flat::ASKED.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        Step::Sway(at) => {
            if let Err(e) = crate::steps::pictures_clock(at) {
                say!("sway: {e}");
            }
        }
        Step::About(on) => crate::often::TOLD.store(on, std::sync::atomic::Ordering::Relaxed),
        Step::Bench(name, parts) => drop(draw::card().map(|k| *k.bench.lock() = (name, parts))),
        Step::Spans(name, frames) => {
            let from = display::frames();
            sys::spans::set(true);
            while display::frames() < from + frames as u64 && !crate::jobs::ends() {
                std::thread::sleep(Duration::from_millis(1));
            }
            sys::spans::set(false);
            let to = crate::places::own().join(format!("{name}-spans.txt"));
            if let Err(e) = std::fs::write(&to, sys::spans::told()) {
                say!("  {}: {e}", to.display());
            }
        }
        Step::Dice(w) => {
            if let Err(e) = crate::dice::step(&w) {
                say!("  dice: {e}");
            }
        }
        Step::Mask(n) => draw::flat::STRONG.store(n, std::sync::atomic::Ordering::Relaxed),
        Step::Sharpen(n) => {
            if let Err(e) = crate::upscaler::sharpen(n) {
                say!("  {e}");
            }
        }
        Step::Upscale(name) => {
            if let Err(e) = crate::upscaler::choose(&name) {
                say!("upscale: {e}");
            }
        }
        Step::Asleep(on) => screen::window::ASLEEP.store(on, std::sync::atomic::Ordering::Relaxed),
        Step::Shows(how) => *crate::window::MODE.lock().unwrap() = how,
        Step::Between(words) => {
            if let Err(e) = crate::between::step(&words.iter().map(String::as_str).collect::<Vec<_>>()) {
                say!("between: {e}");
            }
        }
        Step::Eye(words) => {
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            if let Err(e) = crate::eye::step(&words) {
                say!("script: {e}");
            }
        }
        Step::Cores(p) => say!("{}", sys::cores::settle(p)),
        Step::Apart(m) => drop(draw::card().map(|k| k.apart_mode.store(m, std::sync::atomic::Ordering::Relaxed))),
        Step::Programs(which) => draw::programs::LEAVE.store(which, std::sync::atomic::Ordering::Relaxed),
        Step::Switch(s, on) => s.store(on, std::sync::atomic::Ordering::Relaxed),
        Step::Since(ref w) => crate::ticks::since(w),
        Step::Where => crate::report::threads(),
        Step::Tongue(l) => crate::speak(&l).unwrap_or_else(|e| say!("tongue: {e}")),
        Step::Spoken => say!("the game's letters are enough for {}", (0..config::texts::LANGUAGES.len()).filter(|n| crate::paper::writes(*n)).map(|n| config::texts::LANGUAGES[n].0).collect::<Vec<_>>().join(", ")),
        Step::NamesAll(on) => drop(draw::card().map(|k| k.names_all.store(on, std::sync::atomic::Ordering::Relaxed))),
        Step::ByHand(on) => draw::programs::HANDS.store(on, std::sync::atomic::Ordering::Relaxed),
        Step::Blocks(on) => draw::blocks::ON.store(on, std::sync::atomic::Ordering::Relaxed),
        Step::Lookouts(on) => sync::lookouts(on as u32),
        Step::Early(on) => crate::begins::EARLY.store(on, std::sync::atomic::Ordering::Relaxed),
        Step::Ahead(n) => crate::ahead::LEFT.store(n, std::sync::atomic::Ordering::Relaxed),
        Step::Helpers(n) => crate::jobs::help(n),
        Step::Split(n, each) => {
            display::SPLIT.store(n, std::sync::atomic::Ordering::Relaxed);
            display::SPLIT_EACH.store(each, std::sync::atomic::Ordering::Relaxed);
        }
        Step::Settles((later, checked)) => {
            crate::compute::LATER.store(later, std::sync::atomic::Ordering::Relaxed);
            crate::compute::CHECKED.store(checked, std::sync::atomic::Ordering::Relaxed);
        }
        Step::CardMarks(on) => drop(draw::card().map(|k| k.card_marks.store(on, std::sync::atomic::Ordering::Relaxed))),
        Step::Look(l) => drop(draw::card().map(|k| k.look_at(l))),
        Step::Tasks => crate::warp::list(&crate::places::get().own.join("tasks.txt")),
        Step::Warp(m, c, f, with) => match with.map(|p| crate::probe::place(&p)).transpose() {
            Ok(at) => crate::warp::to(m, c, f, at.unwrap_or(0)),
            Err(e) => say!("no warp: {e}"),
        },
        Step::Pretend(rates) => crate::steps::pretend(&rates),
        Step::Frames(n) => frames_until(display::frames() + n),
        Step::Limiter(rate) => screen::outside::test(rate),
        // (How far an upscaler's picture is made finer, in hundredths, whichever it is: to compare.)
        Step::Firsts(to) => match draw::programs::FIRSTS.lock().replace(Vec::new()) {
            Some(l) if to != "begin" => {
                say!("{} programs were used for the first time: {to}", l.len());
                _ = std::fs::write(crate::places::own().join(to), l.join("\n") + "\n");
            }
            _ => {}
        },
        Step::Finer(hundredths) => upscale::step::FINER.store(hundredths, std::sync::atomic::Ordering::Relaxed),
        Step::Limit(rate) => {
            crate::settings::LIMIT_SET.store(true, std::sync::atomic::Ordering::Relaxed);
            display::LIMIT.store((rate * 1000.0) as u32, std::sync::atomic::Ordering::Relaxed);
        }
        Step::Set(key, to) => {
            if let Err(e) = crate::settings::set(&key, &to) {
                say!("set: {e}");
            }
        }
        Step::Key(l, (down, up)) => {
            for on in [(down, true), (up, false)].into_iter().filter(|x| x.0).map(|x| x.1) {
                for b in &l {
                    match b.input {
                        keys::Input::Key(k) | keys::Input::Either(k, _) => crate::pads::key(k as u32, on),
                        // (As SDL numbers them.)
                        keys::Input::Mouse(n) => crate::pads::mouse_button(match n { 2 => 3, 3 => 2, n => n }, on),
                        keys::Input::Wheel(up) => match on {
                            true if crate::pointer::takes_wheel() => crate::pages::wheel(if up { 1.0 } else { -1.0 }),
                            true => crate::pads::wheel(up),
                            false => {}
                        },
                    }
                }
            }
        }
        Step::Front(how) => crate::window::ACTS.store(how, std::sync::atomic::Ordering::Relaxed),
        Step::Follow(n) => crate::steps::FOLLOW.store(n, std::sync::atomic::Ordering::Relaxed),
        Step::Steps(name, low, high) => {
            if let Err(e) = crate::steps::search(&name, low, high) {
                say!("steps: {e}");
            }
        }
        Step::Find(how) => {
            if let Err(e) = crate::steps::find(&how) {
                say!("find: {e}");
            }
        }
        Step::Writes(at, frames, reads) => {
            if let Err(e) = address(&at).and_then(|a| crate::steps::writes(a, frames, reads)) {
                say!("writes: {e}");
            }
        }
        Step::Track(at, frames) => {
            if let Err(e) = address(&at).and_then(|a| crate::steps::track(a, frames)) {
                say!("track: {e}");
            }
        }
        Step::Upgrade(name, flags) => crate::upgrades::give(&name, flags),
        Step::Clock => crate::steps::clock(),
        Step::Peek(at, kind, n) => {
            if let Err(e) = crate::probe::peek(&at, &kind, n) {
                say!("peek: {e}");
            }
        }
        Step::Poke(at, kind, values) => {
            if let Err(e) = crate::probe::poke(&at, &kind, &values.iter().map(String::as_str).collect::<Vec<_>>()) {
                say!("poke: {e}");
            }
        }
        Step::Fight(n, alive, goals, most) => crate::fighter::fight(n, alive, goals, most),
        Step::Words(on) => crate::fighter::tell_words(on),
        Step::Bodies(metres) => {
            if let Err(e) = crate::steps::bodies(metres) {
                say!("bodies: {e}");
            }
        }
        Step::Throw(what, v) => {
            if let Err(e) = crate::probe::throw(&what, v) {
                say!("throw {what}: {e}");
            }
        }
        Step::Call(f, args) => {
            if let Err(e) = crate::probe::call(&f, &args.iter().map(String::as_str).collect::<Vec<_>>()) {
                say!("call: {e}");
            }
        }
        Step::Log(every, at, kind, n) => crate::probe::log(every, &at, &kind, n),
        Step::WatchParticles(n, far) => crate::probe::watch_particles(n, far),
        Step::Particles(records) => {
            if let Err(e) = crate::probe::particles(records) {
                say!("particles: {e}");
            }
        }
        Step::Sources => {
            if let Err(e) = crate::probe::sources() {
                say!("sources: {e}");
            }
        }
        Step::Page(name) => {
            if let Err(e) = crate::pages::show(Some(&name[..]).filter(|n| *n != "off")) {
                say!("page {name}: {e}");
            }
        }
        Step::Point(x, y) => crate::pages::point(Some([x, y])),
        Step::Shapes(name) => crate::menus::tell(&name),
        Step::Sounds(on) => crate::sounds::TELL.store(on, std::sync::atomic::Ordering::Relaxed),
        Step::Click => {
            crate::pages::click(true);
            std::thread::sleep(std::time::Duration::from_millis(60));
            crate::pages::click(false);
        }
        Step::Notch(by) => crate::pages::wheel(by),
        Step::Letters(on) => crate::paper::TRIAL.store(on as u32, std::sync::atomic::Ordering::Relaxed),
        Step::Menu(name) => {
            if let Err(e) = crate::probe::menu(&name) {
                say!("menu {name}: {e}");
            }
        }
        Step::Menus => {
            if let Err(e) = crate::probe::menus() {
                say!("menus: {e}");
            }
        }
        Step::Objects(how) => {
            if let Err(e) = crate::steps::objects(&how) {
                say!("objects: {e}");
            }
        }
        Step::Near(metres) => {
            if let Err(e) = crate::steps::near(metres) {
                say!("near: {e}");
            }
        }
        Step::Mark(name, x, y) => {
            if let Err(e) = crate::probe::mark(&name, x, y) {
                say!("mark: {e}");
            }
        }
        Step::Drop(up) => {
            if let Err(e) = crate::probe::drop_from(up) {
                say!("drop: {e}");
            }
        }
        Step::Land(name, up) => {
            if let Err(e) = crate::probe::land(&name, up) {
                say!("land: {e}");
            }
        }
        Step::Moving(metres, frames, only) => {
            if let Err(e) = crate::steps::moving(metres, frames, only) {
                say!("moving: {e}");
            }
        }
        Step::Stand(table, metres) => {
            if let Err(e) = crate::steps::stand(&table, metres) {
                say!("stand: {e}");
            }
        }
        Step::Put(to, turned) => {
            if let Err(e) = crate::probe::put_at(to, turned) {
                say!("put: {e}");
            }
        }
        Step::Signs(name) => {
            if let Err(e) = crate::probe::list_signs(&name) {
                say!("signs: {e}");
            }
        }
        Step::People(within) => {
            if let Err(e) = crate::probe::people(within) {
                say!("people: {e}");
            }
        }
        Step::Kind(kind, within) => {
            if let Err(e) = crate::probe::kind(kind, within) {
                say!("kind: {e}");
            }
        }
        Step::Alive(on) => crate::fighter::ALIVE.store(on, std::sync::atomic::Ordering::Relaxed),
        Step::Weaken(points) => crate::fighter::weaken(points),
        Step::Blow(metres) => {
            if let Err(e) = crate::fighter::blow(metres) {
                say!("blow: {e}");
            }
        }
        Step::Face(at, up) => {
            if let Err(e) = crate::probe::stands(&at).and_then(|p| crate::fighter::face([p[0], p[1], p[2] + up])) {
                say!("face: {e}");
            }
        }
        Step::Trial(t) => crate::trial::set(t),
        Step::Held => {}
        Step::Slowed(how) => {
            if let Err(e) = crate::slowed::set(&how) {
                say!("{e}");
            }
        }
        Step::Heavy(ms, hold) => {
            crate::laps::HOLDS.store(hold, std::sync::atomic::Ordering::Relaxed);
            crate::laps::HEAVY.store((ms * 1e3) as u64, std::sync::atomic::Ordering::Relaxed)
        }
        Step::Goto(at, ahead, up) => {
            if let Err(e) = crate::probe::goto(&at, ahead, up) {
                say!("goto: {e}");
            }
        }
        Step::Lost => drop(draw::card().map(|k| k.g.as_if_lost())),
        Step::Mistake(true) => drop(std::thread::Builder::new().name("mistaken".into()).spawn(|| panic!("a mistake, as asked"))),
        Step::Mistake(false) => drop(crate::warp::there(|| if crate::display::frames() > 0 { panic!("a mistake, as asked") })),
        Step::Hdr(how) => {
            display::HDR_ANYWAY.store(how == "on", std::sync::atomic::Ordering::Relaxed);
            display::HDR_AS_IF.store(how == "there", std::sync::atomic::Ordering::Relaxed);
            display::HDR_ASKED.store(how == "real", std::sync::atomic::Ordering::Relaxed);
        }
        Step::Collect(how) => crate::probe::collect(&how),
        Step::Pool(at) => {
            if let Err(e) = crate::probe::pool(&at) {
                say!("pool: {e}");
            }
        }
        Step::Slice(ms) => crate::packages::SLICE.store((ms * 1e3) as u32, std::sync::atomic::Ordering::Relaxed),
        Step::Watch(on) => crate::watching::set(on),
        Step::Cuts(on) => crate::scenes::cuts(on),
        Step::Film(name, pictures, every, shrink) => crate::film::start(&name, pictures, every, shrink),
        Step::Walk(to, within, most) => crate::fighter::walk(to, within, most),
        Step::Hand(seconds, strong, which) => crate::mouse::by_hand(seconds, strong, which),
        Step::Mouse(dx, dy) => crate::mouse::moved(dx, dy),
        Step::More => {}
        Step::End => {
            crate::probe::pieces_told();
            crate::film::done();
            sleep(1.0);
            say!("the steps are over");
            crate::leave(0);
        }
    }
}
