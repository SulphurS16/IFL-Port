//! The port's own words, in the languages the game's texts come in: English, French, the Spanish of Latin America, the Portuguese of Brazil. All of them stand in `words.txt`, a line each.
//!
//! Whoever writes something writes it in English and passes it through `say`; what has no entry stays English.

use std::collections::HashMap;
use std::sync::OnceLock;

const WORDS: &str = include_str!("words.txt");
fn words() -> &'static HashMap<&'static str, [&'static str; 4]> {
    static L: OnceLock<HashMap<&'static str, [&'static str; 4]>> = OnceLock::new();
    L.get_or_init(|| lines().map(|w| (w[0], w)).collect())
}
fn lines() -> impl Iterator<Item = [&'static str; 4]> {
    WORDS.lines().filter(|l| !l.is_empty() && !l.starts_with('#')).filter_map(|l| {
        let mut w = l.split('\t');
        Some([w.next()?, w.next()?, w.next()?, w.next()?])
    })
}

/// Which column of the table the player reads: whoever knows says so (`read_in`).
static LANGUAGE: OnceLock<fn() -> usize> = OnceLock::new();
fn language() -> usize {
    LANGUAGE.get().map_or(0, |f| f())
}
/// Which language the player reads: 0 English, 1 French, 2 the Spanish of Latin America, 3 the Portuguese of Brazil.
pub fn read_in(which: fn() -> usize) {
    let _ = LANGUAGE.set(which);
}
/// A text of the port's in the player's language.
pub fn say(english: &str) -> &str {
    match language() {
        0 => english,
        l => words().get(english).map_or(english, |w| w[l]),
    }
}
/// The same with something put in for each `{}`, one after the other.
pub fn fill(english: &str, with: &[&str]) -> String {
    let mut parts = say(english).split("{}");
    let mut out = parts.next().unwrap_or_default().to_string();
    for (i, p) in parts.enumerate() {
        out += with.get(i).copied().unwrap_or_default();
        out += p;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_there_in_every_language() {
        let whole = WORDS.lines().filter(|l| !l.is_empty() && !l.starts_with('#')).count();
        assert_eq!((lines().count(), words().len()), (whole, whole), "a line without its four columns, or one twice");
        for w in lines() {
            for t in w {
                assert!(!t.is_empty() && t.trim() == t && t.matches("{}").count() == w[0].matches("{}").count(), "{}: {t}", w[0]);
            }
        }
    }
    /// The author's wish (2026-12-24): short, and no colon or semicolon, in every language.
    #[test]
    fn texts_are_short_and_plain() {
        for t in lines().flatten() {
            assert!(!t.contains([':', ';', '\u{ff1a}', '\u{ff1b}']) && t.chars().count() <= 95, "{t}");
        }
    }
    #[test]
    fn every_setting_and_page_has_its_words() {
        let has = |t: &str| assert!(words().contains_key(t), "{t}");
        for s in crate::list::all() {
            has(s.label);
            has(s.help);
        }
        for p in crate::list::PAGES {
            has(p.name);
            has(p.help);
        }
        crate::exit::ALL.iter().filter(|c| **c != crate::exit::FINE).for_each(|c| has(crate::exit::says(*c as u32)));
    }
}
