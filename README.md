# conic-rs

A media player built as one Rust core over libvlc 4, with a native app on
each platform. The core decides everything: playback, what each screen
shows, every user-visible string. Each app ("shell") is written with its
platform's own UI toolkit. It draws what the core tells it and sends back
what the user did.

The design follows [conic](https://github.com/mfkl/conic), a C# player on
libvlc 4. On desktop, only the controls over the video are custom drawn;
menus and dialogs are standard platform controls.

## Platforms

| Platform | UI framework | Language | Integration with the core | Video surface | Status |
| --- | --- | --- | --- | --- | --- |
| Windows 7+ | Win32, Direct2D for the controls over the video | Rust | Direct crate dependency | Child `HWND` | Proof of concept |
| Android 6+ | Jetpack Compose | Kotlin | UniFFI Kotlin bindings (`.aar`), plus one JNI call for the surface | `SurfaceView` (`ANativeWindow`) | Proof of concept |
| iOS | SwiftUI, UIKit for the video view | Swift | UniFFI Swift bindings (xcframework) | `UIView` | Planned (mobile) |
| macOS | SwiftUI, AppKit for video, full screen and menus | Swift | UniFFI Swift bindings (xcframework) | `NSView` | Planned (desktop) |
| Linux | GTK4 + libadwaita (gtk4-rs) | Rust | Direct crate dependency | `GtkGLArea`, fed by libvlc's OpenGL callbacks | Proof of concept |

TV platforms are out of scope for the first release.

Roadmap:

1. **Vertical slice** (now): the playback screen on Android and Windows, to
   prove the approach.
2. **Core foundation**: queue and resume, media library, settings, platform
   services (media keys, credentials, file pickers). CI publishes the core as
   an `.aar` and an xcframework, so the Kotlin and Swift apps build without a
   Rust toolchain.
3. **Platforms**: the mobile apps adopt the core feature by feature, and the
   desktop shells (Windows, macOS, Linux) are built on it.

## Shared code

How much of each app's code is shared core, for the playback screen. These
are lines of code, not counting blank lines, comments, tests or the
generated libvlc bindings.

| App | Shared | Unique to the platform | Shared lines | Unique lines |
| --- | --- | --- | --- | --- |
| Android | **78%** | 22% | 1,690: player and presenters, bindings layer | 470: Compose shell (265), surface handling in the core (205) |
| Windows | **48%** | 52% | 1,570: player and presenters, desktop rules | 1,710: Win32 shell |
| Linux | **46%** | 54% | 1,570: player and presenters, desktop rules | 1,820: GTK shell (1,700), OpenGL surface in the core (115) |

All platforms share 1,410 lines: the player and the common presenters. The
Windows share is lower because its control bar is drawn by hand with raw
Win32, where Compose gets one for free. The core's 1,200 lines of tests
cover every platform at once.

## How it works

```
 Windows (Rust/Win32)   Android (Kotlin/Compose)   iOS, macOS (Swift)   Linux (Rust/GTK4)
         │                        │                        │                    │
         │              UniFFI bindings (core/ffi)  ───────┘                    │
         ▼                        ▼                                             ▼
 ┌──────────────────────────────────────────────────────────────────────────────────┐
 │ presenters   screen states, strings, shared layout rules                         │
 │ library      what media there is: local folders now, the media library later     │
 │ player       queue, playback state machine, libvlc engine and thumbnails         │
 │ vlc-sys      libvlc bindings                                                     │
 └──────────────────────────────────────────────────────────────────────────────────┘
                                 libvlc 4 (prebuilt, pinned per platform)
```

- **Intents down, screen states up.** A shell sends intents such as "play",
  "seek to 1:20" or "the surface appeared". It gets back a plain screen state
  (title, labels, times as text, enabled buttons, track menus, errors) and
  draws it as it is. Every `if` that decides behavior lives in Rust, so
  behavior and wording match on every platform and are tested without a UI.
- **A pure state machine.** The player takes an intent or a libvlc event plus
  the current time, and returns commands for libvlc. It has no threads and no
  I/O, so its tests are plain function calls.
- **Time without a stream of updates.** A screen state carries a timepoint:
  the media time, the rate, and the clock reading when that time was true.
  Shells animate the seek bar from it and get a new state only when something
  changes.
- **Video stays native.** Each shell hands the core its native surface, and
  libvlc renders into it directly; frames never pass through the core or the
  bindings. On Android, when the surface goes away (Home), playing media
  reopens without video and plays on, and paused media suspends; either way
  it comes back with video where it is when the surface returns. The core
  also says when playback must keep the app running, which the Android shell
  does with a foreground service and a media notification.
- **Platform services as data.** When the core needs the platform, such as
  reopening a document picked in an earlier run, it returns a request; the
  shell performs it with its native API and answers with the result. The core
  never calls into a shell or waits on one.
- **Sessions survive the process.** The core saves the queue and position as
  it plays, and a new process brings them back paused where they were, so
  Android killing the app in the background loses nothing.
- **Pinned libvlc.** libvlc 4 is not released yet, so `engine/` pins one
  prebuilt nightly per platform (by commit and checksum), and every pin must
  expose the same API.

## Layout

```
engine/          libvlc pins and fetch script
core/            Rust workspace: vlc-sys, platform, icons, library, player, presenters, ffi
shells/windows/  Win32 app
shells/android/  Compose app
shells/linux/    GTK 4 app
```

## Credits

The player's icons are Conic's, from the VLC Redesign by Juxtopposed
(`core/icons`).

## License

GPL v2 or later; see [LICENSE](LICENSE). VLC is a trademark of VideoLAN.
