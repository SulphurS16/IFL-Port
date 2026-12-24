//! What the player can do in the game, with what each control is called and the keys and buttons it comes with.

/// What a hand does in the game: a button of the PS4's controller, or a way of its left stick (right and down are more).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Does {
    Button(u32),
    Stick(i8, i8),
}
/// A control: its name in the settings (`keys.<name>`, `controller.<name>`), what the player reads, what it does, and the keys and the controller's
/// buttons it comes with (`keys`: how they are written). The keys lie as in most PC games of this kind.
pub struct Control {
    pub name: &'static str,
    pub label: &'static str,
    /// What it is good for.
    pub help: &'static str,
    pub does: Does,
    pub keys: &'static str,
    pub pad: &'static str,
}
const fn control(name: &'static str, label: &'static str, help: &'static str, does: Does, keys: &'static str, pad: &'static str) -> Control {
    Control { name, label, help, does, keys, pad }
}
/// (The game's own words for them, `u_controls_...` in its texts.)
pub static CONTROLS: [Control; 20] = [
    control("move_forward", "Move Forward", "Walks, runs and climbs.", Does::Stick(0, -1), "W", ""),
    control("move_back", "Move Back", "Walks, runs and climbs.", Does::Stick(0, 1), "S", ""),
    control("move_left", "Move Left", "Walks, runs and climbs.", Does::Stick(-1, 0), "A", ""),
    control("move_right", "Move Right", "Walks, runs and climbs.", Does::Stick(1, 0), "D", ""),
    control("main_attack", "Main Attack", "Shoots where you aim.", Does::Button(0x200), "Mouse1", "RT"),
    control("zoom", "Zoom", "Aims closer while held.", Does::Button(0x100), "Mouse2", "LT"),
    control("heavy_attack", "Heavy Attack", "Fires a strong shot.", Does::Button(0x800), "R, Mouse3", "RB"),
    control("stasis", "Stasis Attack", "Holds enemies in the air.", Does::Button(0x400), "Q", "LB"),
    control("jump", "Jump", "Jumps. Hold it in the air to glide.", Does::Button(0x4000), "Space", "A"),
    control("dash", "Dash", "Dashes. Hold it for light speed.", Does::Button(0x2000), "Shift", "B"),
    control("melee", "Melee", "Strikes who is near.", Does::Button(0x8000), "F", "X"),
    control("finisher", "Melee Finisher", "Finishes a fight up close.", Does::Button(0x1000), "T", "Y"),
    control("interact", "Interact", "Drains neon and does the touchpad's part.", Does::Button(0x10_0000), "E", "Back, Touchpad"),
    control("singularity", "Neon Singularity", "The strongest power once it is charged.", Does::Button(0x40), "X, Down", "Down"),
    control("ping", "Ping", "Shows what is near and where to go.", Does::Button(0x2), "Tab", "LS"),
    control("pause", "Pause Menu", "Map, upgrades, challenges and options.", Does::Button(0x8), "Escape", "Start"),
    control("up", "D-pad Up", "Starts missions, races and graffiti.", Does::Button(0x10), "G, Up", "Up"),
    control("left", "D-pad Left", "Used where the game asks for it.", Does::Button(0x80), "Left", "Left"),
    control("right", "D-pad Right", "Used where the game asks for it.", Does::Button(0x20), "Right", "Right"),
    control("right_stick", "Right Stick (Press)", "Used where the game asks for it.", Does::Button(0x4), "C", "RS"),
];

/// A key or a button is this control's from now on (`keys.jump`, `controller.jump`) and no other's: what else had it loses it. The settings and what they are to be.
pub fn only_there(s: &settings::Settings, key: &str, name: &str) -> Vec<(&'static str, String)> {
    let section = key.split('.').next().unwrap_or_default();
    let mut l = Vec::new();
    for x in s.list().iter().filter(|x| x.key.split('.').next() == Some(section)) {
        if x.key == key {
            l.push((x.key, name.to_string()));
            continue;
        }
        let now = s.get(x.key);
        let left: Vec<&str> = now.split(',').map(str::trim).filter(|n| !n.eq_ignore_ascii_case(name)).collect();
        if left.join(", ") != now {
            l.push((x.key, left.join(", ")));
        }
    }
    l
}
/// The controls the launcher and the game's pages list: their names in the settings, and what the player reads.
pub fn names() -> impl Iterator<Item = (&'static str, &'static str)> {
    CONTROLS.iter().map(|c| (c.name, c.label))
}
