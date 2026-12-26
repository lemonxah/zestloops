use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

use crate::md5::Md5;

const BLOCK: usize = 4096;
const ORDERS: usize = 5;
const PARTS: u32 = 6;

#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    held: u64,
    count: u32,
}

impl Bits {
    fn put(&mut self, value: u64, bits: u32) {
        let (mut left, value) = (bits, if bits < 64 { value & ((1 << bits) - 1) } else { value });
        while left > 0 {
            let take = left.min(8 - self.count);
            let part = (value >> (left - take)) & ((1 << take) - 1);
            self.held = (self.held << take) | part;
            self.count += take;
            left -= take;
            if self.count == 8 {
                self.bytes.push(self.held as u8);
                (self.held, self.count) = (0, 0);
            }
        }
    }

    fn signed(&mut self, value: i64, bits: u32) {
        self.put(value as u64, bits);
    }

    fn rice(&mut self, value: i64, k: u32) {
        let folded = ((value << 1) ^ (value >> 63)) as u64;
        let mut zeros = folded >> k;
        while zeros >= 32 {
            self.put(0, 32);
            zeros -= 32;
        }
        self.put(1, zeros as u32 + 1);
        self.put(folded, k);
    }

    fn align(&mut self) {
        if self.count > 0 {
            self.put(0, 8 - self.count);
        }
    }
}

fn crc(bytes: &[u8], polynomial: u16, wide: bool) -> u16 {
    let (top, shift) = if wide { (0x8000u16, 8) } else { (0x80, 0) };
    let step = |sum: u16, byte: &u8| {
        (0..8).fold(sum ^ ((*byte as u16) << shift), |sum, _| if sum & top != 0 { (sum << 1) ^ polynomial } else { sum << 1 })
    };
    let sum = bytes.iter().fold(0, step);
    if wide { sum } else { sum & 0xff }
}

fn residual(samples: &[i64], order: usize) -> Vec<i64> {
    let mut data = samples.to_vec();
    for _ in 0..order {
        for i in (1..data.len()).rev() {
            data[i] -= data[i - 1];
        }
    }
    data.drain(..order.min(data.len()));
    data
}

struct Coded {
    order: usize,
    parts: u32,
    ks: Vec<u32>,
    data: Vec<i64>,
    bits: u64,
}

fn best_k(data: &[i64]) -> (u32, u64) {
    let folded: Vec<u64> = data.iter().map(|v| ((v << 1) ^ (v >> 63)) as u64).collect();
    let sum: u64 = folded.iter().sum();
    let mean = sum / data.len().max(1) as u64;
    let guess = (64 - mean.leading_zeros()).saturating_sub(1).min(30);
    let cost = |k: u32| folded.iter().map(|v| (v >> k) + 1 + k as u64).sum::<u64>();
    let near = guess.saturating_sub(1)..=(guess + 1).min(30);
    near.map(|k| (k, cost(k))).min_by_key(|c| c.1).unwrap_or((0, 0))
}

fn coded(samples: &[i64], order: usize, width: u32) -> Coded {
    let data = residual(samples, order);
    let count = samples.len();
    let split = |parts: u32| {
        let size = count >> parts;
        let mut ks = Vec::new();
        let mut bits = 0;
        let mut from = 0;
        for part in 0..1usize << parts {
            let to = (from + size - if part == 0 { order } else { 0 }).min(data.len());
            let (k, cost) = best_k(&data[from..to]);
            ks.push(k);
            bits += cost + 5;
            from = to;
        }
        (parts, ks, bits)
    };
    let fits = |parts: &u32| count.is_multiple_of(1 << parts) && count >> parts > order;
    let (parts, ks, bits) = (0..=PARTS).filter(fits).map(split).min_by_key(|s| s.2).unwrap_or_else(|| split(0));
    Coded { order, parts, ks, data, bits: bits + order as u64 * width as u64 + 14 }
}

enum Sub {
    Constant(i64),
    Plain,
    Fixed(Coded),
}

fn choose(samples: &[i64], width: u32) -> (Sub, u64) {
    if samples.iter().all(|s| *s == samples[0]) {
        return (Sub::Constant(samples[0]), 8 + width as u64);
    }
    let plain = 8 + samples.len() as u64 * width as u64;
    let orders = (0..ORDERS).filter(|o| *o < samples.len());
    match orders.map(|o| coded(samples, o, width)).min_by_key(|c| c.bits) {
        Some(best) if best.bits < plain => {
            let bits = best.bits;
            (Sub::Fixed(best), bits)
        }
        _ => (Sub::Plain, plain),
    }
}

fn write_sub(out: &mut Bits, sub: &Sub, samples: &[i64], width: u32) {
    match sub {
        Sub::Constant(value) => {
            out.put(0, 8);
            out.signed(*value, width);
        }
        Sub::Plain => {
            out.put(0b10, 8);
            samples.iter().for_each(|s| out.signed(*s, width));
        }
        Sub::Fixed(c) => {
            out.put((0b1000 | c.order as u64) << 1, 8);
            samples[..c.order].iter().for_each(|s| out.signed(*s, width));
            out.put(1, 2);
            out.put(c.parts as u64, 4);
            let size = samples.len() >> c.parts;
            let mut from = 0;
            for (part, k) in c.ks.iter().enumerate() {
                let to = from + size - if part == 0 { c.order } else { 0 };
                out.put(*k as u64, 5);
                c.data[from..to].iter().for_each(|v| out.rice(*v, *k));
                from = to;
            }
        }
    }
}

fn number(out: &mut Bits, value: u64) {
    if value < 0x80 {
        return out.put(value, 8);
    }
    let bytes = (2..=7).find(|n| value < 1 << (5 * n + 1)).unwrap_or(7);
    let lead = (0xffu64 << (8 - bytes)) & 0xff;
    out.put(lead | (value >> (6 * (bytes - 1))), 8);
    (0..bytes - 1).rev().for_each(|i| out.put(0x80 | ((value >> (6 * i)) & 0x3f), 8));
}

fn frame(index: u64, left: &[i64], right: &[i64], width: u32) -> Vec<u8> {
    let middle: Vec<i64> = left.iter().zip(right).map(|(l, r)| (l + r) >> 1).collect();
    let side: Vec<i64> = left.iter().zip(right).map(|(l, r)| l - r).collect();
    let [l, r, m, s] = [(left, width), (right, width), (&middle[..], width), (&side[..], width + 1)].map(|(x, w)| (choose(x, w), x, w));
    let cost = |a: &((Sub, u64), &[i64], u32), b: &((Sub, u64), &[i64], u32)| a.0.1 + b.0.1;
    let ways = [(0b0001, &l, &r), (0b1000, &l, &s), (0b1001, &s, &r), (0b1010, &m, &s)];
    let (code, a, b) = ways.into_iter().min_by_key(|w| cost(w.1, w.2)).unwrap_or(ways[0]);
    let mut out = Bits::default();
    out.put(0xfff8, 16);
    let whole = left.len() == BLOCK;
    out.put(if whole { 0b1100 } else { 0b0111 }, 4);
    out.put(0, 4);
    out.put(code, 4);
    out.put(if width == 16 { 0b100 } else { 0b110 }, 3);
    out.put(0, 1);
    number(&mut out, index);
    if !whole {
        out.put(left.len() as u64 - 1, 16);
    }
    let sum = crc(&out.bytes, 0x07, false);
    out.put(sum as u64, 8);
    for ((sub, _), samples, width) in [a, b] {
        write_sub(&mut out, sub, samples, *width);
    }
    out.align();
    let sum = crc(&out.bytes, 0x8005, true);
    out.put(sum as u64, 16);
    out.bytes
}

pub struct FlacFile {
    file: BufWriter<File>,
    rate: u32,
    width: u32,
    held: [Vec<i64>; 2],
    frames: u64,
    total: u64,
    sizes: (usize, usize),
    sum: Md5,
    noise: u32,
}

impl FlacFile {
    pub fn create(path: &Path, rate: u32, width: u32) -> Result<Self, String> {
        let file = File::create(path).map_err(|e| e.to_string())?;
        let mut new = Self {
            file: BufWriter::new(file),
            rate,
            width,
            held: Default::default(),
            frames: 0,
            total: 0,
            sizes: (usize::MAX, 0),
            sum: Md5::default(),
            noise: 0x2545_f491,
        };
        new.header([0; 16])?;
        Ok(new)
    }

    fn header(&mut self, sum: [u8; 16]) -> Result<(), String> {
        let mut out = Bits::default();
        out.put(0x664c_6143, 32);
        out.put(0x80, 8);
        out.put(34, 24);
        out.put(BLOCK as u64, 16);
        out.put(BLOCK as u64, 16);
        let (small, big) = if self.sizes.1 == 0 { (0, 0) } else { self.sizes };
        out.put(small as u64, 24);
        out.put(big as u64, 24);
        out.put(self.rate as u64, 20);
        out.put(1, 3);
        out.put(self.width as u64 - 1, 5);
        out.put(self.total, 36);
        out.bytes.extend(sum);
        self.file.write_all(&out.bytes).map_err(|e| e.to_string())
    }

    fn random(&mut self) -> f64 {
        self.noise ^= self.noise << 13;
        self.noise ^= self.noise >> 17;
        self.noise ^= self.noise << 5;
        self.noise as f64 / u32::MAX as f64
    }

    pub fn write(&mut self, left: &[f32], right: &[f32]) -> Result<(), String> {
        let top = (1i64 << (self.width - 1)) - 1;
        for (l, r) in left.iter().zip(right) {
            for (side, x) in [*l, *r].into_iter().enumerate() {
                let dither = if self.width == 16 { self.random() - self.random() } else { 0.0 };
                let value = (x.clamp(-1.0, 1.0) as f64 * top as f64 + dither).round() as i64;
                self.held[side].push(value.clamp(-top - 1, top));
            }
            if self.held[0].len() == BLOCK {
                self.flush()?;
            }
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), String> {
        let [left, right] = std::mem::take(&mut self.held);
        if left.is_empty() {
            return Ok(());
        }
        let bytes = self.width as usize / 8;
        let plain = left.iter().zip(&right).flat_map(|(l, r)| [*l, *r]);
        let plain: Vec<u8> = plain.flat_map(|v| v.to_le_bytes().into_iter().take(bytes)).collect();
        self.sum.add(&plain);
        let frame = frame(self.frames, &left, &right, self.width);
        self.sizes = (self.sizes.0.min(frame.len()), self.sizes.1.max(frame.len()));
        self.frames += 1;
        self.total += left.len() as u64;
        self.file.write_all(&frame).map_err(|e| e.to_string())
    }

    pub fn finish(mut self) -> Result<(), String> {
        self.flush()?;
        let sum = std::mem::take(&mut self.sum).finish();
        self.file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        self.header(sum)?;
        self.file.flush().map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(name: &str, left: &[f32], right: &[f32], width: u32) -> u64 {
        let path = std::env::temp_dir().join(format!("zeststepper-{}-{name}.flac", std::process::id()));
        let mut file = FlacFile::create(&path, 48_000, width).unwrap();
        left.chunks(1000).zip(right.chunks(1000)).for_each(|(l, r)| file.write(l, r).unwrap());
        file.finish().unwrap();
        let back = crate::sample_file::load(&path).unwrap();
        let size = std::fs::metadata(&path).unwrap().len();
        if let Ok(tested) = std::process::Command::new("flac").arg("-ts").arg(&path).status() {
            assert!(tested.success());
        }
        std::fs::remove_file(path).unwrap();
        assert_eq!((back.rate, back.left.len()), (48_000.0, left.len()));
        let close = if width == 16 { 1e-4 } else { 1e-6 };
        let same = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < close);
        assert!(same(&back.left, left) && same(back.right.as_deref().unwrap_or(&back.left), right));
        size
    }

    #[test]
    fn sound_comes_back_from_the_file() {
        let tone: Vec<f32> = (0..30_001).map(|i| (i as f32 * 0.03).sin() * 0.7).collect();
        let soft: Vec<f32> = tone.iter().map(|x| x * 0.5).collect();
        let size = round_trip("tone", &tone, &soft, 24);
        assert!(size < 30_001 * 6 * 7 / 10, "{size}");
        round_trip("sixteen", &tone, &soft, 16);
        let mut state = 1u32;
        let noise: Vec<f32> = (0..9000)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                state as f32 / u32::MAX as f32 * 2.0 - 1.0
            })
            .collect();
        round_trip("noise", &noise, &tone[..9000], 24);
        round_trip("silence", &[0.0; 8192], &[0.0; 8192], 24);
        round_trip("short", &tone[..3], &soft[..3], 24);
    }
}
