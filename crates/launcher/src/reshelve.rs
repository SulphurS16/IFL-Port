//! The way to the Reshelve Launcher, the author's one launcher for all of their ports: a button at the row's end, behind Join the Discord, that says no more than the name. What it is stands in the line
//! above the buttons while it is pointed at.
//!
//! The button shows only once that launcher has a release. GitHub is asked for one where this launcher looks for its own update, and once there was one that is remembered: from then on the button is
//! there at once, and nobody is asked any more.
//!
//! (The same in all of the author's ports, with the words of the launcher's own project, 2026-12-30. They stand here and not among the others, `config/src/words`: those are the game's program's too, which
//! has no use for them.)

use config::texts;
use std::path::Path;

/// Its full name, the same in every language.
pub const NAME: &str = "Reshelve Launcher";
/// Its page, which shows what it is.
pub const PAGE: &str = "https://github.com/SulphurS16/Reshelve-Launcher";
/// Its newest release (404 until there is one).
const LATEST: &str = "https://api.github.com/repos/SulphurS16/Reshelve-Launcher/releases/latest";
/// Says that there was one: a file in the player's folder.
pub const SEEN: &str = "reshelve.txt";
/// What the button before it says where the row is too full for more, in every language.
pub const DISCORD: &str = "Discord";

/// What it is, by the languages' names (`config::texts::LANGUAGES`).
const ABOUT: [(&str, &str); 21] = [
    ("english", "One launcher for all of SulphurS16's ports."),
    ("danish", "Én launcher til alle SulphurS16's pc-porte."),
    ("german", "Ein Launcher für alle Ports von SulphurS16."),
    ("spanish", "Un solo launcher para todos los ports de SulphurS16."),
    ("latino", "Un solo launcher para todos los ports de SulphurS16."),
    ("finnish", "Yksi käynnistysohjelma kaikille SulphurS16:n PC-versioille."),
    ("french", "Un seul launcher pour tous les portages de SulphurS16."),
    ("italian", "Un unico launcher per tutti i port di SulphurS16."),
    ("japanese", "SulphurS16のPC版をまとめて管理できるランチャーです。"),
    ("korean", "SulphurS16의 모든 PC 버전을 위한 하나의 런처입니다."),
    ("dutch", "Eén launcher voor alle pc-ports van SulphurS16."),
    ("norwegian", "Én launcher for alle PC-portene til SulphurS16."),
    ("polish", "Jeden launcher do wszystkich portów SulphurS16."),
    ("portuguese", "Um só launcher para todos os ports de SulphurS16."),
    ("brazilian", "Um só launcher para todos os ports de SulphurS16."),
    ("russian", "Один лаунчер для всех портов SulphurS16."),
    ("swedish", "En launcher för alla PC-portar från SulphurS16."),
    ("turkish", "SulphurS16'nın tüm portları için tek launcher."),
    ("chinese_s", "一个启动器，管理 SulphurS16 的所有移植版。"),
    ("chinese", "一個啟動器，管理 SulphurS16 的所有移植版。"),
    ("arabic", "مشغل واحد لجميع نسخ الكمبيوتر من SulphurS16."),
];

fn about_in(language: &str) -> &'static str {
    let its = match language { "british" => "english", "quebecois" => "french", l => l };
    ABOUT.iter().find(|a| a.0 == its).unwrap_or(&ABOUT[0]).1
}
/// What it is, in the player's language.
pub fn about() -> &'static str {
    about_in(texts::now())
}

/// Whether it was out already when that was asked last.
pub fn seen(user: &Path) -> bool {
    user.join(SEEN).is_file()
}
pub fn remember(user: &Path) {
    let _ = files::replace(&user.join(SEEN), b"The Reshelve Launcher is out.\n");
}
/// Asks whether it is out. (`IFL_RESHELVE_URL`: a test's own answer, on this PC only.)
pub fn out() -> bool {
    crate::update::released(LATEST, "IFL_RESHELVE_URL")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_says_what_it_is() {
        for (name, ..) in texts::LANGUAGES {
            let t = about_in(name);
            // (Finnish joins its endings to a name with a colon, as it has to be written.)
            let t_without = t.replace("SulphurS16:n", "SulphurS16");
            assert!(t.contains("SulphurS16") && t.trim() == t && !t_without.contains([':', ';', '\u{ff1a}', '\u{ff1b}', '\u{61B}']), "{name}: {t}");
            assert_eq!(t == ABOUT[0].1, matches!(name, "english" | "british"), "{name}: {t}");
        }
    }

    #[test]
    fn it_is_remembered() {
        let d = std::env::temp_dir().join(format!("launcher-reshelve-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        assert!(!seen(&d));
        remember(&d);
        assert!(seen(&d));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
