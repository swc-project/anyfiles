//! The FFmpeg names of the ISO/IEC 23091-2 color code points, for the
//! MPEG-1/2, MPEG-4 Part 2, AV1, and VP9 parsers.
//!
//! This is a private copy of the functions of `color.rs`, which another
//! part of the crate adds. The calls change to `color.rs` when both exist.

/// The FFmpeg name of the color primaries `code` (`av_color_primaries_name`),
/// or `None` for unspecified and unknown codes.
pub(crate) fn primaries(code: u8) -> Option<&'static str> {
    Some(match code {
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

/// The FFmpeg name of the transfer characteristics `code`
/// (`av_color_transfer_name`), or `None` for unspecified and unknown codes.
pub(crate) fn transfer(code: u8) -> Option<&'static str> {
    Some(match code {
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

/// The FFmpeg name of the matrix coefficients `code` (`av_color_space_name`),
/// or `None` for unspecified and unknown codes.
pub(crate) fn matrix(code: u8) -> Option<&'static str> {
    Some(match code {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_code_points() {
        assert_eq!(primaries(9), Some("bt2020"));
        assert_eq!(primaries(2), None);
        assert_eq!(transfer(16), Some("smpte2084"));
        assert_eq!(transfer(18), Some("arib-std-b67"));
        assert_eq!(transfer(2), None);
        assert_eq!(matrix(0), Some("gbr"));
        assert_eq!(matrix(9), Some("bt2020nc"));
        assert_eq!(matrix(2), None);
        assert_eq!(matrix(200), None);
    }
}
