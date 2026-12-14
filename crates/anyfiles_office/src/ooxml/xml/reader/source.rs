use std::io::{BufRead, BufReader, Read};

use encoding_rs::{Decoder, Encoding, UTF_8, UTF_16BE, UTF_16LE};
use memchr::{memchr, memchr2};

use crate::ooxml::error::{Error, Result};

/// Streaming byte source that transparently decodes UTF-8 (fast path), UTF-16LE/BE,
/// or declared single-byte encodings into a UTF-8 buffer.
pub(super) struct DecodedSource<R: Read> {
    reader: BufReader<R>,
    /// Optional `encoding_rs` streaming decoder when input is not UTF-8.
    decoder: Option<Decoder>,
    /// Current decoded UTF-8 buffer.
    utf8_buf: Vec<u8>,
    utf8_pos: usize,
    raw_eof: bool,
    bom_checked: bool,
    encoding_locked: bool,
}

impl<R: Read> DecodedSource<R> {
    pub(super) fn new(reader: R) -> Result<Self> {
        let mut src = Self {
            reader: BufReader::with_capacity(32 * 1024, reader),
            decoder: None,
            utf8_buf: Vec::new(),
            utf8_pos: 0,
            raw_eof: false,
            bom_checked: false,
            encoding_locked: false,
        };
        src.detect_bom()?;
        Ok(src)
    }

    fn detect_bom(&mut self) -> Result<()> {
        if self.bom_checked {
            return Ok(());
        }
        self.bom_checked = true;

        // Ensure we have up to 4 initial bytes to inspect BOM / UTF-16 signature.
        let mut prefix = [0u8; 4];
        let mut got = 0usize;
        while got < 4 {
            let chunk = self.reader.fill_buf()?;
            if chunk.is_empty() {
                self.raw_eof = true;
                break;
            }
            let take = chunk.len().min(4 - got);
            prefix[got..got + take].copy_from_slice(&chunk[..take]);
            self.reader.consume(take);
            got += take;
        }
        let p = &prefix[..got];

        if p.starts_with(&[0xEF, 0xBB, 0xBF]) {
            // UTF-8 BOM: strip BOM and buffer remaining byte if any.
            self.utf8_buf.extend_from_slice(&p[3..]);
            self.encoding_locked = true;
        } else if p.starts_with(&[0xFF, 0xFE]) {
            // UTF-16LE BOM.
            self.decoder = Some(UTF_16LE.new_decoder_without_bom_handling());
            self.encoding_locked = true;
            self.decode_raw_chunk(&p[2..], self.raw_eof)?;
        } else if p.starts_with(&[0xFE, 0xFF]) {
            // UTF-16BE BOM.
            self.decoder = Some(UTF_16BE.new_decoder_without_bom_handling());
            self.encoding_locked = true;
            self.decode_raw_chunk(&p[2..], self.raw_eof)?;
        } else if got >= 4 && p[0] == 0x00 && p[1] == b'<' && p[2] == 0x00 {
            // UTF-16BE without BOM.
            self.decoder = Some(UTF_16BE.new_decoder_without_bom_handling());
            self.encoding_locked = true;
            self.decode_raw_chunk(p, self.raw_eof)?;
        } else if got >= 4 && p[0] == b'<' && p[1] == 0x00 && p[3] == 0x00 {
            // UTF-16LE without BOM.
            self.decoder = Some(UTF_16LE.new_decoder_without_bom_handling());
            self.encoding_locked = true;
            self.decode_raw_chunk(p, self.raw_eof)?;
        } else {
            // Default UTF-8 (may still switch encoding after `<?xml ... encoding="..." ?>`).
            self.utf8_buf.extend_from_slice(p);
        }
        Ok(())
    }

    pub(super) fn apply_declared_encoding(&mut self, label: &str) -> Result<()> {
        let Some(enc) = Encoding::for_label(label.as_bytes()) else {
            return Err(Error::xml(format!("unsupported XML encoding {label:?}")));
        };
        if enc == UTF_8 {
            self.encoding_locked = true;
            return Ok(());
        }
        if self.encoding_locked {
            // BOM already determined UTF-8 or UTF-16; allow compatible UTF-16 declaration.
            if (enc == UTF_16LE || enc == UTF_16BE) && self.decoder.is_some() {
                return Ok(());
            }
            return Ok(());
        }
        // Switch decoder for remaining buffered bytes + stream.
        let remaining = self.utf8_buf[self.utf8_pos..].to_vec();
        self.utf8_buf.clear();
        self.utf8_pos = 0;
        self.decoder = Some(enc.new_decoder_without_bom_handling());
        self.encoding_locked = true;
        if !remaining.is_empty() {
            self.decode_raw_chunk(&remaining, self.raw_eof)?;
        }
        Ok(())
    }

    fn decode_raw_chunk(&mut self, raw: &[u8], last: bool) -> Result<()> {
        let Some(dec) = self.decoder.as_mut() else {
            self.utf8_buf.extend_from_slice(raw);
            return Ok(());
        };
        let mut src = raw;
        let mut tmp = [0u8; 8192];
        loop {
            let (result, read, written, had_errors) = dec.decode_to_utf8(src, &mut tmp, last);
            if had_errors {
                return Err(Error::xml(
                    "invalid byte sequence for declared XML encoding",
                ));
            }
            self.utf8_buf.extend_from_slice(&tmp[..written]);
            src = &src[read..];
            match result {
                encoding_rs::CoderResult::InputEmpty => break,
                encoding_rs::CoderResult::OutputFull => continue,
            }
        }
        Ok(())
    }

    fn fill(&mut self) -> Result<&[u8]> {
        if self.utf8_pos < self.utf8_buf.len() {
            return Ok(&self.utf8_buf[self.utf8_pos..]);
        }
        self.utf8_buf.clear();
        self.utf8_pos = 0;

        // A short read can end in the middle of a multi-byte code unit, so the decoder may
        // consume input without producing output. Keep reading until there is output or the
        // underlying reader reaches EOF; an empty result must mean EOF.
        while self.utf8_buf.is_empty() && !self.raw_eof {
            let chunk = self.reader.fill_buf()?;
            if chunk.is_empty() {
                self.raw_eof = true;
                if self.decoder.is_some() {
                    self.decode_raw_chunk(&[], true)?;
                }
                break;
            }

            let copy = chunk.to_vec();
            self.reader.consume(copy.len());
            if self.decoder.is_some() {
                self.decode_raw_chunk(&copy, false)?;
            } else {
                self.utf8_buf = copy;
            }
        }
        Ok(&self.utf8_buf[self.utf8_pos..])
    }

    fn ensure_len(&mut self, needed: usize) -> Result<&[u8]> {
        while self.utf8_buf.len() - self.utf8_pos < needed && !self.raw_eof {
            if self.utf8_pos > 0 {
                self.utf8_buf.drain(..self.utf8_pos);
                self.utf8_pos = 0;
            }
            let chunk = self.reader.fill_buf()?;
            if chunk.is_empty() {
                self.raw_eof = true;
                if self.decoder.is_some() {
                    self.decode_raw_chunk(&[], true)?;
                }
                break;
            }
            let copy = chunk.to_vec();
            self.reader.consume(copy.len());
            if self.decoder.is_some() {
                self.decode_raw_chunk(&copy, false)?;
            } else {
                self.utf8_buf.extend_from_slice(&copy);
            }
        }
        Ok(&self.utf8_buf[self.utf8_pos..])
    }

    pub(super) fn peek_byte(&mut self) -> Result<Option<u8>> {
        let buf = self.fill()?;
        Ok(buf.first().copied())
    }

    pub(super) fn starts_with(&mut self, prefix: &[u8]) -> Result<bool> {
        let buf = self.ensure_len(prefix.len())?;
        Ok(buf.starts_with(prefix))
    }

    pub(super) fn consume(&mut self, n: usize) -> Result<()> {
        let _ = self.ensure_len(n)?;
        if self.utf8_buf.len() - self.utf8_pos < n {
            return Err(Error::xml("unexpected EOF in XML stream"));
        }
        self.utf8_pos += n;
        Ok(())
    }

    pub(super) fn read_until_byte(&mut self, needle: u8, out: &mut Vec<u8>) -> Result<()> {
        loop {
            let buf = self.fill()?;
            if buf.is_empty() {
                return Ok(());
            }
            if let Some(pos) = memchr(needle, buf) {
                out.extend_from_slice(&buf[..pos]);
                self.utf8_pos += pos;
                return Ok(());
            }
            out.extend_from_slice(buf);
            self.utf8_pos = self.utf8_buf.len();
        }
    }

    pub(super) fn read_until_seq(&mut self, seq: &[u8], out: &mut Vec<u8>) -> Result<()> {
        debug_assert!(!seq.is_empty());
        let first = seq[0];
        loop {
            let buf = self.ensure_len(seq.len())?;
            if buf.len() < seq.len() {
                return Err(Error::xml(format!(
                    "unexpected EOF while searching for '{}'",
                    String::from_utf8_lossy(seq)
                )));
            }
            if let Some(pos) = memchr(first, buf) {
                if pos + seq.len() <= buf.len() {
                    if &buf[pos..pos + seq.len()] == seq {
                        out.extend_from_slice(&buf[..pos]);
                        self.utf8_pos += pos + seq.len();
                        return Ok(());
                    }
                    out.extend_from_slice(&buf[..=pos]);
                    self.utf8_pos += pos + 1;
                } else {
                    out.extend_from_slice(&buf[..pos]);
                    self.utf8_pos += pos;
                }
            } else {
                out.extend_from_slice(buf);
                self.utf8_pos = self.utf8_buf.len();
            }
        }
    }

    /// Reads the inside of a start tag up to the closing `>` (respecting quoted strings)
    /// and consumes the closing `>`.
    pub(super) fn read_tag_body(&mut self, out: &mut Vec<u8>) -> Result<()> {
        let mut quote: Option<u8> = None;
        loop {
            let buf = self.fill()?;
            if buf.is_empty() {
                return Err(Error::xml("unterminated XML start tag"));
            }
            if let Some(q) = quote {
                if let Some(pos) = memchr(q, buf) {
                    out.extend_from_slice(&buf[..=pos]);
                    self.utf8_pos += pos + 1;
                    quote = None;
                } else {
                    out.extend_from_slice(buf);
                    self.utf8_pos = self.utf8_buf.len();
                }
            } else {
                // Find the earliest of '>', '"', '\''.
                let gt = memchr(b'>', buf);
                let q = memchr2(b'"', b'\'', buf);
                match (gt, q) {
                    (Some(g), Some(qp)) if g < qp => {
                        out.extend_from_slice(&buf[..g]);
                        self.utf8_pos += g + 1;
                        return Ok(());
                    }
                    (Some(g), None) => {
                        out.extend_from_slice(&buf[..g]);
                        self.utf8_pos += g + 1;
                        return Ok(());
                    }
                    (_, Some(qp)) => {
                        quote = Some(buf[qp]);
                        out.extend_from_slice(&buf[..=qp]);
                        self.utf8_pos += qp + 1;
                    }
                    (None, None) => {
                        out.extend_from_slice(buf);
                        self.utf8_pos = self.utf8_buf.len();
                    }
                }
            }
        }
    }
}
