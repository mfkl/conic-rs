//! Play files in a window libvlc opens, printing each state change. Exits
//! when the queue ends.
//!
//!     cargo run -p player --example play -- <file>...
//!
//! Type a command and Enter: p (play/pause), n (next), b (previous),
//! f / r (seek 10 s forward / back), q (quit).

use std::io::BufRead;
use std::sync::mpsc;

use player::runtime;
use player::vlc::{VlcClock, VlcEngine, VlcOptions, loaded_version};
use player::{Intent, MediaItem, PlayerModel, Status};

enum Event {
    Intent(Intent),
    Quit,
}

fn main() {
    let items: Vec<MediaItem> = std::env::args().skip(1).map(MediaItem::from_path).collect();
    if items.is_empty() {
        eprintln!("usage: play <file>...");
        std::process::exit(2);
    }
    println!("libvlc {}", loaded_version());

    let (tx, rx) = mpsc::channel();
    let on_end = tx.clone();
    let mut last_line = String::new();
    let player = runtime::spawn(
        |sink| VlcEngine::new(sink, VlcOptions::default()),
        VlcClock,
        None,
        move |m: &PlayerModel| {
            let line = describe(m);
            if line != last_line {
                println!("{line}");
                last_line = line;
            }
            if matches!(m.status, Status::Ended | Status::Error) {
                let _ = on_end.send(Event::Quit);
            }
        },
        |_| {},
    )
    .unwrap_or_else(|e| {
        eprintln!("cannot start libvlc: {e}");
        std::process::exit(1);
    });

    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let intent = match line.as_deref().map(str::trim) {
                Ok("p") => Intent::PlayPause,
                Ok("n") => Intent::Next,
                Ok("b") => Intent::Previous,
                Ok("f") => Intent::SeekBy {
                    delta_us: 10_000_000,
                },
                Ok("r") => Intent::SeekBy {
                    delta_us: -10_000_000,
                },
                Ok("q") => {
                    let _ = tx.send(Event::Quit);
                    return;
                }
                Ok(_) => continue,
                Err(_) => return,
            };
            if tx.send(Event::Intent(intent)).is_err() {
                return;
            }
        }
        // stdin ended (or was never there): play until the queue ends.
    });

    player.send(Intent::Open { items, start: 0 });
    while let Ok(Event::Intent(intent)) = rx.recv() {
        player.send(intent);
    }
}

/// One line per state; time updates are left out so the output stays readable.
fn describe(m: &PlayerModel) -> String {
    let title = m.current().map_or("-", |i| i.title.as_str());
    let length = m
        .length_us()
        .map_or("?".into(), |l| format!("{:.1}s", l as f64 / 1e6));
    let tracks = format!(
        "{} audio, {} subtitle",
        m.audio_tracks.len(),
        m.subtitle_tracks.len()
    );
    format!(
        "{:?} {title} [{}/{}] length {length}, {tracks}, seekable {}{}",
        m.status,
        m.index.map_or(0, |i| i + 1),
        m.queue.len(),
        m.seekable,
        m.error
            .as_ref()
            .map(|e| format!(", error {e:?}"))
            .unwrap_or_default()
    )
}
