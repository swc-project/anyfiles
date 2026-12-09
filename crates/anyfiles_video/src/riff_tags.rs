//! The RIFF codec tables of FFmpeg 7.0.2 (`libavformat/riff.c`): the
//! FourCC of a `BITMAPINFOHEADER` (`ff_codec_bmp_tags` and
//! `ff_codec_bmp_tags_unofficial`) and the format tag of a `WAVEFORMATEX`
//! (`ff_codec_wav_tags`), with the FFmpeg codec names.
//!
//! The AVI demuxer uses them, and the Matroska demuxer can use them for
//! `V_MS/VFW/FOURCC` and `A_MS/ACM`.

/// Returns the FFmpeg codec name of the `BITMAPINFOHEADER` FourCC `tag`
/// (`biCompression`), as `ff_codec_get_id` with `ff_codec_bmp_tags`, then
/// `ff_codec_bmp_tags_unofficial`: an exact match first, then a match
/// without case (`ff_toupper4`).
pub(crate) fn bmp_codec(tag: [u8; 4]) -> Option<&'static str> {
    lookup(BMP_TAGS, tag).or_else(|| lookup(BMP_TAGS_UNOFFICIAL, tag))
}

/// Returns the FFmpeg codec name of the `WAVEFORMATEX` format tag `tag`
/// with `bits` bits per sample, as `ff_wav_codec_get_id`: the PCM tags
/// (`0x0001`, `0x0003`) name the PCM codec of the sample size, and IMA
/// ADPCM with 8 bits is `adpcm_zork`.
pub(crate) fn wav_codec(tag: u32, bits: u16) -> Option<&'static str> {
    let codec = lookup_wav(tag)?;
    match codec {
        "pcm_s16le" => pcm_codec(bits, false),
        "pcm_f32le" => pcm_codec(bits, true),
        "adpcm_ima_wav" if bits == 8 => Some("adpcm_zork"),
        _ => Some(codec),
    }
}

/// The little-endian PCM codec of a sample size, as
/// `ff_get_pcm_codec_id(bits, float, 0, ~1)`: 8-bit PCM is unsigned.
fn pcm_codec(bits: u16, float: bool) -> Option<&'static str> {
    if bits == 0 || bits > 64 {
        return None;
    }
    if float {
        return match bits {
            32 => Some("pcm_f32le"),
            64 => Some("pcm_f64le"),
            _ => None,
        };
    }
    match bits.div_ceil(8) {
        1 => Some("pcm_u8"),
        2 => Some("pcm_s16le"),
        3 => Some("pcm_s24le"),
        4 => Some("pcm_s32le"),
        8 => Some("pcm_s64le"),
        _ => None,
    }
}

/// The FourCC as ffprobe prints it (`av_fourcc2str`): letters, digits,
/// and `. -_` stay; other bytes become `[n]`. The bytes are in file order,
/// for example `"H264"` or `"U[0][0][0]"` for the MP3 format tag 0x55.
pub(crate) fn fourcc_string(tag: [u8; 4]) -> String {
    let mut out = String::with_capacity(4);
    for byte in tag {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b' ' | b'-' | b'_') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("[{byte}]"));
        }
    }
    out
}

/// Finds `tag` in `table`: an exact match, then a match without case.
fn lookup(table: &[([u8; 4], &'static str)], tag: [u8; 4]) -> Option<&'static str> {
    table
        .iter()
        .find(|(t, _)| *t == tag)
        .or_else(|| {
            let upper = tag.map(|b| b.to_ascii_uppercase());
            table
                .iter()
                .find(|(t, _)| t.map(|b| b.to_ascii_uppercase()) == upper)
        })
        .map(|(_, codec)| *codec)
}

/// Finds the format tag `tag` in [`WAV_TAGS`]: an exact match, then a
/// match without case of its little-endian bytes (`ff_toupper4`).
fn lookup_wav(tag: u32) -> Option<&'static str> {
    let upper = |tag: u32| u32::from_le_bytes(tag.to_le_bytes().map(|b| b.to_ascii_uppercase()));
    WAV_TAGS
        .iter()
        .find(|(t, _)| *t == tag)
        .or_else(|| WAV_TAGS.iter().find(|(t, _)| upper(*t) == upper(tag)))
        .map(|(_, codec)| *codec)
}

/// `ff_codec_bmp_tags`, in the order of FFmpeg (the first match wins).
const BMP_TAGS: &[([u8; 4], &str)] = &[
    (*b"H264", "h264"),
    (*b"h264", "h264"),
    (*b"X264", "h264"),
    (*b"x264", "h264"),
    (*b"avc1", "h264"),
    (*b"DAVC", "h264"),
    (*b"SMV2", "h264"),
    (*b"VSSH", "h264"),
    (*b"Q264", "h264"),
    (*b"V264", "h264"),
    (*b"GAVC", "h264"),
    (*b"UMSV", "h264"),
    (*b"tshd", "h264"),
    (*b"INMC", "h264"),
    (*b"H263", "h263"),
    (*b"X263", "h263"),
    (*b"T263", "h263"),
    (*b"L263", "h263"),
    (*b"VX1K", "h263"),
    (*b"ZyGo", "h263"),
    (*b"M263", "h263"),
    (*b"lsvm", "h263"),
    (*b"H263", "h263p"),
    (*b"I263", "h263i"),
    (*b"H261", "h261"),
    (*b"U263", "h263"),
    (*b"VSM4", "h263"),
    (*b"FMP4", "mpeg4"),
    (*b"DIVX", "mpeg4"),
    (*b"DX50", "mpeg4"),
    (*b"XVID", "mpeg4"),
    (*b"MP4S", "mpeg4"),
    (*b"M4S2", "mpeg4"),
    ([4, 0, 0, 0], "mpeg4"),
    (*b"ZMP4", "mpeg4"),
    (*b"DIV1", "mpeg4"),
    (*b"BLZ0", "mpeg4"),
    (*b"mp4v", "mpeg4"),
    (*b"UMP4", "mpeg4"),
    (*b"WV1F", "mpeg4"),
    (*b"SEDG", "mpeg4"),
    (*b"RMP4", "mpeg4"),
    (*b"3IV2", "mpeg4"),
    (*b"WAWV", "mpeg4"),
    (*b"FFDS", "mpeg4"),
    (*b"FVFW", "mpeg4"),
    (*b"DCOD", "mpeg4"),
    (*b"MVXM", "mpeg4"),
    (*b"PM4V", "mpeg4"),
    (*b"SMP4", "mpeg4"),
    (*b"DXGM", "mpeg4"),
    (*b"VIDM", "mpeg4"),
    (*b"M4T3", "mpeg4"),
    (*b"GEOX", "mpeg4"),
    (*b"G264", "mpeg4"),
    (*b"HDX4", "mpeg4"),
    (*b"DM4V", "mpeg4"),
    (*b"DMK2", "mpeg4"),
    (*b"DYM4", "mpeg4"),
    (*b"DIGI", "mpeg4"),
    (*b"EPHV", "mpeg4"),
    (*b"EM4A", "mpeg4"),
    (*b"M4CC", "mpeg4"),
    (*b"SN40", "mpeg4"),
    (*b"VSPX", "mpeg4"),
    (*b"ULDX", "mpeg4"),
    (*b"GEOV", "mpeg4"),
    (*b"SIPP", "mpeg4"),
    (*b"SM4V", "mpeg4"),
    (*b"XVIX", "mpeg4"),
    (*b"DreX", "mpeg4"),
    (*b"QMP4", "mpeg4"),
    (*b"PLV1", "mpeg4"),
    (*b"GLV4", "mpeg4"),
    (*b"GMP4", "mpeg4"),
    (*b"MNM4", "mpeg4"),
    (*b"GTM4", "mpeg4"),
    (*b"MP43", "msmpeg4v3"),
    (*b"DIV3", "msmpeg4v3"),
    (*b"MPG3", "msmpeg4v3"),
    (*b"DIV5", "msmpeg4v3"),
    (*b"DIV6", "msmpeg4v3"),
    (*b"DIV4", "msmpeg4v3"),
    (*b"DVX3", "msmpeg4v3"),
    (*b"AP41", "msmpeg4v3"),
    (*b"COL1", "msmpeg4v3"),
    (*b"COL0", "msmpeg4v3"),
    (*b"MP42", "msmpeg4v2"),
    (*b"DIV2", "msmpeg4v2"),
    (*b"MPG4", "msmpeg4v1"),
    (*b"MP41", "msmpeg4v1"),
    (*b"WMV1", "wmv1"),
    (*b"WMV2", "wmv2"),
    (*b"GXVE", "wmv2"),
    (*b"dvsd", "dvvideo"),
    (*b"dvhd", "dvvideo"),
    (*b"dvh1", "dvvideo"),
    (*b"dvsl", "dvvideo"),
    (*b"dv25", "dvvideo"),
    (*b"dv50", "dvvideo"),
    (*b"cdvc", "dvvideo"),
    (*b"CDVH", "dvvideo"),
    (*b"CDV5", "dvvideo"),
    (*b"dvc ", "dvvideo"),
    (*b"dvcs", "dvvideo"),
    (*b"dvh1", "dvvideo"),
    (*b"dvis", "dvvideo"),
    (*b"pdvc", "dvvideo"),
    (*b"SL25", "dvvideo"),
    (*b"SLDV", "dvvideo"),
    (*b"AVd1", "dvvideo"),
    (*b"mpg1", "mpeg1video"),
    (*b"mpg2", "mpeg2video"),
    (*b"MPEG", "mpeg2video"),
    (*b"PIM1", "mpeg1video"),
    (*b"PIM2", "mpeg2video"),
    (*b"VCR2", "mpeg1video"),
    ([1, 0, 0, 16], "mpeg1video"),
    ([2, 0, 0, 16], "mpeg2video"),
    ([4, 0, 0, 16], "mpeg4"),
    (*b"DVR ", "mpeg2video"),
    (*b"MMES", "mpeg2video"),
    (*b"LMP2", "mpeg2video"),
    (*b"slif", "mpeg2video"),
    (*b"EM2V", "mpeg2video"),
    (*b"M701", "mpeg2video"),
    (*b"M702", "mpeg2video"),
    (*b"M703", "mpeg2video"),
    (*b"M704", "mpeg2video"),
    (*b"M705", "mpeg2video"),
    (*b"mpgv", "mpeg2video"),
    (*b"BW10", "mpeg1video"),
    (*b"XMPG", "mpeg1video"),
    (*b"MJPG", "mjpeg"),
    (*b"MSC2", "mjpeg"),
    (*b"LJPG", "mjpeg"),
    (*b"dmb1", "mjpeg"),
    (*b"mjpa", "mjpeg"),
    (*b"JR24", "mjpeg"),
    (*b"LJPG", "ljpeg"),
    (*b"JPGL", "mjpeg"),
    (*b"MJLS", "jpegls"),
    (*b"MJPG", "jpegls"),
    (*b"MJLS", "mjpeg"),
    (*b"jpeg", "mjpeg"),
    (*b"IJPG", "mjpeg"),
    (*b"AVRn", "avrn"),
    (*b"ACDV", "mjpeg"),
    (*b"QIVG", "mjpeg"),
    (*b"SLMJ", "mjpeg"),
    (*b"CJPG", "mjpeg"),
    (*b"IJLV", "mjpeg"),
    (*b"MVJP", "mjpeg"),
    (*b"AVI1", "mjpeg"),
    (*b"AVI2", "mjpeg"),
    (*b"MTSJ", "mjpeg"),
    (*b"ZJPG", "mjpeg"),
    (*b"MMJP", "mjpeg"),
    (*b"HFYU", "huffyuv"),
    (*b"FFVH", "ffvhuff"),
    (*b"CYUV", "cyuv"),
    ([0, 0, 0, 0], "rawvideo"),
    ([3, 0, 0, 0], "rawvideo"),
    (*b"I420", "rawvideo"),
    (*b"YUY2", "rawvideo"),
    (*b"Y422", "rawvideo"),
    (*b"V422", "rawvideo"),
    (*b"YUNV", "rawvideo"),
    (*b"UYNV", "rawvideo"),
    (*b"UYNY", "rawvideo"),
    (*b"uyv1", "rawvideo"),
    (*b"2Vu1", "rawvideo"),
    (*b"2vuy", "rawvideo"),
    (*b"yuvs", "rawvideo"),
    (*b"yuv2", "rawvideo"),
    (*b"P422", "rawvideo"),
    (*b"YV12", "rawvideo"),
    (*b"YV16", "rawvideo"),
    (*b"YV24", "rawvideo"),
    (*b"UYVY", "rawvideo"),
    (*b"VYUY", "rawvideo"),
    (*b"IYUV", "rawvideo"),
    (*b"AYUV", "rawvideo"),
    (*b"Y800", "rawvideo"),
    (*b"Y8  ", "rawvideo"),
    (*b"HDYC", "rawvideo"),
    (*b"YVU9", "rawvideo"),
    (*b"VDTZ", "rawvideo"),
    (*b"Y411", "rawvideo"),
    (*b"NV12", "rawvideo"),
    (*b"NV21", "rawvideo"),
    (*b"Y41B", "rawvideo"),
    (*b"Y42B", "rawvideo"),
    (*b"YUV9", "rawvideo"),
    (*b"YVU9", "rawvideo"),
    (*b"auv2", "rawvideo"),
    (*b"YVYU", "rawvideo"),
    (*b"YUYV", "rawvideo"),
    (*b"I410", "rawvideo"),
    (*b"I411", "rawvideo"),
    (*b"I422", "rawvideo"),
    (*b"I440", "rawvideo"),
    (*b"I444", "rawvideo"),
    (*b"J420", "rawvideo"),
    (*b"J422", "rawvideo"),
    (*b"J440", "rawvideo"),
    (*b"J444", "rawvideo"),
    (*b"YUVA", "rawvideo"),
    (*b"I40A", "rawvideo"),
    (*b"I42A", "rawvideo"),
    (*b"RGB2", "rawvideo"),
    (*b"RV15", "rawvideo"),
    (*b"RV16", "rawvideo"),
    (*b"RV24", "rawvideo"),
    (*b"RV32", "rawvideo"),
    (*b"RGBA", "rawvideo"),
    (*b"AV32", "rawvideo"),
    (*b"GREY", "rawvideo"),
    (*b"I09L", "rawvideo"),
    (*b"I09B", "rawvideo"),
    (*b"I29L", "rawvideo"),
    (*b"I29B", "rawvideo"),
    (*b"I49L", "rawvideo"),
    (*b"I49B", "rawvideo"),
    (*b"I0AL", "rawvideo"),
    (*b"I0AB", "rawvideo"),
    (*b"I2AL", "rawvideo"),
    (*b"I2AB", "rawvideo"),
    (*b"I4AL", "rawvideo"),
    (*b"I4AB", "rawvideo"),
    (*b"I4FL", "rawvideo"),
    (*b"I4FB", "rawvideo"),
    (*b"I0CL", "rawvideo"),
    (*b"I0CB", "rawvideo"),
    (*b"I2CL", "rawvideo"),
    (*b"I2CB", "rawvideo"),
    (*b"I4CL", "rawvideo"),
    (*b"I4CB", "rawvideo"),
    (*b"I0FL", "rawvideo"),
    (*b"I0FB", "rawvideo"),
    (*b"FRWU", "frwu"),
    (*b"R10k", "r10k"),
    (*b"r210", "r210"),
    (*b"v210", "v210"),
    (*b"C210", "v210"),
    (*b"v308", "v308"),
    (*b"v408", "v408"),
    (*b"v410", "v410"),
    (*b"yuv4", "yuv4"),
    (*b"IV31", "indeo3"),
    (*b"IV32", "indeo3"),
    (*b"IV41", "indeo4"),
    (*b"IV50", "indeo5"),
    (*b"VP31", "vp3"),
    (*b"VP30", "vp3"),
    (*b"VP40", "vp4"),
    (*b"VP50", "vp5"),
    (*b"VP60", "vp6"),
    (*b"VP61", "vp6"),
    (*b"VP62", "vp6"),
    (*b"VP6A", "vp6a"),
    (*b"VP6F", "vp6f"),
    (*b"FLV4", "vp6f"),
    (*b"VP70", "vp7"),
    (*b"VP71", "vp7"),
    (*b"VP80", "vp8"),
    (*b"VP90", "vp9"),
    (*b"ASV1", "asv1"),
    (*b"ASV2", "asv2"),
    (*b"VCR1", "vcr1"),
    (*b"FFV1", "ffv1"),
    (*b"Xxan", "xan_wc4"),
    (*b"LM20", "mimic"),
    (*b"mrle", "msrle"),
    ([1, 0, 0, 0], "msrle"),
    ([2, 0, 0, 0], "msrle"),
    (*b"MSVC", "msvideo1"),
    (*b"msvc", "msvideo1"),
    (*b"CRAM", "msvideo1"),
    (*b"cram", "msvideo1"),
    (*b"WHAM", "msvideo1"),
    (*b"wham", "msvideo1"),
    (*b"cvid", "cinepak"),
    (*b"DUCK", "truemotion1"),
    (*b"PVEZ", "truemotion1"),
    (*b"MSZH", "mszh"),
    (*b"ZLIB", "zlib"),
    (*b"SNOW", "snow"),
    (*b"4XMV", "4xm"),
    (*b"FLV1", "flv1"),
    (*b"S263", "flv1"),
    (*b"FSV1", "flashsv"),
    (*b"svq1", "svq1"),
    (*b"tscc", "tscc"),
    (*b"ULTI", "ulti"),
    (*b"VIXL", "vixl"),
    (*b"QPEG", "qpeg"),
    (*b"Q1.0", "qpeg"),
    (*b"Q1.1", "qpeg"),
    (*b"WMV3", "wmv3"),
    (*b"WMVP", "wmv3image"),
    (*b"WVC1", "vc1"),
    (*b"WMVA", "vc1"),
    (*b"WVP2", "vc1image"),
    (*b"LOCO", "loco"),
    (*b"WNV1", "wnv1"),
    (*b"YUV8", "wnv1"),
    (*b"AAS4", "aasc"),
    (*b"AASC", "aasc"),
    (*b"RT21", "indeo2"),
    (*b"FPS1", "fraps"),
    (*b"theo", "theora"),
    (*b"TM20", "truemotion2"),
    (*b"TR20", "truemotion2rt"),
    (*b"CSCD", "cscd"),
    (*b"ZMBV", "zmbv"),
    (*b"KMVC", "kmvc"),
    (*b"CAVS", "cavs"),
    (*b"AVS2", "avs2"),
    (*b"mjp2", "jpeg2000"),
    (*b"MJ2C", "jpeg2000"),
    (*b"LJ2C", "jpeg2000"),
    (*b"LJ2K", "jpeg2000"),
    (*b"IPJ2", "jpeg2000"),
    (*b"AVj2", "jpeg2000"),
    (*b"VMnc", "vmnc"),
    (*b"tga ", "targa"),
    (*b"MPNG", "png"),
    (*b"PNG1", "png"),
    (*b"png ", "png"),
    (*b"CLJR", "cljr"),
    (*b"drac", "dirac"),
    (*b"azpr", "rpza"),
    (*b"RPZA", "rpza"),
    (*b"rpza", "rpza"),
    (*b"SP54", "sp5x"),
    (*b"AURA", "aura"),
    (*b"AUR2", "aura2"),
    (*b"dpx ", "dpx"),
    (*b"KGV1", "kgv1"),
    (*b"LAGS", "lagarith"),
    (*b"AMVF", "amv"),
    (*b"ULRA", "utvideo"),
    (*b"ULRG", "utvideo"),
    (*b"ULY0", "utvideo"),
    (*b"ULY2", "utvideo"),
    (*b"ULY4", "utvideo"),
    (*b"ULH0", "utvideo"),
    (*b"ULH2", "utvideo"),
    (*b"ULH4", "utvideo"),
    (*b"UQY0", "utvideo"),
    (*b"UQY2", "utvideo"),
    (*b"UQRA", "utvideo"),
    (*b"UQRG", "utvideo"),
    (*b"UMY2", "utvideo"),
    (*b"UMH2", "utvideo"),
    (*b"UMY4", "utvideo"),
    (*b"UMH4", "utvideo"),
    (*b"UMRA", "utvideo"),
    (*b"UMRG", "utvideo"),
    (*b"VBLE", "vble"),
    (*b"E130", "escape130"),
    (*b"xtor", "dxtory"),
    (*b"ZECO", "zerocodec"),
    (*b"Y41P", "y41p"),
    (*b"AFLC", "flic"),
    (*b"MSS1", "mss1"),
    (*b"MSA1", "msa1"),
    (*b"TSC2", "tscc2"),
    (*b"MTS2", "mts2"),
    (*b"CLLC", "cllc"),
    (*b"MSS2", "mss2"),
    (*b"SVQ3", "svq3"),
    (*b"012v", "012v"),
    (*b"a12v", "012v"),
    (*b"G2M2", "g2m"),
    (*b"G2M3", "g2m"),
    (*b"G2M4", "g2m"),
    (*b"G2M5", "g2m"),
    (*b"FICV", "fic"),
    (*b"CHQX", "hqx"),
    (*b"TDSC", "tdsc"),
    (*b"CUVC", "hq_hqa"),
    (*b"RV40", "rv40"),
    (*b"SPV1", "screenpresso"),
    (*b"RSCC", "rscc"),
    (*b"ISCC", "rscc"),
    (*b"CFHD", "cfhd"),
    (*b"M101", "m101"),
    (*b"M102", "m101"),
    (*b"MAGY", "magicyuv"),
    (*b"M8RG", "magicyuv"),
    (*b"M8RA", "magicyuv"),
    (*b"M8G0", "magicyuv"),
    (*b"M8Y0", "magicyuv"),
    (*b"M8Y2", "magicyuv"),
    (*b"M8Y4", "magicyuv"),
    (*b"M8YA", "magicyuv"),
    (*b"M0RA", "magicyuv"),
    (*b"M0RG", "magicyuv"),
    (*b"M0G0", "magicyuv"),
    (*b"M0Y0", "magicyuv"),
    (*b"M0Y2", "magicyuv"),
    (*b"M0Y4", "magicyuv"),
    (*b"M2RA", "magicyuv"),
    (*b"M2RG", "magicyuv"),
    (*b"M4RA", "magicyuv"),
    (*b"M4RG", "magicyuv"),
    (*b"YLC0", "ylc"),
    (*b"SHQ0", "speedhq"),
    (*b"SHQ1", "speedhq"),
    (*b"SHQ2", "speedhq"),
    (*b"SHQ3", "speedhq"),
    (*b"SHQ4", "speedhq"),
    (*b"SHQ5", "speedhq"),
    (*b"SHQ7", "speedhq"),
    (*b"SHQ9", "speedhq"),
    (*b"FMVC", "fmvc"),
    (*b"SCPR", "scpr"),
    (*b"UCOD", "clearvideo"),
    (*b"AV01", "av1"),
    (*b"MSCC", "mscc"),
    (*b"SRGC", "srgc"),
    (*b"IMM4", "imm4"),
    (*b"BT20", "prosumer"),
    (*b"MWSC", "mwsc"),
    (*b"WCMV", "wcmv"),
    (*b"RASC", "rasc"),
    (*b"HYMT", "hymt"),
    (*b"ARBC", "arbc"),
    (*b"AGM0", "agm"),
    (*b"AGM1", "agm"),
    (*b"AGM2", "agm"),
    (*b"AGM3", "agm"),
    (*b"AGM4", "agm"),
    (*b"AGM5", "agm"),
    (*b"AGM6", "agm"),
    (*b"AGM7", "agm"),
    (*b"LSCR", "lscr"),
    (*b"IMM5", "imm5"),
    (*b"MVDV", "mvdv"),
    (*b"MVHA", "mvha"),
    (*b"MV30", "mv30"),
    (*b"nlc1", "notchlc"),
    (*b"VQC1", "vqc"),
    (*b"VQC2", "vqc"),
    (*b"RTV1", "rtv1"),
    (*b"VMX1", "vmix"),
    (*b"LEAD", "lead"),
];

/// `ff_codec_bmp_tags_unofficial`.
const BMP_TAGS_UNOFFICIAL: &[([u8; 4], &str)] = &[(*b"HEVC", "hevc"), (*b"H265", "hevc")];

/// `ff_codec_wav_tags`, in the order of FFmpeg (the first match wins).
const WAV_TAGS: &[(u32, &str)] = &[
    (0x0001, "pcm_s16le"),
    (0x0001, "pcm_u8"),
    (0x0001, "pcm_s24le"),
    (0x0001, "pcm_s32le"),
    (0x0001, "pcm_s64le"),
    (0x0002, "adpcm_ms"),
    (0x0003, "pcm_f32le"),
    (0x0003, "pcm_f64le"),
    (0x0006, "pcm_alaw"),
    (0x0007, "pcm_mulaw"),
    (0x000A, "wmavoice"),
    (0x0010, "adpcm_ima_oki"),
    (0x0011, "adpcm_ima_wav"),
    (0x0011, "adpcm_zork"),
    (0x0017, "adpcm_ima_oki"),
    (0x0020, "adpcm_yamaha"),
    (0x0022, "truespeech"),
    (0x0031, "gsm_ms"),
    (0x0032, "gsm_ms"),
    (0x0038, "amr_nb"),
    (0x0042, "g723_1"),
    (0x0045, "adpcm_g726"),
    (0x0014, "adpcm_g726"),
    (0x0040, "adpcm_g726"),
    (0x0050, "mp2"),
    (0x0055, "mp3"),
    (0x0057, "amr_nb"),
    (0x0058, "amr_wb"),
    (0x0061, "adpcm_ima_dk4"),
    (0x0062, "adpcm_ima_dk3"),
    (0x0064, "adpcm_g726"),
    (0x0069, "adpcm_ima_wav"),
    (0x0075, "metasound"),
    (0x0083, "g729"),
    (0x00FF, "aac"),
    (0x0111, "g723_1"),
    (0x0130, "sipr"),
    (0x0135, "acelp.kelvin"),
    (0x0160, "wmav1"),
    (0x0161, "wmav2"),
    (0x0162, "wmapro"),
    (0x0163, "wmalossless"),
    (0x0165, "xma1"),
    (0x0166, "xma2"),
    (0x0180, "ftr"),
    (0x0200, "adpcm_ct"),
    (0x0215, "dvaudio"),
    (0x0216, "dvaudio"),
    (0x0270, "atrac3"),
    (0x028E, "msnsiren"),
    (0x028F, "adpcm_g722"),
    (0x0350, "misc4"),
    (0x0401, "imc"),
    (0x0402, "iac"),
    (0x0500, "avc"),
    (0x0501, "avc"),
    (0x1500, "gsm_ms"),
    (0x1501, "truespeech"),
    (0x1600, "aac"),
    (0x1602, "aac_latm"),
    (0x2000, "ac3"),
    (0x2000, "eac3"),
    (0x2001, "dts"),
    (0x2048, "sonic"),
    (0x2048, "sonicls"),
    (0x2222, "g729"),
    (0x6C75, "pcm_mulaw"),
    (0x706D, "aac"),
    (0x4143, "aac"),
    (0x4180, "ftr"),
    (0x594A, "xan_dpcm"),
    (0x729A, "g729"),
    (0x8180, "ftr"),
    (0xA100, "g723_1"),
    (0xA106, "aac"),
    (0xA109, "speex"),
    (0xF1AC, "flac"),
    (0xFFFE, "dfpwm"),
    (0x5346, "adpcm_swf"),
    (0x566F, "vorbis"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_video_codecs() {
        assert_eq!(bmp_codec(*b"H264"), Some("h264"));
        assert_eq!(bmp_codec(*b"xvid"), Some("mpeg4"));
        assert_eq!(bmp_codec(*b"XVID"), Some("mpeg4"));
        assert_eq!(bmp_codec(*b"DX50"), Some("mpeg4"));
        assert_eq!(bmp_codec(*b"FMP4"), Some("mpeg4"));
        assert_eq!(bmp_codec(*b"MJPG"), Some("mjpeg"));
        assert_eq!(bmp_codec(*b"DIV3"), Some("msmpeg4v3"));
        assert_eq!(bmp_codec([0, 0, 0, 0]), Some("rawvideo"));
        assert_eq!(bmp_codec(*b"zzzz"), None);
    }

    #[test]
    fn names_audio_codecs() {
        assert_eq!(wav_codec(0x55, 0), Some("mp3"));
        assert_eq!(wav_codec(0x50, 0), Some("mp2"));
        assert_eq!(wav_codec(0x2000, 0), Some("ac3"));
        assert_eq!(wav_codec(0xFF, 16), Some("aac"));
        assert_eq!(wav_codec(1, 16), Some("pcm_s16le"));
        assert_eq!(wav_codec(1, 8), Some("pcm_u8"));
        assert_eq!(wav_codec(1, 24), Some("pcm_s24le"));
        assert_eq!(wav_codec(1, 0), None);
        assert_eq!(wav_codec(3, 64), Some("pcm_f64le"));
        assert_eq!(wav_codec(3, 16), None);
        assert_eq!(wav_codec(0x11, 8), Some("adpcm_zork"));
        assert_eq!(wav_codec(0x11, 4), Some("adpcm_ima_wav"));
        assert_eq!(wav_codec(0x5346, 4), Some("adpcm_swf"));
        assert_eq!(wav_codec(0x1234_5678, 0), None);
    }

    #[test]
    fn prints_fourccs() {
        assert_eq!(fourcc_string(*b"H264"), "H264");
        assert_eq!(fourcc_string([0x55, 0, 0, 0]), "U[0][0][0]");
        assert_eq!(fourcc_string([1, 0, 0, 0]), "[1][0][0][0]");
    }

    #[test]
    fn has_valid_codec_names() {
        let video = BMP_TAGS.iter().chain(BMP_TAGS_UNOFFICIAL).map(|(_, c)| *c);
        for codec in video.chain(WAV_TAGS.iter().map(|(_, c)| *c)) {
            assert!(crate::codecs::long_name(codec).is_some(), "{codec}");
        }
    }
}
