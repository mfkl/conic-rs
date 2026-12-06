# Conic for Linux

A GTK 4 and libadwaita shell over the Rust core (`core/player`,
`core/presenters`) and libvlc 4. It needs GTK 4.14 and libadwaita 1.5 or
later (Ubuntu 24.04, Debian 13, Fedora 40).

## Build and run

Stage the pinned libvlc once, from the repository root (needs Python 3.11+,
`unsquashfs` from squashfs-tools, and binutils):

    python3 engine/fetch.py linux-x86_64

It unpacks VideoLAN's nightly snap (`engine/libvlc.toml`) into
`engine/dist/linux-x86_64/`, in the snap's own layout so libvlc runs outside
the snap:

- `lib/`: `libvlc.so`, `libvlccore.so`, libvlc's helper libraries, and every
  library the snap bundles that they, the plugins or `libexec/vlc` need,
  except the system's (listed in `lib/SNAP-LIBRARIES`).
- `lib/vlc/plugins/`: the plugins (without `gui/`, the Qt and skins
  interfaces) and their cache. libvlccore finds them next to itself, so
  `VLC_PLUGIN_PATH` is not needed.
- `libexec/vlc/`: lua scripts and `vlc-preparser`.

What comes from the system instead is a fixed list in `engine/fetch.py`
(`SYSTEM_LIBRARIES`): glibc and libstdc++; GL, EGL and Vulkan; GLib, GTK
and every library a GTK process loads (cairo, pango, harfbuzz, fontconfig,
image formats...); X11 and Wayland; D-Bus, systemd, udev and ALSA; and the
base system the snap takes from its base snap (OpenSSL, GnuTLS, compression).
A process runs one copy of each soname, so a snap copy there would replace
the system's for GTK too. Everything else the snap bundles is staged, even
where the system has it (VA-API and VDPAU loaders, PulseAudio and JACK
clients...). `lib/SYSTEM-LIBRARIES` lists what the staged files need from
the system; a library missing from the host only stops the plugins that
need it (on a host without `libxcb-composite` and `libxcb-keysyms`, X11
screen capture and X11 hotkeys, which Conic does not use).

So what is staged depends on the pin alone, the same on every machine.
`fetch.py` fails if a staged file needs a library that is neither staged nor
on the system list. What the snap has but cannot be staged is left out on
purpose and listed in `LEFT_OUT`:

- the faad plugin, which needs `libfaad.so.2`, in neither the snap nor the
  list. FFmpeg's decoder (the avcodec plugin) plays AAC and HE-AAC.
- `vlc-qt-check`, which needs Qt 6 and only checks the Qt interface, itself
  not staged.

The snap has no headers: the bindings' `core/vlc-sys/include/vlc` is the API,
and `fetch.py linux-x86_64 --check-headers` checks that `libvlc.so` exports
exactly the functions those headers declare.

Then, from this folder, with the GTK 4 and libadwaita development packages
installed (`libgtk-4-dev libadwaita-1-dev` on Debian and Ubuntu):

    cargo run -- [libvlc options] [file...]
    cargo run --release -- [libvlc options] [file...]

`cargo run` goes through `engine/with-libvlc.sh`, which puts the staged
`lib/` on `LD_LIBRARY_PATH` (see `.cargo/config.toml`). To run
`target/.../conic` directly:

    LD_LIBRARY_PATH=engine/dist/linux-x86_64/lib target/release/conic file.mkv

Options starting with `--` that the shell does not know, such as
`--no-audio`, go to libvlc as they are.

## Video

GTK 4 has no child windows, so libvlc cannot be given a window as on
Windows (an `HWND`) or Android (an `ANativeWindow`). libvlc 4 renders
through its OpenGL output callbacks (`libvlc_video_set_output_callbacks`)
instead:

- At startup the shell makes a GL context with GDK
  (`gdk_display_create_gl_context`). GDK's contexts share textures with each
  other.
- It hands the core that surface (`VideoOutput::OpenGl`, `src/video.rs`)
  the way the other shells hand over a window. libvlc renders on its own
  thread, with that context made current there through EGL, into one of
  three textures, and the core never sees a frame.
- A `GtkGLArea` behind the controls copies the newest finished texture into
  its framebuffer (`glBlitFramebuffer`), after a GPU fence that libvlc's
  thread set when it finished the frame.
- The GL area's size in pixels goes to libvlc, which renders at that size
  with the video fitted in it and black around it, as in a window.

Why a GL area rather than handing GTK the textures (`GdkGLTextureBuilder`):
GTK 4.16 and later may composite with Vulkan. Then a GL texture is read back
on the main thread with its own context made current, the context libvlc
is using on its thread. The GL area draws in GTK's own context and leaves
compositing to GTK. It works the same on Wayland and X11, as long as GDK
uses EGL: always on Wayland, and the default on X11. With GDK on GLX
(`GDK_DEBUG=gl-glx`) there is no video, only sound.

Software GL: libvlc's libplacebo refuses llvmpipe ("OpenGL context is
suspected to be a software rasterizer"), and no libvlc option overrides it.
Under Xvfb there is no other GL, so the screenshots there were taken with a
test-only `LD_PRELOAD` that renames `GL_RENDERER`. A real GPU needs nothing.

## Checking it without a screen

    xvfb-run -s "-screen 0 1280x800x24" cargo run -- --shots DIR --no-audio clip.mkv ../../core/player/tests/fixtures/tracks.mkv

Walks the screen through its states and saves a PNG of the window in each:
no media, playing (chrome shown, then hidden), paused, the second clip with
the tracks menu open, and a file libvlc cannot play. Exits 1 if a state
does not come within its time.

## Using it

| Input | Action |
| --- | --- |
| Command line, Ctrl+O, Open file… (empty player) or the ⋯ menu, drag and drop | Open files (several make a queue) |
| Space | Play / pause |
| Left / Right | Back / forward 10 s |
| Up / Down | Volume up / down |
| M | Mute |
| P / N | Previous / next in the queue |
| F, double-click on the video | Full screen |
| Esc | Leave full screen |
| Seek bar | Click or drag (the time follows the knob, the release seeks) |

The keys are the core's (`core/presenters/src/desktop/keys.rs`): the shell
only turns GDK key values into its `Key`. The chrome (the top and bottom
bars over the video) follows the core's rule
(`core/presenters/src/chrome.rs`): it shows while not playing, hides after
3 s without activity while playing, and stays while the pointer is over it,
during a seek drag or with a menu open. The pointer hides with it.

## How it is put together

- `app.rs`: the window. libadwaita's `AdwToolbarView`, with the video as its
  content and the two bars over it. The top bar is a header bar with back,
  the title (and the queue position) and the overflow menu; the bottom bar
  holds the times, the seek bar, tracks, the transport (around a white play
  button ringed in VLC orange), mute and volume, and full screen, after
  Conic's and VLC 4's control bar. The presenter calls back on the player thread; the state
  reaches the main loop through `MainContext::invoke` and is drawn as it is.
  Every label and accessible name is the core's.
- `icon.rs`: Conic's icons (`core/icons`) drawn with cairo in the widget's
  color, as the Windows shell draws them with Direct2D. SVG arcs become
  cairo's center-form arcs.
- `video.rs`: the GL surface for libvlc and the GL area's copy.
- `seekbar.rs`: the seek bar, drawn with cairo, exposed to screen readers as
  a slider.
- `shots.rs`: `--shots`.

## Known gaps

- No folder screen: Ctrl+Shift+O does nothing and a dropped folder is
  ignored, though the core's open hint mentions folders.
- Back is never shown, since there is no folder to go back to.
- Not yet run on a real GPU, on Wayland, or by a person: checked under Xvfb
  (X11, llvmpipe) with `--shots`. Keys, full screen and drag and drop were
  not exercised there.
- The menus' shortcuts are shown as the core writes them; GTK accelerators
  are not registered, since the core's key table handles the keys.
- No media keys or MPRIS yet (phase 2, as on the other desktops).
