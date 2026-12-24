//! The programs' picture: a trail of neon that rises and bursts, on a dark round. Drawn here, nothing in it is the game's.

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

/// 0xAARRGGBB a point, `n` wide and high.
pub fn picture(n: usize) -> Vec<u32> {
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
/// The same as red, green, blue and alpha.
pub fn bytes(n: usize) -> Vec<u8> {
    picture(n).iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]).collect()
}
