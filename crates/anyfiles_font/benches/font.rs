//! Benchmarks of font inspection, conversion, and subsetting.

use std::sync::{Arc, LazyLock};

use anyfiles::FontFormat;
use anyfiles_font::{
    AxisSetting, CmapPolicy, FaceSelector, FontFile, FontInfoOptions, OutputFormat, SubsetOptions,
};
use anyfiles_malloc as _;
use divan::{Bencher, black_box};
use font_test_data::{NOTO_SANS_JP_CFF, VAZIRMATN_VAR, ttc::TTC};

fn main() {
    divan::main();
}

#[derive(Clone, Copy, Debug)]
enum Input {
    VariableTtf,
    CffOtf,
    Woff,
    Woff2,
    Ttc,
    Woff2Collection,
}

impl Input {
    const SINGLE: [Self; 4] = [Self::VariableTtf, Self::CffOtf, Self::Woff, Self::Woff2];
    const COLLECTION: [Self; 2] = [Self::Ttc, Self::Woff2Collection];
    const ALL: [Self; 6] = [
        Self::VariableTtf,
        Self::CffOtf,
        Self::Woff,
        Self::Woff2,
        Self::Ttc,
        Self::Woff2Collection,
    ];

    fn data(self) -> &'static FontInput {
        static TTF: LazyLock<FontInput> =
            LazyLock::new(|| repackage(VAZIRMATN_VAR, OutputFormat::Sfnt, FontFormat::Ttf, false));
        static OTF: LazyLock<FontInput> = LazyLock::new(|| {
            repackage(NOTO_SANS_JP_CFF, OutputFormat::Sfnt, FontFormat::Otf, false)
        });
        static WOFF: LazyLock<FontInput> =
            LazyLock::new(|| repackage(VAZIRMATN_VAR, OutputFormat::Woff, FontFormat::Woff, false));
        static WOFF2: LazyLock<FontInput> = LazyLock::new(|| {
            repackage(VAZIRMATN_VAR, OutputFormat::Woff2, FontFormat::Woff2, false)
        });
        static COLLECTION: LazyLock<FontInput> =
            LazyLock::new(|| repackage(TTC, OutputFormat::Sfnt, FontFormat::Ttc, true));
        static WOFF2_COLLECTION: LazyLock<FontInput> =
            LazyLock::new(|| repackage(TTC, OutputFormat::Woff2, FontFormat::Woff2, true));
        match self {
            Self::VariableTtf => &TTF,
            Self::CffOtf => &OTF,
            Self::Woff => &WOFF,
            Self::Woff2 => &WOFF2,
            Self::Ttc => &COLLECTION,
            Self::Woff2Collection => &WOFF2_COLLECTION,
        }
    }
}

struct FontInput {
    bytes: Arc<[u8]>,
    file: FontFile,
}

// Build the containers at startup from sample fonts bundled with font-test-data.
fn repackage(
    seed: &[u8],
    container: OutputFormat,
    format: FontFormat,
    collection: bool,
) -> FontInput {
    let source = FontFile::from_bytes(seed.into()).unwrap();
    let bytes: Arc<[u8]> = source.convert(container, None).unwrap().into();
    let file = FontFile::from_bytes(bytes.clone()).unwrap();
    assert_eq!(file.format(), format);
    assert_eq!(file.face_count(), source.face_count());
    assert_eq!(file.face_count() > 1, collection);
    FontInput { bytes, file }
}

#[divan::bench(name = "font/open", args = Input::ALL)]
fn open(bencher: Bencher, input: Input) {
    let bytes = &input.data().bytes;
    bencher.bench(|| FontFile::from_bytes(black_box(bytes.clone())).unwrap());
}

#[divan::bench(name = "font/info", args = Input::ALL)]
fn info(bencher: Bencher, input: Input) {
    let file = &input.data().file;
    let options = FontInfoOptions::default();
    let info = file.info(&options).unwrap();
    assert!(info.num_glyphs > 1);
    assert!(info.units_per_em > 0);
    bencher.bench(|| black_box(file).info(&options).unwrap());
}

#[divan::bench(name = "font/faces", args = Input::COLLECTION)]
fn faces(bencher: Bencher, input: Input) {
    let file = &input.data().file;
    assert_eq!(file.faces(Some("en")).unwrap().len(), file.face_count());
    bencher.bench(|| black_box(file).faces(Some("en")).unwrap());
}

#[divan::bench(name = "font/coverage", args = Input::SINGLE)]
fn coverage(bencher: Bencher, input: Input) {
    let file = &input.data().file;
    assert!(
        !file
            .coverage(None, CmapPolicy::Unicode)
            .unwrap()
            .ranges
            .is_empty()
    );
    bencher.bench(|| black_box(file).coverage(None, CmapPolicy::Unicode).unwrap());
}

#[divan::bench(name = "font/glyphs", args = [Input::VariableTtf, Input::CffOtf])]
fn glyphs(bencher: Bencher, input: Input) {
    let file = &input.data().file;
    let info = file.info(&FontInfoOptions::default()).unwrap();
    assert_eq!(
        file.glyphs(None, CmapPolicy::Unicode, None, false)
            .unwrap()
            .len(),
        info.num_glyphs as usize
    );
    bencher.bench(|| {
        black_box(file)
            .glyphs(None, CmapPolicy::Unicode, None, false)
            .unwrap()
    });
}

#[divan::bench(name = "font/convert_variable", args = [OutputFormat::Woff, OutputFormat::Woff2])]
fn convert_variable(bencher: Bencher, format: OutputFormat) {
    let file = &Input::VariableTtf.data().file;
    let output = FontFile::from_bytes(file.convert(format, None).unwrap().into()).unwrap();
    let expected = if format == OutputFormat::Woff {
        FontFormat::Woff
    } else {
        FontFormat::Woff2
    };
    assert_eq!(output.format(), expected);
    assert!(
        !output
            .info(&FontInfoOptions::default())
            .unwrap()
            .axes
            .is_empty()
    );
    bencher.bench(|| black_box(file).convert(format, None).unwrap());
}

#[divan::bench(name = "font/unpack_single_face", args = [Input::Woff, Input::Woff2])]
fn unpack_single_face(bencher: Bencher, input: Input) {
    let file = &input.data().file;
    let bytes = file.convert(OutputFormat::Sfnt, None).unwrap();
    let output = FontFile::from_bytes(bytes.into()).unwrap();
    assert_eq!(output.format(), FontFormat::Ttf);
    bencher.bench(|| black_box(file).convert(OutputFormat::Sfnt, None).unwrap());
}

#[divan::bench(name = "font/extract_face", args = Input::COLLECTION)]
fn extract_face(bencher: Bencher, input: Input) {
    let file = &input.data().file;
    let face = FaceSelector::Index(1);
    let bytes = file.convert(OutputFormat::Sfnt, Some(&face)).unwrap();
    let output = FontFile::from_bytes(bytes.into()).unwrap();
    assert_eq!(output.face_count(), 1);
    assert_eq!(
        output.coverage(None, CmapPolicy::Unicode).unwrap().ranges,
        file.coverage(Some(&face), CmapPolicy::Unicode)
            .unwrap()
            .ranges
    );
    bencher.bench(|| {
        black_box(file)
            .convert(OutputFormat::Sfnt, Some(&face))
            .unwrap()
    });
}

#[divan::bench(name = "font/convert_collection")]
fn convert_collection(bencher: Bencher) {
    let file = &Input::Ttc.data().file;
    let output = &Input::Woff2Collection.data().file;
    assert_eq!(file.face_count(), output.face_count());
    bencher.bench(|| black_box(file).convert(OutputFormat::Woff2, None).unwrap());
}

#[divan::bench(name = "font/subset", args = [Input::VariableTtf, Input::CffOtf, Input::Woff2])]
fn subset(bencher: Bencher, input: Input) {
    let file = &input.data().file;
    let coverage = file.coverage(None, CmapPolicy::Unicode).unwrap();
    let mut points: Vec<_> = coverage
        .ranges
        .iter()
        .flat_map(|&(start, end)| start..=end)
        .take(48)
        .collect();
    assert!(points.len() > 1);
    let text = points
        .iter()
        .map(|&point| char::from_u32(point).unwrap())
        .collect();
    let options = SubsetOptions {
        text: Some(text),
        format: Some(OutputFormat::Woff2),
        missing_unicode: Some(anyfiles_font::Missing::Error),
        ..Default::default()
    };
    let output = FontFile::from_bytes(file.subset(&options).unwrap().into()).unwrap();
    assert_eq!(output.format(), FontFormat::Woff2);
    let retained = output.coverage(None, CmapPolicy::Unicode).unwrap();
    points.retain(|point| {
        !retained
            .ranges
            .iter()
            .any(|&(start, end)| (start..=end).contains(point))
    });
    assert!(points.is_empty());
    bencher.bench(|| black_box(file).subset(&options).unwrap());
}

#[divan::bench(name = "font/instantiate_weight")]
fn instantiate_weight(bencher: Bencher) {
    let file = &Input::VariableTtf.data().file;
    let options = SubsetOptions {
        all_glyphs: true,
        axes: [("wght".into(), AxisSetting::Pin(600.0))].into(),
        ..Default::default()
    };
    let output = FontFile::from_bytes(file.subset(&options).unwrap().into()).unwrap();
    let info = output.info(&FontInfoOptions::default()).unwrap();
    assert!(info.axes.is_empty());
    assert_eq!(
        info.num_glyphs,
        file.info(&FontInfoOptions::default()).unwrap().num_glyphs
    );
    bencher.bench(|| black_box(file).subset(&options).unwrap());
}
