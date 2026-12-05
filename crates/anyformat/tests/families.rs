//! Checks `detect` against the detection samples of each family and against
//! the sample files of the repository.

use std::fs;
use std::path::{Path, PathBuf};

use anyformat::{Family, Format, detect, detect_in};

mod image {
    use anyformat::ImageFormat;
    include!("../../anyformat_image/src/detect_cases.rs");
}

mod video {
    use anyformat::VideoFormat;
    include!("../../anyformat_video/src/detect_cases.rs");
}

mod audio {
    use anyformat::AudioFormat;
    include!("../../anyformat_audio/src/detect_cases.rs");
}

mod font {
    use anyformat::FontFormat;
    include!("../../anyformat_font/src/detect_cases.rs");
}

mod pdf {
    use anyformat_pdf::PdfVersion;
    include!("../../anyformat_pdf/src/detect_cases.rs");
}

mod office {
    use anyformat::OfficeFormat;
    include!("../../anyformat_office/src/detect_cases.rs");
}

/// Returns the detection samples of every family, with the format that the
/// `detect` function of the family returns for them.
fn samples() -> Vec<(Vec<u8>, Format)> {
    let mut samples = Vec::new();
    samples.extend(
        image::detect_cases()
            .into_iter()
            .map(|(data, format)| (data, Format::Image(format))),
    );
    samples.extend(
        video::detect_cases()
            .into_iter()
            .map(|(data, format)| (data, Format::Video(format))),
    );
    samples.extend(
        audio::detect_cases()
            .into_iter()
            .map(|(data, format)| (data, Format::Audio(format))),
    );
    samples.extend(
        font::detect_cases()
            .into_iter()
            .map(|(data, format)| (data, Format::Font(format))),
    );
    samples.extend(
        pdf::detect_cases()
            .into_iter()
            .map(|(data, _)| (data, Format::Pdf(anyformat::PdfFormat::Pdf))),
    );
    samples.extend(
        office::detect_cases()
            .into_iter()
            .map(|(data, format)| (data, Format::Office(format))),
    );
    samples
}

/// Returns the families whose `detect` function identifies `data`.
fn matching_families(data: &[u8]) -> Vec<Family> {
    Family::ALL
        .iter()
        .copied()
        .filter(|family| family.detect(data).is_some())
        .collect()
}

#[test]
fn detects_the_samples_of_each_family() {
    let samples = samples();
    for &family in Family::ALL {
        assert!(
            samples.iter().any(|(_, format)| format.family() == family),
            "no samples of {family}"
        );
    }
    for (data, expected) in &samples {
        let family = expected.family();
        let detected = detect(data);
        assert_eq!(detected, Some(*expected), "{family}/{expected}");
        let detected = detected.unwrap();
        assert_eq!(detected.mime_type(), expected.mime_type());
        assert_eq!(matching_families(data), [family], "{family}/{expected}");
        assert_eq!(detect_in(data, &[family]), Some(*expected));
        let others: Vec<Family> = Family::ALL
            .iter()
            .copied()
            .filter(|&other| other != family)
            .collect();
        assert_eq!(detect_in(data, &others), None, "{family}/{expected}");
    }
}

/// Returns every file in a `fixtures` directory under `dir`.
fn fixture_files(dir: &Path, in_fixtures: bool, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let entry = entry.unwrap();
        let path = entry.path();
        let name = entry.file_name();
        if entry.file_type().unwrap().is_dir() {
            if name == "node_modules" || name == "target" || name.to_string_lossy().starts_with('.')
            {
                continue;
            }
            fixture_files(&path, in_fixtures || name == "fixtures", files);
        } else if in_fixtures {
            files.push(path);
        }
    }
}

#[test]
fn no_fixture_matches_more_than_one_family() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    fixture_files(&root.join("crates"), false, &mut files);
    fixture_files(&root.join("bindings"), false, &mut files);
    assert!(!files.is_empty());
    for path in files {
        let data = fs::read(&path).unwrap();
        let families = matching_families(&data);
        assert!(families.len() <= 1, "{}: {families:?}", path.display());
        let detected = detect(&data);
        assert_eq!(
            detected,
            families.first().and_then(|family| family.detect(&data)),
            "{}",
            path.display()
        );
    }
}
