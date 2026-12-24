//! The game's page of options shows the console's controller, with a line from each of its parts to what that does. With something else in hand a list stands in
//! its place: what the game calls each of its controls, in the player's language, and the key or the button that is set for it.

use crate::paper::{PLAYING, Theirs};
use crate::{menus, pads};
use pages::{Draw, Letters, Rect, Style};

/// The game's texts for what its controls do, and the sign of the button each one is on.
const CONTROLS: [(&str, char); 14] = [
    ("u_controls_move", '\u{f08a}'),
    ("u_button_prompt_activate_interest", '\u{f08c}'),
    ("u_controls_jump", '\u{f083}'),
    ("u_controls_dash", '\u{f080}'),
    ("u_controls_melee", '\u{f081}'),
    ("u_controls_subdue", '\u{f082}'),
    ("u_controls_zoom", '\u{f085}'),
    ("u_controls_main", '\u{f087}'),
    ("u_controls_heavy", '\u{f086}'),
    ("u_controls_special", '\u{f084}'),
    ("u_ctr_challenge_category_ionic", '\u{f094}'),
    ("u_controls_touchinteract", '\u{f098}'),
    ("u_interact_start_mission", '\u{f092}'),
    ("u_controls_ping", '\u{f08b}'),
];
/// What a label says without the button some of them have in brackets.
fn bare(text: &str) -> &str {
    text.split('(').next().unwrap_or(text).trim()
}
/// The right half of the page, where the controller is.
const HALF: Rect = Rect::new(2.0, -396.0, 914.0, 416.0);

pub fn draw() -> Vec<Draw> {
    if pads::shown() == pads::Hand::PlayStation || menus::top_name() != menus::PAUSE {
        return Vec::new();
    }
    let Some(page) = menus::thing(menus::OPTIONS) else { return Vec::new() };
    let Ok([x, ..]) = crate::probe::in_world(page) else { return Vec::new() };
    let (size, strength) = (menus::size(), menus::seen(page));
    let x = x / size;
    // (The pages come in from the side, and wait there.)
    if x.abs() > 1900.0 || strength < 0.01 {
        return Vec::new();
    }
    let clip = Rect::new(-4000.0, -540.0, 4000.0, 540.0);
    let at = |l: f32, b: f32, r: f32, t: f32| Rect::new(l + x, b, r + x, t);
    let (title, body, keys) = (Style { font: 1, size: 44.0 }, Style { font: 0, size: 34.0 }, Style { font: 0, size: 42.0 });
    let (orange, white) = ([1.0, 0.698, 0.047, strength], [0.86, 0.86, 0.86, strength]);
    let mut l = vec![
        Draw::Box { at: at(HALF.left, HALF.bottom, HALF.right, HALF.top), colour: [0.03, 0.026, 0.026, strength], clip },
        Draw::Text { x: x + 46.0, y: 364.0, style: title, colour: orange, text: menus::named("u_options_cat_controller").unwrap_or_default().to_uppercase(), clip },
        Draw::Box { at: at(46.0, 340.0, 876.0, 342.0), colour: orange, clip },
    ];
    for (i, (name, sign)) in CONTROLS.iter().enumerate() {
        // (What counts while playing: a menu is open now, and has other keys for some of them.)
        let (y, sign) = (302.0 - i as f32 * 48.0, char::from_u32(*sign as u32 + PLAYING).unwrap_or(*sign).to_string());
        l.push(Draw::Text { x: x + 46.0, y, style: body, colour: white, text: bare(&menus::named(name).unwrap_or_default()).into(), clip });
        l.push(Draw::Text { x: x + 872.0 - Theirs.width(keys, &sign), y, style: keys, colour: white, text: sign, clip });
    }
    l.into_iter().map(|d| d.sized(size)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_control_has_a_button_of_its_own() {
        let mut l: Vec<char> = CONTROLS.iter().map(|c| c.1).collect();
        l.sort();
        l.dedup();
        assert_eq!(l.len(), CONTROLS.len());
        assert!(CONTROLS.iter().all(|c| ['\u{f08a}', '\u{f08c}'].contains(&c.1) || crate::signs::button_of(c.1 as u32).is_some()));
        assert_eq!((bare("Ping (Press \u{f08b})"), bare("Jump")), ("Ping", "Jump"));
    }
}
