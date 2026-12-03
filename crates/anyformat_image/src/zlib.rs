//! zlib compression on several threads.
//!
//! The data is split into chunks of a fixed size. Each chunk is compressed
//! as raw DEFLATE blocks on its own thread, with the last 32 KiB of the
//! previous chunk as the dictionary, and ends with a sync flush, so the
//! chunks join into one valid stream. This is the method of pigz. The chunk
//! size does not depend on the number of threads, so the output is the same
//! on every machine.

use flate2::{Compress, Compression, FlushCompress, Status};
use rayon::prelude::*;

/// The number of input bytes in one chunk.
const CHUNK_BYTES: usize = 1 << 18;

/// The size of the DEFLATE window.
const WINDOW_BYTES: usize = 1 << 15;

/// Compresses `data` into a zlib stream. `level` is the zlib compression
/// level from 0 (no compression) to 9.
pub(crate) fn compress(data: &[u8], level: u32) -> Result<Vec<u8>, String> {
    let chunks: Vec<&[u8]> = data.chunks(CHUNK_BYTES).collect();
    let deflate_chunk = |index: usize| {
        let start = index * CHUNK_BYTES;
        let dictionary = &data[start.saturating_sub(WINDOW_BYTES)..start];
        deflate(chunks[index], dictionary, index + 1 == chunks.len(), level)
    };
    let parts: Vec<Vec<u8>> = if chunks.len() > 1 {
        (0..chunks.len())
            .into_par_iter()
            .map(deflate_chunk)
            .collect::<Result<_, _>>()?
    } else {
        // An empty input still needs a final block.
        vec![deflate(data, &[], true, level)?]
    };

    let mut out = Vec::with_capacity(parts.iter().map(Vec::len).sum::<usize>() + 6);
    out.extend_from_slice(&header(level).to_be_bytes());
    for part in &parts {
        out.extend_from_slice(part);
    }
    out.extend_from_slice(&simd_adler32::adler32(&data).to_be_bytes());
    Ok(out)
}

/// The zlib header: DEFLATE with a 32 KiB window, the level hint of zlib,
/// and the check bits.
fn header(level: u32) -> u16 {
    let level_hint = match level {
        0 | 1 => 0,
        2..=5 => 1,
        6 => 2,
        _ => 3,
    };
    let header = 0x7800 | (level_hint << 6);
    header + 31 - header % 31
}

/// Compresses one chunk into raw DEFLATE blocks. The last chunk ends the
/// stream, and the other chunks end with a sync flush on a byte boundary.
fn deflate(chunk: &[u8], dictionary: &[u8], last: bool, level: u32) -> Result<Vec<u8>, String> {
    let mut compress = Compress::new(Compression::new(level), false);
    if !dictionary.is_empty() && level > 0 {
        compress
            .set_dictionary(dictionary)
            .map_err(|error| error.to_string())?;
    }
    let flush = if last {
        FlushCompress::Finish
    } else {
        FlushCompress::Sync
    };
    let mut out = Vec::with_capacity(chunk.len() / 2 + 64);
    loop {
        if out.len() == out.capacity() {
            out.reserve(out.capacity().max(4096));
        }
        let consumed = compress.total_in() as usize;
        let status = compress
            .compress_vec(&chunk[consumed..], &mut out, flush)
            .map_err(|error| error.to_string())?;
        let done = match status {
            Status::StreamEnd => true,
            // A flush is complete when it leaves space in the output.
            Status::Ok | Status::BufError => {
                !last && compress.total_in() as usize == chunk.len() && out.len() < out.capacity()
            }
        };
        if done {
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
        let sizes = [
            0,
            1,
            1000,
            CHUNK_BYTES,
            CHUNK_BYTES + 1,
            3 * CHUNK_BYTES + 77,
        ];
        for size in sizes {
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

    #[test]
    fn uses_the_previous_chunk_as_the_dictionary() {
        // The second chunk repeats the last 16 KiB of the first chunk, which
        // is random. Only the dictionary makes the second chunk small.
        let mut state = 3u32;
        let first: Vec<u8> = (0..CHUNK_BYTES)
            .map(|_| {
                state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (state >> 24) as u8
            })
            .collect();
        let data = [first.as_slice(), &first[CHUNK_BYTES - WINDOW_BYTES / 2..]].concat();
        let one = compress(&first, 6).unwrap().len();
        let two = compress(&data, 6).unwrap();
        assert!(two.len() < one + 1024, "{one} {}", two.len());
        assert_eq!(decompress(&two, data.len()), data);
    }
}
