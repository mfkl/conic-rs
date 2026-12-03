# conic-rs

One Rust app core over libvlc 4, driving native shells.

## Build and test (Windows, x64)

Needs Rust (rustup; `core/rust-toolchain.toml` pins the version), the MSVC
build tools, Python 3.11+ and 7-Zip.

```sh
python engine/fetch.py win64      # download, verify and stage the pinned libvlc 4
cd core
cargo test                        # state machine, presenters, and libvlc headless
cargo run -p player --example play -- path/to/video.mkv
```

`cargo test` and `cargo run` go through `engine/with-libvlc.cmd`, which puts
the staged libvlc on `PATH`.

## Layout

```
engine/      libvlc.toml (pins), fetch.py; nothing is built here
core/
  vlc-sys/     bindings over the pinned libvlc headers
  player/      queue and playback state machine, libvlc engine
  presenters/  screen states and intents for the shells
```

## License

GPL v2 or later; see [LICENSE](LICENSE). VLC is a trademark of VideoLAN.
