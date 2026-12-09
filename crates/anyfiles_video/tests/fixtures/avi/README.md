# AVI fixtures

Made with the static FFmpeg 7.0.2 build (`ffmpeg`, with libx264 and
libmp3lame). The tests compare the results with the output of
`ffprobe -show_streams -show_format -count_packets -of json` of the same
build, and `variable_frame_rate` with MediaInfo.

| File | Command |
| --- | --- |
| `mpeg4-mp3.avi` | `ffmpeg -f lavfi -i testsrc=size=160x120:rate=25 -f lavfi -i sine=frequency=440:sample_rate=44100 -t 1 -c:v mpeg4 -vtag xvid -q:v 10 -c:a libmp3lame -b:a 64k -ac 2 mpeg4-mp3.avi` |
| `h264-pcm.avi` | `ffmpeg -f lavfi -i testsrc=size=160x120:rate=25 -f lavfi -i sine=frequency=440:sample_rate=8000 -t 1 -pix_fmt yuv420p -c:v libx264 -preset ultrafast -crf 35 -c:a pcm_s16le -ac 1 h264-pcm.avi` |
| `mjpeg.avi` | `ffmpeg -f lavfi -i testsrc=size=160x120:rate=10 -t 1 -c:v mjpeg -q:v 20 mjpeg.avi` |
| `mjpeg-120fps.avi` | `ffmpeg -f lavfi -i testsrc=size=64x48:rate=120 -t 0.5 -c:v mjpeg -q:v 31 mjpeg-120fps.avi` |

The OpenDML test file (an `indx` super index and a `RIFF AVIX` part) is
built in `tests/avi.rs`: FFmpeg writes OpenDML indexes only for files
larger than 1 GiB.
