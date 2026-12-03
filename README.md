# conic-rs

A media player built as one Rust core over libvlc 4, with a native app on
each platform. The core decides everything: what the player does, what each
screen shows, every user-visible string. The apps ("shells") only draw what
the core tells them and send back what the user did. Each shell is written
with its platform's own toolkit: Win32 on Windows, Jetpack Compose on
Android, and later SwiftUI and AppKit on Apple platforms.

It follows the design of [conic](https://github.com/mfkl/conic), a C# player
on libvlc 4. Desktop shells keep its look: only the controls drawn over the
video are custom, while menus and dialogs are standard platform controls.

## Status

Phase 1 is a vertical slice: the playback screen only. It has two working
proofs of concept:

- **Windows** (`shells/windows`): a Win32 window with libvlc video and a
  drawn control bar that hides itself. It has a seek bar, a queue, audio and
  subtitle tracks, full screen, drag and drop, and keyboard shortcuts.
- **Android** (`shells/android`): a Compose app with video fitted to its
  aspect ratio and an animated seek bar. It has transport buttons, audio and
  subtitle tracks, and opens files from the system picker or another app.
  Leaving the app, rotating the screen and coming back resume where playback
  was.

## Architecture

```
            ┌───────────────────────────┬──────────────────────────────┐
 shells     │ Windows: Rust + Win32     │ Android: Kotlin + Compose    │
            │ (calls the core directly) │ (UniFFI bindings over JNA)   │
            └─────────────┬─────────────┴───────────────┬──────────────┘
         intents ↓   ↑ screen states         core/ffi: │ bindings, JNI surface
            ┌─────────────┴─────────────────────────────┴──────────────┐
 core       │ presenters  screen states, strings, layout rules         │
            │ player      queue + playback state machine, libvlc engine│
            │ vlc-sys     bindings to the pinned libvlc headers        │
            └──────────────────────────────┬───────────────────────────┘
            ┌──────────────────────────────┴───────────────────────────┐
 engine     │ prebuilt libvlc 4, pinned per platform (engine/)         │
            └──────────────────────────────────────────────────────────┘
```

### Intents go down, screen states come up

A shell never asks libvlc anything and never decides what to show. It sends
**intents** ("play/pause", "seek to 1:20", "the video surface appeared") and
receives a **screen state**: a plain record with the title, the play/pause
label, the times as text, which buttons are enabled, the track menus, and the
error message. It draws that state as it is. The same state drives every
platform, so behavior and wording match everywhere, and almost everything is
tested in Rust without a UI.

### The crates

- **`core/player`** holds the queue and the playback state machine. `Player`
  is pure: it takes a message (an intent, or an event from libvlc) and the
  current time. It updates its model and returns commands for the engine to
  run. It has no threads, no clock and no libvlc, so its tests are plain
  function calls. `runtime` runs it on one thread with one inbox, and
  `vlc::VlcEngine` is the libvlc engine: it turns commands into libvlc calls
  and libvlc callbacks into events.
- **`core/presenters`** turns the player model into screen states and shell
  intents into player intents. It also holds the user-visible strings
  (`format`) and the rules shared by one family of shells: for example, when
  the desktop control bar hides, and how video fits its area.
- **`core/vlc-sys`** holds the raw bindings, generated from the libvlc
  headers the pins agree on. Its build script links the staged libvlc for
  the target.
- **`core/ffi`** is what the Kotlin (and later Swift) shells call, through
  [UniFFI](https://mozilla.github.io/uniffi-rs/). It is the only crate with
  binding attributes: its records mirror the presenters' types, so the rest
  of the core stays plain Rust. The Windows shell is Rust and uses the core
  crates directly.

### Time without a stream of updates

The core doesn't send the shell a new state every frame. A screen state
carries a **timepoint**: the media time, the rate, and the libvlc clock
reading when that time was true. The shell animates the seek bar from it on
its own frame timer, using `time_at(now)`. It only gets a new state when
something actually changes (pause, seek, a new item).

### Video

Video never goes through the core's data path. libvlc renders straight to a
platform surface the shell owns:

- **Windows:** a child `HWND` inside the main window
  (`VideoOutput::Hwnd`). The control bar is an owned layered popup over the
  video, drawn with Direct2D, because libvlc's video surface would cover a
  child window. libvlc's own mouse and keyboard handling is off, so input
  reaches the app.
- **Android:** a `SurfaceView`. One JNI function turns its `Surface` into an
  `ANativeWindow` and hands it to libvlc 4's `ANativeWindow` video engine
  (`libvlc_video_engine_anw`). This needs neither libvlcjni nor `AWindow`.
  The surface goes away on Home, rotation or screen off. When it does, the
  core releases the libvlc player, which frees the window, and remembers the
  position and whether playback was paused. When the surface comes back, the
  core reloads the media at that position. A load that arrives before any
  surface exists waits for one.

Video size comes up in the screen state, and `fit_video` computes the
aspect-fit rectangle, so each shell sizes its view the same way.

### Threads

The player runs on its own thread. The shell gets screen states through a
callback on that thread. Windows posts a message to its UI thread, and
Android pushes them into a `StateFlow`. Intents can be sent from any thread.

### libvlc pins

libvlc 4 is not released, so each platform uses a prebuilt nightly pinned in
`engine/libvlc.toml` (commit, archive and SHA-512). `engine/fetch.py`
downloads, verifies and stages it under `engine/dist/<platform>/`. Every pin
must expose the same libvlc API; `fetch.py --check-headers` fails when a
staged build's headers differ from the ones the bindings were made from.
Nothing in `engine/` is built from source.

## Repository layout

```
engine/            libvlc pins (libvlc.toml), fetch.py, with-libvlc.cmd
core/              Cargo workspace
  vlc-sys/         libvlc bindings
  player/          state machine, runtime, libvlc engine
  presenters/      screen states, strings, shared shell rules
  ffi/             UniFFI bindings; ffi/android is the Gradle library
shells/
  windows/         Win32 app (Rust)
  android/         Compose app (Kotlin); includes core/ffi/android
```

## Build and run

You need Rust through rustup (`core/rust-toolchain.toml` pins the version),
plus Python 3.11+ to stage libvlc.

### Core tests (Windows host)

These also need the MSVC build tools and 7-Zip.

```sh
python engine/fetch.py win64
cd core
cargo test        # state machine, presenters, and libvlc headless
```

`cargo test` and `cargo run` go through `engine/with-libvlc.cmd`, which puts
the staged libvlc on `PATH`.

### Windows app

```sh
python engine/fetch.py win64
cd shells/windows
cargo run --release -- [--no-audio] <file>...
cargo run -- --smoke --no-audio <clip>    # play, pause, seek, resume; exit 0 or 1
```

See [shells/windows/README.md](shells/windows/README.md) for the keys and
for how the window is built.

### Android app

You also need:

- The Android SDK with platform 36 and NDK `30.0.16248370`.
- JDK 21 in `JAVA_HOME`.
- The Rust Android targets and cargo-ndk:

  ```sh
  rustup target add aarch64-linux-android x86_64-linux-android
  cargo install cargo-ndk
  ```

- libvlc staged for each ABI. The Android archives come from the libvlcjni
  build pipeline and aren't published yet, so stage them from a local copy.
  On a Windows host, win64 must be staged too, because the bindings
  generator is built for the host:

  ```sh
  python engine/fetch.py android-arm64-v8a --from libvlc-android-arm64-v8a-static-cpp.tar.gz
  python engine/fetch.py android-x86_64 --from libvlc-android-x86_64.tar.gz
  python engine/fetch.py win64
  ```

Point `shells/android/local.properties` at the SDK
(`sdk.dir=C:\\path\\to\\android-sdk`), then:

```sh
cd shells/android
./gradlew :app:assembleDebug                        # arm64-v8a and x86_64
./gradlew -Pconic.abis=x86_64 :app:assembleDebug    # emulator only, faster
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

Gradle builds the Rust library with cargo-ndk, copies libvlc next to it, and
generates the Kotlin bindings before compiling the app. Open a file with the
app's Open button, or from a file manager. To start one from adb, push it
into the app's own folder after the first launch:

```sh
adb push clip.mkv /sdcard/Android/data/org.videolan.conic/files/
adb shell am start -S -n org.videolan.conic/.MainActivity \
    --es path /sdcard/Android/data/org.videolan.conic/files/clip.mkv
```

## Known gaps

- Shells still have a few labels of their own ("Open", button
  descriptions), which should come from the core.
- Android renders through libvlc's OpenGL output, not MediaCodec direct
  rendering.
- The Android app builds the core from source. A prebuilt `.aar` comes
  later.
- There is no accessibility support on the drawn Windows control bar yet,
  and there is no volume control.

## License

GPL v2 or later; see [LICENSE](LICENSE). VLC is a trademark of VideoLAN.
