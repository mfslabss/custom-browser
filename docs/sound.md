# Sound and video

Servo (the engine) can play sound and video, but only when it is built with GStreamer, a
free media toolkit. Without it, pages load and audio/video silently do nothing.

This is an **optional build feature** called `media`. It is off by default for now, because
it needs GStreamer installed on the computer that builds the browser.

```
cargo run --features media
```

## What works (tested on Linux, Dec 13 2026)

`test-pages/sound.html` has four buttons. All four play and report PASS:
a WAV file, an Ogg Vorbis file, a WebM video (VP8) and a Web Audio beep.

## What does not work

YouTube, Netflix, Twitch and most big video sites stream with *Media Source Extensions*
and sometimes protected video (DRM). Servo 0.9 has neither, so those sites stay silent
whatever the browser does. Plain audio/video files and small sites are what to expect.

## Linux setup (Ubuntu/Debian)

```
sudo apt install libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
  libgstreamer-plugins-bad1.0-dev gstreamer1.0-plugins-base gstreamer1.0-plugins-good \
  gstreamer1.0-plugins-bad gstreamer1.0-libav
```

## Windows setup (not tested yet)

1. From https://gstreamer.freedesktop.org/download/ get the two **MSVC 64-bit** installers,
   *runtime* and *development*, and install both with the **Complete** option.
2. Install `pkg-config` (for example `winget install bloodrock.pkg-config-lite`).
3. Close and reopen PowerShell, then run `cargo run --features media`.
   If the build says it cannot find GStreamer, add
   `C:\gstreamer\1.0\msvc_x86_64\bin` to your PATH and
   `C:\gstreamer\1.0\msvc_x86_64\lib\pkgconfig` to `PKG_CONFIG_PATH`.

## Video wallpapers

With this build, a Wallpaper Engine **video** wallpaper plays as the browser background
(muted, looping). Pick it in the Theme panel's Wallpaper Engine list, or let the browser use
the one selected in Wallpaper Engine. Test without Steam: put a `project.json`
(`{"title":"t","type":"Video","file":"video.webm","preview":"preview.jpg"}`) and those two
files in a folder, and a `settings/backdrop.json` with
`{"source":"wallpaper-engine","item":"<folder>/project.json"}`.

## Notes

- Playing adds little memory: the whole browser sat at about 354 MB idle and 358 MB while
  four sounds had played, in the Linux test (software graphics, so mostly Servo and Mesa).
- Audio streams stay open after a clip ends. GStreamer cannot be unloaded once Servo has
  started it, so a true "switch off after 10 seconds without audio" needs a change in
  Servo, not just here.
