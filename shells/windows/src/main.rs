//! Conic for Windows: a Win32 shell over the Rust core and libvlc 4.
//!
//!     conic [--no-audio] [file... | folder]
//!     conic --smoke [--no-audio] <clip>   play, pause, seek, resume; exit 1 on failure

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod bar;
mod gfx;
mod layered;
mod list;
mod overlay;
mod top;
mod win;

use std::path::PathBuf;

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

fn main() {
    let mut options = app::Options {
        files: Vec::new(),
        smoke: false,
        vlc_args: Vec::new(),
    };
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--smoke" => options.smoke = true,
            "--no-audio" => options.vlc_args.push(arg),
            _ => options.files.push(PathBuf::from(arg)),
        }
    }
    if options.smoke && options.files.is_empty() {
        eprintln!("usage: conic --smoke [--no-audio] <clip>");
        std::process::exit(2);
    }

    win::enable_dpi_awareness();
    // SAFETY: once, on the UI thread, before any COM use.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let code = app::run(options).unwrap_or_else(|e| {
        eprintln!("conic: {e}");
        1
    });
    std::process::exit(code);
}
