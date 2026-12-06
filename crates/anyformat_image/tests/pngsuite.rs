//! Decodes every file of PngSuite.
//!
//! The files whose names start with `x` are corrupted on purpose. The other
//! files are valid.

use std::fs;
use std::path::Path;

use anyformat::source::CountingSource;
use anyformat_image::{
    DecodeOptions, ImageError, ReadInfoOptions, decode, decode_file, decode_source, read_info,
    read_info_file, read_info_source,
};

#[test]
fn decodes_pngsuite() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pngsuite");
    let mut valid = 0;
    let mut corrupted = 0;
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "png") {
            continue;
        }
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        let data = fs::read(&path).unwrap();
        let result = decode(&data, &DecodeOptions::default());
        if name.starts_with('x') {
            corrupted += 1;
            assert!(
                matches!(
                    result,
                    Err(ImageError::Decode { .. } | ImageError::UnsupportedFormat { .. })
                ),
                "{name}: {result:?}"
            );
            continue;
        }
        valid += 1;
        let decoded = result.unwrap_or_else(|error| panic!("{name}: {error}"));
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info, decoded.info, "{name}");
        assert_eq!(
            decoded.image.data().len(),
            info.width as usize * info.height as usize * 4,
            "{name}"
        );
    }
    assert_eq!((valid, corrupted), (162, 14));
}

/// `read_info_source` gives the result of `read_info` on the whole file, and
/// stops at the first `IDAT` chunk.
#[test]
fn reads_info_from_source() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pngsuite");
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "png") {
            continue;
        }
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        let data = fs::read(&path).unwrap();
        let expected = read_info(&data, &ReadInfoOptions::default());
        let mut source = CountingSource::new(data.as_slice());
        let actual = read_info_source(&mut source, &ReadInfoOptions::default()).unwrap();
        assert_eq!(
            format!("{actual:?}"),
            format!("{expected:?}"),
            "{name}: the result differs"
        );
        let actual = read_info_file(&path, &ReadInfoOptions::default()).unwrap();
        assert_eq!(
            format!("{actual:?}"),
            format!("{expected:?}"),
            "{name}: the file result differs"
        );
        if let Some(idat) = data.windows(4).position(|window| window == b"IDAT") {
            // The type of the first IDAT chunk ends at `idat + 4`.
            assert!(
                source.end() <= (idat + 4).max(64) as u64,
                "{name}: read {} bytes, IDAT at {idat}",
                source.end()
            );
        }
    }
}

/// `decode_source` and `decode_file` give the result of `decode` on the whole
/// file.
#[test]
fn decodes_from_source() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pngsuite");
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "png") {
            continue;
        }
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        let data = fs::read(&path).unwrap();
        let options = DecodeOptions::default();
        let expected = decode(&data, &options);
        let actual = decode_source(&mut data.as_slice(), &options).unwrap();
        assert_eq!(actual, expected, "{name}: the result differs");
        let actual = decode_file(&path, &options).unwrap();
        assert_eq!(actual, expected, "{name}: the file result differs");
    }
}
