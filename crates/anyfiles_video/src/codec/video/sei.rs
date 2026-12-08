//! SEI messages of H.264 and HEVC: the iteration over the messages of an
//! SEI NAL unit, and the messages that both codecs handle the same way
//! (`ff_h2645_sei_message_decode` of FFmpeg).

use super::{VideoState, color, t35};
use crate::info::{ContentLightLevel, MasteringDisplay, VideoDetails};
use crate::input::Reader;

/// `user_data_registered_itu_t_t35`.
pub(crate) const USER_DATA_REGISTERED: u32 = 4;
/// `pic_timing`.
pub(crate) const PIC_TIMING: u32 = 1;
/// `active_parameter_sets` (HEVC).
pub(crate) const ACTIVE_PARAMETER_SETS: u32 = 129;
/// `time_code` (HEVC).
pub(crate) const TIME_CODE: u32 = 136;
/// `mastering_display_colour_volume`.
pub(crate) const MASTERING_DISPLAY: u32 = 137;
/// `content_light_level_info`.
pub(crate) const CONTENT_LIGHT_LEVEL: u32 = 144;
/// `alternative_transfer_characteristics`.
pub(crate) const ALTERNATIVE_TRANSFER: u32 = 147;

/// Iterates over the messages of an SEI RBSP (the bytes after the NAL unit
/// header, without emulation prevention bytes). Each item is the payload
/// type and the payload. The iteration stops at the trailing bits or at a
/// truncated message.
pub(crate) fn messages(rbsp: &[u8]) -> Messages<'_> {
    Messages {
        reader: Reader::new(rbsp),
    }
}

/// The iterator of [`messages`].
#[derive(Clone, Debug)]
pub(crate) struct Messages<'a> {
    reader: Reader<'a>,
}

impl<'a> Iterator for Messages<'a> {
    type Item = (u32, &'a [u8]);

    fn next(&mut self) -> Option<(u32, &'a [u8])> {
        // A message has at least a type byte and a size byte; one byte
        // left is the trailing bits.
        if self.reader.remaining() < 2 {
            return None;
        }
        let kind = read_value(&mut self.reader)?;
        let size = read_value(&mut self.reader)?;
        let payload = self.reader.bytes(usize::try_from(size).ok()?);
        if payload.is_none() {
            // Stop the iteration for good.
            self.reader = Reader::new(&[]);
        }
        Some((kind, payload?))
    }
}

/// Reads a payload type or size: a sum of bytes, with 0xFF meaning that
/// more bytes follow.
fn read_value(r: &mut Reader<'_>) -> Option<u32> {
    let mut value = 0u32;
    loop {
        let byte = r.u8()?;
        value = value.checked_add(u32::from(byte))?;
        if byte != 0xFF {
            return Some(value);
        }
    }
}

/// Handles the messages that H.264 and HEVC share: ITU-T T.35 (HDR10+ and
/// A/53 captions), the mastering display and the content light level
/// (only when the container has set none), and the alternative transfer
/// characteristics (kept in `state.preferred_transfer`).
pub(crate) fn common(kind: u32, payload: &[u8], video: &mut VideoDetails, state: &mut VideoState) {
    match kind {
        USER_DATA_REGISTERED => t35::parse(payload, video, state),
        MASTERING_DISPLAY => {
            if video.mastering_display.is_none() {
                video.mastering_display = mastering_display(payload);
            }
        }
        CONTENT_LIGHT_LEVEL => {
            if video.content_light_level.is_none() {
                video.content_light_level = content_light_level(payload);
            }
        }
        ALTERNATIVE_TRANSFER => {
            // FFmpeg replaces the VUI transfer with the preferred one
            // when it has a name and is not "unspecified". The finish step
            // applies it, after the SPS.
            if let Some(name) = payload.first().copied().and_then(color::transfer) {
                state.preferred_transfer = Some(name);
            }
        }
        _ => {}
    }
}

/// Parses a `mastering_display_colour_volume` payload. The primaries come
/// in the order green, blue, red, in units of 0.00002; the luminance in
/// units of 0.0001 cd/m².
pub(crate) fn mastering_display(payload: &[u8]) -> Option<MasteringDisplay> {
    let mut r = Reader::new(payload);
    let mut xy = || -> Option<(f64, f64)> {
        let x = r.u16_be()?;
        let y = r.u16_be()?;
        Some((f64::from(x) / 50000.0, f64::from(y) / 50000.0))
    };
    let green = xy()?;
    let blue = xy()?;
    let red = xy()?;
    let white_point = xy()?;
    let max = r.u32_be()?;
    let min = r.u32_be()?;
    Some(MasteringDisplay {
        red,
        green,
        blue,
        white_point,
        min_luminance: f64::from(min) / 10000.0,
        max_luminance: f64::from(max) / 10000.0,
    })
}

/// Parses a `content_light_level_info` payload.
pub(crate) fn content_light_level(payload: &[u8]) -> Option<ContentLightLevel> {
    let mut r = Reader::new(payload);
    Some(ContentLightLevel {
        max_cll: u32::from(r.u16_be()?),
        max_fall: u32::from(r.u16_be()?),
    })
}

/// Formats an SMPTE timecode as `HH:MM:SS:FF`, or `HH:MM:SS;FF` for drop
/// frame, as `av_timecode_make_smpte_tc_string2`.
pub(crate) fn format_timecode(
    hours: u32,
    minutes: u32,
    seconds: u32,
    frames: u32,
    drop: bool,
) -> String {
    let separator = if drop { ';' } else { ':' };
    format!("{hours:02}:{minutes:02}:{seconds:02}{separator}{frames:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iterates_messages() {
        // Type 5 (16 bytes), then type 300 (1 byte), then trailing bits.
        let mut data = vec![5, 16];
        data.extend_from_slice(&[0xAA; 16]);
        data.extend_from_slice(&[0xFF, 45, 1, 7, 0x80]);
        let messages: Vec<_> = messages(&data).collect();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0], (5, &[0xAA; 16][..]));
        assert_eq!(messages[1], (300, &[7][..]));
        // Truncated payload.
        assert_eq!(super::messages(&[4, 9, 1, 2]).count(), 0);
        assert_eq!(super::messages(&[0xFF, 0xFF]).count(), 0);
    }

    #[test]
    fn parses_hdr_static_metadata() {
        // x265 --master-display
        // "G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(10000000,1)"
        let payload = [
            0x33, 0xC2, 0x86, 0xC4, 0x1D, 0x4C, 0x0B, 0xB8, 0x84, 0xD0, 0x3E, 0x80, 0x3D, 0x13,
            0x40, 0x42, 0x00, 0x98, 0x96, 0x80, 0x00, 0x00, 0x00, 0x01,
        ];
        let md = mastering_display(&payload).unwrap();
        assert_eq!(md.red, (0.68, 0.32));
        assert_eq!(md.green, (0.265, 0.69));
        assert_eq!(md.blue, (0.15, 0.06));
        assert_eq!(md.white_point, (0.3127, 0.329));
        assert_eq!(md.max_luminance, 1000.0);
        assert_eq!(md.min_luminance, 0.0001);
        assert_eq!(mastering_display(&payload[..23]), None);
        assert_eq!(
            content_light_level(&[0x03, 0xE8, 0x01, 0x90]),
            Some(ContentLightLevel {
                max_cll: 1000,
                max_fall: 400
            })
        );
    }

    #[test]
    fn keeps_container_values() {
        let mut video = VideoDetails::default();
        let mut state = VideoState::default();
        let container = ContentLightLevel {
            max_cll: 1,
            max_fall: 2,
        };
        video.content_light_level = Some(container);
        common(
            CONTENT_LIGHT_LEVEL,
            &[0x03, 0xE8, 0x01, 0x90],
            &mut video,
            &mut state,
        );
        assert_eq!(video.content_light_level, Some(container));
        common(ALTERNATIVE_TRANSFER, &[18], &mut video, &mut state);
        assert_eq!(state.preferred_transfer, Some("arib-std-b67"));
        common(ALTERNATIVE_TRANSFER, &[2], &mut video, &mut state);
        assert_eq!(state.preferred_transfer, Some("arib-std-b67"));
    }

    #[test]
    fn formats_timecodes() {
        assert_eq!(format_timecode(1, 2, 3, 4, false), "01:02:03:04");
        assert_eq!(format_timecode(10, 0, 0, 29, true), "10:00:00;29");
    }
}
