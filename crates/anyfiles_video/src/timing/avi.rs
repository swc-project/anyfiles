//! The AVI rule of MediaInfoLib (`File_Riff.cpp`, the "120 fps hack").

/// The MediaInfo variable-frame-rate rule of AVI: `true` when the video
/// `strh` rate is 120 fps, the convention for VFR in AVI; else `None`.
///
/// `rate` and `scale` are `dwRate` and `dwScale` of the video `strh`.
/// MediaInfo snaps the rate to a whole or N/1.001 value, shows it with 3
/// decimals, and compares the whole part with 120.
pub(crate) fn avi_vfr(rate: u32, scale: u32) -> Option<bool> {
    if rate == 0 || scale == 0 {
        return None;
    }
    let mut frame_rate = rate as f32 / scale as f32;
    if frame_rate > 1.0 {
        let rest = frame_rate - (frame_rate as u32) as f32;
        if rest < 0.01 {
            frame_rate -= rest;
        } else if rest > 0.99 {
            frame_rate += 1.0 - rest;
        } else {
            let scaled = frame_rate * 1001.0 / 1000.0;
            let rest_1001 = scaled - (scaled as u32) as f32;
            if rest_1001 < 0.001 {
                frame_rate = (scaled as u32) as f32 * 1000.0 / 1001.0;
            }
            if rest_1001 > 0.999 {
                frame_rate = ((scaled as u32) + 1) as f32 * 1000.0 / 1001.0;
            }
        }
    }
    if frame_rate <= 0.0 {
        return None;
    }
    let text = format!("{:.3}", f64::from(frame_rate));
    let whole = text.split('.').next().and_then(|w| w.parse::<u32>().ok());
    (whole == Some(120)).then_some(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_120_fps() {
        assert_eq!(avi_vfr(120, 1), Some(true));
        assert_eq!(avi_vfr(1200, 10), Some(true));
        assert_eq!(avi_vfr(120_000, 1001), None);
        assert_eq!(avi_vfr(1_199_999, 10_000), Some(true));
        assert_eq!(avi_vfr(25, 1), None);
        assert_eq!(avi_vfr(30000, 1001), None);
        assert_eq!(avi_vfr(0, 1), None);
        assert_eq!(avi_vfr(1, 0), None);
        assert_eq!(avi_vfr(u32::MAX, 1), None);
    }
}
