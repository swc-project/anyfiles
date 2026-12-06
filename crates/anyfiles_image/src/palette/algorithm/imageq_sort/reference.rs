//! The reference cases of the image-q and gifenc algorithms.
//! `tests/palette-reference/imageq.mjs` and `gifenc.mjs` print them.

use crate::palette::algorithm::BuildInput;
use crate::palette::color::{Color, PaletteColor};
use crate::palette::distance::ColorDistance;
use crate::palette::sample::Sample;
use crate::palette::test_support::{Kind, test_image};

/// One reference case.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Case {
    /// The option of the algorithm, as the reference script writes it.
    pub(crate) option: &'static str,
    /// The images, `kind:seed:WxH` joined with `+`.
    pub(crate) images: &'static str,
    pub(crate) colors: u32,
    pub(crate) alpha: bool,
    /// The identifier of the distance formula.
    pub(crate) distance: &'static str,
    /// The number of palette colors.
    pub(crate) len: usize,
    /// The FNV-1a hash of the `[r, g, b, a]` bytes of the palette.
    pub(crate) hash: u64,
    /// The FNV-1a hash of the populations as little-endian `u64` values, or
    /// 0 when the reference gives none.
    pub(crate) population: u64,
}

/// Returns the images of a case. Without alpha, every alpha is 255, as the
/// caller of the algorithms makes it.
pub(crate) fn images(spec: &str, alpha: bool) -> Vec<Sample> {
    spec.split('+')
        .map(|one| {
            let mut parts = one.split(':');
            let kind = match parts.next() {
                Some("photo") => Kind::Photo,
                Some("alpha") => Kind::Alpha,
                Some("few-colors") => Kind::FewColors,
                other => panic!("unknown kind {other:?}"),
            };
            let seed: u32 = parts.next().unwrap().parse().unwrap();
            let (w, h) = parts.next().unwrap().split_once('x').unwrap();
            let mut image = test_image(seed, w.parse().unwrap(), h.parse().unwrap(), kind);
            if !alpha {
                for pixel in &mut image.pixels {
                    pixel.a = 255;
                }
            }
            image
        })
        .collect()
}

fn fnv(bytes: impl IntoIterator<Item = u8>) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Returns the hash of the colors.
pub(crate) fn hash_colors(colors: &[Color]) -> u64 {
    fnv(colors.iter().flat_map(|c| c.to_rgba()))
}

/// Returns the hash of the populations.
pub(crate) fn hash_populations(colors: &[PaletteColor]) -> u64 {
    fnv(colors.iter().flat_map(|c| c.population.to_le_bytes()))
}

/// Runs every case and fails with the cases that differ, written as the
/// reference script writes them.
pub(crate) fn check(cases: &[Case], build: &dyn Fn(&BuildInput<'_>, &Case) -> Vec<PaletteColor>) {
    let mut failures = Vec::new();
    for case in cases {
        let images = images(case.images, case.alpha);
        let input = BuildInput {
            images: &images,
            colors: case.colors,
            alpha: case.alpha,
            distance: ColorDistance::from_name(case.distance).unwrap(),
        };
        let palette = build(&input, case);
        let colors: Vec<Color> = palette.iter().map(|c| c.color).collect();
        let len = palette.len();
        let hash = hash_colors(&colors);
        let population = if case.population == 0 {
            0
        } else {
            hash_populations(&palette)
        };
        let total: u64 = palette.iter().map(|c| c.population).sum();
        let samples: u64 = images.iter().map(|i| i.pixels.len() as u64).sum();
        if len != case.len || hash != case.hash || population != case.population || total != samples
        {
            let first: Vec<String> = colors
                .iter()
                .take(4)
                .map(|c| format!("{}{:02x}", c.hex(), c.a))
                .collect();
            failures.push(format!(
                "{case:?}\n  got len {len} hash {hash:#018x} population {population:#018x} total {total}/{samples} first {first:?}"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} cases differ:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

/// Runs `build` on a photo and an alpha image of 1000 by 1000 pixels with 256
/// colors and prints the time of each. For the `#[ignore]` timing tests.
pub(crate) fn time(name: &str, build: &dyn Fn(&BuildInput<'_>) -> Vec<PaletteColor>) {
    for (kind, alpha) in [(Kind::Photo, false), (Kind::Alpha, true)] {
        let images = [test_image(1, 1000, 1000, kind)];
        let input = BuildInput {
            images: &images,
            colors: 256,
            alpha,
            distance: ColorDistance::Euclidean,
        };
        let start = std::time::Instant::now();
        let palette = build(&input);
        println!(
            "{name} {kind:?} alpha {alpha}: {} colors in {:?}",
            palette.len(),
            start.elapsed()
        );
    }
}
