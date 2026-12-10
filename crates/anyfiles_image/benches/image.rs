//! Benchmarks of image processing.
//!
//! Run them with `cargo bench -p anyfiles_image`. CI runs them on CodSpeed.
//!
//! The inputs are synthetic images that the benchmark makes at startup, so
//! the benchmarks do not need the Git LFS fixtures.

use std::sync::LazyLock;

use anyfiles_image::compare::{
    Algorithm, CompareImagesOptions, CompareOptions, DiffOutput, compare, compare_images,
};
use anyfiles_image::hash::{HashAlgorithm, HashOptions, Wavelet, hash_image};
use anyfiles_image::jpeg::{JpegChromaSubsampling, JpegEncodeColorType, JpegEncodeOptions};
use anyfiles_image::palette::{
    ApplyPaletteOptions, Color, DitherKernel, DitherOptions, MmcqColorSpace, MmcqVariant,
    PaletteAlgorithm, PaletteImage, PaletteOptions, PaletteOutput, PaletteResult, Preset,
    QualityOptions, QuantizeOptions, RgbQuantHistogram, SwatchGenerator, SwatchOptions,
    apply_palette, extract_palette, extract_swatches, quantize,
};
use anyfiles_image::png::{
    PngCompression, PngDecodeOptions, PngEncodeColorType, PngEncodeOptions, PngFilter,
};
use anyfiles_image::ssim::ssim;
use anyfiles_image::{
    DecodeOptions, EncodeOptions, ImageInput, PixelFormat, RawImage, ReadInfoOptions, Rect,
    ResizeFilter, ResizeOptions, alpha_bounds, crop, decode, decode_source, encode, read_info,
    read_info_source, resize,
};
use anyfiles_malloc as _;
use divan::{Bencher, black_box};

fn main() {
    divan::main();
}

/// The width and the height of the inputs.
const SIZE: u32 = 512;

/// Makes an RGBA image with gradients, shapes, and noise, so that the
/// encoders and the comparisons do work that is close to real images.
/// `seed` changes the noise and moves the shapes.
fn synthetic_sized(size: u32, seed: u32) -> RawImage {
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    let mut state = 0x9e37_79b9_u32 ^ seed;
    let cx = i64::from(size) * 200 / 512 + i64::from(seed);
    let cy = i64::from(size) * 260 / 512;
    let radius = i64::from(size) * 120 / 512;
    let sq_x = (size * 300 / 512)..(size * 420 / 512);
    let sq_y = (size * 60 / 512)..(size * 180 / 512);
    for y in 0..size {
        for x in 0..size {
            // xorshift32
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let noise = (state & 0x0f) as u8;
            let in_circle = {
                let dx = i64::from(x) - cx;
                let dy = i64::from(y) - cy;
                dx * dx + dy * dy < radius * radius
            };
            let in_square = sq_x.contains(&x) && sq_y.contains(&y);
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
    RawImage::new(size, size, PixelFormat::Rgba8, data).unwrap()
}

fn synthetic(seed: u32) -> RawImage {
    synthetic_sized(SIZE, seed)
}

/// Makes an RGBA image with a transparent border and semi-transparent shapes.
fn synthetic_alpha(seed: u32) -> RawImage {
    let mut data = synthetic(seed).into_data();
    for y in 0..SIZE {
        for x in 0..SIZE {
            let i = ((y * SIZE + x) * 4) as usize;
            let in_border = !(48..SIZE - 48).contains(&x) || !(64..SIZE - 64).contains(&y);
            data[i + 3] = if in_border {
                0
            } else if (x + y) % 3 == 0 {
                160
            } else {
                255
            };
        }
    }
    RawImage::new(SIZE, SIZE, PixelFormat::Rgba8, data).unwrap()
}

/// Makes an RGBA image with 64 distinct colors, so `PngEncodeColorType::Auto`
/// selects indexed color.
fn synthetic_palette() -> RawImage {
    let mut data = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let index = (((x / 32) ^ (y / 32)) * 4 + ((x / 64) & 3)) & 63;
            let r = ((index & 3) * 85) as u8;
            let g = (((index >> 2) & 3) * 85) as u8;
            let b = (((index >> 4) & 3) * 85) as u8;
            data.extend([r, g, b, 255]);
        }
    }
    RawImage::new(SIZE, SIZE, PixelFormat::Rgba8, data).unwrap()
}

/// Inserts an EXIF APP1 segment with orientation 6 (rotate 90 degrees CW)
/// right after the JPEG SOI marker.
fn inject_jpeg_orientation(jpeg: &[u8]) -> Vec<u8> {
    assert_eq!(&jpeg[..2], b"\xff\xd8");
    let mut app1 = Vec::with_capacity(36);
    app1.extend_from_slice(&[0xff, 0xe1, 0x00, 0x22]);
    app1.extend_from_slice(b"Exif\0\0");
    // Big-endian TIFF header, IFD at offset 8, 1 entry (0x0112 = 6), next IFD 0.
    app1.extend_from_slice(b"MM\0*\0\0\0\x08\0\x01");
    app1.extend_from_slice(&[
        0x01, 0x12, 0x00, 0x03, 0x00, 0x00, 0x00, 0x01, 0x00, 0x06, 0, 0,
    ]);
    app1.extend_from_slice(&[0, 0, 0, 0]);
    let mut out = Vec::with_capacity(jpeg.len() + app1.len());
    out.extend_from_slice(&jpeg[..2]);
    out.extend_from_slice(&app1);
    out.extend_from_slice(&jpeg[2..]);
    out
}

static IMAGE: LazyLock<RawImage> = LazyLock::new(|| synthetic(0));

/// The same scene as [`IMAGE`], with other noise and a moved circle.
static OTHER: LazyLock<RawImage> = LazyLock::new(|| synthetic(7));

/// Nearly identical to [`IMAGE`]: small per-channel deltas that stay within
/// pixelmatch's default threshold, exercising the SIMD pre-filter.
static NEAR_IDENTICAL: LazyLock<RawImage> = LazyLock::new(|| {
    let mut data = IMAGE.data().to_vec();
    for (i, pixel) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        if i % 2 == 0 {
            pixel[0] = pixel[0].saturating_add(1);
            pixel[1] = pixel[1].saturating_sub(1);
        }
    }
    RawImage::new(SIZE, SIZE, PixelFormat::Rgba8, data).unwrap()
});

static ALPHA_IMAGE: LazyLock<RawImage> = LazyLock::new(|| synthetic_alpha(0));

static ALPHA_OTHER: LazyLock<RawImage> = LazyLock::new(|| synthetic_alpha(7));

static PALETTE_IMAGE: LazyLock<RawImage> = LazyLock::new(synthetic_palette);

/// A 128x128 image for single-threaded SSIM and upscaling benchmarks.
static SMALL_IMAGE: LazyLock<RawImage> = LazyLock::new(|| synthetic_sized(128, 0));

static SMALL_OTHER: LazyLock<RawImage> = LazyLock::new(|| synthetic_sized(128, 7));

static IGNORE_MASK: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut mask = vec![0u8; (SIZE * SIZE) as usize];
    for y in 0..SIZE / 2 {
        for x in 0..SIZE / 2 {
            mask[(y * SIZE + x) as usize] = 1;
        }
    }
    mask
});

static PNG: LazyLock<Vec<u8>> = LazyLock::new(|| encode(IMAGE.as_ref(), &png_options()).unwrap());

static OTHER_PNG: LazyLock<Vec<u8>> =
    LazyLock::new(|| encode(OTHER.as_ref(), &png_options()).unwrap());

static JPEG: LazyLock<Vec<u8>> = LazyLock::new(|| encode(IMAGE.as_ref(), &jpeg_options()).unwrap());

static PNG_RGB: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut options = PngEncodeOptions::default();
    options.color_type = Some(PngEncodeColorType::Rgb);
    encode(IMAGE.as_ref(), &EncodeOptions::Png(options)).unwrap()
});

static PNG_GRAY: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut options = PngEncodeOptions::default();
    options.color_type = Some(PngEncodeColorType::Gray);
    encode(IMAGE.as_ref(), &EncodeOptions::Png(options)).unwrap()
});

static PNG_GRAY_ALPHA: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut options = PngEncodeOptions::default();
    options.color_type = Some(PngEncodeColorType::GrayAlpha);
    encode(ALPHA_IMAGE.as_ref(), &EncodeOptions::Png(options)).unwrap()
});

static PNG_INDEXED: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut options = PngEncodeOptions::default();
    options.color_type = Some(PngEncodeColorType::Auto);
    let data = encode(PALETTE_IMAGE.as_ref(), &EncodeOptions::Png(options)).unwrap();
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert!(matches!(
        info.details,
        anyfiles_image::FormatDetails::Png(ref details)
            if details.color_type == anyfiles_image::png::PngColorType::Indexed
    ));
    data
});

static JPEG_PROGRESSIVE: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut options = JpegEncodeOptions::default();
    options.progressive = true;
    encode(IMAGE.as_ref(), &EncodeOptions::Jpeg(options)).unwrap()
});

static JPEG_GRAY: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut options = JpegEncodeOptions::default();
    options.color_type = JpegEncodeColorType::Gray;
    encode(IMAGE.as_ref(), &EncodeOptions::Jpeg(options)).unwrap()
});

static JPEG_444: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut options = JpegEncodeOptions::default();
    options.chroma_subsampling = JpegChromaSubsampling::Ratio444;
    encode(IMAGE.as_ref(), &EncodeOptions::Jpeg(options)).unwrap()
});

static JPEG_ORIENTED: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let data = inject_jpeg_orientation(&JPEG);
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.orientation, 6);
    data
});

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

/// Additional PNG decode inputs covering different color types and decode modes.
#[derive(Clone, Copy, Debug)]
enum PngDecodeVariant {
    Rgb,
    Gray,
    GrayAlpha,
    Indexed,
    NoCrc,
}

impl PngDecodeVariant {
    const ALL: [Self; 5] = [
        Self::Rgb,
        Self::Gray,
        Self::GrayAlpha,
        Self::Indexed,
        Self::NoCrc,
    ];

    fn data(self) -> &'static [u8] {
        match self {
            Self::Rgb => &PNG_RGB,
            Self::Gray => &PNG_GRAY,
            Self::GrayAlpha => &PNG_GRAY_ALPHA,
            Self::Indexed => &PNG_INDEXED,
            Self::NoCrc => &PNG,
        }
    }

    fn options(self) -> DecodeOptions {
        let mut options = DecodeOptions::default();
        if matches!(self, Self::NoCrc) {
            options.png = PngDecodeOptions::default();
            options.png.check_crc = false;
        }
        options
    }
}

/// Additional JPEG decode inputs covering progressive, grayscale, 4:4:4, and EXIF orientation.
#[derive(Clone, Copy, Debug)]
enum JpegDecodeVariant {
    Progressive,
    Gray,
    Ratio444,
    Oriented,
}

impl JpegDecodeVariant {
    const ALL: [Self; 4] = [
        Self::Progressive,
        Self::Gray,
        Self::Ratio444,
        Self::Oriented,
    ];

    fn data(self) -> &'static [u8] {
        match self {
            Self::Progressive => &JPEG_PROGRESSIVE,
            Self::Gray => &JPEG_GRAY,
            Self::Ratio444 => &JPEG_444,
            Self::Oriented => &JPEG_ORIENTED,
        }
    }
}

/// JPEG encode variants covering subsampling, progressive coding, grayscale, and alpha flattening.
#[derive(Clone, Copy, Debug)]
enum JpegEncodeVariant {
    Baseline422,
    Baseline444,
    Progressive,
    Gray,
    AlphaFlatten,
}

impl JpegEncodeVariant {
    const ALL: [Self; 5] = [
        Self::Baseline422,
        Self::Baseline444,
        Self::Progressive,
        Self::Gray,
        Self::AlphaFlatten,
    ];

    fn image(self) -> anyfiles_image::RawImageRef<'static> {
        match self {
            Self::AlphaFlatten => ALPHA_IMAGE.as_ref(),
            _ => IMAGE.as_ref(),
        }
    }

    fn options(self) -> EncodeOptions {
        let mut options = JpegEncodeOptions::default();
        match self {
            Self::Baseline422 => options.chroma_subsampling = JpegChromaSubsampling::Ratio422,
            Self::Baseline444 => options.chroma_subsampling = JpegChromaSubsampling::Ratio444,
            Self::Progressive => options.progressive = true,
            Self::Gray => options.color_type = JpegEncodeColorType::Gray,
            Self::AlphaFlatten => options.background = Some([240, 240, 240]),
        }
        EncodeOptions::Jpeg(options)
    }
}

#[divan::bench(name = "image/read_info_bytes", args = Encoded::ALL)]
fn read_info_bytes(bencher: Bencher, input: Encoded) {
    let data = input.data();
    let options = ReadInfoOptions::default();
    bencher.bench(|| read_info(black_box(data), &options).unwrap());
}

#[divan::bench(name = "image/read_info_source_bytes", args = Encoded::ALL)]
fn read_info_source_bytes(bencher: Bencher, input: Encoded) {
    let data = input.data();
    let options = ReadInfoOptions::default();
    bencher.bench(|| {
        let mut slice = black_box(data);
        read_info_source(&mut slice, &options).unwrap().unwrap()
    });
}

#[divan::bench(name = "image/decode_bytes", args = Encoded::ALL)]
fn decode_bytes(bencher: Bencher, input: Encoded) {
    let data = input.data();
    let options = DecodeOptions::default();
    bencher.bench(|| decode(black_box(data), &options).unwrap());
}

#[divan::bench(name = "image/decode_source_bytes", args = Encoded::ALL)]
fn decode_source_bytes(bencher: Bencher, input: Encoded) {
    let data = input.data();
    let options = DecodeOptions::default();
    let mut source = data;
    let decoded = decode_source(&mut source, &options).unwrap().unwrap();
    assert_eq!(decoded.image.width(), SIZE);
    assert_eq!(decoded.image.height(), SIZE);
    bencher.bench(|| {
        decode_source(&mut black_box(data), &options)
            .unwrap()
            .unwrap()
    });
}

#[divan::bench(name = "image/decode_png_variant", args = PngDecodeVariant::ALL)]
fn decode_png_variant(bencher: Bencher, variant: PngDecodeVariant) {
    let data = variant.data();
    let options = variant.options();
    bencher.bench(|| decode(black_box(data), &options).unwrap());
}

#[divan::bench(name = "image/decode_jpeg_variant", args = JpegDecodeVariant::ALL)]
fn decode_jpeg_variant(bencher: Bencher, variant: JpegDecodeVariant) {
    let data = variant.data();
    let options = DecodeOptions::default();
    bencher.bench(|| decode(black_box(data), &options).unwrap());
}

#[divan::bench(name = "image/encode", args = Encoded::ALL)]
fn encode_image(bencher: Bencher, output: Encoded) {
    let image = IMAGE.as_ref();
    let options = match output {
        Encoded::Png => png_options(),
        Encoded::Jpeg => jpeg_options(),
    };
    bencher.bench(|| encode(black_box(image), &options).unwrap());
}

#[divan::bench(name = "image/encode_png_compression", args = PngCompression::ALL)]
fn encode_png_compression(bencher: Bencher, compression: &PngCompression) {
    let image = IMAGE.as_ref();
    let mut options = PngEncodeOptions::default();
    options.compression = *compression;
    let options = EncodeOptions::Png(options);
    bencher.bench(|| encode(black_box(image), &options).unwrap());
}

/// Isolates PNG scanline filtering by pairing each filter with `PngCompression::None`.
#[divan::bench(name = "image/encode_png_filter", args = PngFilter::ALL)]
fn encode_png_filter(bencher: Bencher, filter: &PngFilter) {
    let image = IMAGE.as_ref();
    let mut options = PngEncodeOptions::default();
    options.compression = PngCompression::None;
    options.filter = Some(*filter);
    let options = EncodeOptions::Png(options);
    bencher.bench(|| encode(black_box(image), &options).unwrap());
}

#[divan::bench(name = "image/encode_png_color_type", args = PngEncodeColorType::ALL)]
fn encode_png_color_type(bencher: Bencher, color_type: &PngEncodeColorType) {
    let image = match color_type {
        PngEncodeColorType::Auto | PngEncodeColorType::Indexed => PALETTE_IMAGE.as_ref(),
        _ => ALPHA_IMAGE.as_ref(),
    };
    let mut options = PngEncodeOptions::default();
    options.compression = PngCompression::Fastest;
    options.color_type = Some(*color_type);
    let options = EncodeOptions::Png(options);
    bencher.bench(|| encode(black_box(image), &options).unwrap());
}

/// Measures the indexed PNG writer for palettes that use packed scanlines.
#[divan::bench(name = "image/encode_indexed_png", args = [2u8, 4, 16])]
fn encode_indexed_png(bencher: Bencher, colors: u8) {
    let width = SIZE + 1;
    let palette = (0..colors).map(|i| Color::rgb(i, 255 - i, 0)).collect();
    let data = (0..width * SIZE)
        .map(|i| ((i + i / 7) % u32::from(colors)) as u8)
        .collect();
    let image = anyfiles_image::palette::IndexedImage::new(width, SIZE, palette, data).unwrap();
    let mut png = PngEncodeOptions::default();
    png.compression = PngCompression::None;
    png.filter = Some(PngFilter::None);
    let options = EncodeOptions::Png(png);
    bencher.bench(|| anyfiles_image::encode_indexed(black_box(&image), &options).unwrap());
}

#[divan::bench(name = "image/encode_jpeg_variant", args = JpegEncodeVariant::ALL)]
fn encode_jpeg_variant(bencher: Bencher, variant: JpegEncodeVariant) {
    let image = variant.image();
    let options = variant.options();
    bencher.bench(|| encode(black_box(image), &options).unwrap());
}

#[divan::bench(name = "image/resize_half", args = ResizeFilter::ALL)]
fn resize_half(bencher: Bencher, filter: &ResizeFilter) {
    let image = IMAGE.as_ref();
    let mut options = ResizeOptions::new(Some(SIZE / 2), None);
    options.filter = *filter;
    bencher.bench(|| resize(black_box(image), &options).unwrap());
}

#[divan::bench(name = "image/resize_non_integer", args = ResizeFilter::ALL)]
fn resize_non_integer(bencher: Bencher, filter: &ResizeFilter) {
    let image = IMAGE.as_ref();
    let mut options = ResizeOptions::new(Some(300), Some(200));
    options.filter = *filter;
    bencher.bench(|| resize(black_box(image), &options).unwrap());
}

#[divan::bench(name = "image/resize_up", args = ResizeFilter::ALL)]
fn resize_up(bencher: Bencher, filter: &ResizeFilter) {
    let image = SMALL_IMAGE.as_ref();
    let mut options = ResizeOptions::new(Some(SIZE), Some(SIZE));
    options.filter = *filter;
    bencher.bench(|| resize(black_box(image), &options).unwrap());
}

#[divan::bench(name = "image/crop_center")]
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

#[divan::bench(name = "image/alpha_bounds_border")]
fn alpha_bounds_border(bencher: Bencher) {
    let image = ALPHA_IMAGE.as_ref();
    let expected = alpha_bounds(image, 1).unwrap();
    assert_eq!(expected.x, 48);
    assert_eq!(expected.y, 64);
    bencher.bench(|| alpha_bounds(black_box(image), 1));
}

#[divan::bench(name = "image/compare_with_diff")]
fn compare_with_diff(bencher: Bencher) {
    let (a, b) = (IMAGE.as_ref(), OTHER.as_ref());
    let options = CompareOptions::default();
    let mut output = vec![0; a.data().len()];
    bencher
        .bench_local(|| compare(black_box(a), black_box(b), Some(&mut output), &options).unwrap());
}

#[divan::bench(name = "image/compare_algorithm", args = Algorithm::ALL)]
fn compare_algorithm(bencher: Bencher, algorithm: &Algorithm) {
    let (a, b) = (IMAGE.as_ref(), OTHER.as_ref());
    let mut options = CompareOptions::default();
    options.algorithm = *algorithm;
    let mut output = vec![0; a.data().len()];
    bencher
        .bench_local(|| compare(black_box(a), black_box(b), Some(&mut output), &options).unwrap());
}

#[divan::bench(name = "image/compare_count_only", args = Algorithm::ALL)]
fn compare_count_only(bencher: Bencher, algorithm: &Algorithm) {
    let (a, b) = (IMAGE.as_ref(), OTHER.as_ref());
    let mut options = CompareOptions::default();
    options.algorithm = *algorithm;
    bencher.bench(|| compare(black_box(a), black_box(b), None, &options).unwrap());
}

#[divan::bench(name = "image/compare_identical", args = Algorithm::ALL)]
fn compare_identical(bencher: Bencher, algorithm: &Algorithm) {
    let image = IMAGE.as_ref();
    let mut options = CompareOptions::default();
    options.algorithm = *algorithm;
    bencher.bench(|| compare(black_box(image), black_box(image), None, &options).unwrap());
}

#[divan::bench(name = "image/compare_near_identical", args = Algorithm::ALL)]
fn compare_near_identical(bencher: Bencher, algorithm: &Algorithm) {
    let (a, b) = (IMAGE.as_ref(), NEAR_IDENTICAL.as_ref());
    let mut options = CompareOptions::default();
    options.algorithm = *algorithm;
    let result = compare(a, b, None, &options).unwrap();
    assert_eq!(result.diff_pixels, 0);
    bencher.bench(|| compare(black_box(a), black_box(b), None, &options).unwrap());
}

#[divan::bench(name = "image/compare_with_window")]
fn compare_with_window(bencher: Bencher) {
    let (a, b) = (IMAGE.as_ref(), OTHER.as_ref());
    let mut options = CompareOptions::default();
    options.window_size = Some(16);
    let result = compare(a, b, None, &options).unwrap();
    assert!(result.window_diff_pixels.unwrap() > 0);
    bencher.bench(|| compare(black_box(a), black_box(b), None, &options).unwrap());
}

#[divan::bench(name = "image/compare_include_aa")]
fn compare_include_aa(bencher: Bencher) {
    let (a, b) = (IMAGE.as_ref(), OTHER.as_ref());
    let mut options = CompareOptions::default();
    options.include_aa = true;
    bencher.bench(|| compare(black_box(a), black_box(b), None, &options).unwrap());
}

#[divan::bench(name = "image/compare_with_ignore_mask")]
fn compare_with_ignore_mask(bencher: Bencher) {
    let (a, b) = (IMAGE.as_ref(), OTHER.as_ref());
    let mut options = CompareOptions::default();
    options.ignore_mask = Some(&IGNORE_MASK);
    bencher.bench(|| compare(black_box(a), black_box(b), None, &options).unwrap());
}

#[divan::bench(name = "image/compare_alpha_checkerboard", args = [true, false])]
fn compare_alpha_checkerboard(bencher: Bencher, checkerboard: bool) {
    let (a, b) = (ALPHA_IMAGE.as_ref(), ALPHA_OTHER.as_ref());
    let mut options = CompareOptions::default();
    options.checkerboard = checkerboard;
    bencher.bench(|| compare(black_box(a), black_box(b), None, &options).unwrap());
}

#[divan::bench(name = "image/compare_encoded_identical", args = Encoded::ALL)]
fn compare_encoded_identical(bencher: Bencher, input: Encoded) {
    let data = input.data();
    let copy = data.to_vec();
    let a = ImageInput::Encoded(data);
    let b = ImageInput::Encoded(&copy);
    let options = CompareImagesOptions::default();
    let result = compare_images(a, b, &options).unwrap();
    assert_eq!(result.result.diff_pixels, 0);
    assert_eq!(result.result.width, SIZE);
    bencher.bench(|| compare_images(black_box(a), black_box(b), &options).unwrap());
}

#[divan::bench(name = "image/compare_encoded_with_png_diff")]
fn compare_encoded_with_png_diff(bencher: Bencher) {
    let a = ImageInput::Encoded(&PNG);
    let b = ImageInput::Encoded(&OTHER_PNG);
    let mut options = CompareImagesOptions::default();
    options.diff = DiffOutput::Encoded(png_options());
    let result = compare_images(a, b, &options).unwrap();
    assert!(result.result.diff_pixels > 0);
    let diff = result.diff_encoded.unwrap();
    assert_eq!(
        read_info(&diff, &ReadInfoOptions::default()).unwrap().width,
        SIZE
    );
    bencher.bench(|| compare_images(black_box(a), black_box(b), &options).unwrap());
}

#[divan::bench(name = "image/ssim_mean")]
fn ssim_mean(bencher: Bencher) {
    let (a, b) = (IMAGE.as_ref(), OTHER.as_ref());
    bencher.bench(|| ssim(black_box(a), black_box(b), false).unwrap());
}

#[divan::bench(name = "image/ssim_with_map")]
fn ssim_with_map(bencher: Bencher) {
    let (a, b) = (IMAGE.as_ref(), OTHER.as_ref());
    bencher.bench(|| ssim(black_box(a), black_box(b), true).unwrap());
}

#[divan::bench(name = "image/ssim_with_alpha")]
fn ssim_with_alpha(bencher: Bencher) {
    let (a, b) = (ALPHA_IMAGE.as_ref(), ALPHA_OTHER.as_ref());
    bencher.bench(|| ssim(black_box(a), black_box(b), false).unwrap());
}

#[divan::bench(name = "image/ssim_small_single_thread")]
fn ssim_small_single_thread(bencher: Bencher) {
    let (a, b) = (SMALL_IMAGE.as_ref(), SMALL_OTHER.as_ref());
    bencher.bench(|| ssim(black_box(a), black_box(b), false).unwrap());
}

#[divan::bench(name = "image/hash", args = HashAlgorithm::ALL)]
fn hash(bencher: Bencher, algorithm: &HashAlgorithm) {
    let image = IMAGE.as_ref();
    let options = HashOptions::new(*algorithm);
    bencher.bench(|| hash_image(black_box(image), &options).unwrap());
}

#[divan::bench(name = "image/hash_whash_wavelet", args = Wavelet::ALL)]
fn hash_whash_wavelet(bencher: Bencher, wavelet: &Wavelet) {
    let image = IMAGE.as_ref();
    let mut options = HashOptions::new(HashAlgorithm::WHash);
    options.wavelet = Some(*wavelet);
    bencher.bench(|| hash_image(black_box(image), &options).unwrap());
}

#[divan::bench(name = "image/hash_phash_16")]
fn hash_phash_16(bencher: Bencher) {
    let image = IMAGE.as_ref();
    let mut options = HashOptions::new(HashAlgorithm::PHash);
    options.hash_size = Some(16);
    bencher.bench(|| hash_image(black_box(image), &options).unwrap());
}

#[divan::bench(name = "image/hash_colorhash_bin4")]
fn hash_colorhash_bin4(bencher: Bencher) {
    let image = IMAGE.as_ref();
    let mut options = HashOptions::new(HashAlgorithm::ColorHash);
    options.bin_bits = Some(4);
    bencher.bench(|| hash_image(black_box(image), &options).unwrap());
}

fn raw_palette_input(image: &RawImage) -> PaletteImage<'_> {
    PaletteImage::Raw {
        image: image.as_ref(),
        png_color_type: None,
    }
}

#[divan::bench(name = "image/palette_extract_preset", args = Preset::ALL)]
fn palette_extract_preset(bencher: Bencher, preset: &Preset) {
    // Keep the many-color input small enough for pairwise color clustering.
    let images = [raw_palette_input(&SMALL_IMAGE)];
    let options = PaletteOptions {
        preset: Some(*preset),
        ..Default::default()
    };
    assert!(!extract_palette(&images, &options).unwrap().is_empty());
    bencher.bench(|| extract_palette(black_box(&images), &options).unwrap());
}

const PALETTE_ALGORITHMS: [PaletteAlgorithm; 9] = [
    PaletteAlgorithm::Wu { bits: 5 },
    PaletteAlgorithm::Mmcq {
        variant: MmcqVariant::Colorthief,
        color_space: MmcqColorSpace::Oklch,
    },
    PaletteAlgorithm::NeuQuant,
    PaletteAlgorithm::NeuQuantFloat,
    PaletteAlgorithm::RgbQuant {
        histogram: RgbQuantHistogram::MinPop,
    },
    PaletteAlgorithm::MaxCoverage,
    PaletteAlgorithm::Colorgram,
    PaletteAlgorithm::Octree,
    PaletteAlgorithm::Exact,
];

#[divan::bench(name = "image/palette_extract_algorithm", args = PALETTE_ALGORITHMS)]
fn palette_extract_algorithm(bencher: Bencher, algorithm: PaletteAlgorithm) {
    let image = if algorithm == PaletteAlgorithm::Exact {
        &*PALETTE_IMAGE
    } else {
        &*SMALL_IMAGE
    };
    let images = [raw_palette_input(image)];
    let options = PaletteOptions {
        algorithm: Some(algorithm),
        colors: Some(64),
        ..Default::default()
    };
    let palette = extract_palette(&images, &options).unwrap();
    assert!(!palette.is_empty() && palette.len() <= 64);
    bencher.bench(|| extract_palette(black_box(&images), &options).unwrap());
}

#[divan::bench(name = "image/palette_extract_swatches", args = ["node-vibrant", "colorthief3"])]
fn palette_extract_swatches(bencher: Bencher, generator: &str) {
    let images = [raw_palette_input(&IMAGE)];
    let options = SwatchOptions {
        generator: match generator {
            "node-vibrant" => SwatchGenerator::default(),
            "colorthief3" => SwatchGenerator::Colorthief3,
            _ => unreachable!(),
        },
        ..Default::default()
    };
    assert!(
        extract_swatches(&images, &options)
            .unwrap()
            .iter()
            .any(Option::is_some)
    );
    bencher.bench(|| extract_swatches(black_box(&images), &options).unwrap());
}

fn indexed_output(result: PaletteResult) -> anyfiles_image::palette::IndexedImage {
    let PaletteResult::Indexed(image) = result else {
        panic!("expected an indexed image");
    };
    image
}

#[divan::bench(name = "image/palette_apply", args = [
    DitherKernel::None,
    DitherKernel::FloydSteinberg,
    DitherKernel::Atkinson,
    DitherKernel::Riemersma,
])]
fn palette_apply(bencher: Bencher, kernel: DitherKernel) {
    let image = raw_palette_input(&IMAGE);
    let palette: Vec<Color> = extract_palette(
        &[image],
        &PaletteOptions {
            colors: Some(32),
            ..Default::default()
        },
    )
    .unwrap()
    .into_iter()
    .map(|entry| entry.color)
    .collect();
    let options = ApplyPaletteOptions {
        dither: Some(DitherOptions::kernel(kernel)),
        ..Default::default()
    };
    let result = indexed_output(apply_palette(image, &palette, &options).unwrap());
    assert_eq!(result.data().len(), (SIZE * SIZE) as usize);
    assert_eq!(result.palette().len(), palette.len());
    bencher.bench(|| apply_palette(black_box(image), black_box(&palette), &options).unwrap());
}

#[divan::bench(name = "image/palette_quantize_indexed", args = [Preset::Gifenc, Preset::ImageQ, Preset::Pillow])]
fn palette_quantize_indexed(bencher: Bencher, preset: Preset) {
    let image = raw_palette_input(&SMALL_IMAGE);
    let options = QuantizeOptions {
        palette: PaletteOptions {
            preset: Some(preset),
            colors: Some(32),
            ..Default::default()
        },
        ..Default::default()
    };
    let result = indexed_output(quantize(image, &options).unwrap());
    assert_eq!(result.width(), SMALL_IMAGE.width());
    assert!(!result.palette().is_empty() && result.palette().len() <= 32);
    bencher.bench(|| quantize(black_box(image), &options).unwrap());
}

#[divan::bench(name = "image/palette_quantize_png")]
fn palette_quantize_png(bencher: Bencher) {
    let image = PaletteImage::Encoded(&PNG);
    let options = QuantizeOptions {
        palette: PaletteOptions {
            preset: Some(Preset::Pillow),
            colors: Some(64),
            ..Default::default()
        },
        output: PaletteOutput::Encoded(png_options()),
        ..Default::default()
    };
    let PaletteResult::Encoded(data) = quantize(image, &options).unwrap() else {
        panic!("expected an encoded image");
    };
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!((info.width, info.height), (SIZE, SIZE));
    assert!(matches!(
        info.details,
        anyfiles_image::FormatDetails::Png(details)
            if details.color_type == anyfiles_image::png::PngColorType::Indexed
    ));
    bencher.bench(|| quantize(black_box(image), &options).unwrap());
}

#[divan::bench(name = "image/palette_quantize_to_target_quality")]
fn palette_quantize_to_target_quality(bencher: Bencher) {
    let image = raw_palette_input(&SMALL_IMAGE);
    let options = QuantizeOptions {
        palette: PaletteOptions {
            colors: Some(32),
            ..Default::default()
        },
        quality: Some(QualityOptions {
            min: 0.0,
            target: 70.0,
        }),
        ..Default::default()
    };
    let result = indexed_output(quantize(image, &options).unwrap());
    assert!(result.quality().unwrap() >= 70.0);
    assert!(result.palette().len() < 32);
    bencher.bench(|| quantize(black_box(image), &options).unwrap());
}
