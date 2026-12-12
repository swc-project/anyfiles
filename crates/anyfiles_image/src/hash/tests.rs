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
