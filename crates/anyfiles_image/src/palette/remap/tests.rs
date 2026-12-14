use super::hilbert::{Direction, Step};
use super::search::min_index;
use super::*;
use crate::palette::color::WEB_PALETTE;
use crate::palette::fdlibm;
use crate::palette::test_support::{Kind, XorShift, test_image};

/// The palettes of `testPalette` in `tests/palette-reference/remap.mjs`.
fn test_palette(name: &str) -> Vec<Color> {
    match name {
        "one" => vec![Color::rgb(90, 140, 30)],
        "two" => vec![Color::rgb(20, 30, 40), Color::new(230, 220, 200, 128)],
        "web" => WEB_PALETTE
            .iter()
            .map(|[r, g, b]| Color::rgb(*r, *g, *b))
            .collect(),
        _ => {
            let count = if name == "random16" { 16 } else { 256 };
            let mut rng = XorShift::new(count);
            let mut colors: Vec<Color> = (0..count)
                .map(|_| {
                    let v = rng.next();
                    let a = [255, 200, 128, 64, 0][(rng.next() % 5) as usize];
                    Color::new(v as u8, (v >> 8) as u8, (v >> 16) as u8, a)
                })
                .collect();
            colors[count as usize - 1] = colors[5];
            colors
        }
    }
}

/// A case of `cases` in `remap.mjs`.
#[derive(Clone, Debug)]
struct Case {
    kind: Kind,
    seed: u32,
    width: u32,
    height: u32,
    palette: &'static str,
    distance: &'static str,
    dither: DitherOptions,
}

/// The cases of `cases` in `remap.mjs`, in the same order.
fn cases() -> Vec<Case> {
    let mut list = Vec::new();
    let mut add = |image: (Kind, u32, u32, u32),
                   palette: &'static str,
                   distance: &'static str,
                   kernel: &'static str,
                   change: &dyn Fn(&mut DitherOptions)| {
        let mut dither = DitherOptions::kernel(DitherKernel::from_name(kernel).unwrap());
        change(&mut dither);
        list.push(Case {
            kind: image.0,
            seed: image.1,
            width: image.2,
            height: image.3,
            palette,
            distance,
            dither,
        });
    };
    let keep = |_: &mut DitherOptions| {};
    let kernels = [
        "floyd-steinberg",
        "false-floyd-steinberg",
        "stucki",
        "atkinson",
        "jarvis",
        "burkes",
        "sierra",
        "two-sierra",
        "sierra-lite",
    ];
    for image in [(Kind::Photo, 1, 40, 30), (Kind::Alpha, 2, 40, 30)] {
        for kernel in ["none"].into_iter().chain(kernels).chain(["riemersma"]) {
            for palette in ["two", "random16", "web", "random256"] {
                add(image, palette, "euclidean", kernel, &keep);
            }
            if kernel != "none" && kernel != "riemersma" {
                add(image, "random16", "euclidean", kernel, &|d| {
                    d.serpentine = false
                });
            }
        }
        for distance in ColorDistance::ALL {
            for palette in ["two", "random16", "random256"] {
                for kernel in ["none", "floyd-steinberg", "riemersma"] {
                    if *distance != ColorDistance::Euclidean {
                        add(image, palette, distance.as_str(), kernel, &keep);
                    }
                }
            }
        }
        for kernel in ["floyd-steinberg", "stucki", "atkinson"] {
            for distance in ["euclidean", "ciede2000", "manhattan"] {
                add(image, "random16", distance, kernel, &|d| {
                    d.min_distance = 0.05
                });
                add(image, "random16", distance, kernel, &|d| {
                    d.min_distance = 0.2
                });
                add(image, "random16", distance, kernel, &|d| {
                    d.gimp_error = true
                });
                add(image, "web", distance, kernel, &|d| {
                    d.gimp_error = true;
                    d.serpentine = false;
                    d.min_distance = 0.02;
                });
            }
        }
        for (queue_size, propagation) in [
            (2, 1.0),
            (4, 0.5),
            (5, 1.0),
            (32, 1.0),
            (16, 0.0),
            (16, 2.0),
            (100, 0.25),
        ] {
            let change = |d: &mut DitherOptions| {
                d.queue_size = queue_size;
                d.propagation = propagation;
            };
            add(image, "random16", "euclidean", "riemersma", &change);
            add(image, "web", "pngquant", "riemersma", &change);
        }
    }
    for (w, h) in [(1, 1), (3, 1), (1, 5), (2, 2), (70, 9), (9, 70), (33, 1)] {
        for kernel in ["none", "floyd-steinberg", "jarvis", "riemersma"] {
            add(
                (Kind::Photo, 3, w, h),
                "random16",
                "euclidean",
                kernel,
                &keep,
            );
            add((Kind::Alpha, 4, w, h), "one", "euclidean", kernel, &keep);
        }
    }
    list
}

fn fnv1a32(indices: &[u32]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for index in indices {
        for byte in index.to_le_bytes() {
            h ^= u32::from(byte);
            h = h.wrapping_mul(0x0100_0193);
        }
    }
    h
}

/// The output of `node tests/palette-reference/remap.mjs`.
#[rustfmt::skip]
const EXPECTED: [u32; 442] = [
0xd47b7514, 0x132d5e3a, 0x077f920f, 0xc2e18467, 0x3fb97b84, 0x1fe636fa, 0x89da5191, 0x00a82ee9,
0x1cdd8469, 0xc64c4794, 0xeda08c78, 0x6a3255db, 0x594dd28f, 0x28b6444f, 0x2e68dca4, 0x8fffeabc,
0xe294c0c6, 0x7f8318fe, 0x4c571ea0, 0xbf560365, 0x1922781f, 0x5be76770, 0x4e065498, 0xdda9009d,
0x62e667d5, 0xed3a7aa7, 0x5b87a9e3, 0x90f2fb37, 0xdca2b0f0, 0x072c06d4, 0x93794c74, 0x94a56a3b,
0x41758274, 0x7a89aed9, 0x4b699415, 0xa46c97a8, 0x39bebb85, 0xa2f2062a, 0x10f6680f, 0x25fff584,
0x738884c7, 0xb7c3a43f, 0x616020dc, 0x7355b9af, 0xe6826034, 0x67c8e8c9, 0x6a344733, 0x98d72c05,
0xbf442fa0, 0xf259c9f4, 0x7119f088, 0x6da1ddde, 0x634006d7, 0xf96bc134, 0xf73c1f24, 0x6e2b22e5,
0x5a7680cd, 0x70f15e0c, 0x6ed66fcf, 0x820f23c4, 0x8d46933c, 0x1ee4f773, 0xa1bd0cd5, 0x24527d55,
0xcc9aad85, 0x50334ce3, 0x3b2d1839, 0xb18d4b84, 0x8133b0d7, 0x7a458f47, 0x57c0969a, 0x8095cf85,
0xbecdc744, 0x07d7cb25, 0xd211cd67, 0xf5d7e910, 0x0175e1f3, 0xe04900d5, 0x6b426a9e, 0xc890f904,
0x41ea81f4, 0x5916c055, 0xee5f0ce5, 0x0428ec0b, 0x353c5fa8, 0x867ffe7d, 0xa77f490c, 0x71ac89a2,
0x0f5776f9, 0x3d0c6574, 0x00c84904, 0x9fde2284, 0x4682f8a1, 0x5f7610f1, 0xfff52062, 0x2a48491a,
0x83305703, 0x30b9690f, 0x469dac34, 0x6c6d91d4, 0x1f6ddb14, 0xba970fc3, 0x2e470a12, 0x3e3db18d,
0xb2c89d31, 0x1a21395f, 0xa40e2846, 0x825f3fa4, 0x67e62a75, 0xf622c2d5, 0x9b482a01, 0x5d460528,
0x8b367ea4, 0xf68525f6, 0xb1f955d8, 0xb1898ee5, 0xc469c074, 0xea837e85, 0x25c84fe5, 0x058bf1ca,
0x2b28b1a1, 0xda87dc71, 0x4bbb1a66, 0x73dae520, 0x470b5428, 0xa7bafc35, 0xa66341f5, 0xff4bf265,
0x6866e624, 0x1bcc7f3f, 0x83585590, 0x92d0970d, 0xae02e849, 0x5c1b9f54, 0xba8adf35, 0x5170e044,
0x265c7e05, 0x130ea8d8, 0x953006ee, 0x143a31b0, 0x75aca554, 0x305f73fb, 0xce96c968, 0x1fe636fa,
0x7cecfffe, 0x7579cf37, 0xeb600967, 0x2b28b1a1, 0x046a7d45, 0x94993566, 0xfa3e7bd5, 0xa90e89ad,
0x03b37513, 0x0ea91e60, 0xd5370026, 0x4f1ad41e, 0xadbdd693, 0x667cdbb8, 0x233e07f4, 0xab8755c7,
0xa20c923d, 0xdfc408d6, 0x724c1a30, 0xc19b5a99, 0x03db91c4, 0x81e96817, 0x9e8eb94b, 0x1922781f,
0x09aa9ea3, 0x0f47e42f, 0x98837926, 0x280980af, 0x8c052790, 0xe0494d64, 0xd05b6e74, 0x69eefe87,
0x92ab746b, 0x64b50d21, 0x52c4512a, 0xcc0bc35d, 0x0cae7e36, 0xb8f62c14, 0xf375796d, 0xa2c8618c,
0xc6ac83ce, 0x958c1983, 0xa1e6b10e, 0x132d5e3a, 0x077f920f, 0x62655755, 0x8de8feb7, 0x4513dcd5,
0x7e1aca01, 0x8571ee15, 0xa106b659, 0xc9688149, 0x3d824418, 0x3fdfece4, 0xd1329044, 0x6b2635a3,
0x44d73a15, 0x8fd8e380, 0xe45bb905, 0x30f127ae, 0xbd8cd587, 0x3909c1d9, 0xcf0898a8, 0xc5529ce5,
0x8715a2d9, 0xa455268b, 0x74f499b1, 0x0f5adeed, 0x28b3ebf5, 0x44c78c7c, 0x16af80c2, 0x9035e072,
0xb591d229, 0x96ed1ad5, 0x57103297, 0x067d0b9d, 0xba7078dd, 0xb63bebb6, 0x7ce6a1d4, 0x54d050d3,
0xfd696c92, 0x53567d4f, 0x076e3e9b, 0x5029f185, 0xc4cddb6c, 0x6e95a4c5, 0xad53cfc6, 0x7137d0a0,
0xbb6ac735, 0xa0989e08, 0xa36a552c, 0xc1052b39, 0xb3935dc9, 0x1a6d38f4, 0x576492e1, 0xdd1ba24c,
0x585443a1, 0x877a5eac, 0x3b0523f4, 0xe28f20fb, 0x6cd925b7, 0x41dba959, 0xcad92334, 0x68b279d5,
0xeba7ac84, 0xd4b4674d, 0x7c069de9, 0xff4db805, 0x601e5488, 0x5cff8c40, 0x24e22f3a, 0x5e599f24,
0xf965ddc4, 0xc677c465, 0x23778145, 0x71d26e45, 0x7aa1a2f0, 0x9c5779d3, 0x42de17e5, 0x154140f2,
0x84826705, 0x7ea11f35, 0xcf8fed84, 0x31878548, 0x47ee9a1a, 0x3fb28e78, 0x105d471d, 0x6d2c7cd3,
0x62967dc9, 0xaba23374, 0xb46393c4, 0x10d9ca15, 0xe7d04cfa, 0x15302180, 0x4f900cdb, 0x0c78139f,
0xc3c79ada, 0xe31e7f9b, 0xdf2b6f14, 0x9ef3d194, 0x0f8fc5a5, 0xa6d6cdfa, 0x08fce36c, 0x42dbf4b4,
0xcadad6fb, 0xa7d904f2, 0xc740bbd4, 0xd9ca0814, 0x7b69c9a4, 0xa0b5ecd5, 0x1570b5b5, 0x9be38277,
0xbcc18120, 0x521343f9, 0xb1fa2b39, 0x5adbd439, 0x9ad07cf5, 0xddfd8025, 0x8e0af3b4, 0xe2abd28f,
0x476c92ae, 0x53359e09, 0x9df49f56, 0x10cc739b, 0x9b2312ad, 0x8c71a484, 0x8c9cdcf5, 0x05a7b9c5,
0x08cf0ba6, 0x1a7037ff, 0x19b14ba6, 0x717d21ce, 0xe989621b, 0xf81424ae, 0xbe8337b4, 0x97115115,
0xd862a475, 0xcc90f4f7, 0xee0ce337, 0x618706a0, 0x5b354100, 0xcc3e58be, 0x0871047d, 0xe4c957e5,
0x672245a4, 0xd4f82584, 0xccd667e1, 0xd6e56bc4, 0xe309b930, 0x953af787, 0x979a17ca, 0x6bd39b4d,
0x59ebe3c3, 0x8a2505d2, 0x2254ec0b, 0xceb72009, 0xb1fcf40d, 0xe7e1f34d, 0x115c5d16, 0x354c2d91,
0x1c9f2a5d, 0x01539dd8, 0x2c8e0f6d, 0x8b8b1185, 0x0f9bd40f, 0x35d341b7, 0x872ed946, 0xab708fff,
0x731b75a0, 0x09455b6b, 0xfb59489c, 0xb6b95542, 0x2e356879, 0xde4d882c, 0x4370a0f9, 0x2f3553c5,
0x906d912e, 0xc9408476, 0x77aa9bce, 0x147bf7bb, 0xd8df1174, 0x84234f5a, 0xdecd42de, 0x0814a79e,
0xf7fb9daf, 0xc219abea, 0x5de44815, 0x970cf735, 0x7ea2af66, 0xe34f45ff, 0x2d251d3b, 0x8821e670,
0xab223243, 0x48032722, 0xa7ad0851, 0x6243d300, 0xa106b659, 0xea522a6f, 0xe2073932, 0xa482ccb8,
0x64f2b503, 0x3d38f0ac, 0x9bc23426, 0x4b95f515, 0x9bc23426, 0x4b95f515, 0x9bc23426, 0x4b95f515,
0x9bc23426, 0x4b95f515, 0xa893b2d6, 0xe23c62b5, 0xa893b2d6, 0xe23c62b5, 0xa893b2d6, 0xe23c62b5,
0xa893b2d6, 0xe23c62b5, 0xfe485786, 0xb9fee455, 0xfe485786, 0xb9fee455, 0xfe485786, 0xb9fee455,
0xfe485786, 0xb9fee455, 0xd76d4b25, 0x69691905, 0xd76d4b25, 0x69691905, 0xd76d4b25, 0x69691905,
0xd76d4b25, 0x69691905, 0x4c3f3d0c, 0x33726fa5, 0x425a9cea, 0x33726fa5, 0x0a5febf8, 0x33726fa5,
0x94b1455c, 0x33726fa5, 0x22c0cf3c, 0x33726fa5, 0x19b00ca8, 0x33726fa5, 0x3c9b88b9, 0x33726fa5,
0x1290c996, 0x33726fa5, 0xfdd22dd9, 0xe19e2f15, 0x4c9dfbca, 0xe19e2f15, 0x643de9e5, 0xe19e2f15,
0x17b484a6, 0xe19e2f15,
];

fn run(case: &Case) -> Vec<u32> {
    let image = test_image(case.seed, case.width, case.height, case.kind);
    let options = RemapOptions {
        dither: case.dither,
        distance: ColorDistance::from_name(case.distance).unwrap(),
        clear_transparent: false,
    };
    remap(&image, &test_palette(case.palette), &options).unwrap()
}

#[test]
fn remap_matches_image_q() {
    let cases = cases();
    assert_eq!(cases.len(), EXPECTED.len());
    let failures: Vec<String> = cases
        .iter()
        .zip(EXPECTED)
        .enumerate()
        .filter_map(|(i, (case, expected))| {
            let actual = fnv1a32(&run(case));
            (actual != expected).then(|| format!("{i}: {case:?}: {actual:#010x}"))
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn options(kernel: DitherKernel) -> RemapOptions {
    RemapOptions {
        dither: DitherOptions::kernel(kernel),
        ..RemapOptions::default()
    }
}

#[test]
fn nearest_color_takes_the_lowest_index_of_a_tie() {
    let palette = [
        Color::rgb(10, 10, 10),
        Color::rgb(30, 10, 10),
        Color::rgb(10, 30, 10),
        Color::rgb(30, 10, 10),
    ];
    let color = Color::rgb(20, 10, 10);
    assert_eq!(
        nearest_color(&palette, color, ColorDistance::Euclidean),
        (0, 10.0)
    );
    assert_eq!(
        nearest_color(&palette, Color::rgb(30, 11, 10), ColorDistance::Manhattan),
        (1, 1.0)
    );
    // Equal colors: the first one.
    assert_eq!(
        nearest_color(&palette, Color::rgb(31, 10, 10), ColorDistance::Euclidean),
        (1, 1.0)
    );
    // Without alpha, colors that differ only in alpha tie.
    let palette = [Color::new(5, 5, 5, 0), Color::rgb(5, 5, 5)];
    let (index, distance) = nearest_color(
        &palette,
        Color::rgb(5, 5, 5),
        ColorDistance::EuclideanBt709NoAlpha,
    );
    assert_eq!((index, distance), (0, 0.0));
    assert_eq!(
        nearest_color(&palette, Color::rgb(5, 5, 5), ColorDistance::Euclidean),
        (1, 0.0)
    );
    // The distance is `calculateRaw(color, paletteColor)`: pngquant is not
    // symmetric.
    let (_, distance) = nearest_color(
        &[Color::new(0, 0, 0, 0)],
        Color::rgb(0, 0, 0),
        ColorDistance::Pngquant,
    );
    assert_eq!(distance, 3.0 * 255.0 * 255.0);
    assert_eq!(
        nearest_color(&[], color, ColorDistance::Euclidean),
        (0, f64::INFINITY)
    );
}

#[test]
fn plane_search_equals_the_search_of_each_color() {
    // Palette lengths around `DISTANCE_BLOCK`, with duplicate colors, so
    // that the first of equal distances must win.
    let mut rng = crate::palette::test_support::XorShift::new(3);
    for len in [1, 2, 5, 63, 64, 65, 127, 128, 130, 256] {
        let palette: Vec<Color> = (0..len)
            .map(|i| {
                if i % 9 == 4 {
                    Color::new(10, 20, 30, 255)
                } else {
                    Color::from_rgba(rng.next().to_le_bytes())
                }
            })
            .collect();
        for distance in ColorDistance::ALL.iter().copied() {
            let searcher = Searcher::new(&palette, distance);
            for _ in 0..50 {
                let [r, g, b, a] = rng.next().to_le_bytes().map(f64::from);
                let color = if rng.next().is_multiple_of(4) {
                    [10.0, 20.0, 30.0, 255.0]
                } else {
                    [r + 0.25, g, b - 0.5, a]
                };
                let (index, value) = min_index(
                    palette
                        .iter()
                        .map(|other| distance.raw(color, other.to_f64())),
                );
                let expected = (index, value.expect("a finite distance"));
                assert_eq!(searcher.search(color), expected, "{distance:?} {len}");
            }
        }
    }
}

#[test]
fn nearest_color_equals_the_search_of_remap() {
    let palette = test_palette("random256");
    let image = test_image(5, 16, 16, Kind::Alpha);
    for distance in ColorDistance::ALL {
        let options = RemapOptions {
            distance: *distance,
            ..RemapOptions::default()
        };
        let indices = remap(&image, &palette, &options).unwrap();
        for (pixel, index) in image.pixels.iter().zip(indices) {
            let (nearest, value) = nearest_color(&palette, *pixel, *distance);
            assert_eq!(nearest as u32, index);
            assert_eq!(
                value,
                distance.raw(pixel.to_f64(), palette[nearest].to_f64())
            );
        }
    }
}

#[test]
fn strength_scales_the_error() {
    let palette = test_palette("random16");
    let image = test_image(1, 40, 30, Kind::Photo);
    let none = remap(&image, &palette, &options(DitherKernel::None)).unwrap();
    for kernel in [DitherKernel::FloydSteinberg, DitherKernel::Riemersma] {
        let mut options = options(kernel);
        let full = remap(&image, &palette, &options).unwrap();
        options.dither.strength = 0.0;
        assert_eq!(remap(&image, &palette, &options).unwrap(), none);
        options.dither.strength = 0.5;
        let half = remap(&image, &palette, &options).unwrap();
        assert_ne!(half, none);
        assert_ne!(half, full);
    }
}

#[test]
fn clear_transparent_maps_alpha_0_to_the_transparent_color() {
    let palette = [
        Color::rgb(0, 0, 0),
        Color::rgb(255, 255, 255),
        Color::TRANSPARENT,
    ];
    let mut options = options(DitherKernel::None);
    options.clear_transparent = true;
    // A pixel with alpha 0 that is not cleared still maps to the color
    // nearest (0, 0, 0, 0).
    let image = Sample::row(vec![
        Color::new(250, 250, 250, 0),
        Color::rgb(250, 250, 250),
    ]);
    assert_eq!(remap(&image, &palette, &options).unwrap(), [2, 1]);
    options.clear_transparent = false;
    assert_eq!(remap(&image, &palette, &options).unwrap(), [1, 1]);

    // Floyd–Steinberg left to right with the GIMP error: the transparent
    // pixel gets 26.25 from the first pixel, maps to index 2, and passes
    // 26 * 7 / 16 to the last pixel, which becomes white. With
    // `clear_transparent`, it passes nothing.
    let image = Sample::row(vec![
        Color::rgb(60, 60, 60),
        Color::TRANSPARENT,
        Color::rgb(120, 120, 120),
    ]);
    let mut options = options_with(DitherKernel::FloydSteinberg, |d| {
        d.serpentine = false;
        d.gimp_error = true;
    });
    assert_eq!(remap(&image, &palette, &options).unwrap(), [0, 2, 1]);
    options.clear_transparent = true;
    assert_eq!(remap(&image, &palette, &options).unwrap(), [0, 2, 0]);

    // Riemersma with a queue of 2 (weights 0.5 and 1): the transparent
    // pixel takes a place in the queue, so the last pixel gets half the
    // error of the first one, 120, and becomes black. With
    // `clear_transparent`, the queue skips the pixel: 140 becomes white.
    let mut order = Vec::new();
    hilbert_curve(3, 1, |x, y| order.push((x, y)));
    assert_eq!(order, [(0, 0), (1, 0), (2, 0)]);
    let image = Sample::row(vec![
        Color::rgb(40, 40, 40),
        Color::TRANSPARENT,
        Color::rgb(100, 100, 100),
    ]);
    let mut options = options_with(DitherKernel::Riemersma, |d| d.queue_size = 2);
    assert_eq!(remap(&image, &palette, &options).unwrap(), [0, 2, 0]);
    options.clear_transparent = true;
    assert_eq!(remap(&image, &palette, &options).unwrap(), [0, 2, 1]);
}

fn options_with(kernel: DitherKernel, change: impl Fn(&mut DitherOptions)) -> RemapOptions {
    let mut options = options(kernel);
    change(&mut options.dither);
    options
}

#[test]
fn clear_transparent_keeps_the_other_pixels() {
    let palette = test_palette("random16");
    let transparent = nearest_color(&palette, Color::TRANSPARENT, ColorDistance::Euclidean).0;
    let mut image = test_image(2, 40, 30, Kind::Alpha);
    for pixel in &mut image.pixels {
        if pixel.a == 0 {
            *pixel = Color::TRANSPARENT;
        }
    }
    for kernel in DitherKernel::ALL {
        let mut options = options(*kernel);
        options.clear_transparent = true;
        let cleared = remap(&image, &palette, &options).unwrap();
        for (pixel, index) in image.pixels.iter().zip(&cleared) {
            if pixel.a == 0 {
                assert_eq!(*index as usize, transparent);
            }
        }
        // Without a transparent pixel, the option changes nothing.
        let opaque = test_image(1, 40, 30, Kind::Photo);
        let with = remap(&opaque, &palette, &options).unwrap();
        options.clear_transparent = false;
        assert_eq!(with, remap(&opaque, &palette, &options).unwrap());
    }
}

#[test]
fn invalid_options_fail() {
    let palette = [Color::rgb(1, 2, 3)];
    let image = test_image(1, 4, 4, Kind::Photo);
    let fails = |options: RemapOptions, palette: &[Color]| {
        matches!(
            remap(&image, palette, &options),
            Err(ImageError::InvalidArgument { .. })
        )
    };
    assert!(fails(RemapOptions::default(), &[]));
    let invalid: [&dyn Fn(&mut DitherOptions); 10] = [
        &|d| d.strength = -0.1,
        &|d| d.strength = 1.5,
        &|d| d.strength = f64::NAN,
        &|d| d.min_distance = -0.01,
        &|d| d.min_distance = 1.01,
        &|d| d.queue_size = 1,
        &|d| d.queue_size = 0,
        &|d| d.propagation = -1.0,
        &|d| d.propagation = f64::NAN,
        &|d| d.propagation = f64::INFINITY,
    ];
    for change in invalid {
        for kernel in DitherKernel::ALL {
            let mut options = options(*kernel);
            change(&mut options.dither);
            assert!(fails(options, &palette), "{options:?}");
        }
    }
    let valid: [&dyn Fn(&mut DitherOptions); 6] = [
        &|d| d.strength = 0.0,
        &|d| d.strength = 1.0,
        &|d| d.min_distance = 1.0,
        &|d| d.queue_size = 2,
        &|d| d.propagation = 0.0,
        &|d| d.propagation = 100.0,
    ];
    for change in valid {
        let mut options = options(DitherKernel::Riemersma);
        change(&mut options.dither);
        assert!(remap(&image, &palette, &options).is_ok(), "{options:?}");
    }
}

#[test]
fn infinite_propagation_does_not_change_the_mapped_color() {
    // `0 * infinity` is NaN, which `round_channel` turns into 0. A red pixel
    // would map to black if the option were accepted.
    let palette = [Color::rgb(0, 0, 0), Color::rgb(255, 0, 0)];
    let image = Sample::row(vec![Color::rgb(255, 0, 0)]);
    let options = options_with(DitherKernel::Riemersma, |d| {
        d.queue_size = 2;
        d.propagation = f64::INFINITY;
    });
    assert!(matches!(
        remap(&image, &palette, &options),
        Err(ImageError::InvalidArgument { .. })
    ));
    let finite = options_with(DitherKernel::Riemersma, |d| {
        d.queue_size = 2;
        d.propagation = 1.0;
    });
    assert_eq!(remap(&image, &palette, &finite).unwrap(), [1]);
}

#[test]
fn a_sample_of_the_wrong_size_fails() {
    let image = Sample {
        width: 3,
        height: 2,
        pixels: vec![Color::rgb(0, 0, 0); 5],
    };
    let result = remap(&image, &[Color::rgb(0, 0, 0)], &RemapOptions::default());
    assert!(matches!(result, Err(ImageError::InvalidImage { .. })));
}

#[test]
fn an_empty_image_gives_no_indices() {
    for kernel in DitherKernel::ALL {
        for (width, height) in [(0, 0), (0, 5), (5, 0)] {
            let image = Sample {
                width,
                height,
                pixels: Vec::new(),
            };
            let result = remap(&image, &[Color::rgb(0, 0, 0)], &options(*kernel));
            assert_eq!(result.unwrap(), Vec::<u32>::new());
        }
    }
}

/// `hilbertCurve` of image-q without the skipped walks.
fn full_hilbert_curve(width: usize, height: usize) -> Vec<(usize, usize)> {
    fn walk(state: &mut (i64, i64, Vec<(i64, i64)>), level: usize, direction: Direction) {
        if level < 1 {
            return;
        }
        for step in direction.steps() {
            match step {
                Step::Walk(child) => walk(state, level - 1, child),
                Step::Visit(movement) => {
                    state.2.push((state.0, state.1));
                    let (dx, dy) = movement.delta();
                    state.0 += dx;
                    state.1 += dy;
                }
            }
        }
    }
    let level = (fdlibm::log(width.max(height) as f64) / fdlibm::log(2.0) + 1.0).floor();
    let mut state = (0, 0, Vec::new());
    walk(&mut state, level as usize, Direction::Up);
    state.2.push((state.0, state.1));
    state
        .2
        .into_iter()
        .filter(|(x, y)| (0..width as i64).contains(x) && (0..height as i64).contains(y))
        .map(|(x, y)| (x as usize, y as usize))
        .collect()
}

#[test]
fn skipped_walks_keep_the_order_of_the_curve() {
    let mut sizes: Vec<(usize, usize)> = Vec::new();
    for width in 1..=17 {
        for height in 1..=17 {
            sizes.push((width, height));
        }
    }
    sizes.extend([(1, 100), (100, 3), (64, 64), (65, 2), (128, 1), (129, 1)]);
    for (width, height) in sizes {
        let mut order = Vec::new();
        hilbert_curve(width, height, |x, y| order.push((x, y)));
        assert_eq!(order, full_hilbert_curve(width, height), "{width}x{height}");
        assert_eq!(order.len(), width * height);
    }
}

/// Prints the time of the remap of a 1-megapixel photo. Run with
/// `cargo test --release -p anyfiles_image --lib remap_timing --
/// --ignored --nocapture`.
#[test]
#[ignore]
fn remap_timing() {
    let image = test_image(9, 1000, 1000, Kind::Photo);
    for (palette, distance, kernel) in [
        ("random256", ColorDistance::Euclidean, DitherKernel::None),
        (
            "random256",
            ColorDistance::Euclidean,
            DitherKernel::FloydSteinberg,
        ),
        ("random256", ColorDistance::Euclidean, DitherKernel::Jarvis),
        (
            "random256",
            ColorDistance::Euclidean,
            DitherKernel::Riemersma,
        ),
        (
            "random16",
            ColorDistance::Euclidean,
            DitherKernel::FloydSteinberg,
        ),
        (
            "random256",
            ColorDistance::Manhattan,
            DitherKernel::FloydSteinberg,
        ),
        (
            "random256",
            ColorDistance::Pngquant,
            DitherKernel::FloydSteinberg,
        ),
        ("random256", ColorDistance::Ciede2000, DitherKernel::None),
        (
            "random256",
            ColorDistance::Ciede2000,
            DitherKernel::FloydSteinberg,
        ),
        (
            "random16",
            ColorDistance::Ciede2000,
            DitherKernel::FloydSteinberg,
        ),
        (
            "random256",
            ColorDistance::Cie94Textiles,
            DitherKernel::FloydSteinberg,
        ),
    ] {
        let palette = test_palette(palette);
        let options = RemapOptions {
            dither: DitherOptions::kernel(kernel),
            distance,
            clear_transparent: false,
        };
        let start = std::time::Instant::now();
        let indices = remap(&image, &palette, &options).unwrap();
        let elapsed = start.elapsed();
        let start = std::time::Instant::now();
        let quality = crate::palette::quality::mse(&image.pixels, &palette, &indices);
        println!(
            "{} colors, {}, {}: {elapsed:?} (mse {quality:.1} in {:?})",
            palette.len(),
            distance.as_str(),
            kernel.as_str(),
            start.elapsed()
        );
    }
}

#[test]
fn the_queue_size_has_an_upper_limit() {
    let palette = [Color::rgb(0, 0, 0), Color::rgb(255, 255, 255)];
    let image = Sample::row(vec![Color::rgb(200, 200, 200)]);
    let with_size =
        |queue_size| options_with(DitherKernel::Riemersma, |d| d.queue_size = queue_size);
    // The limit does not depend on the image. A larger queue fails before
    // it allocates anything.
    for queue_size in [MAX_QUEUE_SIZE + 1, u32::MAX] {
        for kernel in DitherKernel::ALL {
            let mut options = with_size(queue_size);
            options.dither.kernel = *kernel;
            assert!(
                matches!(
                    remap(&image, &palette, &options),
                    Err(ImageError::InvalidArgument { .. })
                ),
                "{kernel:?} {queue_size}"
            );
        }
    }
    assert_eq!(
        remap(&image, &palette, &with_size(MAX_QUEUE_SIZE)).unwrap(),
        [1]
    );
}
