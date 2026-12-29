//! The first start: settings that suit the device.
//!
//! How quick the graphics card is tells a short measurement (`draw::speed`), what a frame of the game costs was measured on one card; the rest is a careful
//! guess by the sizes of the processor and the memories. It is written into the settings' file like anything the player chooses, and theirs to change.
//! (After another port of the author's, `crates/config/src/auto.rs`, which goes by the same steps.)

/// What there is to go by.
#[derive(Clone, Debug)]
pub struct Device {
    pub card: String,
    /// A card of its own, not part of the processor.
    pub discrete: bool,
    /// Its memory and the PC's, in MiB (0: not known).
    pub video: u64,
    pub memory: u64,
    pub threads: usize,
    /// The picture's size.
    pub picture: [u32; 2],
    /// How long the card takes for a step of work, in milliseconds, if that could be measured.
    pub step: Option<f64>,
    /// Which of the upscalers can run here, the best first.
    pub upscaler: Option<&'static str>,
}

/// That step on the card the frames below were measured with (an RTX 4090).
const STEP: f64 = 0.17;
/// A frame there as on the PS4, at the heaviest places known: millions of points of the scene, and milliseconds.
const FRAMES: [(f64, f64); 3] = [(0.52, 3.0), (2.07, 4.5), (8.29, 9.5)];
/// What of such a frame is work that takes a slower card longer: a part of its own and one by the points. The rest of a frame on that fast card is what lies between one piece of work and the next, and
/// no slower card takes more of it. (Told by the consoles, which draw the same with the same programs: by its arithmetic a PS4 is a forty-fifth of that card and draws this game's 1080 lines in 20 to
/// 30 ms; this says 53, twice as much, for whatever a PC does worse. Until 2026-12-26 the whole frame counted as work: 200 ms, and an RTX 3060 would have been given a third of 1080 lines. After the
/// other ports of the author's, whose two numbers these are.)
const WORK: (f64, f64) = (0.3, 0.39);
/// How many times as long it takes at each step of quality (`list::QUALITY`).
const LONGER: [f64; 3] = [0.85, 1.0, 1.25];
/// What such a frame may take, so that 60 a second stay where more goes on.
const GOAL: f64 = 12.5;
/// The scene as large as the picture, by the upscalers' names for it (`list::ratio`); and the least that is tried.
const WHOLE: &str = "native";
const LAST: (&str, usize) = ("ultra_performance", 0);

/// Milliseconds the card takes for a frame with a scene of so many points at this step of quality. None: how quick it is isn't known.
fn takes(d: &Device, points: f64, quality: usize) -> Option<f64> {
    let slower = d.step.filter(|s| *s > 0.0)? / STEP;
    let m = points / 1e6;
    let i = FRAMES.iter().position(|f| m <= f.0).unwrap_or(FRAMES.len() - 1).max(1);
    let ((x0, y0), (x1, y1)) = (FRAMES[i - 1], FRAMES[i]);
    let there = (y0 + (m - x0) * (y1 - y0) / (x1 - x0)).max(0.5 * FRAMES[0].1);
    Some((there * slower.min(1.0) + (slower - 1.0).max(0.0) * (WORK.0 + WORK.1 * m)) * LONGER[quality])
}

/// 0: graphics in the processor, or a small PC; 1: an old or small card; 2: one in the middle; 3: a large one.
fn size_of(d: &Device) -> usize {
    let card = match d.video {
        _ if !d.discrete => 0,
        0..3500 => 1,
        3500..7500 => 2,
        _ => 3,
    };
    let processor = match d.threads {
        0..6 => 1,
        6..12 => 2,
        _ => 3,
    };
    let memory = if d.memory != 0 && d.memory < 11_000 { 1 } else { 3 };
    card.min(processor).min(memory)
}

/// The settings that aren't to be as they come.
pub fn choose(d: &Device) -> Vec<(&'static str, String)> {
    let n = size_of(d);
    let steps = &crate::list::QUALITY;
    let points = d.picture[0] as f64 * d.picture[1] as f64;
    // The best that is quick enough: as large as the screen first, then finer or coarser, then smaller and brought up to it. (No finer than the memories and
    // the processor bear.)
    let most = [0, 1, 1, 2][n];
    let tries = [(WHOLE, 2), (WHOLE, 1), (WHOLE, 0), ("quality", 1), ("quality", 0), ("balanced", 0), ("performance", 0), LAST];
    let quick = |&(scale, quality): &(&str, usize)| takes(d, points * crate::list::ratio(scale).powi(2), quality).map(|ms| ms <= GOAL);
    let (scale, quality) = if quick(&tries[0]).is_some() {
        tries.into_iter().filter(|t| t.1 <= most).find(|t| quick(t) == Some(true)).unwrap_or(LAST)
    } else {
        // By sizes alone, then: as many points as the scene may have. (A card of 16 GB and more is taken to be quick enough for 4K.)
        let may = [1.1e6, 2.1e6, 3.7e6, if d.video >= 15_000 { 8.3e6 } else { 4.0e6 }][n];
        let fits = |scale: &&str| points * crate::list::ratio(scale).powi(2) <= may * 1.02;
        ([WHOLE, "quality", "balanced", "performance", LAST.0].into_iter().find(fits).unwrap_or(LAST.0), most)
    };
    let as_it_comes = &steps[1].1;
    let mut l: Vec<(&str, String)> = steps[quality].1.iter().filter(|x| !as_it_comes.contains(x)).map(|(k, v)| (*k, v.to_string())).collect();
    // (With less than about 5 GB textures as on the PS4 would push other things out of the card's memory.)
    if d.video < 5000 {
        l.push(("graphics.texture_detail", "reduced".into()));
    }
    if scale != WHOLE {
        match d.upscaler {
            Some(u) => l.extend([("graphics.upscaling", u.to_string()), ("graphics.upscaling_quality", scale.to_string())]),
            // (Nothing here that could bring it up: a smaller picture, not as small as an upscaler could do with.)
            None => l.push(("graphics.render_scale", ((crate::list::ratio(scale) * 10.0).round() as i32 * 10).max(50).to_string())),
        }
    }
    l
}
/// The same in a line for the log.
pub fn said(d: &Device) -> String {
    let kind = ["graphics in the processor, or a small PC", "a small card", "a card in the middle", "a large card"][size_of(d)];
    let step = d.step.map_or("not measured".into(), |s| format!("a step of work in {s:.2} ms"));
    format!("{} ({}, {} MB, {step}), {} threads, {} MB of memory: {kind}", d.card, if d.discrete { "a card of its own" } else { "part of the processor" }, d.video, d.threads, d.memory)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn device(discrete: bool, video: u64, threads: usize, memory: u64, picture: [u32; 2]) -> Device {
        Device { card: "a card".into(), discrete, video, memory, threads, picture, step: None, upscaler: Some("fsr") }
    }
    #[test]
    fn what_suits_the_owners_pcs_and_small_ones() {
        let of = |d: &Device, k: &str| choose(d).into_iter().find(|x| x.0 == k).map(|x| x.1);
        // 24 GB, 24 threads, 32 GB: everything at the screen's own size, 4K too.
        for picture in [[2560, 1440], [3840, 2160]] {
            let d = device(true, 24_564, 24, 32_768, picture);
            assert_eq!([of(&d, "graphics.upscaling"), of(&d, "graphics.shadows")], [None, Some("high".into())]);
        }
        // 8 GB: 1440p as it is, 4K from two thirds.
        assert_eq!(of(&device(true, 8192, 12, 16_384, [2560, 1440]), "graphics.upscaling"), None);
        assert_eq!(of(&device(true, 8192, 12, 16_384, [3840, 2160]), "graphics.upscaling_quality"), Some("quality".into()));
        // Graphics in the processor (a Steam Deck's screen fits; a 1080p one from a half or so).
        assert_eq!(of(&device(false, 4096, 8, 16_384, [1280, 800]), "graphics.upscaling"), None);
        let d = device(false, 2048, 8, 16_384, [1920, 1080]);
        assert_eq!([of(&d, "graphics.upscaling"), of(&d, "graphics.upscaling_quality")], [Some("fsr".into()), Some("quality".into())]);
        assert_eq!(of(&Device { upscaler: None, ..d }, "graphics.render_scale"), Some("70".into()));
        // The weakest part decides.
        assert_eq!(size_of(&device(true, 24_564, 4, 32_768, [1920, 1080])), 1);
        assert_eq!(size_of(&device(true, 24_564, 24, 8192, [1920, 1080])), 1);
    }
    #[test]
    fn a_measured_card_gets_what_it_can_carry() {
        let of = |slower: f64, picture: [u32; 2]| {
            let l = choose(&Device { step: Some(STEP * slower), ..device(true, 12_000, 12, 32_768, picture) });
            let get = |k: &str| l.iter().find(|x| x.0 == k).map(|x| x.1.clone());
            let whole = get("graphics.upscaling").is_none();
            let percent = (crate::list::ratio(&get("graphics.upscaling_quality").filter(|_| !whole).unwrap_or(WHOLE.into())) * 100.0).round() as i32;
            (percent, get("graphics.shadows").unwrap_or("game".into()))
        };
        // The one the frames were measured with: everything, 4K too.
        assert_eq!([of(1.0, [2560, 1440]), of(1.0, [3840, 2160])], [(100, "high".into()), (100, "high".into())]);
        // The slower, the fewer points and the coarser; never the other way round.
        for picture in [[1920, 1080], [2560, 1440], [3840, 2160]] {
            let l: Vec<i32> = (0..60).map(|i| of(0.5 * 1.1f64.powi(i), picture).0).collect();
            assert!(l.windows(2).all(|w| w[1] <= w[0]), "{l:?}");
            assert_eq!((l[0], l[59]), (100, 33));
        }
        // An RTX 3060 (about four times as slow) draws 1080 lines as they are, an RTX 4070 1440, an RTX 2070 1080; a GTX 1060 brings them up from two thirds.
        assert_eq!([of(4.0, [1920, 1080]).0, of(2.0, [2560, 1440]).0, of(6.0, [1920, 1080]).0, of(14.0, [1920, 1080]).0], [100, 100, 100, 67]);
        // A small memory still means coarser textures and no finer shadows, however quick the card.
        let l = choose(&Device { step: Some(STEP), ..device(true, 4000, 12, 16_384, [1920, 1080]) });
        assert_eq!(l, [("graphics.texture_detail", "reduced".to_string())]);
    }
    #[test]
    fn everything_chosen_can_be() {
        for d in [device(false, 2048, 4, 8192, [3840, 2160]), device(true, 3000, 8, 16_384, [2560, 1440]), device(true, 12_000, 16, 32_768, [3840, 2160])] {
            for (k, v) in choose(&d) {
                let s = crate::list::all().iter().find(|s| s.key == k).unwrap();
                assert_eq!(settings::fit(s, &v), Ok(v.clone()), "{k}");
            }
        }
    }
}
