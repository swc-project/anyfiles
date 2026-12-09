//! Perceptual hashes with the same results as the Python package imagehash
//! 4.3.2.
//!
//! [`hash_image`] computes the hashes of `average_hash`, `phash`,
//! `phash_simple`, `dhash`, `dhash_vertical`, `whash`, and `colorhash`. The
//! result of each hash is the same as the result of imagehash for the image
//! `Image.frombytes("RGBA", (width, height), data)` with Pillow 13.0,
//! SciPy 1.18, PyWavelets 1.10, and NumPy 2.5 on x86-64 Linux, with the
//! `sin` and `cos` that glibc 2.39 selects for a CPU with FMA. The modules
//! port the parts of these libraries that the hashes use, with the same order
//! of the floating-point operations. `THIRD_PARTY_NOTICES.md` in the crate
//! directory holds the licenses of the ported code. The Node.js and Python
//! packages publish copies of it.

mod dct;
mod numpy;
mod pillow;
mod trig;
mod wavelet;

use std::fmt;

pub use wavelet::Wavelet;

use fearless_simd::{Level, Simd};

use crate::error::ImageError;
use crate::raw::RawImageRef;
use crate::simd::dispatch;
use dct::Dct2;
#[cfg(test)]
use pillow::hsv_of;
use pillow::{Gray, luma, resize_lanczos};
use wavelet::Array2;

/// The largest `hash_size`.
pub const MAX_HASH_SIZE: u32 = 256;

/// The largest side of the image that a hash resizes the input to, for
/// example the image scale of `whash`. At this scale, one `whash` uses
/// about 700 MB of memory for its floating-point arrays.
pub const MAX_HASH_IMAGE_SIZE: u32 = 4096;

/// The largest `bin_bits` of `colorhash`.
pub const MAX_BIN_BITS: u32 = 16;

/// A hash algorithm of imagehash. The name of each algorithm is the name of
/// its imagehash function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HashAlgorithm {
    /// `average_hash`: the pixels that are brighter than the mean.
    AverageHash,
    /// `phash`: the low frequencies of the 2-D DCT that are greater than
    /// their median.
    PHash,
    /// `phash_simple`: the low frequencies of the DCT of the rows that are
    /// greater than their mean.
    PHashSimple,
    /// `dhash`: the pixels that are brighter than their left neighbor.
    DHash,
    /// `dhash_vertical`: the pixels that are brighter than their upper
    /// neighbor.
    DHashVertical,
    /// `whash`: the low frequencies of a wavelet decomposition that are
    /// greater than their median.
    WHash,
    /// `colorhash`: the fractions of black, gray, and colored pixels in bins
    /// of hue and saturation.
    ColorHash,
}

impl HashAlgorithm {
    /// All the algorithms.
    pub const ALL: &'static [Self] = &[
        Self::AverageHash,
        Self::PHash,
        Self::PHashSimple,
        Self::DHash,
        Self::DHashVertical,
        Self::WHash,
        Self::ColorHash,
    ];

    /// The name of the imagehash function, for example `"phash"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AverageHash => "average_hash",
            Self::PHash => "phash",
            Self::PHashSimple => "phash_simple",
            Self::DHash => "dhash",
            Self::DHashVertical => "dhash_vertical",
            Self::WHash => "whash",
            Self::ColorHash => "colorhash",
        }
    }

    /// Returns the algorithm with the name, or `None`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|value| value.as_str() == name)
    }
}

impl fmt::Display for HashAlgorithm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The options of one hash. An option that is `None` has the default value
/// of imagehash. An option that the algorithm does not use must be `None`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct HashOptions {
    /// The algorithm.
    pub algorithm: HashAlgorithm,
    /// `hash_size`: the number of rows and columns of the hash. Every
    /// algorithm except `colorhash` uses it. From 2 to [`MAX_HASH_SIZE`],
    /// and a power of 2 for `whash`. Default: 8.
    pub hash_size: Option<u32>,
    /// `highfreq_factor` of `phash` and `phash_simple`. The image is resized
    /// to `hash_size * high_freq_factor` pixels on each side. 1 or more, and
    /// 2 or more for `phash_simple`. Default: 4.
    pub high_freq_factor: Option<u32>,
    /// `image_scale` of `whash`: a power of 2 from `hash_size` to
    /// [`MAX_HASH_IMAGE_SIZE`]. Default: the largest power of 2 that is not
    /// more than the shorter side of the image, or `hash_size` when that
    /// power of 2 is smaller.
    pub image_scale: Option<u32>,
    /// `mode` of `whash`. Default: [`Wavelet::Haar`].
    pub wavelet: Option<Wavelet>,
    /// `remove_max_haar_ll` of `whash`. Default: `true`.
    pub remove_max_haar_ll: Option<bool>,
    /// `binbits` of `colorhash`: from 1 to [`MAX_BIN_BITS`]. Default: 3.
    pub bin_bits: Option<u32>,
}

impl HashOptions {
    /// Makes the options of an algorithm with the default values.
    pub const fn new(algorithm: HashAlgorithm) -> Self {
        Self {
            algorithm,
            hash_size: None,
            high_freq_factor: None,
            image_scale: None,
            wavelet: None,
            remove_max_haar_ll: None,
            bin_bits: None,
        }
    }

    /// Checks the options without an image. A binding calls it before it
    /// decodes the input, so that a bad option fails first. The default
    /// image scale of `whash` depends on the image, so [`hash_image`] can
    /// still fail for it.
    pub fn check(&self) -> Result<(), ImageError> {
        self.plan().map(|_| ())
    }

    /// Checks the options and fills in the defaults.
    fn plan(&self) -> Result<Plan, ImageError> {
        use HashAlgorithm::*;

        let algorithm = self.algorithm;
        let uses = |option: &str, used: bool, set: bool| {
            if set && !used {
                Err(ImageError::invalid_argument(format!(
                    "{option} is not an option of {algorithm}"
                )))
            } else {
                Ok(())
            }
        };
        uses(
            "the hash size",
            algorithm != ColorHash,
            self.hash_size.is_some(),
        )?;
        uses(
            "the high-frequency factor",
            matches!(algorithm, PHash | PHashSimple),
            self.high_freq_factor.is_some(),
        )?;
        uses(
            "the image scale",
            algorithm == WHash,
            self.image_scale.is_some(),
        )?;
        uses("the wavelet", algorithm == WHash, self.wavelet.is_some())?;
        uses(
            "remove the max Haar LL",
            algorithm == WHash,
            self.remove_max_haar_ll.is_some(),
        )?;
        uses(
            "the bin bits",
            algorithm == ColorHash,
            self.bin_bits.is_some(),
        )?;

        let hash_size = self.hash_size.unwrap_or(8);
        if algorithm != ColorHash && !(2..=MAX_HASH_SIZE).contains(&hash_size) {
            return Err(ImageError::invalid_argument(format!(
                "the hash size must be from 2 to {MAX_HASH_SIZE}, not {hash_size}"
            )));
        }
        Ok(match algorithm {
            AverageHash => Plan::Average { hash_size },
            DHash => Plan::Difference {
                hash_size,
                vertical: false,
            },
            DHashVertical => Plan::Difference {
                hash_size,
                vertical: true,
            },
            PHash | PHashSimple => {
                let simple = algorithm == PHashSimple;
                let factor = self.high_freq_factor.unwrap_or(4);
                let min_factor = if simple { 2 } else { 1 };
                if factor < min_factor {
                    return Err(ImageError::invalid_argument(format!(
                        "the high-frequency factor of {algorithm} must be {min_factor} or more, not {factor}"
                    )));
                }
                let size = u64::from(hash_size) * u64::from(factor);
                if !usize::try_from(size).is_ok_and(dct::is_supported_length) {
                    return Err(ImageError::invalid_argument(format!(
                        "the hash size times the high-frequency factor of {algorithm} is {size}; \
                         it must be 1000 or less, or 1024, and have no prime factor over 131"
                    )));
                }
                Plan::Perceptual {
                    hash_size,
                    size: size as usize,
                    simple,
                }
            }
            WHash => {
                if !hash_size.is_power_of_two() {
                    return Err(ImageError::invalid_argument(format!(
                        "the hash size of whash must be a power of 2, not {hash_size}"
                    )));
                }
                if let Some(scale) = self.image_scale
                    && (!scale.is_power_of_two()
                        || !(hash_size..=MAX_HASH_IMAGE_SIZE).contains(&scale))
                {
                    return Err(ImageError::invalid_argument(format!(
                        "the image scale of whash must be a power of 2 from the hash size \
                         ({hash_size}) to {MAX_HASH_IMAGE_SIZE}, not {scale}"
                    )));
                }
                Plan::Wavelet {
                    hash_size,
                    image_scale: self.image_scale,
                    wavelet: self.wavelet.unwrap_or(Wavelet::Haar),
                    remove_max_haar_ll: self.remove_max_haar_ll.unwrap_or(true),
                }
            }
            ColorHash => {
                let bin_bits = self.bin_bits.unwrap_or(3);
                if !(1..=MAX_BIN_BITS).contains(&bin_bits) {
                    return Err(ImageError::invalid_argument(format!(
                        "the bin bits of colorhash must be from 1 to {MAX_BIN_BITS}, not {bin_bits}"
                    )));
                }
                Plan::Color { bin_bits }
            }
        })
    }
}

/// The checked options of one hash.
enum Plan {
    Average {
        hash_size: u32,
    },
    Difference {
        hash_size: u32,
        vertical: bool,
    },
    Perceptual {
        hash_size: u32,
        size: usize,
        simple: bool,
    },
    Wavelet {
        hash_size: u32,
        image_scale: Option<u32>,
        wavelet: Wavelet,
        remove_max_haar_ll: bool,
    },
    Color {
        bin_bits: u32,
    },
}

/// A hash: a matrix of bits, row by row.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ImageHash {
    algorithm: Option<HashAlgorithm>,
    rows: u32,
    columns: u32,
    hex: String,
}

impl ImageHash {
    fn from_bits(algorithm: HashAlgorithm, rows: usize, columns: usize, bits: &[bool]) -> Self {
        debug_assert_eq!(bits.len(), rows * columns);
        Self {
            algorithm: Some(algorithm),
            rows: rows as u32,
            columns: columns as u32,
            hex: to_hex(bits),
        }
    }

    /// Makes a hash from its hexadecimal form, for example a hash that a
    /// database stores.
    ///
    /// Without `rows` and `columns`, the shape is a square, as `hex_to_hash`
    /// of imagehash gives, or 14 rows for `colorhash`, the shape of a
    /// colorhash. Give both or neither.
    pub fn from_hex(
        hex: &str,
        rows: Option<u32>,
        columns: Option<u32>,
        algorithm: Option<HashAlgorithm>,
    ) -> Result<Self, ImageError> {
        let hex = normalize_hex(hex)?;
        let digits = hex.len() as u64;
        let (rows, columns) = match (rows, columns) {
            (Some(rows), Some(columns)) => {
                if rows == 0 || columns == 0 {
                    return Err(ImageError::invalid_argument(
                        "the rows and the columns of a hash must be 1 or more",
                    ));
                }
                (rows, columns)
            }
            (None, None) if algorithm == Some(HashAlgorithm::ColorHash) => {
                // ceil(14 * b / 4) grows with b, so at most one b matches.
                let columns = (1..=digits as u32)
                    .find(|&b| u64::from(14 * b).div_ceil(4) == digits)
                    .ok_or_else(|| {
                        ImageError::invalid_argument(format!(
                            "a colorhash with 14 rows cannot have {digits} hexadecimal digits"
                        ))
                    })?;
                (14, columns)
            }
            (None, None) => {
                let side = (digits * 4).isqrt();
                if (side * side).div_ceil(4) != digits || side == 0 {
                    return Err(ImageError::invalid_argument(format!(
                        "a square hash cannot have {digits} hexadecimal digits; \
                         give the rows and the columns"
                    )));
                }
                (side as u32, side as u32)
            }
            _ => {
                return Err(ImageError::invalid_argument(
                    "give both the rows and the columns of the hash, or neither",
                ));
            }
        };
        let bits = u64::from(rows) * u64::from(columns);
        if bits.div_ceil(4) != digits {
            return Err(ImageError::invalid_argument(format!(
                "a hash of {rows}x{columns} bits has {} hexadecimal digits, not {digits}",
                bits.div_ceil(4)
            )));
        }
        let padding = digits * 4 - bits;
        let first = u32::from_str_radix(&hex[..1], 16).unwrap_or(0);
        if padding > 0 && first >> (4 - padding) != 0 {
            return Err(ImageError::invalid_argument(format!(
                "the hexadecimal form of a {rows}x{columns} hash must start with {padding} zero bits"
            )));
        }
        Ok(Self {
            algorithm,
            rows,
            columns,
            hex,
        })
    }

    /// The algorithm that made the hash, when it is known.
    pub const fn algorithm(&self) -> Option<HashAlgorithm> {
        self.algorithm
    }

    /// The number of rows of the bit matrix.
    pub const fn rows(&self) -> u32 {
        self.rows
    }

    /// The number of columns of the bit matrix.
    pub const fn columns(&self) -> u32 {
        self.columns
    }

    /// The hexadecimal form: the same string as `str(hash)` in imagehash.
    /// The bits are in row order, the first bit is the most significant,
    /// and leading zero bits pad the bits to a multiple of 4.
    pub fn hex(&self) -> &str {
        &self.hex
    }

    /// Returns the bit at the row and the column.
    pub fn bit(&self, row: u32, column: u32) -> bool {
        assert!(row < self.rows && column < self.columns, "bit out of range");
        let bits = u64::from(self.rows) * u64::from(self.columns);
        let padding = self.hex.len() as u64 * 4 - bits;
        let index = padding + u64::from(row) * u64::from(self.columns) + u64::from(column);
        let digit = hex_value(self.hex.as_bytes()[(index / 4) as usize]);
        digit >> (3 - index % 4) & 1 == 1
    }

    /// The number of bits that differ: the Hamming distance, as `a - b` in
    /// imagehash. The hashes must have the same shape, and the same
    /// algorithm when both algorithms are known.
    pub fn distance(&self, other: &Self) -> Result<u32, ImageError> {
        if (self.rows, self.columns) != (other.rows, other.columns) {
            return Err(ImageError::invalid_argument(format!(
                "the hashes have different shapes: {}x{} and {}x{}",
                self.rows, self.columns, other.rows, other.columns
            )));
        }
        if let (Some(a), Some(b)) = (self.algorithm, other.algorithm)
            && a != b
        {
            return Err(ImageError::invalid_argument(format!(
                "the hashes have different algorithms: {a} and {b}"
            )));
        }
        hex_distance(&self.hex, &other.hex)
    }

    /// The number of bits that differ from a hash in hexadecimal form with
    /// the shape of this hash. The padding bits of `hex` must be zero, as in
    /// [`from_hex`](Self::from_hex).
    pub fn distance_to_hex(&self, hex: &str) -> Result<u32, ImageError> {
        let other = Self::from_hex(hex, Some(self.rows), Some(self.columns), None)?;
        hex_distance(&self.hex, &other.hex)
    }
}

impl fmt::Display for ImageHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.hex)
    }
}

fn hex_value(digit: u8) -> u32 {
    char::from(digit).to_digit(16).unwrap_or(0)
}

/// Checks that `hex` has only hexadecimal digits and returns it in
/// lowercase.
fn normalize_hex(hex: &str) -> Result<String, ImageError> {
    if hex.is_empty() || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(ImageError::invalid_argument(format!(
            "\"{hex}\" is not a hash in hexadecimal form"
        )));
    }
    Ok(hex.to_ascii_lowercase())
}

/// The number of bits that differ between two hashes in hexadecimal form.
/// The strings must have the same length. Upper case and lower case digits
/// are equal.
pub fn hex_distance(a: &str, b: &str) -> Result<u32, ImageError> {
    let (a, b) = (normalize_hex(a)?, normalize_hex(b)?);
    if a.len() != b.len() {
        return Err(ImageError::invalid_argument(format!(
            "the hashes have different lengths: {} and {} hexadecimal digits",
            a.len(),
            b.len()
        )));
    }
    Ok(a.bytes()
        .zip(b.bytes())
        .map(|(x, y)| (hex_value(x) ^ hex_value(y)).count_ones())
        .sum())
}

/// `_binary_array_to_hex` of imagehash.
fn to_hex(bits: &[bool]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let digits = bits.len().div_ceil(4);
    let padding = digits * 4 - bits.len();
    let mut hex = String::with_capacity(digits);
    let mut value = 0usize;
    for (index, bit) in std::iter::repeat_n(&false, padding).chain(bits).enumerate() {
        value = value << 1 | usize::from(*bit);
        if index % 4 == 3 {
            hex.push(char::from(DIGITS[value]));
            value = 0;
        }
    }
    hex
}

/// Computes the hash of an image with one algorithm.
pub fn hash_image(image: RawImageRef<'_>, options: &HashOptions) -> Result<ImageHash, ImageError> {
    let mut hashes = hash_image_many(image, std::slice::from_ref(options))?;
    Ok(hashes.remove(0))
}

/// Computes several hashes of an image, in the order of `options`. The
/// function converts the image to grayscale once, counts the colors of
/// `colorhash` once, and resizes the image once for each size that the
/// hashes need.
pub fn hash_image_many(
    image: RawImageRef<'_>,
    options: &[HashOptions],
) -> Result<Vec<ImageHash>, ImageError> {
    let mut plans = Vec::with_capacity(options.len());
    for option in options {
        plans.push(option.plan()?);
    }
    let mut images = Images::new(image);
    let mut out = Vec::with_capacity(options.len());
    for (plan, option) in plans.iter().zip(options) {
        out.push(images.hash(plan, option.algorithm)?);
    }
    Ok(out)
}

/// The grayscale image and its resized copies, made on demand.
struct Images<'a> {
    image: RawImageRef<'a>,
    gray: Option<Gray>,
    resized: Vec<Gray>,
    color: Option<ColorCounts>,
}

impl<'a> Images<'a> {
    fn new(image: RawImageRef<'a>) -> Self {
        Self {
            image,
            gray: None,
            resized: Vec::new(),
            color: None,
        }
    }

    fn gray(&mut self) -> Result<&Gray, ImageError> {
        let image = self.image;
        if self.gray.is_none() {
            self.gray = Some(luma(image)?);
        }
        Ok(self.gray.as_ref().expect("initialized above"))
    }

    fn resized(&mut self, width: usize, height: usize) -> Result<&Gray, ImageError> {
        let index = match self
            .resized
            .iter()
            .position(|image| image.width == width && image.height == height)
        {
            Some(index) => index,
            None => {
                let resized = resize_lanczos(self.gray()?, width, height)?;
                self.resized.push(resized);
                self.resized.len() - 1
            }
        };
        Ok(&self.resized[index])
    }

    fn hash(&mut self, plan: &Plan, algorithm: HashAlgorithm) -> Result<ImageHash, ImageError> {
        let (rows, columns, bits) = match *plan {
            Plan::Average { hash_size } => {
                let n = hash_size as usize;
                let pixels = &self.resized(n, n)?.data;
                let sum: u64 = pixels.iter().map(|&p| u64::from(p)).sum();
                let count = pixels.len() as u64;
                // `pixels > numpy.mean(pixels)`. The sum is exact, and the
                // mean cannot round to an integer that it is not, so the
                // comparison in integers gives the same bits.
                let bits: Vec<bool> = pixels.iter().map(|&p| u64::from(p) * count > sum).collect();
                (n, n, bits)
            }
            Plan::Difference {
                hash_size,
                vertical,
            } => {
                let n = hash_size as usize;
                let bits: Vec<bool> = if vertical {
                    let pixels = &self.resized(n, n + 1)?.data;
                    (0..n * n).map(|i| pixels[i + n] > pixels[i]).collect()
                } else {
                    let pixels = &self.resized(n + 1, n)?.data;
                    (0..n * n)
                        .map(|i| {
                            let (row, column) = (i / n, i % n);
                            pixels[row * (n + 1) + column + 1] > pixels[row * (n + 1) + column]
                        })
                        .collect()
                };
                (n, n, bits)
            }
            Plan::Perceptual {
                hash_size,
                size,
                simple,
            } => {
                let n = hash_size as usize;
                let pixels = &self.resized(size, size)?.data;
                let bits = if simple {
                    perceptual_simple(pixels, size, n)
                } else {
                    perceptual(pixels, size, n)
                };
                (n, n, bits)
            }
            Plan::Wavelet {
                hash_size,
                image_scale,
                wavelet,
                remove_max_haar_ll,
            } => {
                let scale = match image_scale {
                    Some(scale) => scale,
                    None => {
                        let shorter = self.image.width().min(self.image.height());
                        let natural = 1u32 << (31 - shorter.leading_zeros());
                        let scale = natural.max(hash_size);
                        if scale > MAX_HASH_IMAGE_SIZE {
                            return Err(whash_scale_error(
                                self.image.width(),
                                self.image.height(),
                                scale,
                            ));
                        }
                        scale
                    }
                };
                let s = scale as usize;
                let pixels = &self.resized(s, s)?.data;
                let values = wavelet::from_u8(pixels)?;
                let mut data = Array2 {
                    rows: s,
                    columns: s,
                    data: values,
                };
                let ll_max_level = scale.trailing_zeros();
                let level = hash_size.trailing_zeros();
                if remove_max_haar_ll {
                    data = wavelet::remove_haar_ll(data, ll_max_level)?;
                }
                let low = wavelet::approximation(data, wavelet, ll_max_level - level)?;
                let median = numpy::median(&low.data);
                let bits: Vec<bool> = low.data.iter().map(|&value| value > median).collect();
                (low.rows, low.columns, bits)
            }
            Plan::Color { bin_bits } => {
                if self.color.is_none() {
                    let image = self.image;
                    let counts = ColorCounts::new(image, &self.gray()?.data);
                    self.color = Some(counts);
                }
                let bits = self.color.as_ref().expect("counted above").bits(bin_bits);
                (14, bin_bits as usize, bits)
            }
        };
        Ok(ImageHash::from_bits(algorithm, rows, columns, &bits))
    }
}

#[cold]
#[inline(never)]
fn whash_scale_error(width: u32, height: u32, scale: u32) -> ImageError {
    ImageError::invalid_argument(format!(
        "the image scale of whash for this {width}x{height} image is {scale}, \
         which is more than {MAX_HASH_IMAGE_SIZE}; set the image scale"
    ))
}

/// `phash`: `scipy.fftpack.dct` along the columns, then along the rows, and
/// the `n` x `n` low frequencies compared with their median.
fn perceptual(pixels: &[u8], size: usize, n: usize) -> Vec<bool> {
    let dct = Dct2::new(size);
    let mut scratch = vec![0.0; size];
    // The DCT of each column. `columns[c]` holds column c.
    let mut columns: Vec<Vec<f64>> = (0..size)
        .map(|c| (0..size).map(|r| f64::from(pixels[r * size + c])).collect())
        .collect();
    for column in &mut columns {
        dct.run(column, &mut scratch);
    }
    // The DCT of the first n rows.
    let mut low = Vec::with_capacity(n * n);
    let mut row = vec![0.0; size];
    for r in 0..n {
        for (value, column) in row.iter_mut().zip(&columns) {
            *value = column[r];
        }
        dct.run(&mut row, &mut scratch);
        low.extend_from_slice(&row[..n]);
    }
    let median = numpy::median(&low);
    low.iter().map(|&value| value > median).collect()
}

/// `phash_simple`: `scipy.fftpack.dct` along the rows, and the frequencies
/// 1 to n of the first n rows compared with their mean.
fn perceptual_simple(pixels: &[u8], size: usize, n: usize) -> Vec<bool> {
    let dct = Dct2::new(size);
    let mut scratch = vec![0.0; size];
    let mut low = Vec::with_capacity(n * n);
    let mut row = vec![0.0; size];
    for r in 0..n {
        for (value, pixel) in row.iter_mut().zip(&pixels[r * size..(r + 1) * size]) {
            *value = f64::from(*pixel);
        }
        dct.run(&mut row, &mut scratch);
        low.extend_from_slice(&row[1..=n]);
    }
    let mean = numpy::mean_of_rows(&low, n);
    low.iter().map(|&value| value > mean).collect()
}

const CLASS_BLACK: usize = 0;
const CLASS_GRAY: usize = 1;
const CLASS_FAINT: usize = 2;
const CLASS_BRIGHT: usize = 8;
/// A color pixel with a saturation of exactly 170, which is in no bin.
const CLASS_NONE: usize = 14;

/// Block size for branchless SIMD classification in [`count_classes`].
///
/// The vectorized loop does not read the alpha bytes, so the compiler runs at
/// least one pixel of the loop without SIMD. With a fixed length of 257 pixels,
/// 256 pixels use SIMD and one does not, and the compiler does not add loops
/// for other lengths to the code of each SIMD level.
const COLOR_CLASS_BLOCK: usize = 257;

/// Classifies one fixed-size block of pixels. Compiled inside `dispatch!` for
/// each SIMD level without tail copies or scalar histogram updates.
#[inline(always)]
fn classify_block<S: Simd>(
    _simd: S,
    pixels: &[u8; COLOR_CLASS_BLOCK * 4],
    intensities: &[u8; COLOR_CLASS_BLOCK],
    block: &mut [u8; COLOR_CLASS_BLOCK],
) {
    for ((class, &[r, g, b, _]), &intensity) in block
        .iter_mut()
        .zip(pixels.as_chunks::<4>().0)
        .zip(intensities)
    {
        *class = color_class(r, g, b, intensity);
    }
}

/// Counts the class of each pixel of `rgba` in `classes`.
fn count_classes(rgba: &[u8], luma: &[u8], classes: &mut [u64; 256]) {
    let (pixel_blocks, pixel_rest) = rgba.as_chunks::<{ COLOR_CLASS_BLOCK * 4 }>();
    let (luma_blocks, luma_rest) = luma.as_chunks::<COLOR_CLASS_BLOCK>();
    let mut last = ([0u8; COLOR_CLASS_BLOCK * 4], [0u8; COLOR_CLASS_BLOCK]);
    last.0[..pixel_rest.len()].copy_from_slice(pixel_rest);
    last.1[..luma_rest.len()].copy_from_slice(luma_rest);
    let mut block = [0u8; COLOR_CLASS_BLOCK];
    let level = Level::new();
    for index in 0..luma.len().div_ceil(COLOR_CLASS_BLOCK) {
        let (pixels, intensities, len) = match (pixel_blocks.get(index), luma_blocks.get(index)) {
            (Some(pixels), Some(intensities)) => (pixels, intensities, COLOR_CLASS_BLOCK),
            _ => (&last.0, &last.1, luma_rest.len()),
        };
        dispatch!(level, simd => classify_block(simd, pixels, intensities, &mut block));
        for &class in &block[..len] {
            classes[usize::from(class)] += 1;
        }
    }
}

/// The class of a pixel in [`ColorCounts`]. The same as [`hsv_of`] and the
/// checks of `colorhash`, with integers and without branches.
///
/// imagehash compares `trunc(h * 255)` and `trunc(s * 255)` of the HSV
/// conversion of Pillow with integer bounds. For a value `v` that is not
/// negative, `trunc(v) >= n` is `v >= n`. The exact saturation is
/// `cr / maxc`, and the exact hue is `n / (6 * cr)`. When an exact value
/// is not equal to a bound, it differs from the bound by at least
/// `1 / (6 * 255 * 255)`. This is much more than the rounding errors of
/// the `float` and `double` arithmetic of Pillow, so the comparison of the
/// exact value gives the same result. When an exact value is equal to a
/// bound, the value of Pillow is not less than the bound. The comparisons
/// here multiply both sides by the denominators. The test
/// `color_class_matches_the_reference_for_every_color` checks every color.
#[inline(always)]
fn color_class(r: u8, g: u8, b: u8, intensity: u8) -> u8 {
    let (r, g, b) = (i32::from(r), i32::from(g), i32::from(b));
    let maxc = r.max(g).max(b);
    let cr = maxc - r.min(g).min(b);
    // `h * 6 * cr`, with `h` from 0 to 1 as in `rgb2hsv_row`.
    let n = if r == maxc {
        if g >= b { g - b } else { 6 * cr + g - b }
    } else if g == maxc {
        2 * cr + b - r
    } else {
        4 * cr + r - g
    };
    // `h * 255 >= bound` for the bounds of the 6 hue bins.
    let at_least = |bound: i32| u8::from(255 * n >= 6 * cr * bound);
    let bin = at_least(43) + at_least(85) + at_least(128) + at_least(170) + at_least(213);
    // `s * 255 < 170` and `s * 255 >= 171`.
    let class = if 3 * cr < 2 * maxc {
        CLASS_FAINT as u8 + bin
    } else if 255 * cr >= 171 * maxc {
        CLASS_BRIGHT as u8 + bin
    } else {
        CLASS_NONE as u8
    };
    // A gray pixel has a saturation of 0. Otherwise, `s * 255 < 85`.
    let class = if cr == 0 || 3 * cr < maxc {
        CLASS_GRAY as u8
    } else {
        class
    };
    if u32::from(intensity) < 256 / 8 {
        CLASS_BLACK as u8
    } else {
        class
    }
}

/// The pixel counts of `colorhash`, which do not depend on `bin_bits`.
struct ColorCounts {
    pixels: u64,
    black: u64,
    gray: u64,
    colors: u64,
    faint: [u64; 6],
    bright: [u64; 6],
}

impl ColorCounts {
    /// Counts the pixels of `image`. `luma` is the grayscale of the image.
    fn new(image: RawImageRef<'_>, luma: &[u8]) -> Self {
        let mut counts = Self {
            pixels: luma.len() as u64,
            black: 0,
            gray: 0,
            colors: 0,
            faint: [0; 6],
            bright: [0; 6],
        };
        // One count for each value of a byte, so that counting a class
        // needs no bounds check.
        let mut classes = [0u64; 256];
        count_classes(image.data(), luma, &mut classes);
        counts.black = classes[CLASS_BLACK];
        counts.gray = classes[CLASS_GRAY];
        counts
            .faint
            .copy_from_slice(&classes[CLASS_FAINT..CLASS_FAINT + 6]);
        counts
            .bright
            .copy_from_slice(&classes[CLASS_BRIGHT..CLASS_BRIGHT + 6]);
        counts.colors = counts.pixels - counts.black - counts.gray;
        counts
    }

    /// `colorhash`: the bits of 14 values of `bin_bits` bits each.
    fn bits(&self, bin_bits: u32) -> Vec<bool> {
        let pixels = self.pixels as f64;
        let max_value = 1u64 << bin_bits;
        let scaled = |fraction: f64| ((fraction * max_value as f64) as u64).min(max_value - 1);
        let c = self.colors.max(1);
        let mut values = [0u64; 14];
        values[0] = scaled(self.black as f64 / pixels);
        values[1] = scaled(self.gray as f64 / pixels);
        for (slot, count) in values[2..]
            .iter_mut()
            .zip(self.faint.iter().chain(&self.bright))
        {
            let value = ((count * max_value) as f64 / c as f64) as u64;
            *slot = value.min(max_value - 1);
        }
        let mut bits = Vec::with_capacity(14 * bin_bits as usize);
        for value in values {
            for i in 0..bin_bits {
                // `v // 2**(binbits - i - 1) % 2**(binbits - i) > 0`
                bits.push(!(value >> (bin_bits - i - 1)).is_multiple_of(1u64 << (bin_bits - i)));
            }
        }
        bits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raw::PixelFormat;

    /// The class of a pixel, with the branches of imagehash.
    fn reference_class(r: u8, g: u8, b: u8, intensity: u8) -> u8 {
        if u32::from(intensity) < 256 / 8 {
            return CLASS_BLACK as u8;
        }
        let (h, s, _) = hsv_of(r, g, b);
        if u32::from(s) < 256 / 3 {
            return CLASS_GRAY as u8;
        }
        let bin = match h {
            0..=42 => 0,
            43..=84 => 1,
            85..=127 => 2,
            128..=169 => 3,
            170..=212 => 4,
            _ => 5,
        };
        if u32::from(s) < 256 * 2 / 3 {
            CLASS_FAINT as u8 + bin
        } else if u32::from(s) > 256 * 2 / 3 {
            CLASS_BRIGHT as u8 + bin
        } else {
            CLASS_NONE as u8
        }
    }

    #[test]
    fn color_class_matches_the_reference_for_every_color() {
        for r in 0..=255 {
            for g in 0..=255 {
                for b in 0..=255 {
                    let intensity = pillow::luma_of(r, g, b);
                    assert_eq!(
                        color_class(r, g, b, intensity),
                        reference_class(r, g, b, intensity),
                        "{r} {g} {b}"
                    );
                }
            }
        }
    }

    #[test]
    fn writes_hex_like_imagehash() {
        assert_eq!(to_hex(&[true, false, false, false]), "8");
        assert_eq!(to_hex(&[true, false, false, false, true]), "11");
        assert_eq!(to_hex(&[false; 42]), "00000000000");
    }

    #[test]
    fn reads_hex() {
        let hash = ImageHash::from_hex("8000000000000001", None, None, None).unwrap();
        assert_eq!((hash.rows(), hash.columns()), (8, 8));
        assert!(hash.bit(0, 0));
        assert!(hash.bit(7, 7));
        assert!(!hash.bit(3, 3));
        let hash =
            ImageHash::from_hex("00000000E00", None, None, Some(HashAlgorithm::ColorHash)).unwrap();
        assert_eq!((hash.rows(), hash.columns()), (14, 3));
        assert_eq!(hash.hex(), "00000000e00");
        assert!(ImageHash::from_hex("abc", None, None, None).is_err());
        assert!(ImageHash::from_hex("x0", None, None, None).is_err());
        assert!(ImageHash::from_hex("2f", Some(1), Some(5), None).is_err());
        assert!(ImageHash::from_hex("1f", Some(1), Some(5), None).is_ok());
    }

    #[test]
    fn measures_the_distance() {
        assert_eq!(hex_distance("ff00", "0f0F").unwrap(), 8);
        assert!(hex_distance("ff", "fff").is_err());
        let a = ImageHash::from_hex("ff00", None, None, Some(HashAlgorithm::PHash)).unwrap();
        let b = ImageHash::from_hex("ff01", None, None, Some(HashAlgorithm::PHash)).unwrap();
        let c = ImageHash::from_hex("ff01", None, None, Some(HashAlgorithm::DHash)).unwrap();
        assert_eq!(a.distance(&b).unwrap(), 1);
        assert!(a.distance(&c).is_err());
        assert_eq!(a.distance_to_hex("FF03").unwrap(), 2);
        // A 3x3 hash has 3 padding bits, which must be zero.
        let odd = ImageHash::from_hex("000", Some(3), Some(3), None).unwrap();
        assert_eq!(odd.distance_to_hex("001").unwrap(), 1);
        assert!(odd.distance_to_hex("e00").is_err());
    }

    #[test]
    fn checks_the_options() {
        let image = RawImageRef::new(1, 1, PixelFormat::Rgba8, &[0, 0, 0, 255]).unwrap();
        let check = |options: HashOptions| hash_image(image, &options);
        let mut options = HashOptions::new(HashAlgorithm::DHash);
        options.high_freq_factor = Some(4);
        assert!(check(options).is_err());
        let mut options = HashOptions::new(HashAlgorithm::PHash);
        options.hash_size = Some(1);
        assert!(check(options).is_err());
        let mut options = HashOptions::new(HashAlgorithm::PHash);
        options.hash_size = Some(137);
        assert!(check(options).is_err());
        let mut options = HashOptions::new(HashAlgorithm::WHash);
        options.hash_size = Some(12);
        assert!(check(options).is_err());
        let mut options = HashOptions::new(HashAlgorithm::ColorHash);
        options.bin_bits = Some(0);
        assert!(check(options).is_err());
        let mut options = HashOptions::new(HashAlgorithm::WHash);
        options.image_scale = Some(8192);
        assert!(check(options).is_err());
    }

    #[test]
    fn hashes_a_constant_image() {
        let data = vec![128; 40 * 30 * 4];
        let image = RawImageRef::new(40, 30, PixelFormat::Rgba8, &data).unwrap();
        let options: Vec<HashOptions> = HashAlgorithm::ALL
            .iter()
            .map(|&algorithm| HashOptions::new(algorithm))
            .collect();
        let hashes = hash_image_many(image, &options).unwrap();
        let hex: Vec<&str> = hashes.iter().map(ImageHash::hex).collect();
        assert_eq!(
            hex,
            [
                "0000000000000000",
                "8000000000000000",
                "0000000000000000",
                "0000000000000000",
                "0000000000000000",
                "0000000000000000",
                "07000000000",
            ]
        );
    }
}
