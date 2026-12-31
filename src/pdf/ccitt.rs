//! CCITT fax pictures (PDF 32000-1, 7.4.6): black and white rows packed as run lengths, one row
//! by itself (ITU-T T.4) or by how it differs from the row above it (T.6).

use std::sync::OnceLock;

/// Runs of 0 to 63 white pixels, then of 64, 128 and so on to 1728.
const WHITE: &str = "00110101 000111 0111 1000 1011 1100 1110 1111 10011 10100 00111 01000 001000 000011 110100 110101 \
101010 101011 0100111 0001100 0001000 0010111 0000011 0000100 0101000 0101011 0010011 0100100 0011000 00000010 00000011 00011010 \
00011011 00010010 00010011 00010100 00010101 00010110 00010111 00101000 00101001 00101010 00101011 00101100 00101101 00000100 00000101 00001010 \
00001011 01010010 01010011 01010100 01010101 00100100 00100101 01011000 01011001 01011010 01011011 01001010 01001011 00110010 00110011 00110100 \
11011 10010 010111 0110111 00110110 00110111 01100100 01100101 01101000 01100111 011001100 011001101 011010010 011010011 011010100 011010101 \
011010110 011010111 011011000 011011001 011011010 011011011 010011000 010011001 010011010 011000 010011011";
/// The same for black.
const BLACK: &str = "0000110111 010 11 10 011 0011 0010 00011 000101 000100 0000100 0000101 0000111 00000100 00000111 000011000 \
0000010111 0000011000 0000001000 00001100111 00001101000 00001101100 00000110111 00000101000 00000010111 00000011000 000011001010 000011001011 000011001100 000011001101 000001101000 000001101001 \
000001101010 000001101011 000011010010 000011010011 000011010100 000011010101 000011010110 000011010111 000001101100 000001101101 000011011010 000011011011 000001010100 000001010101 000001010110 000001010111 \
000001100100 000001100101 000001010010 000001010011 000000100100 000000110111 000000111000 000000100111 000000101000 000001011000 000001011001 000000101011 000000101100 000001011010 000001100110 000001100111 \
0000001111 000011001000 000011001001 000001011011 000000110011 000000110100 000000110101 0000001101100 0000001101101 0000001001010 0000001001011 0000001001100 0000001001101 0000001110010 0000001110011 0000001110100 \
0000001110101 0000001110110 0000001110111 0000001010010 0000001010011 0000001010100 0000001010101 0000001011010 0000001011011 0000001100100 0000001100101";
/// Longer runs, of 1792 to 2560, in either colour.
const LONG: &str = "00000001000 00000001100 00000001101 000000010010 000000010011 000000010100 000000010101 000000010110 000000010111 000000011100 000000011101 000000011110 000000011111";

/// The longest code.
const MOST_BITS: usize = 13;

/// For each colour, by the next thirteen bits: how long a run they start with, and how many of them say so.
fn tables() -> &'static [Vec<(u16, u8)>; 2] {
    static TABLES: OnceLock<[Vec<(u16, u8)>; 2]> = OnceLock::new();
    TABLES.get_or_init(|| {
        [WHITE, BLACK].map(|codes| {
            let mut t = vec![(0, 0); 1 << MOST_BITS];
            let runs = (0..64).chain((1..=27).map(|i| i * 64)).chain((28..=40).map(|i| i * 64));
            for (code, run) in codes.split(' ').chain(LONG.split(' ')).zip(runs) {
                let spare = MOST_BITS - code.len();
                let first = code.bytes().fold(0usize, |v, b| v << 1 | (b == b'1') as usize) << spare;
                t[first..first + (1 << spare)].fill((run, code.len() as u8));
            }
            t
        })
    })
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    /// The next `n` bits, 24 at the most; noughts past the end.
    fn peek(&self, n: usize) -> usize {
        let from = self.at / 8;
        let four = (0..4).fold(0u32, |v, i| v << 8 | self.data.get(from + i).copied().unwrap_or(0) as u32);
        ((four << (self.at % 8)) >> (32 - n)) as usize
    }

    fn done(&self) -> bool {
        self.at >= self.data.len() * 8
    }

    /// How long the next run of a colour is: any number of long codes, then a short one.
    fn run(&mut self, black: bool) -> Option<usize> {
        let mut all = 0;
        loop {
            let (run, bits) = tables()[black as usize][self.peek(MOST_BITS)];
            if bits == 0 || self.done() || all > 1 << 20 {
                return None;
            }
            self.at += bits as usize;
            all += run as usize;
            if run < 64 {
                return Some(all);
            }
        }
    }

    /// Step over the mark of the end of a line, and any noughts put in before it.
    fn end_of_line(&mut self) -> bool {
        let mut at = Bits { data: self.data, at: self.at };
        while at.peek(12) == 0 && !at.done() {
            at.at += 1;
        }
        let there = at.peek(12) == 1;
        if there {
            self.at = at.at + 12;
        }
        there
    }
}

/// A row by itself, as the places where the colour changes, the first being where black starts.
fn alone(bits: &mut Bits, columns: usize, row: &mut Vec<usize>) -> bool {
    let (mut x, mut black) = (0, false);
    while x < columns {
        let Some(run) = bits.run(black) else { return false };
        x = (x + run).min(columns);
        row.push(x);
        black = !black;
    }
    true
}

/// A row by how it differs from the one above.
fn against(bits: &mut Bits, columns: usize, above: &[usize], row: &mut Vec<usize>) -> bool {
    let (mut x, mut black, mut started) = (0usize, false, false);
    let mut i = 0;
    while x < columns {
        // The first change above to the right of here that is to the other colour, and the one after it.
        // A step to the left can bring one passed already back in reach.
        i = usize::saturating_sub(i, 4);
        i += (i % 2 != black as usize) as usize;
        while above.get(i).is_some_and(|&b| if started { b <= x } else { b < x }) {
            i += 2;
        }
        let at = |i: usize| above.get(i).copied().unwrap_or(columns);
        let b1 = at(i);
        let code = bits.peek(7);
        let (len, step): (usize, isize) = match code {
            _ if bits.done() => return false,
            64.. => (1, 0),
            48..=63 => (3, 1),
            32..=47 => (3, -1),
            16..=31 => {
                bits.at += 3;
                for _ in 0..2 {
                    let Some(run) = bits.run(black) else { return false };
                    x = (x + run).min(columns);
                    row.push(x);
                    black = !black;
                }
                started = true;
                continue;
            }
            8..=15 => {
                bits.at += 4;
                x = at(i + 1);
                started = true;
                continue;
            }
            6 | 7 => (6, 2),
            4 | 5 => (6, -2),
            3 => (7, 3),
            2 => (7, -3),
            _ => return false,
        };
        bits.at += len;
        x = b1.saturating_add_signed(step).clamp(x, columns);
        row.push(x);
        (black, started) = (!black, true);
    }
    true
}

/// Unpack to rows of bits, a nought for black unless `black_is_1`. `k` says how rows are written:
/// below nought, each against the one above; nought, each by itself; above, a mixture.
pub fn decode(data: &[u8], k: i64, columns: usize, rows: usize, black_is_1: bool, aligned: bool, most: usize) -> Vec<u8> {
    decode_part(data, k, columns, rows, black_is_1, aligned, most).0
}

/// The same, and how many bytes it took.
pub fn decode_part(data: &[u8], k: i64, columns: usize, rows: usize, black_is_1: bool, aligned: bool, most: usize) -> (Vec<u8>, usize) {
    let wide = columns.div_ceil(8);
    let most_rows = (most / wide.max(1)).min(if rows == 0 { 1 << 16 } else { rows });
    let mut bits = Bits { data, at: 0 };
    let (mut above, mut row) = (Vec::new(), Vec::new());
    let white = if black_is_1 { 0 } else { 255 };
    let mut out = Vec::new();
    while out.len() < most_rows * wide && !bits.done() {
        // A mark may be put so that it ends with a byte; rows start with one, where they are `aligned`.
        let from = bits.at;
        let mut marked = bits.end_of_line();
        if aligned && !(marked && bits.at % 8 == 0) {
            bits.at = from.next_multiple_of(8);
            marked = bits.end_of_line();
        }
        if k < 0 && marked {
            break;
        }
        let alone_next = if k > 0 {
            bits.at += 1;
            bits.peek_back()
        } else {
            k == 0
        };
        // Two ends of a line one after another are the end of the picture.
        if marked && bits.peek(12) == 1 {
            break;
        }
        row.clear();
        let whole = if alone_next { alone(&mut bits, columns, &mut row) } else { against(&mut bits, columns, &above, &mut row) };
        // After something wrong, rows that are written by themselves can be taken up again at the next mark.
        let goes_on = whole || (k >= 0 && bits.skip_to_mark());
        if !goes_on && row.is_empty() {
            break;
        }
        let from = out.len();
        out.resize(from + wide, white);
        for run in row.chunks(2) {
            let (a, b) = (run[0], run.get(1).copied().unwrap_or(columns));
            (a..b).for_each(|x| out[from + x / 8] ^= 0x80 >> (x % 8));
        }
        if !goes_on {
            break;
        }
        std::mem::swap(&mut above, &mut row);
    }
    if k < 0 {
        // The end of the picture: two marks, where they are written.
        for _ in 0..2 {
            if bits.peek(12) == 1 {
                bits.at += 12;
            }
        }
    }
    if rows > 0 {
        out.resize(most_rows * wide, white);
    }
    (out, bits.at.div_ceil(8).min(data.len()))
}

impl Bits<'_> {
    /// The bit just stepped over.
    fn peek_back(&self) -> bool {
        self.data.get((self.at - 1) / 8).is_some_and(|b| b >> (7 - (self.at - 1) % 8) & 1 == 1)
    }

    /// Go on to the next mark of the end of a line, if there is one.
    fn skip_to_mark(&mut self) -> bool {
        while !self.done() {
            if self.peek(12) == 1 {
                return true;
            }
            self.at += 1;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 40 pixels by 6 rows, as another program (libtiff) packs them.
    const ROWS: [&str; 6] = ["0000000000000000000000000000000000000000", "0111000000000000000000000000000000000011", "0011100000111111111100000000000000000011", "1111111111111111111111111111111111111111", "1010101010101010000000000000000000000001", "0000000000000000000000000000000000000000"];

    fn seen(bytes: &[u8]) -> Vec<String> {
        bytes.chunks(5).map(|r| r.iter().map(|b| format!("{b:08b}")).collect()).collect()
    }

    #[test]
    fn rows_are_unpacked_as_they_were_packed() {
        let unhex = |s: &str| -> Vec<u8> { (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect() };
        for (k, packed) in [(-1, "91e0ad9c09842394394394394394394394394a222222222c004004"), (0, "001290011e13c005ec089f0013506c0013543a1d0e8743a1d0e942001290"), (1, "0019480088f05001bd8113e00208460033543a1d0e8743a1d0e94200108888888b")] {
            let data = unhex(packed);
            assert_eq!(seen(&decode(&data, k, 40, 6, true, false, 1 << 20)), ROWS, "k = {k}");
            // How many rows there are need not be said; and black may be a nought.
            assert_eq!(seen(&decode(&data, k, 40, 0, true, false, 1 << 20)), ROWS, "k = {k}, rows not said");
            assert_eq!(decode(&data, k, 40, 6, false, false, 1 << 20)[15..20], [0; 5]);
            // Cut short or spoiled, it gives rows of the right size and ends.
            for i in 0..data.len() {
                assert_eq!(decode(&data[..i], k, 40, 6, true, false, 1 << 20).len(), 30);
                let mut bad = data.clone();
                bad[i] ^= 0x5A;
                assert_eq!(decode(&bad, k, 40, 6, true, false, 1 << 20).len(), 30);
            }
        }
        // Runs of every length, long ones too, by the sum of the bytes (FNV) they come to.
        for (k, packed) in [(-1, "358339701f0dcec70c914c65d1d8e07264d004c41203c148d607265a760786e4d00a805cc00f81a0141706735a1298081b90106a03e0ce4d00aa0a44d018300ce4d00406e407cdd640e61ae2225a85003e068050766b901f37590328339d9a81d009d90393acd590c914d0e03e6eb232d3b01f03402826889a019419e4d007c0d00a04b0b60b60b26b03d1d8e06506726807a2bce3583393401f0340282d0406e47c8e192290106a0ce225a04c0e4c808350c916002002"), (0, "001ac19dc07c37d8e1922c6eb6381c99a0098800203e68ab039369d81e1b9a01500b800c00f81a0143833d6807cd84c004041a80f8339a0154148004d0188067340101b80f9bac81cc35c00407cdd6407c0d00a000766b80f9bac819419f66a074027001d8e07275d58648a6980f9bac8194c005a7603e068050688d00ca0cf2250013401f03402801f3405b059001ac0f5b1c0ca0ce6807a5e7560ce6803e068050d040008f8e19228083506769d81c9808350c91645c")] {
            let sum = decode(&unhex(packed), k, 6000, 12, true, false, 1 << 20).iter().fold(0xcbf2_9ce4_8422_2325u64, |v, b| (v ^ *b as u64).wrapping_mul(0x100_0000_01b3));
            assert_eq!(sum, 0xdebd08f2bb4ae52c, "k = {k}");
        }
    }

    #[test]
    fn no_code_starts_another() {
        for codes in [WHITE, BLACK] {
            let all: Vec<&str> = codes.split(' ').chain(LONG.split(' ')).collect();
            assert_eq!(all.len(), 64 + 27 + 13);
            for (i, a) in all.iter().enumerate() {
                assert!(all.iter().enumerate().all(|(j, b)| i == j || !b.starts_with(a)), "{a}");
            }
        }
    }
}
