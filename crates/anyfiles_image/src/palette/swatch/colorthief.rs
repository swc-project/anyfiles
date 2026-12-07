//! `classifySwatches` of colorthief 3.5.
//!
//! Port of colorthief 3.5.0 src/swatches.ts and the `isDark` rule of
//! src/color.ts (MIT, Copyright (c) 2015 Lokesh Dhakar).

use super::{Swatch, SwatchRole, SwatchSource, Swatches};
use crate::error::ImageError;
use crate::palette::algorithm::oklch::{relative_luminance, srgb_to_oklch_f64};
use crate::palette::color::hsl;

/// The OKLCH target of a role.
struct Target {
    role: SwatchRole,
    /// The target lightness, from 0 to 1.
    target_l: f64,
    /// The minimum lightness.
    min_l: f64,
    /// The maximum lightness.
    max_l: f64,
    /// The target chroma, from 0 to 0.4.
    target_c: f64,
    /// The minimum chroma.
    min_c: f64,
}

/// The targets in the order of colorthief, which is the order of the
/// selection.
const TARGETS: [Target; 6] = [
    Target {
        role: SwatchRole::Vibrant,
        target_l: 0.65,
        min_l: 0.40,
        max_l: 0.85,
        target_c: 0.20,
        min_c: 0.08,
    },
    Target {
        role: SwatchRole::Muted,
        target_l: 0.65,
        min_l: 0.40,
        max_l: 0.85,
        target_c: 0.04,
        min_c: 0.00,
    },
    Target {
        role: SwatchRole::DarkVibrant,
        target_l: 0.30,
        min_l: 0.00,
        max_l: 0.45,
        target_c: 0.20,
        min_c: 0.08,
    },
    Target {
        role: SwatchRole::DarkMuted,
        target_l: 0.30,
        min_l: 0.00,
        max_l: 0.45,
        target_c: 0.04,
        min_c: 0.00,
    },
    Target {
        role: SwatchRole::LightVibrant,
        target_l: 0.85,
        min_l: 0.70,
        max_l: 1.00,
        target_c: 0.20,
        min_c: 0.08,
    },
    Target {
        role: SwatchRole::LightMuted,
        target_l: 0.85,
        min_l: 0.70,
        max_l: 1.00,
        target_c: 0.04,
        min_c: 0.00,
    },
];

const WEIGHT_L: f64 = 6.0;
const WEIGHT_C: f64 = 3.0;
const WEIGHT_POP: f64 = 1.0;

/// A palette color with its OKLCH lightness and chroma.
struct Candidate {
    l: f64,
    c: f64,
    population: f64,
}

/// The score of a color for a target, or negative infinity when the color
/// cannot fill the role.
fn score(color: &Candidate, target: &Target, max_population: f64) -> f64 {
    let (l, c) = (color.l, color.c);
    if l < target.min_l || l > target.max_l {
        return f64::NEG_INFINITY;
    }
    if c < target.min_c {
        return f64::NEG_INFINITY;
    }
    let l_dist = 1.0 - (l - target.target_l).abs();
    let c_dist = 1.0 - ((c - target.target_c).abs() / 0.2).min(1.0);
    let pop = if max_population > 0.0 {
        color.population / max_population
    } else {
        0.0
    };
    l_dist * WEIGHT_L + c_dist * WEIGHT_C + pop * WEIGHT_POP
}

/// Returns the index of the color with the greatest score that `used`
/// does not mark as used, and the score. The first color wins a tie.
/// Returns `None` when no color can fill the role.
#[inline(never)]
fn best(
    candidates: &[Candidate],
    target: &Target,
    max_population: f64,
    used: Option<&[bool]>,
) -> Option<(usize, f64)> {
    let mut found = None;
    let mut best_score = f64::NEG_INFINITY;
    for (index, candidate) in candidates.iter().enumerate() {
        if let Some(used) = used
            && used.get(index).copied().unwrap_or(true)
        {
            continue;
        }
        let s = score(candidate, target, max_population);
        if s > best_score {
            best_score = s;
            found = Some(index);
        }
    }
    found.map(|index| (index, best_score))
}

/// Selects the swatches as colorthief `classifySwatches`.
#[inline(never)]
pub(crate) fn select(palette: &[SwatchSource]) -> Result<Swatches, ImageError> {
    let candidates: Vec<Candidate> = palette
        .iter()
        .map(|color| {
            let [l, c, _] = srgb_to_oklch_f64(color.r, color.g, color.b);
            Candidate {
                l,
                c,
                population: color.population,
            }
        })
        .collect();
    // `Math.max(...populations, 1)`.
    let max_population = palette
        .iter()
        .fold(1.0_f64, |max, color| max.max(color.population));

    // The best color of each role, in the order of the targets.
    let mut assignments: Vec<(&Target, usize, f64)> = TARGETS
        .iter()
        .filter_map(|target| {
            best(&candidates, target, max_population, None).map(|(index, s)| (target, index, s))
        })
        .collect();
    // Stable descending sort on at most 6 elements without pulling in
    // `slice::sort` monomorphization.
    for i in 1..assignments.len() {
        let mut j = i;
        while j > 0 && assignments[j].2 > assignments[j - 1].2 {
            assignments.swap(j - 1, j);
            j -= 1;
        }
    }

    // Each palette entry fills one role at most.
    let mut used = vec![false; palette.len()];
    let mut chosen: [Option<usize>; 6] = [None; 6];
    for (target, index, _) in assignments {
        let index = if used.get(index).copied().unwrap_or(true) {
            // The next best unused color.
            best(&candidates, target, max_population, Some(&used)).map(|(index, _)| index)
        } else {
            Some(index)
        };
        if let Some(index) = index
            && let Some(slot) = used.get_mut(index)
        {
            *slot = true;
        }
        chosen[target.role.index()] = index;
    }

    let total: f64 = palette.iter().map(|color| color.population).sum();
    let mut swatches: Swatches = Default::default();
    for (slot, index) in swatches.iter_mut().zip(chosen) {
        *slot = index
            .and_then(|index| palette.get(index))
            .map(|color| swatch(color, total));
    }
    Ok(swatches)
}

/// Returns the swatch of a palette color.
#[inline(never)]
fn swatch(color: &SwatchSource, total: f64) -> Swatch {
    let text = if relative_luminance(color.r, color.g, color.b) <= 0.179 {
        "#ffffff"
    } else {
        "#000000"
    };
    Swatch {
        r: color.r.trunc() as u8,
        g: color.g.trunc() as u8,
        b: ((16_777_216.0 + color.b).trunc() - 16_777_216.0) as u8,
        hsl: hsl(color.r, color.g, color.b),
        population: color.population,
        proportion: if total > 0.0 {
            color.population / total
        } else {
            0.0
        },
        title_text_color: text,
        body_text_color: text,
        derived: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::algorithm::mmcq::tests::{case, run};

    /// `(palette index, [r, g, b], white text)` of a role.
    type Expected = [Option<(usize, [u8; 3], bool)>; 6];

    fn check(palette: &[SwatchSource], expected: &Expected, label: &str) {
        let swatches = select(palette).unwrap();
        for (role, (swatch, expected)) in SwatchRole::ALL.iter().zip(swatches.iter().zip(expected))
        {
            match (swatch, expected) {
                (None, None) => {}
                (Some(swatch), Some((index, rgb, white))) => {
                    let source = palette[*index];
                    assert_eq!([swatch.r, swatch.g, swatch.b], *rgb, "{label} {role:?}");
                    assert_eq!(swatch.population, source.population, "{label} {role:?}");
                    let text = if *white { "#ffffff" } else { "#000000" };
                    assert_eq!(swatch.title_text_color, text, "{label} {role:?}");
                    assert_eq!(swatch.body_text_color, text, "{label} {role:?}");
                    assert_eq!(swatch.hsl, hsl(source.r, source.g, source.b));
                    assert!(!swatch.derived);
                }
                _ => panic!("{label} {role:?}: {swatch:?} != {expected:?}"),
            }
        }
    }

    /// From `node mmcq.mjs swatches` (colorthief 3.5.0 `classifySwatches` on
    /// `extractPalette` with 16 colors and `colorSpace: 'oklch'`).
    #[rustfmt::skip]
    const IMAGE_SWATCHES: [(&str, Expected); 5] = [
        ("photo-ct", [Some((1, [197, 86, 156], false)), Some((15, [109, 24, 52], true)), Some((4, [175, 241, 195], false)), Some((6, [128, 145, 131], false)), Some((5, [42, 44, 14], true)), Some((7, [174, 151, 171], false))]),
        ("large-ct", [Some((8, [223, 44, 139], false)), None, Some((5, [91, 212, 73], false)), Some((10, [144, 163, 151], false)), Some((1, [21, 28, 1], true)), Some((15, [239, 206, 205], false))]),
        ("large-all", [Some((9, [226, 47, 141], false)), Some((12, [100, 42, 80], true)), Some((5, [91, 212, 73], false)), Some((13, [147, 133, 149], false)), Some((2, [23, 28, 1], true)), Some((15, [238, 208, 206], false))]),
        ("two-images", [Some((8, [10, 139, 0], false)), Some((0, [58, 48, 145], true)), Some((14, [0, 246, 128], false)), Some((9, [108, 129, 113], false)), Some((11, [23, 43, 29], true)), Some((15, [241, 219, 218], false))]),
        ("few-all", [Some((10, [202, 28, 55], true)), Some((4, [26, 40, 176], true)), Some((2, [130, 216, 152], false)), Some((7, [182, 97, 143], false)), Some((0, [66, 64, 8], true)), Some((9, [59, 191, 133], false))]),
    ];

    fn sources(palette: &[[f64; 4]]) -> Vec<SwatchSource> {
        palette
            .iter()
            .map(|&[r, g, b, population]| SwatchSource {
                r,
                g,
                b,
                population,
            })
            .collect()
    }

    #[test]
    fn matches_colorthief_on_oklch_palettes() {
        for (name, expected) in &IMAGE_SWATCHES {
            let palette: Vec<SwatchSource> = run(&case(name), 16, "colorthief-oklch")
                .iter()
                .map(|c| SwatchSource {
                    r: f64::from(c.color.r),
                    g: f64::from(c.color.g),
                    b: f64::from(c.color.b),
                    population: c.population as f64,
                })
                .collect();
            check(&palette, expected, name);
        }
    }

    #[test]
    fn matches_colorthief_on_hand_made_palettes() {
        // Equal colors are used once each, by position.
        check(
            &sources(&[
                [200.0, 40.0, 40.0, 10.0],
                [200.0, 40.0, 40.0, 10.0],
                [200.0, 40.0, 40.0, 10.0],
                [30.0, 30.0, 120.0, 5.0],
            ]),
            &[
                Some((0, [200, 40, 40], true)),
                Some((3, [30, 30, 120], true)),
                None,
                Some((1, [200, 40, 40], true)),
                None,
                None,
            ],
            "equal colors",
        );
        check(
            &sources(&[
                [255.0, 0.0, 0.0, 0.0],
                [0.0, 128.0, 0.0, 0.0],
                [240.0, 240.0, 250.0, 0.0],
                [20.0, 20.0, 20.0, 0.0],
            ]),
            &[
                Some((0, [255, 0, 0], false)),
                None,
                None,
                Some((1, [0, 128, 0], true)),
                Some((3, [20, 20, 20], true)),
                Some((2, [240, 240, 250], false)),
            ],
            "zero populations",
        );
        check(
            &sources(&[
                [0.0, 0.0, 0.0, 3.0],
                [128.0, 128.0, 128.0, 2.0],
                [255.0, 255.0, 255.0, 1.0],
            ]),
            &[
                None,
                None,
                None,
                Some((1, [128, 128, 128], false)),
                Some((0, [0, 0, 0], true)),
                Some((2, [255, 255, 255], false)),
            ],
            "grays",
        );
        check(&[], &[None; 6], "empty");
    }

    #[test]
    fn proportion_is_of_the_palette_sum() {
        let palette = sources(&[[200.0, 40.0, 40.0, 3.0], [30.0, 30.0, 120.0, 1.0]]);
        let swatches = select(&palette).unwrap();
        let vibrant = swatches[SwatchRole::Vibrant.index()].as_ref().unwrap();
        assert_eq!(vibrant.proportion, 0.75);
        let palette = sources(&[[200.0, 40.0, 40.0, 0.0]]);
        let swatches = select(&palette).unwrap();
        let vibrant = swatches[SwatchRole::Vibrant.index()].as_ref().unwrap();
        assert_eq!(vibrant.proportion, 0.0);
    }

    #[test]
    fn fractional_channels_are_truncated() {
        let palette = sources(&[[200.9, 40.5, 40.99, 1.0]]);
        let swatches = select(&palette).unwrap();
        let vibrant = swatches[SwatchRole::Vibrant.index()].as_ref().unwrap();
        assert_eq!([vibrant.r, vibrant.g, vibrant.b], [200, 40, 40]);
        assert_eq!(vibrant.hsl, hsl(200.9, 40.5, 40.99));
    }
}
