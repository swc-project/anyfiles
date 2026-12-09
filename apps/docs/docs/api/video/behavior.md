# Video reader behavior

How the reader interprets containers, packets, durations, and other metadata.

## Behavior

The values follow FFmpeg 7.0.2 (ffprobe) where FFmpeg has them. This
section tells the rules that differ between the packages that the guides
compare, and the rules that change with the options.

### Containers

The read functions accept every ISO BMFF file with a `moov` box at the top
level, with any `ftyp` brand, for example `M4A `, `XAVC`, or `cmfc`, or
without `ftyp`, for example a QuickTime file that starts with `moov`,
`mdat`, `wide`, `free`, or `skip`. The format is `mov` for the brand
`qt  ` and for a file without `ftyp`, `3gp` for the brands `3gp*` and
`3g2*`, and `mp4` for the other brands. `detect` of the video family
identifies these files too, except M4A files, which `detect` leaves to the
audio family. HEIF and AVIF images (`meta` without `moov`) are not accepted.

Hint, `mett`, `urim`, `tmcd`, and `gpmd` tracks are data streams. `wvtt` and
`tx3g` tracks are subtitle streams.

Containers that are not in the table, for example Ogg, ASF (WMV), MXF, DV,
and raw elementary streams, are not supported. Audio files that are not ISO
BMFF files, for example MP3, WAV, and FLAC files, are read by
[`@swc/anyfiles-audio`](/api/audio).

### Codec names and codec strings

`codec` is the FFmpeg codec descriptor name for every codec ID of the
container: ffprobe `codec_name`, and PyAV `codec.canonical_name`. It is not
the decoder name, for example PyAV `codec.name`, which can be `'libdav1d'`
for AV1. An unknown codec ID, or a tag that FFmpeg maps to no codec, gives
`codec: null` and keeps `codecTag`. For an encrypted MP4 stream, `codecTag`
is `'encv'` or `'enca'`, and `codec` comes from the original format in the
`sinf/frma` box.

The audio codec names are different from the names of
[`@swc/anyfiles-audio`](/api/audio/metadata#audioinfo):

| `@swc/anyfiles-audio` `codec` | `@swc/anyfiles-video` `codec`                                         |
| ----------------------------- | --------------------------------------------------------------------- |
| `'pcm'`                       | `'pcm_s16le'`, `'pcm_s16be'`, `'pcm_s24le'`, `'pcm_u8'`, and the other FFmpeg PCM names |
| `'pcm-float'`                 | `'pcm_f32le'`, `'pcm_f32be'`, `'pcm_f64le'`, `'pcm_f64be'`           |
| `'alaw'`, `'ulaw'`            | `'pcm_alaw'`, `'pcm_mulaw'`                                           |
| `'mp2'`, `'mp3'`, `'aac'`, `'alac'`, `'flac'`, `'vorbis'`, `'opus'` | The same names |

`codecString` has the form of the
[W3C WebCodecs codec registry](https://www.w3.org/TR/webcodecs-codec-registry/)
when the registry has one, for example `'avc1.64001f'`, `'hvc1.2.4.L30.90'`,
`'av01.0.00M.08'`, `'vp8'`, `'vp09.00.10.08'`, `'mp4a.40.2'`, `'mp4a.6B'`,
`'opus'`, `'flac'`, `'vorbis'`, or `'ac-3'`. For an ISO BMFF
stream with no registry form, it is the RFC 6381 form: `'mp4v.20.<pl>'` for
MPEG-4 Part 2, and the sample-entry type for the other codecs, for example
`'alac'`, `'sowt'`, `'s263'`, or `'apch'`. It is `null` for data, subtitle,
and attachment streams, and for the streams of other containers that have no
registry form.

### Reads

The default reads the headers and the first packets of each stream. A file
function reads only the byte ranges that it needs. A stream or a source
reads aligned blocks. See [Reads of a source](/api/video/reading#reads-of-a-source).

### Fragmented MP4

The fragments (`moof` boxes) of a fragmented MP4 file that the function
reads depend on the input, as in FFmpeg:

- A file path, bytes, a `Blob`, and a seekable Python file object: every
  fragment, unless a `sidx` box covers the file. Then the first fragment
  only, as FFmpeg does. The function reads only the box headers and the
  `traf` boxes, and seeks over the media data.
- A `VideoSource`, the Python `read` callable, and a forward-only stream:
  the first fragment only, as FFmpeg does for a pipe. Each fragment would
  cost one request over HTTP.
- With `scan`: every fragment for every input, also when a `sidx` box covers
  the file.

These values come from the fragments that the function reads: the average
frame rate, the stream bitrates and sizes, `frameCount`, and the fragment
part of `variableFrameRate`. `frameCount` is `null` unless every fragment is
read. `allFragmentsRead` tells which case applies. When it is false and you
need the values of the whole file, call the function again with
`scan: true`:

```js
import { readVideoInfoSource } from '@swc/anyfiles-video'

let info = await readVideoInfoSource(source)
if (info.fragmented && !info.allFragmentsRead) {
  info = await readVideoInfoSource(source, { scan: true })
}
```

With the default options, the values are the same as the values of ffprobe
and PyAV for a local file, also with a `sidx` box that covers the file. With
`scan`, the values cover the whole file, so they can differ from ffprobe and
PyAV. MediaInfo and mp4box read every fragment; see their guides.

An init segment without fragments has `duration: null` and a `frameCount`
of 0.

### First packets

With `firstPackets` (default true), the function reads, for each video and
audio stream, the packets from the start of the stream until it has the
parameter sets and the first access unit. It reads at most `probeSize` input
bytes in total, counted from the position where the step starts, as
ffprobe. For MP4 and Matroska files, it reads only the first sample of each
track. It also reads the first sample of a `tmcd` track.

From these packets, the function takes:

- For MPEG-TS, MPEG-PS, AVI, and FLV, which store no codec configuration:
  the values of the H.264, HEVC, and VVC parameter sets (the size, the
  profile, the level, the tier, the bit depth, the chroma subsampling, the
  color, the field order, the frame rate of the VUI, and the sample aspect
  ratio), the MPEG-2 sequence header, the AV1 sequence header, and the
  AAC, AC-3, E-AC-3, DTS, and MP3 frame headers. With `firstPackets: false`,
  these fields are `null` for these containers.
- For every container:
  - HDR10+ metadata, and the mastering display and the content light level
    from the bitstream when the container does not store them. The value of
    the container wins, as in FFmpeg.
  - The presence of a Dolby Vision RPU.
  - The VP8 and VP9 profile, bit depth, chroma subsampling, and color when
    the container has no `vpcC` box or `CodecPrivate`.
  - The H.264 and HEVC field order when the container has no `fiel` box or
    `FieldOrder` element.
  - The DTS, TrueHD, AC-3, and E-AC-3 variant in `profile`, for example
    `'DTS-HD MA'`, `'Dolby TrueHD + Dolby Atmos'`, or
    `'Dolby Digital Plus + Dolby Atmos'`.
  - AAC with implicit SBR and PS: `profile` `'HE-AAC'` or `'HE-AACv2'`, and
    the output `sampleRate`.
  - `closedCaptions`: the captions that FFmpeg exports as A/53 side data
    (`GA94` in H.264 and HEVC SEI, AV1 ITU-T T.35 metadata, and the MPEG-2
    user-data formats).
  - The start timecode. See [Timecode](#timecode).
- Packet timing, for the frame rates and the variable-frame-rate test. The
  step reads the packet headers of an analysis window, as FFmpeg does: until
  each video stream has 20 timestamp intervals (40 for a time base coarser
  than 0.5 ms), up to 5 seconds of the stream (7 s for MPEG-TS and MPEG-PS,
  90 s for FLV), or up to `probeSize`. For Matroska and FLV, it also reads
  the timestamps of up to 129 Matroska blocks or 31 FLV video tags, as
  MediaInfo does. This walk reads only block and tag headers, and
  `probeSize` does not limit it.

A stream with no packets in the range keeps the fields of this step `null`.
A recording that starts in the middle of a group of pictures at a high
bitrate can need a larger `probeSize`, as with ffprobe.

With `firstPackets: false`, the values that need the packet timing are
`null`: the measured `frameRateRational` and the `baseFrameRate` estimate
for MPEG-TS, MPEG-PS, Matroska without `DefaultDuration`, and FLV without a
frame rate, and `variableFrameRate` for Matroska and FLV. The values of the
container headers stay: MP4 `stts`, Matroska `DefaultDuration`, FLV
`onMetaData`, and AVI `strh`.

### Duration

| Format              | Source of `duration`                                    | `durationExact` |
| ------------------- | ------------------------------------------------------- | --------------- |
| MP4                 | The `mvhd` duration, else the longest track.            | true            |
| Fragmented MP4      | The `mehd` box, else the `sidx` boxes, else the end of the last fragment in `mfra`/`tfra`. | true |
|                     | Else the last `moof` box in the last 4 MiB of the file. | false           |
| Matroska            | The `Duration` element, else the `DURATION` tags.       | true            |
|                     | Else the last Cluster timestamp plus its block durations, from `Cues` or from a backward search of up to 64 MiB at the end of the file. This also works for a file of unknown size, as MediaRecorder writes. When no valid Cluster is found, `duration` is `null`. | false |
| FLV                 | `onMetaData.duration`.                                  | true            |
|                     | Else the timestamp of the last tag.                     | false           |
| AVI                 | The end of the longest stream, as FFmpeg computes it from the stream headers and the index. | true |
| MPEG-TS, MPEG-PS    | The last PTS in the last 2 MiB minus the first PTS in the first 2 MiB, with wraparound. When this is negative or more than 24 hours, for example in a cut file, the size × 8 / the bitrate of the first packets, or `null`. | false |

With `scan`, the function measures the duration from all the timestamps for
every format, and `durationExact` is true.

The duration of a stream:

- MP4: from the `mdhd` box and the edit list, as FFmpeg: the smaller of the
  `mdhd` duration and the edit-list duration. `startTime` is the time of the
  empty edits.
- Matroska: from the `DURATION` tag of the stream, else `null`. FFmpeg gives
  no stream duration for Matroska.
- Other formats: from the stream timestamps when they are known.

### Frame counts, sizes, and bitrates

Without `scan`, `frameCount` and `size` come from the boxes and tags that
are cheap to read:

- MP4: the number and the sum of the sample sizes of the `stsz` box. For a
  fragmented MP4 file, the samples in `moov` plus the samples of every
  fragment, when every fragment is read, else `null`.
- Matroska: the `NUMBER_OF_FRAMES` and `NUMBER_OF_BYTES` tags.
- AVI: the index.
- Other formats: `null`.

`frameCount` is never an estimate. To get an estimate, compute
`Math.round(duration * frameRate)`. With `scan`, the function counts the
packets, as `ffprobe -count_packets`, and adds their sizes. A file that ends
inside the media data gives the count of the packets that are present.

The bitrate of a stream:

- MP4: the sum of the sample sizes × 8 × the time scale / the sum of the
  `stts` sample durations, before the edit list, as FFmpeg and mp4box
  compute it. For a fragmented MP4 file, the sizes and durations of the
  fragments that the function reads. A stored `btrt` or `esds` value only
  when the sample sizes are not known.
- Matroska: the `BPS` tag, else `NUMBER_OF_BYTES` × 8 / the duration, else
  `null` without `scan`.
- Other formats: the value of the stream header (`strh`, `onMetaData`), else
  `null` without `scan`.

### Frame rates

`frameRateRational` is the average frame rate, ffprobe `avg_frame_rate`. It
follows FFmpeg:

- When the container stores it: the MP4 `stts` box (plus the sample
  durations of the fragments that the function reads), the Matroska
  `DefaultDuration` element, FLV `onMetaData.framerate`, and the AVI `strh`
  rate.
- Else the rule of `avformat_find_stream_info`, from the packet durations of
  the analysis window (see [First packets](#first-packets)), rounded to a
  standard rate within 1%. For example, 25p H.264 in MPEG-TS gives 25, and
  29.97 H.264 in FLV without `framerate` gives 1000/33 (the time base of FLV
  is 1 ms). A Matroska file without `DefaultDuration` gives the values of
  ffprobe, for example 1000/33 for 30000/1001 video. Soft-telecine MPEG-2
  gives the value of ffprobe, not the film rate.
- When the packets have no durations: `baseFrameRate` when the timestamp
  intervals agree with it, else `null`, as ffprobe gives `0/0`. For example,
  a MediaRecorder WebM file gives 30/1 when its timestamps are regular, and
  `null` when they jitter.

`scan` does not change a value from these sources, as
`ffprobe -count_packets` does not, except for the fragments of a fragmented
MP4 file. When the sources give no value, `scan` gives the average of the
whole file: (the number of distinct timestamps − 1) / (the largest
timestamp − the smallest timestamp), as `slowFps` of @remotion/media-parser.

`baseFrameRate` is ffprobe `r_frame_rate`: the `stts` duration when all the
entries except the last have the same duration, the Matroska
`DefaultDuration`, else a standard rate that FFmpeg estimates from the
timestamp intervals of the analysis window, else the frame rate of the
codec. `guessedFrameRate` follows `av_guess_frame_rate`: the codec frame
rate when the average and base rates disagree for MPEG-1, MPEG-2, H.264, or
VC-1, else `baseFrameRate` or `frameRateRational`.

### Variable frame rate

`variableFrameRate` follows the `FrameRate_Mode` rule of MediaInfoLib 26.10,
with the jitter test of its development version (commit `2d8698be`). The
container rule comes first. The codec rule applies only when the container
rule gives no value.

- MP4 and MOV: the minimum and maximum sample durations of the `stts` box,
  without one odd first and one odd last entry when the box has 2 or 3
  entries. A spread of at most 2 ticks that is at most 10% of the shortest
  duration is jitter. When the decode durations vary, the function uses the
  presentation durations of the `ctts` box. The result is true when the
  difference of the two rates is 0.001 fps or more. A fragmented file adds
  the sample durations of the fragments that the function reads.
- Matroska: the `BlockDuration` values, then the intervals of up to 129 block
  timestamps, then the statistics tags, as MediaInfo does.
- FLV: false when `onMetaData` has a frame rate. Else the intervals of up to
  31 tag timestamps.
- AVI: true for a stream header rate of 120 fps, the convention for VFR in
  AVI. Else no value.
- MPEG-TS and MPEG-PS: no value.
- When the container rule gives no value: true for an H.264 stream whose SPS
  has `timing_info_present_flag` 1 and `fixed_frame_rate_flag` 0, else
  `null`.

`scan` does not change the value, except for a fragmented MP4 file whose
`allFragmentsRead` is false without `scan`. MediaInfo reads every fragment,
so in that case the default can differ from MediaInfo when the rate changes
after the first fragment.

### HDR

`hdrFormats` lists the HDR formats of a video stream, in this order:

| Value            | Rule |
| ---------------- | ---- |
| `'dolby-vision'` | A `dvcC`, `dvvC`, or `dvwC` box, a Matroska Dolby Vision `BlockAdditionMapping`, or a Dolby Vision RPU in the first packet. |
| `'hdr10'`        | `colorTransfer` `'smpte2084'`, `colorPrimaries` `'bt2020'`, a bit depth of 10 or more, and a mastering display from the container or the bitstream, as MediaInfo. Also a Dolby Vision stream with `blSignalCompatibilityId` 1 or 6. |
| `'hdr10+'`       | An SMPTE ST 2094-40 payload in the first packet, or a Matroska HDR10+ `BlockAddition`. No static metadata is necessary. |
| `'hlg'`          | `colorTransfer` `'arib-std-b67'`, or a Dolby Vision stream with `blSignalCompatibilityId` 4. |

A PQ stream without a mastering display ("PQ10") gets no `'hdr10'`. To find
every PQ stream, check `colorTransfer === 'smpte2084'`. A Dolby Vision
profile 5 stream gets only `'dolby-vision'`. With `firstPackets: false`,
the values that only the bitstream has, for example HDR10+, are not found.

### Rotation and display size

`rotation` comes from the product of the `mvhd` and `tkhd` matrices, as in
FFmpeg, from the Matroska `ProjectionPoseRoll` element, or from a display
matrix in the bitstream. It is the clockwise angle to turn the coded picture
so that it is upright. For a portrait video from a phone, it is 90, the same
value as MediaInfo and @remotion/media-parser. ffprobe shows −90 in
`side_data_list`, and the display matrix of PyAV gives −90.

`displayWidth` is `width` × the sample aspect ratio, rounded to the nearest
integer. `displayHeight` is `height`. When `rotation` is 90 or 270, the two
values are swapped.

### Timecode

`timecode` is the first of these values:

1. The first sample of a `tmcd` track (MOV and MP4).
2. The Matroska `TIMECODE` tag.
3. The GOP header of the first MPEG-2 GOP.
4. The H.264 `pic_timing` SEI or the HEVC time code SEI of the first access
   unit, for example in AVCHD files.

`tags.timecode` is set where FFmpeg sets it: on the `tmcd` stream, on the
video stream that refers to it, and in the container tags of a MOV file;
and on the video stream of an MPEG-2 file. The Sony `NonRealTimeMeta` XML is
not read.

### Tags

`tags` has the keys and the values that ffprobe prints, for example
`major_brand`, `compatible_brands`, `creation_time`, `encoder`,
`handler_name`, `vendor_id`, `language`, `timecode`, `title`, `artist`,
`date`, `location`, the `com.apple.quicktime.*` keys, and the Matroska tags
with their case, for example `DURATION`, `BPS`, and `ENCODER`. The
`creation_time` tag has the form of ffprobe, with 6 digits for the fraction
of a second. The creation time of a track is in the `creation_time` tag of
the stream. The `INFO` tags of an AVI file use the names of FFmpeg, for
example `software` for `ISFT`.

When a key occurs more than once, the first value is kept. A value that is
not valid UTF-8 is decoded as Latin-1. With `tags: false`, every `tags` map
is empty.

### Language

`language` is the ISO 639-2 code of the stream:

- MP4: the language of the `mdhd` box, with `'und'` kept. A terminology
  code (639-2/T) becomes the bibliographic code (639-2/B), for example
  `'deu'` becomes `'ger'` and `'fra'` becomes `'fre'`. The `language` tag
  keeps the code of the file, as ffprobe prints it.
- Matroska: the `Language` element, `'eng'` when the element is missing, as
  the Matroska specification says. `'und'` gives `null`, because FFmpeg sets
  no `language` tag for it.
- MPEG-TS: the ISO 639 language descriptor.

`languageTag` is a BCP 47 tag: the Matroska `LanguageBCP47` element or the
MP4 `elng` box when the file has one, else the 639-2 code mapped to the
shortest tag, for example `'de'` for `'ger'`. It is `null` for `'und'`. Use
`languageTag` to compare languages.
