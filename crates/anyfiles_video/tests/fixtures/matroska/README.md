# Matroska and WebM fixtures

Small files for `tests/matroska.rs`. Git LFS stores them. The static
FFmpeg 7.0.2 build made them; `ebml_edit.py` (Python 3) made the variants
that the FFmpeg muxer cannot write. mkvmerge was not available.

The input files:

```sh
cat > subs.srt <<'SRT'
1
00:00:00,100 --> 00:00:00,500
Hello

2
00:00:00,600 --> 00:00:00,900
World
SRT
cat > subs.ass <<'ASS'
[Script Info]
ScriptType: v4.00+
PlayResX: 160
PlayResY: 120

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Sample,12,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,1,0,2,10,10,10,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:00.20,0:00:00.80,Default,,0,0,0,,Bonjour
ASS
printf '\x00\x01\x00\x00\x00\x04\x00\x40\x00\x03\x00\x00sample font data, not a real font\n' > sample.ttf
cat > chapters.txt <<'META'
;FFMETADATA1
title=Matroska sample
artist=anyfiles
[CHAPTER]
TIMEBASE=1/1000
START=0
END=400
title=Intro
[CHAPTER]
TIMEBASE=1/1000
START=400
END=1000
title=Main part
META
ffmpeg -f lavfi -i testsrc=size=64x48:rate=1 -frames:v 1 cover.jpg
```

The fixtures:

```sh
V='-f lavfi -i testsrc=size=160x120:rate=25:duration=1'
A='-f lavfi -i sine=frequency=440:sample_rate=48000:duration=1'

# VP9 + Opus, and VP8 + Vorbis.
ffmpeg $V $A -c:v libvpx-vp9 -b:v 200k -deadline realtime -cpu-used 8 -pix_fmt yuv420p \
  -c:a libopus -b:a 48k -ac 2 vp9-opus.webm
ffmpeg $V $A -c:v libvpx -b:v 200k -deadline realtime -cpu-used 8 \
  -c:a libvorbis -b:a 64k -ac 2 vp8-vorbis.webm

# H.264 + AAC with SRT and ASS subtitles, chapters, segment tags, a font
# attachment, and a cover image attachment.
ffmpeg $V $A -i subs.srt -i subs.ass -i chapters.txt -map 0:v -map 1:a -map 2 -map 3 \
  -map_metadata 4 -map_chapters 4 \
  -c:v libx264 -preset veryfast -profile:v high -pix_fmt yuv420p -g 25 -c:a aac -b:a 64k -ac 2 \
  -c:s:0 srt -c:s:1 ass \
  -metadata:s:a:0 language=fre -metadata:s:a:0 title="French audio" \
  -metadata:s:s:0 language=eng -metadata:s:s:1 language=ger \
  -attach sample.ttf -metadata:s:4 mimetype=application/x-truetype-font \
  -attach cover.jpg -metadata:s:5 mimetype=image/jpeg -metadata:s:5 filename=cover.jpg \
  h264-aac-subs.mkv

# HEVC Main 10 with PQ and BT.2020; ebml_edit.py adds MasteringMetadata,
# MaxCLL, and MaxFALL.
ffmpeg -f lavfi -i testsrc=size=160x120:rate=25:duration=1 -c:v libx265 -pix_fmt yuv420p10le \
  -x265-params log-level=error -color_primaries bt2020 -color_trc smpte2084 \
  -colorspace bt2020nc -color_range tv hevc-src.mkv
python3 ebml_edit.py hdr10 hevc-src.mkv hevc-hdr10.mkv

# 30000/1001 HEVC without DefaultDuration. FFmpeg runs no parser on HEVC
# in Matroska.
ffmpeg -f lavfi -i testsrc=size=160x120:rate=30000/1001:duration=1 -c:v libx265 \
  -x265-params log-level=error hevc-src-2997.mkv
python3 ebml_edit.py no-default-duration hevc-src-2997.mkv hevc-2997.mkv

# 30000/1001 H.264, two AAC tracks, and SRT with languages and disposition
# flags; ebml_edit.py removes the DefaultDuration of the video track.
ffmpeg -f lavfi -i testsrc=size=160x120:rate=30000/1001:duration=1 $A \
  -f lavfi -i sine=frequency=880:sample_rate=44100:duration=1 -i subs.srt \
  -map 0:v -map 1:a -map 2:a -map 3 -c:v libx264 -preset veryfast -pix_fmt yuv420p -g 30 \
  -c:a aac -b:a 32k -ac 1 -c:s srt \
  -metadata:s:a:0 language=eng -metadata:s:a:1 language=jpn -metadata:s:s:0 language=spa \
  -metadata:s:v:0 language=und \
  -disposition:v:0 default -disposition:a:0 default+original \
  -disposition:a:1 comment+visual_impaired+dub \
  -disposition:s:0 forced+hearing_impaired+descriptions \
  -default_mode passthrough flags-src.mkv
python3 ebml_edit.py no-default-duration flags-src.mkv flags.mkv

# Header stripping of the H.264 frames, zlib for the AAC frames and
# CodecPrivate.
python3 ebml_edit.py encodings flags-src.mkv encodings.mkv

# Stereo mode, projection roll, Dolby Vision mapping, LanguageBCP47,
# DateUTC, mkvmerge statistics tags without an Info Duration, and tags of
# the segment, a chapter, and an attachment.
python3 ebml_edit.py features h264-aac-subs.mkv features.mkv

# MS-MPEG-4 v2 and MS ADPCM: FFmpeg writes V_MS/VFW/FOURCC with a
# BITMAPINFOHEADER and A_MS/ACM with a WAVEFORMATEX.
ffmpeg $V -f lavfi -i sine=frequency=440:sample_rate=22050:duration=1 \
  -c:v msmpeg4v2 -q:v 31 -c:a adpcm_ms -ac 2 vfw-acm.mkv

# A MediaRecorder-like WebM: VP8 with timestamps that jitter (MediaInfo:
# VFR), Opus, a Segment and Clusters of unknown size, no SeekHead, Cues,
# Duration, or DefaultDuration.
ffmpeg -f lavfi -i testsrc=size=160x120:rate=30:duration=1.5 \
  -f lavfi -i sine=frequency=440:sample_rate=48000:duration=1.5 \
  -vf "settb=1/1000,setpts=(N/30+mod(N*7\,5)*0.002)/TB" -fps_mode passthrough \
  -enc_time_base:v 1/1000 -c:v libvpx -b:v 150k -deadline realtime -cpu-used 8 \
  -c:a libopus -b:a 32k -ac 1 -live 1 -cluster_time_limit 400 -f webm - > live.webm
python3 ebml_edit.py media-recorder live.webm media-recorder.webm
```

The expected values in `tests/matroska.rs` come from
`ffprobe -show_streams -show_format -show_chapters -of json`, from
`ffprobe -count_packets` and `-show_packets` for `scan`, and from MediaInfo
(libmediainfo 26) for `variableFrameRate`. Where §5 of the design differs
from ffprobe (for example the duration of a file without an Info
`Duration`), the test says so.
