# vlc-sys

Raw bindings to the prebuilt libvlc 4 pinned in `engine/libvlc.toml`.

- `include/vlc/` is a copy of the pinned SDK's public headers.
- `src/bindings.rs` is generated from them and committed, so builds never need
  libclang.
- `build.rs` only links: it adds `$LIBVLC_DIR/<platform>/lib` (set in
  `core/.cargo/config.toml`) and links `libvlc`.
- Test binaries run through `engine/with-libvlc.cmd` (Windows) or
  `engine/with-libvlc.sh` (Linux), which put the staged libvlc on the loader
  path.
- Linux's pin is a snap, which has no headers: `fetch.py linux-x86_64
  --check-headers` checks that `libvlc.so` exports exactly the functions
  `include/vlc` declares.

## Moving the pin

1. Update `engine/libvlc.toml` and run `python engine/fetch.py win64`.
2. Copy `engine/dist/win64/include/vlc/*.h` over `include/vlc/`.
3. From `core/`: `cargo build -p vlc-sys --features regen` (needs libclang,
   for example LLVM in `C:\Program Files\LLVM`, or set `LIBCLANG_PATH`).
4. `python engine/fetch.py win64 --check-headers`, then `cargo test`. The
   `abi` test fails if the loaded libvlc's ABI differs from the bindings.

Review the header and bindings diff: it is the libvlc API change.

Not bound yet: `libvlc_log_set` and `libvlc_log_set_file`. Their `va_list`
and `FILE*` types differ per target and C runtime.
