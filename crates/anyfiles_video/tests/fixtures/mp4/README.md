# ISO BMFF test fixtures

Small MP4, MOV, M4A, and 3GP files for the tests in `tests/mp4.rs`. Git LFS
stores them. The static build of FFmpeg 7.0.2 (johnvansickle.com) made them
with the commands below. The expected values in the tests come from
`ffprobe -show_streams -show_format -show_chapters -of json` of the same
build.

```sh
V='-f lavfi -i testsrc=size=160x120:rate=25:duration=1'
A='-f lavfi -i sine=frequency=440:sample_rate=48000:duration=1'
X264='-c:v libx264 -preset veryfast -pix_fmt yuv420p -g 25'
cat > chapters.txt <<'C'
;FFMETADATA1
title=anyfiles test
artist=Some Artist
date=2024
comment=A comment
[CHAPTER]
TIMEBASE=1/1000
START=0
END=500
title=Intro
[CHAPTER]
TIMEBASE=1/1000
START=500
END=1000
title=Main
C

# H.264 + AAC, moov first, iTunes tags, a loci location, a Nero chpl and a
# QuickTime chapter track, a German audio track.
ffmpeg $V $A -i chapters.txt -map 0 -map 1 -map_metadata 2 -map_chapters 2 $X264 -profile:v high \
  -c:a aac -b:a 64k -ac 2 -movflags +faststart -fflags +bitexact \
  -metadata creation_time=2024-05-01T12:34:56.789Z -metadata:s:a:0 language=deu \
  -metadata location=+48.8584+002.2945/ h264-aac-faststart.mp4

# QuickTime with the moov box at the end, PCM audio, and a tmcd track.
ffmpeg $V $A $X264 -c:a pcm_s16le -ar 16000 -ac 1 -timecode 01:00:00:00 -fflags +bitexact \
  -metadata:s:v:0 language=eng moov-at-end-tmcd.mov

# A phone portrait video: the tkhd matrix of the video track is replaced by
# the matrix that phones write (90 degrees clockwise), with this script:
#   d = bytearray(open('rotated-src.mp4', 'rb').read())
#   i = d.find(b'tkhd'); off = i + 4 + 4 + 8 + 4 + 4 + 4 + 8 + 8
#   d[off:off + 36] = struct.pack('>9I', 0, 0x10000, 0, 0xFFFF0000, 0, 0,
#                                 120 << 16, 0, 0x40000000)
ffmpeg $V -frames:v 10 $X264 -an -fflags +bitexact rotated-src.mp4

# Fragmented MP4: an empty moov box, 3 fragments, and an mfra box.
ffmpeg $V $A $X264 -g 10 -c:a aac -b:a 64k -ac 2 \
  -movflags +frag_keyframe+empty_moov+default_base_moof -fflags +bitexact fragmented.mp4

# The same with one sidx box for each track that covers the file.
ffmpeg $V $A $X264 -g 10 -c:a aac -b:a 64k -ac 2 \
  -movflags +frag_keyframe+empty_moov+default_base_moof+global_sidx -fflags +bitexact \
  fragmented-sidx.mp4

# init.mp4: the ftyp and moov boxes of fragmented.mp4 (its first 1219
# bytes), an init segment without fragments.

# M4A with a PNG cover.
ffmpeg -f lavfi -i color=c=red:size=32x32:duration=1 -frames:v 1 cover.png
ffmpeg $A -i cover.png -map 0 -map 1 -c:a aac -b:a 64k -c:v copy -disposition:v attached_pic \
  -metadata title=Song -metadata artist=Singer -metadata album=Album -metadata genre=Pop \
  -metadata track=3/10 -fflags +bitexact cover.m4a

# 3GP: H.263 and AMR-NB, moov at the end.
ffmpeg -f lavfi -i testsrc=size=176x144:rate=15:duration=1 \
  -f lavfi -i sine=frequency=440:sample_rate=8000:duration=1 \
  -c:v h263 -c:a libopencore_amrnb -ar 8000 -ac 1 -b:a 12.2k -fflags +bitexact h263-amr.3gp

# HEVC Main 10 with HDR10 SEI (the container has no mdcv or clli box).
ffmpeg $V -c:v libx265 -pix_fmt yuv420p10le -tag:v hvc1 -color_primaries bt2020 \
  -color_trc smpte2084 -colorspace bt2020nc \
  -x265-params "log-level=error:hdr10=1:master-display=G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(10000000,1):max-cll=1000,400" \
  -fflags +bitexact hevc-hdr10.mp4

ffmpeg -f lavfi -i testsrc=size=64x48:rate=25:duration=0.4 -pix_fmt yuv420p -c:v libaom-av1 \
  -cpu-used 8 -b:v 50k -fflags +bitexact av1.mp4
ffmpeg $V -pix_fmt yuv420p -c:v libvpx-vp9 -b:v 100k -deadline realtime -cpu-used 8 \
  -fflags +bitexact vp9.mp4
ffmpeg $A $A -map 0 -map 1 -c:a:0 libopus -b:a 32k -c:a:1 flac -fflags +bitexact opus-flac.mp4

# CENC (AES-CTR) encryption: encv and enca sample entries.
ffmpeg $V $A $X264 -c:a aac -b:a 64k -encryption_scheme cenc-aes-ctr \
  -encryption_key 00112233445566778899aabbccddeeff \
  -encryption_kid 0123456789abcdef0123456789abcdef -fflags +bitexact encrypted.mp4

# MPEG-4 Part 2, MP3, and a 3GPP Timed Text subtitle in French; the audio
# track has a udta name.
cat > sub.srt <<'S'
1
00:00:00,000 --> 00:00:00,500
Hello

2
00:00:00,500 --> 00:00:01,000
World
S
ffmpeg $V $A -i sub.srt -map 0 -map 1 -map 2 -c:v mpeg4 -c:a mp3 -c:s mov_text \
  -metadata:s:s:0 language=fra -metadata:s:a:0 title="Main audio" -fflags +bitexact \
  mpeg4-mp3-text.mp4

# Apple Lossless.
ffmpeg -f lavfi -i sine=frequency=440:sample_rate=44100:duration=0.5 -c:a alac -fflags +bitexact \
  alac.m4a

# Variable frame rate: 10 frames at 12.5 fps, then 15 frames at 25 fps.
ffmpeg -f lavfi -i testsrc=size=160x120:rate=25:duration=1 \
  -vf "setpts='if(lt(N,10),N*2,20+(N-10))/25/TB'" -fps_mode vfr $X264 -fflags +bitexact vfr.mp4
```
