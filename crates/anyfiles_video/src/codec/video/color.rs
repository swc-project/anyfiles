//! The FFmpeg names of the color code points of ISO/IEC 23091-2 (H.273),
//! as ffprobe prints them, and the sample aspect ratios of
//! `aspect_ratio_idc`.

use crate::info::Rational;

/// The FFmpeg name of the color primaries `value`
/// (`av_color_primaries_name`), for example `"bt709"` or `"bt2020"`.
/// `None` for 2 (unspecified) and for values that FFmpeg has no name for.
pub(crate) fn primaries(value: u8) -> Option<&'static str> {
    Some(match value {
        0 | 3 => "reserved",
        1 => "bt709",
        4 => "bt470m",
        5 => "bt470bg",
        6 => "smpte170m",
        7 => "smpte240m",
        8 => "film",
        9 => "bt2020",
        10 => "smpte428",
        11 => "smpte431",
        12 => "smpte432",
        22 => "ebu3213",
        _ => return None,
    })
}

/// The FFmpeg name of the transfer characteristics `value`
/// (`av_color_transfer_name`), for example `"smpte2084"` or
/// `"arib-std-b67"`. `None` for 2 (unspecified) and for values that FFmpeg
/// has no name for.
pub(crate) fn transfer(value: u8) -> Option<&'static str> {
    Some(match value {
        0 | 3 => "reserved",
        1 => "bt709",
        4 => "bt470m",
        5 => "bt470bg",
        6 => "smpte170m",
        7 => "smpte240m",
        8 => "linear",
        9 => "log100",
        10 => "log316",
        11 => "iec61966-2-4",
        12 => "bt1361e",
        13 => "iec61966-2-1",
        14 => "bt2020-10",
        15 => "bt2020-12",
        16 => "smpte2084",
        17 => "smpte428",
        18 => "arib-std-b67",
        _ => return None,
    })
}

/// The FFmpeg name of the matrix coefficients `value`
/// (`av_color_space_name`), for example `"bt709"` or `"bt2020nc"`. `None`
/// for 2 (unspecified) and for values that FFmpeg has no name for.
pub(crate) fn matrix(value: u8) -> Option<&'static str> {
    Some(match value {
        0 => "gbr",
        1 => "bt709",
        3 => "reserved",
        4 => "fcc",
        5 => "bt470bg",
        6 => "smpte170m",
        7 => "smpte240m",
        8 => "ycgco",
        9 => "bt2020nc",
        10 => "bt2020c",
        11 => "smpte2085",
        12 => "chroma-derived-nc",
        13 => "chroma-derived-c",
        14 => "ictcp",
        _ => return None,
    })
}

/// The sample aspect ratio of `aspect_ratio_idc` 1 to 16 of H.264, HEVC,
/// and VVC (`ff_h2645_pixel_aspect`). `None` for 0, 255 (explicit), and
/// reserved values.
pub(crate) fn sample_aspect_ratio(idc: u8) -> Option<Rational> {
    const TABLE: [(i64, i64); 16] = [
        (1, 1),
        (12, 11),
        (10, 11),
        (16, 11),
        (40, 33),
        (24, 11),
        (20, 11),
        (32, 11),
        (80, 33),
        (18, 11),
        (15, 11),
        (64, 33),
        (160, 99),
        (4, 3),
        (3, 2),
        (2, 1),
    ];
    let (num, den) = *TABLE.get(usize::from(idc).checked_sub(1)?)?;
    Rational::new(num, den)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_code_points() {
        assert_eq!(primaries(1), Some("bt709"));
        assert_eq!(primaries(2), None);
        assert_eq!(primaries(9), Some("bt2020"));
        assert_eq!(primaries(13), None);
        assert_eq!(transfer(16), Some("smpte2084"));
        assert_eq!(transfer(18), Some("arib-std-b67"));
        assert_eq!(transfer(19), None);
        assert_eq!(matrix(0), Some("gbr"));
        assert_eq!(matrix(9), Some("bt2020nc"));
        assert_eq!(matrix(6), Some("smpte170m"));
        assert_eq!(matrix(2), None);
    }

    #[test]
    fn maps_aspect_ratio_idc() {
        assert_eq!(sample_aspect_ratio(1), Rational::new(1, 1));
        assert_eq!(sample_aspect_ratio(14), Rational::new(4, 3));
        assert_eq!(sample_aspect_ratio(16), Rational::new(2, 1));
        assert_eq!(sample_aspect_ratio(0), None);
        assert_eq!(sample_aspect_ratio(17), None);
        assert_eq!(sample_aspect_ratio(255), None);
    }
}
