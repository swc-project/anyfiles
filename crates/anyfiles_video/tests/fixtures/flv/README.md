# FLV fixtures

Made with the static FFmpeg 7.0.2 build (`ffmpeg`, with libx264, libx265,
and libmp3lame). The tests compare the results with the output of
`ffprobe -show_streams -show_format -count_packets -of json` of the same
build, and `variable_frame_rate` with MediaInfo.

| File | Command |
| --- | --- |
| `h264-aac.flv` | `ffmpeg -f lavfi -i testsrc=size=160x120:rate=25 -f lavfi -i sine=frequency=440:sample_rate=44100 -t 1 -pix_fmt yuv420p -c:v libx264 -preset veryfast -crf 35 -c:a aac -b:a 48k h264-aac.flv` |
| `h264-aac-nometa.flv` | `ffmpeg -f lavfi -i testsrc=size=160x120:rate=30000/1001 -f lavfi -i sine=frequency=440:sample_rate=44100 -t 1.5 -pix_fmt yuv420p -c:v libx264 -preset ultrafast -crf 35 -c:a aac -b:a 48k -flvflags no_metadata h264-aac-nometa.flv` |
| `h264-23976-nometa.flv` | `ffmpeg -f lavfi -i testsrc=size=160x120:rate=24000/1001 -t 2 -pix_fmt yuv420p -c:v libx264 -preset ultrafast -flvflags no_metadata h264-23976-nometa.flv` |
| `flv1-mp3.flv` | `ffmpeg -f lavfi -i testsrc=size=160x120:rate=25 -f lavfi -i sine=frequency=440:sample_rate=22050 -t 1 -c:v flv1 -q:v 10 -c:a libmp3lame -b:a 32k -ac 1 flv1-mp3.flv` |
| `hevc.flv` | `ffmpeg -f lavfi -i testsrc=size=160x120:rate=25 -t 1 -pix_fmt yuv420p -c:v libx265 -preset ultrafast -x265-params log-level=error hevc.flv` (Enhanced FLV, `hvc1`) |
