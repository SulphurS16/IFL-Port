//! The port's own words in its menus, its messages and its launcher, in every language one of the game's releases has.
//!
//! Whoever writes something writes it in English and passes it through `say`; what has no entry stays English. All of it is short, and none of it has a colon or a semicolon, in any language (the
//! owner, 2026-12-24). `words/en.txt` has every text, a line each; the other files have the English one, a tab, and theirs. `{}` stands for what changes in it. (Many of the words are those of the
//! other ports of the author's, so that all say the same.)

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
    ("arabic", "العربية", ""),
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
/// The language of our texts now, by its name.
pub fn now() -> &'static str {
    LANGUAGES[language()].0
}
/// All letters our texts in it need, capitals too, each once, with those of numbers and names.
pub fn letters() -> std::collections::BTreeSet<char> {
    let plain = (' '..='~').chain('\u{a0}'..='\u{ff}');
    LANGUAGES[language()].2.chars().filter(|c| !c.is_control()).flat_map(|c| [c].into_iter().chain(c.to_uppercase())).chain(plain).collect()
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn known() -> HashSet<&'static str> {
        include_str!("words/en.txt").lines().filter(|l| !l.is_empty() && !l.starts_with('#')).collect()
    }
    /// The author's wishes (2026-12-24): every language has every text, short, without a colon or a semicolon.
    #[test]
    fn every_language_has_every_text_and_none_has_a_colon() {
        let (known, mut bad) = (known(), Vec::new());
        let ends = |t: &str| t.ends_with(['.', '?', '!', '。', '？', '！']);
        // (Signs twice as wide count twice.)
        let long = |t: &str| t.chars().map(|c| 1 + (c >= '\u{1100}') as usize).sum::<usize>();
        for (name, _, file) in LANGUAGES.iter().filter(|l| !l.2.is_empty()) {
            // (Written without a dot at the end there.)
            let eastern = ["japanese", "korean", "chinese", "chinese_s"].contains(name);
            let mut seen = HashSet::new();
            for l in file.lines() {
                let Some((from, to)) = l.split_once('\t') else { bad.push(format!("{name}, no tab, {l}")); continue };
                let gaps = |t: &str| t.matches("{}").count();
                // (A sentence is one in every language, and as many things are put into it. A word cut short ends with a dot in some.)
                if !known.contains(from) || !seen.insert(from) || to.trim() != to || to.is_empty() || gaps(from) != gaps(to) || !eastern && ends(from) != ends(to) && long(to) > 8 && !from.ends_with("{}") {
                    bad.push(format!("{name}, {from} / {to}"));
                }
                if [from, to].iter().any(|t| t.contains([':', ';', '\u{ff1a}', '\u{ff1b}'])) {
                    bad.push(format!("{name}, a colon or a semicolon in {to}"));
                }
                if long(to) > if ends(from) || from.contains("{}") { 100 } else { 40 } {
                    bad.push(format!("{name}, too long ({}), {to}", long(to)));
                }
            }
            bad.extend(known.iter().filter(|k| !seen.contains(**k)).map(|k| format!("{name}, missing, {k}")));
        }
        assert!(bad.is_empty(), "{} faults\n{}", bad.len(), bad.iter().take(80).cloned().collect::<Vec<_>>().join("\n"));
    }
    /// What the settings, the pages and the ends of a run say, and what the two programs pass through `say`, `fill` and the like, is on the list.
    #[test]
    fn everything_that_is_said_is_on_the_list() {
        let (known, mut bad) = (known(), Vec::new());
        let settings = crate::list::all().iter().flat_map(|s| [s.label, s.help]);
        let pages = crate::list::PAGES.iter().flat_map(|p| [p.name, p.help]);
        let ends = crate::exit::ALL.iter().filter(|c| **c != crate::exit::FINE).map(|c| crate::exit::says(*c as u32));
        bad.extend(settings.chain(pages).chain(ends).filter(|t| !t.is_empty() && !known.contains(t)).map(str::to_string));
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for dir in ["config/src", "ifl/src", "launcher/src"] {
            for f in std::fs::read_dir(crates.join(dir)).unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "rs")) {
                let text = std::fs::read_to_string(f.path()).unwrap();
                let text = text.split("#[cfg(test)]").next().unwrap();
                for call in ["say(\"", "fill(\""] {
                    for (at, _) in text.match_indices(call) {
                        // (Not a longer name that ends so; `gpu::say` and its like take a level first.)
                        if text[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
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
}
