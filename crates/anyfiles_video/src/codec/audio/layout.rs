//! FFmpeg channel layouts: the channel masks of `libavutil/channel_layout.h`
//! and the names that `av_channel_layout_describe` gives, as ffprobe prints
//! them.

/// Front left.
pub(super) const FL: u64 = 1 << 0;
/// Front right.
pub(super) const FR: u64 = 1 << 1;
/// Front center.
pub(super) const FC: u64 = 1 << 2;
/// Low frequency.
pub(super) const LFE: u64 = 1 << 3;
/// Back left.
pub(super) const BL: u64 = 1 << 4;
/// Back right.
pub(super) const BR: u64 = 1 << 5;
/// Front left of center.
pub(super) const FLC: u64 = 1 << 6;
/// Front right of center.
pub(super) const FRC: u64 = 1 << 7;
/// Back center.
pub(super) const BC: u64 = 1 << 8;
/// Side left.
pub(super) const SL: u64 = 1 << 9;
/// Side right.
pub(super) const SR: u64 = 1 << 10;
/// Top center.
pub(super) const TC: u64 = 1 << 11;
/// Top front left.
pub(super) const TFL: u64 = 1 << 12;
/// Top front center.
pub(super) const TFC: u64 = 1 << 13;
/// Top front right.
pub(super) const TFR: u64 = 1 << 14;
/// Top back left.
pub(super) const TBL: u64 = 1 << 15;
/// Top back center.
pub(super) const TBC: u64 = 1 << 16;
/// Top back right.
pub(super) const TBR: u64 = 1 << 17;
/// Downmix left.
pub(super) const DL: u64 = 1 << 29;
/// Downmix right.
pub(super) const DR: u64 = 1 << 30;
/// Wide left.
pub(super) const WL: u64 = 1 << 31;
/// Wide right.
pub(super) const WR: u64 = 1 << 32;
/// Surround direct left.
pub(super) const SDL: u64 = 1 << 33;
/// Surround direct right.
pub(super) const SDR: u64 = 1 << 34;
/// Low frequency 2.
pub(super) const LFE2: u64 = 1 << 35;
/// Top side left.
pub(super) const TSL: u64 = 1 << 36;
/// Top side right.
pub(super) const TSR: u64 = 1 << 37;
/// Bottom front center.
pub(super) const BFC: u64 = 1 << 38;
/// Bottom front left.
pub(super) const BFL: u64 = 1 << 39;
/// Bottom front right.
pub(super) const BFR: u64 = 1 << 40;

/// `AV_CH_LAYOUT_MONO`.
pub(super) const MONO: u64 = FC;
/// `AV_CH_LAYOUT_STEREO`.
pub(super) const STEREO: u64 = FL | FR;
/// `AV_CH_LAYOUT_2POINT1`.
pub(super) const L2POINT1: u64 = STEREO | LFE;
/// `AV_CH_LAYOUT_2_1`.
pub(super) const L2_1: u64 = STEREO | BC;
/// `AV_CH_LAYOUT_SURROUND`.
pub(super) const SURROUND: u64 = STEREO | FC;
/// `AV_CH_LAYOUT_3POINT1`.
pub(super) const L3POINT1: u64 = SURROUND | LFE;
/// `AV_CH_LAYOUT_4POINT0`.
pub(super) const L4POINT0: u64 = SURROUND | BC;
/// `AV_CH_LAYOUT_4POINT1`.
pub(super) const L4POINT1: u64 = L4POINT0 | LFE;
/// `AV_CH_LAYOUT_2_2`.
pub(super) const L2_2: u64 = STEREO | SL | SR;
/// `AV_CH_LAYOUT_QUAD`.
pub(super) const QUAD: u64 = STEREO | BL | BR;
/// `AV_CH_LAYOUT_5POINT0`.
pub(super) const L5POINT0: u64 = SURROUND | SL | SR;
/// `AV_CH_LAYOUT_5POINT1`.
pub(super) const L5POINT1: u64 = L5POINT0 | LFE;
/// `AV_CH_LAYOUT_5POINT0_BACK`.
pub(super) const L5POINT0_BACK: u64 = SURROUND | BL | BR;
/// `AV_CH_LAYOUT_5POINT1_BACK`.
pub(super) const L5POINT1_BACK: u64 = L5POINT0_BACK | LFE;
/// `AV_CH_LAYOUT_6POINT0`.
pub(super) const L6POINT0: u64 = L5POINT0 | BC;
/// `AV_CH_LAYOUT_6POINT0_FRONT`.
pub(super) const L6POINT0_FRONT: u64 = L2_2 | FLC | FRC;
/// `AV_CH_LAYOUT_HEXAGONAL`.
pub(super) const HEXAGONAL: u64 = L5POINT0_BACK | BC;
/// `AV_CH_LAYOUT_3POINT1POINT2`.
pub(super) const L3POINT1POINT2: u64 = L3POINT1 | TFL | TFR;
/// `AV_CH_LAYOUT_6POINT1`.
pub(super) const L6POINT1: u64 = L5POINT1 | BC;
/// `AV_CH_LAYOUT_6POINT1_BACK`.
pub(super) const L6POINT1_BACK: u64 = L5POINT1_BACK | BC;
/// `AV_CH_LAYOUT_6POINT1_FRONT`.
pub(super) const L6POINT1_FRONT: u64 = L6POINT0_FRONT | LFE;
/// `AV_CH_LAYOUT_7POINT0`.
pub(super) const L7POINT0: u64 = L5POINT0 | BL | BR;
/// `AV_CH_LAYOUT_7POINT0_FRONT`.
pub(super) const L7POINT0_FRONT: u64 = L5POINT0 | FLC | FRC;
/// `AV_CH_LAYOUT_7POINT1`.
pub(super) const L7POINT1: u64 = L5POINT1 | BL | BR;
/// `AV_CH_LAYOUT_7POINT1_WIDE`.
pub(super) const L7POINT1_WIDE: u64 = L5POINT1 | FLC | FRC;
/// `AV_CH_LAYOUT_7POINT1_WIDE_BACK`.
pub(super) const L7POINT1_WIDE_BACK: u64 = L5POINT1_BACK | FLC | FRC;
/// `AV_CH_LAYOUT_5POINT1POINT2_BACK`.
pub(super) const L5POINT1POINT2_BACK: u64 = L5POINT1_BACK | TFL | TFR;
/// `AV_CH_LAYOUT_OCTAGONAL`.
pub(super) const OCTAGONAL: u64 = L5POINT0 | BL | BC | BR;
/// `AV_CH_LAYOUT_CUBE`.
pub(super) const CUBE: u64 = QUAD | TFL | TFR | TBL | TBR;
/// `AV_CH_LAYOUT_5POINT1POINT4_BACK`.
pub(super) const L5POINT1POINT4_BACK: u64 = L5POINT1POINT2_BACK | TBL | TBR;
/// `AV_CH_LAYOUT_7POINT1POINT2`.
pub(super) const L7POINT1POINT2: u64 = L7POINT1 | TFL | TFR;
/// `AV_CH_LAYOUT_7POINT1POINT4_BACK`.
pub(super) const L7POINT1POINT4_BACK: u64 = L7POINT1POINT2 | TBL | TBR;
/// `AV_CH_LAYOUT_7POINT2POINT3`.
pub(super) const L7POINT2POINT3: u64 = L7POINT1POINT2 | TBC | LFE2;
/// `AV_CH_LAYOUT_9POINT1POINT4_BACK`.
pub(super) const L9POINT1POINT4_BACK: u64 = L7POINT1POINT4_BACK | FLC | FRC;
/// `AV_CH_LAYOUT_HEXADECAGONAL`.
pub(super) const HEXADECAGONAL: u64 = OCTAGONAL | WL | WR | TBL | TBR | TBC | TFC | TFL | TFR;
/// `AV_CH_LAYOUT_STEREO_DOWNMIX`.
pub(super) const STEREO_DOWNMIX: u64 = DL | DR;
/// `AV_CH_LAYOUT_22POINT2`.
pub(super) const L22POINT2: u64 =
    L7POINT1POINT4_BACK | FLC | FRC | BC | LFE2 | TFC | TC | TSL | TSR | TBC | BFC | BFL | BFR;

/// The named layouts of `channel_layout_map` in `libavutil/channel_layout.c`,
/// in its order.
const NAMED: [(&str, u64); 38] = [
    ("mono", MONO),
    ("stereo", STEREO),
    ("2.1", L2POINT1),
    ("3.0", SURROUND),
    ("3.0(back)", L2_1),
    ("4.0", L4POINT0),
    ("quad", QUAD),
    ("quad(side)", L2_2),
    ("3.1", L3POINT1),
    ("5.0", L5POINT0_BACK),
    ("5.0(side)", L5POINT0),
    ("4.1", L4POINT1),
    ("5.1", L5POINT1_BACK),
    ("5.1(side)", L5POINT1),
    ("6.0", L6POINT0),
    ("6.0(front)", L6POINT0_FRONT),
    ("3.1.2", L3POINT1POINT2),
    ("hexagonal", HEXAGONAL),
    ("6.1", L6POINT1),
    ("6.1(back)", L6POINT1_BACK),
    ("6.1(front)", L6POINT1_FRONT),
    ("7.0", L7POINT0),
    ("7.0(front)", L7POINT0_FRONT),
    ("7.1", L7POINT1),
    ("7.1(wide)", L7POINT1_WIDE_BACK),
    ("7.1(wide-side)", L7POINT1_WIDE),
    ("5.1.2", L5POINT1POINT2_BACK),
    ("octagonal", OCTAGONAL),
    ("cube", CUBE),
    ("5.1.4", L5POINT1POINT4_BACK),
    ("7.1.2", L7POINT1POINT2),
    ("7.1.4", L7POINT1POINT4_BACK),
    ("7.2.3", L7POINT2POINT3),
    ("9.1.4", L9POINT1POINT4_BACK),
    ("hexadecagonal", HEXADECAGONAL),
    ("downmix", STEREO_DOWNMIX),
    ("22.2", L22POINT2),
    // `AV_CH_LAYOUT_7POINT1_TOP_BACK` is an alias of 5.1.2 and has no
    // entry of its own; this placeholder never matches a real mask.
    ("", 0),
];

/// The short names of the channels, by bit (`channel_names` of FFmpeg).
const CHANNEL_NAMES: [&str; 41] = [
    "FL", "FR", "FC", "LFE", "BL", "BR", "FLC", "FRC", "BC", "SL", "SR", "TC", "TFL", "TFC", "TFR",
    "TBL", "TBC", "TBR", "", "", "", "", "", "", "", "", "", "", "", "DL", "DR", "WL", "WR", "SDL",
    "SDR", "LFE2", "TSL", "TSR", "BFC", "BFL", "BFR",
];

/// A channel layout as FFmpeg keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    /// `AV_CHANNEL_ORDER_NATIVE` with this mask.
    Mask(u64),
    /// `AV_CHANNEL_ORDER_UNSPEC` with this number of channels: ffprobe
    /// prints `unknown`.
    Unspecified(u32),
    /// `AV_CHANNEL_ORDER_AMBISONIC`: the number of channels and the mask of
    /// the extra non-diegetic channels.
    Ambisonic(u32, u64),
}

impl Layout {
    /// The number of channels.
    pub(super) fn channels(self) -> u32 {
        match self {
            Self::Mask(mask) => mask.count_ones(),
            Self::Unspecified(channels) | Self::Ambisonic(channels, _) => channels,
        }
    }

    /// The name that ffprobe prints, or `None` for `unknown`.
    pub(super) fn name(self) -> Option<String> {
        match self {
            Self::Mask(0) | Self::Unspecified(_) => None,
            Self::Mask(mask) => Some(describe_mask(mask)),
            Self::Ambisonic(channels, extra) => {
                // `ambisonic_order`: the order of the highest ambisonic
                // channel.
                let highest = channels.checked_sub(extra.count_ones() + 1)?;
                let order = f64::from(highest).sqrt().floor() as u32;
                let mut name = format!("ambisonic {order}");
                if (order + 1) * (order + 1) < channels && extra != 0 {
                    name.push('+');
                    name.push_str(&describe_mask(extra));
                }
                Some(name)
            }
        }
    }
}

/// Describes a native channel mask as `av_channel_layout_describe`: the
/// name of a known layout, or `N channels (FL+FR+...)`.
pub(super) fn describe_mask(mask: u64) -> String {
    if let Some((name, _)) = NAMED.iter().find(|(_, m)| *m == mask && *m != 0) {
        return (*name).to_owned();
    }
    let mut names = Vec::new();
    for bit in 0..64 {
        if mask & (1 << bit) != 0 {
            let name = CHANNEL_NAMES.get(bit).copied().unwrap_or("");
            if name.is_empty() {
                names.push(format!("USR{bit}"));
            } else {
                names.push(name.to_owned());
            }
        }
    }
    format!("{} channels ({})", names.len(), names.join("+"))
}

/// The layout of `av_channel_layout_default`: the first named layout with
/// `channels` channels, else an unspecified layout.
pub(super) fn default_layout(channels: u32) -> Layout {
    NAMED
        .iter()
        .find(|(_, mask)| *mask != 0 && mask.count_ones() == channels)
        .map_or(Layout::Unspecified(channels), |(_, mask)| {
            Layout::Mask(*mask)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_layouts() {
        assert_eq!(Layout::Mask(STEREO).name().as_deref(), Some("stereo"));
        assert_eq!(Layout::Mask(L5POINT1).name().as_deref(), Some("5.1(side)"));
        assert_eq!(Layout::Mask(L5POINT1_BACK).name().as_deref(), Some("5.1"));
        assert_eq!(Layout::Mask(L7POINT1).name().as_deref(), Some("7.1"));
        assert_eq!(
            Layout::Mask(STEREO | LFE2).name().as_deref(),
            Some("3 channels (FL+FR+LFE2)")
        );
        assert_eq!(Layout::Unspecified(2).name(), None);
        assert_eq!(Layout::Unspecified(2).channels(), 2);
        assert_eq!(
            Layout::Ambisonic(4, 0).name().as_deref(),
            Some("ambisonic 1")
        );
        assert_eq!(
            Layout::Ambisonic(6, STEREO).name().as_deref(),
            Some("ambisonic 1+stereo")
        );
        assert_eq!(
            Layout::Mask(1 << 50).name().as_deref(),
            Some("1 channels (USR50)")
        );
    }

    #[test]
    fn picks_default_layouts() {
        assert_eq!(default_layout(1), Layout::Mask(MONO));
        assert_eq!(default_layout(3), Layout::Mask(L2POINT1));
        assert_eq!(default_layout(6), Layout::Mask(L5POINT1_BACK));
        assert_eq!(default_layout(8), Layout::Mask(L7POINT1));
        assert_eq!(default_layout(9), Layout::Unspecified(9));
    }
}
