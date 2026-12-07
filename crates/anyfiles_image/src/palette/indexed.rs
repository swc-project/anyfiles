// `remap_palette` follows Pillow 13.0.0 src/PIL/Image.py
// `Image.remap_palette` (MIT-CMU, Copyright (c) 1997-2011 by Secret Labs AB,
// Copyright (c) 1995-2011 by Fredrik Lundh and contributors, Copyright (c)
// 2010 by Jeffrey 'Alex' Clark and contributors).

//! Images whose pixels are palette indices.

use super::color::{Color, PaletteColor};
use crate::error::ImageError;
use crate::raw::{MAX_DIMENSION, PixelFormat, RawImage, alloc_data};

/// The largest number of colors of an indexed image.
const MAX_COLORS: usize = 256;

/// Counts the pixels of each palette index. Every index must be less than
/// `len`.
fn populations(data: &[u8], len: usize) -> Vec<u64> {
    let mut counts = [0u64; MAX_COLORS];
    for &index in data {
        counts[usize::from(index)] += 1;
    }
    counts[..len.min(MAX_COLORS)].to_vec()
}

/// An image whose pixels are palette indices.
#[derive(Clone, Debug, PartialEq)]
pub struct IndexedImage {
    width: u32,
    height: u32,
    palette: Vec<PaletteColor>,
    data: Vec<u8>,
    quality: Option<f64>,
}

impl IndexedImage {
    /// Returns an indexed image. `palette` has 1 to 256 colors, and `data`
    /// has `width * height` indices. An index that is not less than the
    /// palette length fails with [`ImageError::InvalidImage`]. The
    /// populations of the palette are counted from `data`.
    pub fn new(
        width: u32,
        height: u32,
        palette: Vec<Color>,
        data: Vec<u8>,
    ) -> Result<Self, ImageError> {
        if palette.is_empty() || palette.len() > MAX_COLORS {
            return Err(ImageError::invalid_argument(format!(
                "the palette of an indexed image must have 1 to {MAX_COLORS} colors, not {}",
                palette.len()
            )));
        }
        if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
            return Err(ImageError::invalid_image(format!(
                "the dimensions {width}x{height} are not valid; each must be from 1 to \
                 {MAX_DIMENSION}"
            )));
        }
        let expected = (width as usize).checked_mul(height as usize);
        if expected != Some(data.len()) {
            return Err(ImageError::invalid_image(format!(
                "the data of a {width}x{height} indexed image must have one byte for each \
                 pixel, not {} bytes",
                data.len()
            )));
        }
        if let Some((position, &index)) = data
            .iter()
            .enumerate()
            .find(|(_, index)| usize::from(**index) >= palette.len())
        {
            return Err(ImageError::invalid_image(format!(
                "the pixel {position} has the index {index}, but the palette has {} colors",
                palette.len()
            )));
        }
        let counts = populations(&data, palette.len());
        let palette = palette
            .into_iter()
            .zip(counts)
            .map(|(color, population)| PaletteColor::new(color, population))
            .collect();
        Ok(Self {
            width,
            height,
            palette,
            data,
            quality: None,
        })
    }

    /// Returns an indexed image whose palette populations are already
    /// counted. The caller checks the dimensions and the indices.
    pub(crate) fn from_parts(
        width: u32,
        height: u32,
        palette: Vec<PaletteColor>,
        data: Vec<u8>,
        quality: Option<f64>,
    ) -> Self {
        Self {
            width,
            height,
            palette,
            data,
            quality,
        }
    }

    /// The width.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// The height.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The palette. The population of each color counts its pixels.
    pub fn palette(&self) -> &[PaletteColor] {
        &self.palette
    }

    /// The palette index of each pixel, row-major.
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// The quality from 0 to 100 when `quantize` had quality options.
    pub fn quality(&self) -> Option<f64> {
        self.quality
    }

    /// Returns the palette as bytes: r, g, b, a for each color.
    pub fn palette_data(&self) -> Vec<u8> {
        self.palette
            .iter()
            .flat_map(|color| color.color.to_rgba())
            .collect()
    }

    /// Returns the image as RGBA pixels: the palette color of each pixel.
    pub(crate) fn to_raw(&self) -> Result<RawImage, ImageError> {
        let mut data = alloc_data(self.width, self.height, PixelFormat::Rgba8)?;
        let colors: Vec<[u8; 4]> = self
            .palette
            .iter()
            .map(|color| color.color.to_rgba())
            .collect();
        for &index in &self.data {
            // An index that is not valid cannot occur; give it transparent
            // black anyway, so that no input panics.
            data.extend_from_slice(colors.get(usize::from(index)).unwrap_or(&[0; 4]));
        }
        RawImage::new(self.width, self.height, PixelFormat::Rgba8, data)
    }

    /// Returns the parts: width, height, palette, data, and quality.
    pub fn into_parts(self) -> (u32, u32, Vec<PaletteColor>, Vec<u8>, Option<f64>) {
        (
            self.width,
            self.height,
            self.palette,
            self.data,
            self.quality,
        )
    }
}

/// Reorders the palette of an indexed image, as Pillow `remap_palette`:
/// `order[new_index] = old_index`.
///
/// - Entries that are not less than the palette length are allowed only
///   after the last valid entry, and are ignored, so `0..256` is the
///   identity. In another position they fail with
///   [`ImageError::InvalidArgument`], because Pillow then gives indices that
///   do not match the palette.
/// - A duplicate entry repeats the color. The pixels of the color go to the
///   last position, as in Pillow.
/// - `order` has at most 256 entries.
/// - The colors that `order` leaves out are dropped. A pixel that uses one
///   fails with [`ImageError::InvalidArgument`] (Pillow maps it to index 0).
///
/// The populations of the result are counted from its pixels, and the
/// quality is kept.
#[inline(never)]
pub fn remap_palette(image: &IndexedImage, order: &[u32]) -> Result<IndexedImage, ImageError> {
    if order.len() > MAX_COLORS {
        return Err(ImageError::invalid_argument(format!(
            "order must have at most {MAX_COLORS} entries, not {}",
            order.len()
        )));
    }
    let len = image.palette.len();
    let valid = |old: u32| usize::try_from(old).is_ok_and(|old| old < len);
    let used = order
        .iter()
        .rposition(|&old| valid(old))
        .map_or(0, |last| last + 1);
    if used == 0 {
        return Err(ImageError::invalid_argument(format!(
            "order has no entry that is less than the palette length {len}"
        )));
    }
    if let Some(position) = order[..used].iter().position(|&old| !valid(old)) {
        return Err(ImageError::invalid_argument(format!(
            "order[{position}] is {}, which is not less than the palette length {len}, and a \
             valid entry follows it",
            order[position]
        )));
    }
    // The new index of each old index, or `None` for a dropped color.
    let mut new_index = [None::<u8>; MAX_COLORS];
    let mut palette = Vec::with_capacity(used);
    for (new, &old) in order[..used].iter().enumerate() {
        // `old < len <= 256` and `new < 256`.
        let old = old as usize;
        new_index[old] = Some(new as u8);
        palette.push(image.palette[old].color);
    }
    let mut data = Vec::with_capacity(image.data.len());
    for (position, &index) in image.data.iter().enumerate() {
        match new_index.get(usize::from(index)).copied().flatten() {
            Some(new) => data.push(new),
            None => {
                return Err(ImageError::invalid_argument(format!(
                    "order leaves out the palette index {index}, which the pixel {position} uses"
                )));
            }
        }
    }
    let counts = populations(&data, palette.len());
    let palette = palette
        .into_iter()
        .zip(counts)
        .map(|(color, population)| PaletteColor::new(color, population))
        .collect();
    Ok(IndexedImage::from_parts(
        image.width,
        image.height,
        palette,
        data,
        image.quality,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::test_support::{Kind, test_pixels};

    /// The image of `tests/palette-reference/remap_palette_pillow.py`: 6
    /// colors and 7 x 3 indices.
    fn source(seed: u32, alpha: bool) -> IndexedImage {
        let pixels = test_pixels(seed, 14, 1, Kind::Photo);
        let alphas = if alpha {
            [0, 64, 128, 200, 255, 0]
        } else {
            [255; 6]
        };
        let palette = pixels[8..14]
            .iter()
            .zip(alphas)
            .map(|(pixel, a)| Color::new(pixel.r, pixel.g, pixel.b, a))
            .collect();
        let data = (0..21).map(|i| ((i * 7 + seed) % 6) as u8).collect();
        IndexedImage::new(7, 3, palette, data).unwrap()
    }

    fn colors(image: &IndexedImage) -> Vec<[u8; 4]> {
        image.palette().iter().map(|c| c.color.to_rgba()).collect()
    }

    #[test]
    fn remap_palette_matches_pillow() {
        // `tests/palette-reference/remap_palette_pillow.py`.
        type Case = (u32, bool, Vec<u32>, &'static [[u8; 4]], &'static [u8]);
        #[rustfmt::skip]
        let cases: Vec<Case> = vec![
            (1, false, vec![5, 4, 3, 2, 1, 0],
             &[[248, 1, 125, 255], [237, 7, 103, 255], [214, 2, 99, 255], [191, 15, 102, 255], [185, 0, 99, 255], [159, 1, 76, 255]],
             &[4, 3, 2, 1, 0, 5, 4, 3, 2, 1, 0, 5, 4, 3, 2, 1, 0, 5, 4, 3, 2]),
            (2, true, vec![1, 0, 2, 3, 4, 5],
             &[[168, 0, 93, 64], [148, 0, 70, 0], [190, 0, 91, 128], [224, 0, 98, 200], [226, 0, 114, 255], [243, 0, 137, 0]],
             &[2, 3, 4, 5, 1, 0, 2, 3, 4, 5, 1, 0, 2, 3, 4, 5, 1, 0, 2, 3, 4]),
            (3, true, (0..256).collect(),
             &[[167, 13, 68, 0], [177, 0, 86, 64], [181, 11, 111, 128], [221, 14, 106, 200], [240, 0, 116, 255], [252, 10, 131, 0]],
             &[3, 4, 5, 0, 1, 2, 3, 4, 5, 0, 1, 2, 3, 4, 5, 0, 1, 2, 3, 4, 5]),
            (4, false, vec![0, 1, 2, 3, 4, 5, 0],
             &[[151, 0, 76, 255], [161, 0, 86, 255], [198, 0, 85, 255], [213, 0, 102, 255], [228, 0, 132, 255], [247, 0, 119, 255], [151, 0, 76, 255]],
             &[4, 5, 6, 1, 2, 3, 4, 5, 6, 1, 2, 3, 4, 5, 6, 1, 2, 3, 4, 5, 6]),
            (5, true, vec![2, 2, 0, 1, 3, 4, 5],
             &[[205, 14, 105, 128], [205, 14, 105, 128], [164, 5, 62, 0], [184, 0, 93, 64], [200, 10, 94, 200], [246, 11, 130, 255], [240, 0, 117, 0]],
             &[6, 2, 3, 1, 4, 5, 6, 2, 3, 1, 4, 5, 6, 2, 3, 1, 4, 5, 6, 2, 3]),
            (6, false, vec![5, 4, 3, 2, 1, 0, 9, 200],
             &[[251, 11, 129, 255], [233, 0, 119, 255], [222, 0, 103, 255], [204, 0, 92, 255], [169, 0, 99, 255], [143, 0, 68, 255]],
             &[5, 4, 3, 2, 1, 0, 5, 4, 3, 2, 1, 0, 5, 4, 3, 2, 1, 0, 5, 4, 3]),
            // Pillow raises `IndexError` for 300; it is ignored here as 9 and
            // 200 are.
            (6, false, vec![5, 4, 3, 2, 1, 0, 9, 300],
             &[[251, 11, 129, 255], [233, 0, 119, 255], [222, 0, 103, 255], [204, 0, 92, 255], [169, 0, 99, 255], [143, 0, 68, 255]],
             &[5, 4, 3, 2, 1, 0, 5, 4, 3, 2, 1, 0, 5, 4, 3, 2, 1, 0, 5, 4, 3]),
        ];
        for (seed, alpha, order, palette, data) in cases {
            let image = source(seed, alpha);
            let remapped = remap_palette(&image, &order).unwrap();
            assert_eq!(colors(&remapped), palette, "{seed}");
            assert_eq!(remapped.data(), data, "{seed}");
            assert_eq!((remapped.width(), remapped.height()), (7, 3));
            // The populations count the pixels; a duplicate that no pixel
            // uses has 0.
            for (index, color) in remapped.palette().iter().enumerate() {
                let count = data.iter().filter(|&&i| usize::from(i) == index).count();
                assert_eq!(color.population, count as u64, "{seed} {index}");
            }
        }
    }

    #[test]
    fn remap_palette_rejects_what_pillow_gets_wrong() {
        let image = source(7, true);
        let error = |order: &[u32]| match remap_palette(&image, order) {
            Err(ImageError::InvalidArgument { .. }) => true,
            other => panic!("{order:?}: {other:?}"),
        };
        // A dropped color that a pixel uses. Pillow maps it to index 0.
        assert!(error(&[0, 1, 2, 3, 4]));
        // An entry that is not less than the palette length before a valid
        // entry. Pillow shifts the palette.
        assert!(error(&[0, 1, 2, 9, 3, 4, 5]));
        assert!(error(&[]));
        assert!(error(&[6, 7]));
        assert!(error(&(0..257).collect::<Vec<u32>>()));
        assert!(error(&[u32::MAX, 0, 1, 2, 3, 4, 5]));
        // A dropped color that no pixel uses is fine.
        let one = IndexedImage::new(
            2,
            1,
            vec![Color::rgb(1, 1, 1), Color::rgb(2, 2, 2)],
            vec![1, 1],
        )
        .unwrap();
        let remapped = remap_palette(&one, &[1]).unwrap();
        assert_eq!(
            remapped.palette(),
            [PaletteColor::new(Color::rgb(2, 2, 2), 2)]
        );
        assert_eq!(remapped.data(), [0, 0]);
    }

    #[test]
    fn remap_palette_keeps_the_quality() {
        let image = IndexedImage::from_parts(
            1,
            1,
            vec![PaletteColor::new(Color::rgb(1, 2, 3), 1)],
            vec![0],
            Some(87.5),
        );
        assert_eq!(remap_palette(&image, &[0]).unwrap().quality(), Some(87.5));
    }

    #[test]
    fn new_validates_and_counts() {
        let palette = vec![Color::rgb(1, 2, 3), Color::new(4, 5, 6, 0)];
        let image = IndexedImage::new(3, 2, palette.clone(), vec![0, 1, 1, 1, 0, 1]).unwrap();
        assert_eq!(
            image.palette(),
            [
                PaletteColor::new(palette[0], 2),
                PaletteColor::new(palette[1], 4)
            ]
        );
        assert_eq!(image.quality(), None);
        assert_eq!(image.palette_data(), [1, 2, 3, 255, 4, 5, 6, 0]);
        assert_eq!(
            image.to_raw().unwrap().data(),
            [
                1, 2, 3, 255, 4, 5, 6, 0, 4, 5, 6, 0, 4, 5, 6, 0, 1, 2, 3, 255, 4, 5, 6, 0
            ]
        );
        // A palette color that no pixel uses has the population 0.
        let image = IndexedImage::new(1, 1, palette.clone(), vec![1]).unwrap();
        assert_eq!(image.palette()[0].population, 0);

        let invalid_image = |result: Result<IndexedImage, ImageError>| {
            assert!(
                matches!(result, Err(ImageError::InvalidImage { .. })),
                "{result:?}"
            );
        };
        invalid_image(IndexedImage::new(3, 1, palette.clone(), vec![0, 2, 1]));
        invalid_image(IndexedImage::new(3, 1, palette.clone(), vec![0, 1]));
        invalid_image(IndexedImage::new(0, 1, palette.clone(), vec![]));
        invalid_image(IndexedImage::new(
            1,
            MAX_DIMENSION + 1,
            palette.clone(),
            vec![0],
        ));
        let invalid_argument = |result: Result<IndexedImage, ImageError>| {
            assert!(
                matches!(result, Err(ImageError::InvalidArgument { .. })),
                "{result:?}"
            );
        };
        invalid_argument(IndexedImage::new(1, 1, Vec::new(), vec![0]));
        invalid_argument(IndexedImage::new(
            1,
            1,
            vec![Color::TRANSPARENT; 257],
            vec![0],
        ));
        // 256 colors are allowed.
        let image =
            IndexedImage::new(16, 16, vec![Color::rgb(9, 9, 9); 256], (0..=255).collect()).unwrap();
        assert!(image.palette().iter().all(|color| color.population == 1));
    }

    #[test]
    #[ignore = "timing"]
    fn timing() {
        let palette: Vec<Color> = (0..=255)
            .map(|v| Color::new(v, 255 - v, v / 2, v))
            .collect();
        let data: Vec<u8> = test_pixels(1, 1000, 1000, Kind::Alpha)
            .iter()
            .map(|color| color.r)
            .collect();
        let start = std::time::Instant::now();
        let indexed = IndexedImage::new(1000, 1000, palette, data).unwrap();
        println!("IndexedImage::new: {:?}", start.elapsed());
        let order: Vec<u32> = (0..256).rev().collect();
        let start = std::time::Instant::now();
        let remapped = remap_palette(&indexed, &order).unwrap();
        println!("remap_palette: {:?}", start.elapsed());
        let start = std::time::Instant::now();
        let options = crate::EncodeOptions::Png(crate::png::PngEncodeOptions::default());
        let png = crate::encode_indexed(&remapped, &options).unwrap();
        println!(
            "encode_indexed (PNG): {:?}, {} bytes",
            start.elapsed(),
            png.len()
        );
        let raw = remapped.to_raw().unwrap();
        let options = crate::EncodeOptions::Png(crate::png::PngEncodeOptions {
            color_type: Some(crate::png::PngEncodeColorType::Indexed),
            ..crate::png::PngEncodeOptions::default()
        });
        let start = std::time::Instant::now();
        crate::encode(raw.as_ref(), &options).unwrap();
        println!("encode (raw, indexed PNG): {:?}", start.elapsed());
    }
}
