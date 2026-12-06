//! Checks `detect` against the sample files of the repository.

use std::fs;
use std::path::{Path, PathBuf};

use anyformat::{Family, detect, detect_file, detect_file_in};

/// Returns the families whose `detect` function identifies `data`.
fn matching_families(data: &[u8]) -> Vec<Family> {
    Family::ALL
        .iter()
        .copied()
        .filter(|family| family.detect(data).is_some())
        .collect()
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
        // The file functions read a prefix and give the same result.
        assert_eq!(detect_file(&path).unwrap(), detected, "{}", path.display());
        for &family in Family::ALL {
            assert_eq!(
                detect_file_in(&path, &[family]).unwrap(),
                family.detect(&data),
                "{}: {family}",
                path.display()
            );
        }
    }
}
