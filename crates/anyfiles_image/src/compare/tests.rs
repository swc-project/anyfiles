use super::analysis::{max_window_count, max_window_count_with, needs_wide_counters};
use super::*;
use crate::codec::decode;

/// The gray background in the range of `alpha` converts to a byte with
/// a cast, as `js::to_uint8` converts it.
fn check_gray_cast<M: Metric>() {
    let mut state = 7u32;
    let mut alphas = vec![0.0, 0.1, 0.5, 0.999_999, 1.0];
    alphas.extend((0..20).map(|_| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        f64::from(state >> 8) / f64::from(1u32 << 24)
    }));
    for alpha in alphas {
        for r in (0..=255).step_by(5) {
            for g in (0..=255).step_by(3) {
                for b in [0, 1, 128, 254, 255] {
                    for a in [0, 1, 77, 254, 255] {
                        let gray = M::gray(&[r, g, b, a], 0, alpha);
                        assert_eq!(gray_byte(gray), js::to_uint8(gray), "{gray}");
                        assert_eq!(gray_byte(gray), gray as u8, "{gray}");
                    }
                }
            }
        }
    }
}

#[test]
fn gray_background_casts_like_javascript() {
    check_gray_cast::<pixelmatch6::Pixelmatch6>();
    check_gray_cast::<pixelmatch7::Pixelmatch7>();
    check_gray_cast::<pixelmatch8::Pixelmatch8>();
}

fn image(width: u32, height: u32, pixels: &[[u8; 4]]) -> RawImage {
    RawImage::new(
        width,
        height,
        PixelFormat::Rgba8,
        pixels.iter().flatten().copied().collect(),
    )
    .unwrap()
}

fn solid(width: u32, height: u32, color: [u8; 4]) -> RawImage {
    image(width, height, &vec![color; (width * height) as usize])
}

#[test]
fn identical_images_have_no_diff() {
    let a = solid(4, 3, [10, 20, 30, 255]);
    for algorithm in Algorithm::ALL {
        let mut output = vec![0; 48];
        let options = CompareOptions {
            algorithm: *algorithm,
            ..CompareOptions::default()
        };
        let result = compare(a.as_ref(), a.as_ref(), Some(&mut output), &options).unwrap();
        assert_eq!(result.diff_pixels, 0);
        assert_eq!(result.diff_bounds, None);
        // Gray background: 255 + (y - 255) * 0.1.
        assert!(output.chunks(4).all(|p| p[3] == 255 && p[0] == p[1]));
    }
}

#[test]
fn identical_pngs_honor_the_crc_option() {
    let image = solid(1, 1, [10, 20, 30, 255]);
    let correct = crate::codec::encode(
        image.as_ref(),
        &crate::codec::EncodeOptions::Png(crate::png::PngEncodeOptions::default()),
    )
    .unwrap();
    let mut bad_crc = correct.clone();
    bad_crc[29] ^= 1;
    let compare = |data: &[u8], options: &CompareImagesOptions<'_>| {
        compare_images(
            ImageInput::Encoded(data),
            ImageInput::Encoded(data),
            options,
        )
    };
    let mut options = CompareImagesOptions::default();
    assert_eq!(compare(&correct, &options).unwrap().result.diff_pixels, 0);
    assert!(compare(&bad_crc, &options).is_err());
    options.decode.png.check_crc = false;
    assert_eq!(compare(&correct, &options).unwrap().result.diff_pixels, 0);
    assert_eq!(compare(&bad_crc, &options).unwrap().result.diff_pixels, 0);
}

#[test]
fn finds_a_changed_pixel() {
    let a = solid(5, 5, [255, 255, 255, 255]);
    let mut b = a.clone();
    b.data_mut()[(2 * 5 + 3) * 4..][..3].copy_from_slice(&[0, 0, 0]);
    for algorithm in Algorithm::ALL {
        let mut output = vec![0; 100];
        let options = CompareOptions {
            algorithm: *algorithm,
            window_size: Some(2),
            ..CompareOptions::default()
        };
        let result = compare(a.as_ref(), b.as_ref(), Some(&mut output), &options).unwrap();
        assert_eq!(result.diff_pixels, 1, "{algorithm:?}");
        assert_eq!(result.window_diff_pixels, Some(1));
        assert_eq!(
            result.diff_bounds,
            Some(Rect {
                x: 3,
                y: 2,
                width: 1,
                height: 1
            })
        );
        // The pixel of the second image is darker.
        assert_eq!(&output[(2 * 5 + 3) * 4..][..4], &[255, 0, 0, 255]);
    }
}

#[test]
fn honors_the_ignore_mask() {
    let a = solid(2, 2, [0, 0, 0, 255]);
    let b = solid(2, 2, [255, 255, 255, 255]);
    let mask = [1, 1, 0, 1];
    let options = CompareOptions {
        ignore_mask: Some(&mask),
        include_aa: true,
        ..CompareOptions::default()
    };
    let result = compare(a.as_ref(), b.as_ref(), None, &options).unwrap();
    assert_eq!(result.diff_pixels, 1);
}

#[test]
fn rejects_bad_input() {
    let a = solid(2, 2, [0, 0, 0, 255]);
    let b = solid(2, 3, [0, 0, 0, 255]);
    assert!(matches!(
        compare(a.as_ref(), b.as_ref(), None, &CompareOptions::default()),
        Err(ImageError::SizeMismatch { .. })
    ));
    let options = CompareOptions {
        threshold: 2.0,
        ..CompareOptions::default()
    };
    assert!(matches!(
        compare(a.as_ref(), a.as_ref(), None, &options),
        Err(ImageError::InvalidArgument { .. })
    ));
    let mask = [0; 3];
    let options = CompareOptions {
        ignore_mask: Some(&mask),
        ..CompareOptions::default()
    };
    assert!(matches!(
        compare(a.as_ref(), a.as_ref(), None, &options),
        Err(ImageError::InvalidArgument { .. })
    ));
}

#[test]
fn windows_count_dense_differences() {
    let mut mask = vec![0u8; 8 * 8];
    // A 2x2 block of differences and one scattered difference.
    for (x, y) in [(1, 1), (2, 1), (1, 2), (2, 2), (6, 6)] {
        mask[y * 8 + x] = 1;
    }
    assert_eq!(max_window_count(&mask, 8, 8, 3, 1, 6), 4);
    assert_eq!(max_window_count(&mask, 8, 8, 1, 1, 6), 1);
    assert_eq!(max_window_count(&mask, 8, 8, 100, 1, 6), 5);
}

#[test]
fn window_counters_do_not_wrap() {
    // Columns of a window with more rows than a counter holds: 300 rows
    // overflow an 8-bit counter, as 65536 rows overflow a 16-bit counter.
    let mask = vec![1u8; 300 * 300];
    // Each of the 300 columns wraps from 300 to 44.
    assert_eq!(
        max_window_count_with::<u8>(&mask, 300, 300, 300, 0, 299),
        300 * 44
    );
    assert_eq!(
        max_window_count_with::<u16>(&mask, 300, 300, 300, 0, 299),
        90_000
    );
    assert_eq!(
        max_window_count_with::<u32>(&mask, 300, 300, 300, 0, 299),
        90_000
    );
    // Rows that leave the window also work with the wider counters.
    let mask: Vec<u8> = (0..300 * 400).map(|i| u8::from(i % 7 < 5)).collect();
    assert_eq!(
        max_window_count_with::<u16>(&mask, 300, 400, 250, 0, 399),
        max_window_count_with::<u32>(&mask, 300, 400, 250, 0, 399),
    );
    // A window of 65535 rows still has 16-bit counters, and 65536 rows do
    // not.
    assert!(!needs_wide_counters(65_535));
    assert!(needs_wide_counters(65_536));
}

#[test]
fn compares_encoded_files() {
    let a = solid(3, 3, [0, 0, 0, 255]);
    let b = solid(3, 3, [255, 255, 255, 255]);
    let png = |image: &RawImage| {
        encode(
            image.as_ref(),
            &EncodeOptions::Png(crate::png::PngEncodeOptions::default()),
        )
        .unwrap()
    };
    let a_png = png(&a);

    let same = compare_images(
        ImageInput::Encoded(&a_png),
        ImageInput::Encoded(&a_png),
        &CompareImagesOptions::default(),
    )
    .unwrap();
    assert_eq!((same.result.width, same.result.diff_pixels), (3, 0));

    // Identical files skip the decode, but not the checks of the header.
    let mut limited = CompareImagesOptions::default();
    limited.decode.max_pixels = 8;
    let error = compare_images(
        ImageInput::Encoded(&a_png),
        ImageInput::Encoded(&a_png),
        &limited,
    )
    .unwrap_err();
    assert_eq!(error.code(), "ERR_IMAGE_LIMIT");
    assert_eq!(error.input(), Some(CompareInput::A));
    assert!(error.to_string().starts_with("input a: "), "{error}");
    let mut other_format = CompareImagesOptions::default();
    other_format.decode.formats = Some(vec![crate::ImageFormat::Jpeg]);
    let error = compare_images(
        ImageInput::Encoded(&a_png),
        ImageInput::Encoded(&a_png),
        &other_format,
    )
    .unwrap_err();
    assert_eq!(error.code(), "ERR_UNSUPPORTED_FORMAT");

    let options = CompareImagesOptions {
        diff: DiffOutput::Encoded(EncodeOptions::Png(Default::default())),
        ..CompareImagesOptions::default()
    };
    let different = compare_images(
        ImageInput::Encoded(&a_png),
        ImageInput::Raw(b.as_ref()),
        &options,
    )
    .unwrap();
    assert_eq!(different.result.diff_pixels, 9);
    let diff = decode(
        different.diff_encoded.as_deref().unwrap(),
        &DecodeOptions::default(),
    )
    .unwrap();
    assert!(diff.image.data().chunks(4).all(|p| p == [255, 0, 0, 255]));
}

#[test]
fn returns_decoded_inputs() {
    let a = solid(3, 2, [0, 0, 0, 255]);
    let b = solid(3, 2, [255, 255, 255, 255]);
    let png = |image: &RawImage| {
        encode(
            image.as_ref(),
            &EncodeOptions::Png(crate::png::PngEncodeOptions::default()),
        )
        .unwrap()
    };
    let (a_png, b_png) = (png(&a), png(&b));
    let decoded = CompareImagesOptions {
        decoded: true,
        diff: DiffOutput::Raw,
        ..CompareImagesOptions::default()
    };

    let output = compare_images(
        ImageInput::Encoded(&a_png),
        ImageInput::Encoded(&b_png),
        &decoded,
    )
    .unwrap();
    assert_eq!(output.result.diff_pixels, 6);
    assert!(output.diff_image.is_some());
    assert_eq!(output.decoded_a.as_ref(), Some(&a));
    assert_eq!(output.decoded_b.as_ref(), Some(&b));

    // A raw input is not copied into the result.
    let output = compare_images(
        ImageInput::Raw(a.as_ref()),
        ImageInput::Encoded(&b_png),
        &decoded,
    )
    .unwrap();
    assert_eq!(output.decoded_a, None);
    assert_eq!(output.decoded_b.as_ref(), Some(&b));

    // Byte-identical files are decoded when `decoded` is true.
    let output = compare_images(
        ImageInput::Encoded(&a_png),
        ImageInput::Encoded(&a_png),
        &CompareImagesOptions {
            decoded: true,
            ..CompareImagesOptions::default()
        },
    )
    .unwrap();
    assert_eq!(output.result.diff_pixels, 0);
    assert_eq!(output.decoded_a.as_ref(), Some(&a));
    assert_eq!(output.decoded_b.as_ref(), Some(&a));

    // Without `decoded`, the result has no decoded inputs.
    let output = compare_images(
        ImageInput::Encoded(&a_png),
        ImageInput::Encoded(&b_png),
        &CompareImagesOptions::default(),
    )
    .unwrap();
    assert_eq!((output.decoded_a, output.decoded_b), (None, None));
}

/// A deterministic pseudo-random number generator for the tests.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u8 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 56) as u8
    }
}

#[test]
fn yiq_bound_never_hides_a_difference() {
    for threshold in [0.01, 0.05, 0.1, 0.2, 0.5] {
        let options = CompareOptions {
            threshold,
            ..CompareOptions::default()
        };
        let mut pm7 = pixelmatch7::Pixelmatch7::new(&options);
        let mut pm6 = pixelmatch6::Pixelmatch6::new(&options);
        let mut within = 0;
        for base in [[128u8, 128, 128], [70, 180, 100]] {
            for dr in -40i16..=40 {
                for dg in -40i16..=40 {
                    for db in -40i16..=40 {
                        let p1 = [base[0], base[1], base[2], 255];
                        let shift = |c: u8, d: i16| (i16::from(c) + d) as u8;
                        let p2 = [shift(p1[0], dr), shift(p1[1], dg), shift(p1[2], db), 255];
                        if p1 == p2 || !pm7.within_threshold(p1, p2) {
                            continue;
                        }
                        within += 1;
                        assert!(pm6.within_threshold(p1, p2));
                        assert_eq!(pm7.delta(&p1, &p2, 0), 0, "{p1:?} {p2:?} {threshold}");
                        assert_eq!(pm6.delta(&p1, &p2, 0), 0, "{p1:?} {p2:?} {threshold}");
                    }
                }
            }
        }
        assert!(within > 0, "{threshold}");
    }
    // Semi-transparent colors use the exact metric.
    let pm7 = pixelmatch7::Pixelmatch7::new(&CompareOptions::default());
    assert!(!pm7.within_threshold([0, 0, 0, 254], [0, 0, 1, 254]));
}

#[test]
fn bands_give_the_same_result() {
    let (width, height) = (37u32, 29u32);
    let mut rng = Lcg(1);
    // Blocks of solid colors, so that the anti-aliasing detector finds
    // pixels with siblings of the same color.
    let colors: Vec<[u8; 4]> = (0..64)
        .map(|_| [rng.next(), rng.next(), rng.next(), 255])
        .collect();
    let color = |x: u32, y: u32| colors[((y / 4) * 10 + x / 5) as usize % colors.len()];
    let a: Vec<u8> = (0..height)
        .flat_map(|y| (0..width).flat_map(move |x| color(x, y)))
        .collect();
    let mut b = a.clone();
    for (i, pixel) in b.chunks_mut(4).enumerate() {
        let (x, y) = (i as u32 % width, i as u32 / width);
        match rng.next() % 8 {
            // A small change, often within the threshold.
            0 => pixel[0] = pixel[0].wrapping_add(rng.next() % 12),
            // A large change.
            1 => pixel[1] = pixel[1].wrapping_add(128),
            // A semi-transparent pixel.
            2 => pixel[3] = rng.next(),
            // The mean of the colors at the left and the right, as
            // anti-aliasing draws it.
            3 | 4 => {
                let (l, r) = (
                    color(x.saturating_sub(1), y),
                    color((x + 1).min(width - 1), y),
                );
                for c in 0..3 {
                    pixel[c] = ((u16::from(l[c]) + u16::from(r[c])) / 2) as u8;
                }
            }
            _ => {}
        }
    }
    let a = RawImage::new(width, height, PixelFormat::Rgba8, a).unwrap();
    let b = RawImage::new(width, height, PixelFormat::Rgba8, b).unwrap();
    let ignore: Vec<u8> = (0..width * height).map(|i| u8::from(i % 13 == 0)).collect();

    for algorithm in Algorithm::ALL {
        for diff_mask in [false, true] {
            for ignore_mask in [None, Some(ignore.as_slice())] {
                let options = CompareOptions {
                    algorithm: *algorithm,
                    diff_mask,
                    window_size: Some(5),
                    ignore_mask,
                    ..CompareOptions::default()
                };
                let run = |band_rows| {
                    let mut output = vec![7u8; a.data().len()];
                    let result = compare_in_bands(
                        a.as_ref(),
                        b.as_ref(),
                        Some(&mut output),
                        &options,
                        band_rows,
                    )
                    .unwrap();
                    (result, output)
                };
                let expected = run(height as usize);
                assert!(expected.0.diff_pixels > 0);
                assert!(expected.0.antialiased_pixels > 0);
                for band_rows in [1, 2, 7] {
                    assert_eq!(run(band_rows), expected, "{algorithm:?} {band_rows}");
                }
            }
        }
    }
}

#[test]
fn block_within_threshold_never_hides_a_difference() {
    let mut rng = Lcg(99);
    for threshold in [0.0, 0.05, 0.1, 0.3] {
        let options = CompareOptions {
            threshold,
            ..CompareOptions::default()
        };
        let pm6 = pixelmatch6::Pixelmatch6::new(&options);
        let pm7 = pixelmatch7::Pixelmatch7::new(&options);
        let pm8 = pixelmatch8::Pixelmatch8::new(&options);

        // Identical semi-transparent block must be skipped.
        let semi = [[10, 20, 30, 128]; SKIP_BLOCK];
        assert!(pm6.block_within_threshold(&semi, &semi));
        assert!(pm7.block_within_threshold(&semi, &semi));
        assert!(pm8.block_within_threshold(&semi, &semi));

        // Different semi-transparent pixel in block must not be skipped.
        let mut semi_diff = semi;
        semi_diff[7][0] = 11;
        assert!(!pm6.block_within_threshold(&semi, &semi_diff));
        assert!(!pm7.block_within_threshold(&semi, &semi_diff));
        assert!(!pm8.block_within_threshold(&semi, &semi_diff));

        // Random opaque blocks: whenever block_within_threshold returns true,
        // every pixel pair must be identical or within_threshold.
        for _ in 0..2000 {
            let mut b1 = [[0u8; 4]; SKIP_BLOCK];
            let mut b2 = [[0u8; 4]; SKIP_BLOCK];
            let base = [rng.next(), rng.next(), rng.next()];
            let spread = (rng.next() % 24) as i16;
            for i in 0..SKIP_BLOCK {
                for c in 0..3 {
                    b1[i][c] = base[c].saturating_add(rng.next() % 8);
                    let d = (rng.next() as i16 % (spread * 2 + 1)) - spread;
                    b2[i][c] = (i16::from(b1[i][c]) + d).clamp(0, 255) as u8;
                }
                b1[i][3] = 255;
                b2[i][3] = 255;
            }
            if pm6.block_within_threshold(&b1, &b2) {
                for (&p1, &p2) in b1.iter().zip(&b2) {
                    assert!(p1 == p2 || pm6.within_threshold(p1, p2));
                }
            }
            if pm7.block_within_threshold(&b1, &b2) {
                for (&p1, &p2) in b1.iter().zip(&b2) {
                    assert!(p1 == p2 || pm7.within_threshold(p1, p2));
                }
            }
            if pm8.block_within_threshold(&b1, &b2) {
                for (&p1, &p2) in b1.iter().zip(&b2) {
                    assert!(p1 == p2 || pm8.within_threshold(p1, p2));
                }
            }
        }
    }
}
