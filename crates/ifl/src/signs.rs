//! The buttons' signs in the game's texts, for what the player has in hand: the console's own, or the player's keys, or an Xbox controller's buttons.
//!
//! The game writes a button as a letter of its own (U+F080 on: `docs/ENGINE.md`, "Letters and signs"), in every text. Two of the engine's functions are enough
//! to put something else there: where it measures a text letter by letter (0x20dda0), and where it writes the corners of the letters it draws (0x20f1d0). What
//! a sign stands for is asked anew whenever the player takes something else in hand, or sets another key: then every text of the menus is measured again.
//!
//! With a menu open the keys that count in menus stand there, but for texts that say how to play (`of_play`): what an upgrade does, tips, what a mission asks for.
//!
//! A few texts name a part of the console's controller in words ("the Controller", "the touchpad"; in French more of them). There the words give way to the
//! sign, in the game's own sentence, where the engine looks a text up (0x6057d0).

use crate::pads::{self, Hand, button};
use crate::paper;
use host::{for_game, ours};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex};

/// What stands in a sign's place.
#[derive(Clone, PartialEq, Debug)]
pub enum Cap {
    /// The cap of a key, as wide as what is written on it.
    Key(String),
    /// A round button with a letter.
    Round(&'static str),
}
/// The console's button a sign stands for.
pub fn button_of(code: u32) -> Option<u32> {
    Some(match code {
        0xf080 => button::CIRCLE,
        0xf081 => button::SQUARE,
        0xf082 => button::TRIANGLE,
        0xf083 => button::CROSS,
        0xf084 | 0xf0e0 => button::L1,
        0xf085 | 0xf0e1 => button::L2,
        0xf086 | 0xf0e2 => button::R1,
        0xf087 | 0xf0e3 => button::R2,
        0xf088 | 0xf089 | 0xf0e6 => button::OPTIONS,
        0xf08b | 0xf0e4 => button::L3,
        0xf08d | 0xf0e5 => button::R3,
        0xf091 => button::RIGHT,
        0xf092 => button::UP,
        0xf093 => button::LEFT,
        0xf094 => button::DOWN,
        0xf098 => button::TOUCH,
        _ => return None,
    })
}
/// What is to stand where the game has the sign `code`, in the text with this number. None: that sign.
pub fn cap(code: u32, text: u64) -> Option<Cap> {
    cap_in(code, crate::menus::at_hand() && !of_play(text))
}
/// How the names of texts begin that say how to play, wherever they stand (`local/signtexts.py` lists all 188 texts with signs in them). The rest are a menu's own buttons, or are only shown while playing.
/// (On the page of upgrades each stood there with the menu's keys until 2026-12-26: "Press E to fire", which is the way to the next page and drains neon.)
const OF_PLAY: [&[u8]; 7] = [b"u_powerk_desc_", b"u_protip_", b"u_brief_", b"u_collect_", b"u_desc_", b"u_controls_", b"u_options_val_photo_"];
/// Their numbers, and the others' that were looked up.
static LOOKED_UP: LazyLock<std::sync::RwLock<HashMap<u64, bool>>> = LazyLock::new(Default::default);
fn of_play(text: u64) -> bool {
    LOOKED_UP.read().unwrap().get(&text).copied().unwrap_or(false)
}
/// A text was looked up: whether it is one of those its name says.
fn note(number: u64, entry: usize) {
    if entry == 0 || LOOKED_UP.read().unwrap().contains_key(&number) {
        return;
    }
    // SAFETY: the engine's own entry, whose name ends as names do.
    let name = unsafe { std::ffi::CStr::from_ptr((*(entry as *const Entry))[1] as *const _) }.to_bytes();
    LOOKED_UP.write().unwrap().insert(number, OF_PLAY.iter().any(|p| name.starts_with(p)));
}
thread_local! {
    /// The text that is being laid out on this thread.
    static LAID_OUT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}
/// Of a text box: its number, and where its layout begins, which is all that whoever writes its corners gets.
const NUMBER: usize = 0x1a0;
const LAYOUT: usize = 0x140;
/// The number of the text a layout is of. (One that is of no text box has something else there, which no text's number is like.)
pub fn number_of(layout: usize) -> u64 {
    // SAFETY: the engine's own object, or what lies behind one.
    unsafe { ((layout - LAYOUT + NUMBER) as *const u64).read_unaligned() }
}
/// The same for the keys that count in menus, or for those while playing.
pub fn cap_in(code: u32, menu: bool) -> Option<Cap> {
    match pads::shown() {
        Hand::PlayStation => None,
        Hand::Xbox => {
            let key = |t: &str| Some(Cap::Key(t.into()));
            match button_of(code)? {
                button::CROSS => Some(Cap::Round("A")),
                button::CIRCLE => Some(Cap::Round("B")),
                button::SQUARE => Some(Cap::Round("X")),
                button::TRIANGLE => Some(Cap::Round("Y")),
                button::L1 => key("LB"),
                button::R1 => key("RB"),
                button::L2 => key("LT"),
                button::R2 => key("RT"),
                button::L3 => key("LS"),
                button::R3 => key("RS"),
                button::OPTIONS => key("MENU"),
                button::TOUCH => key("VIEW"),
                _ => None,
            }
        }
        Hand::Keys => match code {
            0xf08a => Some(Cap::Key(pads::moving())),
            0xf08c => Some(Cap::Key(config::texts::say("Mouse").into())),
            _ => pads::key_for(button_of(code)?, menu).map(Cap::Key),
        },
    }
}

/// What the engine measures of a letter: its number, which one of its font it is (the topmost bit: the font of signs), how far on the next one stands.
#[repr(C)]
struct Measured {
    code: u16,
    letter: u16,
    on: f32,
}
/// The texts that name a part of the controller in words, by the game's names for them (all there are: `local/partwords.py` looked through the four languages).
const IN_WORDS: [&str; 16] = [
    "u_collectible_neon_graffiti_train_02",
    "u_hint_aim",
    "u_hint_apartment_door",
    "u_hint_drain",
    "u_hint_move",
    "u_hint_shadow_core",
    "u_hint_shadow_linchpin",
    "u_hint_three_powers",
    "u_hint_turret",
    "u_hint_two_powers",
    "u_interact_press_for_details",
    "u_powerk_desc_laserdrain",
    "u_powerk_desc_laserdrain_alt",
    "u_protip_drain_01",
    "u_protip_ftp_12",
    "u_st1_uhint_open_door",
];
/// Those words in the game's four languages, in small letters, and the sign for them; the first that fits counts, so what is part of another comes behind it. (Turning the controller aims the
/// graffiti: the right stick does it as well, and the mouse. A stick has its sign beside its name already: the name goes.)
const FOR_WORDS: [(&str, &str); 28] = [
    ("the controller", "\u{f08c}"),
    ("la manette", "\u{f08c}"),
    ("o controle direito \u{f08c}", "\u{f08c}"),
    ("o controle esquerdo \u{f08a}", "\u{f08a}"),
    ("o controle", "\u{f08c}"),
    ("el control", "\u{f08c}"),
    ("right stick \u{f08c}", "\u{f08c}"),
    ("left stick \u{f08a}", "\u{f08a}"),
    ("le joystick droit \u{f08c}", "\u{f08c}"),
    ("le joystick gauche \u{f08a}", "\u{f08a}"),
    ("el joystick derecho \u{f08c}", "\u{f08c}"),
    ("el joystick izquierdo \u{f08a}", "\u{f08a}"),
    ("the touch pad button with both thumbs", "\u{f098}"),
    ("the touch pad button", "\u{f098}"),
    ("touch pad button", "\u{f098}"),
    ("the touch pad", "\u{f098}"),
    ("the touchpad", "\u{f098}"),
    ("la touche pav\u{e9} tactile enfonc\u{e9}e \u{e0} l'aide de vos deux pouces", "\u{f098} enfonc\u{e9}e"),
    ("la touche pav\u{e9} tactile", "\u{f098}"),
    ("le pav\u{e9} tactile", "\u{f098}"),
    ("du pav\u{e9} tactile", "de \u{f098}"),
    ("el bot\u{f3}n del touch pad con los dos pulgares", "\u{f098}"),
    ("el bot\u{f3}n del touch pad", "\u{f098}"),
    ("el touch pad", "\u{f098}"),
    ("o bot\u{e3}o do touch pad com ambos os polegares", "\u{f098}"),
    ("o bot\u{e3}o do touch pad", "\u{f098}"),
    ("o touch pad", "\u{f098}"),
    ("o touchpad", "\u{f098}"),
];
fn with_signs(text: &str) -> Option<String> {
    // (Each language has them with large and small letters. The small ones take as many bytes in all four.)
    let small = text.to_lowercase();
    if small.len() != text.len() {
        return None;
    }
    let (at, w, sign) = FOR_WORDS.iter().find_map(|(w, sign)| small.find(w).map(|at| (at, w, sign)))?;
    Some([&text[..at], sign, &text[at + w.len()..]].concat())
}
/// An entry of the engine's table of texts: at +8 the text's name and, behind that one's end, its words.
type Entry = [u64; 4];
/// Entries of our own, by the engine's that they stand for (its number, and where its words lie: another language has others). They stay: a text box keeps
/// where its words are.
static OURS: LazyLock<Mutex<HashMap<(u64, u64), usize>>> = LazyLock::new(Default::default);
fn in_signs(number: u64, theirs: usize) -> usize {
    static NUMBERS: LazyLock<Vec<u64>> = LazyLock::new(|| IN_WORDS.iter().map(|n| crate::probe::number(n)).collect());
    if theirs == 0 || !NUMBERS.contains(&number) || pads::shown() == Hand::PlayStation {
        return theirs;
    }
    // SAFETY: the engine's own entry, as it reads it itself.
    let mut entry = unsafe { (theirs as *const Entry).read() };
    *OURS.lock().unwrap().entry((number, entry[1])).or_insert_with(|| {
        // SAFETY: the name and the words, each with its end.
        let (name, words) = unsafe {
            let name = std::ffi::CStr::from_ptr(entry[1] as *const _);
            (name.to_bytes(), std::ffi::CStr::from_ptr((entry[1] as usize + name.to_bytes().len() + 1) as *const _).to_string_lossy())
        };
        let Some(new) = with_signs(&words) else { return theirs };
        let text = [name, b"\0", new.as_bytes(), b"\0"].concat();
        entry[1] = Box::leak(text.into_boxed_slice()).as_ptr() as u64;
        Box::leak(Box::new(entry)) as *const Entry as usize
    })
}

for_game! {
    fn look_up(table: usize, number: u64, part: usize) -> usize {
        let entry = own::look_up()(table, number, part);
        note(number, entry);
        in_signs(number, entry)
    }
    /// A text box is laid out: every letter of it is measured on the way.
    fn lay_out(text: usize) {
        // SAFETY: the engine's own text box.
        LAID_OUT.set(unsafe { ((text + NUMBER) as *const u64).read_unaligned() });
        own::lay_out()(text);
        LAID_OUT.set(0);
    }
    fn measure(size: f32, letters: f32, fonts: usize, code: u32, next: u32, to: *mut Measured) {
        own::measure()(size, letters, fonts, code, next, to);
        // SAFETY: the engine's own, just written.
        let m = unsafe { &mut *to };
        if m.letter & 0x8000 != 0 && pads::shown() != Hand::PlayStation && let Some(on) = paper::cap_on(fonts, m.letter & 0x7fff, size, LAID_OUT.get()) {
            m.on = on;
        }
    }
    fn corners(writer: usize, batch: usize, text: usize, window: usize, matrix: usize, across: i32, down: i32, colours: usize) {
        let from = paper::written(writer);
        own::corners()(writer, batch, text, window, matrix, across, down, colours);
        if pads::shown() != Hand::PlayStation {
            paper::caps(writer, batch, text, from);
        }
        let (box_, way) = WRITTEN.get();
        crate::marks::letters(text, paper::letters_at(writer, from), (paper::written(writer) - from).max(0) as usize, (box_ == text - 0x140).then_some(way), matrix);
    }
    /// The two ways a text's box is drawn, in the menus and on the HUD.
    fn text(strength: f32, text: usize, how: usize) {
        WRITTEN.set((text, 0));
        own::text()(strength, text, how);
        WRITTEN.set((0, 0));
    }
    fn plain(strength: f32, text: usize) {
        WRITTEN.set((text, 1));
        own::plain()(strength, text);
        WRITTEN.set((0, 0));
    }
}
thread_local! {
    /// The text's box that is being drawn, and in which of the two ways (`marks::SHIFTED`).
    static WRITTEN: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}
ours! {
    look_up (also): 0x6057d0, fn(usize, u64, usize) -> usize, look_up;
    lay_out (also): 0x608930, fn(usize), lay_out;
    measure (also): 0x20dda0, fn(f32, f32, usize, u32, u32, *mut Measured), measure;
    corners (also): 0x20f1d0, fn(usize, usize, usize, usize, usize, i32, i32, usize), corners;
    text (also): 0x608be0, fn(f32, usize, usize), text;
    plain (also): 0x609480, fn(f32, usize), plain;
}

/// Once a frame, before the menus' things are drawn: when other signs are to be shown than before, every text is measured again.
pub fn look() {
    static SHOWN: AtomicU64 = AtomicU64::new(0);
    let now = pads::shown() as u64 | (crate::menus::at_hand() as u64) << 8 | (crate::settings::get().changes() as u64) << 16;
    if SHOWN.swap(now, Relaxed) != now {
        crate::menus::measure_again();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_button_of_the_console_has_a_sign() {
        let all: u32 = (0xf080..0xf0f0).filter_map(button_of).fold(0, |a, b| a | b);
        assert_eq!(all, 0x10_fffe & !1, "{all:x}");
    }
    #[test]
    fn words_for_the_console_give_way_to_a_sign() {
        assert_eq!(with_signs("Turn the Controller now").as_deref(), Some("Turn \u{f08c} now"));
        assert_eq!(with_signs("Tenez la touche pav\u{e9} tactile.").as_deref(), Some("Tenez \u{f098}."));
        assert_eq!(with_signs("Press the Touch Pad Button now").as_deref(), Some("Press \u{f098} now"));
        assert_eq!(with_signs("Press Touch Pad Button").as_deref(), Some("Press \u{f098}"));
        assert_eq!(with_signs("Use Right Stick \u{f08c} here").as_deref(), Some("Use \u{f08c} here"));
        assert_eq!(with_signs("Use o controle esquerdo \u{f08a} aqui").as_deref(), Some("Use \u{f08a} aqui"));
        assert_eq!(with_signs("Pulsa el bot\u{f3}n del Touch Pad ya").as_deref(), Some("Pulsa \u{f098} ya"));
        assert_eq!(with_signs("Nothing here"), None);
        // (What is part of another stands behind it, or it would never be found.)
        for (i, (w, _)) in FOR_WORDS.iter().enumerate() {
            assert!(!FOR_WORDS[..i].iter().any(|(e, _)| w.contains(e)), "{w}");
        }
    }
}
