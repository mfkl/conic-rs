//! A session over the real libvlc, headless, as the Swift shells drive it:
//! the controls' presses and drags go through the session, and each screen
//! says what the controls show.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use conic_ffi::{
    Drag, Part, PlatformRequest, PlaybackStatus, PlayerScreen, PlayerSession, ScreenObserver,
};

struct Screens(Mutex<Sender<PlayerScreen>>);

impl ScreenObserver for Screens {
    fn on_screen(&self, screen: PlayerScreen) {
        let _ = self.0.lock().unwrap().send(screen);
    }

    fn on_request(&self, _: PlatformRequest) {}
}

fn start() -> (Arc<PlayerSession>, Receiver<PlayerScreen>) {
    let (tx, rx) = mpsc::channel();
    let session = PlayerSession::new(
        Arc::new(Screens(Mutex::new(tx))),
        vec!["--aout=adummy".into(), "--vout=vdummy".into()],
        None,
    )
    .expect("libvlc starts");
    (session, rx)
}

fn wait_for(
    rx: &Receiver<PlayerScreen>,
    what: &str,
    pred: impl Fn(&PlayerScreen) -> bool,
) -> PlayerScreen {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(s) if pred(&s) => return s,
            Ok(_) => {}
            Err(_) => panic!("timed out waiting until {what}"),
        }
    }
}

fn control(s: &PlayerScreen, part: Part) -> &conic_ffi::Control {
    s.controls.iter().find(|c| c.part == part).unwrap()
}

#[test]
fn the_controls_play_drag_and_follow_full_screen() {
    let (session, rx) = start();
    let clip =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../player/tests/fixtures/two_seconds.mkv");
    session.open_paths(vec![clip.to_string_lossy().into_owned()], 0);

    let s = wait_for(&rx, "it plays", |s| {
        s.status == PlaybackStatus::Playing && s.timepoint.is_some_and(|t| t.length_us > 0)
    });
    assert_eq!(control(&s, Part::PlayPause).icon.as_deref(), Some("Pause"));
    assert!(control(&s, Part::Seek).enabled);

    session.press(Part::PlayPause);
    wait_for(&rx, "it pauses", |s| s.status == PlaybackStatus::Paused);

    session.drag(Part::Volume, 0.25);
    let s = wait_for(&rx, "the volume drags", |s| {
        s.drag == Some(Drag::Volume { value: 0.25 })
    });
    assert_eq!(s.volume.level, 0.25);
    session.end_drag();
    wait_for(&rx, "the drag ends", |s| s.drag.is_none());

    session.drag(Part::Seek, 0.5);
    wait_for(&rx, "the seek drags", |s| {
        s.drag == Some(Drag::Seek { value: 0.5 })
    });
    session.end_drag();
    wait_for(&rx, "it seeks", |s| {
        s.drag.is_none() && s.timepoint.is_some_and(|t| t.time_us >= 900_000)
    });

    session.set_full_screen(true);
    let s = wait_for(&rx, "full screen shows", |s| {
        control(s, Part::FullScreen).icon.as_deref() == Some("FullscreenExit")
    });
    assert!(!control(&s, Part::Back).enabled);
}
