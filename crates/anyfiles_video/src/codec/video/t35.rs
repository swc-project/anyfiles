//! ITU-T T.35 payloads in H.264 and HEVC SEI messages and AV1 metadata
//! OBUs: HDR10+ (SMPTE ST 2094-40) and A/53 closed captions (`GA94`).
//!
//! The rules follow `decode_registered_user_data` of FFmpeg
//! (`libavcodec/h2645_sei.c`) and the T.35 handling of its AV1 decoders.

use super::VideoState;
use crate::info::VideoDetails;
use crate::input::Reader;

/// The T.35 country code of the United States.
const COUNTRY_US: u8 = 0xB5;
/// The T.35 country code of China. FFmpeg also accepts it.
const COUNTRY_CN: u8 = 0x26;
/// The T.35 provider code of ATSC (A/53).
const PROVIDER_ATSC: u16 = 0x0031;
/// The T.35 provider code of SMPTE (ST 2094-40).
const PROVIDER_SMPTE: u16 = 0x003C;

/// Parses an ITU-T T.35 payload, from the country code byte. Records
/// HDR10+ metadata (`state.hdr10_plus`) and A/53 closed captions
/// (`video.closed_captions = Some(true)`).
///
/// The payload is `itu_t_t35_country_code`, the extension byte when the
/// country code is 0xFF, and the payload bytes: the whole payload of an
/// H.264 or HEVC SEI message of type 4, or of an AV1 `METADATA_TYPE_ITUT_T35`
/// OBU.
pub(crate) fn parse(payload: &[u8], video: &mut VideoDetails, state: &mut VideoState) {
    let _ = parse_inner(payload, video, state);
}

fn parse_inner(payload: &[u8], video: &mut VideoDetails, state: &mut VideoState) -> Option<()> {
    let mut r = Reader::new(payload);
    let country = r.u8()?;
    if country == 0xFF {
        r.skip(1)?;
    }
    if country != COUNTRY_US && country != COUNTRY_CN {
        return None;
    }
    match r.u16_be()? {
        PROVIDER_ATSC => {
            if r.array::<4>()? == *b"GA94" && has_a53_captions(r.rest()) {
                video.closed_captions = Some(true);
            }
        }
        PROVIDER_SMPTE => {
            let provider_oriented_code = r.u16_be()?;
            let application_identifier = r.u8()?;
            // ST 2094-40 needs at least the application version and the
            // number of windows.
            if provider_oriented_code == 0x0001 && application_identifier == 4 && r.remaining() >= 2
            {
                state.hdr10_plus = true;
            }
        }
        _ => {}
    }
    Some(())
}

/// Returns `true` when `data`, the bytes after `GA94`, is an A/53
/// `cc_data()` structure with at least one caption triplet, as
/// `ff_parse_a53_cc` accepts it.
pub(crate) fn has_a53_captions(data: &[u8]) -> bool {
    let mut r = Reader::new(data);
    // user_data_type_code 3: cc_data.
    if r.u8() != Some(3) {
        return false;
    }
    let Some(flags) = r.u8() else {
        return false;
    };
    let process_cc_data = flags & 0x40 != 0;
    let cc_count = usize::from(flags & 0x1F);
    if !process_cc_data || cc_count == 0 {
        return false;
    }
    // The reserved byte, then 3 bytes per triplet, then the marker byte.
    r.skip(1).is_some() && cc_count * 3 < r.remaining()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(payload: &[u8]) -> (VideoDetails, VideoState) {
        let mut video = VideoDetails::default();
        let mut state = VideoState::default();
        parse(payload, &mut video, &mut state);
        (video, state)
    }

    #[test]
    fn finds_hdr10_plus() {
        // The start of an ST 2094-40 payload that x265 writes.
        let payload = [0xB5, 0x00, 0x3C, 0x00, 0x01, 0x04, 0x01, 0x40, 0x00];
        let (_, state) = run(&payload);
        assert!(state.hdr10_plus);
        // Another application identifier.
        let (_, state) = run(&[0xB5, 0x00, 0x3C, 0x00, 0x01, 0x05, 0x01, 0x40]);
        assert!(!state.hdr10_plus);
        // Another country.
        let (_, state) = run(&[0xB4, 0x00, 0x3C, 0x00, 0x01, 0x04, 0x01, 0x40]);
        assert!(!state.hdr10_plus);
    }

    #[test]
    fn finds_a53_captions() {
        let mut payload = vec![0xB5, 0x00, 0x31];
        payload.extend_from_slice(b"GA94");
        payload.extend_from_slice(&[0x03, 0xC2, 0xFF, 0xFC, 0x94, 0x2C, 0xFC, 0x80, 0x80, 0xFF]);
        let (video, _) = run(&payload);
        assert_eq!(video.closed_captions, Some(true));
        // No triplets.
        let mut empty = payload.clone();
        empty[8] = 0xC0;
        assert_eq!(run(&empty).0.closed_captions, None);
        // process_cc_data_flag is 0.
        let mut off = payload.clone();
        off[8] = 0x82;
        assert_eq!(run(&off).0.closed_captions, None);
        // Truncated.
        assert_eq!(run(&payload[..12]).0.closed_captions, None);
        assert_eq!(run(&[]).0.closed_captions, None);
        assert_eq!(run(&[0xFF]).0.closed_captions, None);
    }
}
