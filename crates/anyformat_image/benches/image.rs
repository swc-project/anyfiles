//! Benchmarks of image processing.
//!
//! Run them with `cargo bench -p anyformat_image`. CI runs them on CodSpeed.
//!
//! The inputs are synthetic images that the benchmark makes at startup, so
//! the benchmarks do not need the Git LFS fixtures.

use std::sync::LazyLock;

use anyformat_image::compare::{CompareOptions, compare};
use anyformat_image::hash::{HashAlgorithm, HashOptions, hash_image};
use anyformat_image::jpeg::JpegEncodeOptions;
use anyformat_image::png::PngEncodeOptions;
use anyformat_image::ssim::ssim;
use anyformat_image::{
    DecodeOptions, EncodeOptions, PixelFormat, RawImage, ReadInfoOptions, Rect, ResizeFilter,
    ResizeOptions, crop, decode, encode, read_info, resize,
};
use divan::{Bencher, black_box};

fn main() {
    divan::main();
}

/// The width and the height of the inputs.
const SIZE: u32 = 512;

/// Makes an RGBA image with gradients, shapes, and noise, so that the
/// encoders and the comparisons do work that is close to real images.
/// `seed` changes the noise and moves the shapes.
fn synthetic(seed: u32) -> RawImage {
    let mut data = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    let mut state = 0x9e37_79b9_u32 ^ seed;
    for y in 0..SIZE {
        for x in 0..SIZE {
            // xorshift32
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let noise = (state & 0x0f) as u8;
            let in_circle = {
                let dx = x as i64 - 200 - i64::from(seed);
                let dy = y as i64 - 260;
                dx * dx + dy * dy < 120 * 120
            };
            let in_square = (300..420).contains(&x) && (60..180).contains(&y);
            let (r, g, b) = if in_circle {
                (220, 40, 60)
            } else if in_square {
                (30, 90, 200)
            } else {
                ((x / 2) as u8, (y / 2) as u8, ((x + y) / 4) as u8)
            };
            data.extend([
                r.saturating_add(noise),
                g.saturating_add(noise),
                b.saturating_add(noise),
                255,
            ]);
        }
    }
    RawImage::new(SIZE, SIZE, PixelFormat::Rgba8, data).unwrap()
}

static IMAGE: LazyLock<RawImage> = LazyLock::new(|| synthetic(0));

/// The same scene as [`IMAGE`], with other noise and a moved circle.
static OTHER: LazyLock<RawImage> = LazyLock::new(|| synthetic(7));

static PNG: LazyLock<Vec<u8>> = LazyLock::new(|| encode(IMAGE.as_ref(), &png_options()).unwrap());

static JPEG: LazyLock<Vec<u8>> = LazyLock::new(|| encode(IMAGE.as_ref(), &jpeg_options()).unwrap());

fn png_options() -> EncodeOptions {
    EncodeOptions::Png(PngEncodeOptions::default())
}

fn jpeg_options() -> EncodeOptions {
    EncodeOptions::Jpeg(JpegEncodeOptions::default())
}

/// The encoded inputs of the codec benchmarks.
#[derive(Clone, Copy, Debug)]
enum Encoded {
    Png,
    Jpeg,
}

impl Encoded {
    const ALL: [Self; 2] = [Self::Png, Self::Jpeg];

    fn data(self) -> &'static [u8] {
        match self {
            Self::Png => &PNG,
            Self::Jpeg => &JPEG,
        }
    }
}

#[divan::bench(args = Encoded::ALL)]
fn read_info_bytes(bencher: Bencher, input: Encoded) {
    let data = input.data();
    let options = ReadInfoOptions::default();
    bencher.bench(|| read_info(black_box(data), &options).unwrap());
}

#[divan::bench(args = Encoded::ALL)]
fn decode_bytes(bencher: Bencher, input: Encoded) {
    let data = input.data();
    let options = DecodeOptions::default();
    bencher.bench(|| decode(black_box(data), &options).unwrap());
}

#[divan::bench(args = Encoded::ALL)]
fn encode_image(bencher: Bencher, output: Encoded) {
    let image = IMAGE.as_ref();
    let options = match output {
        Encoded::Png => png_options(),
        Encoded::Jpeg => jpeg_options(),
    };
    bencher.bench(|| encode(black_box(image), &options).unwrap());
}

#[divan::bench(args = ResizeFilter::ALL)]
fn resize_half(bencher: Bencher, filter: &ResizeFilter) {
    let image = IMAGE.as_ref();
    let mut options = ResizeOptions::new(Some(SIZE / 2), None);
    options.filter = *filter;
    bencher.bench(|| resize(black_box(image), &options).unwrap());
}

#[divan::bench]
fn crop_center(bencher: Bencher) {
    let image = IMAGE.as_ref();
    let rect = Rect {
        x: SIZE / 4,
        y: SIZE / 4,
        width: SIZE / 2,
        height: SIZE / 2,
    };
    bencher.bench(|| crop(black_box(image), rect).unwrap());
}

#[divan::bench]
fn compare_with_diff(bencher: Bencher) {
    let (a, b) = (IMAGE.as_ref(), OTHER.as_ref());
    let options = CompareOptions::default();
    let mut output = vec![0; a.data().len()];
    bencher
        .bench_local(|| compare(black_box(a), black_box(b), Some(&mut output), &options).unwrap());
}

#[divan::bench]
fn ssim_mean(bencher: Bencher) {
    let (a, b) = (IMAGE.as_ref(), OTHER.as_ref());
    bencher.bench(|| ssim(black_box(a), black_box(b), false).unwrap());
}

#[divan::bench(args = HashAlgorithm::ALL)]
fn hash(bencher: Bencher, algorithm: &HashAlgorithm) {
    let image = IMAGE.as_ref();
    let options = HashOptions::new(*algorithm);
    bencher.bench(|| hash_image(black_box(image), &options).unwrap());
}
