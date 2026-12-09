//! The video usability information that H.264, HEVC, and VVC share: the
//! sample aspect ratio, the color range, and the color description.

use super::color;
use crate::info::{ColorRange, Rational, VideoDetails};
use crate::input::BitReader;

/// The common VUI fields.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Vui {
    /// The sample aspect ratio, when the VUI signals a valid one.
    pub(crate) sar: Option<Rational>,
    /// The color range, when the VUI signals one.
    pub(crate) full_range: Option<bool>,
    /// `colour_primaries`, `transfer_characteristics`, and
    /// `matrix_coeffs`, when the VUI signals them.
    pub(crate) colour: Option<[u8; 3]>,
}

/// Makes the sample aspect ratio of `aspect_ratio_idc`, with the explicit
/// width and height of idc 255. `None` for an unspecified or invalid
/// ratio, as `ff_set_sar`.
pub(crate) fn sar(idc: u8, width: u32, height: u32) -> Option<Rational> {
    if idc == 255 {
        if width == 0 || height == 0 {
            return None;
        }
        return Rational::new(i64::from(width), i64::from(height));
    }
    color::sample_aspect_ratio(idc)
}

/// Reads the VUI fields that H.264 and HEVC share, up to
/// `chroma_sample_loc_type_bottom_field`
/// (`ff_h2645_decode_common_vui_params`).
pub(crate) fn parse_h2645(r: &mut BitReader<'_>) -> Option<Vui> {
    let mut vui = Vui::default();
    if r.flag()? {
        let idc = r.u32(8)? as u8;
        let (width, height) = if idc == 255 {
            (r.u32(16)?, r.u32(16)?)
        } else {
            (0, 0)
        };
        vui.sar = sar(idc, width, height);
    }
    if r.flag()? {
        r.skip(1)?; // overscan_appropriate_flag
    }
    if r.flag()? {
        r.skip(3)?; // video_format
        vui.full_range = Some(r.flag()?);
        if r.flag()? {
            vui.colour = Some([r.u32(8)? as u8, r.u32(8)? as u8, r.u32(8)? as u8]);
        }
    }
    if r.flag()? {
        r.ue()?; // chroma_sample_loc_type_top_field
        r.ue()?; // chroma_sample_loc_type_bottom_field
    }
    Some(vui)
}

impl Vui {
    /// Writes the fields to `video`. A value that the VUI signals replaces
    /// the container value, as FFmpeg after decoding, except the sample
    /// aspect ratio: ffprobe prefers the container ratio
    /// (`av_guess_sample_aspect_ratio`).
    pub(crate) fn apply(&self, video: &mut VideoDetails) {
        if let Some(full) = self.full_range {
            video.color_range = Some(if full { ColorRange::Pc } else { ColorRange::Tv });
        }
        if let Some([primaries, transfer, matrix]) = self.colour {
            video.color_primaries = color::primaries(primaries);
            video.color_transfer = color::transfer(transfer);
            video.color_space = color::matrix(matrix);
        }
        if video.sample_aspect_ratio.is_none() {
            video.sample_aspect_ratio = self.sar;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::video::testing::pack;

    #[test]
    fn reads_common_vui() {
        // aspect_ratio_info_present_flag 1, idc 255, 4:3; overscan 0;
        // video_signal_type 1, format 5, full range 1, colour 1:
        // 9, 16, 9; chroma_loc 0.
        let mut bits = String::from("1");
        bits += "11111111";
        bits += &format!("{:016b}{:016b}", 4, 3);
        bits += "0";
        bits += "1";
        bits += "101";
        bits += "1";
        bits += "1";
        bits += &format!("{:08b}{:08b}{:08b}", 9, 16, 9);
        bits += "0";
        let data = pack(&bits);
        let vui = parse_h2645(&mut BitReader::new(&data)).unwrap();
        assert_eq!(vui.sar, Rational::new(4, 3));
        assert_eq!(vui.full_range, Some(true));
        assert_eq!(vui.colour, Some([9, 16, 9]));

        let mut video = VideoDetails {
            sample_aspect_ratio: Rational::new(1, 1),
            color_primaries: Some("bt709"),
            ..VideoDetails::default()
        };
        vui.apply(&mut video);
        assert_eq!(video.sample_aspect_ratio, Rational::new(1, 1));
        assert_eq!(video.color_primaries, Some("bt2020"));
        assert_eq!(video.color_transfer, Some("smpte2084"));
        assert_eq!(video.color_space, Some("bt2020nc"));
        assert_eq!(video.color_range, Some(ColorRange::Pc));
        assert_eq!(sar(255, 0, 1), None);
        assert_eq!(sar(0, 0, 0), None);
    }
}
