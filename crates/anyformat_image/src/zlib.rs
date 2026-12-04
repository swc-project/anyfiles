//! zlib compression with zlib-rs.

use flate2::{Compress, Compression, FlushCompress, Status};

/// Compresses `data` into a zlib stream. `level` is the zlib compression
/// level from 0 (no compression) to 9.
pub(crate) fn compress(data: &[u8], level: u32) -> Result<Vec<u8>, String> {
    let mut compress = Compress::new(Compression::new(level), true);
    let mut out = Vec::with_capacity(data.len() / 4 + 64);
    loop {
        if out.len() == out.capacity() {
            out.reserve(out.capacity());
        }
        let consumed = compress.total_in() as usize;
        let status = compress
            .compress_vec(&data[consumed..], &mut out, FlushCompress::Finish)
            .map_err(|error| error.to_string())?;
        if status == Status::StreamEnd {
            return Ok(out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Decompress, FlushDecompress};

    fn decompress(data: &[u8], size: usize) -> Vec<u8> {
        let mut decompress = Decompress::new(true);
        let mut out = Vec::with_capacity(size + 1);
        let status = decompress
            .decompress_vec(data, &mut out, FlushDecompress::Finish)
            .unwrap();
        assert_eq!(status, Status::StreamEnd);
        assert_eq!(decompress.total_in() as usize, data.len());
        out
    }

    #[test]
    fn round_trips() {
        let mut state = 7u32;
        for size in [0, 1, 1000, 1 << 18, 3 << 18] {
            let data: Vec<u8> = (0..size)
                .map(|i| {
                    state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    if i % 5000 < 2500 {
                        (i % 251) as u8
                    } else {
                        (state >> 24) as u8
                    }
                })
                .collect();
            for level in [0, 1, 6, 9] {
                let compressed = compress(&data, level).unwrap();
                assert_eq!(u16::from_be_bytes([compressed[0], compressed[1]]) % 31, 0);
                assert_eq!(decompress(&compressed, size), data, "{size} {level}");
            }
        }
    }
}
