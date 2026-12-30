//! How the launcher's words are written: by the system itself where it has a way (`sys::Words`: Windows, in its own font for dialogs and with the player's own settings
//! for text, so that they look as in every other window), elsewhere with the font that comes along. And in which language.
//!
//! (After another port of the author's, `crates/launcher/src/words.rs`.)

use canvas::ttf::Face;
use canvas::{Colour, Letters, Paper, Side};
use config::texts;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// The size of the words, and of those on the button that matters most.
const SIZE: f32 = 12.0;
const LARGE: f32 = 13.0;

pub trait Words {
    /// How wide a text is, in pixels, `k` of them for a length of 1.
    fn width(&self, t: &str, k: f32, bold: bool) -> f32;
    /// Writes a line whose middle is at the height `y`, from `x` on, inside `clip` (pixels).
    #[allow(clippy::too_many_arguments)]
    fn write(&self, on: &mut Paper, t: &str, x: f32, y: f32, k: f32, bold: bool, c: Colour, clip: [f32; 4]);
}

struct System(sys::Words);
impl System {
    fn width_of(w: &sys::Words, t: &str, k: f32, bold: bool) -> f32 {
        w.width(&texts::marked(t), k, bold)
    }
}
impl Words for System {
    fn width(&self, t: &str, k: f32, bold: bool) -> f32 {
        System::width_of(&self.0, t, k, bold)
    }
    fn write(&self, on: &mut Paper, t: &str, x: f32, y: f32, k: f32, bold: bool, c: Colour, clip: [f32; 4]) {
        self.0.write(&mut on.pixels, [on.width, on.height], &texts::marked(t), [x, y], k, bold, c, clip)
    }
}

/// The font that comes along, and for letters it hasn't one of the system's. (As another port of the author's has it, 41b49cc.)
struct Own;
struct Faces {
    plain: Face,
    bold: Face,
}
impl Faces {
    fn width(&self, t: &str, k: f32, bold: bool) -> f32 {
        let t = &texts::drawn(t);
        if bold { self.bold.width(t, LARGE * k) } else { self.plain.width(t, SIZE * k) }
    }
}
impl Own {
    /// For the language there is now: the player may choose another one while the window is open. (Each stays, once opened: letters that are drawn are known by their font's place.)
    fn now() -> &'static Faces {
        static OPEN: [OnceLock<Faces>; texts::LANGUAGES.len()] = [const { OnceLock::new() }; texts::LANGUAGES.len()];
        let l = LANGUAGE.load(Relaxed);
        OPEN[l].get_or_init(|| Own::faces(l))
    }
    fn faces(number: usize) -> Faces {
        const INTER: &[u8] = include_bytes!("../../../assets/fonts/InterVariable.ttf");
        let own = |w| Face::new(INTER, 0, w).expect("the launcher's own font");
        let (plain, bold) = (own(400.0), own(650.0));
        let language = texts::LANGUAGES[number].0;
        let theirs = |bold| {
            let l = if texts::of_the_systems(language) { sys::fonts_for(language, bold) } else { Vec::new() };
            l.into_iter().find_map(|(file, which)| Face::new(Box::leak(std::fs::read(file).ok()?.into_boxed_slice()), which, if bold { 700.0 } else { 400.0 }).ok())
        };
        let or = |own: Face, theirs: Option<Face>| match theirs {
            Some(t) => own.or(t),
            None => own,
        };
        Faces { plain: or(plain, theirs(false)), bold: or(bold, theirs(true)) }
    }
}
impl Words for Own {
    fn width(&self, t: &str, k: f32, bold: bool) -> f32 {
        Own::now().width(t, k, bold)
    }
    fn write(&self, on: &mut Paper, t: &str, x: f32, y: f32, k: f32, bold: bool, c: Colour, clip: [f32; 4]) {
        let own = Own::now();
        let (f, size) = if bold { (&own.bold, LARGE * k) } else { (&own.plain, SIZE * k) };
        // (Capitals are 0.73 of the size high: their middle is the line's. A line half out of a list isn't written.)
        if y - size * 0.5 >= clip[1] - 1.0 && y + size * 0.5 <= clip[3] + 1.0 {
            on.text(f, &texts::drawn(t), x, (y + size * 0.364).round(), size, Side::Left, c, 0.0);
        }
    }
}

/// The system's own words where it has some for us, else ours. (`IFL_LAUNCHER_OWN_FONT`: ours, for tests.)
pub fn best() -> Box<dyn Words> {
    match sys::Words::new() {
        Some(w) if std::env::var_os("IFL_LAUNCHER_OWN_FONT").is_none() => Box::new(System(w)),
        _ => Box::new(Own),
    }
}

/// For tests: how wide a text of a language is, for `k` pixels to a length of 1, with the system's own words, if it has some, and with ours.
#[cfg(test)]
pub fn widths(number: usize, k: f32) -> Vec<Box<dyn Fn(&str, bool) -> f32>> {
    let own = Own::faces(number);
    let system = sys::Words::new().map(|w| Box::new(move |t: &str, bold| System::width_of(&w, t, k, bold) / k) as Box<dyn Fn(&str, bool) -> f32>);
    system.into_iter().chain([Box::new(move |t: &str, bold| own.width(t, k, bold) / k) as _]).collect()
}

static LANGUAGE: AtomicUsize = AtomicUsize::new(config::texts::ENGLISH);
/// The language the settings choose: one by its name, or the first of the system's. (Whatever the player's copy has: the launcher has them all.)
pub fn choose(setting: &str) {
    config::texts::read_in(|| LANGUAGE.load(Relaxed));
    let _ = config::caps::SIGN.set(|p| if sdl::loaded() { sdl::sign(p) } else { None });
    let systems = if sdl::loaded() { sdl::languages() } else { Vec::new() };
    LANGUAGE.store(config::texts::chosen(setting, &systems, &[]), Relaxed);
}
