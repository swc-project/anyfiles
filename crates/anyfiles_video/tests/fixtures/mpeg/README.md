# MPEG-TS and MPEG-PS fixtures

The static FFmpeg 7.0.2 build made these files. Git LFS stores them. The
expected values in `tests/mpeg.rs` come from
`ffprobe -show_streams -show_format -of json` of the same build (run it with
`GCONV_PATH=/nonexistent` for MPEG-TS input: the static ffprobe crashes
without it).

```sh
V='-f lavfi -i testsrc=size=160x120:rate=25:duration=1'
A='-f lavfi -i sine=frequency=440:sample_rate=48000:duration=1'
TS='-f mpegts -mpegts_m2ts_mode 0'

# H.264 + AAC, 25 fps, 188-byte packets.
ffmpeg $V $A -c:v libx264 -preset veryfast -b:v 200k -pix_fmt yuv420p \
  -c:a aac -b:a 64k -ac 2 $TS h264-aac.m2ts

# The same with 192-byte M2TS (BDAV) packets.
ffmpeg $V $A -c:v libx264 -preset veryfast -b:v 200k -pix_fmt yuv420p \
  -c:a aac -b:a 64k -ac 2 -f mpegts -mpegts_m2ts_mode 1 h264-aac-bdav.m2ts

# h264-aac.m2ts with 16 zero bytes after each packet (204-byte packets).
python3 -c "import sys; d = open('h264-aac.m2ts', 'rb').read(); \
  open('h264-aac-rs.m2ts', 'wb').write(b''.join(d[i:i + 188] + bytes(16) \
  for i in range(0, len(d), 188)))"

# HEVC + AC-3.
ffmpeg $V $A -c:v libx265 -preset ultrafast -x265-params log-level=error \
  -pix_fmt yuv420p -c:a ac3 -b:a 96k -ac 2 $TS hevc-ac3.m2ts

# Opus, stereo and 5.1: the PMT gives the channel configuration.
ffmpeg -f lavfi -i sine=frequency=440:sample_rate=48000:duration=0.2 -map 0 \
  -map 0 -c:a libopus -b:a 32k -ac:a:0 2 -ac:a:1 6 $TS opus.m2ts

# Interlaced MPEG-2 (top field first) with a GOP timecode, and MP2 audio.
ffmpeg -f lavfi -i testsrc=size=176x144:rate=25:duration=1 $A -c:v mpeg2video \
  -b:v 300k -flags +ilme+ildct -top 1 -timecode 01:02:03:04 -c:a mp2 -b:a 128k \
  $TS mpeg2-mp2-interlaced.m2ts

# Two audio streams with ISO 639 language descriptors; the second one is
# for the visually impaired.
ffmpeg $V $A $A -map 0 -map 1 -map 2 -c:v libx264 -preset veryfast -b:v 200k \
  -pix_fmt yuv420p -c:a aac -b:a 64k -metadata:s:a:0 language=eng \
  -metadata:s:a:1 language=fre -disposition:a:1 visual_impaired $TS languages.m2ts

# Timestamps that wrap around 2^33 about 0.5 s after the start.
ffmpeg $V $A -c:v libx264 -preset veryfast -b:v 200k -pix_fmt yuv420p \
  -c:a aac -b:a 64k -ac 2 -output_ts_offset 95441.8 $TS wrap.m2ts

# A 4-second file cut in the middle of a packet.
ffmpeg -f lavfi -i testsrc=size=160x120:rate=25:duration=4 \
  -f lavfi -i sine=frequency=440:sample_rate=48000:duration=4 -c:v libx264 \
  -preset veryfast -b:v 100k -pix_fmt yuv420p -c:a aac -b:a 32k -ac 1 $TS long.m2ts
head -c 36008 long.m2ts > cut.m2ts

# MPEG-1 video CD (MPEG-PS).
ffmpeg -f lavfi -i testsrc=size=352x288:rate=25:duration=1 $A -target pal-vcd vcd.mpg

# MPEG-PS cut in the payload of its first PES packet (31032 bytes).
ffmpeg $V -c:v mpeg1video -b:v 2M -f mpeg -packetsize 40000 big-pes.mpg
head -c 12000 big-pes.mpg > cut-pes.mpg

# DVD (MPEG-PS with navigation packets and AC-3 in private stream 1).
ffmpeg -f lavfi -i testsrc=size=720x480:rate=30000/1001:duration=1 $A \
  -target ntsc-dvd -b:v 400k -maxrate 1000k -ac 2 dvd.vob

# Soft telecine: 24000/1001 film coded as 30000/1001 MPEG-2 with
# repeat_first_field in a 2:3 pattern. soft_telecine.py sets the frame rate
# code 4, progressive_sequence 0, progressive_frame 1, and the
# top_field_first and repeat_first_field flags (1 1, 0 0, 0 1, 1 0) of each
# picture coding extension.
ffmpeg -f lavfi -i testsrc=size=176x120:rate=24000/1001:duration=1 \
  -c:v mpeg2video -b:v 300k -g 12 film24.m2v
python3 soft_telecine.py film24.m2v soft32.m2v
# With timestamps: FFmpeg gives 30000/1001.
ffmpeg -fflags +genpts -i soft32.m2v -c copy -f vob soft-telecine.mpg
# Without timestamps (no +genpts): FFmpeg gives 85/3, see tests/mpeg.rs.
ffmpeg -i soft32.m2v -c copy -f vob soft-telecine-no-pts.mpg
```
