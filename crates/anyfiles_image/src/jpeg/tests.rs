use anyfiles::source::CountingSource;

use super::*;
use crate::codec::{
    EncodeOptions, ReadInfoOptions, decode as decode_any, encode as encode_any, read_info_source,
};
use crate::error::Dimensions;
use jpeg_encoder::ColorType;

/// An opaque image with smooth gradients, which JPEG keeps well.
fn gradient(width: u32, height: u32) -> RawImage {
    let mut data = Vec::new();
    for y in 0..height {
        for x in 0..width {
            data.extend_from_slice(&[(x * 255 / width) as u8, (y * 255 / height) as u8, 128, 255]);
        }
    }
    RawImage::new(width, height, PixelFormat::Rgba8, data).unwrap()
}

fn encode_jpeg(image: &RawImage, options: JpegEncodeOptions) -> Vec<u8> {
    encode_any(image.as_ref(), &EncodeOptions::Jpeg(options)).unwrap()
}

fn decode_jpeg(data: &[u8]) -> DecodedImage {
    decode_any(data, &DecodeOptions::default()).unwrap()
}

/// The largest difference of a sample of two images.
fn max_difference(a: &RawImage, b: &RawImage) -> u8 {
    assert_eq!(a.dimensions(), b.dimensions());
    a.data()
        .iter()
        .zip(b.data())
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap()
}

/// Inserts a segment after the SOI marker.
fn with_segment(jpeg: &[u8], marker: u8, payload: &[u8]) -> Vec<u8> {
    let mut data = jpeg[..2].to_vec();
    data.extend_from_slice(&[0xff, marker]);
    data.extend_from_slice(&(payload.len() as u16 + 2).to_be_bytes());
    data.extend_from_slice(payload);
    data.extend_from_slice(&jpeg[2..]);
    data
}

#[test]
fn round_trips_rgb() {
    let image = gradient(37, 21);
    for chroma_subsampling in JpegChromaSubsampling::ALL {
        for progressive in [false, true] {
            let options = JpegEncodeOptions {
                quality: 95,
                progressive,
                chroma_subsampling: *chroma_subsampling,
                ..JpegEncodeOptions::default()
            };
            let decoded = decode_jpeg(&encode_jpeg(&image, options));
            let difference = max_difference(&decoded.image, &image);
            assert!(
                difference <= 8,
                "{chroma_subsampling:?} {progressive}: {difference}"
            );
            assert_eq!(decoded.info.format, ImageFormat::Jpeg);
            assert!(!decoded.info.has_alpha);
            assert_eq!(decoded.info.frame_count, 1);
            assert_eq!(
                decoded.info.jpeg(),
                Some(&JpegDetails {
                    progressive,
                    color_space: JpegColorSpace::YCbCr,
                })
            );
            assert_eq!(decoded.info.png(), None);
        }
    }
}

#[test]
fn encodes_every_quality() {
    let image = gradient(16, 16);
    let mut sizes = Vec::new();
    for quality in [1, 50, 100] {
        let options = JpegEncodeOptions {
            quality,
            ..JpegEncodeOptions::default()
        };
        let data = encode_jpeg(&image, options);
        let decoded = decode_jpeg(&data);
        assert_eq!(decoded.image.dimensions(), image.dimensions());
        sizes.push(data.len());
    }
    assert!(sizes.is_sorted(), "{sizes:?}");
}

#[test]
fn encodes_gray() {
    let image = gradient(9, 5);
    let options = JpegEncodeOptions {
        color_type: JpegEncodeColorType::Gray,
        quality: 100,
        ..JpegEncodeOptions::default()
    };
    let decoded = decode_jpeg(&encode_jpeg(&image, options));
    assert_eq!(
        decoded.info.jpeg().unwrap().color_space,
        JpegColorSpace::Gray
    );
    for (pixel, source) in decoded
        .image
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(image.data().as_chunks::<4>().0)
    {
        assert_eq!(pixel[0], pixel[1]);
        assert_eq!(pixel[1], pixel[2]);
        assert_eq!(pixel[3], 255);
        let expected = crate::color::gray(source[0], source[1], source[2]);
        assert!(pixel[0].abs_diff(expected) <= 2, "{pixel:?} {expected}");
    }
}

#[test]
fn flattens_alpha_like_the_png_encoder() {
    let image = RawImage::new(1, 1, PixelFormat::Rgba8, vec![200, 100, 0, 128]).unwrap();
    let options = JpegEncodeOptions {
        quality: 100,
        chroma_subsampling: JpegChromaSubsampling::Ratio444,
        background: Some([0, 0, 255]),
        ..JpegEncodeOptions::default()
    };
    let decoded = decode_jpeg(&encode_jpeg(&image, options));
    // round((1 - 128/255) * bg + 128/255 * c) is [100, 50, 127].
    for (actual, expected) in decoded.image.data().iter().zip([100, 50, 127, 255]) {
        assert!(actual.abs_diff(expected) <= 2, "{:?}", decoded.image.data());
    }
}

#[test]
fn rejects_bad_options_and_sizes() {
    let image = gradient(2, 2);
    for quality in [0, 101] {
        let options = JpegEncodeOptions {
            quality,
            ..JpegEncodeOptions::default()
        };
        let error = encode_any(image.as_ref(), &EncodeOptions::Jpeg(options)).unwrap_err();
        assert_eq!(error.code(), "ERR_INVALID_ARG_VALUE", "{error}");
    }

    let wide = RawImage::new(70_000, 1, PixelFormat::Rgba8, vec![0; 280_000]).unwrap();
    let error = encode_any(
        wide.as_ref(),
        &EncodeOptions::Jpeg(JpegEncodeOptions::default()),
    )
    .unwrap_err();
    assert_eq!(error.code(), "ERR_IMAGE_ENCODE", "{error}");
}

/// Encodes `image` as [`encode`] does, but with `Encoder::encode` of
/// `jpeg-encoder` and its own input types.
fn encode_with_jpeg_encoder(image: &RawImage, options: &JpegEncodeOptions) -> Vec<u8> {
    let gray = options.color_type == JpegEncodeColorType::Gray;
    let samples = flatten(image.data(), options.background.unwrap_or(WHITE), gray);
    let color_type = if gray {
        ColorType::Luma
    } else {
        ColorType::Rgb
    };
    let mut data = Vec::new();
    let mut encoder = Encoder::new(&mut data, options.quality);
    encoder.set_progressive(options.progressive);
    encoder.set_sampling_factor(options.chroma_subsampling.sampling_factor());
    encoder.set_chroma_subsampling_method(ChromaSubsamplingMethod::Average);
    let width = u16::try_from(image.width()).unwrap();
    let height = u16::try_from(image.height()).unwrap();
    encoder.encode(&samples, width, height, color_type).unwrap();
    data
}

#[test]
fn matches_the_input_types_of_jpeg_encoder() {
    // Widths and heights below, at, and above the multiples of 8 and
    // 16 of the blocks and of the conversion chunks.
    let sizes = [
        (1, 1),
        (7, 5),
        (8, 8),
        (16, 16),
        (17, 9),
        (33, 31),
        (48, 2),
        (70, 23),
    ];
    let mut state = 0x1234_5678_u32;
    for (width, height) in sizes {
        let data = (0..width * height * 4)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as u8
            })
            .collect();
        let image = RawImage::new(width, height, PixelFormat::Rgba8, data).unwrap();
        for &color_type in JpegEncodeColorType::ALL {
            for &chroma_subsampling in JpegChromaSubsampling::ALL {
                for progressive in [false, true] {
                    for quality in [1, 75, 100] {
                        let options = JpegEncodeOptions {
                            quality,
                            progressive,
                            chroma_subsampling,
                            color_type,
                            background: Some([10, 200, 90]),
                        };
                        assert!(
                            encode_jpeg(&image, options.clone())
                                == encode_with_jpeg_encoder(&image, &options),
                            "{width}x{height} {options:?}"
                        );
                    }
                }
            }
        }
    }
}

/// Encodes 8x8 samples of `color_type` with `jpeg-encoder`, which can
/// write the color spaces that [`encode`] does not.
fn encode_samples(samples: &[u8], color_type: ColorType) -> Vec<u8> {
    let mut data = Vec::new();
    let mut encoder = Encoder::new(&mut data, 100);
    encoder.set_sampling_factor(SamplingFactor::R_4_4_4);
    encoder.encode(samples, 8, 8, color_type).unwrap();
    data
}

#[test]
fn decodes_every_color_space() {
    // Red and white pixels in turn, so that a wrong pixel size or row
    // length moves the colors.
    let red = [255, 0, 0];
    let white = [255, 255, 255];
    let expected = |index: usize| if index.is_multiple_of(2) { red } else { white };
    let cmyk = [[0u8, 255, 255, 0], [0, 0, 0, 0]].repeat(32).concat();
    let rgb = [red, white].repeat(32).concat();
    // An Adobe segment with transform 0 makes the decoder use the three
    // samples as RGB.
    let adobe_rgb = with_segment(
        &encode_samples(&rgb, ColorType::Ycbcr),
        0xee,
        b"Adobe\0\x64\0\0\0\0\0",
    );
    let files = [
        ("cmyk", encode_samples(&cmyk, ColorType::Cmyk)),
        ("ycck", encode_samples(&cmyk, ColorType::CmykAsYcck)),
        ("rgb", adobe_rgb),
    ];
    for (name, data) in files {
        let decoded = decode_jpeg(&data);
        let color_space = decoded.info.jpeg().unwrap().color_space;
        assert_eq!(color_space.as_str(), name);
        assert_eq!(read_info(&data).unwrap(), decoded.info, "{name}");
        let pixels = decoded.image.data().as_chunks::<4>().0;
        assert_eq!(pixels.len(), 64, "{name}");
        for (index, pixel) in pixels.iter().enumerate() {
            let close = pixel[..3]
                .iter()
                .zip(expected(index))
                .all(|(actual, expected)| actual.abs_diff(expected) <= 8);
            assert!(close && pixel[3] == 255, "{name} {index}: {pixel:?}");
        }
    }
}

/// Checks that the RGBA output of the decoder for YCbCr and grayscale
/// files has the samples of its RGB output.
#[test]
fn decodes_rgba_as_rgb() {
    let mut files = Vec::new();
    for (width, height) in [(1, 1), (7, 5), (17, 9), (33, 31), (64, 48)] {
        let image = gradient(width, height);
        for &chroma_subsampling in JpegChromaSubsampling::ALL {
            for progressive in [false, true] {
                for color_type in [JpegEncodeColorType::Rgb, JpegEncodeColorType::Gray] {
                    let options = JpegEncodeOptions {
                        quality: 90,
                        progressive,
                        chroma_subsampling,
                        color_type,
                        ..JpegEncodeOptions::default()
                    };
                    files.push(encode_jpeg(&image, options));
                }
            }
        }
    }
    for data in files {
        let mut decoder = jpeg_decoder(&data);
        decoder.decode_headers().unwrap();
        let mut expected = vec![0; decoder.output_buffer_size().unwrap() / 3 * 4];
        decoder.decode_into(&mut expected).unwrap();
        add_alpha(&mut expected);
        assert_eq!(decode_jpeg(&data).image.data(), expected);
    }
}

#[test]
fn applies_exif_orientation() {
    let image = RawImage::new(
        2,
        1,
        PixelFormat::Rgba8,
        vec![0, 0, 0, 255, 255, 255, 255, 255],
    )
    .unwrap();
    let options = JpegEncodeOptions {
        quality: 100,
        chroma_subsampling: JpegChromaSubsampling::Ratio444,
        ..JpegEncodeOptions::default()
    };
    let jpeg = encode_jpeg(&image, options);
    let exif = b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
    let data = with_segment(&jpeg, 0xe1, exif);

    let decoded = decode_jpeg(&data);
    assert_eq!(decoded.info.orientation, 6);
    assert_eq!(
        decoded.image.dimensions(),
        Dimensions {
            width: 1,
            height: 2
        }
    );
    // Orientation 6 rotates clockwise, so the left pixel goes to the top.
    let samples = decoded.image.data();
    assert!(samples[0] < 30 && samples[4] > 225, "{samples:?}");

    let options = DecodeOptions {
        orientation: Orientation::Ignore,
        ..DecodeOptions::default()
    };
    let decoded = decode_any(&data, &options).unwrap();
    assert_eq!(
        decoded.image.dimensions(),
        Dimensions {
            width: 2,
            height: 1
        }
    );
}

#[test]
fn finds_an_icc_profile() {
    let jpeg = encode_jpeg(&gradient(8, 8), JpegEncodeOptions::default());
    assert!(!read_info(&jpeg).unwrap().has_icc_profile);
    let data = with_segment(&jpeg, 0xe2, b"ICC_PROFILE\0\x01\x01profile");
    assert!(read_info(&data).unwrap().has_icc_profile);
}

#[test]
fn source_decode_stops_after_an_unsupported_jpeg_header() {
    let mut jpeg = encode_jpeg(&gradient(300, 200), JpegEncodeOptions::default());
    let options = DecodeOptions::default();
    let actual = crate::codec::decode_source(&mut jpeg.as_slice(), &options).unwrap();
    assert_eq!(actual, decode_any(&jpeg, &options));

    let sof = jpeg
        .windows(2)
        .position(|bytes| bytes == [0xff, 0xc0])
        .unwrap();
    jpeg[sof + 1] = 0xc3;
    let expected = decode_any(&jpeg, &options).unwrap_err();
    let mut source = CountingSource::new(jpeg.as_slice());
    let actual = crate::codec::decode_source(&mut source, &options).unwrap();
    assert_eq!(actual, Err(expected));
    assert!(source.end() < jpeg.len() as u64);
}

#[test]
fn reads_info_from_the_headers_only() {
    let jpeg = encode_jpeg(&gradient(300, 200), JpegEncodeOptions::default());
    let sos = jpeg
        .windows(2)
        .position(|bytes| bytes == [0xff, 0xda])
        .unwrap();
    let sos_end = sos + 2 + usize::from(u16::from_be_bytes([jpeg[sos + 2], jpeg[sos + 3]]));
    let info = read_info(&jpeg[..sos_end]).unwrap();
    assert_eq!((info.width, info.height), (300, 200));

    let mut source = CountingSource::new(jpeg.as_slice());
    let actual = read_info_source(&mut source, &ReadInfoOptions::default()).unwrap();
    assert_eq!(actual, Ok(info));
    assert_eq!(source.end(), sos_end as u64);

    // A format that the options exclude needs only the leading bytes.
    let mut source = CountingSource::new(jpeg.as_slice());
    let options = ReadInfoOptions {
        formats: Some(vec![ImageFormat::Png]),
    };
    let result = read_info_source(&mut source, &options).unwrap();
    assert!(
        matches!(result, Err(ImageError::UnsupportedFormat { .. })),
        "{result:?}"
    );
    assert!(source.end() < sos_end as u64, "{}", source.end());
}

/// Runs [`read_info_source`] on `data`, checks that the result is the
/// result of [`read_info`], and returns the number of bytes it read.
fn source_read_len(data: &[u8]) -> u64 {
    let mut source = CountingSource::new(data);
    let actual = read_info_source(&mut source, &ReadInfoOptions::default()).unwrap();
    assert_eq!(
        actual,
        crate::codec::read_info(data, &ReadInfoOptions::default())
    );
    source.end()
}

#[test]
fn read_to_scan_handles_unusual_bytes_between_segments() {
    let jpeg = encode_jpeg(&gradient(8, 8), JpegEncodeOptions::default());
    let sos = jpeg
        .windows(2)
        .position(|bytes| bytes == [0xff, 0xda])
        .unwrap();
    let sos_end = sos + 2 + usize::from(u16::from_be_bytes([jpeg[sos + 2], jpeg[sos + 3]]));
    let with = |at: usize, bytes: &[u8]| {
        let mut data = jpeg[..at].to_vec();
        data.extend_from_slice(bytes);
        data.extend_from_slice(&jpeg[at..]);
        data
    };

    // Fill bytes before a marker are valid, so the reads still stop at
    // the end of the SOS header.
    assert_eq!(
        source_read_len(&with(sos, b"\xff\xff\xff\xff")),
        sos_end as u64 + 4
    );
    assert_eq!(source_read_len(&with(2, b"\xff\xff")), sos_end as u64 + 2);

    // Other bytes between segments, and a segment length of 0 or 1. The
    // decoder rejects them with the same error as for the whole input.
    let stray = with(sos, b"ab");
    assert_eq!(source_read_len(&stray), stray.len() as u64);
    for length in [0u8, 1] {
        let mut data = jpeg.clone();
        data[sos + 2..sos + 4].copy_from_slice(&[0, length]);
        assert_eq!(source_read_len(&data), data.len() as u64);
    }

    // EOI before a scan.
    source_read_len(b"\xff\xd8\xff\xd9rest");
}

#[test]
fn reports_decode_errors() {
    let jpeg = encode_jpeg(&gradient(9, 4), JpegEncodeOptions::default());
    for data in [&jpeg[..20], b"\xff\xd8\xff\xc0\0\x02garbage".as_slice()] {
        let result = decode_any(data, &DecodeOptions::default());
        assert!(
            matches!(result, Err(ImageError::Decode { .. })),
            "{result:?}"
        );
    }
}

#[test]
fn rejects_truncated_files() {
    for progressive in [false, true] {
        let options = JpegEncodeOptions {
            progressive,
            ..JpegEncodeOptions::default()
        };
        let jpeg = encode_jpeg(&gradient(64, 64), options);
        let sos = jpeg
            .windows(2)
            .position(|bytes| bytes == [0xff, 0xda])
            .unwrap();
        let sos_end = sos + 2 + usize::from(u16::from_be_bytes([jpeg[sos + 2], jpeg[sos + 3]]));
        for data in [
            &jpeg[..sos_end],
            &jpeg[..jpeg.len() / 2],
            &jpeg[..jpeg.len() - 8],
            &jpeg[..jpeg.len() - 2],
        ] {
            let result = decode_any(data, &DecodeOptions::default());
            assert!(
                matches!(result, Err(ImageError::Decode { .. })),
                "{progressive} {}: {result:?}",
                data.len()
            );
        }
    }
}

#[test]
fn accepts_data_after_the_eoi_marker() {
    let jpeg = encode_jpeg(&gradient(16, 16), JpegEncodeOptions::default());
    let mut data = jpeg.clone();
    data.extend_from_slice(b"trailer");
    assert_eq!(decode_jpeg(&data).image, decode_jpeg(&jpeg).image);
}

#[test]
fn enforces_the_pixel_limit() {
    let data = encode_jpeg(&gradient(9, 4), JpegEncodeOptions::default());
    let options = DecodeOptions {
        max_pixels: 35,
        ..DecodeOptions::default()
    };
    assert!(matches!(
        decode_any(&data, &options),
        Err(ImageError::Limit { max_pixels: 35, .. })
    ));
}
