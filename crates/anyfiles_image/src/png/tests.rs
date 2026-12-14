use super::decode::*;
use super::encode::*;
use super::*;
use crate::codec::{
    DecodeOptions, DecodedImage, EncodeOptions, Orientation, ReadInfoOptions, decode as decode_any,
    encode as encode_any,
};
use crate::error::{Dimensions, ImageError};
use crate::palette::IndexedImage;
use crate::raw::{PixelFormat, RawImage};

fn rgba_image(width: u32, height: u32, seed: u32) -> RawImage {
    let mut state = seed;
    let data = (0..width * height * 4)
        .map(|_| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) as u8
        })
        .collect();
    RawImage::new(width, height, PixelFormat::Rgba8, data).unwrap()
}

fn encode_png(image: &RawImage, options: PngEncodeOptions) -> Vec<u8> {
    encode_any(image.as_ref(), &EncodeOptions::Png(options)).unwrap()
}

fn decode_png(data: &[u8]) -> DecodedImage {
    decode_any(data, &DecodeOptions::default()).unwrap()
}

#[test]
fn round_trips_rgba() {
    // The large image has several zlib chunks and filter bands.
    for image in [rgba_image(13, 7, 1), rgba_image(700, 300, 2)] {
        for compression in PngCompression::ALL {
            let data = encode_png(
                &image,
                PngEncodeOptions {
                    compression: *compression,
                    ..PngEncodeOptions::default()
                },
            );
            let decoded = decode_png(&data);
            assert_eq!(decoded.image, image, "{compression:?}");
            let details = decoded.info.png().unwrap();
            assert_eq!(details.color_type, PngColorType::Rgba);
            assert_eq!(details.bit_depth, 8);
            assert!(decoded.info.has_alpha);
        }
    }
}

#[test]
fn round_trips_every_filter() {
    let image = rgba_image(31, 9, 3);
    for filter in PngFilter::ALL {
        for color_type in [PngEncodeColorType::Rgba, PngEncodeColorType::GrayAlpha] {
            let options = PngEncodeOptions {
                color_type: Some(color_type),
                filter: Some(*filter),
                ..PngEncodeOptions::default()
            };
            let decoded = decode_png(&encode_png(&image, options.clone()));
            let expected = decode_png(&encode_png(
                &image,
                PngEncodeOptions {
                    filter: Some(PngFilter::None),
                    ..options
                },
            ));
            assert_eq!(decoded.image, expected.image, "{filter:?} {color_type:?}");
        }
    }
}

#[test]
fn auto_color_type_is_lossless() {
    let opaque_gray = RawImage::new(
        3,
        1,
        PixelFormat::Rgba8,
        vec![1, 1, 1, 255, 2, 2, 2, 255, 3, 3, 3, 255],
    )
    .unwrap();
    let few_colors = RawImage::new(
        5,
        2,
        PixelFormat::Rgba8,
        [[255, 0, 0, 255], [0, 0, 255, 128], [0, 255, 0, 255]]
            .iter()
            .cycle()
            .take(10)
            .flatten()
            .copied()
            .collect(),
    )
    .unwrap();
    let many_colors = rgba_image(40, 40, 2);
    let gray_alpha = RawImage::new(
        20,
        20,
        PixelFormat::Rgba8,
        (0..400usize)
            .flat_map(|i| {
                let g = (i % 256) as u8;
                let a = ((i * 7) % 255) as u8;
                [g, g, g, a]
            })
            .collect(),
    )
    .unwrap();
    let opaque_rgb = RawImage::new(
        20,
        20,
        PixelFormat::Rgba8,
        (0..400usize)
            .flat_map(|i| [(i % 256) as u8, ((i * 3) % 256) as u8, (i / 2) as u8, 255])
            .collect(),
    )
    .unwrap();
    let cases = [
        (&opaque_gray, PngColorType::Gray),
        (&few_colors, PngColorType::Indexed),
        (&gray_alpha, PngColorType::GrayAlpha),
        (&opaque_rgb, PngColorType::Rgb),
        (&many_colors, PngColorType::Rgba),
    ];
    for (image, color_type) in cases {
        let data = encode_png(
            image,
            PngEncodeOptions {
                color_type: Some(PngEncodeColorType::Auto),
                ..PngEncodeOptions::default()
            },
        );
        let decoded = decode_png(&data);
        assert_eq!(&decoded.image, image);
        assert_eq!(decoded.info.png().unwrap().color_type, color_type);
    }
}

/// The data of the first chunk of type `kind` in a PNG file.
fn find_chunk<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    let mut rest = &data[8..];
    while rest.len() >= 12 {
        let len = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        if &rest[4..8] == kind {
            return Some(&rest[8..8 + len]);
        }
        rest = &rest[12 + len..];
    }
    None
}

#[test]
fn puts_the_transparent_colors_first_in_the_palette() {
    let pixels: [[u8; 4]; 6] = [
        [10, 20, 30, 255],
        [40, 50, 60, 0],
        [70, 80, 90, 255],
        [1, 2, 3, 128],
        [10, 20, 30, 255],
        [4, 5, 6, 7],
    ];
    let image = RawImage::new(3, 2, PixelFormat::Rgba8, pixels.as_flattened().to_vec()).unwrap();
    let options = PngEncodeOptions {
        color_type: Some(PngEncodeColorType::Auto),
        ..PngEncodeOptions::default()
    };
    let data = encode_png(&image, options);
    // The transparent colors, then the opaque colors, each in the order
    // of their first pixel.
    assert_eq!(
        find_chunk(&data, b"PLTE"),
        Some(&[40, 50, 60, 1, 2, 3, 4, 5, 6, 10, 20, 30, 70, 80, 90][..])
    );
    assert_eq!(find_chunk(&data, b"tRNS"), Some(&[0, 128, 7][..]));
    assert_eq!(decode_png(&data).image, image);
}

#[test]
fn flattens_alpha_like_pngjs() {
    let image = RawImage::new(1, 1, PixelFormat::Rgba8, vec![200, 100, 0, 128]).unwrap();
    let data = encode_png(
        &image,
        PngEncodeOptions {
            color_type: Some(PngEncodeColorType::Rgb),
            background: Some([0, 0, 255]),
            ..PngEncodeOptions::default()
        },
    );
    // round((1 - 128/255) * bg + 128/255 * c)
    assert_eq!(decode_png(&data).image.data(), &[100, 50, 127, 255]);

    let data = encode_png(
        &image,
        PngEncodeOptions {
            color_type: Some(PngEncodeColorType::GrayAlpha),
            ..PngEncodeOptions::default()
        },
    );
    assert_eq!(decode_png(&data).image.data(), &[100, 100, 100, 128]);
}

#[test]
fn scales_16_bit_samples_with_rounding() {
    assert_eq!(scale_16(0, 0), 0);
    assert_eq!(scale_16(0xff, 0xff), 255);
    assert_eq!(scale_16(0x00, 0x80), 0);
    assert_eq!(scale_16(0x00, 0x81), 1);
    assert_eq!(scale_16(0x12, 0xff), 0x13);
    for value in 0..=u16::MAX {
        let expected = (f64::from(value) * 255.0 / 65535.0 + 0.5).floor() as u8;
        let [high, low] = value.to_be_bytes();
        assert_eq!(scale_16(high, low), expected, "{value}");
    }
}

#[test]
fn clears_the_color_of_transparent_pixels() {
    // Every alpha, with colors that are not 0.
    let rgba: Vec<u8> = (0..=255u8)
        .flat_map(|alpha| [alpha ^ 0x5a, 255 - alpha, alpha | 1, alpha])
        .collect();
    let mut cleared = rgba.clone();
    clear_transparent(&mut cleared);
    for (pixel, cleared) in rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(cleared.as_chunks::<4>().0)
    {
        let expected = if pixel[3] == 0 { [0; 4] } else { *pixel };
        assert_eq!(*cleared, expected, "{pixel:?}");
    }
}

#[test]
fn reads_info_without_decoding() {
    let data = encode_png(&rgba_image(9, 4, 3), PngEncodeOptions::default());
    let info = crate::codec::read_info(&data[..60], &ReadInfoOptions::default());
    // The IDAT chunk is incomplete, but the header is complete.
    let info = info.unwrap();
    assert_eq!((info.width, info.height), (9, 4));
    assert_eq!(info.frame_count, 1);
    assert_eq!(info.orientation, 1);
    assert_eq!(info.png().unwrap().gamma, None);
}

#[test]
fn reports_decode_errors() {
    let data = encode_png(&rgba_image(9, 4, 4), PngEncodeOptions::default());
    let truncated = decode_any(&data[..data.len() - 20], &DecodeOptions::default());
    assert!(
        matches!(truncated, Err(ImageError::Decode { .. })),
        "{truncated:?}"
    );

    let mut corrupted = data.clone();
    corrupted[20] ^= 0xff;
    let result = decode_any(&corrupted, &DecodeOptions::default());
    assert!(
        matches!(result, Err(ImageError::Decode { .. })),
        "{result:?}"
    );
}

#[test]
fn enforces_the_pixel_limit() {
    let data = encode_png(&rgba_image(9, 4, 5), PngEncodeOptions::default());
    let options = DecodeOptions {
        max_pixels: 35,
        ..DecodeOptions::default()
    };
    assert!(matches!(
        decode_any(&data, &options),
        Err(ImageError::Limit { max_pixels: 35, .. })
    ));
}

#[test]
fn finds_an_iccp_chunk_without_decoding_it() {
    let image = RawImage::new(1, 1, PixelFormat::Rgba8, vec![1, 2, 3, 255]).unwrap();
    let png = encode_png(&image, PngEncodeOptions::default());
    // An iCCP chunk with a name and data that is not valid zlib.
    let body = b"iCCPname\0\0not zlib".to_vec();
    let mut chunk = ((body.len() - 4) as u32).to_be_bytes().to_vec();
    chunk.extend_from_slice(&body);
    chunk.extend_from_slice(&crc32(&body).to_be_bytes());
    let mut data = png[..33].to_vec();
    data.extend_from_slice(&chunk);
    data.extend_from_slice(&png[33..]);

    assert!(read_info(&data).unwrap().has_icc_profile);
    assert!(!read_info(&png).unwrap().has_icc_profile);
    assert_eq!(decode_png(&data).image.data(), &[1, 2, 3, 255]);
}

#[test]
fn writes_chunk_types_by_name() {
    assert_eq!(
        without_chunk_type_debug(
            "CRC error while decoding ChunkType { type: IDAT, critical: true, private: false } chunk."
        ),
        "CRC error while decoding IDAT chunk."
    );
    assert_eq!(without_chunk_type_debug("no chunk"), "no chunk");
    assert_eq!(
        without_chunk_type_debug(
            "Unrecognized critical chunk: ChunkType { type: A\\u{1}CD, critical: true, private: false, reserved: false, safecopy: false }"
        ),
        "Unrecognized critical chunk: A\\u{1}CD"
    );
}

#[test]
fn rejects_a_palette_that_is_not_a_multiple_of_3() {
    let chunk = |kind: &[u8], payload: &[u8]| {
        let mut body = kind.to_vec();
        body.extend_from_slice(payload);
        let mut chunk = (payload.len() as u32).to_be_bytes().to_vec();
        chunk.extend_from_slice(&body);
        chunk.extend_from_slice(&crc32(&body).to_be_bytes());
        chunk
    };
    // A 4x1 indexed image with a PLTE chunk of 4 bytes.
    let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
    data.extend(chunk(b"IHDR", &[0, 0, 0, 4, 0, 0, 0, 1, 8, 3, 0, 0, 0]));
    data.extend(chunk(b"PLTE", &[1, 2, 3, 4]));
    data.extend(chunk(
        b"IDAT",
        &crate::zlib::compress(&[0, 1, 1, 1, 1], 6).unwrap(),
    ));
    data.extend(chunk(b"IEND", &[]));
    for error in [
        read_info(&data).unwrap_err(),
        decode(&data, &DecodeOptions::default()).unwrap_err(),
    ] {
        assert_eq!(error.code(), "ERR_IMAGE_DECODE", "{error}");
    }
}

#[test]
fn applies_exif_orientation() {
    // A 2x1 image with an eXIf chunk that holds orientation 6.
    let image = RawImage::new(2, 1, PixelFormat::Rgba8, vec![1, 0, 0, 255, 2, 0, 0, 255]).unwrap();
    let png = encode_png(&image, PngEncodeOptions::default());
    let exif = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
    let mut chunk = Vec::new();
    chunk.extend_from_slice(&(exif.len() as u32).to_be_bytes());
    let mut body = b"eXIf".to_vec();
    body.extend_from_slice(exif);
    chunk.extend_from_slice(&body);
    chunk.extend_from_slice(&crc32(&body).to_be_bytes());
    // Insert the chunk after IHDR (8 + 25 bytes).
    let mut data = png[..33].to_vec();
    data.extend_from_slice(&chunk);
    data.extend_from_slice(&png[33..]);

    let decoded = decode_png(&data);
    assert_eq!(decoded.info.orientation, 6);
    assert_eq!(
        decoded.image.dimensions(),
        Dimensions {
            width: 1,
            height: 2
        }
    );
    assert_eq!(decoded.image.data(), &[1, 0, 0, 255, 2, 0, 0, 255]);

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

/// Returns the chunks of a PNG file: the type and the data.
fn chunks(data: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
    let mut chunks = Vec::new();
    let mut rest = &data[8..];
    while rest.len() >= 12 {
        let len = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        chunks.push((rest[4..8].try_into().unwrap(), rest[8..8 + len].to_vec()));
        rest = &rest[12 + len..];
    }
    chunks
}

fn chunk(data: &[u8], kind: &[u8; 4]) -> Option<Vec<u8>> {
    chunks(data)
        .into_iter()
        .find(|(k, _)| k == kind)
        .map(|(_, data)| data)
}

fn indexed_image(colors: usize, width: u32, height: u32, transparent: &[usize]) -> IndexedImage {
    let palette = (0..colors)
        .map(|i| {
            let a = if transparent.contains(&i) {
                (i * 7 % 255) as u8
            } else {
                255
            };
            crate::palette::Color::new((i * 3) as u8, (i * 5 % 256) as u8, (255 - i) as u8, a)
        })
        .collect();
    let data = (0..width * height)
        .map(|i| ((i as usize * 13 + i as usize / 7) % colors) as u8)
        .collect();
    IndexedImage::new(width, height, palette, data).unwrap()
}

fn encode_indexed_png(image: &IndexedImage, color_type: Option<PngEncodeColorType>) -> Vec<u8> {
    crate::codec::encode_indexed(
        image,
        &EncodeOptions::Png(PngEncodeOptions {
            color_type,
            ..PngEncodeOptions::default()
        }),
    )
    .unwrap()
}

#[test]
fn encodes_indexed_images_in_palette_order() {
    // (colors, bit depth, transparent colors, tRNS length)
    let cases: [(usize, u8, &[usize], usize); 9] = [
        (1, 1, &[], 0),
        (2, 1, &[0], 1),
        (3, 2, &[2], 3),
        (4, 2, &[], 0),
        (5, 4, &[1, 3], 4),
        (16, 4, &[15], 16),
        (17, 8, &[], 0),
        (200, 8, &[0, 100], 101),
        (256, 8, &[255], 256),
    ];
    for (colors, bit_depth, transparent, trns_len) in cases {
        for (width, height) in [(1, 1), (7, 3), (33, 9), (128, 3), (129, 3)] {
            let image = indexed_image(colors, width, height, transparent);
            for color_type in [None, Some(PngEncodeColorType::Indexed)] {
                let data = encode_indexed_png(&image, color_type);
                let decoded = decode_png(&data);
                assert_eq!(
                    decoded.image,
                    image.to_raw().unwrap(),
                    "{colors} {width}x{height}"
                );
                let details = decoded.info.png().unwrap();
                assert_eq!(details.color_type, PngColorType::Indexed);
                assert_eq!(details.bit_depth, bit_depth, "{colors}");
                let plte = chunk(&data, b"PLTE").unwrap();
                let expected: Vec<u8> = image
                    .palette()
                    .iter()
                    .flat_map(|c| [c.color.r, c.color.g, c.color.b])
                    .collect();
                assert_eq!(plte, expected);
                let trns = chunk(&data, b"tRNS").unwrap_or_default();
                assert_eq!(trns.len(), trns_len, "{colors}");
                let alphas: Vec<u8> = image.palette().iter().map(|c| c.color.a).collect();
                assert_eq!(trns, alphas[..trns_len]);
            }
        }
    }
}

#[test]
fn encodes_indexed_images_with_other_color_types() {
    let image = indexed_image(40, 9, 5, &[3]);
    let raw = image.to_raw().unwrap();
    for color_type in [PngEncodeColorType::Rgba, PngEncodeColorType::Auto] {
        let data = encode_indexed_png(&image, Some(color_type));
        assert_eq!(decode_png(&data).image, raw);
        assert_eq!(
            data,
            encode_png(
                &raw,
                PngEncodeOptions {
                    color_type: Some(color_type),
                    ..PngEncodeOptions::default()
                }
            )
        );
    }
    // Other formats encode the RGBA pixels too.
    let jpeg = EncodeOptions::Jpeg(crate::jpeg::JpegEncodeOptions::default());
    assert_eq!(
        crate::codec::encode_indexed(&image, &jpeg).unwrap(),
        encode_any(raw.as_ref(), &jpeg).unwrap()
    );
}

#[test]
fn indexes_raw_images_in_the_order_of_first_appearance() {
    let pixels: [[u8; 4]; 6] = [
        [9, 9, 9, 255],
        [1, 2, 3, 128],
        [9, 9, 9, 255],
        [0, 0, 0, 0],
        [5, 5, 5, 255],
        [1, 2, 3, 128],
    ];
    let image = RawImage::new(3, 2, PixelFormat::Rgba8, pixels.concat()).unwrap();
    let options = PngEncodeOptions {
        color_type: Some(PngEncodeColorType::Indexed),
        ..PngEncodeOptions::default()
    };
    let data = encode_png(&image, options.clone());
    assert_eq!(decode_png(&data).image, image);
    assert_eq!(
        chunk(&data, b"PLTE").unwrap(),
        [9, 9, 9, 1, 2, 3, 0, 0, 0, 5, 5, 5]
    );
    assert_eq!(chunk(&data, b"tRNS").unwrap(), [255, 128, 0]);
    assert_eq!(decode_png(&data).info.png().unwrap().bit_depth, 2);

    // 256 colors fit, 257 do not.
    let mut data: Vec<u8> = (0..=255u8).flat_map(|i| [i, 0, 0, 255]).collect();
    let fits = RawImage::new(16, 16, PixelFormat::Rgba8, data.clone()).unwrap();
    assert_eq!(decode_png(&encode_png(&fits, options.clone())).image, fits);
    data.extend_from_slice(&[0, 1, 0, 255]);
    let too_many = RawImage::new(257, 1, PixelFormat::Rgba8, data).unwrap();
    let result = encode_any(too_many.as_ref(), &EncodeOptions::Png(options));
    assert!(
        matches!(result, Err(ImageError::Encode { .. })),
        "{result:?}"
    );
}

/// Writes indexed PNG files and their expected palettes and indices to
/// the directory `ANYFILES_INDEXED_PNG_DIR`, for
/// `tests/palette-reference/indexed_png_pillow.py`.
#[test]
#[ignore = "writes files for the Pillow check"]
fn writes_indexed_png_files_for_pillow() {
    let dir = std::path::PathBuf::from(std::env::var("ANYFILES_INDEXED_PNG_DIR").unwrap());
    let cases: [(usize, &[usize]); 6] = [
        (1, &[]),
        (2, &[0]),
        (3, &[2]),
        (5, &[1, 3]),
        (17, &[]),
        (256, &[100, 255]),
    ];
    // A raw image with few colors, indexed in the order of first
    // appearance.
    let few: Vec<u8> = crate::palette::test_support::test_pixels(
        3,
        40,
        20,
        crate::palette::test_support::Kind::FewColors,
    )
    .iter()
    .enumerate()
    .flat_map(|(i, c)| [c.r, c.g, c.b, if i % 3 == 0 { 0 } else { 255 }])
    .collect();
    let raw = RawImage::new(40, 20, PixelFormat::Rgba8, few).unwrap();
    let options = PngEncodeOptions {
        color_type: Some(PngEncodeColorType::Indexed),
        ..PngEncodeOptions::default()
    };
    let (colors, indices) = palette_of(raw.data()).unwrap();
    let raw_case = IndexedImage::new(
        40,
        20,
        colors
            .iter()
            .map(|c| crate::palette::Color::from_rgba(*c))
            .collect(),
        indices,
    )
    .unwrap();
    let files = cases
        .iter()
        .map(|&(colors, transparent)| {
            let image = indexed_image(colors, 33, 9, transparent);
            let data = encode_indexed_png(&image, None);
            (format!("indexed-{colors}"), image, data)
        })
        .chain([(
            "raw-few-colors".to_owned(),
            raw_case,
            encode_png(&raw, options),
        )]);
    for (name, image, data) in files {
        std::fs::write(dir.join(format!("{name}.png")), data).unwrap();
        let palette: Vec<String> = image
            .palette()
            .iter()
            .map(|c| {
                format!(
                    "[{}, {}, {}, {}]",
                    c.color.r, c.color.g, c.color.b, c.color.a
                )
            })
            .collect();
        let indices: Vec<String> = image.data().iter().map(u8::to_string).collect();
        let json = format!(
            "{{\"palette\": [{}], \"indices\": [{}]}}",
            palette.join(", "),
            indices.join(", ")
        );
        std::fs::write(dir.join(format!("{name}.json")), json).unwrap();
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// A PNG file with the signature, an `IHDR` chunk, and an `IDAT` chunk that
/// has no valid image data.
fn header_only_png(width: u32, height: u32) -> Vec<u8> {
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    // 8-bit RGBA, with the default compression, filter, and interlace methods.
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
    write_chunk(&mut data, b"IHDR", &header);
    write_chunk(&mut data, b"IDAT", &[0]);
    data
}

#[cfg(target_pointer_width = "64")]
#[test]
fn reports_a_frame_buffer_that_cannot_be_allocated() {
    // The pixel limit allows the image, and the rows are small enough for the
    // PNG decoder. The frame (about 64 PiB) is more than the 128 TiB of
    // virtual address space that a process gets on the supported 64-bit hosts,
    // so the allocation fails whatever the memory overcommit policy of the
    // host is. It fails with an error instead of aborting the process.
    let data = header_only_png(1 << 23, i32::MAX as u32);
    let options = DecodeOptions {
        max_pixels: u64::MAX,
        ..DecodeOptions::default()
    };
    let result = decode_any(&data, &options);
    assert!(
        matches!(result, Err(ImageError::InvalidImage { .. })),
        "{result:?}"
    );
    // The limit error and the decode error keep their kinds.
    assert!(matches!(
        decode_any(&data, &DecodeOptions::default()),
        Err(ImageError::Limit { .. })
    ));
}

#[test]
fn computes_the_stride_of_the_widest_rows() {
    // A row of 512 MiB is a valid raw image on a 32-bit target. The product
    // of the width and the bits of a pixel does not fit in 32 bits.
    assert_eq!(row_stride(134_217_728, 32), 536_870_912);
    assert_eq!(row_stride(268_435_456, 16), 536_870_912);
    assert_eq!(row_stride(u32::MAX, 8), u32::MAX as usize);
    assert_eq!(row_stride(5, 32), 20);
    assert_eq!(row_stride(5, 2), 2);
    assert_eq!(row_stride(8, 1), 1);
}
