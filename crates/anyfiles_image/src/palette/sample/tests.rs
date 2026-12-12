use super::*;
use crate::raw::{PixelFormat, RawImage};
use crate::transform::jimp::tests::{fnv1a, rgba};

fn image(kind: &str, seed: u32, width: u32, height: u32) -> RawImage {
    RawImage::new(
        width,
        height,
        PixelFormat::Rgba8,
        rgba(kind, seed, width, height),
    )
    .unwrap()
}

fn rgba_hash(pixels: &[Color]) -> u32 {
    let bytes: Vec<u8> = pixels.iter().flat_map(|pixel| pixel.to_rgba()).collect();
    fnv1a(&bytes)
}

/// `tests/palette-reference/jimp_resize.mjs`: node-vibrant `scaleDown`
/// with `quality` (here `downscale`) and `maxDimension`, then the size
/// and the hash of the pixels.
#[allow(clippy::type_complexity)]
const SCALES: &[(&str, u32, u32, u32, f64, u32, u32, u32, u32)] = &[
    ("photo", 21, 97, 61, 2.0, 0, 49, 31, 0x263312f2),
    ("photo", 22, 97, 61, 3.0, 0, 32, 20, 0xf9b2e879),
    ("photo", 23, 97, 61, 5.0, 0, 19, 12, 0x42ba20b3),
    ("photo", 24, 97, 61, 7.5, 0, 13, 8, 0xc41015fb),
    ("alpha", 25, 97, 61, 2.0, 0, 49, 31, 0x4736b533),
    ("alpha", 26, 97, 61, 3.0, 0, 32, 20, 0xb76d6432),
    ("alpha", 27, 97, 61, 5.0, 0, 19, 12, 0x4d262ca5),
    ("alpha", 28, 97, 61, 7.5, 0, 13, 8, 0x25521edd),
    ("few-colors", 29, 97, 61, 5.0, 0, 19, 12, 0xe8f34e8e),
    ("photo", 30, 97, 61, 5.0, 10, 10, 6, 0x337b6686),
    ("photo", 31, 97, 61, 5.0, 50, 50, 31, 0x6268008f),
    ("alpha", 32, 61, 97, 5.0, 33, 21, 33, 0xf85be913),
    ("photo", 33, 97, 61, 5.0, 97, 97, 61, 0x460846d1),
    ("photo", 34, 9, 4, 5.0, 0, 2, 1, 0x295f7e8d),
    ("photo", 35, 2, 9, 7.5, 0, 1, 1, 0x92b5f876),
    ("alpha", 36, 250, 170, 5.0, 0, 50, 34, 0xe28ff469),
    ("alpha", 37, 250, 170, 1.0, 64, 64, 44, 0x4e74fa65),
];

#[test]
fn downscale_matches_node_vibrant() {
    for &(kind, seed, width, height, downscale, max_dimension, tw, th, hash) in SCALES {
        let image = image(kind, seed, width, height);
        let options = SampleOptions {
            downscale,
            max_dimension,
            ..SampleOptions::default()
        };
        let sample = prepare(image.as_ref(), &options).unwrap();
        let case = format!("{kind} {seed} {downscale} {max_dimension}");
        assert_eq!((sample.width, sample.height), (tw, th), "{case}");
        assert_eq!(rgba_hash(&sample.pixels), hash, "{case}");
    }
}

#[test]
fn does_not_resize_for_a_downscale_of_1_or_less() {
    let image = image("photo", 1, 9, 7);
    let full = Sample::from_image(image.as_ref());
    for downscale in [1.0, 0.5, 0.0, -3.0, 1.1] {
        let options = SampleOptions {
            downscale,
            ..SampleOptions::default()
        };
        // 1.1 gives round(9 / 1.1) = 8 and round(7 / 1.1) = 6.
        let sample = prepare(image.as_ref(), &options).unwrap();
        if downscale > 1.0 {
            assert_eq!((sample.width, sample.height), (8, 6));
        } else {
            assert_eq!(sample, full, "{downscale}");
        }
    }
    // A max_dimension that is not smaller than the long side does not
    // resize, and `downscale` is ignored.
    let options = SampleOptions {
        downscale: 5.0,
        max_dimension: 9,
        ..SampleOptions::default()
    };
    assert_eq!(prepare(image.as_ref(), &options).unwrap(), full);
}

/// The pixels that colorthief keeps: their number and the hash of their
/// r, g, and b, or the colors in first-seen order with their counts.
#[derive(Debug, PartialEq)]
enum Kept {
    Hash(usize, u32),
    Few(Vec<[u32; 4]>),
    Error,
}

fn kept(sample: &Sample) -> Kept {
    let mut colors: Vec<[u32; 4]> = Vec::new();
    for pixel in &sample.pixels {
        let rgb = [u32::from(pixel.r), u32::from(pixel.g), u32::from(pixel.b)];
        if let Some(color) = colors.iter_mut().find(|c| c[..3] == rgb) {
            color[3] += 1;
        } else if colors.len() <= 20 {
            colors.push([rgb[0], rgb[1], rgb[2], 1]);
        }
    }
    if colors.len() <= 20 {
        return Kept::Few(colors);
    }
    let bytes: Vec<u8> = sample
        .pixels
        .iter()
        .flat_map(|pixel| [pixel.r, pixel.g, pixel.b])
        .collect();
    Kept::Hash(sample.pixels.len(), fnv1a(&bytes))
}

fn run(kind: &str, seed: u32, width: u32, height: u32, options: &SampleOptions) -> Kept {
    let image = image(kind, seed, width, height);
    match prepare(image.as_ref(), options) {
        Ok(sample) => kept(&select(&sample, options.step, &Filters::of(options))),
        Err(ImageError::InvalidArgument { .. }) => Kept::Error,
        Err(error) => panic!("{error}"),
    }
}

fn fraction(x: f64, y: f64, width: f64, height: f64) -> Option<Region> {
    Some(Region::Fraction(FractionRect {
        x,
        y,
        width,
        height,
    }))
}

#[test]
fn region_fraction_matches_colorthief() {
    // `tests/palette-reference/sample_colorthief.mjs`, "region".
    let third = 1.0 / 3.0;
    #[rustfmt::skip]
    let cases = [
        ("photo", 1, 37, 23, fraction(0.0, 0.0, 1.0, 1.0), Kept::Hash(851, 0x5ccfaeaa)),
        ("photo", 2, 37, 23, fraction(0.1, 0.2, 0.5, 0.5), Kept::Hash(228, 0x57610193)),
        ("photo", 3, 37, 23, fraction(0.5, 0.5, 1.0, 1.0), Kept::Hash(198, 0x3ff5abb1)),
        ("photo", 4, 37, 23, fraction(0.99, 0.99, 0.5, 0.5), Kept::Few(vec![[242, 239, 251, 1]])),
        ("photo", 5, 37, 23, fraction(third, third, third, third), Kept::Hash(96, 0x08e939e3)),
        ("photo", 6, 37, 23, fraction(0.013, 0.021, 0.0001, 0.0001), Kept::Few(vec![[198, 192, 24, 1]])),
        ("photo", 7, 40, 20, fraction(0.0125, 0.025, 0.4375, 0.175), Kept::Hash(72, 0x0e25116c)),
        ("photo", 8, 40, 20, fraction(0.3875, 0.475, 0.6125, 0.525), Kept::Hash(240, 0x8fc0c403)),
        ("photo", 9, 1, 1, fraction(0.7, 0.2, 0.1, 0.1), Kept::Few(vec![[41, 33, 37, 1]])),
        ("alpha", 10, 64, 48, fraction(0.25, 0.125, 0.6, 0.8), Kept::Hash(1444, 0x6467835c)),
        ("photo", 11, 37, 23, fraction(1.0, 0.0, 0.5, 0.5), Kept::Error),
        ("photo", 12, 37, 23, fraction(0.0, 1.0, 0.5, 0.5), Kept::Error),
        ("photo", 13, 37, 23, fraction(0.0, 0.0, 0.0, 0.5), Kept::Error),
        ("photo", 14, 37, 23, fraction(-0.1, 0.0, 0.5, 0.5), Kept::Error),
        ("photo", 15, 37, 23, fraction(0.0, 0.0, 1.5, 0.5), Kept::Error),
        ("photo", 16, 37, 23, fraction(f64::NAN, 0.0, 0.5, 0.5), Kept::Error),
        ("photo", 17, 37, 23, fraction(0.0, 0.0, f64::INFINITY, 0.5), Kept::Error),
    ];
    for (kind, seed, width, height, region, expected) in cases {
        let options = SampleOptions {
            region,
            ..SampleOptions::default()
        };
        assert_eq!(
            run(kind, seed, width, height, &options),
            expected,
            "{seed} {region:?}"
        );
    }
}

#[test]
fn filters_match_colorthief() {
    // `tests/palette-reference/sample_colorthief.mjs`, "filters":
    // `quality`, `whiteThreshold` (255 for `ignoreWhite: false`),
    // `alphaThreshold`, and `minSaturation`.
    let few34 = vec![
        [32, 68, 140, 24],
        [164, 4, 8, 8],
        [42, 205, 4, 24],
        [186, 3, 146, 16],
        [186, 111, 203, 24],
        [121, 175, 159, 24],
        [97, 92, 106, 8],
        [210, 215, 42, 24],
        [122, 58, 195, 16],
        [72, 65, 76, 16],
        [188, 217, 15, 8],
        [36, 202, 191, 8],
    ];
    let few35 = vec![
        [1, 100, 136, 192],
        [165, 2, 0, 144],
        [106, 52, 164, 192],
        [62, 249, 13, 144],
        [68, 45, 237, 144],
        [177, 56, 163, 144],
        [139, 78, 19, 128],
    ];
    let region38 = fraction(0.2, 0.1, 0.5, 0.7);
    #[rustfmt::skip]
    let cases = [
        ("photo", 21, 50, 40, 1, 255, 0, 0.0, None, Kept::Hash(2000, 0x4c4790ec)),
        ("photo", 22, 50, 40, 10, 255, 0, 0.0, None, Kept::Hash(200, 0x346574cb)),
        ("photo", 23, 50, 40, 7, 200, 0, 0.0, None, Kept::Hash(276, 0x94b24906)),
        ("photo", 24, 50, 40, 1, 0, 0, 0.0, None, Kept::Hash(79, 0x20be5242)),
        ("photo", 25, 50, 40, 3, 255, 0, 0.5, None, Kept::Hash(341, 0xfaa14b4c)),
        ("photo", 26, 50, 40, 1, 255, 0, 1.0, None, Kept::Hash(71, 0x4b0570ea)),
        ("photo", 27, 50, 40, 1, 255, 0, 0.2, None, Kept::Hash(1650, 0x9d0cea8a)),
        ("alpha", 28, 50, 40, 1, 255, 125, 0.0, None, Kept::Hash(1306, 0xd7430a13)),
        ("alpha", 29, 50, 40, 1, 255, 128, 0.0, None, Kept::Hash(1307, 0xd62b7d6b)),
        ("alpha", 30, 50, 40, 1, 255, 255, 0.0, None, Kept::Hash(613, 0xe3ff70f2)),
        // `alphaThreshold: 256` keeps no pixel. colorthief then tries
        // again without the white test, and then with `alphaThreshold:
        // 0`; the next case gives that result.
        ("alpha", 31, 50, 40, 2, 255, 256, 0.0, None, Kept::Few(Vec::new())),
        ("alpha", 31, 50, 40, 2, 255, 0, 0.0, None, Kept::Hash(1000, 0xc40d7c41)),
        ("alpha", 32, 50, 40, 10, 250, 125, 0.0, None, Kept::Hash(127, 0x48655ceb)),
        ("alpha", 33, 50, 40, 4, 100, 64, 0.3, None, Kept::Hash(207, 0x578f71e0)),
        ("few-colors", 34, 50, 40, 10, 250, 125, 0.0, None, Kept::Few(few34)),
        ("few-colors", 35, 50, 40, 1, 255, 0, 0.6, None, Kept::Few(few35)),
        ("photo", 36, 1, 1, 1, 255, 0, 0.0, None, Kept::Few(vec![[230, 132, 148, 1]])),
        ("photo", 37, 3, 2, 4, 255, 0, 0.0, None, Kept::Few(vec![[199, 164, 144, 2]])),
        ("alpha", 38, 50, 40, 3, 255, 125, 0.0, region38, Kept::Hash(151, 0x21c14f07)),
    ];
    for (kind, seed, width, height, step, white, min_alpha, min_saturation, region, expected) in
        cases
    {
        let options = SampleOptions {
            region,
            step,
            white_threshold: white,
            min_alpha,
            min_saturation,
            ..SampleOptions::default()
        };
        assert_eq!(run(kind, seed, width, height, &options), expected, "{seed}");
    }
}

#[test]
fn posterize_matches_gifenc() {
    // `tests/palette-reference/posterize_gifenc.mjs`.
    let cases = [
        ("photo", 1, 5, 1, None, 0x88e41876),
        ("alpha", 2, 5, 5, None, 0xac3a5a5c),
        ("alpha", 3, 17, 85, None, 0x778009cf),
        ("alpha", 4, 1, 1, Some(127), 0x3ed67d51),
        ("alpha", 5, 51, 15, Some(64), 0x9ec52c55),
        ("alpha", 6, 3, 51, Some(200), 0x61f1f776),
        ("alpha", 7, 255, 255, None, 0x690be60b),
    ];
    for (kind, seed, rgb, alpha, one_bit_alpha, hash) in cases {
        let image = image(kind, seed, 40, 30);
        let posterize = Posterize {
            rgb,
            alpha,
            one_bit_alpha,
        };
        let options = SampleOptions {
            posterize,
            ..SampleOptions::default()
        };
        let sample = prepare(image.as_ref(), &options).unwrap();
        assert_eq!(rgba_hash(&sample.pixels), hash, "{seed}");
        let mut pixels = Sample::from_image(image.as_ref()).pixels;
        posterize_and_clear(&mut pixels, &posterize, false);
        assert_eq!(pixels, sample.pixels);
    }
}

#[test]
fn posterize_clamps_to_255() {
    // gifenc gives 260 for 255 with the step 10, and drops the overflow.
    assert_eq!(round_step(255, 10), 255);
    assert_eq!(round_step(254, 10), 250);
    assert_eq!(round_step(251, 2), 252);
    assert_eq!(round_step(244, 10), 240);
    // Ties round up: 25 / 10 = 2.5.
    assert_eq!(round_step(25, 10), 30);
    assert_eq!(round_step(24, 10), 20);
    assert_eq!(round_step(7, 1), 7);
    assert_eq!(round_step(7, 0), 7);
    for step in 1..=255u8 {
        for value in 0..=255u8 {
            let expected =
                (js_round(f64::from(value) / f64::from(step)) * f64::from(step)).min(255.0) as u8;
            assert_eq!(round_step(value, step), expected, "{value} {step}");
        }
    }
}

#[test]
fn clears_transparent_pixels() {
    let pixels = [
        Color::new(10, 20, 30, 0),
        Color::new(10, 20, 30, 1),
        Color::new(10, 20, 30, 127),
        Color::new(10, 20, 30, 128),
    ];
    let mut cleared = pixels;
    posterize_and_clear(&mut cleared, &Posterize::default(), true);
    assert_eq!(
        cleared,
        [Color::TRANSPARENT, pixels[1], pixels[2], pixels[3]]
    );
    // `one_bit_alpha` runs first, and the pixels that it makes
    // transparent are cleared too.
    let one_bit = Posterize {
        one_bit_alpha: Some(127),
        ..Posterize::default()
    };
    let mut cleared = pixels;
    posterize_and_clear(&mut cleared, &one_bit, true);
    assert_eq!(
        cleared,
        [
            Color::TRANSPARENT,
            Color::TRANSPARENT,
            Color::TRANSPARENT,
            Color::new(10, 20, 30, 255)
        ]
    );
    let mut kept = pixels;
    posterize_and_clear(&mut kept, &one_bit, false);
    assert_eq!(kept[1], Color::new(10, 20, 30, 0));
    // 0 is a real threshold: only alpha 0 becomes 0.
    let zero = Posterize {
        one_bit_alpha: Some(0),
        ..Posterize::default()
    };
    let mut pixels = pixels;
    posterize_and_clear(&mut pixels, &zero, false);
    assert_eq!(pixels.map(|pixel| pixel.a), [0, 255, 255, 255]);
    // The alpha step runs before `one_bit_alpha`: 130 rounds to 100 with
    // the step 100, which is at or below 127.
    let mut pixel = [Color::new(1, 2, 3, 130)];
    let stepped = Posterize {
        alpha: 100,
        one_bit_alpha: Some(127),
        ..Posterize::default()
    };
    posterize_and_clear(&mut pixel, &stepped, true);
    assert_eq!(pixel, [Color::TRANSPARENT]);
}

#[test]
fn clips_a_pixel_region() {
    let image = image("photo", 3, 10, 8);
    let full = Sample::from_image(image.as_ref());
    let region = |x, y, width, height| SampleOptions {
        region: Some(Region::Pixels(Rect {
            x,
            y,
            width,
            height,
        })),
        ..SampleOptions::default()
    };
    let sample = prepare(image.as_ref(), &region(7, 5, 100, u32::MAX)).unwrap();
    assert_eq!((sample.width, sample.height), (3, 3));
    let expected: Vec<Color> = (5..8)
        .flat_map(|y| (7..10).map(move |x| (x, y)))
        .map(|(x, y)| full.pixels[y * 10 + x])
        .collect();
    assert_eq!(sample.pixels, expected);
    let sample = prepare(image.as_ref(), &region(2, 1, 3, 2)).unwrap();
    assert_eq!((sample.width, sample.height), (3, 2));
    assert_eq!(&sample.pixels[3..], &full.pixels[12..15]);
    assert_eq!(prepare(image.as_ref(), &region(0, 0, 10, 8)).unwrap(), full);
    for (x, y, width, height) in [
        (10, 0, 1, 1),
        (0, 8, 1, 1),
        (3, 3, 0, 2),
        (u32::MAX, 0, 5, 5),
    ] {
        assert!(matches!(
            prepare(image.as_ref(), &region(x, y, width, height)),
            Err(ImageError::InvalidArgument { .. })
        ));
    }
    // The resize runs on the region.
    let options = SampleOptions {
        downscale: 2.0,
        ..region(2, 1, 6, 6)
    };
    let sample = prepare(image.as_ref(), &options).unwrap();
    let cropped = crate::transform::crop(
        image.as_ref(),
        Rect {
            x: 2,
            y: 1,
            width: 6,
            height: 6,
        },
    )
    .unwrap();
    let resized = jimp::resize(cropped.data(), 6, 6, 3, 3).unwrap();
    assert_eq!((sample.width, sample.height), (3, 3));
    assert_eq!(rgba_hash(&sample.pixels), fnv1a(&resized));
}

#[test]
fn rejects_invalid_options() {
    let image = image("photo", 4, 4, 4);
    let invalid = [
        SampleOptions {
            downscale: f64::NAN,
            ..SampleOptions::default()
        },
        SampleOptions {
            downscale: f64::INFINITY,
            ..SampleOptions::default()
        },
        SampleOptions {
            step: 0,
            ..SampleOptions::default()
        },
        SampleOptions {
            min_alpha: 257,
            ..SampleOptions::default()
        },
        SampleOptions {
            min_saturation: -0.1,
            ..SampleOptions::default()
        },
        SampleOptions {
            min_saturation: 1.5,
            ..SampleOptions::default()
        },
        SampleOptions {
            min_saturation: f64::NAN,
            ..SampleOptions::default()
        },
        SampleOptions {
            posterize: Posterize {
                rgb: 0,
                ..Posterize::default()
            },
            ..SampleOptions::default()
        },
        SampleOptions {
            posterize: Posterize {
                alpha: 0,
                ..Posterize::default()
            },
            ..SampleOptions::default()
        },
    ];
    for options in invalid {
        assert!(
            matches!(
                prepare(image.as_ref(), &options),
                Err(ImageError::InvalidArgument { .. })
            ),
            "{options:?}"
        );
    }
}

#[test]
fn filters_black_pixels() {
    let filters = Filters {
        min_alpha: 0,
        white_threshold: 255,
        black_threshold: 10,
        min_saturation: 0.0,
    };
    assert!(!filters.keeps(Color::rgb(9, 9, 9)));
    assert!(!filters.keeps(Color::rgb(0, 0, 0)));
    assert!(filters.keeps(Color::rgb(10, 9, 9)));
    assert!(filters.keeps(Color::rgb(9, 9, 200)));
    let all = Filters::of(&SampleOptions::default());
    assert!(all.keep_all());
    assert!(all.keeps(Color::TRANSPARENT));
    assert!(all.keeps(Color::rgb(255, 255, 255)));
    // A black pixel has no saturation to test, so it is skipped.
    let saturated = Filters {
        min_saturation: 0.01,
        ..all
    };
    assert!(!saturated.keeps(Color::rgb(0, 0, 0)));
    assert!(saturated.keeps(Color::rgb(0, 0, 1)));
    assert!(!saturated.keeps(Color::rgb(7, 7, 7)));
}

/// Times the steps on a photo of 1000 x 1000 pixels. Run it with
/// `cargo test --release -p anyfiles_image --lib times_the_sample_steps
/// -- --ignored --nocapture`.
#[test]
#[ignore = "timing"]
fn times_the_sample_steps() {
    let image = image("alpha", 1, 1000, 1000);
    let time = |name: &str, options: &SampleOptions| {
        let start = std::time::Instant::now();
        let sample = prepare(image.as_ref(), options).unwrap();
        let prepared = start.elapsed();
        let selected = select(&sample, options.step, &Filters::of(options));
        println!(
            "{name}: prepare {prepared:?}, select {:?} ({} pixels)",
            start.elapsed() - prepared,
            selected.pixels.len()
        );
    };
    time("none", &SampleOptions::default());
    time(
        "downscale 5",
        &SampleOptions {
            downscale: 5.0,
            ..SampleOptions::default()
        },
    );
    time(
        "downscale 1.5",
        &SampleOptions {
            downscale: 1.5,
            ..SampleOptions::default()
        },
    );
    time(
        "posterize, clear, filters",
        &SampleOptions {
            posterize: Posterize {
                rgb: 5,
                alpha: 10,
                one_bit_alpha: Some(127),
            },
            clear_transparent: true,
            step: 1,
            min_alpha: 125,
            white_threshold: 250,
            black_threshold: 5,
            min_saturation: 0.1,
            ..SampleOptions::default()
        },
    );
    let start = std::time::Instant::now();
    let resized = jimp::resize(image.data(), 1000, 1000, 1500, 1300).unwrap();
    println!("jimp upscale to 1500 x 1300: {:?}", start.elapsed());
    assert_eq!(resized.len(), 1500 * 1300 * 4);
}

#[test]
fn select_keeps_the_shape_when_it_keeps_every_pixel() {
    let image = Sample::from_image(image("alpha", 5, 6, 4).as_ref());
    let all = Filters::of(&SampleOptions::default());
    assert_eq!(select(&image, 1, &all), image);
    let stepped = select(&image, 5, &all);
    assert_eq!((stepped.width, stepped.height), (5, 1));
    assert_eq!(stepped.pixels, [0, 5, 10, 15, 20].map(|i| image.pixels[i]));
    let none = Filters {
        min_alpha: 256,
        ..all
    };
    assert_eq!(select(&image, 1, &none), Sample::default());
    // A tiny image.
    let one = Sample::row(vec![Color::rgb(1, 2, 3)]);
    assert_eq!(select(&one, 10, &all), one);
}
