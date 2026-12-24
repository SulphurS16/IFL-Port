//! How the launcher looks: in the manner of the game's menus, dark panels with white words, a grey bar on what is chosen and an orange line, over a night of neon;
//! drawn by the processor, with nothing of the game's in it.

use canvas::{Area, Canvas, Colour, Font};
use pages::{Book, Draw, Letters, Look, Page, Rect, Style};

/// The window is so many units high; how wide goes by its shape.
pub const HIGH: f32 = 720.0;
pub const LEAST_WIDE: f32 = 1120.0;
const EDGE: f32 = 56.0;
/// Between the two panels.
const GAP: f32 = 8.0;

const WHITE: Colour = [1.0, 1.0, 1.0, 1.0];
const GREY: Colour = [1.0, 1.0, 1.0, 0.62];
const ORANGE: Colour = [1.0, 0.698, 0.047, 1.0];
const PANEL: Colour = [0.03, 0.028, 0.032, 0.80];
const WARNS: Colour = [1.0, 0.47, 0.36, 1.0];

/// Titles are written in capitals, a little apart.
const CAPITALS: u32 = 1;
const APART: f32 = 0.05;
const fn style(font: u32, size: f32) -> Style {
    Style { font, size }
}
const TITLE: Style = style(CAPITALS, 27.0);
const NOTE: Style = style(0, 17.0);
const SMALL: Style = style(0, 14.0);

pub struct Words(pub Font);
impl Words {
    fn letters(s: Style, text: &str) -> std::borrow::Cow<'_, str> {
        if s.font == CAPITALS { text.to_uppercase().into() } else { text.into() }
    }
}
impl Letters for Words {
    fn width(&self, s: Style, text: &str) -> f32 {
        // (Widths go with the size: measured large, so that they don't depend on the window's.)
        let t = Self::letters(s, text);
        let more = if s.font == CAPITALS { t.chars().count() as f32 * APART * s.size } else { 0.0 };
        self.0.width(100.0, &t) * s.size / 100.0 + more
    }
    fn line(&self, s: Style) -> f32 {
        s.size * 1.42
    }
}

/// What a page shows beside its rows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Around {
    /// Under the title: what this is about, or what has just happened.
    pub note: String,
    pub wrong: bool,
    /// Which step of how many of the first start, in words.
    pub step: String,
    /// How far something is that takes its time.
    pub done: Option<f32>,
    /// What the buttons in use do: their names and what for.
    pub buttons: Vec<(String, String)>,
    pub version: String,
}

/// Where things are on a window of this shape.
pub struct Place {
    pub scale: f32,
    pub wide: f32,
    pub look: Look,
    /// The two panels.
    panels: [Rect; 2],
    note: Vec<String>,
}
impl Place {
    pub fn new(px: (usize, usize), around: &Around, words: &Words) -> Place {
        let scale = (px.1 as f32 / HIGH).min(px.0 as f32 / LEAST_WIDE).max(0.1);
        // (On a window higher than its shape the rest is below.)
        let (wide, low) = (px.0 as f32 / scale, HIGH - px.1 as f32 / scale);
        let middle = EDGE + (wide - 2.0 * EDGE) * 0.53;
        let note = if around.note.is_empty() { Vec::new() } else { pages::draw::wrapped(words, NOTE, &around.note, (wide - 2.0 * EDGE).min(940.0)) };
        let top = 610.0 - if note.is_empty() { 0.0 } else { note.len() as f32 * words.line(NOTE) + 18.0 };
        let bottom = low + 78.0;
        let panels = [Rect::new(EDGE, bottom, middle, top), Rect::new(middle + GAP, bottom, wide - EDGE, top)];
        let look = Look {
            list: Rect::new(EDGE, bottom + 10.0, middle, top - 10.0),
            help: Rect::new(middle + GAP + 26.0, bottom + 14.0, wide - EDGE - 26.0, top - 18.0),
            heading: style(CAPITALS, 16.0),
            row: style(0, 19.0),
            help_title: style(CAPITALS, 19.0),
            help_text: style(0, 16.0),
            step: 33.0,
            apart: 48.0,
            first: 24.0,
            heading_in: 18.0,
            label_in: 40.0,
            value_in: 40.0,
            chosen_in: [28.0, 18.0],
            chosen_high: 31.0,
            bar: [170.0, 9.0],
            scroll: [0.0, 6.0, 40.0],
            text: [1.0, 1.0, 1.0, 0.66],
            headings: WHITE,
            dim: [1.0, 1.0, 1.0, 0.26],
            chosen: [1.0, 1.0, 1.0, 0.66],
            on_chosen: [0.0, 0.0, 0.0, 1.0],
            accent: ORANGE,
            track: [1.0, 1.0, 1.0, 0.16],
        };
        Place { scale, wide, look, panels, note }
    }
    /// A point of the window's picture in units.
    pub fn point(&self, x: f32, y: f32) -> [f32; 2] {
        [x / self.scale, HIGH - y / self.scale]
    }
}

/// A number between 0 and 1 for a place, always the same.
fn hash(x: i32, y: i32) -> f32 {
    let mut n = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
    n = (n ^ (n >> 12)).wrapping_mul(0x297A_2D39);
    ((n ^ (n >> 15)) & 0xFFFF) as f32 / 65535.0
}
fn noise(x: f32, y: f32) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let soft = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v) = (soft(x - i), soft(y - j));
    let (i, j) = (i as i32, j as i32);
    let a = hash(i, j) + (hash(i + 1, j) - hash(i, j)) * u;
    let b = hash(i, j + 1) + (hash(i + 1, j + 1) - hash(i, j + 1)) * u;
    a + (b - a) * v
}
fn clouds(x: f32, y: f32) -> f32 {
    (0..4).map(|k| { let s = (1 << k) as f32; noise(x * s + 17.0 * k as f32, y * s) / s }).sum::<f32>() / 1.875
}
fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

const PINK: [f32; 3] = [1.0, 0.13, 0.60];
const AMBER: [f32; 3] = [1.0, 0.62, 0.16];
const VIOLET: [f32; 3] = [0.62, 0.24, 1.0];
/// A trail of light: it swings from the left to the right, thin where it ends, brightest where it began last. How much light a place gets, and its colour.
fn trail(u: f32, v: f32, height: f32, swing: f32, phase: f32, from: f32, to: f32, thick: f32) -> (f32, f32) {
    let t = ((u - from) / (to - from)).clamp(0.0, 1.0);
    let y = height + swing * (t * 5.2 + phase).sin() - 70.0 * t * t + 9.0 * (t * 23.0 + phase * 3.0).sin() * (1.0 - t);
    let slope = 1.0 + (swing * 5.2 / (to - from) * (t * 5.2 + phase).cos()).abs() * 0.6;
    let beyond = (from - u).max(u - to).max(0.0);
    let away = (((v - y) / slope).powi(2) + beyond * beyond).sqrt();
    let wide = thick * (0.25 + 0.75 * t);
    let core = (1.0 - (away / wide).powi(2)).max(0.0);
    let glow = (wide * 7.0 / (away + wide * 7.0)).powi(3) * 0.34;
    ((core + glow) * (0.15 + 0.85 * t), t)
}

/// What lies behind everything: a city at night far below, out of focus, and trails of neon over it.
fn ground(w: usize, h: usize, scale: f32) -> Canvas {
    let mut c = Canvas::new(w, h);
    let (wide, high) = (w as f32 / scale, h as f32 / scale);
    // The city's lights: each a soft disc.
    let lights: Vec<([f32; 2], f32, [f32; 3])> = (0..150)
        .map(|k| {
            let (a, b, d, e) = (hash(k, 1), hash(k, 2), hash(k, 3), hash(k, 4));
            // (Closer to the horizon they are smaller and stand closer together.)
            let down = b * b;
            let colour = match (e * 10.0) as u32 { 0..=4 => [1.0, 0.45, 0.14], 5 | 6 => [1.0, 0.16, 0.12], 7 => [0.24, 0.66, 1.0], 8 => PINK, _ => [1.0, 0.86, 0.62] };
            ([a * wide, high * (0.52 + 0.48 * down)], 1.4 + 9.0 * down * (0.4 + d), mix([0.0; 3], colour, 0.22 + 0.5 * d))
        })
        .collect();
    let point = |x: usize, y: usize| -> [f32; 3] {
        let (u, v) = (x as f32 / scale, y as f32 / scale);
        let down = v / high;
        // The sky, lit from the city: darkest above.
        let lit = (1.0 - ((down - 0.60) / 0.34).powi(2)).max(0.0) * (0.55 + 0.9 * clouds(u * 0.0035, v * 0.009));
        let mut p = mix([0.016, 0.013, 0.024], [0.20, 0.070, 0.045], lit * 0.62);
        for (at, r, colour) in &lights {
            let d2 = (u - at[0]).powi(2) + (v - at[1]).powi(2);
            let reach = r * 5.0;
            if d2 < reach * reach {
                let d = d2.sqrt();
                let much = (1.0 - (d / r)).clamp(0.0, 0.35) / 0.35 * 0.55 + (1.0 - d / reach).powi(3) * 0.16;
                (0..3).for_each(|i| p[i] += colour[i] * much);
            }
        }
        let far = wide + 40.0;
        for (height, swing, phase, thick, from, to, first, last) in [
            (high * 0.36, 46.0, 0.4, 3.2, -60.0, far * 0.93, VIOLET, PINK),
            (high * 0.44, 62.0, 1.9, 2.2, far * 0.10, far * 1.02, PINK, AMBER),
            (high * 0.27, 34.0, 3.4, 1.5, far * 0.30, far * 0.82, VIOLET, PINK),
        ] {
            let (much, t) = trail(u, v, height, swing, phase, from, to, thick);
            let colour = mix(first, last, t);
            (0..3).for_each(|i| p[i] += (colour[i] + much.min(1.0) * 0.35) * much * 0.72);
        }
        // (Darker towards the corners; a grain finer than eight bits, against stripes.)
        let edge = 1.0 - 0.42 * ((u / wide - 0.5).powi(2) + (down - 0.5).powi(2)) * 1.6;
        let grain = (hash(x as i32, y as i32) - 0.5) / 200.0;
        p.map(|v| (v * edge + grain).clamp(0.0, 1.0))
    };
    let rows = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8);
    let each = h.div_ceil(rows).max(1);
    std::thread::scope(|s| {
        for (k, part) in c.px.chunks_mut(each * w.max(1)).enumerate() {
            let point = &point;
            s.spawn(move || {
                for (i, p) in part.iter_mut().enumerate() {
                    let q = point(i % w, k * each + i / w).map(|v| (v * 255.0 + 0.5) as u32);
                    *p = 0xFF00_0000 | q[0] << 16 | q[1] << 8 | q[2];
                }
            });
        }
    });
    c
}

/// Draws pages.
pub struct Painter {
    pub words: Words,
    behind: Option<(usize, usize, Canvas)>,
}
impl Painter {
    pub fn new() -> Painter {
        let font = Font::new(include_bytes!("../../../assets/fonts/InterVariable.ttf")).expect("the launcher's own font");
        Painter { words: Words(font), behind: None }
    }
    pub fn paint(&mut self, px: (usize, usize), page: &Page, book: &Book, around: &Around) -> Canvas {
        let p = Place::new(px, around, &self.words);
        if self.behind.as_ref().is_none_or(|b| (b.0, b.1) != px) {
            self.behind = Some((px.0, px.1, ground(px.0, px.1, p.scale)));
        }
        let mut c = self.behind.as_ref().unwrap().2.clone();
        let all = c.whole();
        let s = p.scale;
        let font = &self.words.0;
        let text = |c: &mut Canvas, x: f32, y: f32, st: Style, t: &str, colour: Colour, clip: Area| {
            let t = Words::letters(st, t);
            if st.font != CAPITALS {
                font.write(c, x * s, (HIGH - y) * s, st.size * s, &t, colour, clip);
                return;
            }
            let mut x = x * s;
            for l in t.chars() {
                x = font.write(c, x, (HIGH - y) * s, st.size * s, l.encode_utf8(&mut [0; 4]), colour, clip) + APART * st.size * s;
            }
        };
        let area = |r: &Rect| Area::new(r.left * s, (HIGH - r.top) * s, r.right * s, (HIGH - r.bottom) * s);
        // The title, a step's number, what there is to say.
        text(&mut c, EDGE, 662.0, TITLE, &page.title, WHITE, all);
        c.rect(area(&Rect::new(EDGE, 634.0, p.wide - EDGE, 636.0)), ORANGE, all);
        if !around.step.is_empty() {
            let w = self.words.width(NOTE, &around.step);
            text(&mut c, p.wide - EDGE - w, 660.0, NOTE, &around.step, GREY, all);
        }
        for (i, t) in p.note.iter().enumerate() {
            text(&mut c, EDGE, 610.0 - i as f32 * self.words.line(NOTE), NOTE, t, if around.wrong { WARNS } else { [1.0, 1.0, 1.0, 0.86] }, all);
        }
        // The rows and the help beside them.
        p.panels.iter().for_each(|r| c.rect(area(r), PANEL, all));
        for d in book.draw(page, &p.look, &self.words, 1.0) {
            match d {
                Draw::Box { at, colour, clip } => c.rect(area(&at), colour, area(&clip)),
                Draw::Shape { corners, colour, clip } => c.shape(&corners.map(|q| [q[0] * s, (HIGH - q[1]) * s]), colour, area(&clip)),
                Draw::Text { x, y, style, colour, text: t, clip } => text(&mut c, x, y, style, &t, colour, area(&clip)),
            }
        }
        // How far it is.
        let low = HIGH - px.1 as f32 / s;
        if let Some(done) = around.done {
            let at = |to: f32| area(&Rect::new(EDGE, low + 66.0, EDGE + (p.wide - 2.0 * EDGE) * to, low + 71.0));
            c.rect(at(1.0), [1.0, 1.0, 1.0, 0.16], all);
            c.rect(at(done.clamp(0.0, 1.0)), ORANGE, all);
        }
        // The buttons, from the right; the version.
        let mut x = p.wide - EDGE;
        for (button, what) in around.buttons.iter().rev() {
            let (wb, wt) = (self.words.width(SMALL, button) + 14.0, self.words.width(SMALL, what));
            x -= wt;
            text(&mut c, x, low + 40.0, SMALL, what, [1.0, 1.0, 1.0, 0.9], all);
            x -= wb + 8.0;
            c.rect(area(&Rect::new(x, low + 29.0, x + wb, low + 51.0)), [1.0, 1.0, 1.0, 0.86], all);
            text(&mut c, x + 7.0, low + 40.0, SMALL, button, [0.05, 0.05, 0.06, 1.0], all);
            x -= 26.0;
        }
        text(&mut c, EDGE, low + 40.0, SMALL, &around.version, GREY, all);
        c
    }
}

/// The programs' picture: a trail of neon that rises and bursts, on a dark round. (0xAARRGGBB a point, `n` wide and high.)
pub fn icon(n: usize) -> Vec<u32> {
    let f = n as f32;
    let mut out = Vec::with_capacity(n * n);
    // Where the trail goes: from below on the left in a bow to where it bursts.
    let way: Vec<[f32; 2]> = (0..=48).map(|k| { let t = k as f32 / 48.0; [0.20 + 0.42 * t + 0.13 * (t * std::f32::consts::PI).sin(), 0.86 - 0.50 * t.powf(1.15)] }).collect();
    let burst = way[48];
    for y in 0..n {
        for x in 0..n {
            let (u, v) = ((x as f32 + 0.5) / f, (y as f32 + 0.5) / f);
            // A round, soft at its edge, with a thin rim of light.
            let r = ((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt();
            let a = ((0.485 - r) * f + 0.5).clamp(0.0, 1.0);
            let mut p = mix([0.055, 0.030, 0.085], [0.13, 0.035, 0.10], (1.0 - r * 1.6).max(0.0) * 0.8 + 0.15 * clouds(u * 3.0, v * 3.0));
            let rim = (1.0 - ((r - 0.455) / 0.016).powi(2)).max(0.0);
            (0..3).for_each(|i| p[i] += mix(PINK, AMBER, (u + 1.0 - v) * 0.5)[i] * rim * 0.75);
            // The trail: the nearest place on it.
            let (mut near, mut t) = (f32::MAX, 0.0f32);
            for (k, w) in way.windows(2).enumerate() {
                let (d, e) = ([w[1][0] - w[0][0], w[1][1] - w[0][1]], [u - w[0][0], v - w[0][1]]);
                let s = ((d[0] * e[0] + d[1] * e[1]) / (d[0] * d[0] + d[1] * d[1])).clamp(0.0, 1.0);
                let away = ((e[0] - d[0] * s).powi(2) + (e[1] - d[1] * s).powi(2)).sqrt();
                if away < near {
                    (near, t) = (away, (k as f32 + s) / 48.0);
                }
            }
            let wide = 0.010 + 0.034 * t;
            let core = (1.0 - (near / wide).powi(2)).max(0.0).min(1.0);
            let glow = (wide * 2.6 / (near + wide * 2.6)).powi(3) * 0.75;
            let colour = mix(VIOLET, PINK, t);
            (0..3).for_each(|i| p[i] += colour[i] * (core + glow) * (0.35 + 0.65 * t) + core * t * 0.35);
            // The burst: eight rays, every second one shorter.
            let (dx, dy) = (u - burst[0], v - burst[1]);
            let (d, angle) = ((dx * dx + dy * dy).sqrt(), dy.atan2(dx));
            let turn = angle / (std::f32::consts::PI / 4.0);
            let (k, off) = (turn.round() as i32, (turn - turn.round()).abs() * d * std::f32::consts::PI / 4.0);
            let long = if k.rem_euclid(2) == 0 { 0.30 } else { 0.185 };
            let ray = (1.0 - d / long).max(0.0);
            let much = (1.0 - (off / (0.0045 + 0.024 * ray)).powi(2)).max(0.0) * ray.powf(0.55);
            let heart = (1.0 - (d / 0.075)).max(0.0).powf(0.7);
            let halo = (0.10 / (d + 0.10)).powi(3) * 0.55;
            let warm = mix(PINK, AMBER, (d / long).min(1.0));
            (0..3).for_each(|i| p[i] += warm[i] * (much + halo) + much * 0.30 + heart * 0.9);
            let q = p.map(|c| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u32);
            out.push(((a * 255.0 + 0.5) as u32) << 24 | q[0] << 16 | q[1] << 8 | q[2]);
        }
    }
    out
}
