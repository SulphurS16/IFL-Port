//! Pictures of images, for looking at what was drawn: written as PNG files without packing them.

use crate::images::Held;
use gpu::{Access, Buffer, Commands, Gpu, Region};
use parking_lot::{Condvar, Mutex};
use std::path::Path;

/// In a brightness's place: a picture for the screen, which is in HDR10's terms if it has ten bits a colour. It is written as an ordinary display would show
/// it, white at 200 nits.
pub const CODED: f32 = -1.0;

/// An image on its way back to the processor.
pub struct Picture {
    b: Buffer,
    width: u32,
    height: u32,
    format: gpu::Format,
}

fn half(h: u16) -> f32 {
    let (s, e, m) = ((h >> 15) as u32, (h >> 10 & 31) as u32, (h & 1023) as u32);
    let v = match e {
        0 => m as f32 / 16_777_216.0,
        31 => f32::INFINITY,
        _ => f32::from_bits((e + 112) << 23 | m << 13),
    };
    if s != 0 { -v } else { v }
}
fn small(v: u32, bits: u32) -> f32 {
    let (e, m) = (v >> bits & 31, v & ((1 << bits) - 1));
    if e == 0 { m as f32 / (1 << bits) as f32 / 16384.0 } else { f32::from_bits((e + 112) << 23 | m << (23 - bits)) }
}

/// A pixel's numbers (of the formats with halves and of plain bytes).
fn numbers(format: gpu::Format, p: &[u8]) -> Option<[f32; 4]> {
    match format.family().0 {
        9 if format.0 != 11 => Some(std::array::from_fn(|i| half(u16::from_le_bytes([p[i * 2], p[i * 2 + 1]])))),
        27 => Some(std::array::from_fn(|i| p[i] as f32 / 255.0)),
        39 => Some([f32::from_le_bytes([p[0], p[1], p[2], p[3]]), 0.0, 0.0, 0.0]),
        _ => None,
    }
}

/// For development: what one point of its targets held after each draw of a frame (`LookAt` with `*` for the program).
pub struct Picked {
    pub job: u64,
    pub file: std::path::PathBuf,
    b: Buffer,
    /// What was drawn, the target's number and name, its format; 16 bytes of `b` each.
    l: Vec<(String, usize, u32, gpu::Format)>,
}
impl Picked {
    const MOST: usize = 1 << 14;
    pub fn new(g: &'static Gpu, job: u64, file: &Path) -> Option<Picked> {
        Some(Picked { job, file: file.with_extension("txt"), b: g.readback_buffer(16 * Self::MOST as u64).ok()?, l: Vec::new() })
    }
    /// Takes the point of some targets, each with its number; outside of any pass, `what` was drawn just now.
    pub fn take(&mut self, c: &mut Commands, targets: &[(usize, &Held)], (x, y): (u32, u32), what: &str) {
        c.buffers(Access::All, Access::CopyFrom);
        c.barriers();
        for (i, h) in targets {
            let d = h.image.desc;
            if d.width > x && d.height > y && !d.format.is_block() && d.format.bytes() <= 16 && self.l.len() < Self::MOST {
                c.copy_from_image(h.image, &Region { mip: 0, layer: 0, layers: 1, offset: [x as i32, y as i32, 0], size: [1, 1, 1] }, &self.b, 16 * self.l.len() as u64, false);
                self.l.push((what.into(), *i, h.image.desc.width, d.format));
            }
        }
        c.buffers(Access::CopyTo, Access::All);
        c.barriers();
    }
    /// The draws that changed it, once the card is done.
    pub fn text(&self) -> String {
        use std::fmt::Write;
        let (mut out, mut last) = (String::new(), std::collections::HashMap::new());
        for (n, (what, i, width, format)) in self.l.iter().enumerate() {
            // SAFETY: mapped, and the card is done with it.
            let now = unsafe { std::slice::from_raw_parts(self.b.ptr().add(16 * n), format.bytes() as usize) };
            let show = |p: &[u8]| numbers(*format, p).map_or_else(|| format!("{p:02x?}"), |v| format!("{v:.4?}"));
            let was = last.insert((*i, *width, format.0), now);
            if was != Some(now) {
                let _ = writeln!(out, "{what}: target {i} ({width} wide, {}): {} -> {}", format.name(), was.map_or("?".into(), show), show(now));
            }
        }
        out
    }
}

impl Picture {
    /// One that was copied already: its rows one after the other in `b`, which the card is done with.
    pub fn of(b: Buffer, width: u32, height: u32, format: gpu::Format) -> Picture {
        Picture { b, width, height, format }
    }
    /// Asks for the first level and a layer of an image; outside of any pass, all before it waited for.
    pub fn ask(g: &'static Gpu, c: &mut Commands, h: &Held, layer: u32) -> Option<Picture> {
        let d = h.image.desc;
        let format = if h.is_depth() { gpu::Format(41) } else { d.format };
        if format.is_block() || layer >= d.layers.max(d.depth) {
            return None;
        }
        let b = g.readback_buffer(d.width as u64 * d.height as u64 * format.bytes() as u64).ok()?;
        c.buffers(Access::All, Access::CopyFrom);
        c.barriers();
        let (layer, z) = if d.depth > 1 { (0, layer) } else { (layer, 0) };
        c.copy_from_image(h.image, &Region { mip: 0, layer, layers: 1, offset: [0, 0, z as i32], size: [d.width, d.height, 1] }, &b, 0, false);
        c.buffers(Access::CopyTo, Access::All);
        c.barriers();
        Some(Picture { b, width: d.width, height: d.height, format })
    }
    /// What one pixel holds (of the formats with halves and of plain bytes).
    pub fn at(&self, x: u32, y: u32) -> Option<[f32; 4]> {
        let size = self.format.bytes() as usize;
        if x >= self.width || y >= self.height {
            return None;
        }
        // SAFETY: mapped, and the card is done with it.
        numbers(self.format, unsafe { std::slice::from_raw_parts(self.b.ptr().add((y * self.width + x) as usize * size), size) })
    }
    /// The pixels, red to blue; numbers from 0 to 1 as they are (`bright`: what they are multiplied by, or `CODED`).
    pub fn pixels(&self, bright: f32) -> Vec<u8> {
        if bright == CODED && self.format.family().0 == 23 {
            return self.of_hdr();
        }
        let bright = bright.abs();
        let n = (self.width * self.height) as usize;
        let size = self.format.bytes() as usize;
        // SAFETY: mapped, and the card is done with it.
        let all = unsafe { std::slice::from_raw_parts(self.b.ptr(), n * size) };
        let to = |v: f32| (v * bright).clamp(0.0, 1.0).mul_add(255.0, 0.5) as u8;
        let mut out = Vec::with_capacity(n * 3);
        for p in all.chunks_exact(size) {
            let h = |i: usize| u16::from_le_bytes([p[i * 2], p[i * 2 + 1]]);
            let w = |i: usize| u32::from_le_bytes([p[i * 4], p[i * 4 + 1], p[i * 4 + 2], p[i * 4 + 3]]);
            let rgb = match self.format.family().0 {
                27 => [p[0], p[1], p[2]],
                87..=93 => [p[2], p[1], p[0]],
                23 => [to((w(0) & 1023) as f32 / 1023.0), to((w(0) >> 10 & 1023) as f32 / 1023.0), to((w(0) >> 20 & 1023) as f32 / 1023.0)],
                9 if self.format.0 == 11 => [0, 1, 2].map(|i| to(h(i) as f32 / 65535.0)),
                9 => [0, 1, 2].map(|i| to(half(h(i)))),
                26 => [to(small(w(0) & 2047, 6)), to(small(w(0) >> 11 & 2047, 6)), to(small(w(0) >> 22, 5))],
                1 => [0, 1, 2].map(|i| to(f32::from_bits(w(i)))),
                15 => [to(f32::from_bits(w(0))), to(f32::from_bits(w(1))), 0],
                33 if self.format.0 == 35 => [to(h(0) as f32 / 65535.0), to(h(1) as f32 / 65535.0), 0],
                33 => [to(half(h(0))), to(half(h(1))), 0],
                39 => [to(f32::from_bits(w(0))); 3],
                48 => [p[0], p[1], 0],
                53 if self.format.0 == 54 => [to(half(h(0))); 3],
                53 => [to(h(0) as f32 / 65535.0); 3],
                60 => [p[0]; 3],
                _ => [255, 0, 255],
            };
            out.extend(rgb);
        }
        out
    }
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    fn of_hdr(&self) -> Vec<u8> {
        const WHITE: f32 = 200.0;
        // (Its curve, from 1024 steps to nits.)
        let light: Vec<f32> = (0..1024).map(|i| {
            let p = (i as f32 / 1023.0).powf(1.0 / 78.84375);
            10_000.0 * ((p - 0.8359375).max(0.0) / (18.8515625 - 18.6875 * p)).powf(1.0 / 0.159_301_76)
        }).collect();
        let shown: Vec<u8> = (0..4096).map(|i| ((i as f32 / 4095.0).powf(1.0 / 2.2) * 255.0 + 0.5) as u8).collect();
        let n = (self.width * self.height) as usize;
        // SAFETY: mapped, and the card is done with it.
        let all = unsafe { std::slice::from_raw_parts(self.b.ptr() as *const u32, n) };
        let mut out = Vec::with_capacity(n * 3);
        let mut above = [0usize; 1024];
        for w in all {
            let c = [0, 10, 20].map(|s| light[(w >> s & 1023) as usize]);
            above[[0, 10, 20].map(|s| (w >> s & 1023) as usize).into_iter().max().unwrap_or(0)] += 1;
            // (From its wide colours to an ordinary display's.)
            let to = [[1.6605, -0.5876, -0.0728], [-0.1246, 1.1329, -0.0083], [-0.0182, -0.1006, 1.1187]];
            out.extend(to.map(|k: [f32; 3]| shown[((k[0] * c[0] + k[1] * c[1] + k[2] * c[2]) / WHITE).clamp(0.0, 1.0).mul_add(4095.0, 0.5) as usize]));
        }
        let share = |nits: f32| (0..1024).filter(|i| light[*i] > nits).map(|i| above[i]).sum::<usize>() as f64 * 100.0 / n as f64;
        let most = (0..1024).rev().find(|i| above[*i] > 0).map_or(0.0, |i| light[i]);
        gpu::say(0, &format!("a picture in HDR: the brightest point {most:.0} nits; {:.2} % above 100, {:.2} % above 200, {:.3} % above 500, {:.3} % above 1000", share(100.0), share(200.0), share(500.0), share(1000.0)));
        out
    }
    /// Into a PNG file; `shrink` pixels each way become one (their mean), for films.
    pub fn write(&self, to: &Path, bright: f32, shrink: u32) -> std::io::Result<()> {
        // (For numbers that are to be held against others: as they are, behind a line with the size and the format.)
        if to.extension().is_some_and(|e| e == "half") {
            let mut all = format!("{} {} {}\n", self.width, self.height, self.format.0).into_bytes();
            // SAFETY: mapped, as large, and the card is done with it.
            all.extend_from_slice(unsafe { std::slice::from_raw_parts(self.b.ptr(), (self.width * self.height * self.format.bytes()) as usize) });
            return std::fs::write(to, all);
        }
        let all = self.pixels(bright);
        let k = shrink.max(1) as usize;
        if k == 1 {
            return png(to, self.width, self.height, &all);
        }
        let (w, h, row) = (self.width as usize / k, self.height as usize / k, self.width as usize * 3);
        let mut out = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                for c in 0..3 {
                    let s: usize = (0..k).flat_map(|dy| (0..k).map(move |dx| (y * k + dy) * row + (x * k + dx) * 3 + c)).map(|i| all[i] as usize).sum();
                    out.push(((s + k * k / 2) / (k * k)) as u8);
                }
            }
        }
        png(to, w as u32, h as u32, &out)
    }
}

/// A PNG file of 8 bits for each of three channels, its data in plain blocks.
pub fn png(to: &Path, width: u32, height: u32, rgb: &[u8]) -> std::io::Result<()> {
    let table: [u32; 256] = std::array::from_fn(|i| (0..8).fold(i as u32, |c, _| if c & 1 != 0 { 0xEDB8_8320 ^ c >> 1 } else { c >> 1 }));
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut part = |name: &[u8; 4], d: &[u8]| {
        out.extend((d.len() as u32).to_be_bytes());
        let from = out.len();
        out.extend(name);
        out.extend(d);
        let crc = !out[from..].iter().fold(!0u32, |c, b| table[(c as u8 ^ b) as usize] ^ c >> 8);
        out.extend(crc.to_be_bytes());
    };
    part(b"IHDR", &[&width.to_be_bytes()[..], &height.to_be_bytes()[..], &[8, 2, 0, 0, 0]].concat());
    let row = width as usize * 3;
    let raw: Vec<u8> = rgb.chunks_exact(row).flat_map(|r| std::iter::once(0).chain(r.iter().copied())).collect();
    let mut z = vec![0x78, 1];
    let n = raw.chunks(65535).count();
    for (i, b) in raw.chunks(65535).enumerate() {
        z.push((i + 1 == n) as u8);
        z.extend((b.len() as u16).to_le_bytes());
        z.extend((!(b.len() as u16)).to_le_bytes());
        z.extend(b);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for x in raw.chunks(5000) {
        for v in x {
            a += *v as u32;
            b += a;
        }
        (a, b) = (a % 65521, b % 65521);
    }
    z.extend((b << 16 | a).to_be_bytes());
    part(b"IDAT", &z);
    part(b"IEND", &[]);
    std::fs::write(to, out)
}

/// Pictures are put into files by threads of their own, so that what is filmed runs as it would without (`PEOPLE` at a time; those that wait
/// are bytes in memory: with too many of them the caller waits too).
#[derive(Default)]
pub struct Writer {
    waiting: std::sync::Arc<(Mutex<Waiting>, Condvar)>,
}
#[derive(Default)]
struct Waiting {
    pictures: std::collections::VecDeque<(Picture, std::path::PathBuf, f32, u32)>,
    threads: usize,
    at_work: usize,
}
const PEOPLE: usize = 4;
const MOST: usize = 96;
impl Writer {
    pub fn write(&self, p: Picture, file: std::path::PathBuf, bright: f32, shrink: u32) {
        let mut w = self.waiting.0.lock();
        while w.pictures.len() >= MOST {
            self.waiting.1.wait(&mut w);
        }
        w.pictures.push_back((p, file, bright, shrink));
        if w.threads < PEOPLE {
            w.threads += 1;
            let l = self.waiting.clone();
            let _ = std::thread::Builder::new().name("pictures".into()).spawn(move || {
                sys::cores::mine(sys::cores::Side::Away);
                loop {
                    let (p, file, bright, shrink) = {
                        let mut w = l.0.lock();
                        loop {
                            match w.pictures.pop_front() {
                                Some(x) => {
                                    w.at_work += 1;
                                    break x;
                                }
                                None => l.1.wait(&mut w),
                            }
                        }
                    };
                    if let Err(e) = p.write(&file, bright, shrink) {
                        gpu::say(1, &format!("{}: {e}", file.display()));
                    }
                    l.0.lock().at_work -= 1;
                    l.1.notify_all();
                }
            });
        }
        drop(w);
        self.waiting.1.notify_all();
    }
    /// Waits until all are written, so long at most.
    pub fn done(&self, most: std::time::Duration) {
        let until = std::time::Instant::now() + most;
        let mut w = self.waiting.0.lock();
        while w.at_work > 0 || !w.pictures.is_empty() {
            if self.waiting.1.wait_until(&mut w, until).timed_out() {
                return;
            }
        }
    }
}
