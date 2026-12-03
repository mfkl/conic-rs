# Conic for Windows

A Win32 shell over the Rust core (`core/player`, `core/presenters`) and
libvlc 4. Windows 7 era APIs only; anything newer (per-monitor DPI) is
loaded with `GetProcAddress` and falls back when missing.

## Build and run

Stage the pinned libvlc once, from the repository root (needs Python 3.11+
and 7-Zip):

    python engine/fetch.py win64

Then, from this folder:

    cargo run -- [--no-audio] <file>...
    cargo run --release -- [--no-audio] <file>...

`cargo run` goes through `engine/with-libvlc.cmd`, which puts the staged
libvlc on `PATH` (see `.cargo/config.toml`). To run `target\...\conic.exe`
directly, put `engine\dist\win64\bin` on `PATH` first. The debug build keeps a
console for logs; the release build is a GUI app.

`--no-audio` is passed to libvlc as is.

## Smoke test

    cargo run -- --smoke --no-audio <clip>

Plays the clip, pauses, seeks to the middle, resumes, and exits 0 when each
step was seen in the presenter's state, or 1 on an error or a timeout. Use a
clip of 10 s or more.

## Using it

| Input | Action |
| --- | --- |
| Command line, Ctrl+O, drag and drop | Open files (several make a queue) |
| Space | Play / pause |
| Left / Right | Back / forward 10 s |
| P / N | Previous / next in the queue |
| F, double-click | Full screen |
| Esc | Leave full screen |
| Right-click | Menu: open, audio track, subtitle track, full screen |
| Seek bar | Click or drag |

The control bar hides after 3 s without mouse activity while playing, and
stays while paused, stopped, or while the pointer is over it. The rule lives
in `core/presenters/src/desktop/chrome.rs`, with its tests.

## How it is put together

- `app.rs`: the windows and their messages. The main window has the standard
  frame. A black, disabled child window takes the video
  (`VideoOutput::Hwnd`), so mouse input over the video reaches the main
  window; libvlc's own mouse and key handling is off. The presenter calls
  back on the player thread; the callback stores the latest state and posts
  `WM_APP + 1` to the main window, which reads it on the UI thread.
- `bar.rs`: the control bar's layout, hit testing and drawing.
- `layered.rs`: the bar is an owned, non-activating layered popup over the
  video, drawn with Direct2D into a 32-bit DIB and shown with
  `UpdateLayeredWindow` (per-pixel alpha), as in conic's `LayeredWindow.cs`.
  A child window would be covered by libvlc's video surface.
- `gfx.rs`: Direct2D 1.0 and DirectWrite factories and drawing helpers.
- `win.rs`: DPI helpers.

While playing, the seek bar animates on a 16 ms timer from the presenter's
`Timepoint` and libvlc's clock, and redraws only when the knob's pixel or the
displayed second changes.

## Known gaps

- No UI Automation for the drawn bar yet (screen readers see an empty popup).
- Icons are simple shapes, not conic's path icons.
- No volume control.
- Not yet run on Windows 7.
