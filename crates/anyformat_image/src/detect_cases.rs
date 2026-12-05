// The detection samples of the image family: the leading bytes of a file of
// each format, and the format that `detect` returns for them.
//
// The tests of this crate and the tests of the `anyformat` crate include this
// file with `include!`. The include site must import `ImageFormat`.

/// Returns the detection samples of the image family.
pub(super) fn detect_cases() -> Vec<(Vec<u8>, ImageFormat)> {
    let cases: &[(&[u8], ImageFormat)] = &[
        (b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR", ImageFormat::Png),
        (b"\xff\xd8\xff\xe0\0\x10JFIF\0", ImageFormat::Jpeg),
        (b"GIF89a\x01\0\x01\0", ImageFormat::Gif),
        (b"RIFF\x1a\0\0\0WEBPVP8L", ImageFormat::Webp),
        (b"\0\0\0\x1cftypavif\0\0\0\0avifmif1miaf", ImageFormat::Avif),
        (b"\0\0\0\x18ftypmif1\0\0\0\0mif1heic", ImageFormat::Heic),
        (b"\xff\x0a\xfa\x7f", ImageFormat::JpegXl),
        (b"\x00\x00\x00\x0cJXL \x0d\x0a\x87\x0a", ImageFormat::JpegXl),
        (b"II*\0\x08\0\0\0", ImageFormat::Tiff),
        (b"MM\0+\0\x08\0\0", ImageFormat::Tiff),
        (
            b"BM\x46\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0",
            ImageFormat::Bmp,
        ),
        (b"\0\0\x01\0\x01\0\x10\x10", ImageFormat::Ico),
        (b"qoif\0\0\0\x01\0\0\0\x01\x04\0", ImageFormat::Qoi),
    ];
    cases
        .iter()
        .map(|(data, format)| (data.to_vec(), *format))
        .collect()
}
