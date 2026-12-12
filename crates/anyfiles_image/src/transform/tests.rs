use super::*;

/// A small pseudo-random generator, so that the tests need no dependency.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }

    fn image(&mut self, width: u32, height: u32) -> RawImage {
        let data = (0..width * height * 4).map(|_| self.next() as u8).collect();
        RawImage::new(width, height, PixelFormat::Rgba8, data).unwrap()
    }
}

/// The reference of the box filter, as JavaScript writes it.
fn reference_box(image: RawImageRef<'_>, width: u32, height: u32) -> Vec<u8> {
    let (sw, sh) = (image.width() as usize, image.height() as usize);
    let (tw, th) = (width as usize, height as usize);
    let source = image.data();
    let x_ratio = sw as f64 / tw as f64;
    let y_ratio = sh as f64 / th as f64;
    let mut target = vec![0u8; tw * th * 4];
    for ty in 0..th {
        let y0 = (ty as f64 * y_ratio).floor() as usize;
        let y1 = sh.min((y0 + 1).max(((ty + 1) as f64 * y_ratio).floor() as usize));
        for tx in 0..tw {
            let x0 = (tx as f64 * x_ratio).floor() as usize;
            let x1 = sw.min((x0 + 1).max(((tx + 1) as f64 * x_ratio).floor() as usize));
            let mut sum = [0f64; 4];
            let mut count = 0f64;
            for y in y0..y1 {
                for x in x0..x1 {
                    for c in 0..4 {
                        sum[c] += f64::from(source[(y * sw + x) * 4 + c]);
                    }
                    count += 1.0;
                }
            }
            for c in 0..4 {
                // Math.round: half up.
                target[(ty * tw + tx) * 4 + c] = (sum[c] / count + 0.5).floor() as u8;
            }
        }
    }
    target
}

fn reference_alpha_bounds(image: RawImageRef<'_>, min_alpha: u8) -> Option<Rect> {
    let (width, height) = (image.width() as i64, image.height() as i64);
    let (mut left, mut top, mut right, mut bottom) = (width, height, -1, -1);
    for y in 0..height {
        for x in 0..width {
            if image.data()[((y * width + x) * 4 + 3) as usize] < min_alpha {
                continue;
            }
            left = left.min(x);
            right = right.max(x);
            top = top.min(y);
            bottom = bottom.max(y);
        }
    }
    (right >= 0).then(|| Rect {
        x: left as u32,
        y: top as u32,
        width: (right - left + 1) as u32,
        height: (bottom - top + 1) as u32,
    })
}

fn sized(width: u32, height: u32) -> ResizeOptions {
    ResizeOptions::new(Some(width), Some(height))
}

#[test]
fn box_matches_the_reference() {
    let mut rng = Lcg(1);
    let sizes = [
        // Integer ratios, non-integer ratios, a ratio of 1, upscaling,
        // and one side up while the other side goes down.
        ((8, 6), (4, 3)),
        ((8, 7), (4, 3)),
        ((9, 6), (4, 3)),
        ((131_074, 2), (65_537, 1)),
        ((2, 131_074), (1, 65_537)),
        ((12, 9), (3, 3)),
        ((17, 13), (5, 4)),
        ((10, 7), (3, 6)),
        ((9, 9), (9, 9)),
        ((7, 5), (7, 2)),
        ((3, 2), (8, 7)),
        ((5, 4), (13, 11)),
        ((16, 3), (6, 9)),
        ((1, 1), (3, 2)),
        ((31, 1), (1, 1)),
    ];
    for ((sw, sh), (tw, th)) in sizes {
        let image = rng.image(sw, sh);
        let resized = resize(image.as_ref(), &sized(tw, th)).unwrap();
        assert_eq!(
            resized.dimensions(),
            Dimensions {
                width: tw,
                height: th
            }
        );
        assert_eq!(
            resized.data(),
            reference_box(image.as_ref(), tw, th),
            "{sw}x{sh} -> {tw}x{th}"
        );
    }
    for _ in 0..200 {
        let (sw, sh) = (1 + rng.next() % 40, 1 + rng.next() % 40);
        let (tw, th) = (1 + rng.next() % 40, 1 + rng.next() % 40);
        let image = rng.image(sw, sh);
        let resized = resize(image.as_ref(), &sized(tw, th)).unwrap();
        assert_eq!(
            resized.data(),
            reference_box(image.as_ref(), tw, th),
            "{sw}x{sh} -> {tw}x{th}"
        );
    }
}

#[test]
fn box_sums_do_not_depend_on_the_integer_type() {
    // Images with very many rows use 64-bit column sums. Check that path
    // with small images.
    let mut rng = Lcg(6);
    for _ in 0..50 {
        let (sw, sh) = (1 + rng.next() % 30, 1 + rng.next() % 30);
        let (tw, th) = (1 + rng.next() % 30, 1 + rng.next() % 30);
        let image = rng.image(sw, sh);
        let (xs, ys) = (box_spans(sw, tw), box_spans(sh, th));
        let (mut narrow, mut wide) = (Vec::new(), Vec::new());
        box_sums_u32(image.as_ref(), &xs, &ys, &mut narrow);
        box_sums_u64(image.as_ref(), &xs, &ys, &mut wide);
        assert_eq!(narrow, wide);
        assert_eq!(wide, reference_box(image.as_ref(), tw, th));
    }
}

#[test]
fn box_rounds_half_up() {
    // The mean of 0 and 1 is 0.5, which rounds to 1.
    let image = RawImage::new(2, 1, PixelFormat::Rgba8, vec![0, 0, 0, 0, 1, 1, 1, 1]).unwrap();
    let resized = resize(image.as_ref(), &sized(1, 1)).unwrap();
    assert_eq!(resized.data(), [1, 1, 1, 1]);

    // The four-pixel average rounds each channel independently, including alpha.
    let image = RawImage::new(
        2,
        2,
        PixelFormat::Rgba8,
        vec![0, 0, 255, 0, 1, 1, 255, 0, 0, 1, 255, 0, 0, 0, 254, 2],
    )
    .unwrap();
    let resized = resize(image.as_ref(), &sized(1, 1)).unwrap();
    assert_eq!(resized.data(), [0, 1, 255, 1]);

    // Check the 40-bit reciprocal formula at boundary counts and remainders.
    for count in [1u32, 2, 3, 4, 7, 255, 256, 1023, 65534, 65535] {
        let recip = (1u64 << 40).div_ceil(u64::from(count));
        let half = count >> 1;
        let exact = |s: u32| ((2 * u64::from(s) + u64::from(count)) / (2 * u64::from(count))) as u8;
        for q in [0u32, 1, 127, 254, 255] {
            for r in [0, half.saturating_sub(1), half, count - 1] {
                let s = q * count + r;
                if s <= 255 * count {
                    let fast = ((u64::from(s + half) * recip) >> 40) as u8;
                    assert_eq!(fast, exact(s), "count={count} s={s}");
                }
            }
        }
    }
}

#[test]
fn nearest_takes_the_center_pixel() {
    let image = RawImage::new(4, 1, PixelFormat::Rgba8, (0..16).collect::<Vec<u8>>()).unwrap();
    let options = ResizeOptions {
        filter: ResizeFilter::Nearest,
        ..sized(2, 1)
    };
    let resized = resize(image.as_ref(), &options).unwrap();
    // Centers 1 and 3.
    assert_eq!(resized.data(), [4, 5, 6, 7, 12, 13, 14, 15]);
    let options = ResizeOptions {
        filter: ResizeFilter::Nearest,
        ..sized(8, 1)
    };
    let resized = resize(image.as_ref(), &options).unwrap();
    let firsts: Vec<u8> = resized.data().chunks(4).map(|p| p[0]).collect();
    assert_eq!(firsts, [0, 0, 4, 4, 8, 8, 12, 12]);
}

#[test]
fn jimp_filter_uses_the_jimp_resizer() {
    let image = Lcg(7).image(23, 17);
    for (width, height) in [(5, 4), (40, 30), (23, 3), (7, 17), (50, 2)] {
        let options = ResizeOptions {
            filter: ResizeFilter::Jimp,
            ..sized(width, height)
        };
        let resized = resize(image.as_ref(), &options).unwrap();
        assert_eq!(
            resized.data(),
            jimp::resize(image.data(), 23, 17, width, height).unwrap()
        );
    }
    assert_eq!(ResizeFilter::from_name("jimp"), Some(ResizeFilter::Jimp));
}

#[test]
fn same_size_copies_the_pixels() {
    let image = Lcg(2).image(5, 3);
    for filter in ResizeFilter::ALL {
        let options = ResizeOptions {
            filter: *filter,
            ..sized(5, 3)
        };
        assert_eq!(resize(image.as_ref(), &options).unwrap(), image);
    }
}

#[test]
fn calculates_the_target_size() {
    let source = Dimensions {
        width: 2880,
        height: 1800,
    };
    let size = |width, height, fit| {
        let options = ResizeOptions {
            fit,
            ..ResizeOptions::new(width, height)
        };
        resize_dimensions(source, &options).map(|d| (d.width, d.height))
    };
    assert_eq!(
        size(Some(1440), Some(900), ResizeFit::Fill),
        Ok((1440, 900))
    );
    assert_eq!(size(Some(100), Some(100), ResizeFit::Fill), Ok((100, 100)));
    assert_eq!(size(Some(768), None, ResizeFit::Fill), Ok((768, 480)));
    assert_eq!(size(None, Some(480), ResizeFit::Inside), Ok((768, 480)));
    assert_eq!(
        size(Some(768), Some(768), ResizeFit::Inside),
        Ok((768, 480))
    );
    assert_eq!(
        size(Some(768), Some(768), ResizeFit::Outside),
        Ok((1229, 768))
    );
    assert_eq!(
        size(Some(100), Some(1000), ResizeFit::Inside),
        Ok((100, 63))
    );
    // 1 x 1000 to the width 1: the height is 1000. 1000 x 1 to the width
    // 1: the height rounds to 0, so it is 1.
    let thin = |width, height| {
        resize_dimensions(
            Dimensions { width, height },
            &ResizeOptions::new(Some(1), None),
        )
        .map(|d| (d.width, d.height))
    };
    assert_eq!(thin(1, 1000), Ok((1, 1000)));
    assert_eq!(thin(1000, 1), Ok((1, 1)));
    // Round half up: 3 * 1 / 2 = 1.5.
    assert_eq!(
        resize_dimensions(
            Dimensions {
                width: 2,
                height: 3
            },
            &ResizeOptions::new(Some(1), None)
        ),
        Ok(Dimensions {
            width: 1,
            height: 2
        })
    );
}

#[test]
fn rejects_zero_source_dimensions() {
    let size = |width, height, options: ResizeOptions| {
        resize_dimensions(Dimensions { width, height }, &options)
    };
    for options in [
        ResizeOptions::new(Some(10), None),
        ResizeOptions::new(None, Some(10)),
        ResizeOptions::new(Some(10), Some(10)),
    ] {
        for (width, height) in [(0, 100), (100, 0), (0, 0)] {
            let error = size(width, height, options.clone()).unwrap_err();
            assert_eq!(error.code(), "ERR_INVALID_ARG_VALUE");
        }
    }
    // A nonzero source keeps its result.
    assert_eq!(
        size(1, 100, ResizeOptions::new(Some(10), None)),
        Ok(Dimensions {
            width: 10,
            height: 1000
        })
    );
}

#[test]
fn rejects_bad_sizes() {
    let image = Lcg(3).image(2, 2);
    let error = |options: ResizeOptions| resize(image.as_ref(), &options).unwrap_err();
    assert!(matches!(
        error(ResizeOptions::default()),
        ImageError::InvalidArgument { .. }
    ));
    assert!(matches!(
        error(ResizeOptions::new(Some(0), None)),
        ImageError::InvalidArgument { .. }
    ));
    assert!(matches!(
        error(ResizeOptions::new(Some(MAX_DIMENSION + 1), Some(1))),
        ImageError::InvalidArgument { .. }
    ));
    // The kept aspect ratio makes the height too large.
    let tall = RawImage::new(1, 2, PixelFormat::Rgba8, vec![0; 8]).unwrap();
    assert!(matches!(
        resize(
            tall.as_ref(),
            &ResizeOptions::new(Some(MAX_DIMENSION), None)
        ),
        Err(ImageError::InvalidArgument { .. })
    ));
}

#[test]
fn crops() {
    let image = Lcg(4).image(5, 4);
    let rect = Rect {
        x: 1,
        y: 2,
        width: 3,
        height: 2,
    };
    let cropped = crop(image.as_ref(), rect).unwrap();
    assert_eq!(
        cropped.dimensions(),
        Dimensions {
            width: 3,
            height: 2
        }
    );
    for y in 0..2 {
        for x in 0..3 {
            let at = |data: &[u8], width: usize, x: usize, y: usize| {
                data[(y * width + x) * 4..][..4].to_vec()
            };
            assert_eq!(
                at(cropped.data(), 3, x, y),
                at(image.data(), 5, x + 1, y + 2)
            );
        }
    }
    let full = Rect {
        x: 0,
        y: 0,
        width: 5,
        height: 4,
    };
    assert_eq!(crop(image.as_ref(), full).unwrap(), image);
    for bad in [
        Rect { width: 0, ..rect },
        Rect { height: 0, ..rect },
        Rect { x: 3, ..rect },
        Rect { y: 3, ..rect },
        Rect {
            x: u32::MAX,
            ..rect
        },
    ] {
        assert!(matches!(
            crop(image.as_ref(), bad),
            Err(ImageError::InvalidArgument { .. })
        ));
    }
}

#[test]
fn alpha_bounds_match_the_reference() {
    let mut rng = Lcg(5);
    for _ in 0..300 {
        let (width, height) = (1 + rng.next() % 12, 1 + rng.next() % 12);
        let mut image = rng.image(width, height);
        // Make most pixels transparent, so that the bounds vary.
        let density = rng.next() % 64;
        for pixel in image.data_mut().chunks_mut(4) {
            if rng.next() % 64 >= density {
                pixel[3] = (rng.next() % 200) as u8;
            }
        }
        for min_alpha in [0, 1, 128, 200, 255] {
            assert_eq!(
                alpha_bounds(image.as_ref(), min_alpha),
                reference_alpha_bounds(image.as_ref(), min_alpha),
                "{width}x{height} {min_alpha}"
            );
        }
    }
}

#[test]
fn alpha_bounds_match_the_reference_in_wide_images() {
    // Widths over `ALPHA_BLOCK`, with few visible pixels, so that the
    // edges fall in different blocks and in the remainder.
    let mut rng = Lcg(11);
    for _ in 0..300 {
        let (width, height) = (1 + rng.next() % 140, 1 + rng.next() % 6);
        let mut image = RawImage::zeroed(width, height, PixelFormat::Rgba8).unwrap();
        let visible = rng.next() % 4;
        for _ in 0..visible {
            let x = rng.next() % width;
            let y = rng.next() % height;
            image.data_mut()[((y * width + x) * 4 + 3) as usize] = (rng.next() % 256) as u8;
        }
        for min_alpha in [0, 1, 128, 255] {
            assert_eq!(
                alpha_bounds(image.as_ref(), min_alpha),
                reference_alpha_bounds(image.as_ref(), min_alpha),
                "{width}x{height} {min_alpha}"
            );
        }
    }
}

#[test]
fn alpha_bounds_of_special_images() {
    let transparent = RawImage::zeroed(4, 3, PixelFormat::Rgba8).unwrap();
    assert_eq!(alpha_bounds(transparent.as_ref(), 255), None);
    assert_eq!(alpha_bounds(transparent.as_ref(), 1), None);
    let full = Rect {
        x: 0,
        y: 0,
        width: 4,
        height: 3,
    };
    assert_eq!(alpha_bounds(transparent.as_ref(), 0), Some(full));
    let opaque = RawImage::new(4, 3, PixelFormat::Rgba8, vec![255; 48]).unwrap();
    assert_eq!(alpha_bounds(opaque.as_ref(), 255), Some(full));
    let mut one = transparent.clone();
    one.data_mut()[(2 * 4 + 1) * 4 + 3] = 255;
    assert_eq!(
        alpha_bounds(one.as_ref(), 255),
        Some(Rect {
            x: 1,
            y: 2,
            width: 1,
            height: 1
        })
    );
}
