//! The port's settings: which there are, what they do, and putting them into use. They lie in `settings.ini` in the port's own folder and may
//! be changed there while the game runs; the game's own options stay where they are, in the game.
//!
//! What is wished on the command line counts for that run alone. Test runs have a folder, and so settings, of their own.

use crate::say;
use settings::{Setting, Settings};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::time::{Duration, Instant};

static SETTINGS: OnceLock<Settings> = OnceLock::new();
pub fn get() -> &'static Settings {
    SETTINGS.get().expect("read at the start")
}
/// The limit was set by the command line or by a list of steps, for this run: the settings leave it alone.
pub static LIMIT_SET: AtomicBool = AtomicBool::new(false);

/// Reads them, once, before anything asks. Nothing is in use yet (`begin`). `safe`: this once as they come, in a window; what the player changes then is forgotten at
/// the next start, and their own file isn't touched.
pub fn open(paths: &config::paths::Paths, safe: bool) {
    let (mut s, wrong) = config::list::open(&paths.settings());
    wrong.iter().for_each(|w| say!("settings: {w}"));
    if safe {
        say!("safe mode: settings as they come, in a window");
        let file = paths.user.join("safe-mode.ini");
        let _ = std::fs::remove_file(&file);
        let new = config::list::open(&file).0;
        for k in config::list::KEPT {
            let _ = new.set(k, &s.get(k));
        }
        for (k, v) in [("display.window", "windowed"), ("display.resolution", "1920x1080"), ("display.frame_limit", "60")] {
            let _ = new.set(k, v);
        }
        s = new;
    }
    let _ = SETTINGS.set(s);
}
/// The very first start here: what suits the device, for the player to go on from. (Not in test runs, which are alike everywhere; there it is only said.)
pub fn first_start() {
    let s = get();
    if !s.first() {
        return;
    }
    let Some(d) = crate::first::here(sizes(crate::window::own_size()).0) else { return };
    let l = crate::first::choose(&d);
    say!("the first start on {}; to suit it: {}", crate::first::said(&d), l.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(", "));
    if !crate::window::TEST.load(Relaxed) {
        for (k, v) in l {
            if let Err(e) = s.set(k, &v) {
                say!("settings: {e}");
            }
        }
    }
}
/// Everything into use, after the card and the window are there and the wishes for this run are known (`Settings::only_now`).
pub fn begin() {
    let s = get();
    let l = s.not_as_they_come();
    say!("settings: {}{}", if l.is_empty() { "all as they come".into() } else { l.join(", ") }, if s.first() { " (no file yet)" } else { "" });
    // (The player finds them all in the file, from the first start on. In a test run's folder there is one only if the test brings it.)
    if s.first()
        && !crate::window::TEST.load(Relaxed)
        && let Err(e) = s.keep()
    {
        say!("settings: {e}");
    }
    // (What the card does begins as the game has it: only what is wished otherwise costs anything.)
    let as_it_comes = |s: &Setting| s.key.starts_with("graphics.") && get().get(s.key) == s.default;
    s.list().iter().filter(|s| !as_it_comes(s)).for_each(|s| put(s.key));
}
/// How large the picture is to be, and how large the scene is drawn (`screen`: the screen's size, if it is known).
pub fn sizes(screen: Option<[u32; 2]>) -> ([u32; 2], [u32; 2]) {
    let s = get();
    let out = s.size("display.resolution").or(screen.map(|n| n.map(|n| n / 2 * 2))).unwrap_or([1920, 1080]);
    // (By the upscaler's quality, or without one by the render scale.)
    let by = config::list::scene(s);
    (out, out.map(|n| (n as f64 * by / 2.0).round() as u32 * 2))
}
/// The screen or the window may be another one now: the picture goes along, where it is as large as that.
pub fn sizes_again() {
    let (out, render) = sizes(crate::window::own_size());
    if (out, render) != crate::display::wished()
        && let Err(e) = crate::display::resize(out, render)
    {
        say!("settings: {e}");
    }
}
/// The limit as it is now: with `display` it goes with the screen's rate.
pub fn limit() {
    let Some(s) = SETTINGS.get().filter(|_| !LIMIT_SET.load(Relaxed)) else { return };
    let n = match s.get("display.frame_limit").as_str() {
        "none" => 0,
        // (A hair under the display's own rate: without V-Sync a display that waits for its pictures (G-SYNC, FreeSync) does so only below its highest rate, and one that doesn't shows each once. From the
        // other ports of the author's, 2026-12-28.)
        "display" => Some(crate::window::display_rate()).filter(|n| *n > 0).map_or(60_000, |n| n - 50),
        n => n.parse::<u32>().unwrap_or(60) * 1000,
    };
    crate::display::LIMIT.store(n, Relaxed);
}

/// Puts one into use as it is now.
fn put(key: &str) {
    let s = get();
    let number = |k: &str| s.number(k).unwrap_or(0);
    let r = match key {
        "display.frame_limit" => {
            limit();
            Ok(())
        }
        "display.window" | "display.monitor" | "display.refresh_rate" => {
            crate::window::PLACE.store(true, Relaxed);
            Ok(())
        }
        "display.low_latency" => {
            crate::begins::choose(&s.get(key));
            Ok(())
        }
        "display.overlay" => {
            crate::meter::set(&s.get(key));
            Ok(())
        }
        "display.v_sync" => {
            *crate::window::MODE.lock().unwrap() = match s.get(key).as_str() {
                "off" => gpu::Present::Immediate,
                "fast" => gpu::Present::Newest,
                _ => gpu::Present::Wait,
            };
            Ok(())
        }
        "display.hdr" => {
            crate::display::HDR_SWITCH.store(s.on(key), Relaxed);
            Ok(())
        }
        "display.hdr_brightness" => {
            crate::display::HDR_BRIGHT.store(if s.get(key) == "desktop" { 0 } else { number(key) as u32 }, Relaxed);
            Ok(())
        }
        // (`--no-card`: nothing is drawn.)
        k if (["display.pictures_between", "display.resolution"].contains(&k) || k.starts_with("graphics.")) && draw::card().is_none() => Ok(()),
        // (So many times the game's own frames.)
        "display.pictures_between" => crate::between::step(&[s.get(key).as_str()]),
        "display.resolution" => {
            let (out, render) = sizes(crate::window::own_size());
            crate::window::PLACE.store(true, Relaxed);
            crate::display::resize(out, render)
        }
        "graphics.upscaling" | "graphics.upscaling_quality" | "graphics.render_scale" => {
            let (out, render) = sizes(crate::window::own_size());
            if (out, render) != crate::display::wished() {
                crate::display::resize(out, render).and_then(|()| if key == "graphics.upscaling" { crate::upscaler::choose(&s.get(key)) } else { Ok(()) })
            } else if key == "graphics.upscaling" {
                crate::upscaler::choose(&s.get(key))
            } else {
                Ok(())
            }
        }
        k if k.starts_with("graphics.") && crate::effects::set(k, number(k) as u32) => Ok(()),
        "graphics.shadows" => {
            crate::effects::shadows(match s.get(key).as_str() { "low" => 1, "high" => 4, "highest" => 8, _ => 2 });
            Ok(())
        }
        "graphics.texture_detail" => {
            draw::card().into_iter().for_each(|k| k.images.reduced.store(s.get(key) == "reduced", Relaxed));
            Ok(())
        }
        "graphics.ray_traced_occlusion" => crate::rays::occlusion(s.on(key)),
        "graphics.ray_traced_shadows" => crate::rays::shadows(&s.get(key)),
        "graphics.shadow_distance" => {
            crate::effects::reach(number(key) as u32);
            Ok(())
        }
        "graphics.texture_filtering" => {
            let least = s.get(key).trim_end_matches('x').parse().unwrap_or(1);
            draw::card().into_iter().for_each(|k| k.read_surfaces(None, Some(least)));
            Ok(())
        }
        "graphics.field_of_view" => {
            crate::lens::set(number(key) as f32);
            Ok(())
        }
        "graphics.camera_distance" => {
            crate::lens::distance(number(key) as u32);
            Ok(())
        }
        "graphics.sharpening" => crate::upscaler::sharpen(number(key) as u32),
        k if k.starts_with("controls.mouse_") => {
            let sideways = number("controls.mouse_sensitivity") as f64 / 100.0;
            let up = s.number("controls.mouse_sensitivity_up_down").map_or(sideways, |n| n as f64 / 100.0);
            let way = |k: &str| if s.on(k) { -1.0 } else { 1.0 };
            crate::mouse::sensitivity([sideways * way("controls.mouse_invert_sideways"), up * way("controls.mouse_invert_up_down")]);
            Ok(())
        }
        "controls.dead_zone_left" | "controls.dead_zone_right" => {
            crate::pads::dead_zones([number("controls.dead_zone_left"), number("controls.dead_zone_right")].map(|n| n.clamp(0, 50) as u32));
            Ok(())
        }
        "sound.volume" => {
            crate::audio::VOLUME.store(number(key) as u32, Relaxed);
            Ok(())
        }
        "sound.controller" => {
            crate::audio::controllers_sounds(s.on(key));
            Ok(())
        }
        "sound.mute_behind" => {
            crate::audio::MUTE_BEHIND.store(s.on(key), Relaxed);
            Ok(())
        }
        "game.language" => {
            let systems = if sdl::loaded() && !crate::window::TEST.load(Relaxed) { sdl::languages() } else { Vec::new() };
            crate::system::LANGUAGE.store(config::texts::chosen(&s.get(key), &systems, crate::places::languages()) as i32, Relaxed);
            Ok(())
        }
        "game.prompts" => {
            crate::pads::show_always(&s.get(key));
            Ok(())
        }
        k if (k.starts_with("game.hud_") || k == "game.menu_size") && crate::hud::set(k, number(k) as u32) => Ok(()),
        "saves.folder" => {
            crate::keeping::lie_in(&s.get(key));
            Ok(())
        }
        "saves.backups" => {
            crate::keeping::most(s.number(key).unwrap_or(0).max(0) as u32);
            Ok(())
        }
        "game.skip_logos" => {
            crate::movies::NO_LOGOS.store(s.on(key), Relaxed);
            Ok(())
        }
        "game.hold_behind" => {
            crate::window::HOLD_BEHIND.store(s.on(key), Relaxed);
            Ok(())
        }
        // (`audio.rs` sees itself that the device is to be another.)
        _ => Ok(()),
    };
    if let Err(e) = r {
        say!("settings: {key}: {e}");
    }
}
/// Changes one, at once and in the file.
pub fn set(key: &str, value: &str) -> Result<(), String> {
    if get().set(key, value)? {
        say!("settings: {key} = {}", get().get(key));
        if key == "display.frame_limit" {
            LIMIT_SET.store(false, Relaxed);
        }
        put(key);
    }
    Ok(())
}
/// Now and then: whether the player has changed the file.
pub fn look() {
    static LAST: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
    let Some(s) = SETTINGS.get() else { return };
    {
        let mut l = LAST.lock().unwrap();
        if l.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) {
            return;
        }
        *l = Some(Instant::now());
    }
    let (changed, wrong) = s.look();
    wrong.iter().for_each(|w| say!("settings: {w}"));
    for k in changed {
        say!("settings: {k} = {} (from the file)", s.get(k));
        put(k);
    }
}
