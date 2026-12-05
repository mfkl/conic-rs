//! `--shots DIR clip [clip...]`: walk the player screen through its states
//! and save a PNG of the window in each, for checking the shell without a
//! person at the screen (under Xvfb, say). Exits 1 if a state does not come
//! within its time.
//!
//! The steps: no media; the clips opened as a queue, the first playing
//! (chrome shown); playing with the chrome hidden; paused; with two clips
//! or more, the next one playing with the tracks menu open; a file libvlc
//! cannot play (the error).

use std::path::{Path, PathBuf};

use gtk::prelude::*;
use presenters::{PlaybackStatus, PlayerIntent};

use crate::app::now_us;

const TIMEOUT_US: i64 = 20_000_000;
/// Long enough for the chrome to hide while playing.
const HIDDEN_AFTER_US: i64 = presenters::HIDE_AFTER_US + 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    NoMedia,
    Playing,
    PlayingHidden,
    Paused,
    Tracks,
    Error,
    Done,
}

pub struct Shots {
    dir: PathBuf,
    clips: Vec<PathBuf>,
    step: Step,
    since_us: i64,
}

impl Shots {
    pub fn new(dir: PathBuf, clips: Vec<PathBuf>) -> Self {
        Shots {
            dir,
            clips,
            step: Step::NoMedia,
            since_us: now_us(),
        }
    }

    /// Every chrome tick: take the shot when the step's state is there,
    /// then start the next step.
    pub fn step(ui: &crate::app::UiRef) {
        let mut shots = ui.shots.borrow_mut();
        let Some(s) = shots.as_mut() else {
            return;
        };
        let now = now_us();
        let elapsed = now - s.since_us;
        let state = ui.state();
        let playing = state.status == PlaybackStatus::Playing && ui.video().has_frame();
        let (ready, name) = match s.step {
            Step::NoMedia => (elapsed > 1_000_000, "no-media"),
            Step::Playing => (playing && elapsed > 1_500_000, "playing"),
            Step::PlayingHidden => (
                playing && elapsed > HIDDEN_AFTER_US,
                "playing-chrome-hidden",
            ),
            Step::Paused => (
                state.status == PlaybackStatus::Paused && elapsed > 1_000_000,
                "paused",
            ),
            Step::Tracks => (
                playing && !state.audio_tracks.is_empty() && elapsed > 1_500_000,
                "tracks-menu",
            ),
            Step::Error => (
                state.status == PlaybackStatus::Error && elapsed > 500_000,
                "error",
            ),
            Step::Done => return,
        };
        if !ready {
            if elapsed > TIMEOUT_US {
                eprintln!("conic: --shots: {name} did not come ({:?})", state.status);
                ui.set_exit_code(1);
                s.step = Step::Done;
                drop(shots);
                ui.window().close();
            } else if s.step == Step::Tracks && playing && !ui.tracks_menu().is_visible() {
                ui.show_tracks_menu(true);
            }
            return;
        }
        let path = s.dir.join(format!("{name}.png"));
        match save(ui.window(), &ui.tracks_menu(), &path) {
            Ok(()) => println!("conic: saved {}", path.display()),
            Err(e) => {
                eprintln!("conic: --shots: {}: {e}", path.display());
                ui.set_exit_code(1);
            }
        }
        s.since_us = now;
        s.step = match s.step {
            Step::NoMedia => {
                ui.open_files(s.clips.clone());
                Step::Playing
            }
            Step::Playing => Step::PlayingHidden,
            Step::PlayingHidden => {
                ui.send(PlayerIntent::PlayPause);
                Step::Paused
            }
            Step::Paused if s.clips.len() > 1 => {
                ui.send(PlayerIntent::Next);
                Step::Tracks
            }
            Step::Paused | Step::Tracks => {
                ui.show_tracks_menu(false);
                let bad = s.dir.join("not-a-video.mkv");
                let _ = std::fs::write(&bad, b"this is not a video");
                ui.open_files(vec![bad]);
                Step::Error
            }
            Step::Error | Step::Done => Step::Done,
        };
        if s.step == Step::Done {
            drop(shots);
            ui.window().close();
        }
    }
}

/// Render the window's content with GSK, as it shows, into a PNG; with the
/// popover over it when it is open (a popover is a surface of its own).
fn save(
    window: &adw::ApplicationWindow,
    popover: &gtk::Popover,
    path: &Path,
) -> Result<(), String> {
    let (w, h) = (window.width(), window.height());
    let snapshot = gtk::Snapshot::new();
    gtk::WidgetPaintable::new(Some(window)).snapshot(&snapshot, w as f64, h as f64);
    if popover.is_visible()
        && let Some(popup) = popover
            .surface()
            .and_then(|s| s.downcast::<gtk::gdk::Popup>().ok())
    {
        snapshot.save();
        snapshot.translate(&gtk::graphene::Point::new(
            popup.position_x() as f32,
            popup.position_y() as f32,
        ));
        gtk::WidgetPaintable::new(Some(popover)).snapshot(
            &snapshot,
            popover.width() as f64,
            popover.height() as f64,
        );
        snapshot.restore();
    }
    let node = snapshot.to_node().ok_or("nothing drawn")?;
    let renderer = window.renderer().ok_or("no renderer")?;
    let bounds = gtk::graphene::Rect::new(0.0, 0.0, w as f32, h as f32);
    let texture = renderer.render_texture(node, Some(&bounds));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    texture.save_to_png(path).map_err(|e| e.to_string())
}
