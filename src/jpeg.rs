//! Writing JPEG files: baseline, with every colour at full resolution.

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45,
    38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];
/// The example tables of the standard, for brightness and for colour.
const QUANT: [[u16; 64]; 2] = [
    [
        16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56, 14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113,
        92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
    ],
    [
        17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99, 47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
        99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    ],
];

/// A Huffman code: how many codes there are of each length, their symbols in order, and each symbol's.
struct Codes {
    counts: [u8; 16],
    symbols: Vec<u8>,
    of: [(u16, u8); 256],
}

/// Build codes that are short for the symbols seen most.
fn codes(freq: &[u32; 256]) -> Codes {
    // As the standard's annex K.2 has it, with a symbol nothing uses to keep the all-ones code free.
    let mut f = [0u64; 257];
    for (a, b) in f.iter_mut().zip(freq) {
        *a = *b as u64;
    }
    f[256] = 1;
    let mut size = [0usize; 257];
    let mut next = [usize::MAX; 257];
    loop {
        let least = |skip: usize| (0..257).rev().filter(|&i| f[i] > 0 && i != skip).min_by_key(|&i| f[i]);
        let Some(a) = least(usize::MAX) else { break };
        let Some(b) = least(a) else { break };
        f[a] += f[b];
        f[b] = 0;
        let mut i = a;
        loop {
            size[i] += 1;
            if next[i] == usize::MAX {
                break;
            }
            i = next[i];
        }
        next[i] = b;
        let mut i = b;
        loop {
            size[i] += 1;
            if next[i] == usize::MAX {
                break;
            }
            i = next[i];
        }
    }
    let mut bits = [0i32; 258];
    for s in size.iter().filter(|&&s| s > 0) {
        bits[*s] += 1;
    }
    // None may be longer than 16.
    for i in (17..258).rev() {
        while bits[i] > 0 {
            let mut j = i - 2;
            while bits[j] == 0 {
                j -= 1;
            }
            bits[i] -= 2;
            bits[i - 1] += 1;
            bits[j + 1] += 2;
            bits[j] -= 1;
        }
    }
    let mut last = 16;
    while last > 0 && bits[last] == 0 {
        last -= 1;
    }
    bits[last] -= 1;
    let mut symbols: Vec<u8> = Vec::new();
    for len in 1..258 {
        symbols.extend((0..256).filter(|&i| size[i] == len).map(|i| i as u8));
    }
    let mut counts = [0u8; 16];
    let mut of = [(0u16, 0u8); 256];
    let (mut code, mut k) = (0u32, 0);
    for len in 1..=16usize {
        counts[len - 1] = bits[len] as u8;
        for _ in 0..bits[len] {
            of[symbols[k] as usize] = (code as u16, len as u8);
            code += 1;
            k += 1;
        }
        code <<= 1;
    }
    Codes { counts, symbols, of }
}

struct Bits {
    out: Vec<u8>,
    acc: u32,
    n: u32,
}

impl Bits {
    fn put(&mut self, v: u32, len: u32) {
        for i in (0..len).rev() {
            self.acc = self.acc << 1 | (v >> i & 1);
            self.n += 1;
            if self.n == 8 {
                self.out.push(self.acc as u8);
                if self.acc as u8 == 0xFF {
                    self.out.push(0);
                }
                (self.acc, self.n) = (0, 0);
            }
        }
    }
}

fn length(v: i32) -> u32 {
    32 - v.unsigned_abs().leading_zeros()
}

/// `quality` is from 0 to 1. What is transparent comes out black.
pub fn encode(rgba: &[u8], w: usize, h: usize, quality: f32) -> Vec<u8> {
    let q = (quality * 100.0).round().clamp(1.0, 100.0);
    let k = if q < 50.0 { 5000.0 / q } else { 200.0 - q * 2.0 };
    let tables = QUANT.map(|t| t.map(|v| ((v as f32 * k + 50.0) / 100.0).floor().clamp(1.0, 255.0)));
    let mut wave = [[0.0f32; 8]; 8];
    for (u, row) in wave.iter_mut().enumerate() {
        for (x, v) in row.iter_mut().enumerate() {
            let c = if u == 0 { 0.125f32.sqrt() } else { 0.5 };
            *v = c * ((2 * x + 1) as f32 * u as f32 * std::f32::consts::PI / 16.0).cos();
        }
    }
    // Every block as (symbol, further bits) with the table it uses.
    let mut stream: Vec<(u8, u8, i32)> = Vec::new();
    let mut freq = [[0u32; 256]; 4];
    let mut before = [0i32; 3];
    for by in (0..h).step_by(8) {
        for bx in (0..w).step_by(8) {
            let mut planes = [[0.0f32; 64]; 3];
            for i in 0..64 {
                let at = ((by + i / 8).min(h - 1) * w + (bx + i % 8).min(w - 1)) * 4;
                let a = rgba[at + 3] as f32 / 255.0;
                let (r, g, b) = (rgba[at] as f32 * a, rgba[at + 1] as f32 * a, rgba[at + 2] as f32 * a);
                planes[0][i] = 0.299 * r + 0.587 * g + 0.114 * b - 128.0;
                planes[1][i] = -0.168736 * r - 0.331264 * g + 0.5 * b;
                planes[2][i] = 0.5 * r - 0.418688 * g - 0.081312 * b;
            }
            for (p, plane) in planes.iter().enumerate() {
                let t = (p > 0) as usize;
                let mut half = [0.0f32; 64];
                for y in 0..8 {
                    for u in 0..8 {
                        half[y * 8 + u] = (0..8).map(|x| plane[y * 8 + x] * wave[u][x]).sum();
                    }
                }
                let mut out = [0i32; 64];
                for (i, o) in out.iter_mut().enumerate() {
                    let at = ZIGZAG[i];
                    let v: f32 = (0..8).map(|y| half[y * 8 + at % 8] * wave[at / 8][y]).sum();
                    *o = (v / tables[t][at]).round() as i32;
                }
                let mut add = |table: usize, symbol: u8, v: i32| {
                    freq[table][symbol as usize] += 1;
                    stream.push((table as u8, symbol, v));
                };
                let d = out[0] - before[p];
                before[p] = out[0];
                add(t * 2, length(d) as u8, d);
                let mut run = 0;
                let last = out.iter().rposition(|&v| v != 0).unwrap_or(0);
                for &v in &out[1..=last] {
                    if v == 0 {
                        run += 1;
                        continue;
                    }
                    while run > 15 {
                        add(t * 2 + 1, 0xF0, 0);
                        run -= 16;
                    }
                    add(t * 2 + 1, (run << 4) as u8 | length(v) as u8, v);
                    run = 0;
                }
                if last < 63 {
                    add(t * 2 + 1, 0, 0);
                }
            }
        }
    }
    let codes = freq.map(|f| codes(&f));
    let mut out = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 16, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0];
    for (i, t) in tables.iter().enumerate() {
        out.extend([0xFF, 0xDB, 0, 67, i as u8]);
        out.extend(ZIGZAG.iter().map(|&z| t[z] as u8));
    }
    out.extend([0xFF, 0xC0, 0, 17, 8, (h >> 8) as u8, h as u8, (w >> 8) as u8, w as u8, 3, 1, 0x11, 0, 2, 0x11, 1, 3, 0x11, 1]);
    for (i, c) in codes.iter().enumerate() {
        let len = 19 + c.symbols.len();
        out.extend([0xFF, 0xC4, (len >> 8) as u8, len as u8, ((i % 2) << 4 | i / 2) as u8]);
        out.extend(c.counts);
        out.extend(&c.symbols);
    }
    out.extend([0xFF, 0xDA, 0, 12, 3, 1, 0, 2, 0x11, 3, 0x11, 0, 63, 0]);
    let mut bits = Bits { out, acc: 0, n: 0 };
    for (table, symbol, v) in stream {
        let (code, len) = codes[table as usize].of[symbol as usize];
        bits.put(code as u32, len as u32);
        let n = symbol as u32 & 15;
        if n > 0 {
            bits.put((if v < 0 { v + (1 << n) - 1 } else { v }) as u32, n);
        }
    }
    if bits.n > 0 {
        bits.put(0x7F, 8 - bits.n);
    }
    bits.out.extend([0xFF, 0xD9]);
    bits.out
}
