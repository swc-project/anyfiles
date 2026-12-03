//! Decodes every file of PngSuite.
//!
//! The files whose names start with `x` are corrupted on purpose. The other
//! files are valid.

use std::fs;
use std::path::Path;

use anyformat_image::{DecodeOptions, ImageError, ReadInfoOptions, decode, read_info};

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
