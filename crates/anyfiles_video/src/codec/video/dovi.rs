//! Dolby Vision: the decoder configuration record (`dvcC`, `dvvC`, `dvwC`,
//! and the Matroska `BlockAdditionMapping` data) and the codec strings.

use crate::info::DolbyVisionConfig;

/// Parses a Dolby Vision decoder configuration record, as
/// `ff_isom_parse_dvcc_dvvc` of FFmpeg. Returns `None` when the record has
/// less than 4 bytes.
pub(crate) fn parse_config(data: &[u8]) -> Option<DolbyVisionConfig> {
    let bits = u16::from_be_bytes([*data.get(2)?, *data.get(3)?]);
    // A record of 4 bytes has no compatibility ID: 0 stands for none.
    let compatibility = data.get(4).map_or(0, |b| b >> 4);
    Some(DolbyVisionConfig {
        profile: ((bits >> 9) & 0x7F) as u8,
        level: ((bits >> 3) & 0x3F) as u8,
        rpu_present: bits & 0x04 != 0,
        el_present: bits & 0x02 != 0,
        bl_present: bits & 0x01 != 0,
        bl_signal_compatibility_id: compatibility,
    })
}

/// The Dolby Vision codec string `<entry>.<PP>.<LL>` for a Dolby Vision
/// sample entry (`dvh1`, `dvhe`, `dvav`, `dva1`, `dav1`), or `None` for
/// other sample entries.
pub(crate) fn codec_string(sample_entry: [u8; 4], config: &DolbyVisionConfig) -> Option<String> {
    match &sample_entry {
        b"dvh1" | b"dvhe" | b"dvav" | b"dva1" | b"dav1" => {}
        _ => return None,
    }
    let entry = std::str::from_utf8(&sample_entry).ok()?;
    Some(format!("{entry}.{:02}.{:02}", config.profile, config.level))
}

/// Returns `true` when an HEVC NAL unit is a Dolby Vision RPU: type 62
/// (`UNSPEC62`) in layer 0 and temporal sublayer 0, with the RPU prefix
/// byte 0x19, as the HEVC decoder of FFmpeg checks it.
pub(crate) fn is_hevc_rpu(nal: &[u8]) -> bool {
    matches!(nal, [0x7C, 0x01, 0x19, ..])
}

/// Returns `true` when an H.264 NAL unit is a Dolby Vision RPU: type 28
/// with the RPU prefix byte 0x19, as the Dolby Vision bitstream
/// specification carries it in AVC streams (profile 9). FFmpeg does not
/// parse it.
pub(crate) fn is_avc_rpu(nal: &[u8]) -> bool {
    matches!(nal, [header, 0x19, ..] if header & 0x9F == 28)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_records() {
        // dvcC of a profile 8.1 stream, level 6: version 1.0, profile 8,
        // level 6, RPU and BL, compatibility ID 1.
        let record = [1, 0, 0x10, 0x35, 0x10, 0, 0, 0];
        let config = parse_config(&record).unwrap();
        assert_eq!(
            config,
            DolbyVisionConfig {
                profile: 8,
                level: 6,
                rpu_present: true,
                el_present: false,
                bl_present: true,
                bl_signal_compatibility_id: 1,
            }
        );
        assert_eq!(
            parse_config(&record[..4])
                .unwrap()
                .bl_signal_compatibility_id,
            0
        );
        assert_eq!(parse_config(&record[..3]), None);
        assert_eq!(
            codec_string(*b"dvh1", &config).as_deref(),
            Some("dvh1.08.06")
        );
        assert_eq!(codec_string(*b"hvc1", &config), None);
    }

    #[test]
    fn finds_rpus() {
        assert!(is_hevc_rpu(&[0x7C, 0x01, 0x19, 0x08]));
        assert!(!is_hevc_rpu(&[0x7C, 0x01, 0x18]));
        assert!(!is_hevc_rpu(&[0x7E, 0x01, 0x19]));
        assert!(is_avc_rpu(&[0x1C, 0x19, 0x08]));
        assert!(is_avc_rpu(&[0x7C, 0x19]));
        assert!(!is_avc_rpu(&[0x1C, 0x18]));
    }
}
