//! Conic for Linux: a GTK 4 and libadwaita shell over the Rust core and
//! libvlc 4.
//!
//!     conic [--libvlc-option...] [file...]
//!     conic --shots DIR [--libvlc-option...] <clip>...   save a PNG of each state; exit 1 on failure
//!
//! Options the shell does not know, such as `--no-audio` or `--gl-allow-sw`,
//! go to libvlc as they are.

mod app;
mod icon;
mod seekbar;
mod shots;
mod video;

use std::path::PathBuf;

fn main() {
    let mut options = app::Options {
        files: Vec::new(),
        vlc_args: Vec::new(),
        shots: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--shots" => options.shots = args.next().map(PathBuf::from),
            _ if arg.starts_with("--") => options.vlc_args.push(arg),
            _ => options.files.push(PathBuf::from(arg)),
        }
    }
    if options.shots.is_some() && options.files.is_empty() {
        eprintln!("usage: conic --shots DIR [--libvlc-option...] <clip>...");
        std::process::exit(2);
    }
    std::process::exit(app::run(options));
}
