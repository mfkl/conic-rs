//! The player over the real libvlc, headless: dummy audio and video outputs.
//! Clips are in tests/fixtures (see the README there).

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use player::runtime::{self, PlayerHandle};
use player::vlc::{VlcClock, VlcEngine, VlcOptions};
use player::{Clock, Intent, MediaItem, PlayerModel, Status};

const S: i64 = 1_000_000;

fn fixture(name: &str) -> MediaItem {
    MediaItem::from_path(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join(name),
    )
}

fn start() -> (PlayerHandle, Receiver<PlayerModel>) {
    let (tx, rx) = mpsc::channel();
    let options = VlcOptions {
        args: vec!["--aout=adummy".into(), "--vout=vdummy".into()],
        ..Default::default()
    };
    let handle = runtime::spawn(
        move |sink| VlcEngine::new(sink, options),
        VlcClock,
        None,
        move |m: &PlayerModel| {
            let _ = tx.send(m.clone());
        },
        |_| {},
    )
    .expect("libvlc starts");
    (handle, rx)
}

fn wait_for(
    rx: &Receiver<PlayerModel>,
    timeout: Duration,
    what: &str,
    pred: impl Fn(&PlayerModel) -> bool,
) -> PlayerModel {
    let deadline = Instant::now() + timeout;
    let mut last = None;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(m) if pred(&m) => return m,
            Ok(m) => last = Some(m),
            Err(_) => panic!("timed out waiting until {what}; last model: {last:#?}"),
        }
    }
}

#[test]
fn a_clip_plays_to_its_end() {
    let (player, rx) = start();
    player.send(Intent::Open {
        items: vec![fixture("two_seconds.mkv")],
        start: 0,
    });

    wait_for(&rx, Duration::from_secs(5), "it plays", |m| {
        m.status == Status::Playing
    });
    let m = wait_for(&rx, Duration::from_secs(5), "time advances", |m| {
        m.timepoint.is_some_and(|t| t.time_us > 0)
    });
    let length = m.length_us().expect("libvlc reports the length");
    assert!(
        (1_900_000..=2_100_000).contains(&length),
        "length {length} us"
    );

    let ended = wait_for(&rx, Duration::from_secs(8), "it ends", |m| {
        m.status == Status::Ended
    });
    assert_eq!(ended.error, None);
}

#[test]
fn the_queue_advances_at_the_end_of_each_item() {
    let (player, rx) = start();
    player.send(Intent::Open {
        items: vec![fixture("two_seconds.mkv"), fixture("two_seconds.mkv")],
        start: 0,
    });

    wait_for(&rx, Duration::from_secs(8), "the second item plays", |m| {
        m.index == Some(1) && m.status == Status::Playing
    });
    let ended = wait_for(&rx, Duration::from_secs(8), "the queue ends", |m| {
        m.status == Status::Ended
    });
    assert_eq!(ended.index, Some(1));
}

#[test]
fn a_seek_jumps_towards_the_end() {
    let (player, rx) = start();
    player.send(Intent::Open {
        items: vec![fixture("tracks.mkv")],
        start: 0,
    });
    wait_for(&rx, Duration::from_secs(5), "it plays and can seek", |m| {
        m.status == Status::Playing && m.seekable
    });

    let sought = Instant::now();
    player.send(Intent::SeekTo {
        time_us: 3 * S + S / 2,
    });
    wait_for(&rx, Duration::from_secs(5), "it ends", |m| {
        m.status == Status::Ended
    });
    // Playing the 4 s clip through from where it was would take over 3 s.
    assert!(
        sought.elapsed() < Duration::from_millis(2500),
        "ended {:?} after the seek",
        sought.elapsed()
    );
}

#[test]
fn tracks_are_listed_and_selected() {
    let (player, rx) = start();
    player.send(Intent::Open {
        items: vec![fixture("tracks.mkv")],
        start: 0,
    });

    let m = wait_for(
        &rx,
        Duration::from_secs(5),
        "two audio tracks and a subtitle track are listed",
        |m| m.audio_tracks.len() == 2 && m.subtitle_tracks.len() == 1,
    );
    let languages: Vec<_> = m
        .audio_tracks
        .iter()
        .map(|t| t.language.as_deref())
        .collect();
    assert_eq!(languages, [Some("eng"), Some("fra")]);

    let second = m.audio_tracks[1].id.clone();
    player.send(Intent::SelectAudio { id: second.clone() });
    wait_for(
        &rx,
        Duration::from_secs(5),
        "the second audio track is selected",
        |m| m.audio_tracks.iter().any(|t| t.id == second && t.selected),
    );

    let subtitle = m.subtitle_tracks[0].id.clone();
    player.send(Intent::SelectSubtitle {
        id: Some(subtitle.clone()),
    });
    wait_for(
        &rx,
        Duration::from_secs(5),
        "the subtitle track is selected",
        |m| {
            m.subtitle_tracks
                .iter()
                .any(|t| t.id == subtitle && t.selected)
        },
    );
    player.send(Intent::SelectSubtitle { id: None });
    wait_for(&rx, Duration::from_secs(5), "subtitles are off", |m| {
        !m.subtitle_tracks.is_empty() && m.subtitle_tracks.iter().all(|t| !t.selected)
    });
}

#[test]
fn a_missing_file_is_an_error() {
    let (player, rx) = start();
    player.send(Intent::Open {
        items: vec![fixture("does-not-exist.mkv")],
        start: 0,
    });
    let m = wait_for(&rx, Duration::from_secs(5), "it fails", |m| {
        m.status == Status::Error
    });
    assert!(m.error.is_some());
}

#[test]
fn a_path_with_forward_slashes_plays() {
    let item = fixture("two_seconds.mkv");
    // `C:/dir/file` on Windows; unchanged elsewhere.
    let forward = item.path.to_str().expect("UTF-8 path").replace('\\', "/");
    let (player, rx) = start();
    player.send(Intent::Open {
        items: vec![MediaItem::from_path(forward)],
        start: 0,
    });
    wait_for(&rx, Duration::from_secs(5), "it plays", |m| {
        m.status == Status::Playing
    });
}

#[test]
fn a_restored_session_comes_back_paused_where_it_was() {
    use player::resume::{SavedItem, Snapshot, Source};
    let (player, rx) = start();
    player.send(Intent::Restore(Snapshot {
        items: vec![SavedItem {
            source: Source::Path(fixture("tracks.mkv").path),
            title: "tracks".into(),
        }],
        index: 0,
        time_us: 2 * S,
    }));
    let paused = wait_for(&rx, Duration::from_secs(5), "it pauses", |m| {
        m.status == Status::Paused && m.length_us().is_some()
    });
    // Give a late seek or a late pause the time to show.
    std::thread::sleep(Duration::from_millis(1500));
    let mut last = paused;
    while let Ok(m) = rx.try_recv() {
        last = m;
    }
    assert_eq!(last.status, Status::Paused);
    let time = last
        .timepoint
        .expect("a timepoint")
        .time_at(VlcClock.now_us());
    assert!(
        (2 * S - S / 4..=2 * S + S / 4).contains(&time),
        "paused at {time} us, restored at {} us",
        2 * S
    );
}

/// Every model for `how_long`, with the time each shows when it arrives.
fn collect(rx: &Receiver<PlayerModel>, how_long: Duration) -> Vec<(PlayerModel, i64)> {
    let deadline = Instant::now() + how_long;
    let mut models = Vec::new();
    while let Ok(m) = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        let time = m.timepoint.map_or(-1, |t| t.time_at(VlcClock.now_us()));
        models.push((m, time));
    }
    models
}

#[test]
fn video_swaps_out_and_back_in_where_playback_is() {
    let (player, rx) = start();
    player.send(Intent::Open {
        items: vec![fixture("tracks.mkv")],
        start: 0,
    });
    wait_for(&rx, Duration::from_secs(5), "it plays past 1 s", |m| {
        m.status == Status::Playing
            && m.timepoint
                .is_some_and(|t| t.time_at(VlcClock.now_us()) > S)
    });

    // The surface goes: the media reopens without video where it was.
    player.send(Intent::VideoSurface { attached: true });
    player.send(Intent::VideoSurface { attached: false });
    let models = collect(&rx, Duration::from_millis(1200));
    assert!(
        models
            .iter()
            .all(|(m, t)| m.status == Status::Playing && *t > 900_000),
        "plays on from where it was: {:?}",
        models
            .iter()
            .map(|(m, t)| (m.status, t))
            .collect::<Vec<_>>()
    );

    player.send(Intent::PlayPause);
    let paused = wait_for(&rx, Duration::from_secs(3), "it pauses", |m| {
        m.status == Status::Paused && m.timepoint.is_some_and(|t| t.system_date_us.is_none())
    });
    let at = paused.timepoint.unwrap().time_us;

    // The surface is back: reopened with video, paused there.
    player.send(Intent::VideoSurface { attached: true });
    let models = collect(&rx, Duration::from_millis(1500));
    let (last, time) = models.last().expect("the reload reports");
    assert_eq!(last.status, Status::Paused);
    assert!(
        (time - at).abs() < 250_000,
        "paused at {time} us, was {at} us"
    );
}

#[test]
fn volume_and_mute_come_back_from_libvlc() {
    let (player, rx) = start();
    player.send(Intent::Open {
        items: vec![fixture("tracks.mkv")],
        start: 0,
    });
    wait_for(&rx, Duration::from_secs(10), "it plays", |m| {
        m.status == Status::Playing
    });
    player.send(Intent::SetVolume { percent: 40 });
    player.send(Intent::ToggleMute);
    // The model takes the values at once; then libvlc's events must agree.
    let m = wait_for(&rx, Duration::from_secs(5), "muted at 40", |m| {
        m.volume == 40 && m.muted
    });
    let later = collect(&rx, Duration::from_millis(500));
    for (m, _) in later.iter().map(|(m, t)| (m, t)).chain([(&m, &0)]) {
        assert_eq!(
            (m.volume, m.muted),
            (40, true),
            "libvlc echoed something else"
        );
    }
}

/// A shell's GL surface that refuses every video output, and counts them.
#[derive(Default)]
struct RefusingSurface {
    setups: std::sync::atomic::AtomicUsize,
}

impl player::gl::GlSurface for RefusingSurface {
    fn api(&self) -> player::gl::GlApi {
        player::gl::GlApi::OpenGl
    }
    fn setup(&self) -> bool {
        self.setups
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        false
    }
    fn cleanup(&self) {}
    fn resize(&self, _: u32, _: u32) -> bool {
        false
    }
    fn make_current(&self, _: bool) -> bool {
        false
    }
    fn proc_address(&self, _: &std::ffi::CStr) -> *mut std::ffi::c_void {
        std::ptr::null_mut()
    }
    fn swap(&self) {}
    fn set_size_reporter(&self, _: Option<player::gl::SizeReporter>) {}
}

#[test]
fn video_goes_to_the_shells_gl_surface_and_plays_on_without_it() {
    let surface = std::sync::Arc::new(RefusingSurface::default());
    let video = player::vlc::VideoOutput::OpenGl(surface.clone());
    let (tx, rx) = mpsc::channel();
    let options = VlcOptions {
        args: vec!["--aout=adummy".into()],
        video,
    };
    let player = runtime::spawn(
        move |sink| VlcEngine::new(sink, options),
        VlcClock,
        None,
        move |m: &PlayerModel| {
            let _ = tx.send(m.clone());
        },
        |_| {},
    )
    .expect("libvlc starts");
    player.send(Intent::Open {
        items: vec![fixture("two_seconds.mkv")],
        start: 0,
    });
    wait_for(&rx, Duration::from_secs(8), "it ends", |m| {
        m.status == Status::Ended
    });
    assert!(
        surface.setups.load(std::sync::atomic::Ordering::SeqCst) > 0,
        "libvlc asked the surface for a video output"
    );
}
