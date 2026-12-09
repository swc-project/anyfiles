# Test fixtures

Small video files for the tests of `anyfiles-video`. Git LFS stores them.
FFmpeg 7.0.2 (the static build of johnvansickle.com) made them with these
commands. Each file is about 1 second of the `testsrc` pattern at 160x120 and
25 fps, with a 440 Hz sine tone at 48 kHz in stereo.

```sh
COMMON='-y -f lavfi -i testsrc=size=160x120:rate=25:duration=1 -f lavfi -i sine=frequency=440:sample_rate=48000:duration=1'

# H.264 High + AAC LC in MP4, with the moov box first, a title, and a
# creation time.
ffmpeg $COMMON -c:v libx264 -preset veryfast -profile:v high -pix_fmt yuv420p -g 25 \
  -c:a aac -b:a 64k -ac 2 -movflags +faststart -fflags +bitexact -map_metadata -1 \
  -metadata title="anyfiles test" -metadata creation_time=2024-05-01T12:34:56.789Z \
  h264-aac.mp4

# Fragmented MP4: an empty moov box, then 3 fragments (one for each
# keyframe, every 10 frames), and an mfra box. No sidx box.
ffmpeg $COMMON -c:v libx264 -preset veryfast -profile:v high -pix_fmt yuv420p -g 10 \
  -c:a aac -b:a 64k -ac 2 -movflags +frag_keyframe+empty_moov+default_base_moof \
  -fflags +bitexact fragmented.mp4

# VP9 + Opus in WebM.
ffmpeg $COMMON -c:v libvpx-vp9 -b:v 200k -deadline realtime -cpu-used 8 -pix_fmt yuv420p \
  -c:a libopus -b:a 48k -ac 2 -fflags +bitexact vp9-opus.webm

# H.264 Main + AAC LC in MPEG-TS. The .m2ts extension makes FFmpeg write
# 192-byte BDAV packets (m2ts mode).
ffmpeg $COMMON -c:v libx264 -preset veryfast -profile:v main -pix_fmt yuv420p -g 25 \
  -c:a aac -b:a 64k -ac 2 -f mpegts -fflags +bitexact h264-aac.m2ts
```

The expected values in `test_video.py` come from
`ffprobe -show_streams -show_format -of json <file>`. A static build of
ffprobe can crash on MPEG-TS input; run it with `GCONV_PATH=/nonexistent`.
