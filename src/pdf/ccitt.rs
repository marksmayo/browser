//! CCITT fax pictures (PDF 32000-1, 7.4.6).

/// Unpack to rows of bits, a nought for black unless `black_is_1`.
pub fn decode(_data: &[u8], _k: i64, _columns: usize, _rows: usize, _black_is_1: bool, _aligned: bool, _most: usize) -> Vec<u8> {
    Vec::new()
}
