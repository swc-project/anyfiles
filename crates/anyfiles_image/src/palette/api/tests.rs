use super::*;
use crate::codec::EncodeOptions;
use crate::palette::algorithm::{MmcqColorSpace, MmcqVariant, PaletteAlgorithm, PnnOptions};
use crate::palette::color::{Color, PaletteColor};
use crate::palette::quality::mse_from_quality;
use crate::palette::remap::{DitherKernel, DitherOptions};
use crate::palette::sample::Sample;
use crate::palette::swatch::SwatchRole;
use crate::palette::test_support::{Kind, test_image};
use crate::png::PngEncodeOptions;
use crate::raw::{PixelFormat, RawImage};

fn raw(sample: &Sample) -> RawImage {
    let data = sample.pixels.iter().flat_map(|c| c.to_rgba()).collect();
    RawImage::new(sample.width, sample.height, PixelFormat::Rgba8, data).unwrap()
}

fn png(sample: &Sample) -> Vec<u8> {
    let options = EncodeOptions::Png(PngEncodeOptions::default());
    crate::codec::encode(raw(sample).as_ref(), &options).unwrap()
}

fn input(image: &RawImage) -> PaletteImage<'_> {
    PaletteImage::Raw {
        image: image.as_ref(),
        png_color_type: None,
    }
}

fn fnv(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5u32, |hash, byte| {
        (hash ^ u32::from(*byte)).wrapping_mul(0x0100_0193)
    })
}

fn colors(palette: &[PaletteColor]) -> Vec<[u8; 4]> {
    palette.iter().map(|color| color.color.to_rgba()).collect()
}

fn preset(preset: Preset) -> PaletteOptions {
    PaletteOptions {
        preset: Some(preset),
        ..PaletteOptions::default()
    }
}

#[test]
fn node_vibrant_swatches_match() {
    // `api.mjs`: node-vibrant 4.0.4 `Vibrant.from(png).getPalette()`.
    let file = png(&test_image(7, 120, 90, Kind::Photo));
    let swatches =
        extract_swatches(&[PaletteImage::Encoded(&file)], &SwatchOptions::default()).unwrap();
    let expected = [
        (SwatchRole::Vibrant, [228, 32, 112], 18.0),
        (SwatchRole::DarkVibrant, [144, 14, 90], 15.0),
        (SwatchRole::LightVibrant, [241, 81, 161], 6.0),
        (SwatchRole::Muted, [151, 93, 162], 13.0),
        (SwatchRole::DarkMuted, [108, 79, 82], 17.0),
        (SwatchRole::LightMuted, [178, 204, 166], 4.0),
    ];
    for (role, rgb, population) in expected {
        let swatch = swatches[role.index()].as_ref().unwrap();
        assert_eq!([swatch.r, swatch.g, swatch.b], rgb, "{role:?}");
        assert_eq!(swatch.population, population, "{role:?}");
    }
}

#[test]
fn image_q_preset_matches() {
    // `api.mjs`: image-q 4.0.0 Wu, EuclideanBT709, and Floyd-Steinberg.
    let image = raw(&test_image(11, 64, 48, Kind::Alpha));
    let mut options = QuantizeOptions {
        palette: preset(Preset::ImageQ),
        ..QuantizeOptions::default()
    };
    options.palette.colors = Some(16);
    let PaletteResult::Indexed(indexed) = quantize(input(&image), &options).unwrap() else {
        panic!("indexed output");
    };
    assert_eq!(
        &colors(indexed.palette())[..4],
        [
            [90, 30, 35, 40],
            [255, 222, 158, 32],
            [238, 216, 202, 243],
            [67, 179, 51, 237]
        ]
    );
    let rgba: Vec<u8> = indexed
        .data()
        .iter()
        .flat_map(|index| indexed.palette()[usize::from(*index)].color.to_rgba())
        .collect();
    assert_eq!(fnv(&rgba), 3_966_375_527);
}

#[test]
fn gifenc_preset_matches() {
    // `api.mjs`: gifenc 1.0.3 `quantize(data, 32)`.
    let image = raw(&test_image(12, 64, 48, Kind::Photo));
    let mut options = preset(Preset::Gifenc);
    options.colors = Some(32);
    let palette = extract_palette(&[input(&image)], &options).unwrap();
    assert_eq!(palette.len(), 32);
    assert_eq!(
        &colors(&palette)[..3],
        [[17, 53, 29, 255], [15, 91, 51, 255], [22, 122, 76, 255]]
    );
}

#[test]
fn gifenc_weights_colors_but_counts_each_pixel() {
    let black = Color::rgb(0, 0, 0);
    let first = raw(&Sample::row(vec![black; 4]));
    let second = raw(&Sample::row(vec![
        Color::rgb(16, 0, 0),
        Color::rgb(240, 0, 0),
    ]));
    let mut options = preset(Preset::Gifenc);
    options.colors = Some(2);
    let palette = extract_palette(&[input(&first), input(&second)], &options).unwrap();
    assert_eq!(
        palette,
        [
            PaletteColor::new(Color::rgb(5, 0, 0), 5),
            PaletteColor::new(Color::rgb(240, 0, 0), 1),
        ]
    );
}

#[test]
fn gifenc_preserves_fractional_cost_alpha_pairs() {
    let image = raw(&Sample::row(vec![
        Color::new(0, 0, 0, 16),
        Color::new(1, 0, 0, 32),
        Color::new(0, 0, 0, 48),
        Color::new(0, 0, 0, 48),
    ]));
    let mut options = preset(Preset::Gifenc);
    options.colors = Some(2);
    options.alpha = Some(true);
    assert_eq!(
        extract_palette(&[input(&image)], &options).unwrap(),
        [
            PaletteColor::new(Color::new(1, 0, 0, 24), 2),
            PaletteColor::new(Color::new(0, 0, 0, 48), 2),
        ]
    );
}

#[test]
fn fixed_colors_come_first() {
    let image = raw(&test_image(1, 32, 32, Kind::FewColors));
    let pixels = Sample::from_image(image.as_ref());
    let first = pixels.pixels[0];
    let count = pixels.pixels.iter().filter(|c| **c == first).count() as u64;
    let options = PaletteOptions {
        colors: Some(4),
        fixed_colors: vec![Color::rgb(1, 2, 3), first],
        ..PaletteOptions::default()
    };
    let palette = extract_palette(&[input(&image)], &options).unwrap();
    assert_eq!(palette.len(), 4);
    assert_eq!(palette[0], PaletteColor::new(Color::rgb(1, 2, 3), 0));
    assert_eq!(palette[1], PaletteColor::new(first, count));
    assert!(palette[2].population >= palette[3].population);
    assert!(!palette[2..].iter().any(|color| color.color == first));
}

#[test]
fn colorthief_fallback_averages_the_pixels() {
    let white = RawImage::new(
        2,
        1,
        PixelFormat::Rgba8,
        vec![255, 255, 255, 0, 252, 254, 255, 0],
    )
    .unwrap();
    // The white filter and then the alpha filter are dropped.
    let palette = extract_palette(&[input(&white)], &preset(Preset::Colorthief2)).unwrap();
    assert_eq!(colors(&palette), [[255, 255, 255, 255]]);
    let mut options = preset(Preset::Colorthief2);
    options.fallback = Some(Fallback::None);
    assert!(
        extract_palette(&[input(&white)], &options)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn colorthief_average_keeps_fixed_colors_first() {
    let image = raw(&Sample::row(vec![Color::rgb(0, 0, 0); 4]));
    let fixed = vec![Color::rgb(255, 0, 0), Color::rgb(0, 255, 0)];
    let options = PaletteOptions {
        colors: Some(3),
        fixed_colors: fixed,
        fallback: Some(Fallback::Colorthief),
        sample: SampleSettings {
            black_threshold: Some(1),
            ..Default::default()
        },
        ..Default::default()
    };
    let palette = extract_palette(&[input(&image)], &options).unwrap();
    assert_eq!(
        colors(&palette),
        [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 0, 255]]
    );
}

#[test]
fn quantize_empty_selection_keeps_fixed_colors_first() {
    let image = raw(&Sample::row(vec![Color::rgb(128, 128, 128); 4]));
    let palette = PaletteOptions {
        fixed_colors: vec![Color::rgb(255, 0, 0), Color::rgb(0, 255, 0)],
        sample: SampleSettings {
            min_saturation: Some(0.1),
            ..Default::default()
        },
        ..Default::default()
    };
    let PaletteResult::Indexed(result) = quantize(
        input(&image),
        &QuantizeOptions {
            palette,
            quality: Some(QualityOptions {
                min: 0.0,
                target: 50.0,
            }),
            ..Default::default()
        },
    )
    .unwrap() else {
        panic!("indexed output");
    };
    assert_eq!(
        colors(result.palette()),
        [[255, 0, 0, 255], [0, 255, 0, 255]]
    );
    assert!(
        result
            .data()
            .iter()
            .all(|&index| usize::from(index) < result.palette().len())
    );
}

#[test]
fn pillow_preset_uses_octree_for_rgba_files() {
    let sample = test_image(3, 40, 30, Kind::Alpha);
    let file = png(&sample);
    let options = preset(Preset::Pillow);
    let from_file = extract_palette(&[PaletteImage::Encoded(&file)], &options).unwrap();
    assert!(from_file.iter().any(|color| color.color.a < 255));
    // A raw image has no color type: median cut without alpha.
    let image = raw(&sample);
    let from_raw = extract_palette(&[input(&image)], &options).unwrap();
    assert!(from_raw.iter().all(|color| color.color.a == 255));
}

#[test]
fn pillow_algorithm_mapping_uses_the_smallest_palette_meeting_the_goal() {
    let image = raw(&Sample::row(vec![
        Color::rgb(110, 110, 110),
        Color::rgb(112, 112, 112),
    ]));
    let mut options = QuantizeOptions {
        palette: preset(Preset::Pillow),
        quality: Some(QualityOptions {
            min: 0.0,
            target: 80.0,
        }),
        ..Default::default()
    };
    options.palette.colors = Some(2);
    let PaletteResult::Indexed(result) = quantize(input(&image), &options).unwrap() else {
        panic!("indexed output");
    };
    assert_eq!(colors(result.palette()), [[111, 111, 111, 255]]);
    assert_eq!(result.data(), [0, 0]);
    let quality = result.quality().unwrap();
    assert!((80.0..100.0).contains(&quality));

    options.palette.colors = Some(1);
    options.quality = Some(QualityOptions {
        min: 100.0,
        target: 100.0,
    });
    let error = quantize(input(&image), &options).unwrap_err();
    assert_eq!(error.code(), "ERR_IMAGE_QUALITY");
}

#[test]
fn pillow_fixed_size_methods_choose_the_first_qualifying_count() {
    let mut pixels = vec![Color::rgb(0, 0, 0); 15];
    pixels.push(Color::rgb(255, 255, 255));
    let image = raw(&Sample::row(pixels));
    for algorithm in [PaletteAlgorithm::MaxCoverage, PaletteAlgorithm::Octree] {
        let options = QuantizeOptions {
            palette: PaletteOptions {
                algorithm: Some(algorithm),
                colors: Some(256),
                ..preset(Preset::Pillow)
            },
            quality: Some(QualityOptions {
                min: 0.0,
                target: 0.1,
            }),
            ..Default::default()
        };
        let PaletteResult::Indexed(result) = quantize(input(&image), &options).unwrap() else {
            panic!("indexed output");
        };
        assert_eq!(result.palette().len(), 2, "{algorithm:?}");
    }
}

#[test]
fn quantize_keeps_few_colors() {
    let image = raw(&test_image(2, 24, 24, Kind::FewColors));
    let options = QuantizeOptions {
        palette: PaletteOptions {
            colors: Some(16),
            ..PaletteOptions::default()
        },
        ..QuantizeOptions::default()
    };
    let PaletteResult::Indexed(first) = quantize(input(&image), &options).unwrap() else {
        panic!("indexed output");
    };
    let decoded = first.to_raw().unwrap();
    assert_eq!(decoded, image);
    // A second run gives the same result.
    let PaletteResult::Indexed(second) = quantize(input(&decoded), &options).unwrap() else {
        panic!("indexed output");
    };
    assert_eq!(first, second);
}

#[test]
fn quantize_reports_quality() {
    let image = raw(&test_image(4, 48, 32, Kind::Photo));
    let mut options = QuantizeOptions {
        quality: Some(QualityOptions {
            min: 0.0,
            target: 50.0,
        }),
        ..QuantizeOptions::default()
    };
    let PaletteResult::Indexed(result) = quantize(input(&image), &options).unwrap() else {
        panic!("indexed output");
    };
    let quality = result.quality().unwrap();
    assert!(quality >= 50.0, "{quality}");
    assert!(result.palette().len() < 256);
    options.quality = Some(QualityOptions {
        min: 99.9,
        target: 100.0,
    });
    options.palette.colors = Some(2);
    let error = quantize(input(&image), &options).unwrap_err();
    assert_eq!(error.code(), "ERR_IMAGE_QUALITY");
}

#[test]
fn searches_below_a_large_palette_cap() {
    let data = (0..32)
        .flat_map(|y| (0..32).flat_map(move |x| [8 * x, 8 * y, 8 * (x ^ y), 255]))
        .collect();
    let image = RawImage::new(32, 32, PixelFormat::Rgba8, data).unwrap();
    let options = QuantizeOptions {
        palette: PaletteOptions {
            colors: Some(65_536),
            algorithm: Some(PaletteAlgorithm::Wu { bits: 5 }),
            ..PaletteOptions::default()
        },
        quality: Some(QualityOptions {
            min: 35.0,
            target: 40.0,
        }),
        output: PaletteOutput::Raw,
        ..QuantizeOptions::default()
    };
    let PaletteResult::Raw(result) = quantize(input(&image), &options).unwrap() else {
        panic!("expected raw output");
    };
    let colors: std::collections::HashSet<_> = result.data().as_chunks::<4>().0.iter().collect();
    assert!(colors.len() <= 221, "{}", colors.len());
    let mse: f64 = result
        .data()
        .iter()
        .zip(image.data())
        .map(|(&a, &b)| (f64::from(a) - f64::from(b)).powi(2))
        .sum::<f64>()
        / (6.0 * 32.0 * 32.0);
    assert!(mse <= mse_from_quality(40.0) * 2.0 / 3.0, "{mse}");
}

#[test]
fn mapping_conflicts() {
    let image = raw(&test_image(5, 16, 16, Kind::Photo));
    let mut options = QuantizeOptions {
        mapping: Some(Mapping::Algorithm),
        dither: Some(DitherOptions::kernel(DitherKernel::FloydSteinberg)),
        ..QuantizeOptions::default()
    };
    options.palette.algorithm = Some(PaletteAlgorithm::MedianCut);
    let error = quantize(input(&image), &options).unwrap_err();
    assert_eq!(error.code(), "ERR_INVALID_ARG_VALUE");
    // The preset gives way.
    options.mapping = None;
    options.palette.preset = Some(Preset::Pillow);
    assert!(quantize(input(&image), &options).is_ok());
}

#[test]
fn errors() {
    let image = raw(&test_image(6, 8, 8, Kind::Photo));
    let options = PaletteOptions::default();
    assert_eq!(
        extract_palette(&[], &options).unwrap_err().code(),
        "ERR_INVALID_ARG_VALUE"
    );
    let error =
        extract_palette(&[input(&image), PaletteImage::Encoded(b"x")], &options).unwrap_err();
    assert_eq!(error.index(), Some(1));
    let mut wu = PaletteOptions {
        algorithm: Some(PaletteAlgorithm::Wu { bits: 7 }),
        alpha: Some(true),
        ..PaletteOptions::default()
    };
    assert_eq!(
        extract_palette(&[input(&image)], &wu).unwrap_err().code(),
        "ERR_IMAGE_LIMIT"
    );
    wu.alpha = Some(false);
    assert!(extract_palette(&[input(&image)], &wu).is_ok());
    let mmcq = PaletteOptions {
        algorithm: Some(PaletteAlgorithm::Mmcq {
            variant: MmcqVariant::Colorthief,
            color_space: MmcqColorSpace::Rgb,
        }),
        colors: Some(1),
        ..PaletteOptions::default()
    };
    assert!(extract_palette(&[input(&image)], &mmcq).is_err());
    let quantize_options = QuantizeOptions {
        palette: PaletteOptions {
            colors: Some(300),
            ..PaletteOptions::default()
        },
        ..QuantizeOptions::default()
    };
    assert!(quantize(input(&image), &quantize_options).is_err());
}

#[test]
fn apply_palette_clears_transparent_pixels() {
    let image =
        RawImage::new(2, 1, PixelFormat::Rgba8, vec![250, 0, 0, 0, 250, 0, 0, 255]).unwrap();
    let palette = [Color::rgb(255, 0, 0), Color::TRANSPARENT];
    let result = apply_palette(input(&image), &palette, &ApplyPaletteOptions::default()).unwrap();
    let PaletteResult::Indexed(indexed) = result else {
        panic!("indexed output");
    };
    assert_eq!(indexed.data(), [1, 0]);
    let options = ApplyPaletteOptions {
        output: PaletteOutput::Raw,
        ..ApplyPaletteOptions::default()
    };
    let PaletteResult::Raw(raw) = apply_palette(input(&image), &palette, &options).unwrap() else {
        panic!("raw output");
    };
    assert_eq!(raw.data(), [0, 0, 0, 0, 255, 0, 0, 255]);
}

#[test]
fn quality_target_search_can_return_one_color() {
    let quantize_row = |algorithm, colors: [u8; 2], count| {
        let image = raw(&Sample::row(vec![
            Color::rgb(colors[0], colors[0], colors[0]),
            Color::rgb(colors[1], colors[1], colors[1]),
        ]));
        let options = QuantizeOptions {
            palette: PaletteOptions {
                colors: Some(count),
                algorithm: Some(algorithm),
                alpha: Some(algorithm.supports_alpha()),
                ..PaletteOptions::default()
            },
            quality: Some(QualityOptions {
                min: 0.0,
                target: 80.0,
            }),
            dither: Some(DitherOptions::kernel(DitherKernel::None)),
            ..QuantizeOptions::default()
        };
        let PaletteResult::Indexed(result) = quantize(input(&image), &options).unwrap() else {
            panic!("indexed output");
        };
        result
    };
    // One color is enough for two close grays, so the result has one color
    // even when the cap is two. 'wu' with 5 bits puts 100 and 104 in
    // different cells.
    let wu = PaletteAlgorithm::Wu { bits: 5 };
    let result = quantize_row(wu, [100, 104], 2);
    assert_eq!(result.palette().len(), 1);
    assert!(result.quality().unwrap() >= 80.0);
    // One color does not reach the target for black and white.
    let result = quantize_row(wu, [0, 255], 2);
    assert_eq!(result.palette().len(), 2);
    assert!(result.quality().unwrap() >= 80.0);
    // 'mmcq' needs two colors.
    let mmcq = PaletteAlgorithm::Mmcq {
        variant: MmcqVariant::default(),
        color_space: MmcqColorSpace::default(),
    };
    let result = quantize_row(mmcq, [100, 104], 2);
    assert_eq!(result.palette().len(), 2);
}

#[test]
fn quality_target_search_works_with_every_generic_algorithm() {
    // Every algorithm of the generic search builds one color, so that the
    // search can go down to it.
    let image = raw(&Sample::row(vec![
        Color::rgb(100, 100, 100),
        Color::rgb(104, 104, 104),
    ]));
    let algorithms = [
        PaletteAlgorithm::default(),
        PaletteAlgorithm::NeuQuant,
        PaletteAlgorithm::NeuQuantFloat,
        PaletteAlgorithm::RgbQuant {
            histogram: Default::default(),
        },
        PaletteAlgorithm::Pnn(PnnOptions::default()),
        PaletteAlgorithm::Colorgram,
    ];
    for algorithm in algorithms {
        let options = QuantizeOptions {
            palette: PaletteOptions {
                colors: Some(4),
                algorithm: Some(algorithm),
                alpha: Some(algorithm.supports_alpha()),
                ..PaletteOptions::default()
            },
            quality: Some(QualityOptions {
                min: 0.0,
                target: 80.0,
            }),
            ..QuantizeOptions::default()
        };
        let PaletteResult::Indexed(result) = quantize(input(&image), &options).unwrap() else {
            panic!("indexed output");
        };
        assert!(result.quality().unwrap() >= 80.0, "{algorithm:?}");
        assert!(result.palette().len() <= 2, "{algorithm:?}");
    }
}
