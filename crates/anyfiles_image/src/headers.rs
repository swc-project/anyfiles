//! Metadata for formats without a pixel decoder. GIF89a, WebP RIFF, and QOI
//! each describe the canvas independently of the compressed pixels.

use std::io;

use anyfiles::source::{ByteSource, MAX_PREFIX_LEN};

use crate::orientation::parse_exif_orientation;
use crate::{FormatDetails, ImageError, ImageFormat, ImageInfo};

enum Error {
    Io(io::Error),
    Invalid(&'static str),
}

use Error::Invalid;

// Buffer nearby block headers, but seek past large WebP payloads. Count the
// actual bytes read, not the distance to the last chunk.
struct Reader<'a, S: ?Sized> {
    source: &'a mut S,
    pos: u64,
    end: u64,
    budget: u64,
    buf: [u8; 4096],
    start: u64,
    len: usize,
}

impl<S: ByteSource + ?Sized> Reader<'_, S> {
    fn skip(&mut self, n: u64) -> Result<(), Error> {
        if n > self.end - self.pos {
            return Err(Invalid("truncated block"));
        }
        self.pos += n;
        Ok(())
    }

    fn copy(&mut self, mut out: &mut [u8]) -> Result<(), Error> {
        while !out.is_empty() {
            if self.pos >= self.start + self.len as u64 {
                let n = self
                    .budget
                    .min(self.end - self.pos)
                    .min(self.buf.len() as u64) as usize;
                if n == 0 {
                    return Err(Invalid("truncated header or metadata read limit exceeded"));
                }
                self.start = self.pos;
                self.len = self
                    .source
                    .read_at(self.pos, &mut self.buf[..n])
                    .map_err(Error::Io)?;
                if self.len == 0 || self.len > n {
                    return Err(Invalid("invalid header read length"));
                }
                self.budget -= self.len as u64;
            }
            let bytes = &self.buf[(self.pos - self.start) as usize..self.len];
            let n = bytes.len().min(out.len());
            out[..n].copy_from_slice(&bytes[..n]);
            self.skip(n as u64)?;
            out = &mut out[n..];
        }
        Ok(())
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let mut bytes = [0; N];
        self.copy(&mut bytes)?;
        Ok(bytes)
    }

    fn byte(&mut self) -> Result<u8, Error> {
        Ok(self.take::<1>()?[0])
    }

    fn table(&mut self, flags: u8) -> Result<(), Error> {
        if flags & 0x80 != 0 {
            self.skip(6 << (flags & 7))?;
        }
        Ok(())
    }

    fn sub_blocks(&mut self) -> Result<(), Error> {
        loop {
            let len = self.byte()?;
            if len == 0 {
                return Ok(());
            }
            self.skip(len.into())?;
        }
    }

    fn gif(&mut self, info: &mut ImageInfo) -> Result<(), Error> {
        self.skip(6)?;
        info.width = u16::from_le_bytes(self.take()?).into();
        info.height = u16::from_le_bytes(self.take()?).into();
        let flags = self.byte()?;
        self.skip(2)?;
        self.table(flags)?;
        let mut transparent = false;
        loop {
            match self.byte()? {
                0x3b => return Ok(()),
                0x2c => {
                    self.skip(4)?;
                    let width = u16::from_le_bytes(self.take()?);
                    let height = u16::from_le_bytes(self.take()?);
                    if width == 0 || height == 0 {
                        return Err(Invalid("empty GIF frame"));
                    }
                    let flags = self.byte()?;
                    self.table(flags)?;
                    self.skip(1)?; // LZW minimum code size
                    self.sub_blocks()?;
                    info.frame_count = info
                        .frame_count
                        .checked_add(1)
                        .ok_or(Invalid("too many GIF frames"))?;
                    info.has_alpha |= transparent;
                    transparent = false;
                }
                0x21 => match self.byte()? {
                    0xf9 => {
                        let [4, flags, _, _, _, 0] = self.take()? else {
                            return Err(Invalid("invalid graphic control extension"));
                        };
                        transparent = flags & 1 != 0;
                    }
                    0xff => {
                        if self.byte()? != 11 {
                            return Err(Invalid("invalid application extension"));
                        }
                        info.has_icc_profile |= &self.take::<11>()? == b"ICCRGBG1012";
                        self.sub_blocks()?;
                    }
                    label => {
                        if label == 1 {
                            transparent = false;
                        } // Plain text consumes the control extension.
                        self.sub_blocks()?;
                    }
                },
                _ => return Err(Invalid("invalid GIF block")),
            }
        }
    }

    fn webp(&mut self, info: &mut ImageInfo) -> Result<(), Error> {
        self.skip(4)?;
        let end = 8 + u64::from(u32::from_le_bytes(self.take()?));
        if end < 12 || end > self.end {
            return Err(Invalid("invalid RIFF length"));
        }
        self.end = end;
        self.skip(4)?;
        let mut animated = false;
        while self.pos < end {
            let kind = self.take::<4>()?;
            let size = u64::from(u32::from_le_bytes(self.take()?));
            let next = self.pos + size + (size & 1);
            if next > end {
                return Err(Invalid("truncated WebP chunk"));
            }
            match &kind {
                b"VP8X" => {
                    if size < 10 || info.width != 0 {
                        return Err(Invalid("invalid extended header"));
                    }
                    let flags = self.byte()?;
                    self.skip(3)?;
                    let [a, b, c] = self.take()?;
                    info.width = u32::from_le_bytes([a, b, c, 0]) + 1;
                    let [a, b, c] = self.take()?;
                    info.height = u32::from_le_bytes([a, b, c, 0]) + 1;
                    info.has_alpha = flags & 0x10 != 0;
                    animated = flags & 2 != 0;
                }
                b"VP8 " | b"VP8L" => {
                    if animated || info.frame_count != 0 {
                        return Err(Invalid("unexpected still image"));
                    }
                    let (width, height) = if &kind == b"VP8L" {
                        if size < 5 || self.byte()? != 0x2f {
                            return Err(Invalid("invalid lossless header"));
                        }
                        let bits = u32::from_le_bytes(self.take()?);
                        if bits >> 29 != 0 {
                            return Err(Invalid("unknown lossless version"));
                        }
                        info.has_alpha |= bits & (1 << 28) != 0;
                        ((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1)
                    } else {
                        if size < 10 || self.byte()? & 1 != 0 {
                            return Err(Invalid("invalid key frame"));
                        }
                        self.skip(2)?;
                        if self.take::<3>()? != [0x9d, 0x01, 0x2a] {
                            return Err(Invalid("invalid key frame signature"));
                        }
                        (
                            u32::from(u16::from_le_bytes(self.take()?) & 0x3fff),
                            u32::from(u16::from_le_bytes(self.take()?) & 0x3fff),
                        )
                    };
                    if info.width != 0 && (info.width, info.height) != (width, height) {
                        return Err(Invalid("inconsistent WebP dimensions"));
                    }
                    info.width = width;
                    info.height = height;
                    info.frame_count = 1;
                }
                b"ANMF" => {
                    if !animated || size < 16 {
                        return Err(Invalid("invalid animation frame"));
                    }
                    info.frame_count += 1; // The RIFF length bounds the number of chunks.
                }
                b"ALPH" => info.has_alpha = true,
                b"ICCP" => info.has_icc_profile = size > 0,
                b"EXIF" => {
                    if size > MAX_PREFIX_LEN as u64 {
                        return Err(Invalid("EXIF chunk exceeds 16 MiB"));
                    }
                    let mut exif = vec![0; size as usize];
                    self.copy(&mut exif)?;
                    info.orientation = parse_exif_orientation(&exif).unwrap_or(1);
                }
                _ => {}
            }
            self.skip(next - self.pos)?;
        }
        Ok(())
    }

    fn qoi(&mut self, info: &mut ImageInfo) -> Result<(), Error> {
        self.skip(4)?;
        info.width = u32::from_be_bytes(self.take()?);
        info.height = u32::from_be_bytes(self.take()?);
        let [channels, space] = self.take()?;
        if !matches!(channels, 3 | 4) || space > 1 {
            return Err(Invalid("invalid QOI header"));
        }
        info.has_alpha = channels == 4;
        info.frame_count = 1;
        Ok(())
    }
}

pub(super) fn read<S: ByteSource + ?Sized>(
    source: &mut S,
    format: ImageFormat,
    prefix: &[u8],
    budget: u64,
) -> io::Result<Result<ImageInfo, ImageError>> {
    let mut reader = Reader {
        pos: 0,
        end: source.len(),
        source,
        budget,
        buf: [0; 4096],
        start: 0,
        len: prefix.len().min(4096),
    };
    reader.buf[..reader.len].copy_from_slice(&prefix[..reader.len]);
    let mut info = ImageInfo {
        format,
        width: 0,
        height: 0,
        has_alpha: false,
        frame_count: 0,
        orientation: 1,
        has_icc_profile: false,
        details: FormatDetails::Other,
    };
    let parsed = match format {
        ImageFormat::Gif => reader.gif(&mut info),
        ImageFormat::Webp => reader.webp(&mut info),
        ImageFormat::Qoi => reader.qoi(&mut info),
        _ => Err(Invalid("unexpected format")),
    };
    let message = match parsed {
        Ok(()) if info.width != 0 && info.height != 0 && info.frame_count != 0 => {
            return Ok(Ok(info));
        }
        Ok(()) => "missing image or empty canvas",
        Err(Error::Io(e)) => return Err(e),
        Err(Invalid(message)) => message,
    };
    Ok(Err(ImageError::Decode {
        format,
        message: message.into(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ReadInfoOptions, read_info, read_info_source};
    use anyfiles::source::CountingSource;

    fn inspect(data: &[u8]) -> ImageInfo {
        let options = ReadInfoOptions::default();
        let info = read_info(data, &options).unwrap();
        let mut source = CountingSource::new(data);
        assert_eq!(
            read_info_source(&mut source, &options).unwrap().unwrap(),
            info
        );
        assert!(source.bytes_read() <= 16384);
        info
    }

    fn webp(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let mut bytes = b"RIFF\0\0\0\0WEBP".to_vec();
        for &(kind, data) in chunks {
            bytes.extend_from_slice(kind);
            bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
            bytes.extend_from_slice(data);
            if data.len() & 1 != 0 {
                bytes.push(0);
            }
        }
        let len = (bytes.len() - 8) as u32;
        bytes[4..8].copy_from_slice(&len.to_le_bytes());
        bytes
    }

    #[test]
    fn gif_counts_descriptors_not_bytes_inside_data() {
        let mut gif = b"GIF89a\x02\0\x03\0\x80\0\0\0\0\0\xff\xff\xff".to_vec();
        gif.extend_from_slice(b"!\xff\x0bICCRGBG1012\x01x\0!\xfe\x03,;!\0");
        let frame = b",\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0";
        gif.extend_from_slice(frame);
        gif.extend_from_slice(b"!\xf9\x04\x01\0\0\0\0");
        gif.extend_from_slice(frame);
        gif.push(0x3b);
        let info = inspect(&gif);
        assert_eq!((info.width, info.height, info.frame_count), (2, 3, 2));
        assert!(info.has_alpha && info.has_icc_profile);
        for end in 0..gif.len() {
            assert!(read_info(&gif[..end], &ReadInfoOptions::default()).is_err());
        }
    }

    #[test]
    fn webp_reads_still_and_animated_headers() {
        let lossless = webp(&[(b"VP8L", b"\x2f\x01\x80\0\x10")]);
        let info = inspect(&lossless);
        assert_eq!(
            (info.width, info.height, info.frame_count, info.has_alpha),
            (2, 3, 1, true)
        );
        let lossy = webp(&[(b"VP8 ", b"\0\0\0\x9d\x01\x2a\x07\0\x09\0")]);
        let info = inspect(&lossy);
        assert_eq!((info.width, info.height, info.has_alpha), (7, 9, false));
        let animated = webp(&[
            (b"VP8X", b"\x3a\0\0\0\x02\0\0\x03\0\0"),
            (b"ICCP", b"odd"),
            (b"ANIM", &[0; 6]),
            (b"ANMF", &vec![0; 1 << 20]),
            (b"ANMF", &[0; 16]),
            (
                b"EXIF",
                b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0",
            ),
        ]);
        let info = inspect(&animated);
        assert_eq!(
            (info.width, info.height, info.frame_count, info.orientation),
            (3, 4, 2, 6)
        );
        assert!(info.has_alpha && info.has_icc_profile);
        for end in 0..lossless.len() {
            assert!(read_info(&lossless[..end], &ReadInfoOptions::default()).is_err());
        }
        assert!(read_info(&webp(&[(b"VP8L", b"\x2f")]), &ReadInfoOptions::default()).is_err());
    }

    #[test]
    fn qoi_validates_the_header_and_honors_the_allowlist() {
        let mut header = *b"qoif\0\0\x01\0\0\0\0\x03\x03\x01";
        let info = inspect(&header);
        assert_eq!((info.width, info.height, info.has_alpha), (256, 3, false));
        let options = ReadInfoOptions {
            formats: Some(vec![ImageFormat::Png]),
        };
        assert!(matches!(
            read_info(&header, &options),
            Err(ImageError::UnsupportedFormat { .. })
        ));
        for (index, value) in [(12, 2), (13, 2), (6, 0)] {
            let mut bad = header;
            bad[index] = value;
            assert!(matches!(
                read_info(&bad, &ReadInfoOptions::default()),
                Err(ImageError::Decode { .. })
            ));
        }
        header[12] = 4;
        assert!(inspect(&header).has_alpha);
    }
}
