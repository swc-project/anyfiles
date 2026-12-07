// Port of node-vibrant 4.0.4 packages/vibrant-generator-default/src/index.ts
// and packages/vibrant-color/src/{index,converter}.ts (MIT, Copyright (c) 2015
// Jari Zwarts, Copyright (c) 2015 AKFish).

//! The default swatch generator of node-vibrant 4.0.4.

use super::{Swatch, SwatchSource, SwatchTargets, Swatches};
use crate::error::{ImageError, format_f64};

/// The default targets of node-vibrant 4.
pub(crate) const DEFAULT_TARGETS: SwatchTargets = SwatchTargets {
    target_dark_luma: 0.26,
    max_dark_luma: 0.45,
    min_light_luma: 0.55,
    target_light_luma: 0.74,
    min_normal_luma: 0.3,
    target_normal_luma: 0.5,
    max_normal_luma: 0.7,
    target_mutes_saturation: 0.3,
    max_mutes_saturation: 0.4,
    target_vibrant_saturation: 1.0,
    min_vibrant_saturation: 0.35,
    weight_saturation: 3.0,
    weight_luma: 6.5,
    weight_population: 0.5,
};

// The positions of the roles in `Swatches` (the order of `SwatchRole::ALL`).
const VIBRANT: usize = 0;
const DARK_VIBRANT: usize = 1;
const LIGHT_VIBRANT: usize = 2;
const MUTED: usize = 3;
const DARK_MUTED: usize = 4;
const LIGHT_MUTED: usize = 5;

/// A swatch of node-vibrant: the unrounded channels, the HSL with the hue
/// from 0 to 1, and the population.
#[derive(Clone, Copy)]
struct Entry {
    rgb: [f64; 3],
    hsl: [f64; 3],
    population: f64,
    derived: bool,
}

impl Entry {
    /// `new Swatch(rgb, 0)` for a derived role.
    #[inline(never)]
    fn derived_with_lightness(source: &Entry, l: f64) -> Self {
        let [h, s, _] = source.hsl;
        let rgb = hsl_to_rgb(h, s, l);
        Self {
            rgb,
            hsl: rgb_to_hsl(rgb[0], rgb[1], rgb[2]),
            population: 0.0,
            derived: true,
        }
    }
}

/// Selects the swatches as the node-vibrant generator (caller must validate).
#[inline(never)]
pub(crate) fn select_validated(palette: &[SwatchSource], targets: &SwatchTargets) -> Swatches {
    if palette.is_empty() {
        return Swatches::default();
    }

    let entries: Vec<Entry> = palette
        .iter()
        .map(|source| Entry {
            rgb: [source.r, source.g, source.b],
            hsl: rgb_to_hsl(source.r, source.g, source.b),
            population: source.population,
            derived: false,
        })
        .collect();

    // `_findMaxPopulation`: `Math.max(p, population)` from 0. The
    // populations are finite, so `Math.max` is a plain comparison.
    let max_population = palette
        .iter()
        .fold(0.0_f64, |p, source| js_max(p, source.population));

    let selected = generate_variation_colors(&entries, max_population, targets);
    let mut roles: [Option<Entry>; 6] = [None; 6];
    for (role, index) in roles.iter_mut().zip(selected) {
        *role = index.and_then(|index| entries.get(index).copied());
    }
    generate_empty_swatches(&mut roles, targets);

    let total = palette
        .iter()
        .fold(0.0_f64, |sum, source| sum + source.population);
    roles.map(|role| role.map(|entry| to_swatch(&entry, total)))
}

/// Selects the swatches as the node-vibrant generator.
#[cfg(test)]
pub(crate) fn select(
    palette: &[SwatchSource],
    targets: &SwatchTargets,
) -> Result<Swatches, ImageError> {
    validate(palette)?;
    Ok(select_validated(palette, targets))
}

/// Checks the rules of `SwatchSource`.
#[inline(never)]
pub(crate) fn validate(palette: &[SwatchSource]) -> Result<(), ImageError> {
    for (index, source) in palette.iter().enumerate() {
        for (name, value) in [("r", source.r), ("g", source.g), ("b", source.b)] {
            if !(value.is_finite() && (0.0..=255.0).contains(&value)) {
                return Err(ImageError::invalid_argument(format!(
                    "palette[{index}].{name} must be a finite number from 0 to 255, got {}",
                    format_f64(value)
                )));
            }
        }
        if !(source.population.is_finite() && source.population >= 0.0) {
            return Err(ImageError::invalid_argument(format!(
                "palette[{index}].population must be a finite number of 0 or more, got {}",
                format_f64(source.population)
            )));
        }
    }
    Ok(())
}

/// `_generateVariationColors`: the palette index of each role, in the order
/// of `SwatchRole::ALL`.
fn generate_variation_colors(
    entries: &[Entry],
    max_population: f64,
    t: &SwatchTargets,
) -> [Option<usize>; 6] {
    let mut selected = [None; 6];
    // (role, targetLuma, minLuma, maxLuma, targetSaturation, minSaturation,
    // maxSaturation), in the selection order of node-vibrant.
    let order = [
        (
            VIBRANT,
            t.target_normal_luma,
            t.min_normal_luma,
            t.max_normal_luma,
            t.target_vibrant_saturation,
            t.min_vibrant_saturation,
            1.0,
        ),
        (
            LIGHT_VIBRANT,
            t.target_light_luma,
            t.min_light_luma,
            1.0,
            t.target_vibrant_saturation,
            t.min_vibrant_saturation,
            1.0,
        ),
        (
            DARK_VIBRANT,
            t.target_dark_luma,
            0.0,
            t.max_dark_luma,
            t.target_vibrant_saturation,
            t.min_vibrant_saturation,
            1.0,
        ),
        (
            MUTED,
            t.target_normal_luma,
            t.min_normal_luma,
            t.max_normal_luma,
            t.target_mutes_saturation,
            0.0,
            t.max_mutes_saturation,
        ),
        (
            LIGHT_MUTED,
            t.target_light_luma,
            t.min_light_luma,
            1.0,
            t.target_mutes_saturation,
            0.0,
            t.max_mutes_saturation,
        ),
        (
            DARK_MUTED,
            t.target_dark_luma,
            0.0,
            t.max_dark_luma,
            t.target_mutes_saturation,
            0.0,
            t.max_mutes_saturation,
        ),
    ];
    for (role, target_luma, min_luma, max_luma, target_sat, min_sat, max_sat) in order {
        let best = pick_variation(
            entries,
            &selected,
            max_population,
            target_luma,
            min_luma,
            max_luma,
            target_sat,
            min_sat,
            max_sat,
            t,
        );
        if let Some(slot) = selected.get_mut(role) {
            *slot = best;
        }
    }
    selected
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn pick_variation(
    entries: &[Entry],
    selected: &[Option<usize>; 6],
    max_population: f64,
    target_luma: f64,
    min_luma: f64,
    max_luma: f64,
    target_sat: f64,
    min_sat: f64,
    max_sat: f64,
    t: &SwatchTargets,
) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (index, entry) in entries.iter().enumerate() {
        let [_, s, l] = entry.hsl;
        if s >= min_sat
            && s <= max_sat
            && l >= min_luma
            && l <= max_luma
            && !selected.contains(&Some(index))
        {
            let value = comparison_value(
                s,
                target_sat,
                l,
                target_luma,
                entry.population,
                max_population,
                t,
            );
            // `max === null || value > maxValue`: a NaN never replaces a
            // color, and a NaN first color stays.
            let replace = match best {
                None => true,
                Some((_, max_value)) => value > max_value,
            };
            if replace {
                best = Some((index, value));
            }
        }
    }
    best.map(|(index, _)| index)
}

/// `_createComparisonValue`.
fn comparison_value(
    saturation: f64,
    target_saturation: f64,
    luma: f64,
    target_luma: f64,
    population: f64,
    max_population: f64,
    t: &SwatchTargets,
) -> f64 {
    let terms = [
        (
            invert_diff(saturation, target_saturation),
            t.weight_saturation,
        ),
        (invert_diff(luma, target_luma), t.weight_luma),
        (population / max_population, t.weight_population),
    ];
    // `weightedMean` skips a term whose value or weight is falsy: 0 or NaN.
    let mut sum = 0.0;
    let mut weight_sum = 0.0;
    for (value, weight) in terms {
        if is_falsy(value) || is_falsy(weight) {
            continue;
        }
        sum += value * weight;
        weight_sum += weight;
    }
    sum / weight_sum
}

/// `invertDiff`.
fn invert_diff(value: f64, target: f64) -> f64 {
    1.0 - (value - target).abs()
}

/// True when JavaScript treats the number as false.
fn is_falsy(value: f64) -> bool {
    value == 0.0 || value.is_nan()
}

/// `_generateEmptySwatches`. Each derivation reads the role that it derives
/// from after the previous steps, as node-vibrant does.
fn generate_empty_swatches(roles: &mut [Option<Entry>; 6], t: &SwatchTargets) {
    let [
        vibrant,
        dark_vibrant,
        light_vibrant,
        muted,
        dark_muted,
        light_muted,
    ] = roles;

    if vibrant.is_none() && dark_vibrant.is_none() && light_vibrant.is_none() {
        if dark_vibrant.is_none()
            && let Some(source) = dark_muted
        {
            *dark_vibrant = Some(Entry::derived_with_lightness(source, t.target_dark_luma));
        }
        // node-vibrant checks LightVibrant but writes DarkVibrant with
        // `targetDarkLuma`, so this replaces the DarkVibrant above.
        if light_vibrant.is_none()
            && let Some(source) = light_muted
        {
            *dark_vibrant = Some(Entry::derived_with_lightness(source, t.target_dark_luma));
        }
    }
    if vibrant.is_none() {
        if let Some(source) = dark_vibrant {
            *vibrant = Some(Entry::derived_with_lightness(source, t.target_normal_luma));
        } else if let Some(source) = light_vibrant {
            *vibrant = Some(Entry::derived_with_lightness(source, t.target_normal_luma));
        }
    }
    if dark_vibrant.is_none()
        && let Some(source) = vibrant
    {
        *dark_vibrant = Some(Entry::derived_with_lightness(source, t.target_dark_luma));
    }
    if light_vibrant.is_none()
        && let Some(source) = vibrant
    {
        *light_vibrant = Some(Entry::derived_with_lightness(source, t.target_light_luma));
    }
    if muted.is_none()
        && let Some(source) = vibrant
    {
        *muted = Some(Entry::derived_with_lightness(
            source,
            t.target_mutes_saturation,
        ));
    }
    if dark_muted.is_none()
        && let Some(source) = dark_vibrant
    {
        *dark_muted = Some(Entry::derived_with_lightness(
            source,
            t.target_mutes_saturation,
        ));
    }
    if light_muted.is_none()
        && let Some(source) = light_vibrant
    {
        *light_muted = Some(Entry::derived_with_lightness(
            source,
            t.target_mutes_saturation,
        ));
    }
}

/// Builds the public swatch of an entry.
#[inline(never)]
fn to_swatch(entry: &Entry, total: f64) -> Swatch {
    let [r, g, b] = entry.rgb;
    let [h, s, l] = entry.hsl;
    // The YIQ of `Swatch.getYiq`, from the unrounded channels.
    let yiq = (r * 299.0 + g * 587.0 + b * 114.0) / 1000.0;
    Swatch {
        r: to_u8(r.trunc()),
        g: to_u8(g.trunc()),
        // `rgbToHex` adds `b` to an integer from 2^24 up to 2^25 without a
        // truncation, so its fraction is rounded at that magnitude first.
        b: to_u8((TWO_24 + b).trunc() - TWO_24),
        hsl: [h * 360.0, s, l],
        population: entry.population,
        proportion: if total == 0.0 {
            0.0
        } else {
            entry.population / total
        },
        title_text_color: if yiq < 200.0 { "#fff" } else { "#000" },
        body_text_color: if yiq < 150.0 { "#fff" } else { "#000" },
        derived: entry.derived,
    }
}

const TWO_24: f64 = 16_777_216.0;

/// Clamps a whole number to 0 to 255. NaN gives 0.
fn to_u8(value: f64) -> u8 {
    // `as` saturates and maps NaN to 0.
    value.clamp(0.0, 255.0) as u8
}

/// `Math.max` for two numbers: NaN when either is NaN, and +0 over -0.
fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a > b || (a == b && b.is_sign_negative()) {
        a
    } else {
        b
    }
}

/// `Math.min` for two numbers: NaN when either is NaN, and -0 over +0.
fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a < b || (a == b && a.is_sign_negative()) {
        a
    } else {
        b
    }
}

/// `rgbToHsl` of `@vibrant/color`, with the hue from 0 to 1.
#[inline(never)]
fn rgb_to_hsl(r: f64, g: f64, b: f64) -> [f64; 3] {
    let r = r / 255.0;
    let g = g / 255.0;
    let b = b / 255.0;
    let max = js_max(js_max(r, g), b);
    let min = js_min(js_min(r, g), b);
    let mut h = 0.0;
    let mut s = 0.0;
    let l = (max + min) / 2.0;
    // `max !== min` is true for NaN.
    if max != min {
        let d = max - min;
        s = if l > 0.5 {
            d / (2.0 - max - min)
        } else {
            d / (max + min)
        };
        // The `switch (max)`: no case matches NaN, and `h` stays 0.
        if max == r {
            h = (g - b) / d + if g < b { 6.0 } else { 0.0 };
        } else if max == g {
            h = (b - r) / d + 2.0;
        } else if max == b {
            h = (r - g) / d + 4.0;
        }
        h /= 6.0;
    }
    [h, s, l]
}

/// `hslToRgb` of `@vibrant/color`, with the hue from 0 to 1. The channels are
/// from 0 to 255 and not rounded.
#[inline(never)]
fn hsl_to_rgb(h: f64, s: f64, l: f64) -> [f64; 3] {
    let (r, g, b);
    if s == 0.0 {
        r = l;
        g = l;
        b = l;
    } else {
        let q = if l < 0.5 {
            l * (1.0 + s)
        } else {
            l + s - l * s
        };
        let p = 2.0 * l - q;
        r = hue_to_rgb(p, q, h + 1.0 / 3.0);
        g = hue_to_rgb(p, q, h);
        b = hue_to_rgb(p, q, h - 1.0 / 3.0);
    }
    [r * 255.0, g * 255.0, b * 255.0]
}

/// `hue2rgb` of `hslToRgb`.
fn hue_to_rgb(p: f64, q: f64, mut t: f64) -> f64 {
    if t < 0.0 {
        t += 1.0;
    }
    if t > 1.0 {
        t -= 1.0;
    }
    if t < 1.0 / 6.0 {
        return p + (q - p) * 6.0 * t;
    }
    if t < 1.0 / 2.0 {
        return q;
    }
    if t < 2.0 / 3.0 {
        return p + (q - p) * (2.0 / 3.0 - t) * 6.0;
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::{SwatchGenerator, SwatchRole, hsl, select_swatches};

    /// `(r, g, b, hsl, population, proportion, title, body, derived)`.
    type Expected = (
        u8,
        u8,
        u8,
        [f64; 3],
        f64,
        f64,
        &'static str,
        &'static str,
        bool,
    );

    struct Case {
        name: &'static str,
        targets: SwatchTargets,
        /// `r, g, b, population` of each color.
        palette: &'static [f64],
        /// The roles in the order of `SwatchRole::ALL`.
        expected: [Option<Expected>; 6],
    }

    fn sources(flat: &[f64]) -> Vec<SwatchSource> {
        flat.as_chunks::<4>()
            .0
            .iter()
            .map(|&[r, g, b, population]| SwatchSource {
                r,
                g,
                b,
                population,
            })
            .collect()
    }

    fn actual(swatch: &Swatch) -> Expected {
        (
            swatch.r,
            swatch.g,
            swatch.b,
            swatch.hsl,
            swatch.population,
            swatch.proportion,
            swatch.title_text_color,
            swatch.body_text_color,
            swatch.derived,
        )
    }

    #[test]
    fn matches_node_vibrant() {
        for case in CASES {
            let palette = sources(case.palette);
            let swatches = select(&palette, &case.targets).unwrap();
            for role in SwatchRole::ALL {
                let got = swatches[role.index()].as_ref().map(actual);
                assert_eq!(
                    got,
                    case.expected[role.index()],
                    "{} {}",
                    case.name,
                    role.as_str()
                );
            }
        }
    }

    #[test]
    fn select_swatches_uses_this_generator_by_default() {
        let case = &CASES[0];
        let palette = sources(case.palette);
        let swatches = select_swatches(&palette, &SwatchGenerator::default()).unwrap();
        assert_eq!(swatches, select(&palette, &DEFAULT_TARGETS).unwrap());
    }

    #[test]
    fn hsl_matches_the_shared_function() {
        for case in CASES {
            for source in sources(case.palette) {
                let [h, s, l] = rgb_to_hsl(source.r, source.g, source.b);
                assert_eq!(
                    [h * 360.0, s, l],
                    hsl(source.r, source.g, source.b),
                    "{}",
                    case.name
                );
            }
        }
    }

    #[test]
    fn empty_palette_gives_no_swatch() {
        let swatches = select(&[], &DEFAULT_TARGETS).unwrap();
        assert!(swatches.iter().all(Option::is_none));
    }

    #[test]
    fn rejects_invalid_sources() {
        let valid = SwatchSource {
            r: 1.0,
            g: 2.0,
            b: 3.0,
            population: 4.0,
        };
        let invalid = [
            SwatchSource { r: -0.5, ..valid },
            SwatchSource { g: 255.5, ..valid },
            SwatchSource {
                b: f64::NAN,
                ..valid
            },
            SwatchSource {
                r: f64::INFINITY,
                ..valid
            },
            SwatchSource {
                population: -1.0,
                ..valid
            },
            SwatchSource {
                population: f64::NAN,
                ..valid
            },
            SwatchSource {
                population: f64::INFINITY,
                ..valid
            },
        ];
        for source in invalid {
            let result = select(&[valid, source], &DEFAULT_TARGETS);
            assert!(
                matches!(result, Err(ImageError::InvalidArgument { .. })),
                "{source:?}"
            );
        }
        let edges = [
            SwatchSource {
                r: 0.0,
                g: 255.0,
                b: 255.0,
                population: 0.0,
            },
            valid,
        ];
        assert!(select(&edges, &DEFAULT_TARGETS).is_ok());
    }

    #[test]
    fn nan_targets_do_not_panic() {
        let targets = SwatchTargets {
            target_dark_luma: f64::NAN,
            target_normal_luma: f64::NAN,
            weight_luma: f64::NAN,
            ..DEFAULT_TARGETS
        };
        let palette = sources(&[70.0, 50.0, 40.0, 10.0]);
        let swatches = select(&palette, &targets).unwrap();
        // DarkMuted is selected; the NaN lightness makes the derived
        // channels NaN, which give 0.
        let vibrant = swatches[SwatchRole::Vibrant.index()].as_ref().unwrap();
        assert_eq!((vibrant.r, vibrant.g, vibrant.b), (0, 0, 0));
        assert!(vibrant.derived);
    }

    #[test]
    #[ignore = "timing; run with --release -- --ignored"]
    fn timing_large_palette() {
        let mut rng = crate::palette::test_support::XorShift::new(7);
        let palette: Vec<SwatchSource> = (0..1 << 20)
            .map(|_| {
                let v = rng.next();
                SwatchSource {
                    r: f64::from(v & 255),
                    g: f64::from((v >> 8) & 255),
                    b: f64::from((v >> 16) & 255),
                    population: f64::from(v >> 24),
                }
            })
            .collect();
        let start = std::time::Instant::now();
        let swatches = select(&palette, &DEFAULT_TARGETS).unwrap();
        eprintln!("1M-color palette: {:?}", start.elapsed());
        assert!(swatches.iter().all(Option::is_some));
    }

    #[rustfmt::skip]
    const CASES: &[Case] = &[
        Case {
            name: "PHOTO_1",
            targets: DEFAULT_TARGETS,
            palette: &[
                213.0, 41.0, 244.0, 151.0,  140.0, 117.0, 127.0, 185.0,  231.0, 221.0, 225.0, 170.0,  90.0, 35.0, 62.0, 190.0,
                190.0, 153.0, 167.0, 108.0,  28.0, 132.0, 79.0, 172.0,  36.0, 228.0, 130.0, 94.0,  36.0, 35.0, 24.0, 188.0,
                205.0, 12.0, 107.0, 153.0,  52.0, 148.0, 28.0, 192.0,  30.0, 84.0, 59.0, 119.0,  93.0, 227.0, 161.0, 146.0,
                177.0, 204.0, 186.0, 75.0,  93.0, 144.0, 115.0, 57.0,  172.0, 91.0, 134.0, 90.0,  227.0, 107.0, 172.0, 93.0,
                106.0, 157.0, 144.0, 27.0,  83.0, 96.0, 84.0, 59.0,  137.0, 18.0, 78.0, 63.0,  221.0, 51.0, 136.0, 79.0,
                148.0, 208.0, 173.0, 52.0,  20.0, 180.0, 96.0, 47.0,  41.0, 173.0, 123.0, 17.0,  128.0, 12.0, 50.0, 5.0,
                46.0, 250.0, 166.0, 4.0,  244.0, 19.0, 130.0, 48.0,  98.0, 182.0, 139.0, 48.0,  140.0, 243.0, 200.0, 22.0,
                188.0, 243.0, 227.0, 9.0,  209.0, 86.0, 148.0, 58.0,  242.0, 84.0, 152.0, 26.0,  127.0, 218.0, 170.0, 48.0,
                212.0, 92.0, 108.0, 192.0,  91.0, 105.0, 112.0, 9.0,  81.0, 210.0, 130.0, 16.0,  76.0, 188.0, 108.0, 1.0,
                49.0, 51.0, 63.0, 17.0,  170.0, 56.0, 92.0, 4.0,  201.0, 121.0, 145.0, 14.0,  52.0, 52.0, 84.0, 1.0,
                188.0, 80.0, 125.0, 12.0,  228.0, 36.0, 156.0, 1.0,  201.0, 68.0, 124.0, 3.0,  202.0, 78.0, 128.0, 4.0,
                196.0, 100.0, 124.0, 2.0,  220.0, 84.0, 132.0, 1.0,
            ],
            expected: [
                Some((244, 19, 130, [330.40000000000003, 0.910931174089069, 0.515686274509804], 48.0, 0.015625, "#fff", "#fff", false)),
                Some((128, 12, 50, [340.3448275862069, 0.8285714285714285, 0.27450980392156865], 5.0, 0.0016276041666666667, "#fff", "#fff", false)),
                Some((140, 243, 200, [154.9514563106796, 0.8110236220472439, 0.7509803921568627], 22.0, 0.007161458333333333, "#000", "#000", false)),
                Some((172, 91, 134, [328.14814814814815, 0.3279352226720649, 0.515686274509804], 90.0, 0.029296875, "#fff", "#fff", false)),
                Some((52, 52, 84, [240.0, 0.23529411764705882, 0.26666666666666666], 1.0, 0.0003255208333333333, "#fff", "#fff", false)),
                Some((177, 204, 186, [139.99999999999997, 0.2093023255813955, 0.7470588235294118], 75.0, 0.0244140625, "#fff", "#000", false)),
            ],
        },
        Case {
            name: "PHOTO_2",
            targets: DEFAULT_TARGETS,
            palette: &[
                83.0, 220.0, 151.0, 221.0,  216.0, 180.0, 196.0, 290.0,  37.0, 116.0, 211.0, 130.0,  69.0, 153.0, 110.0, 173.0,
                146.0, 56.0, 99.0, 162.0,  214.0, 28.0, 119.0, 116.0,  56.0, 57.0, 41.0, 214.0,  57.0, 112.0, 84.0, 99.0,
                60.0, 60.0, 107.0, 130.0,  103.0, 49.0, 75.0, 63.0,  180.0, 84.0, 116.0, 1.0,  116.0, 108.0, 132.0, 1.0,
            ],
            expected: [
                Some((214, 28, 119, [330.6451612903226, 0.7685950413223142, 0.4745098039215686], 116.0, 0.0725, "#fff", "#fff", false)),
                Some((103, 49, 75, [331.1111111111111, 0.35526315789473684, 0.2980392156862745], 63.0, 0.039375, "#fff", "#fff", false)),
                Some((83, 220, 151, [149.7810218978102, 0.6618357487922707, 0.5941176470588235], 221.0, 0.138125, "#fff", "#000", false)),
                Some((69, 153, 110, [149.2857142857143, 0.37837837837837834, 0.43529411764705883], 173.0, 0.108125, "#fff", "#fff", false)),
                Some((60, 60, 107, [240.0, 0.281437125748503, 0.32745098039215687], 130.0, 0.08125, "#fff", "#fff", false)),
                Some((216, 180, 196, [333.3333333333333, 0.3157894736842105, 0.7764705882352941], 290.0, 0.18125, "#fff", "#000", false)),
            ],
        },
        Case {
            name: "PHOTO_3",
            targets: DEFAULT_TARGETS,
            palette: &[
                123.0, 30.0, 76.0, 93.0,  101.0, 130.0, 115.0, 124.0,  21.0, 176.0, 99.0, 95.0,  156.0, 227.0, 200.0, 39.0,
                99.0, 219.0, 159.0, 62.0,  233.0, 44.0, 155.0, 108.0,  100.0, 100.0, 12.0, 64.0,  227.0, 181.0, 204.0, 30.0,
                173.0, 123.0, 148.0, 47.0,  221.0, 120.0, 170.0, 28.0,  196.0, 12.0, 92.0, 2.0,  252.0, 140.0, 204.0, 1.0,
            ],
            expected: [
                Some((233, 44, 155, [324.7619047619048, 0.8111587982832618, 0.5431372549019607], 108.0, 0.15584415584415584, "#fff", "#fff", false)),
                Some((100, 100, 12, [60.0, 0.7857142857142857, 0.2196078431372549], 64.0, 0.09235209235209235, "#fff", "#fff", false)),
                Some((252, 140, 204, [325.7142857142857, 0.9491525423728815, 0.7686274509803922], 1.0, 0.001443001443001443, "#fff", "#000", false)),
                Some((101, 130, 115, [148.96551724137936, 0.12554112554112554, 0.4529411764705882], 124.0, 0.17893217893217894, "#fff", "#fff", false)),
                Some((136, 136, 16, [60.000000000000014, 0.7857142857142857, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
                Some((173, 123, 148, [330.0, 0.23364485981308417, 0.5803921568627451], 47.0, 0.06782106782106782, "#fff", "#fff", false)),
            ],
        },
        Case {
            name: "ALPHA_4",
            targets: DEFAULT_TARGETS,
            palette: &[
                45.0, 130.0, 90.0, 101.0,  168.0, 220.0, 194.0, 184.0,  233.0, 115.0, 43.0, 135.0,  110.0, 87.0, 100.0, 149.0,
                229.0, 160.0, 200.0, 33.0,  112.0, 158.0, 134.0, 71.0,  179.0, 66.0, 124.0, 100.0,  227.0, 27.0, 126.0, 67.0,
                120.0, 21.0, 73.0, 52.0,  103.0, 101.0, 178.0, 69.0,  92.0, 43.0, 37.0, 33.0,  76.0, 200.0, 116.0, 2.0,
            ],
            expected: [
                Some((233, 115, 43, [22.736842105263158, 0.811965811965812, 0.5411764705882353], 135.0, 0.1355421686746988, "#fff", "#fff", false)),
                Some((120, 21, 73, [328.4848484848485, 0.7021276595744681, 0.27647058823529413], 52.0, 0.05220883534136546, "#fff", "#fff", false)),
                Some((229, 160, 200, [325.2173913043478, 0.5702479338842975, 0.7627450980392156], 33.0, 0.03313253012048193, "#fff", "#000", false)),
                Some((103, 101, 178, [241.5584415584416, 0.33333333333333326, 0.5470588235294117], 69.0, 0.06927710843373494, "#fff", "#fff", false)),
                Some((110, 87, 100, [326.0869565217391, 0.11675126903553301, 0.3862745098039216], 149.0, 0.1495983935742972, "#fff", "#fff", false)),
                Some((120, 32, 83, [325.21739130434787, 0.5702479338842975, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
            ],
        },
        Case {
            name: "FEW_5",
            targets: DEFAULT_TARGETS,
            palette: &[
                68.0, 236.0, 100.0, 128.0,  164.0, 164.0, 20.0, 128.0,  180.0, 60.0, 220.0, 64.0,  52.0, 156.0, 12.0, 128.0,
                196.0, 28.0, 252.0, 128.0,  228.0, 68.0, 156.0, 64.0,  4.0, 28.0, 12.0, 64.0,  132.0, 172.0, 156.0, 64.0,
                52.0, 44.0, 92.0, 128.0,  228.0, 220.0, 212.0, 64.0,  220.0, 228.0, 12.0, 64.0,
            ],
            expected: [
                Some((196, 28, 252, [285.0, 0.9739130434782609, 0.5490196078431373], 128.0, 0.125, "#fff", "#fff", false)),
                Some((52, 156, 12, [103.33333333333333, 0.857142857142857, 0.3294117647058824], 128.0, 0.125, "#fff", "#fff", false)),
                Some((68, 236, 100, [131.42857142857142, 0.8155339805825244, 0.596078431372549], 128.0, 0.125, "#fff", "#000", false)),
                Some((132, 172, 156, [156.0, 0.19417475728155342, 0.5960784313725491], 64.0, 0.0625, "#fff", "#000", false)),
                Some((52, 44, 92, [250.00000000000003, 0.35294117647058826, 0.26666666666666666], 128.0, 0.125, "#fff", "#fff", false)),
                Some((228, 220, 212, [30.0, 0.22857142857142854, 0.8627450980392157], 64.0, 0.0625, "#000", "#000", false)),
            ],
        },
        Case {
            name: "ONE_COLOR",
            targets: DEFAULT_TARGETS,
            palette: &[
                200.0, 30.0, 40.0, 7.0,
            ],
            expected: [
                Some((200, 30, 40, [356.47058823529414, 0.7391304347826086, 0.45098039215686275], 7.0, 1.0, "#fff", "#fff", false)),
                Some((115, 17, 23, [356.47058823529414, 0.7391304347826086, 0.26], 0.0, 0.0, "#fff", "#fff", true)),
                Some((237, 139, 145, [356.47058823529414, 0.7391304347826089, 0.74], 0.0, 0.0, "#fff", "#000", true)),
                Some((133, 19, 26, [356.47058823529414, 0.7391304347826088, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
                Some((133, 19, 26, [356.47058823529414, 0.7391304347826088, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
                Some((133, 19, 26, [356.47058823529414, 0.7391304347826088, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
            ],
        },
        Case {
            name: "GRAYS",
            targets: DEFAULT_TARGETS,
            palette: &[
                128.0, 128.0, 128.0, 5.0,  60.0, 60.0, 60.0, 3.0,  220.0, 220.0, 220.0, 2.0,
            ],
            expected: [
                Some((127, 127, 127, [0.0, 0.0, 0.5], 0.0, 0.0, "#fff", "#fff", true)),
                Some((66, 66, 66, [0.0, 0.0, 0.26], 0.0, 0.0, "#fff", "#fff", true)),
                Some((188, 188, 188, [0.0, 0.0, 0.74], 0.0, 0.0, "#fff", "#000", true)),
                Some((128, 128, 128, [0.0, 0.0, 0.5019607843137255], 5.0, 0.5, "#fff", "#fff", false)),
                Some((60, 60, 60, [0.0, 0.0, 0.23529411764705882], 3.0, 0.3, "#fff", "#fff", false)),
                Some((220, 220, 220, [0.0, 0.0, 0.8627450980392157], 2.0, 0.2, "#000", "#000", false)),
            ],
        },
        Case {
            name: "DARK_MUTED_ONLY",
            targets: DEFAULT_TARGETS,
            palette: &[
                70.0, 50.0, 40.0, 10.0,
            ],
            expected: [
                Some((162, 115, 92, [19.999999999999996, 0.2727272727272727, 0.5], 0.0, 0.0, "#fff", "#fff", true)),
                Some((84, 60, 48, [19.999999999999996, 0.27272727272727276, 0.26], 0.0, 0.0, "#fff", "#fff", true)),
                Some((206, 182, 170, [19.999999999999986, 0.2727272727272728, 0.74], 0.0, 0.0, "#fff", "#000", true)),
                Some((97, 69, 55, [19.999999999999993, 0.27272727272727265, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
                Some((70, 50, 40, [19.999999999999996, 0.27272727272727276, 0.21568627450980393], 10.0, 1.0, "#fff", "#fff", false)),
                Some((97, 69, 55, [19.999999999999986, 0.27272727272727304, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
            ],
        },
        Case {
            name: "DARK_AND_LIGHT_MUTED",
            targets: DEFAULT_TARGETS,
            palette: &[
                70.0, 50.0, 40.0, 10.0,  200.0, 190.0, 170.0, 4.0,
            ],
            expected: [
                Some((154, 136, 100, [39.99999999999999, 0.2142857142857144, 0.5], 0.0, 0.0, "#fff", "#fff", true)),
                Some((80, 71, 52, [40.0, 0.21428571428571427, 0.26], 0.0, 0.0, "#fff", "#fff", true)),
                Some((202, 193, 174, [40.0, 0.21428571428571433, 0.74], 0.0, 0.0, "#fff", "#000", true)),
                Some((92, 81, 60, [39.999999999999986, 0.21428571428571447, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
                Some((70, 50, 40, [19.999999999999996, 0.27272727272727276, 0.21568627450980393], 10.0, 0.7142857142857143, "#fff", "#fff", false)),
                Some((200, 190, 170, [40.000000000000014, 0.21428571428571427, 0.7254901960784313], 4.0, 0.2857142857142857, "#fff", "#000", false)),
            ],
        },
        Case {
            name: "LIGHT_VIBRANT_ONLY",
            targets: DEFAULT_TARGETS,
            palette: &[
                250.0, 160.0, 170.0, 9.0,
            ],
            expected: [
                Some((242, 12, 38, [353.33333333333337, 0.8999999999999999, 0.5], 0.0, 0.0, "#fff", "#fff", true)),
                Some((125, 6, 19, [353.33333333333337, 0.8999999999999999, 0.26], 0.0, 0.0, "#fff", "#fff", true)),
                Some((250, 160, 170, [353.33333333333337, 0.9, 0.803921568627451], 9.0, 1.0, "#fff", "#000", false)),
                Some((145, 7, 22, [353.33333333333337, 0.8999999999999999, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
                Some((145, 7, 22, [353.33333333333337, 0.8999999999999999, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
                Some((145, 7, 22, [353.33333333333337, 0.8999999999999999, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
            ],
        },
        Case {
            name: "DARK_VIBRANT_ONLY",
            targets: DEFAULT_TARGETS,
            palette: &[
                10.0, 40.0, 120.0, 9.0,
            ],
            expected: [
                Some((19, 78, 235, [223.63636363636363, 0.8461538461538463, 0.5], 0.0, 0.0, "#fff", "#fff", true)),
                Some((10, 40, 120, [223.63636363636363, 0.8461538461538463, 0.2549019607843137], 9.0, 1.0, "#fff", "#fff", false)),
                Some((132, 163, 244, [223.63636363636363, 0.8461538461538463, 0.74], 0.0, 0.0, "#fff", "#000", true)),
                Some((11, 47, 141, [223.63636363636363, 0.8461538461538464, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
                Some((11, 47, 141, [223.63636363636363, 0.8461538461538464, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
                Some((11, 47, 141, [223.63636363636363, 0.8461538461538464, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
            ],
        },
        Case {
            name: "EQUAL_COLORS",
            targets: DEFAULT_TARGETS,
            palette: &[
                30.0, 160.0, 60.0, 5.0,  30.0, 160.0, 60.0, 5.0,
            ],
            expected: [
                Some((30, 160, 60, [133.84615384615384, 0.6842105263157894, 0.37254901960784315], 5.0, 0.5, "#fff", "#fff", false)),
                Some((30, 160, 60, [133.84615384615384, 0.6842105263157894, 0.37254901960784315], 5.0, 0.5, "#fff", "#fff", false)),
                Some((143, 234, 164, [133.84615384615384, 0.6842105263157892, 0.74], 0.0, 0.0, "#fff", "#000", true)),
                Some((24, 128, 48, [133.84615384615384, 0.6842105263157893, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
                Some((24, 128, 48, [133.84615384615384, 0.6842105263157893, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
                Some((24, 128, 48, [133.84615384615384, 0.6842105263157893, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
            ],
        },
        Case {
            name: "FRACTIONAL",
            targets: DEFAULT_TARGETS,
            palette: &[
                200.7, 30.2, 40.99999999999999, 7.5,  70.5, 50.25, 254.99999999999997, 10.0,  240.9, 230.1, 180.5, 3.25,  100.1, 100.1, 100.1, 1.0,
                20.6, 120.4, 30.9999999, 2.0,
            ],
            expected: [
                Some((70, 50, 255, [245.9340659340659, 0.9999999999999999, 0.5985294117647059], 10.0, 0.42105263157894735, "#fff", "#fff", false)),
                Some((20, 120, 30, [126.2525049498998, 0.7078014184397162, 0.27647058823529413], 2.0, 0.08421052631578947, "#fff", "#fff", false)),
                Some((240, 230, 180, [49.271523178807946, 0.6817155756207677, 0.8262745098039216], 3.25, 0.1368421052631579, "#000", "#000", false)),
                Some((100, 100, 100, [0.0, 0.0, 0.3925490196078431], 1.0, 0.042105263157894736, "#fff", "#fff", false)),
                Some((22, 130, 33, [126.2525049498998, 0.7078014184397162, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
                Some((128, 110, 24, [49.271523178807946, 0.6817155756207677, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
            ],
        },
        Case {
            name: "ZERO_POPULATIONS",
            targets: DEFAULT_TARGETS,
            palette: &[
                200.0, 30.0, 40.0, 0.0,  210.0, 60.0, 30.0, 0.0,  40.0, 30.0, 20.0, 0.0,  180.0, 170.0, 160.0, 0.0,
            ],
            expected: [
                Some((210, 60, 30, [10.0, 0.7499999999999999, 0.47058823529411764], 0.0, 0.0, "#fff", "#fff", false)),
                Some((116, 33, 16, [10.0, 0.75, 0.26], 0.0, 0.0, "#fff", "#fff", true)),
                Some((238, 155, 138, [10.0, 0.7499999999999993, 0.74], 0.0, 0.0, "#fff", "#000", true)),
                Some((180, 170, 160, [29.999999999999957, 0.11764705882352952, 0.6666666666666667], 0.0, 0.0, "#fff", "#000", false)),
                Some((40, 30, 20, [30.0, 0.3333333333333333, 0.11764705882352941], 0.0, 0.0, "#fff", "#fff", false)),
                Some((133, 38, 19, [10.0, 0.7499999999999994, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
            ],
        },
        Case {
            name: "SOME_ZERO_POPULATIONS",
            targets: DEFAULT_TARGETS,
            palette: &[
                200.0, 30.0, 40.0, 0.0,  210.0, 60.0, 30.0, 5.0,  190.0, 50.0, 50.0, 0.0,  40.0, 30.0, 20.0, 2.0,
            ],
            expected: [
                Some((210, 60, 30, [10.0, 0.7499999999999999, 0.47058823529411764], 5.0, 0.7142857142857143, "#fff", "#fff", false)),
                Some((116, 33, 16, [10.0, 0.75, 0.26], 0.0, 0.0, "#fff", "#fff", true)),
                Some((238, 155, 138, [10.0, 0.7499999999999993, 0.74], 0.0, 0.0, "#fff", "#000", true)),
                Some((133, 38, 19, [10.0, 0.7500000000000001, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
                Some((40, 30, 20, [30.0, 0.3333333333333333, 0.11764705882352941], 2.0, 0.2857142857142857, "#fff", "#fff", false)),
                Some((133, 38, 19, [10.0, 0.7499999999999994, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
            ],
        },
        Case {
            name: "TARGETS_CUSTOM",
            targets: SwatchTargets { target_dark_luma: 0.2, max_dark_luma: 0.5, min_light_luma: 0.5, target_light_luma: 0.8, min_normal_luma: 0.2, target_normal_luma: 0.45, max_normal_luma: 0.8, target_mutes_saturation: 0.2, max_mutes_saturation: 0.5, target_vibrant_saturation: 0.9, min_vibrant_saturation: 0.3, weight_saturation: 1.0, weight_luma: 2.0, weight_population: 4.0 },
            palette: &[
                83.0, 220.0, 151.0, 221.0,  216.0, 180.0, 196.0, 290.0,  37.0, 116.0, 211.0, 130.0,  69.0, 153.0, 110.0, 173.0,
                146.0, 56.0, 99.0, 162.0,  214.0, 28.0, 119.0, 116.0,  56.0, 57.0, 41.0, 214.0,  57.0, 112.0, 84.0, 99.0,
                60.0, 60.0, 107.0, 130.0,  103.0, 49.0, 75.0, 63.0,  180.0, 84.0, 116.0, 1.0,  116.0, 108.0, 132.0, 1.0,
            ],
            expected: [
                Some((216, 180, 196, [333.3333333333333, 0.3157894736842105, 0.7764705882352941], 290.0, 0.18125, "#fff", "#000", false)),
                Some((69, 153, 110, [149.2857142857143, 0.37837837837837834, 0.43529411764705883], 173.0, 0.108125, "#fff", "#fff", false)),
                Some((83, 220, 151, [149.7810218978102, 0.6618357487922707, 0.5941176470588235], 221.0, 0.138125, "#fff", "#000", false)),
                Some((146, 56, 99, [331.3333333333333, 0.44554455445544555, 0.396078431372549], 162.0, 0.10125, "#fff", "#fff", false)),
                Some((56, 57, 41, [63.750000000000014, 0.16326530612244897, 0.19215686274509805], 214.0, 0.13375, "#fff", "#fff", false)),
                Some((180, 84, 116, [340.00000000000006, 0.39024390243902446, 0.5176470588235295], 1.0, 0.000625, "#fff", "#fff", false)),
            ],
        },
        Case {
            name: "WEIGHTS_ZERO",
            targets: SwatchTargets { weight_saturation: 0.0, weight_luma: 0.0, weight_population: 0.0, ..DEFAULT_TARGETS },
            palette: &[
                83.0, 220.0, 151.0, 221.0,  216.0, 180.0, 196.0, 290.0,  37.0, 116.0, 211.0, 130.0,  69.0, 153.0, 110.0, 173.0,
                146.0, 56.0, 99.0, 162.0,  214.0, 28.0, 119.0, 116.0,  56.0, 57.0, 41.0, 214.0,  57.0, 112.0, 84.0, 99.0,
                60.0, 60.0, 107.0, 130.0,  103.0, 49.0, 75.0, 63.0,  180.0, 84.0, 116.0, 1.0,  116.0, 108.0, 132.0, 1.0,
            ],
            expected: [
                Some((83, 220, 151, [149.7810218978102, 0.6618357487922707, 0.5941176470588235], 221.0, 0.138125, "#fff", "#000", false)),
                Some((69, 153, 110, [149.2857142857143, 0.37837837837837834, 0.43529411764705883], 173.0, 0.108125, "#fff", "#fff", false)),
                Some((144, 232, 188, [149.7810218978102, 0.6618357487922704, 0.74], 0.0, 0.0, "#000", "#000", true)),
                Some((57, 112, 84, [149.45454545454544, 0.3254437869822485, 0.33137254901960783], 99.0, 0.061875, "#fff", "#fff", false)),
                Some((56, 57, 41, [63.750000000000014, 0.16326530612244897, 0.19215686274509805], 214.0, 0.13375, "#fff", "#fff", false)),
                Some((216, 180, 196, [333.3333333333333, 0.3157894736842105, 0.7764705882352941], 290.0, 0.18125, "#fff", "#000", false)),
            ],
        },
        Case {
            name: "LUMA_OUT_OF_RANGE",
            targets: SwatchTargets { target_dark_luma: -0.2, target_light_luma: 0.9, target_normal_luma: 1.3, target_mutes_saturation: 1.1, ..DEFAULT_TARGETS },
            palette: &[
                70.0, 50.0, 40.0, 10.0,
            ],
            expected: [
                Some((255, 255, 255, [200.0, -0.2727272727272733, 1.3], 0.0, 0.0, "#000", "#000", true)),
                Some((0, 0, 0, [200.0, -0.2727272727272728, -0.2], 0.0, 0.0, "#fff", "#fff", true)),
                Some((236, 227, 222, [20.000000000000043, 0.2727272727272723, 0.9], 0.0, 0.0, "#000", "#000", true)),
                Some((255, 255, 255, [200.00000000000009, -0.27272727272727315, 1.1], 0.0, 0.0, "#000", "#000", true)),
                Some((70, 50, 40, [19.999999999999996, 0.27272727272727276, 0.21568627450980393], 10.0, 1.0, "#fff", "#fff", false)),
                Some((255, 255, 255, [200.00000000000009, -0.27272727272727315, 1.1], 0.0, 0.0, "#000", "#000", true)),
            ],
        },
        Case {
            name: "NAN_FIRST",
            targets: SwatchTargets { weight_saturation: 0.0, weight_luma: 0.0, ..DEFAULT_TARGETS },
            palette: &[
                200.0, 30.0, 40.0, 0.0,  210.0, 60.0, 30.0, 5.0,
            ],
            expected: [
                Some((200, 30, 40, [356.47058823529414, 0.7391304347826086, 0.45098039215686275], 0.0, 0.0, "#fff", "#fff", false)),
                Some((115, 17, 23, [356.47058823529414, 0.7391304347826086, 0.26], 0.0, 0.0, "#fff", "#fff", true)),
                Some((237, 139, 145, [356.47058823529414, 0.7391304347826089, 0.74], 0.0, 0.0, "#fff", "#000", true)),
                Some((133, 19, 26, [356.47058823529414, 0.7391304347826088, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
                Some((133, 19, 26, [356.47058823529414, 0.7391304347826088, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
                Some((133, 19, 26, [356.47058823529414, 0.7391304347826088, 0.3], 0.0, 0.0, "#fff", "#fff", true)),
            ],
        },
    ];
}
