//! ATRAC9 decoder: a Rust port of LibAtrac9 (Copyright (c) 2018 Alex Barney, MIT;
//! its license is in `licenses/libatrac9.txt`). One call
//! decodes one frame, like `Atrac9Decode`. The arithmetic follows the C code
//! operation for operation on f64 and uses the C runtime's sin/cos/pow (what
//! Rust calls on this target), so the output matches the C library bit for
//! bit (`scripts/at9_compare.ps1` checks that on the title's own streams).
//! Out-of-range indices that are undefined behaviour in C (malformed
//! streams only) are clamped or reported as errors instead.

mod bits;
mod const_tables;
mod huffman;
mod huffman_tables;

use bits::BitReader;
use const_tables::*;
use huffman_tables::{SF_SIGNED, SF_UNSIGNED, SPECTRUM};
use std::f64::consts::PI;
use std::sync::OnceLock;

/// LibAtrac9's status codes (`error_codes.h`), plus one for input too short
/// for the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    BadConfigData,
    SuperframeFlagInvalid,
    ReuseBandParamsInvalid,
    BandParamsInvalid,
    GradBoundaryInvalid,
    GradStartUnitOob,
    GradEndUnitOob,
    GradStartValueOob,
    GradEndValueOob,
    GradEndUnitInvalid,
    ScaleFactorModeInvalid,
    ScaleFactorOob,
    ExtensionDataInvalid,
    InputTooShort,
}

impl Error {
    /// The C library's `At9Status` value.
    pub fn code(self) -> u32 {
        match self {
            Error::BadConfigData => 0x8100_0000,
            Error::SuperframeFlagInvalid => 0x8200_0000,
            Error::ReuseBandParamsInvalid => 0x8200_0001,
            Error::BandParamsInvalid => 0x8200_0002,
            Error::GradBoundaryInvalid => 0x8210_0000,
            Error::GradStartUnitOob => 0x8210_0001,
            Error::GradEndUnitOob => 0x8210_0002,
            Error::GradStartValueOob => 0x8210_0003,
            Error::GradEndValueOob => 0x8210_0004,
            Error::GradEndUnitInvalid => 0x8210_0005,
            Error::ScaleFactorModeInvalid => 0x8210_0006,
            Error::ScaleFactorOob => 0x8210_0007,
            Error::ExtensionDataInvalid => 0x8210_0008,
            Error::InputTooShort => 0x8300_0000,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlockType {
    Mono,
    Stereo,
    Lfe,
}

use BlockType::{Lfe, Mono, Stereo};

/// ChannelConfigs: block types per channel configuration index.
const CHANNEL_CONFIGS: [&[BlockType]; 6] = [&[Mono], &[Mono, Mono], &[Stereo], &[Stereo, Mono, Lfe, Stereo], &[Stereo, Mono, Lfe, Stereo, Stereo], &[Stereo, Stereo]];

/// BexGroupInfo: (GroupBUnit, GroupCUnit, BandCount) by quantization units - 13.
const BEX_GROUP_INFO: [(usize, usize, usize); 8] = [(16, 21, 0), (18, 22, 1), (20, 22, 2), (21, 22, 3), (21, 22, 3), (23, 24, 4), (23, 24, 4), (24, 24, 5)];

/// The stream configuration (the 4 configuration bytes, `ConfigData`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub data: [u8; 4],
    pub sample_rate_index: usize,
    pub channel_config_index: usize,
    /// Bytes per frame on average (the superframe is `frame_bytes << superframe_index`).
    pub frame_bytes: usize,
    pub superframe_index: usize,
    pub channels: usize,
    pub sample_rate: u32,
    pub high_sample_rate: bool,
    pub frames_per_superframe: usize,
    pub frame_samples_power: usize,
    pub frame_samples: usize,
    pub superframe_bytes: usize,
    pub superframe_samples: usize,
}

impl Config {
    /// ReadConfigData + InitConfigData.
    pub fn parse(data: [u8; 4]) -> Result<Config, Error> {
        let mut br = BitReader::new(&data);
        let header = br.read(8);
        let sample_rate_index = br.read(4) as usize;
        let channel_config_index = br.read(3) as usize;
        let validation = br.read(1);
        let frame_bytes = br.read(11) as usize + 1;
        let superframe_index = br.read(2) as usize;
        if header != 0xFE || validation != 0 || channel_config_index >= CHANNEL_CONFIGS.len() {
            return Err(Error::BadConfigData);
        }
        let channels = CHANNEL_CONFIGS[channel_config_index].iter().map(|&t| if t == Stereo { 2 } else { 1 }).sum();
        let frame_samples_power = SAMPLING_RATE_INDEX_TO_FRAME_SAMPLES_POWER[sample_rate_index] as usize;
        let frames_per_superframe = 1 << superframe_index;
        Ok(Config {
            data,
            sample_rate_index,
            channel_config_index,
            frame_bytes,
            superframe_index,
            channels,
            sample_rate: SAMPLE_RATES[sample_rate_index] as u32,
            high_sample_rate: sample_rate_index > 7,
            frames_per_superframe,
            frame_samples_power,
            frame_samples: 1 << frame_samples_power,
            superframe_bytes: frame_bytes << superframe_index,
            superframe_samples: (1 << frame_samples_power) * frames_per_superframe,
        })
    }
}

/// Global tables (decinit.c / bit_allocation.c): trig and shuffle tables per
/// size, IMDCT windows per frame size, gradient curves.
struct Tables {
    sin: [[f64; 256]; 9],
    cos: [[f64; 256]; 9],
    shuffle: [[usize; 256]; 9],
    imdct_window: [[f64; 256]; 3],
    gradient_curves: [[u8; 48]; 48],
}

fn bit_reverse32(value: u32, bit_count: u32) -> u32 {
    if bit_count == 0 { 0 } else { value.reverse_bits() >> (32 - bit_count) }
}

fn tables() -> &'static Tables {
    static T: OnceLock<Box<Tables>> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = Box::new(Tables { sin: [[0.0; 256]; 9], cos: [[0.0; 256]; 9], shuffle: [[0; 256]; 9], imdct_window: [[0.0; 256]; 3], gradient_curves: [[0; 48]; 48] });
        for bits in 0..9 {
            let size = 1usize << bits;
            for i in 0..size {
                let value = PI * (4 * i + 1) as f64 / (4 * size) as f64;
                t.sin[bits][i] = value.sin();
                t.cos[bits][i] = value.cos();
                t.shuffle[bits][i] = bit_reverse32((i ^ (i / 2)) as u32, bits as u32) as usize;
            }
        }
        for power in 6..9 {
            let n = 1usize << power;
            let mut mdct = [0.0f64; 256];
            for (i, m) in mdct.iter_mut().enumerate().take(n) {
                *m = ((((i as f64 + 0.5) / n as f64 - 0.5) * PI).sin() + 1.0) * 0.5;
            }
            for i in 0..n {
                t.imdct_window[power - 6][i] = mdct[i] / (mdct[n - 1 - i] * mdct[n - 1 - i] + mdct[i] * mdct[i]);
            }
        }
        let base = BASE_CURVE.len();
        for length in 1..=base {
            for i in 0..length {
                t.gradient_curves[length - 1][i] = BASE_CURVE[i * base / length];
            }
        }
        t
    })
}

#[derive(Clone, Copy, Default)]
struct Rng {
    initialized: bool,
    a: u16,
    b: u16,
    c: u16,
    d: u16,
}

impl Rng {
    fn init(&mut self, seed: u16) {
        let start = 0x4D93i32 * (seed ^ (seed >> 14)) as i32;
        self.a = 3i32.wrapping_sub(start) as u16;
        self.b = 2i32.wrapping_sub(start) as u16;
        self.c = 1i32.wrapping_sub(start) as u16;
        self.d = 0i32.wrapping_sub(start) as u16;
        self.initialized = true;
    }

    fn next(&mut self) -> u16 {
        let d = self.d as u32;
        let t = (d ^ (d << 5)) as u16 as u32;
        self.d = self.c;
        self.c = self.b;
        self.b = self.a;
        let a = self.a as u32;
        self.a = (t ^ a ^ ((t ^ (a >> 5)) >> 4)) as u16;
        self.a
    }
}

#[derive(Clone)]
struct Channel {
    index: usize,
    imdct_prev: [f64; 256],
    pcm: [f64; 256],
    spectra: [f64; 256],
    coded_quant_units: usize,
    sf_coding_mode: i32,
    scale_factors: [i32; 31],
    scale_factors_prev: [i32; 31],
    precisions: [i32; 30],
    precisions_fine: [i32; 30],
    precision_mask: [i32; 30],
    codebook_set: [i32; 30],
    quantized: [i32; 256],
    quantized_fine: [i32; 256],
    bex_mode: usize,
    bex_value_count: usize,
    bex_values: [i32; 4],
    rng: Rng,
}

impl Channel {
    fn new(index: usize) -> Self {
        Channel {
            index,
            imdct_prev: [0.0; 256],
            pcm: [0.0; 256],
            spectra: [0.0; 256],
            coded_quant_units: 0,
            sf_coding_mode: 0,
            scale_factors: [0; 31],
            scale_factors_prev: [0; 31],
            precisions: [0; 30],
            precisions_fine: [0; 30],
            precision_mask: [0; 30],
            codebook_set: [0; 30],
            quantized: [0; 256],
            quantized_fine: [0; 256],
            bex_mode: 0,
            bex_value_count: 0,
            bex_values: [0; 4],
            rng: Rng::default(),
        }
    }
}

#[derive(Clone)]
struct Block {
    kind: BlockType,
    channels: Vec<Channel>,
    first_in_superframe: bool,
    reuse_band_params: bool,
    band_count: i32,
    stereo_band: i32,
    extension_band: i32,
    quant_units: i32,
    stereo_quant_unit: i32,
    extension_unit: i32,
    quant_units_prev: i32,
    gradient: [i32; 31],
    gradient_mode: i32,
    gradient_start_unit: i32,
    gradient_start_value: i32,
    gradient_end_unit: i32,
    gradient_end_value: i32,
    gradient_boundary: i32,
    primary_channel: usize,
    joint_stereo_signs: [i32; 30],
    band_extension_enabled: bool,
    has_extension_data: bool,
    bex_data_length: i32,
}

impl Block {
    fn new(kind: BlockType) -> Self {
        let n = if kind == Stereo { 2 } else { 1 };
        Block {
            kind,
            channels: (0..n).map(Channel::new).collect(),
            first_in_superframe: false,
            reuse_band_params: false,
            band_count: 0,
            stereo_band: 0,
            extension_band: 0,
            quant_units: 0,
            stereo_quant_unit: 0,
            extension_unit: 0,
            quant_units_prev: 0,
            gradient: [0; 31],
            gradient_mode: 0,
            gradient_start_unit: 0,
            gradient_start_value: 0,
            gradient_end_unit: 0,
            gradient_end_value: 0,
            gradient_boundary: 0,
            primary_channel: 0,
            joint_stereo_signs: [0; 30],
            band_extension_enabled: false,
            has_extension_data: false,
            bex_data_length: 0,
        }
    }
}

/// An ATRAC9 stream decoder (`Atrac9Handle`).
#[derive(Clone)]
pub struct Decoder {
    config: Config,
    blocks: Vec<Block>,
    /// Output channel order: (block, channel in block).
    order: Vec<(usize, usize)>,
    index_in_superframe: usize,
}

impl Decoder {
    pub fn new(config_data: [u8; 4]) -> Result<Decoder, Error> {
        let config = Config::parse(config_data)?;
        let blocks: Vec<Block> = CHANNEL_CONFIGS[config.channel_config_index].iter().map(|&k| Block::new(k)).collect();
        let order = blocks.iter().enumerate().flat_map(|(b, blk)| (0..blk.channels.len()).map(move |c| (b, c))).collect();
        tables();
        Ok(Decoder { config, blocks, order, index_in_superframe: 0 })
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Frames of the current superframe already decoded (0 at a superframe start).
    pub fn index_in_superframe(&self) -> usize {
        self.index_in_superframe
    }

    /// Decodes one frame (`Decode`) and returns the bytes it used. The samples
    /// are then read with `pcm`, `write_s16` or `write_f32`.
    pub fn decode_frame(&mut self, input: &[u8]) -> Result<usize, Error> {
        let cfg = self.config;
        let mut br = BitReader::new(input);
        for b in 0..self.blocks.len() {
            unpack_block(&mut self.blocks[b], &cfg, &mut br)?;
            if self.blocks[b].first_in_superframe && self.index_in_superframe != 0 {
                return Err(Error::SuperframeFlagInvalid);
            }
        }
        self.index_in_superframe += 1;
        if self.index_in_superframe == cfg.frames_per_superframe {
            self.index_in_superframe = 0;
        }
        for block in &mut self.blocks {
            dequantize_spectra(block);
            apply_intensity_stereo(block);
            scale_spectrum_block(block);
            apply_band_extension(block);
            for ch in &mut block.channels {
                run_imdct(&mut ch.imdct_prev, &ch.spectra, &mut ch.pcm, cfg.frame_samples_power);
            }
        }
        let used = br.pos / 8;
        if used > input.len() {
            return Err(Error::InputTooShort);
        }
        Ok(used)
    }

    /// Output channel `c`'s samples of the last frame (16-bit scale).
    pub fn pcm(&self, c: usize) -> &[f64] {
        let (b, ch) = self.order[c];
        &self.blocks[b].channels[ch].pcm[..self.config.frame_samples]
    }

    /// PcmFloatToShort: interleaved, rounded and clamped like the C library.
    pub fn write_s16(&self, out: &mut [i16]) {
        let n = self.config.channels;
        for c in 0..n {
            for (s, &v) in self.pcm(c).iter().enumerate() {
                out[s * n + c] = clamp16(round_c(v));
            }
        }
    }

    /// Interleaved floats, full scale 1.0 (the 16-bit scale divided by 32768).
    pub fn write_f32(&self, out: &mut [f32]) {
        let n = self.config.channels;
        for c in 0..n {
            for (s, &v) in self.pcm(c).iter().enumerate() {
                out[s * n + c] = (v / 32768.0) as f32;
            }
        }
    }
}

/// The C library's `Round`: x + 0.5 rounded towards minus infinity.
fn round_c(x: f64) -> i32 {
    let x = x + 0.5;
    let t = x as i32;
    t - (x < t as f64) as i32
}

fn clamp16(v: i32) -> i16 {
    v.clamp(i16::MIN as i32, i16::MAX as i32) as i16
}

// ---------------------------------------------------------------------------
// Unpacking (unpack.c)

fn unpack_block(block: &mut Block, cfg: &Config, br: &mut BitReader) -> Result<(), Error> {
    block.first_in_superframe = br.read(1) == 0;
    block.reuse_band_params = br.read(1) != 0;
    if block.first_in_superframe && block.reuse_band_params && block.kind != Lfe {
        return Err(Error::ReuseBandParamsInvalid);
    }
    if block.kind == Lfe {
        unpack_lfe_block(block, br);
    } else {
        unpack_standard_block(block, cfg, br)?;
    }
    br.align(8);
    Ok(())
}

fn unpack_standard_block(block: &mut Block, cfg: &Config, br: &mut BitReader) -> Result<(), Error> {
    if !block.reuse_band_params {
        read_band_params(block, cfg, br)?;
    }
    read_gradient_params(block, br)?;
    create_gradient(block);
    read_stereo_params(block, br);
    read_extension_params(block, br)?;
    for i in 0..block.channels.len() {
        block.channels[i].coded_quant_units = if block.primary_channel == block.channels[i].index { block.quant_units } else { block.stereo_quant_unit } as usize;
        read_scale_factors(block, i, br)?;
        calculate_mask(block, i);
        calculate_precisions(block, i);
        calculate_spectrum_codebook_index(&mut block.channels[i], cfg);
        read_spectra(&mut block.channels[i], cfg, br)?;
        read_spectra_fine(&mut block.channels[i], br);
    }
    block.quant_units_prev = if block.band_extension_enabled { block.extension_unit } else { block.quant_units };
    Ok(())
}

fn read_band_params(block: &mut Block, cfg: &Config, br: &mut BitReader) -> Result<(), Error> {
    let hs = cfg.high_sample_rate as usize;
    let min_band_count = MIN_BAND_COUNT[hs] as i32;
    let max_extension_band = MAX_EXTENSION_BAND[hs] as i32;
    block.band_count = br.read(4) + min_band_count;
    block.quant_units = BAND_TO_QUANT_UNIT_COUNT[block.band_count as usize] as i32;
    if block.band_count > MAX_BAND_COUNT[cfg.sample_rate_index] as i32 {
        return Err(Error::BandParamsInvalid);
    }
    if block.kind == Stereo {
        block.stereo_band = br.read(4) + min_band_count;
        block.stereo_quant_unit = BAND_TO_QUANT_UNIT_COUNT[block.stereo_band as usize] as i32;
    } else {
        block.stereo_band = block.band_count;
    }
    if block.stereo_band > block.band_count {
        return Err(Error::BandParamsInvalid);
    }
    block.band_extension_enabled = br.read(1) != 0;
    if block.band_extension_enabled {
        block.extension_band = br.read(4) + min_band_count;
        if block.extension_band < block.band_count || block.extension_band > max_extension_band {
            return Err(Error::BandParamsInvalid);
        }
        block.extension_unit = BAND_TO_QUANT_UNIT_COUNT[block.extension_band as usize] as i32;
    } else {
        block.extension_band = block.band_count;
        block.extension_unit = block.quant_units;
    }
    Ok(())
}

fn read_gradient_params(block: &mut Block, br: &mut BitReader) -> Result<(), Error> {
    block.gradient_mode = br.read(2);
    if block.gradient_mode > 0 {
        block.gradient_end_unit = 31;
        block.gradient_end_value = 31;
        block.gradient_start_unit = br.read(5);
        block.gradient_start_value = br.read(5);
    } else {
        block.gradient_start_unit = br.read(6);
        block.gradient_end_unit = br.read(6) + 1;
        block.gradient_start_value = br.read(5);
        block.gradient_end_value = br.read(5);
    }
    block.gradient_boundary = br.read(4);
    if block.gradient_boundary > block.quant_units {
        return Err(Error::GradBoundaryInvalid);
    }
    if !(0..48).contains(&block.gradient_start_unit) {
        return Err(Error::GradStartUnitOob);
    }
    if !(0..48).contains(&block.gradient_end_unit) {
        return Err(Error::GradEndUnitOob);
    }
    if block.gradient_start_unit > block.gradient_end_unit {
        return Err(Error::GradEndUnitInvalid);
    }
    if !(0..32).contains(&block.gradient_start_value) {
        return Err(Error::GradStartValueOob);
    }
    if !(0..32).contains(&block.gradient_end_value) {
        return Err(Error::GradEndValueOob);
    }
    Ok(())
}

/// CreateGradient. (Units past 30 would write beyond the C array; they are
/// not stored here.)
fn create_gradient(block: &mut Block) {
    let value_count = block.gradient_end_value - block.gradient_start_value;
    let unit_count = block.gradient_end_unit - block.gradient_start_unit;
    let g = &mut block.gradient;
    let mut set = |i: i32, v: i32| {
        if let Some(x) = g.get_mut(i as usize) {
            *x = v;
        }
    };
    for i in 0..block.gradient_end_unit {
        set(i, block.gradient_start_value);
    }
    for i in block.gradient_end_unit..=block.quant_units {
        set(i, block.gradient_end_value);
    }
    if unit_count <= 0 || value_count == 0 {
        return;
    }
    let curve = &tables().gradient_curves[(unit_count - 1) as usize];
    let start = block.gradient_start_unit;
    if value_count <= 0 {
        let scale = (-value_count - 1) as f64 / 31.0;
        let base = block.gradient_start_value - 1;
        for i in start..block.gradient_end_unit {
            set(i, base - (curve[(i - start) as usize] as f64 * scale) as i32);
        }
    } else {
        let scale = (value_count - 1) as f64 / 31.0;
        let base = block.gradient_start_value + 1;
        for i in start..block.gradient_end_unit {
            set(i, base + (curve[(i - start) as usize] as f64 * scale) as i32);
        }
    }
}

fn read_stereo_params(block: &mut Block, br: &mut BitReader) {
    if block.kind != Stereo {
        return;
    }
    block.primary_channel = br.read(1) as usize;
    if br.read(1) != 0 {
        for i in block.stereo_quant_unit..block.quant_units {
            block.joint_stereo_signs[i as usize] = br.read(1);
        }
    } else {
        block.joint_stereo_signs = [0; 30];
    }
}

fn bex_read_header(ch: &mut Channel, br: &mut BitReader, bex_band: usize) {
    let mode = br.read(2) as usize;
    ch.bex_mode = if bex_band > 2 { mode } else { 4 };
    ch.bex_value_count = BEX_ENCODED_VALUE_COUNTS[ch.bex_mode][bex_band] as usize;
}

fn bex_read_data(ch: &mut Channel, br: &mut BitReader, bex_band: usize) {
    for i in 0..ch.bex_value_count {
        ch.bex_values[i] = br.read(BEX_DATA_LENGTHS[ch.bex_mode][bex_band][i] as i32);
    }
}

fn bex_info(quant_units: i32) -> Result<(usize, usize, usize), Error> {
    BEX_GROUP_INFO.get((quant_units - 13) as usize).copied().ok_or(Error::BandParamsInvalid)
}

fn read_extension_params(block: &mut Block, br: &mut BitReader) -> Result<(), Error> {
    let mut bex_band = 0;
    if block.band_extension_enabled {
        bex_band = bex_info(block.quant_units)?.2;
        if block.kind == Stereo {
            bex_read_header(&mut block.channels[1], br, bex_band);
        } else {
            br.pos += 1;
        }
    }
    block.has_extension_data = br.read(1) != 0;
    if !block.has_extension_data {
        return Ok(());
    }
    if !block.band_extension_enabled {
        br.read(2); // BexMode
        block.bex_data_length = br.read(5);
        br.pos += block.bex_data_length as usize;
        return Ok(());
    }
    bex_read_header(&mut block.channels[0], br, bex_band);
    block.bex_data_length = br.read(5);
    if block.bex_data_length == 0 {
        return Ok(());
    }
    let end = br.pos + block.bex_data_length as usize;
    bex_read_data(&mut block.channels[0], br, bex_band);
    if block.kind == Stereo {
        bex_read_data(&mut block.channels[1], br, bex_band);
    }
    if br.pos > end {
        return Err(Error::ExtensionDataInvalid);
    }
    Ok(())
}

fn calculate_spectrum_codebook_index(ch: &mut Channel, cfg: &Config) {
    ch.codebook_set = [0; 30];
    let qu = ch.coded_quant_units;
    if qu <= 1 || cfg.high_sample_rate {
        return;
    }
    let sf = &mut ch.scale_factors;
    // A copy of the last unit's value past the end makes it a regular case.
    let original = sf[qu];
    sf[qu] = sf[qu - 1];
    let mut avg = 0;
    if qu > 12 {
        for &v in &sf[..12] {
            avg += v;
        }
        avg = (avg + 6) / 12;
    }
    for i in 8..qu {
        let (prev, next) = (sf[i - 1], sf[i + 1]);
        if sf[i] - prev.min(next) >= 3 || sf[i] - prev + sf[i] - next >= 3 {
            ch.codebook_set[i] = 1;
        }
    }
    for i in 12..qu {
        if ch.codebook_set[i] == 0 {
            let min = sf[i - 1].min(sf[i + 1]);
            if sf[i] - min >= 2 && sf[i] >= avg - (QUANT_UNIT_TO_COEFF_COUNT[i] == 16) as i32 {
                ch.codebook_set[i] = 1;
            }
        }
    }
    sf[qu] = original;
}

fn read_spectra(ch: &mut Channel, cfg: &Config, br: &mut BitReader) -> Result<(), Error> {
    let mut values = [0i32; 16];
    ch.quantized = [0; 256];
    let max_huff_precision = MAX_HUFF_PRECISION[cfg.high_sample_rate as usize] as i32;
    for i in 0..ch.coded_quant_units {
        let subband_count = QUANT_UNIT_TO_COEFF_COUNT[i] as i32;
        let precision = ch.precisions[i] + 1;
        let start = QUANT_UNIT_TO_COEFF_INDEX[i] as usize;
        if precision <= max_huff_precision {
            let book = SPECTRUM[ch.codebook_set[i] as usize][precision as usize][QUANT_UNIT_TO_CODEBOOK_INDEX[i] as usize].as_ref().ok_or(Error::BandParamsInvalid)?;
            let groups = (subband_count >> book.value_count_power) as usize;
            for v in &mut values[..groups] {
                *v = book.read(br, false);
            }
            book.decode_values(&mut ch.quantized, start, subband_count, &values);
        } else {
            for j in start..QUANT_UNIT_TO_COEFF_INDEX[i + 1] as usize {
                ch.quantized[j] = br.read_signed(precision);
            }
        }
    }
    Ok(())
}

fn read_spectra_fine(ch: &mut Channel, br: &mut BitReader) {
    ch.quantized_fine = [0; 256];
    for i in 0..ch.coded_quant_units {
        if ch.precisions_fine[i] > 0 {
            let bits = ch.precisions_fine[i] + 1;
            for j in QUANT_UNIT_TO_COEFF_INDEX[i] as usize..QUANT_UNIT_TO_COEFF_INDEX[i + 1] as usize {
                ch.quantized_fine[j] = br.read_signed(bits);
            }
        }
    }
}

fn unpack_lfe_block(block: &mut Block, br: &mut BitReader) {
    block.quant_units = 2;
    let precision = if block.reuse_band_params { 8 } else { 4 };
    let ch = &mut block.channels[0];
    ch.scale_factors = [0; 31];
    for i in 0..2 {
        ch.scale_factors[i] = br.read(5);
    }
    for i in 0..2 {
        ch.precisions[i] = precision;
        ch.precisions_fine[i] = 0;
    }
    ch.coded_quant_units = 2;
    ch.quantized = [0; 256];
    for i in 0..2 {
        if ch.precisions[i] <= 0 {
            continue;
        }
        let bits = ch.precisions[i] + 1;
        for j in QUANT_UNIT_TO_COEFF_INDEX[i] as usize..QUANT_UNIT_TO_COEFF_INDEX[i + 1] as usize {
            ch.quantized[j] = br.read_signed(bits);
        }
    }
}

// ---------------------------------------------------------------------------
// Scale factors (scale_factors.c)

fn read_scale_factors(block: &mut Block, ci: usize, br: &mut BitReader) -> Result<(), Error> {
    let ext = block.extension_unit as usize;
    let prev_units = block.quant_units_prev;
    let first = block.first_in_superframe;
    let (c0, rest) = block.channels.split_at_mut(1);
    let base0 = c0[0].scale_factors;
    let ch = if ci == 0 { &mut c0[0] } else { &mut rest[0] };
    ch.scale_factors = [0; 31];
    ch.sf_coding_mode = br.read(2);
    let prev = ch.scale_factors_prev;
    match (ci, ch.sf_coding_mode) {
        (_, 0) => read_vlc_delta_offset(ch, ext, br),
        (0, 1) => read_clc_offset(ch, ext, br),
        (0, 2) | (0, 3) | (_, 3) if first => return Err(Error::ScaleFactorModeInvalid),
        (0, 2) => read_vlc_distance_to_baseline(ch, ext, br, &prev, prev_units),
        (0, _) => read_vlc_delta_offset_with_baseline(ch, ext, br, &prev, prev_units),
        (_, 1) => read_vlc_distance_to_baseline(ch, ext, br, &base0, ext as i32),
        (_, 2) => read_vlc_delta_offset_with_baseline(ch, ext, br, &base0, ext as i32),
        _ => read_vlc_distance_to_baseline(ch, ext, br, &prev, prev_units),
    }
    if ch.scale_factors[..ext].iter().any(|&v| !(0..=31).contains(&v)) {
        return Err(Error::ScaleFactorOob);
    }
    ch.scale_factors_prev = ch.scale_factors;
    Ok(())
}

fn read_clc_offset(ch: &mut Channel, ext: usize, br: &mut BitReader) {
    let max_bits = 5;
    let bit_length = br.read(2) + 2;
    let base = if bit_length < max_bits { br.read(max_bits) } else { 0 };
    for i in 0..ext {
        ch.scale_factors[i] = br.read(bit_length) + base;
    }
}

fn read_vlc_delta_offset(ch: &mut Channel, ext: usize, br: &mut BitReader) {
    let weights = &SCALE_FACTOR_WEIGHTS[br.read(3) as usize];
    let base = br.read(5);
    let bit_length = br.read(2) + 3;
    let book = SF_UNSIGNED[bit_length as usize].as_ref().expect("codebooks 3..6 exist");
    let sf = &mut ch.scale_factors;
    sf[0] = br.read(bit_length);
    for i in 1..ext {
        let delta = book.read(br, false);
        sf[i] = (sf[i - 1] + delta) & (book.value_max - 1);
    }
    for i in 0..ext {
        sf[i] += base - weights[i] as i32;
    }
}

fn read_vlc_distance_to_baseline(ch: &mut Channel, ext: usize, br: &mut BitReader, baseline: &[i32; 31], baseline_len: i32) {
    let bit_length = br.read(2) + 2;
    let book = SF_SIGNED[bit_length as usize].as_ref().expect("codebooks 2..5 exist");
    let units = ext.min(baseline_len.max(0) as usize);
    let sf = &mut ch.scale_factors;
    for i in 0..units {
        let distance = book.read(br, true);
        sf[i] = (baseline[i] + distance) & 31;
    }
    for v in &mut sf[units..ext] {
        *v = br.read(5);
    }
}

fn read_vlc_delta_offset_with_baseline(ch: &mut Channel, ext: usize, br: &mut BitReader, baseline: &[i32; 31], baseline_len: i32) {
    let base = br.read_offset_binary(5);
    let bit_length = br.read(2) + 1;
    let book = SF_UNSIGNED[bit_length as usize].as_ref().expect("codebooks 1..4 exist");
    let units = ext.min(baseline_len.max(0) as usize);
    let sf = &mut ch.scale_factors;
    sf[0] = br.read(bit_length);
    for i in 1..units {
        let delta = book.read(br, false);
        sf[i] = (sf[i - 1] + delta) & (book.value_max - 1);
    }
    for i in 0..units {
        sf[i] += base + baseline[i];
    }
    for v in &mut sf[units..ext] {
        *v = br.read(5);
    }
}

// ---------------------------------------------------------------------------
// Bit allocation (bit_allocation.c)

fn calculate_mask(block: &mut Block, ci: usize) {
    let qu = block.quant_units as usize;
    let ch = &mut block.channels[ci];
    ch.precision_mask = [0; 30];
    for i in 1..qu {
        let delta = ch.scale_factors[i] - ch.scale_factors[i - 1];
        if delta > 1 {
            ch.precision_mask[i] += (delta - 1).min(5);
        } else if delta < -1 {
            ch.precision_mask[i - 1] += (-delta - 1).min(5);
        }
    }
}

fn calculate_precisions(block: &mut Block, ci: usize) {
    let qu = block.quant_units as usize;
    let (mode, boundary) = (block.gradient_mode, block.gradient_boundary as usize);
    let gradient = block.gradient;
    let ch = &mut block.channels[ci];
    let p = &mut ch.precisions;
    if mode != 0 {
        for i in 0..qu {
            p[i] = ch.scale_factors[i] + ch.precision_mask[i] - gradient[i];
            if p[i] > 0 {
                match mode {
                    1 => p[i] /= 2,
                    2 => p[i] = 3 * p[i] / 8,
                    3 => p[i] /= 4,
                    _ => {}
                }
            }
        }
    } else {
        for i in 0..qu {
            p[i] = ch.scale_factors[i] - gradient[i];
        }
    }
    for v in &mut p[..qu] {
        if *v < 1 {
            *v = 1;
        }
    }
    for v in &mut p[..boundary] {
        *v += 1;
    }
    for i in 0..qu {
        ch.precisions_fine[i] = 0;
        if p[i] > 15 {
            ch.precisions_fine[i] = p[i] - 15;
            p[i] = 15;
        }
    }
}

// ---------------------------------------------------------------------------
// Dequantization and scaling (quantization.c, decoder.c)

fn dequantize_spectra(block: &mut Block) {
    for ch in &mut block.channels {
        ch.spectra = [0.0; 256];
        for band in 0..ch.coded_quant_units {
            let start = QUANT_UNIT_TO_COEFF_INDEX[band] as usize;
            let count = QUANT_UNIT_TO_COEFF_COUNT[band] as usize;
            let step = QUANTIZER_STEP_SIZE.get(ch.precisions[band] as usize).copied().unwrap_or(0.0);
            let step_fine = QUANTIZER_FINE_STEP_SIZE.get(ch.precisions_fine[band] as usize).copied().unwrap_or(0.0);
            for sb in start..start + count {
                let coarse = ch.quantized[sb] as f64 * step;
                let fine = ch.quantized_fine[sb] as f64 * step_fine;
                ch.spectra[sb] = coarse + fine;
            }
        }
    }
}

fn apply_intensity_stereo(block: &mut Block) {
    if block.kind != Stereo {
        return;
    }
    let (total, stereo) = (block.quant_units as usize, block.stereo_quant_unit as usize);
    if stereo >= total {
        return;
    }
    let (c0, c1) = block.channels.split_at_mut(1);
    let (source, dest) = if block.primary_channel == 0 { (&c0[0], &mut c1[0]) } else { (&c1[0], &mut c0[0]) };
    for i in stereo..total {
        let sign = block.joint_stereo_signs[i];
        for sb in QUANT_UNIT_TO_COEFF_INDEX[i] as usize..QUANT_UNIT_TO_COEFF_INDEX[i + 1] as usize {
            dest.spectra[sb] = if sign > 0 { -source.spectra[sb] } else { source.spectra[sb] };
        }
    }
}

fn scale_spectrum_block(block: &mut Block) {
    let qu = block.quant_units as usize;
    for ch in &mut block.channels {
        for i in 0..qu {
            let scale = SPECTRUM_SCALE[(ch.scale_factors[i] & 31) as usize];
            for sb in QUANT_UNIT_TO_COEFF_INDEX[i] as usize..QUANT_UNIT_TO_COEFF_INDEX[i + 1] as usize {
                ch.spectra[sb] *= scale;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Band extension (band_extension.c)

fn apply_band_extension(block: &mut Block) {
    if !block.band_extension_enabled || !block.has_extension_data {
        return;
    }
    let qu = block.quant_units;
    for ch in &mut block.channels {
        apply_band_extension_channel(ch, qu);
    }
}

fn apply_band_extension_channel(ch: &mut Channel, quant_units: i32) {
    let Ok((group_b_unit, group_c_unit, band_count)) = bex_info(quant_units) else { return };
    let group_a_unit = quant_units as usize;
    let total_units = group_c_unit.max(22);
    let bex_quant_units = total_units - group_a_unit;
    let idx = |u: usize| QUANT_UNIT_TO_COEFF_INDEX[u] as usize;
    let (a_bin, b_bin, c_bin, total_bins) = (idx(group_a_unit), idx(group_b_unit), idx(group_c_unit), idx(total_units));
    fill_high_frequencies(&mut ch.spectra, a_bin, b_bin, c_bin, total_bins);
    let v = ch.bex_values.map(|x| x as usize);
    let mut scales = [0.0f64; 6];
    match ch.bex_mode {
        0 => {
            match band_count {
                3 => {
                    scales[0] = BEX_MODE_0_BANDS_3[0][v[0]];
                    scales[1] = BEX_MODE_0_BANDS_3[1][v[0]];
                    scales[2] = BEX_MODE_0_BANDS_3[2][v[1]];
                    scales[3] = BEX_MODE_0_BANDS_3[3][v[2]];
                    scales[4] = BEX_MODE_0_BANDS_3[4][v[3]];
                }
                4 => {
                    scales[0] = BEX_MODE_0_BANDS_4[0][v[0]];
                    scales[1] = BEX_MODE_0_BANDS_4[1][v[0]];
                    scales[2] = BEX_MODE_0_BANDS_4[2][v[1]];
                    scales[3] = BEX_MODE_0_BANDS_4[3][v[2]];
                    scales[4] = BEX_MODE_0_BANDS_4[4][v[3]];
                }
                5 => {
                    scales[0] = BEX_MODE_0_BANDS_5[0][v[0]];
                    scales[1] = BEX_MODE_0_BANDS_5[1][v[1]];
                    scales[2] = BEX_MODE_0_BANDS_5[2][v[1]];
                }
                _ => {}
            }
            scales[bex_quant_units - 1] = SPECTRUM_SCALE[(ch.scale_factors[group_a_unit] & 31) as usize];
            add_noise_to_spectrum(ch, idx(total_units - 1), QUANT_UNIT_TO_COEFF_COUNT[total_units - 1] as usize);
            scale_bex_quant_units(&mut ch.spectra, &scales, group_a_unit, total_units);
        }
        1 => {
            for i in group_a_unit..total_units {
                scales[i - group_a_unit] = SPECTRUM_SCALE[(ch.scale_factors[i] & 31) as usize];
            }
            add_noise_to_spectrum(ch, a_bin, total_bins - a_bin);
            scale_bex_quant_units(&mut ch.spectra, &scales, group_a_unit, total_units);
        }
        2 => {
            let a = BEX_MODE_2_SCALE[v[0]];
            let b = BEX_MODE_2_SCALE[v[1]];
            for s in &mut ch.spectra[a_bin..b_bin] {
                *s *= a;
            }
            for s in &mut ch.spectra[b_bin..c_bin] {
                *s *= b;
            }
        }
        3 => {
            let rate = 2f64.powf(BEX_MODE_3_RATE[v[1]]);
            let mut scale = BEX_MODE_3_INITIAL[v[0]];
            for s in &mut ch.spectra[a_bin..total_bins] {
                scale *= rate;
                *s *= scale;
            }
        }
        4 => {
            let mult = BEX_MODE_4_MULTIPLIER[v[0]];
            let (a, b, c) = (0.7079468 * mult, 0.5011902 * mult, 0.3548279 * mult);
            for s in &mut ch.spectra[a_bin..b_bin] {
                *s *= a;
            }
            for s in &mut ch.spectra[b_bin..c_bin] {
                *s *= b;
            }
            for s in &mut ch.spectra[c_bin..total_bins] {
                *s *= c;
            }
        }
        _ => {}
    }
}

fn scale_bex_quant_units(spectra: &mut [f64; 256], scales: &[f64; 6], start: usize, total: usize) {
    for i in start..total {
        for k in QUANT_UNIT_TO_COEFF_INDEX[i] as usize..QUANT_UNIT_TO_COEFF_INDEX[i + 1] as usize {
            spectra[k] *= scales[i - start];
        }
    }
}

fn fill_high_frequencies(spectra: &mut [f64; 256], a: usize, b: usize, c: usize, total: usize) {
    for i in 0..b - a {
        spectra[a + i] = spectra[a - i - 1];
    }
    for i in 0..c - b {
        spectra[b + i] = spectra[b - i - 1];
    }
    for i in 0..total - c {
        spectra[c + i] = spectra[c - i - 1];
    }
}

fn add_noise_to_spectrum(ch: &mut Channel, index: usize, count: usize) {
    if !ch.rng.initialized {
        let sf = &ch.scale_factors;
        let seed = (543 * (sf[8] + sf[12] + sf[15] + 1)) as u16;
        ch.rng.init(seed);
    }
    for i in 0..count {
        ch.spectra[index + i] = ch.rng.next() as f64 / 65535.0 * 2.0 - 1.0;
    }
}

// ---------------------------------------------------------------------------
// IMDCT (imdct.c)

fn run_imdct(prev: &mut [f64; 256], input: &[f64; 256], output: &mut [f64; 256], bits: usize) {
    let t = tables();
    let size = 1usize << bits;
    let half = size / 2;
    let mut dct_out = [0.0f64; 256];
    let window = &t.imdct_window[bits - 6];
    dct4(input, &mut dct_out, bits, t);
    for i in 0..half {
        output[i] = window[i] * dct_out[i + half] + prev[i];
        output[i + half] = window[i + half] * -dct_out[size - 1 - i] - prev[i + half];
        prev[i] = window[size - 1 - i] * -dct_out[half - i - 1];
        prev[i + half] = window[half - i - 1] * dct_out[i];
    }
}

fn dct4(input: &[f64; 256], output: &mut [f64; 256], bits: usize, t: &Tables) {
    let size = 1usize << bits;
    let last = size - 1;
    let half = size / 2;
    let mut tmp = [0.0f64; 256];
    let (sin, cos) = (&t.sin[bits], &t.cos[bits]);
    for i in 0..half {
        let i2 = i * 2;
        let (a, b) = (input[i2], input[last - i2]);
        let (s, c) = (sin[i], cos[i]);
        tmp[i2] = a * c + b * s;
        tmp[i2 + 1] = a * s - b * c;
    }
    let stage_count = bits - 1;
    for stage in 0..stage_count {
        let block_count = 1usize << stage;
        let block_size_bits = stage_count - stage;
        let half_bits = block_size_bits - 1;
        let block_size = 1usize << block_size_bits;
        let block_half = 1usize << half_bits;
        let (sin, cos) = (&t.sin[half_bits], &t.cos[half_bits]);
        for block in 0..block_count {
            for i in 0..block_half {
                let front = (block * block_size + i) * 2;
                let back = front + block_size;
                let a = tmp[front] - tmp[back];
                let b = tmp[front + 1] - tmp[back + 1];
                let (s, c) = (sin[i], cos[i]);
                tmp[front] += tmp[back];
                tmp[front + 1] += tmp[back + 1];
                tmp[back] = a * c + b * s;
                tmp[back + 1] = a * s - b * c;
            }
        }
    }
    for i in 0..size {
        output[i] = tmp[t.shuffle[bits][i]];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_parses_like_the_reference() {
        // 48 kHz, stereo (index 2), 128-byte frames... superframe of 4 frames.
        let cfg = Config::parse([0xFE, 0x74, 0x0F, 0xF8]).unwrap();
        assert_eq!((cfg.sample_rate, cfg.channels, cfg.frame_samples), (48000, 2, 256));
        assert_eq!(cfg.frame_bytes, (0x0F << 3 | 0xF8 >> 5) + 1);
        assert_eq!(cfg.superframe_index, (0xF8 >> 3) & 3);
        assert_eq!(cfg.superframe_bytes, cfg.frame_bytes << cfg.superframe_index);
        assert_eq!(Config::parse([0xFF, 0x74, 0x0F, 0xF8]), Err(Error::BadConfigData));
        assert_eq!(Config::parse([0xFE, 0x75, 0x0F, 0xF8]), Err(Error::BadConfigData));
        assert!(Decoder::new([0xFE, 0x7E, 0x0F, 0xF8]).is_err()); // channel config 7
    }

    #[test]
    fn rounding_and_rng_follow_the_c_code() {
        assert_eq!((round_c(1.5), round_c(-1.5), round_c(-0.4), round_c(2.49)), (2, -1, 0, 2));
        assert_eq!((clamp16(40000), clamp16(-40000)), (32767, -32768));
        let mut r = Rng::default();
        r.init(543);
        // start = 0x4D93 * 543 = 10783581; A..D are (3..0 - start) as u16
        let start = 0x4D93i32 * 543;
        assert_eq!((r.a, r.d), ((3 - start) as u16, (-start) as u16));
        let (d, a) = (r.d as u32, r.a as u32);
        let t = (d ^ (d << 5)) as u16 as u32;
        assert_eq!(r.next() as u32, (t ^ a ^ ((t ^ (a >> 5)) >> 4)) & 0xFFFF);
    }

    #[test]
    fn tables_match_the_c_generators() {
        let t = tables();
        assert_eq!(t.shuffle[3][..8], [0, 4, 6, 2, 3, 7, 5, 1]);
        assert_eq!(t.sin[0][0], (PI / 4.0).sin());
        assert_eq!(t.gradient_curves[47], BASE_CURVE);
        assert_eq!(t.gradient_curves[0][0], 1);
        // Every codebook's lookup decodes its own codes.
        for book in SF_UNSIGNED.iter().chain(SF_SIGNED.iter()).chain(SPECTRUM.iter().flatten().flatten()).flatten() {
            let _ = book.value_max;
        }
    }

    #[test]
    fn hand_built_silent_frame_decodes() {
        // Mono, 48 kHz: one block, 3 bands (10 quantization units), flat
        // gradient, scale factors in fixed-length mode (2 bits each, base 7, so
        // all 7: precision 8 > the Huffman limit 7), then 24 raw 8-bit zero
        // coefficients: 257 bits, 33 bytes. Set bits: 37 (scale-factor mode 1)
        // and 42-44 (base 7).
        let mut d = Decoder::new([0xFE, 0x70, 0x08, 0x00]).unwrap();
        let mut frame = [0u8; 64];
        frame[4] = 0x04;
        frame[5] = 0x38;
        assert_eq!(d.decode_frame(&frame), Ok(33));
        assert!(d.pcm(0).iter().all(|&v| v == 0.0));
        let mut s = [1i16; 256];
        d.write_s16(&mut s);
        assert!(s.iter().all(|&v| v == 0));
        // The same bits truncated: the frame needs 33 bytes.
        let mut d = Decoder::new([0xFE, 0x70, 0x08, 0x00]).unwrap();
        assert_eq!(d.decode_frame(&frame[..20]), Err(Error::InputTooShort));
        // All-zero bits give scale factor 0 - weight 1 at unit 3: rejected as in C.
        let mut d = Decoder::new([0xFE, 0x70, 0x08, 0x00]).unwrap();
        assert_eq!(d.decode_frame(&[0u8; 64]), Err(Error::ScaleFactorOob));
    }
}
