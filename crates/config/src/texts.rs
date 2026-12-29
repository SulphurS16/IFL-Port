//! The port's own words in its menus, its messages and its launcher, in every language one of the game's releases has.
//!
//! Whoever writes something writes it in English and passes it through `say`; what has no entry stays English. All of it is short, and none of it has a colon or a semicolon, in any language (the
//! owner, 2026-12-24). `words/en.txt` has every text, a line each; the other files have the English one, a tab, and theirs. `{}` stands for what changes in it. (They are those of the author's Second
//! Son port, 41b49cc, so that all of their ports say the same, Arabic from their other ports ports: `docs/WORDS.md`. What only this game has is this port's own.)

use std::collections::HashMap;
use std::sync::OnceLock;

/// The languages by the game's names for them, in the order of the console's numbers: what a player reads as its name, and the port's texts (none: English).
pub const LANGUAGES: [(&str, &str, &str); 23] = [
    ("japanese", "日本語", include_str!("words/ja.txt")),
    ("english", "English", ""),
    ("french", "Français", include_str!("words/fr.txt")),
    ("spanish", "Español (España)", include_str!("words/es.txt")),
    ("german", "Deutsch", include_str!("words/de.txt")),
    ("italian", "Italiano", include_str!("words/it.txt")),
    ("dutch", "Nederlands", include_str!("words/nl.txt")),
    ("portuguese", "Português (Portugal)", include_str!("words/pt.txt")),
    ("russian", "Русский", include_str!("words/ru.txt")),
    ("korean", "한국어", include_str!("words/ko.txt")),
    ("chinese", "繁體中文", include_str!("words/zh-tw.txt")),
    ("chinese_s", "简体中文", include_str!("words/zh-cn.txt")),
    ("finnish", "Suomi", include_str!("words/fi.txt")),
    ("swedish", "Svenska", include_str!("words/sv.txt")),
    ("danish", "Dansk", include_str!("words/da.txt")),
    ("norwegian", "Norsk", include_str!("words/no.txt")),
    ("polish", "Polski", include_str!("words/pl.txt")),
    ("brazilian", "Português (Brasil)", include_str!("words/pt-br.txt")),
    ("british", "English (UK)", ""),
    ("turkish", "Türkçe", include_str!("words/tr.txt")),
    ("latino", "Español (Latinoamérica)", include_str!("words/es-419.txt")),
    ("arabic", "العربية", include_str!("words/ar.txt")),
    ("quebecois", "Français (Canada)", include_str!("words/fr.txt")),
];
/// The console's number for American English.
pub const ENGLISH: usize = 1;
/// Two that stand in for each other where a copy has only one of them.
const ALIKE: [(&str, &str); 5] = [("spanish", "latino"), ("portuguese", "brazilian"), ("english", "british"), ("french", "quebecois"), ("chinese", "chinese_s")];

/// The console's number of the language of that name.
pub fn number(name: &str) -> Option<usize> {
    LANGUAGES.iter().position(|l| l.0 == name)
}
/// What a player reads as each one's name: in its own words.
pub fn called(name: &str) -> Option<&'static str> {
    number(name).map(|n| LANGUAGES[n].1)
}
/// Which of them a system's language is ("de", "pt-BR", "zh_Hant_TW").
pub fn of_system(language: &str) -> Option<usize> {
    let mut w = language.split(['-', '_']).map(str::to_ascii_lowercase);
    let first = w.next()?;
    let more: Vec<String> = w.collect();
    let is = |l: &[&str]| more.iter().any(|m| l.contains(&m.as_str()));
    number(match first.as_str() {
        "ja" => "japanese",
        "en" if is(&["gb", "ie", "au", "nz"]) => "british",
        "en" => "english",
        "fr" if is(&["ca"]) => "quebecois",
        "fr" => "french",
        "es" if is(&["es"]) || more.is_empty() => "spanish",
        "es" => "latino",
        "de" => "german",
        "it" => "italian",
        "nl" => "dutch",
        "pt" if is(&["br"]) => "brazilian",
        "pt" => "portuguese",
        "ru" => "russian",
        "ko" => "korean",
        "zh" if is(&["cn", "sg", "hans"]) => "chinese_s",
        "zh" => "chinese",
        "fi" => "finnish",
        "sv" => "swedish",
        "da" => "danish",
        "no" | "nb" | "nn" => "norwegian",
        "pl" => "polish",
        "tr" => "turkish",
        "ar" => "arabic",
        _ => return None,
    })
}
/// That language, or the one that stands in for it, if the player's copy has it (`game::languages`; nothing known of it: every one will do).
fn among(n: usize, have: &[String]) -> Option<usize> {
    let has = |name: &str| have.is_empty() || have.iter().any(|h| h == name);
    let name = LANGUAGES[n].0;
    if has(name) {
        return Some(n);
    }
    let other = ALIKE.iter().find_map(|(a, b)| if *a == name { Some(*b) } else { (*b == name).then_some(*a) })?;
    has(other).then(|| number(other)).flatten()
}
/// The language for the player: the one that is set, else the first of the system's, of those their copy has; else English, or whatever there is.
pub fn chosen(set: &str, systems: &[String], have: &[String]) -> usize {
    let systems = systems.iter().filter_map(|l| of_system(l));
    number(set).into_iter().chain(systems).find_map(|n| among(n, have)).or_else(|| among(ENGLISH, have)).or_else(|| number(have.first()?)).unwrap_or(ENGLISH)
}

/// A language's words by the English ones.
fn words(of: usize) -> &'static HashMap<&'static str, &'static str> {
    static ALL: [OnceLock<HashMap<&'static str, &'static str>>; LANGUAGES.len()] = [const { OnceLock::new() }; LANGUAGES.len()];
    ALL[of].get_or_init(|| LANGUAGES[of].2.lines().filter_map(|l| l.split_once('\t')).collect())
}
/// All texts of a language, for whoever wants to know whether its letters are there.
pub fn all_of(language: usize) -> impl Iterator<Item = &'static str> {
    words(language.min(LANGUAGES.len() - 1)).values().copied()
}

/// Whether a language is written with letters no font of ours has.
pub fn of_the_east(name: &str) -> bool {
    matches!(name, "japanese" | "korean" | "chinese" | "chinese_s")
}
/// Whether a language's letters come from the player's system: those of the East, and Arabic.
pub fn of_the_systems(name: &str) -> bool {
    of_the_east(name) || name == "arabic"
}
/// The language of our texts now, by its name.
pub fn now() -> &'static str {
    LANGUAGES[language()].0
}
/// All letters our texts in it need, capitals too, each once, with those of numbers and names.
pub fn letters() -> std::collections::BTreeSet<char> {
    let plain = (' '..='~').chain('\u{a0}'..='\u{ff}');
    // (An Arabic letter is drawn in the shape it has beside others.)
    let shapes = if from_the_right(LANGUAGES[language()].1) { '\u{FE80}'..='\u{FEFC}' } else { '\u{1}'..='\u{0}' };
    LANGUAGES[language()].2.chars().filter(|c| !c.is_control()).flat_map(|c| [c].into_iter().chain(c.to_uppercase())).chain(plain).chain(shapes).collect()
}
/// What a text of ours in the player's language is in English (itself, if it isn't one of ours).
pub fn in_english(text: &str) -> &str {
    words(language()).iter().find(|w| *w.1 == text).map_or(text, |w| w.0)
}
/// Which language the player reads, by the console's number: whoever knows says so.
static LANGUAGE: OnceLock<fn() -> usize> = OnceLock::new();
fn language() -> usize {
    LANGUAGE.get().map_or(ENGLISH, |f| f()).min(LANGUAGES.len() - 1)
}
pub fn read_in(which: fn() -> usize) {
    let _ = LANGUAGE.set(which);
}
/// A text of the port's in the player's language.
pub fn say(english: &str) -> &str {
    words(language()).get(english).copied().unwrap_or(english)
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

/// In capitals, as the player's language has them. (Turkish has an i with its dot and one without.)
pub fn upper(text: &str) -> String {
    if now() == "turkish" { text.replace('i', "\u{130}").to_uppercase() } else { text.to_uppercase() }
}

/// The text is one that is read from the right.
pub fn from_the_right(text: &str) -> bool {
    text.chars().any(|c| ('\u{600}'..='\u{6FF}').contains(&c))
}
/// An Arabic text as it is drawn: its letters in the shapes they take beside each other, the last one first. (For whoever draws letters one by one from the left, as `paper` does in the game; Windows
/// does it by itself, `marked`.) Everything else as it is. (From another port of the author's, `crates/dsconfig/src/words.rs`, 2604e664.)
pub fn drawn(text: &str) -> String {
    /// Where a letter's shapes begin in Unicode's list of them, and whether it joins the one after it.
    #[rustfmt::skip]
    const SHAPES: [(char, u32, bool); 36] = [
        ('\u{621}', 0xFE80, false), ('\u{622}', 0xFE81, false), ('\u{623}', 0xFE83, false), ('\u{624}', 0xFE85, false), ('\u{625}', 0xFE87, false), ('\u{626}', 0xFE89, true),
        ('\u{627}', 0xFE8D, false), ('\u{628}', 0xFE8F, true), ('\u{629}', 0xFE93, false), ('\u{62A}', 0xFE95, true), ('\u{62B}', 0xFE99, true), ('\u{62C}', 0xFE9D, true),
        ('\u{62D}', 0xFEA1, true), ('\u{62E}', 0xFEA5, true), ('\u{62F}', 0xFEA9, false), ('\u{630}', 0xFEAB, false), ('\u{631}', 0xFEAD, false), ('\u{632}', 0xFEAF, false),
        ('\u{633}', 0xFEB1, true), ('\u{634}', 0xFEB5, true), ('\u{635}', 0xFEB9, true), ('\u{636}', 0xFEBD, true), ('\u{637}', 0xFEC1, true), ('\u{638}', 0xFEC5, true),
        ('\u{639}', 0xFEC9, true), ('\u{63A}', 0xFECD, true), ('\u{641}', 0xFED1, true), ('\u{642}', 0xFED5, true), ('\u{643}', 0xFED9, true), ('\u{644}', 0xFEDD, true),
        ('\u{645}', 0xFEE1, true), ('\u{646}', 0xFEE5, true), ('\u{647}', 0xFEE9, true), ('\u{648}', 0xFEED, false), ('\u{649}', 0xFEEF, false), ('\u{64A}', 0xFEF1, true),
    ];
    const HAMZA: char = '\u{621}';
    const LAM: char = '\u{644}';
    if !from_the_right(text) {
        return text.to_string();
    }
    let shape = |c: char| SHAPES.iter().find(|s| s.0 == c);
    // (Marks above and below letters don't come between them.)
    let l: Vec<char> = text.chars().filter(|c| !('\u{64B}'..='\u{652}').contains(c)).collect();
    let mut out: Vec<char> = Vec::new();
    let (mut i, mut joined) = (0, false);
    while i < l.len() {
        let Some(&(c, first, joins)) = shape(l[i]) else {
            out.push(l[i]);
            (joined, i) = (false, i + 1);
            continue;
        };
        // (Lam and an alef after it are one letter.)
        let alef = match l.get(i + 1).filter(|_| c == LAM) { Some('\u{622}') => 0xFEF5, Some('\u{623}') => 0xFEF7, Some('\u{625}') => 0xFEF9, Some('\u{627}') => 0xFEFB, _ => 0 };
        if alef != 0 {
            out.extend(char::from_u32(alef + joined as u32));
            (joined, i) = (false, i + 2);
            continue;
        }
        let next = joins && l.get(i + 1).is_some_and(|n| *n != HAMZA && shape(*n).is_some());
        // (Their order there: alone, last, first, in the middle.)
        out.extend(char::from_u32(first + if c == HAMZA { 0 } else { joined as u32 + 2 * next as u32 }));
        (joined, i) = (next, i + 1);
    }
    // The last first, but for numbers and other scripts' words, which keep their order; brackets turn round.
    let turned = |c: char| match c { '(' => ')', ')' => '(', '[' => ']', ']' => '[', c => c };
    let mut line: Vec<char> = Vec::with_capacity(out.len());
    for (keeps, part) in runs(&out).into_iter().rev() {
        if keeps { line.extend(part) } else { line.extend(part.iter().rev().map(|c| turned(*c))) }
    }
    line.into_iter().collect()
}
/// An Arabic text's parts, in the order it is read: numbers and other scripts' words, which are read from the left (true), and what is between them.
fn runs(l: &[char]) -> Vec<(bool, &[char])> {
    let left = |c: char| c.is_alphanumeric() && !matches!(c, '\u{600}'..='\u{6FF}' | '\u{FE70}'..='\u{FEFF}');
    // (A word may begin with a point: ".zar".)
    let begins = |i: usize| left(l[i]) || l[i] == '.' && l.get(i + 1).is_some_and(|c| left(*c)) && (i == 0 || l[i - 1] == ' ');
    let (mut out, mut from) = (Vec::new(), 0);
    while from < l.len() {
        let keeps = begins(from);
        let mut to = from + 1;
        // (A word or number goes on over what stands within it: 1.07, 16:9, a folder, a name of two words.)
        while to < l.len() && if keeps { left(l[to]) || matches!(l[to], '.' | '/' | '\\' | ':' | '-' | '+' | ' ' | '&' | '\'' | '_') && l.get(to + 1).is_some_and(|c| left(*c) || *c == '\\') } else { !begins(to) } {
            to += 1;
        }
        out.push((keeps, &l[from..to]));
        from = to;
    }
    out
}
/// The same text for whoever puts letters in order by itself, as Windows does: a number of two parts ("2560 x 1440") stays together, with a mark on both sides that says it is read from the left.
pub fn marked(text: &str) -> String {
    if !from_the_right(text) {
        return text.to_string();
    }
    let l: Vec<char> = text.chars().collect();
    runs(&l).into_iter().map(|(keeps, p)| { let p: String = p.iter().collect(); if keeps { format!("\u{200E}{p}\u{200E}") } else { p } }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn known() -> HashSet<&'static str> {
        include_str!("words/en.txt").lines().filter(|l| !l.is_empty() && !l.starts_with('#')).collect()
    }
    /// What every player knows by its English name (the author, 2026-12-28; docs/WORDS.md).
    const STAYS: [&str; 18] = [
        "Frames In Between", "Upscaling", "Render Scale", "V-Sync", "Low Latency", "Ray-Traced", "Ray Tracing", "Anti-Aliasing", "HDR", "HUD", "Overlay", "Shader", "FPS", "DLSS", "FSR", "XeSS", "Native AA",
        "Ultra Performance",
    ];
    fn plain(t: &str) -> String {
        t.to_lowercase().replace('-', " ")
    }
    /// The author's wishes (2026-12-24): every language has every text, short, without a colon or a semicolon.
    #[test]
    fn every_language_has_every_text_and_none_has_a_colon() {
        let (known, mut bad) = (known(), Vec::new());
        let ends = |t: &str| t.ends_with(['.', '?', '!', '。', '？', '！', '\u{61F}']);
        // (Signs twice as wide count twice.)
        let long = |t: &str| t.chars().map(|c| 1 + (c >= '\u{1100}') as usize).sum::<usize>();
        for (name, _, file) in LANGUAGES.iter().filter(|l| !l.2.is_empty()) {
            let mut seen = HashSet::new();
            for l in file.lines() {
                let Some((from, to)) = l.split_once('\t') else { bad.push(format!("{name}, no tab, {l}")); continue };
                let gaps = |t: &str| t.matches("{}").count();
                // (A sentence is one in every language, and as many things are put into it. A word cut short ends with a dot in some. In the East menus go without.)
                let without = of_the_east(name);
                if !known.contains(from) || !seen.insert(from) || to.trim() != to || to.is_empty() || gaps(from) != gaps(to) || ends(from) != ends(to) && long(to) > 8 && !without && !from.ends_with("{}") {
                    bad.push(format!("{name}, {from} / {to}"));
                }
                if [from, to].iter().any(|t| t.contains([':', ';', '\u{ff1a}', '\u{ff1b}', '\u{61B}'])) {
                    bad.push(format!("{name}, a colon or a semicolon in {to}"));
                }
                if let Some(t) = STAYS.iter().find(|t| plain(from).contains(&plain(t)) && !plain(to).contains(&plain(t).replace("traced", "trac").replace("tracing", "trac"))) {
                    bad.push(format!("{name}, {t} stays English, {from} / {to}"));
                }
                if long(to) > if ends(from) || from.contains("{}") { 100 } else { 40 } {
                    bad.push(format!("{name}, too long ({}), {to}", long(to)));
                }
            }
            bad.extend(known.iter().filter(|k| !seen.contains(**k)).map(|k| format!("{name}, missing, {k}")));
        }
        assert!(bad.is_empty(), "{} faults\n{}", bad.len(), bad.iter().take(60).cloned().collect::<Vec<_>>().join("\n"));
    }
    /// What the settings, the pages, the controls and the ends of a run say, and what the two programs pass through `say`, `fill` and the like, is on the list.
    #[test]
    fn everything_that_is_said_is_on_the_list() {
        let (known, mut bad) = (known(), Vec::new());
        let settings = crate::list::all().iter().flat_map(|s| [s.label, s.help]);
        let pages = crate::list::PAGES.iter().flat_map(|p| [p.name, p.help]).chain([crate::list::BINDINGS.0, crate::list::BINDINGS.1]);
        for t in settings.chain(pages).chain((0..=u8::MAX).filter_map(|c| crate::exit::said(c as u32))).filter(|t| !t.is_empty()) {
            if !known.contains(t) {
                bad.push(t.to_string());
            }
        }
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for dir in ["config/src", "ifl/src", "launcher/src"] {
            for f in std::fs::read_dir(crates.join(dir)).unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "rs")) {
                let text = std::fs::read_to_string(f.path()).unwrap();
                let text = text.split("#[cfg(test)]").next().unwrap();
                for call in ["say(\"", "fill(\"", "words(\"", ".t(\"", "heading(\"", "note(\"", "wrong(\""] {
                    for (at, _) in text.match_indices(call) {
                        // (Not a longer name that ends so.)
                        if !call.starts_with('.') && text[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                            continue;
                        }
                        let t = text[at + call.len()..].split('"').next().unwrap();
                        if !t.is_empty() && !known.contains(t) {
                            bad.push(format!("{} says {t}", f.file_name().to_string_lossy()));
                        }
                    }
                }
            }
        }
        // (The hints below the game's pages stand beside their button.)
        let pages = std::fs::read_to_string(crates.join("ifl/src/pages.rs")).unwrap();
        for (at, _) in pages.match_indices("(button::").chain(pages.match_indices("(crate::pads::confirm(), \"")).chain(pages.match_indices("(crate::pads::back(), \"")) {
            let t = pages[at..].split('"').nth(1).filter(|t| t.starts_with(char::is_uppercase) && t.len() < 40).unwrap_or_default();
            if !t.is_empty() && !known.contains(t) {
                bad.push(format!("pages.rs has {t}"));
            }
        }
        // (The launcher's pages hand names on from one to the other: whatever is written there with a capital is for the player.)
        let app = std::fs::read_to_string(crates.join("launcher/src/app.rs")).unwrap();
        for l in app.lines().filter(|l| !l.trim_start().starts_with("//")) {
            for t in l.split('"').skip(1).step_by(2).filter(|t| t.starts_with(char::is_uppercase) && !known.contains(t)) {
                bad.push(format!("app.rs has {t}"));
            }
        }
        bad.sort();
        bad.dedup();
        assert!(bad.is_empty(), "{} not on the list\n{}", bad.len(), bad.join("\n"));
    }
    #[test]
    fn the_players_language_of_those_their_copy_has() {
        let l = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<String>>();
        let name = |set: &str, systems: &[&str], have: &[&str]| LANGUAGES[chosen(set, &l(systems), &l(have))].0;
        let (america, europe, asia) = (["brazilian", "english", "french", "latino"], ["british", "english", "french", "german", "portuguese", "spanish"], ["chinese", "english", "korean"]);
        // As the console would have it: Spain's Spanish where there is only the American one, and the other way round.
        assert_eq!([name("auto", &["es"], &america), name("spanish", &[], &america), name("latino", &[], &europe), name("auto", &["pt-PT"], &america)], ["latino", "latino", "spanish", "brazilian"]);
        assert_eq!([name("auto", &["de-AT", "en"], &europe), name("auto", &["de"], &america), name("german", &["fr"], &america)], ["german", "english", "french"]);
        assert_eq!([name("auto", &["zh_Hans_CN"], &asia), name("auto", &["en-GB"], &europe), name("auto", &["en-GB"], &america), name("auto", &["ko"], &["japanese"])], ["chinese", "british", "english", "japanese"]);
        // Nothing known of the copy yet: whatever the system speaks.
        assert_eq!([name("auto", &["fi"], &[]), name("auto", &["xx"], &[]), name("german", &["fi"], &[])], ["finnish", "english", "german"]);
    }
    #[test]
    fn arabic_letters_join() {
        // Seen, lam with alef, meem: the last one first.
        assert_eq!(drawn("\u{633}\u{644}\u{627}\u{645}"), "\u{FEE1}\u{FEFC}\u{FEB3}");
        assert_eq!(drawn("\u{628}\u{628} 16:9 (\u{627})"), "(\u{FE8D}) 16:9 \u{FE90}\u{FE91}");
        assert_eq!(drawn("16:9 (x)"), "16:9 (x)");
        assert_eq!(marked("\u{627} (2560 x 1440)"), "\u{627} (\u{200E}2560 x 1440\u{200E})");
        assert_eq!((marked("\u{627} .zar."), drawn("\u{627} .zar.")), ("\u{627} \u{200E}.zar\u{200E}.".to_string(), "..zar \u{FE8D}".to_string()));
    }
}
