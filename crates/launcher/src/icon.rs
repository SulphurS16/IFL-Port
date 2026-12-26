//! The programs' picture: the letters IFL, white on a dark ground, as other ports of the author's have theirs. Drawn here for each size by itself: the letters' lines begin and end
//! where the picture's points do, so that they are sharp in every one of them.

/// The ground: how bright it is, 32 points wide and high (that of the author's own icons, `SOTC_logo.ico` and `TLG_Logo.ico`, where their letters leave it to be seen).
#[rustfmt::skip]
const GROUND: [u8; 32 * 32] = [
    37, 34, 41, 38, 35, 32, 30, 25, 24, 22, 11, 15, 20, 15, 9, 8, 10, 13, 16, 13, 11, 13, 10, 11, 14, 15, 14, 16, 14, 15, 17, 17,
    36, 38, 44, 37, 30, 31, 26, 19, 23, 12, 10, 17, 16, 11, 9, 13, 16, 13, 9, 15, 17, 16, 13, 13, 13, 15, 15, 15, 12, 16, 18, 18,
    36, 38, 35, 28, 26, 31, 22, 21, 17, 8, 12, 16, 15, 17, 15, 15, 15, 12, 10, 19, 14, 11, 13, 12, 12, 13, 12, 15, 15, 18, 15, 15,
    38, 33, 24, 20, 29, 31, 24, 18, 9, 9, 17, 20, 19, 16, 18, 23, 20, 17, 14, 15, 13, 15, 17, 14, 12, 15, 16, 15, 16, 15, 14, 18,
    44, 34, 27, 28, 33, 28, 14, 8, 12, 16, 23, 20, 16, 18, 22, 27, 25, 22, 22, 21, 19, 20, 19, 13, 13, 19, 19, 17, 18, 19, 24, 28,
    40, 33, 28, 29, 25, 15, 14, 14, 20, 23, 24, 21, 21, 23, 24, 26, 22, 25, 28, 26, 20, 20, 17, 15, 19, 20, 18, 15, 18, 19, 23, 26,
    40, 34, 28, 29, 21, 17, 19, 23, 27, 24, 20, 22, 25, 25, 25, 26, 25, 25, 24, 16, 18, 17, 17, 16, 18, 21, 19, 16, 15, 14, 21, 18,
    36, 30, 28, 26, 21, 18, 24, 28, 27, 22, 20, 30, 30, 27, 25, 22, 23, 23, 18, 17, 19, 16, 18, 17, 16, 19, 19, 18, 15, 12, 18, 23,
    21, 23, 23, 23, 21, 22, 26, 24, 23, 25, 22, 26, 26, 22, 22, 18, 18, 19, 18, 16, 15, 16, 19, 15, 16, 19, 18, 14, 18, 16, 14, 18,
    19, 22, 24, 25, 19, 23, 22, 16, 21, 24, 22, 22, 25, 24, 18, 17, 18, 21, 17, 12, 12, 13, 14, 15, 16, 17, 13, 12, 13, 10, 11, 14,
    22, 22, 24, 25, 19, 23, 22, 16, 21, 24, 22, 22, 25, 24, 18, 17, 18, 21, 17, 12, 12, 13, 14, 15, 16, 17, 13, 12, 13, 10, 11, 12,
    25, 22, 22, 22, 20, 21, 25, 23, 22, 24, 21, 25, 25, 21, 21, 17, 18, 19, 18, 15, 14, 15, 18, 15, 16, 19, 17, 14, 18, 16, 14, 13,
    26, 28, 25, 25, 19, 15, 23, 27, 25, 19, 17, 28, 28, 24, 22, 19, 22, 23, 17, 15, 17, 14, 17, 17, 15, 19, 18, 17, 15, 11, 18, 15,
    26, 29, 24, 26, 20, 15, 17, 21, 24, 20, 17, 19, 23, 22, 22, 22, 21, 23, 24, 15, 15, 14, 14, 16, 18, 20, 18, 14, 15, 14, 20, 19,
    21, 27, 22, 24, 22, 13, 13, 14, 18, 19, 20, 17, 17, 19, 20, 23, 17, 19, 24, 24, 19, 18, 12, 12, 19, 21, 18, 15, 16, 18, 21, 17,
    23, 26, 18, 19, 26, 25, 13, 9, 11, 15, 19, 17, 13, 14, 19, 24, 20, 15, 15, 16, 16, 19, 16, 10, 13, 21, 20, 17, 17, 19, 24, 16,
    27, 24, 17, 12, 17, 21, 20, 16, 9, 12, 16, 19, 17, 16, 14, 18, 14, 10, 8, 10, 11, 12, 15, 14, 11, 13, 15, 15, 15, 18, 19, 14,
    25, 25, 24, 19, 14, 19, 20, 16, 13, 10, 14, 15, 15, 20, 18, 14, 16, 12, 7, 10, 10, 5, 9, 12, 11, 13, 11, 11, 13, 14, 16, 17,
    19, 20, 21, 24, 24, 22, 20, 17, 15, 10, 12, 14, 17, 17, 20, 15, 20, 20, 12, 9, 11, 11, 8, 10, 10, 13, 14, 12, 11, 13, 17, 16,
    28, 14, 15, 18, 26, 20, 16, 22, 20, 15, 10, 16, 19, 15, 19, 13, 16, 20, 15, 11, 9, 10, 8, 5, 6, 7, 6, 8, 7, 8, 16, 17,
    28, 23, 19, 11, 18, 18, 17, 20, 17, 15, 13, 11, 16, 14, 18, 15, 15, 20, 15, 15, 14, 11, 13, 10, 7, 7, 6, 6, 6, 6, 7, 16,
    23, 18, 16, 9, 13, 16, 16, 21, 19, 14, 15, 12, 13, 12, 15, 15, 16, 17, 18, 18, 18, 15, 16, 15, 14, 14, 12, 12, 7, 8, 12, 15,
    23, 18, 16, 9, 13, 16, 16, 21, 19, 14, 15, 12, 13, 12, 15, 15, 16, 17, 18, 18, 18, 15, 16, 15, 14, 14, 12, 12, 7, 8, 12, 10,
    26, 22, 17, 9, 17, 17, 16, 20, 17, 15, 13, 11, 16, 14, 19, 15, 15, 20, 15, 15, 14, 11, 13, 10, 6, 6, 5, 5, 5, 5, 6, 11,
    16, 13, 13, 15, 23, 18, 15, 20, 18, 14, 12, 16, 18, 15, 20, 15, 17, 20, 15, 11, 9, 9, 8, 5, 5, 6, 5, 7, 7, 8, 15, 16,
    17, 15, 15, 20, 22, 19, 18, 16, 13, 11, 13, 13, 17, 19, 22, 17, 20, 20, 14, 8, 9, 9, 7, 9, 9, 12, 13, 11, 11, 12, 16, 15,
    18, 18, 18, 15, 10, 13, 18, 14, 12, 13, 15, 15, 16, 20, 19, 14, 15, 12, 7, 5, 7, 4, 7, 11, 10, 13, 11, 10, 12, 12, 16, 18,
    16, 16, 12, 8, 7, 11, 15, 14, 12, 16, 15, 17, 15, 17, 12, 13, 9, 6, 5, 6, 9, 9, 12, 13, 11, 11, 13, 15, 15, 19, 22, 19,
    13, 13, 9, 10, 14, 17, 14, 13, 12, 14, 11, 13, 11, 11, 14, 16, 12, 8, 7, 9, 13, 15, 12, 10, 14, 20, 19, 18, 17, 19, 21, 21,
    11, 11, 11, 11, 13, 13, 13, 15, 14, 9, 11, 11, 10, 12, 12, 14, 9, 8, 13, 18, 17, 13, 5, 10, 18, 20, 18, 16, 13, 15, 15, 16,
    8, 9, 10, 11, 16, 15, 13, 12, 9, 8, 10, 10, 12, 10, 10, 8, 10, 13, 18, 15, 7, 5, 6, 16, 16, 13, 12, 11, 15, 16, 14, 15,
    10, 9, 7, 12, 13, 10, 12, 9, 8, 9, 10, 9, 10, 7, 7, 7, 13, 13, 11, 7, 4, 6, 10, 15, 10, 13, 10, 9, 14, 13, 13, 11,
];

/// A number between 0 and 1 for a place, always the same.
fn hash(x: i32, y: i32) -> f32 {
    let mut n = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
    n = (n ^ (n >> 12)).wrapping_mul(0x297A_2D39);
    ((n ^ (n >> 15)) & 0xFFFF) as f32 / 65535.0
}
/// The same, going softly from one whole place to the next.
fn noise(x: f32, y: f32) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let soft = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v) = (soft(x - i), soft(y - j));
    let (i, j) = (i as i32, j as i32);
    let a = hash(i, j) + (hash(i + 1, j) - hash(i, j)) * u;
    let b = hash(i, j + 1) + (hash(i + 1, j + 1) - hash(i, j + 1)) * u;
    a + (b - a) * v
}
/// The ground's brightness at a place of the picture (0 to 1), for one that is `n` points wide.
fn ground(u: f32, v: f32, n: usize) -> f32 {
    let at = |x: i32, y: i32| GROUND[(y.clamp(0, 31) * 32 + x.clamp(0, 31)) as usize] as f32;
    // (Smaller: the mean of what lies in a point. Larger: softly from one to the next.)
    let w = (32.0 / n as f32).max(1.0);
    let (x, y) = (u * 32.0 - 0.5, v * 32.0 - 0.5);
    let near = |d: f32| {
        let t = (d.abs() / w).min(2.0);
        if t < 1.0 { (1.5 * t - 2.5) * t * t + 1.0 } else { ((-0.5 * t + 2.5) * t - 4.0) * t + 2.0 }
    };
    let r = (2.0 * w).ceil() as i32;
    let (mut sum, mut of) = (0.0, 0.0);
    for j in y.floor() as i32 - r..=y.floor() as i32 + r + 1 {
        for i in x.floor() as i32 - r..=x.floor() as i32 + r + 1 {
            let k = near(i as f32 - x) * near(j as f32 - y);
            sum += at(i, j) * k;
            of += k;
        }
    }
    // (Grain of its own where the picture has more points than the ground.)
    let more = (1.0 - 32.0 / n as f32).max(0.0);
    let grain = (noise(u * 90.0, v * 64.0) - 0.5) * 7.0 + (noise(u * 190.0 + 40.0, v * 170.0) - 0.5) * 5.0;
    (sum / of + grain * more).max(2.0)
}

/// How a letter's lines are, in points of the picture.
struct Lines {
    /// How high the letters are, how wide what stands, how thick what lies, how thick the feet are and how far they stand out.
    high: f32,
    stem: f32,
    bar: f32,
    foot: f32,
    out: f32,
    /// The bow between a stem and its feet (0: none, where there is no room for it).
    bow: f32,
}
impl Lines {
    fn of(n: usize) -> Lines {
        let whole = |v: f32| v.round().max(1.0);
        let high = whole(n as f32 * 0.42);
        Lines { high, stem: whole(high * 0.135), bar: whole(high * 0.062), foot: whole(high * 0.042), out: whole(high * 0.105), bow: if n < 48 { 0.0 } else { high * 0.075 } }
    }
    /// How wide each letter is, and what lies between them.
    fn wide(&self) -> ([f32; 3], f32) {
        let arm = |share: f32| self.out + self.stem + (self.high * share).round();
        ([self.stem + 2.0 * self.out, arm(0.40), arm(if self.high < 8.0 { 0.33 } else { 0.45 })], (self.high * 0.115).round().max(1.0))
    }
    /// Whether a place (from the letter's left end and its foot, up is more) is within a letter.
    fn has(&self, letter: usize, x: f32, y: f32) -> bool {
        let Lines { high, stem, bar, foot, out, bow } = *self;
        let (left, right) = (out, out + stem);
        if !(0.0..high).contains(&y) || x < 0.0 {
            return false;
        }
        if (left..right).contains(&x) {
            return true;
        }
        // A foot: thin, with a bow up to the stem.
        let feet = |up: f32, side: f32| up < foot && side < out || bow > 0.0 && side < bow && up < foot + bow && (bow - side).powi(2) + (foot + bow - up).powi(2) > bow * bow;
        let (from_left, from_right) = (left - x, x - right);
        let wide = self.wide().0[letter];
        // An arm: as thick everywhere, its end cut off slanting, `up` and `down` as far.
        let arm = |low: f32, long: f32, up: f32, down: f32| {
            let end = long - x;
            let slant = high * 0.07;
            x >= right && end >= 0.0 && ((low..low + bar).contains(&y) || end < slant && y >= low - down * (1.0 - end / slant) && y < low + bar + up * (1.0 - end / slant))
        };
        let spur = (high * 0.105).max(if high < 12.0 { 0.0 } else { 1.0 });
        match letter {
            0 => [from_left, from_right].iter().any(|s| *s >= 0.0 && (feet(y, *s) || feet(high - y, *s))),
            1 => {
                let middle = (high * 0.50 - bar * 0.5).round();
                from_left >= 0.0 && (feet(y, from_left) || feet(high - y, from_left)) || from_right >= 0.0 && feet(y, from_right) || arm(high - bar, wide, 0.0, spur * 1.15) || arm(middle, wide - (high * 0.11).round(), spur * 0.75, spur * 0.75)
            }
            _ => from_left >= 0.0 && (feet(y, from_left) || feet(high - y, from_left)) || from_right >= 0.0 && feet(high - y, from_right) || arm(0.0, wide, spur * 1.6, 0.0),
        }
    }
}

/// 0xAARRGGBB a point, `n` wide and high.
pub fn picture(n: usize) -> Vec<u32> {
    let f = n as f32;
    let l = Lines::of(n);
    let (wide, gap) = l.wide();
    let left = ((f - wide.iter().sum::<f32>() - 2.0 * gap) * 0.5).round();
    let foot = ((f + l.high) * 0.5).round();
    let begins = [left, left + wide[0] + gap, left + wide[0] + wide[1] + 2.0 * gap];
    // (So many places in a point, each way.)
    const FINE: usize = 6;
    let part = |i: usize| (i as f32 + 0.5) / FINE as f32;
    let round = (f * 0.035).max(0.6);
    let mut out = Vec::with_capacity(n * n);
    for y in 0..n {
        for x in 0..n {
            let (mut letter, mut whole) = (0, 0);
            for i in 0..FINE * FINE {
                let (px, py) = (x as f32 + part(i % FINE), y as f32 + part(i / FINE));
                letter += (0..3).any(|k| l.has(k, px - begins[k], foot - py)) as u32;
                // (Its corners are a little round.)
                let (cx, cy) = ((round - px).max(px - (f - round)).max(0.0), (round - py).max(py - (f - round)).max(0.0));
                whole += (cx * cx + cy * cy <= round * round) as u32;
            }
            let [letter, whole] = [letter, whole].map(|c| c as f32 / (FINE * FINE) as f32);
            let (u, v) = ((x as f32 + 0.5) / f, (y as f32 + 0.5) / f);
            let dark = ground(u, v, n);
            // (White, worn a little where there are points enough to show it.)
            let worn = (noise(u * 120.0, v * 150.0) * 0.09 + noise(u * 31.0 + 9.0, v * 27.0) * 0.05) * ((f - 40.0) / 90.0).clamp(0.0, 1.0);
            let white = 244.0 * (1.0 - worn);
            let grey = dark + (white - dark) * letter;
            let q = |c: f32| (c + 0.5).clamp(0.0, 255.0) as u32;
            // (The ground is a touch blue.)
            out.push(q(whole * 255.0) << 24 | q(grey) << 16 | q(grey) << 8 | q(grey + 1.0 - letter));
        }
    }
    out
}
/// The same as red, green, blue and alpha.
pub fn bytes(n: usize) -> Vec<u8> {
    picture(n).iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]).collect()
}
