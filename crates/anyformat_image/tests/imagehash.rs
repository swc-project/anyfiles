//! Compares the hashes with the results of imagehash 4.3.2. The fixtures and
//! the script that makes them are in `tests/fixtures/imagehash`.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyformat_image::hash::{HashAlgorithm, HashOptions, Wavelet, hash_image_many};
use anyformat_image::{DecodeOptions, decode};

struct Case {
    line: String,
    options: HashOptions,
    rows: u32,
    columns: u32,
    hex: String,
}

fn parse_options(algorithm: &str, text: &str) -> HashOptions {
    let algorithm = HashAlgorithm::from_name(algorithm).expect("known algorithm");
    let mut options = HashOptions::new(algorithm);
    if text == "-" {
        return options;
    }
    for pair in text.split(';') {
        let (key, value) = pair.split_once('=').expect("key=value");
        match key {
            "hash_size" => options.hash_size = Some(value.parse().unwrap()),
            "highfreq_factor" => options.high_freq_factor = Some(value.parse().unwrap()),
            "image_scale" => options.image_scale = Some(value.parse().unwrap()),
            "mode" => options.wavelet = Some(Wavelet::from_name(value).unwrap()),
            "remove_max_haar_ll" => options.remove_max_haar_ll = Some(value == "True"),
            "binbits" => options.bin_bits = Some(value.parse().unwrap()),
            _ => panic!("unknown option {key}"),
        }
    }
    options
}

#[test]
fn matches_imagehash() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/imagehash");
    let text = fs::read_to_string(dir.join("cases.tsv")).unwrap();
    let mut files: BTreeMap<String, Vec<Case>> = BTreeMap::new();
    for line in text.lines().filter(|line| !line.starts_with('#')) {
        let fields: Vec<&str> = line.split('\t').collect();
        let [file, algorithm, options, rows, columns, hex] = fields[..] else {
            panic!("bad line: {line}");
        };
        files.entry(file.to_owned()).or_default().push(Case {
            line: line.to_owned(),
            options: parse_options(algorithm, options),
            rows: rows.parse().unwrap(),
            columns: columns.parse().unwrap(),
            hex: hex.to_owned(),
        });
    }
    assert!(files.len() >= 10);

    let mut failures = Vec::new();
    for (file, cases) in &files {
        let data = fs::read(dir.join(file)).unwrap();
        assert!(
            !data.starts_with(b"version https://git-lfs"),
            "run `git lfs pull` to get {file}"
        );
        let image = decode(&data, &DecodeOptions::default()).unwrap().image;
        let options: Vec<HashOptions> = cases.iter().map(|case| case.options.clone()).collect();
        let hashes = hash_image_many(image.as_ref(), &options).unwrap();
        assert_eq!(hashes.len(), cases.len(), "{file}: one hash for each case");
        for (case, hash) in cases.iter().zip(&hashes) {
            if (hash.rows(), hash.columns(), hash.hex()) != (case.rows, case.columns, &case.hex[..])
            {
                failures.push(format!(
                    "{}\n  got {}x{} {}",
                    case.line,
                    hash.rows(),
                    hash.columns(),
                    hash.hex()
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} mismatches:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
