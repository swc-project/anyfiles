# Video metadata and streams

The container and stream fields returned by the video metadata functions.

## `VideoInfo`

The info of a video file.

| Node.js            | Python              | Type                         | Description |
| ------------------ | ------------------- | ---------------------------- | ----------- |
| `format`           | `format`            | `VideoFormat`                | The format of the file. An M4A file and other audio-only ISO BMFF files are `'mp4'`. |
| `formatLongName`   | `format_long_name`  | `string`                     | The FFmpeg long name of the format, for example `'QuickTime / MOV'`. |
| `mimeType`         | `mime_type`         | `string`                     | The MIME type. For the MP4 family, `'audio/mp4'` when there is no video stream other than attached pictures. |
| `codecs`           | `codecs`            | `string \| null`             | The `codecs` parameter of the MIME type: the `codecString` of each stream that has one, in order, joined with `,`. |
| `size`             | `size`              | `number \| null`             | The size of the input in bytes. `null` for a stream or a source without a size, until the function reads to the end. |
| `truncated`        | `truncated`         | `boolean`                    | The input ends before the end that the container declares, for example a cut upload. |
| `duration`         | `duration`          | `number \| null`             | The duration in seconds (ffprobe `format.duration`). See [Duration](/api/video/behavior#duration). |
| `durationExact`    | `duration_exact`    | `boolean`                    | The container stores the duration, or `scan` measured it. False for an estimate. |
| `startTime`        | `start_time`        | `number \| null`             | The start time in seconds (ffprobe `format.start_time`). |
| `bitrate`          | `bitrate`           | `number \| null`             | The overall bitrate in bits per second: the size × 8 / the duration. |
| `streams`          | `streams`           | `Stream[]`                   | Every stream, in FFmpeg stream order. See [Streams](#streams). |
| `video`            | `video`             | `VideoStream \| null`        | The default video stream, or the first video stream that is not an attached picture. |
| `audio`            | `audio`             | `AudioStream \| null`        | The default audio stream, or the first audio stream. |
| `tags`             | `tags`              | `Record<string, string>`     | The metadata of the container, with the keys of ffprobe. See [Tags](/api/video/behavior#tags). |
| `creationTime`     | `creation_time`     | `string \| null` / `datetime \| None` | The creation time. Node.js: an ISO 8601 string in UTC with milliseconds. Python: a timezone-aware `datetime` in UTC. `null` when the file has none, or when it is 0. |
| `modificationTime` | `modification_time` | `string \| null` / `datetime \| None` | The modification time, in the same form. |
| `location`         | `location`          | `Location \| null`           | The location of the recording. See [`Chapter` and `Location`](#chapter-and-location). |
| `timecode`         | `timecode`          | `string \| null`             | The start timecode, `'HH:MM:SS:FF'`, or `'HH:MM:SS;FF'` for drop frame. See [Timecode](/api/video/behavior#timecode). |
| `chapters`         | `chapters`          | `Chapter[]`                  | The chapters. |

In Python, `VideoInfo` is the class of AVI, FLV, MPEG-TS, and MPEG-PS files,
and the base class of `Mp4Info` and `MatroskaInfo`. In Node.js, `VideoInfo`
is a union of `Mp4Info`, `MatroskaInfo`, and `OtherVideoInfo`; check
`format` to narrow it. In Python, `tags` returns a new `dict` at each
access.

### MP4 fields

An MP4, M4A, MOV, or 3GP file also has these fields. In Node.js, the object
has `format: 'mp4'`, `'mov'`, or `'3gp'`. In Python, the object is an
`Mp4Info`.

| Node.js            | Python               | Type             | Description |
| ------------------ | -------------------- | ---------------- | ----------- |
| `majorBrand`       | `major_brand`        | `string \| null` | The major brand of the `ftyp` box with its padding, for example `'qt  '`. `null` for a QuickTime file without `ftyp`. |
| `minorVersion`     | `minor_version`      | `number \| null` | The minor version of the `ftyp` box. |
| `compatibleBrands` | `compatible_brands`  | `string[]`       | The compatible brands. In Python, a tuple. |
| `fastStart`        | `fast_start`         | `boolean`        | The `moov` box comes before the first `mdat` box. |
| `fragmented`       | `fragmented`         | `boolean`        | The `moov` box has an `mvex` box: the file is fragmented, or it is an init segment. |
| `allFragmentsRead` | `all_fragments_read` | `boolean`        | For a fragmented MP4 file: the values that come from the fragments cover every fragment. False when they come from the first fragment only. True for a file that is not fragmented. See [Fragmented MP4](/api/video/behavior#fragmented-mp4). |
| `timescale`        | `timescale`          | `number`         | The time scale of the `mvhd` box. `Math.round(info.duration * info.timescale)` gives the `mvhd` duration. |

### Matroska fields

A Matroska or WebM file also has these fields. In Node.js, the object has
`format: 'mkv'` or `'webm'`. In Python, the object is a `MatroskaInfo`.

| Node.js          | Python             | Type             | Description |
| ---------------- | ------------------ | ---------------- | ----------- |
| `docType`        | `doc_type`         | `string`         | The EBML document type: `'matroska'` or `'webm'`. |
| `docTypeVersion` | `doc_type_version` | `number`         | The EBML document type version. |
| `muxingApp`      | `muxing_app`       | `string \| null` | The `MuxingApp` element. |
| `writingApp`     | `writing_app`      | `string \| null` | The `WritingApp` element. |

## Streams

Each stream has the [common fields](#common-fields) and the fields of its
kind. In Node.js, `Stream` is a union, discriminated by `kind`. In Python,
each kind is a subclass of `Stream` with a `Literal` `kind`: `VideoStream`,
`AudioStream`, `SubtitleStream`, `DataStream`, and `AttachmentStream`.

```js
const audio = info.streams.filter((stream) => stream.kind === 'audio')
audio.map((stream) => stream.languageTag) // => ['de']
```

```python
import anyfiles_video

audio = [s for s in info.streams if isinstance(s, anyfiles_video.AudioStream)]
[s.language_tag for s in audio]  # => ['de']
```

### Common fields

| Node.js         | Python            | Type                     | Description |
| --------------- | ----------------- | ------------------------ | ----------- |
| `index`         | `index`           | `number`                 | The index of the stream. Equal to the FFmpeg stream index, as in `-map 0:<index>`. |
| `id`            | `id`              | `number \| null`         | The MP4 track ID, the Matroska track number, the MPEG-TS PID, or the MPEG-PS stream ID. |
| `kind`          | `kind`            | `string`                 | `'video'`, `'audio'`, `'subtitle'`, `'data'`, or `'attachment'`. |
| `codec`         | `codec`           | `string \| null`         | The FFmpeg codec name, for example `'h264'`, `'aac'`, `'pcm_s16le'`, or `'mov_text'`. See [Codec names and codec strings](/api/video/behavior#codec-names-and-codec-strings). |
| `codecLongName` | `codec_long_name` | `string \| null`         | The FFmpeg long name of the codec, for example `'H.264 / AVC / MPEG-4 AVC / MPEG-4 part 10'`. |
| `codecTag`      | `codec_tag`       | `string \| null`         | The sample-entry type, the FourCC, or the Matroska `CodecID`, for example `'avc1'`, `'encv'`, or `'V_VP9'`. |
| `codecString`   | `codec_string`    | `string \| null`         | The RFC 6381 codec string, for example `'avc1.64001f'` or `'mp4a.40.2'`. |
| `profile`       | `profile`         | `string \| null`         | The profile with the FFmpeg name, for example `'High'`, `'Main 10'`, `'LC'`, `'HE-AAC'`, or `'DTS-HD MA + DTS:X'`. |
| `level`         | `level`           | `string \| null`         | The level as text: `'4.1'` (H.264), `'5.1'` (HEVC, VVC), `'5.0'` (AV1), `'4.1'` (VP9), `'Main'` or `'High'` (MPEG-2), `'1b'` (H.264 level 1b). |
| `levelIdc`      | `level_idc`       | `number \| null`         | The level as the integer of ffprobe `level`: 41 for H.264 4.1, 153 for HEVC 5.1, 12 for AV1 `seq_level_idx` 12. |
| `timeBase`      | `time_base`       | `Rational \| null` / `Fraction \| None` | The time base of the timestamps, for example 1/90000. For MP4, 1/the `mdhd` time scale. |
| `startTime`     | `start_time`      | `number \| null`         | The time of the first sample in seconds, after the edit list. |
| `startPts`      | `start_pts`       | `number \| null`         | `startTime` in `timeBase` units (ffprobe `start_pts`). |
| `duration`      | `duration`        | `number \| null`         | The duration in seconds. |
| `durationTs`    | `duration_ts`     | `number \| null`         | `duration` in `timeBase` units (ffprobe `duration_ts`). |
| `bitrate`       | `bitrate`         | `number \| null`         | The average bitrate in bits per second. See [Frame counts, sizes, and bitrates](/api/video/behavior#frame-counts-sizes-and-bitrates). |
| `frameCount`    | `frame_count`     | `number \| null`         | The number of frames of a video stream, or the number of packets of another stream. Never an estimate. |
| `size`          | `size`            | `number \| null`         | The size of the stream data in bytes. |
| `language`      | `language`        | `string \| null`         | The ISO 639-2 language code, for example `'eng'` or `'und'`. See [Language](/api/video/behavior#language). |
| `languageTag`   | `language_tag`    | `string \| null`         | The language as a BCP 47 tag with the shortest subtags, for example `'en'` or `'pt-BR'`. `null` for `'und'`. |
| `title`         | `title`           | `string \| null`         | The Matroska track name or the MP4 user-data name. |
| `disposition`   | `disposition`     | `Disposition`            | The flags of the stream. See [`Disposition`](#disposition). |
| `encrypted`     | `encrypted`       | `boolean`                | The stream is encrypted: an MP4 `encv` or `enca` sample entry, or a Matroska `ContentEncryption`. |
| `attachment`    | `attachment`      | `Attachment \| null`     | The file of an attached picture or an attachment stream. |
| `tags`          | `tags`            | `Record<string, string>` | The metadata of the stream, with the keys of ffprobe. See [Tags](/api/video/behavior#tags). |

`Attachment` has `fileName`, `mimeType`, `description`, `size`, and `data`
(Python: `file_name`, `mime_type`, `description`, `size`, and `data`).
`data` is a `Buffer` (`bytes`) when `attachmentData` is true, and `null`
otherwise.

`Rational` is `{ numerator, denominator }` in Node.js. Python uses
`fractions.Fraction`.

### Video streams

A video stream (`kind: 'video'`) also has these fields. The rules of each
value are in [Behavior](/api/video/behavior#behavior).

| Node.js              | Python                 | Type                        | Description |
| -------------------- | ---------------------- | --------------------------- | ----------- |
| `width`, `height`    | `width`, `height`      | `number \| null`            | The coded size after the cropping that the codec signals. |
| `displayWidth`, `displayHeight` | `display_width`, `display_height` | `number \| null` | The size that a player shows. See [Rotation and display size](/api/video/behavior#rotation-and-display-size). |
| `sampleAspectRatio`  | `sample_aspect_ratio`  | `Rational \| null`          | The sample (pixel) aspect ratio. |
| `displayAspectRatio` | `display_aspect_ratio` | `Rational \| null`          | The display aspect ratio, before the rotation. |
| `rotation`           | `rotation`             | `0 \| 90 \| 180 \| 270`     | The degrees to turn the coded picture clockwise so that it is upright. |
| `mirrored`           | `mirrored`             | `boolean`                   | The display matrix also mirrors the picture horizontally. |
| `frameRate`          | `frame_rate`           | `number \| null`            | The average frame rate (ffprobe `avg_frame_rate`) as a number. See [Frame rates](/api/video/behavior#frame-rates). |
| `frameRateRational`  | `frame_rate_rational`  | `Rational \| null`          | The average frame rate as a rational. |
| `baseFrameRate`      | `base_frame_rate`      | `Rational \| null`          | The base frame rate (ffprobe `r_frame_rate`, PyAV `base_rate`). |
| `guessedFrameRate`   | `guessed_frame_rate`   | `Rational \| null`          | The frame rate of `av_guess_frame_rate` (PyAV `guessed_rate`). |
| `variableFrameRate`  | `variable_frame_rate`  | `boolean \| null`           | True for a variable frame rate, with the rules of MediaInfo `FrameRate_Mode`. `null` when it is not known. See [Variable frame rate](/api/video/behavior#variable-frame-rate). |
| `bitDepth`           | `bit_depth`            | `number \| null`            | The bit depth of a sample. |
| `chromaSubsampling`  | `chroma_subsampling`   | `string \| null`            | `'4:2:0'`, `'4:2:2'`, `'4:4:4'`, or `'4:0:0'`. |
| `pixelFormat`        | `pixel_format`         | `string \| null`            | The FFmpeg pixel format, for example `'yuv420p'` or `'yuv420p10le'`. Never a `yuvj` format: the full range is in `colorRange`. |
| `colorPrimaries`     | `color_primaries`      | `string \| null`            | The FFmpeg name of the color primaries, for example `'bt709'` or `'bt2020'`. |
| `colorTransfer`      | `color_transfer`       | `string \| null`            | The FFmpeg name of the transfer characteristics, for example `'bt709'`, `'smpte2084'` (PQ), or `'arib-std-b67'` (HLG). |
| `colorSpace`         | `color_space`          | `string \| null`            | The FFmpeg name of the matrix coefficients, for example `'bt709'` or `'bt2020nc'`. |
| `colorRange`         | `color_range`          | `'tv' \| 'pc' \| null`      | `'tv'` for the limited range, `'pc'` for the full range. |
| `hdrFormats`         | `hdr_formats`          | `HdrFormat[]`               | Every HDR format of the stream: `'dolby-vision'`, `'hdr10'`, `'hdr10+'`, and `'hlg'`, in this order. Empty for SDR. See [HDR](/api/video/behavior#hdr). In Python, a tuple. |
| `masteringDisplay`   | `mastering_display`    | `MasteringDisplay \| null`  | The mastering display color volume (SMPTE ST 2086). See [HDR metadata](#hdr-metadata). |
| `contentLightLevel`  | `content_light_level`  | `ContentLightLevel \| null` | The content light level (CTA-861.3). |
| `dolbyVision`        | `dolby_vision`         | `DolbyVisionConfig \| null` | The Dolby Vision configuration record. |
| `tier`               | `tier`                 | `'main' \| 'high' \| null`  | The tier of HEVC, VVC, and AV1. |
| `hasBFrames`         | `has_b_frames`         | `boolean \| null`           | The stream has B-frames. |
| `interlaced`         | `interlaced`           | `boolean \| null`           | The stream is interlaced. |
| `fieldOrder`         | `field_order`          | `string \| null`            | The FFmpeg field order: `'progressive'`, `'tt'`, `'bb'`, `'tb'`, or `'bt'`. |
| `hasAlpha`           | `has_alpha`            | `boolean \| null`           | The video has an alpha channel: an alpha pixel format, or the Matroska `AlphaMode` element. |
| `closedCaptions`     | `closed_captions`      | `boolean \| null`           | The first packets have closed captions that FFmpeg exports as A/53 side data. `null` when `firstPackets` is false. See [First packets](/api/video/behavior#first-packets). |
| `stereo3d`           | `stereo3d`             | `Stereo3d \| null`          | The stereo 3D mode. See [`Stereo3d` and `Spherical`](#stereo3d-and-spherical). |
| `spherical`          | `spherical`            | `Spherical \| null`         | The spherical (360°) projection. |

### Audio streams

An audio stream (`kind: 'audio'`) also has these fields.

| Node.js         | Python            | Type             | Description |
| --------------- | ----------------- | ---------------- | ----------- |
| `sampleRate`    | `sample_rate`     | `number \| null` | The sample rate in Hz. For HE-AAC, the output rate, as FFmpeg reports it. |
| `channels`      | `channels`        | `number \| null` | The number of channels. |
| `channelLayout` | `channel_layout`  | `string \| null` | The FFmpeg channel layout name, for example `'mono'`, `'stereo'`, `'5.1(side)'`, or `'7.1'`. |
| `bitsPerSample` | `bits_per_sample` | `number \| null` | The bits of each stored sample, for PCM and lossless codecs. `null` for lossy codecs. |

### Other streams

Subtitle (`kind: 'subtitle'`), data (`kind: 'data'`), and attachment
(`kind: 'attachment'`) streams have only the common fields.

- A data stream has the codec of FFmpeg, for example `'bin_data'` for a GoPro
  `gpmd` track. `codec` is `null` when FFmpeg has no codec for the tag, for
  example a `tmcd` timecode track. `codecTag` then has the tag.
- The codec of an attachment stream is `'ttf'`, `'otf'`, or `null`.
- An MP4 `covr` image and a Matroska image attachment are video streams with
  `disposition.attachedPicture`, as in FFmpeg. The other Matroska
  attachments are attachment streams.

### `Disposition`

The flags of a stream, with the meaning of the FFmpeg disposition flags:
`default`, `dub`, `original`, `comment`, `lyrics`, `karaoke`, `forced`,
`hearingImpaired`, `visualImpaired`, `cleanEffects`, `attachedPicture`,
`timedThumbnails`, `captions`, `descriptions`, `metadata`, `dependent`,
`stillImage`, `nonDiegetic`, and `multilayer`. The Python names are in snake
case, for example `hearing_impaired`. Each flag is a `boolean`.
`attachedPicture` marks a cover image. `multilayer` marks a stream with
several layers, for example MV-HEVC spatial video. The MP4 `udta/kind` box
sets the flags, as in FFmpeg.

### HDR metadata

| Type                | Node.js fields                                         | Python fields                                                | Description |
| ------------------- | ------------------------------------------------------ | ------------------------------------------------------------ | ----------- |
| `MasteringDisplay`  | `red`, `green`, `blue`, `whitePoint`, `minLuminance`, `maxLuminance` | `red`, `green`, `blue`, `white_point`, `min_luminance`, `max_luminance` | The CIE 1931 xy chromaticity of the primaries and the white point, as `[x, y]` pairs (Python: tuples), and the luminance in cd/m². |
| `ContentLightLevel` | `maxCll`, `maxFall`                                    | `max_cll`, `max_fall`                                        | MaxCLL and MaxFALL in cd/m². |
| `DolbyVisionConfig` | `profile`, `level`, `rpuPresent`, `elPresent`, `blPresent`, `blSignalCompatibilityId` | `profile`, `level`, `rpu_present`, `el_present`, `bl_present`, `bl_signal_compatibility_id` | The fields of the `dvcC`, `dvvC`, or `dvwC` box, or of the Matroska `BlockAdditionMapping`. |

```python
info = anyfiles_video.read_video_info_file("hdr10.mp4")
v = info.video
v.hdr_formats  # => ('hdr10',)
v.content_light_level  # => ContentLightLevel(max_cll=1000, max_fall=400)
v.mastering_display.max_luminance  # => 1000.0
```

### `Stereo3d` and `Spherical`

`Stereo3d` describes a stereo 3D video, with the names that ffprobe prints.

| Node.js                         | Python                            | Type               | Description |
| ------------------------------- | --------------------------------- | ------------------ | ----------- |
| `type`                          | `type`                            | `string`           | `'2D'`, `'side by side'`, `'top and bottom'`, `'frame alternate'`, `'checkerboard'`, `'side by side (quincunx subsampling)'`, `'interleaved lines'`, `'interleaved columns'`, or `'unspecified'`. |
| `inverted`                      | `inverted`                        | `boolean`          | The right view comes first. |
| `view`                          | `view`                            | `string`           | `'packed'`, `'left'`, `'right'`, or `'unspecified'`. |
| `primaryEye`                    | `primary_eye`                     | `string`           | `'none'`, `'left'`, or `'right'`. |
| `baseline`                      | `baseline`                        | `number \| null`   | Apple spatial video (`vexu`): the camera baseline in micrometers. |
| `horizontalDisparityAdjustment` | `horizontal_disparity_adjustment` | `Rational \| null` | Apple spatial video: the horizontal disparity adjustment, in the units of FFmpeg. |
| `horizontalFieldOfView`         | `horizontal_field_of_view`        | `Rational \| null` | Apple spatial video: the horizontal field of view, in the units of FFmpeg. |

`Spherical` describes a spherical (360°) video, with the names that ffprobe
prints.

| Node.js      | Python       | Type             | Description |
| ------------ | ------------ | ---------------- | ----------- |
| `projection` | `projection` | `string`         | For example `'equirectangular'`, `'cubemap'`, `'tiled equirectangular'`, `'half equirectangular'`, `'rectilinear'`, `'fisheye'`, or `'parametric immersive'`. |
| `yaw`, `pitch`, `roll` | `yaw`, `pitch`, `roll` | `number` | The orientation in degrees. |
| `bounds`     | `bounds`     | `[number, number, number, number] \| null` | The bounds of a tiled equirectangular projection: left, top, right, and bottom. |
| `padding`    | `padding`    | `number \| null` | The padding of a cubemap in pixels. |

### `Chapter` and `Location`

| Node.js | Python  | Type                     | Description |
| ------- | ------- | ------------------------ | ----------- |
| `id`    | `id`    | `number`                 | The chapter ID: the Matroska `ChapterUID`, or the position for MP4. |
| `start` | `start` | `number`                 | The start in seconds. |
| `end`   | `end`   | `number`                 | The end in seconds. |
| `title` | `title` | `string \| null`         | The title. |
| `tags`  | `tags`  | `Record<string, string>` | The tags of the chapter. |

`Location` has `latitude` and `longitude` in degrees, and `altitude` in
meters or `null`. It comes from the ISO 6709 location of the file, for
example the `©xyz` box or the `com.apple.quicktime.location.ISO6709` key.
The other values of the location, for example the horizontal accuracy, are
in `tags`.
