//! The Huffman codes of JBIG2 pictures (ITU-T T.88, Annex B): the fifteen tables of the
//! standard, and those a file brings itself.

use std::sync::OnceLock;

/// Bits one after another, the highest of each byte first.
pub(super) struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Bits<'a> {
        Bits { data, at: 0 }
    }

    /// The next `n` bits, 32 at the most, as a number; none past the end.
    pub fn read(&mut self, n: u32) -> Option<i64> {
        let end = self.at + n as usize;
        if end > self.data.len() * 8 {
            return None;
        }
        let v = (self.at..end).fold(0i64, |v, i| v << 1 | (self.data[i / 8] >> (7 - i % 8) & 1) as i64);
        self.at = end;
        Some(v)
    }

    /// Go on to where the next byte starts.
    pub fn align(&mut self) {
        self.at = self.at.next_multiple_of(8);
    }

    /// The next whole bytes, all there are if so many are not left.
    pub fn take(&mut self, n: i64) -> Option<&'a [u8]> {
        self.align();
        let from = (self.at / 8).min(self.data.len());
        let part = &self.data[from..];
        let part = &part[..part.len().min(usize::try_from(n).ok()?)];
        self.at = (from + part.len()) * 8;
        Some(part)
    }
}

/// What a code stands for: a number from `low` up, told by so many bits more.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Line {
    Up(u32, i64),
    /// From here down.
    Down(i64),
    /// There are no more.
    End,
}

pub(super) struct Huffman {
    /// Codes of one length follow one another: the first of each length, how many there are, and
    /// where what they stand for starts.
    lengths: [(u64, u64, usize); 33],
    lines: Vec<Line>,
}

impl Huffman {
    /// Give out codes by their lengths (B.3); a length of nought is a line that does not come.
    pub fn new(all: &[(u32, Line)]) -> Option<Huffman> {
        let mut lengths = [(0u64, 0u64, 0usize); 33];
        for (len, _) in all {
            lengths.get_mut(*len as usize)?.1 += (*len > 0) as u64;
        }
        for i in 1..33 {
            let before = lengths[i - 1];
            (lengths[i].0, lengths[i].2) = ((before.0 + before.1) << 1, before.2 + before.1 as usize);
        }
        let mut lines: Vec<(u32, Line)> = all.iter().copied().filter(|l| l.0 > 0).collect();
        lines.sort_by_key(|l| l.0);
        Some(Huffman { lengths, lines: lines.into_iter().map(|l| l.1).collect() })
    }

    /// Codes that all are so long, for the numbers from nought.
    pub fn even(count: usize, bits: u32) -> Option<Huffman> {
        Huffman::new(&(0..count as i64).map(|i| (bits, Line::Up(0, i))).collect::<Vec<_>>())
    }

    /// A number; none for the code that says there are no more, and where there is no code.
    pub fn read(&self, b: &mut Bits) -> Option<i64> {
        let mut code = 0u64;
        for (first, count, from) in &self.lengths[1..] {
            code = code << 1 | b.read(1)? as u64;
            if let Some(k) = code.checked_sub(*first).filter(|k| k < count) {
                return match self.lines[from + k as usize] {
                    Line::Up(bits, low) => Some(low + b.read(bits)?),
                    Line::Down(high) => Some(high - b.read(32)?),
                    Line::End => None,
                };
            }
        }
        None
    }

    /// A table a file brings (B.2).
    pub fn segment(data: &[u8]) -> Option<Huffman> {
        let flags = *data.first()?;
        let long = |at: usize| Some(i32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?) as i64);
        let (low, high) = (long(1)?, long(5)?);
        let (of_code, of_range) = ((flags >> 1 & 7) as u32 + 1, (flags >> 4 & 7) as u32 + 1);
        let mut b = Bits::new(&data[9..]);
        let mut all = Vec::new();
        let mut at = low;
        while at < high {
            let (len, bits) = (b.read(of_code)? as u32, b.read(of_range)? as u32);
            if bits > 32 {
                return None;
            }
            all.push((len, Line::Up(bits, at)));
            at += 1 << bits;
        }
        all.push((b.read(of_code)? as u32, Line::Down(low - 1)));
        all.push((b.read(of_code)? as u32, Line::Up(32, high)));
        if flags & 1 != 0 {
            all.push((b.read(of_code)? as u32, Line::End));
        }
        Huffman::new(&all)
    }
}

/// B.5: for each table how long the code of each line is, and how many bits follow it; the ranges
/// lie side by side from the number given first. Then how long the codes are of what lies below
/// them, what lies above, and of the end; nought if there is none.
type Table = (i64, &'static [(u32, u32)], [u32; 3]);
const TABLES: [Table; 15] = [
    (0, &[(1, 4), (2, 8), (3, 16)], [0, 3, 0]),
    (0, &[(1, 0), (2, 0), (3, 0), (4, 3), (5, 6)], [0, 6, 6]),
    (-256, &[(8, 8), (1, 0), (2, 0), (3, 0), (4, 3), (5, 6)], [8, 7, 6]),
    (1, &[(1, 0), (2, 0), (3, 0), (4, 3), (5, 6)], [0, 5, 0]),
    (-255, &[(7, 8), (1, 0), (2, 0), (3, 0), (4, 3), (5, 6)], [7, 6, 0]),
    (-2048, &[(5, 10), (4, 9), (4, 8), (4, 7), (5, 6), (5, 5), (4, 5), (2, 7), (3, 7), (3, 8), (4, 9), (4, 10)], [6, 6, 0]),
    (-1024, &[(4, 9), (3, 8), (4, 7), (5, 6), (5, 5), (4, 5), (4, 5), (5, 5), (5, 6), (4, 7), (3, 8), (3, 9), (3, 10)], [5, 5, 0]),
    (-15, &[(8, 3), (9, 1), (8, 1), (9, 0), (7, 0), (4, 0), (2, 1), (5, 0), (6, 0), (3, 4), (6, 1), (4, 4), (4, 5), (5, 6), (5, 7), (6, 7), (7, 8), (6, 10)], [9, 9, 2]),
    (-31, &[(8, 4), (9, 2), (8, 2), (9, 1), (7, 1), (4, 1), (3, 1), (3, 1), (5, 1), (6, 1), (3, 5), (6, 2), (4, 5), (4, 6), (5, 7), (5, 8), (6, 8), (7, 9), (6, 11)], [9, 9, 2]),
    (-21, &[(7, 4), (8, 0), (7, 0), (5, 0), (2, 2), (5, 0), (6, 0), (7, 0), (8, 0), (2, 6), (5, 5), (6, 5), (6, 6), (6, 7), (6, 8), (6, 9), (6, 10), (7, 11)], [8, 8, 2]),
    (1, &[(1, 0), (2, 1), (4, 0), (4, 1), (5, 1), (5, 2), (6, 2), (7, 2), (7, 3), (7, 4), (7, 5), (7, 6)], [0, 7, 0]),
    (1, &[(1, 0), (2, 0), (3, 1), (5, 0), (5, 1), (6, 1), (7, 0), (7, 1), (7, 2), (7, 3), (7, 4), (8, 5)], [0, 8, 0]),
    (1, &[(1, 0), (3, 0), (4, 0), (5, 0), (4, 1), (3, 3), (6, 1), (6, 2), (6, 3), (6, 4), (6, 5), (7, 6)], [0, 7, 0]),
    (-2, &[(3, 0), (3, 0), (1, 0), (3, 0), (3, 0)], [0, 0, 0]),
    (-24, &[(7, 4), (6, 2), (5, 1), (4, 0), (3, 0), (1, 0), (3, 0), (4, 0), (5, 1), (6, 2), (7, 4)], [7, 7, 0]),
];

/// One of the tables of the standard, from 1 to 15.
pub(super) fn standard(which: usize) -> &'static Huffman {
    static MADE: OnceLock<Vec<Huffman>> = OnceLock::new();
    &MADE.get_or_init(|| {
        TABLES
            .iter()
            .map(|(low, lines, [below, above, end])| {
                let mut at = *low;
                let mut all: Vec<(u32, Line)> = Vec::new();
                for (len, bits) in *lines {
                    all.push((*len, Line::Up(*bits, at)));
                    at += 1 << bits;
                }
                all.extend([(*below, Line::Down(low - 1)), (*above, Line::Up(32, at)), (*end, Line::End)]);
                Huffman::new(&all).expect("lengths of less than 33")
            })
            .collect()
    })[which - 1]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_of_the_standard_are_whole() {
        // Every string of bits is a code, and no code is there twice: the lengths use up all there is.
        // What lies above the ranges starts where Annex B has it.
        let above = [65808, 75, 75, 76, 76, 2048, 2048, 1670, 3339, 4166, 141, 73, 141, 3, 25];
        for (i, (low, lines, rest)) in TABLES.iter().enumerate() {
            let used: u32 = lines.iter().map(|l| l.0).chain(*rest).filter(|l| *l > 0).map(|l| 1 << (16 - l)).sum();
            assert_eq!(used, 1 << 16, "table {}", i + 1);
            assert_eq!(low + lines.iter().map(|l| 1i64 << l.1).sum::<i64>(), above[i], "table {}", i + 1);
        }
    }

    #[test]
    fn codes_are_given_out_by_length_and_then_by_place() {
        // B.5, Table B.1: 0 and four bits; 10 and eight; 110 and sixteen; 111 and 32.
        let mut b = Bits::new(&[0b0010_1100, 0b0000_0011, 0b1011_0000, 0, 0b0011_1000]);
        let t = standard(1);
        assert_eq!([t.read(&mut b), t.read(&mut b), t.read(&mut b), t.read(&mut b), t.read(&mut b)], [Some(5), Some(16 + 1), Some(0xC000 + 272), None, None]);
        // Table B.2: 111111 is the end, and 111110 is for what is larger than the ranges.
        let mut b = Bits::new(&[0b1111_1111, 0b1110_0000, 0, 0, 0, 0b1000_0000]);
        let t = standard(2);
        assert_eq!([t.read(&mut b), t.read(&mut b)], [None, Some(75 + 8)]);
        // A table of a file's own (B.2): 0 to 3 in a range of two bits, one code for each thing beside it.
        let own = [0b0001_0011u8, 0, 0, 0, 0, 0, 0, 0, 4, 0b0110_1111, 0b1000_0000];
        let t = Huffman::segment(&own).unwrap();
        assert_eq!(t.lines, [Line::Up(2, 0), Line::End, Line::Down(-1), Line::Up(32, 4)]);
        // Lengths that leave no room, ranges without end and tables cut short do no harm.
        assert!((0..own.len()).all(|i| Huffman::segment(&own[..i]).is_none()));
        for i in 0..own.len() * 8 {
            let mut bad = own;
            bad[i / 8] ^= 0x80 >> (i % 8);
            if let Some(t) = Huffman::segment(&bad) {
                (0..20).fold(Bits::new(&[0xA5; 40]), |mut b, _| {
                    t.read(&mut b);
                    b
                });
            }
        }
    }
}
