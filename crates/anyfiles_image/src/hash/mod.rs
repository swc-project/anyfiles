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

mod compute;
mod dct;
mod numpy;
mod pillow;
mod trig;
mod wavelet;

use std::fmt;

pub use wavelet::Wavelet;

use crate::error::ImageError;
use crate::raw::RawImageRef;
use compute::Images;
#[cfg(test)]
use compute::{CLASS_BLACK, CLASS_BRIGHT, CLASS_FAINT, CLASS_GRAY, CLASS_NONE, color_class};
#[cfg(test)]
use pillow::hsv_of;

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

#[cfg(test)]
mod tests;
