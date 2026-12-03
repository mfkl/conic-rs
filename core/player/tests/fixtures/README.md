# Test clips

Generated with ffmpeg (any recent build with libx264):

```sh
# two_seconds.mkv: 2 s, 160x120 test pattern, one 440 Hz audio track
ffmpeg -f lavfi -i testsrc=size=160x120:rate=10:duration=2 -f lavfi -i sine=frequency=440:duration=2 \
  -c:v libx264 -preset ultrafast -pix_fmt yuv420p -c:a aac -b:a 32k -shortest two_seconds.mkv

# tracks.mkv: 4 s, audio in English (440 Hz) and French (880 Hz), one English subtitle
printf '1\n00:00:00,000 --> 00:00:03,500\nHello\n' > subs.srt
ffmpeg -f lavfi -i testsrc=size=160x120:rate=10:duration=4 -f lavfi -i sine=frequency=440:duration=4 \
  -f lavfi -i sine=frequency=880:duration=4 -i subs.srt \
  -map 0:v -map 1:a -map 2:a -map 3:s -c:v libx264 -preset ultrafast -pix_fmt yuv420p \
  -c:a aac -b:a 32k -c:s srt -metadata:s:a:0 language=eng -metadata:s:a:1 language=fra \
  -metadata:s:s:0 language=eng tracks.mkv
```
