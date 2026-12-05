# Conic for Windows

A Win32 shell over the Rust core (`core/player`, `core/presenters`) and
libvlc 4. Windows 7 era APIs only; anything newer (per-monitor DPI) is
loaded with `GetProcAddress` and falls back when missing.

## Build and run

Stage the pinned libvlc once, from the repository root (needs Python 3.11+
and 7-Zip):

    python engine/fetch.py win64

Then, from this folder:

    cargo run -- [--no-audio] <file>... | <folder>
    cargo run --release -- [--no-audio] <file>... | <folder>

`cargo run` goes through `engine/with-libvlc.cmd`, which puts the staged
libvlc on `PATH` (see `.cargo/config.toml`). To run `target\...\conic.exe`
directly, put `engine\dist\win64\bin` on `PATH` first. The debug build keeps a
console for logs; the release build is a GUI app.

`--no-audio` is passed to libvlc as is.

## Windows 7 build

Windows 7 needs the `x86_64-win7-windows-msvc` target, a Tier 3 target with
no prebuilt std: a nightly toolchain builds it from source. CI pins the
nightly (`WIN7_NIGHTLY` in `.github/workflows/windows.yml`).

    rustup toolchain install nightly-2026-12-02 --component rust-src
    cargo +nightly-2026-12-02 build --release -Zbuild-std=std,panic_abort --target x86_64-win7-windows-msvc
    python check_win7_imports.py target/x86_64-win7-windows-msvc/release/conic.exe

`check_win7_imports.py` reads the exe's import table and fails on a DLL
Windows 7 does not ship (`combase.dll`, API sets) or a Windows 8+ function;
CI runs it on every push. Newer APIs are loaded with `GetProcAddress`
(`src/win.rs`). The C runtime is linked statically (`.cargo/config.toml`),
so no Visual C++ redistributable is needed.

## Smoke test

    cargo run -- --smoke --no-audio <clip>

Plays the clip, pauses, seeks to the middle, resumes, and exits 0 when each
step was seen in the presenter's state, or 1 on an error or a timeout. Use a
clip of 10 s or more.

## Using it

| Input | Action |
| --- | --- |
| Command line, Ctrl+O, drag and drop | Open files (several make a queue) |
| Command line, Ctrl+Shift+O, drag and drop | Open a folder: its media files as a list |
| Enter, double-click (list) | Play the folder from that file |
| Esc, Backspace | Back from the player to the folder (pauses) |
| Space | Play / pause |
| Left / Right | Back / forward 10 s |
| Up / Down | Volume up / down |
| M | Mute |
| P / N | Previous / next in the queue |
| F, double-click | Full screen |
| Esc | Leave full screen (before going back) |
| Right-click, ⋯ (top right) | Menu: open file or folder, back, audio track, subtitle track, full screen |
| ← (top left) | Back to the folder, when one is open |
| Tracks button (bottom left) | Audio and subtitle tracks |
| Seek bar | Click or drag; the time follows the drag, the seek happens on release |
| Volume slider | Click or drag; the volume follows the drag |
| Open file… (empty player) | Open files |

The keys are the core's (`core/presenters/src/desktop/keys.rs`): the shell
only turns key codes into its `Key`.

The overlays (title and menu at the top, the control bar at the bottom)
hide after 3 s without mouse activity while playing, and stay while paused,
stopped, while the pointer is over them, during a drag, or while one of their
menus is open. The rule lives
in `core/presenters/src/chrome.rs`, with its tests.

## How it is put together

- `app.rs`: the windows and their messages. The main window has the standard
  frame. A black, disabled child window takes the video
  (`VideoOutput::Hwnd`), so mouse input over the video reaches the main
  window; libvlc's own mouse and key handling is off. The presenter calls
  back on the player thread; the callback stores the latest state and posts
  `WM_APP + 1` to the main window, which reads it on the UI thread.
- `top.rs`, `bar.rs`: the two overlays' layouts and drawing, after
  conic's and VLC 4's: back, title and menu at the top; times, an
  edge-to-edge seek bar, tracks, the transport centered on the window, mute,
  volume and full screen at the bottom. A narrow bar drops the volume slider,
  then the 10 s skips.
- `overlay.rs`: what both overlays share: their parts, hit testing, and
  drawing buttons and sliders.
- `layered.rs`: each overlay is an owned, non-activating layered popup over
  the video, drawn with Direct2D into a 32-bit DIB and shown with
  `UpdateLayeredWindow` (per-pixel alpha), as in conic's `LayeredWindow.cs`.
  A child window would be covered by libvlc's video surface.
- `gfx.rs`: Direct2D 1.0 and DirectWrite factories, text, and conic's icons
  (`core/icons`) made into path geometry once and scaled to each button.
- `list.rs`: the folder screen, a standard virtual list view (report view,
  `LVS_OWNERDATA`) as in conic's `Controls.cs`. The core's
  `FolderPresenter` gives the rows' text and the thumbnail files; libvlc 4's
  thumbnailer makes them as PNG files in `%LOCALAPPDATA%\Conic\thumbnails`,
  and WIC scales them into the list's image list. Screen readers read the
  list view as is.
- `win.rs`: DPI helpers.
- `conic.manifest`, embedded by `build.rs`: Common Controls 6, for the list
  view's system look.

While playing, the seek bar animates on a 16 ms timer from the presenter's
`Timepoint` and libvlc's clock, and redraws only when the knob's pixel or the
displayed second changes.

## Known gaps

- No UI Automation for the drawn overlays yet (screen readers see empty
  popups).
- Not yet run on Windows 7 itself: CI checks the win7 build's imports, and
  it plays on Windows 10.
- The folder list shows one folder, without its subfolders, and does not
  follow the item playing when you come back to it.
