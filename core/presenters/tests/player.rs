//! The player presenter with no UI: models in, screen states out.

use std::sync::mpsc;
use std::time::Duration;

use player::runtime::EventSink;
use player::{
    Command, Engine, EngineEvent, EngineState, FakeClock, Intent, Msg, Player, StopReason,
    Timepoint, Track, TrackKind,
};
use presenters::format::{format_length, format_queue_position, format_time, track_label};
use presenters::{
    NowPlaying, PlaybackStatus, PlayerIntent, PlayerPresenter, PlayerScreenState, TrackOption,
    VolumeIcon, present, volume_percent,
};

const S: i64 = 1_000_000;

fn player_with(n: usize) -> Player {
    let mut p = Player::new();
    let items = (0..n)
        .map(|i| player::MediaItem::from_path(format!("/media/Episode {}.mkv", i + 1)))
        .collect();
    p.update(Msg::Intent(Intent::Open { items, start: 0 }), 0);
    p
}

fn engine(p: &mut Player, event: EngineEvent) {
    p.update(Msg::Engine(event), 0);
}

fn playing(n: usize) -> Player {
    let mut p = player_with(n);
    engine(
        &mut p,
        EngineEvent::Capabilities {
            seekable: true,
            pausable: true,
        },
    );
    engine(&mut p, EngineEvent::State(EngineState::Playing));
    p
}

fn screen(p: &Player) -> PlayerScreenState {
    present(p.model())
}

#[test]
fn nothing_queued() {
    let s = screen(&Player::new());
    assert_eq!(s.status, PlaybackStatus::Idle);
    assert_eq!(
        (
            s.title.as_str(),
            s.queue_text.as_str(),
            s.length_text.as_str()
        ),
        ("", "", "--:--")
    );
    assert!(!s.play_pause.enabled && !s.can_seek && !s.can_next && !s.can_previous);
}

#[test]
fn loading_shows_the_title_and_a_disabled_pause_button() {
    let s = screen(&player_with(3));
    assert_eq!(s.status, PlaybackStatus::Loading);
    assert_eq!(s.title, "Episode 1");
    assert_eq!(s.queue_text, "1 / 3");
    assert!(s.play_pause.shows_pause && !s.play_pause.enabled);
    assert!(s.can_next && !s.can_previous);
}

#[test]
fn the_play_pause_button_follows_the_status() {
    let mut p = playing(1);
    let s = screen(&p);
    assert_eq!(
        (
            s.play_pause.shows_pause,
            s.play_pause.label.as_str(),
            s.play_pause.enabled
        ),
        (true, "Pause", true)
    );

    engine(&mut p, EngineEvent::State(EngineState::Paused));
    let s = screen(&p);
    assert_eq!(
        (
            s.play_pause.shows_pause,
            s.play_pause.label.as_str(),
            s.play_pause.enabled
        ),
        (false, "Play", true)
    );
}

#[test]
fn seeking_needs_a_seekable_media() {
    let mut p = playing(1);
    assert!(screen(&p).can_seek);
    engine(
        &mut p,
        EngineEvent::Capabilities {
            seekable: false,
            pausable: true,
        },
    );
    assert!(!screen(&p).can_seek);
}

#[test]
fn the_timepoint_is_passed_through_for_the_shell_to_animate() {
    let mut p = playing(1);
    let tp = Timepoint {
        time_us: 61 * S,
        length_us: 3725 * S,
        rate: 1.0,
        system_date_us: Some(7),
    };
    engine(&mut p, EngineEvent::Time(tp));
    let s = screen(&p);
    assert_eq!(s.timepoint, Some(tp));
    assert_eq!(s.length_text, "1:02:05");
}

#[test]
fn an_error_has_a_message() {
    let mut p = playing(2);
    engine(
        &mut p,
        EngineEvent::MediaStopping {
            generation: Some(1),
            reason: StopReason::Error,
        },
    );
    let s = screen(&p);
    assert_eq!(s.status, PlaybackStatus::Error);
    assert_eq!(s.error_text.as_deref(), Some("Cannot play Episode 1"));
    assert!(s.play_pause.enabled, "pressing play retries");
}

#[test]
fn subtitles_get_an_off_option() {
    let mut p = playing(1);
    let t = |kind, id: &str, language: Option<&str>, selected| Track {
        id: id.into(),
        kind,
        name: None,
        language: language.map(Into::into),
        description: None,
        selected,
    };
    engine(
        &mut p,
        EngineEvent::Tracks {
            audio: vec![
                t(TrackKind::Audio, "a0", Some("eng"), true),
                t(TrackKind::Audio, "a1", None, false),
            ],
            subtitle: vec![t(TrackKind::Subtitle, "s0", Some("fr"), false)],
        },
    );
    let s = screen(&p);
    let option = |id: Option<&str>, label: &str, selected| TrackOption {
        id: id.map(Into::into),
        label: label.into(),
        selected,
    };
    assert_eq!(
        s.audio_tracks,
        vec![
            option(Some("a0"), "English", true),
            option(Some("a1"), "Track 2", false)
        ]
    );
    assert_eq!(
        s.subtitle_tracks,
        vec![
            option(None, "Off", true),
            option(Some("s0"), "French", false)
        ]
    );
}

#[test]
fn no_subtitles_no_off_option() {
    assert!(screen(&playing(1)).subtitle_tracks.is_empty());
}

mod format {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(format_time(0), "0:00");
        assert_eq!(format_time(5 * S + 999_999), "0:05");
        assert_eq!(format_time(62 * S), "1:02");
        assert_eq!(format_time(3723 * S), "1:02:03");
        assert_eq!(format_time(-S), "0:00");
        assert_eq!(format_length(None), "--:--");
    }

    #[test]
    fn queue_positions() {
        assert_eq!(format_queue_position(1, 5), "2 / 5");
        assert_eq!(format_queue_position(0, 1), "");
    }

    #[test]
    fn track_labels_prefer_libvlc_names() {
        let mut t = Track {
            id: "a".into(),
            kind: TrackKind::Audio,
            name: Some("Track 1 - [English]".into()),
            language: Some("eng".into()),
            description: None,
            selected: false,
        };
        assert_eq!(track_label(&t, 0), "Track 1 - [English]");
        t.name = None;
        assert_eq!(track_label(&t, 0), "English");
        t.language = Some("xyz".into());
        assert_eq!(track_label(&t, 0), "xyz");
    }
}

/// The presenter end to end on its thread, with an engine that plays
/// anything instantly.
#[test]
fn the_presenter_publishes_screen_states() {
    struct Instant(EventSink);
    impl Engine for Instant {
        fn execute(&mut self, command: Command) {
            if let Command::Load { .. } = command {
                self.0.send(EngineEvent::Capabilities {
                    seekable: true,
                    pausable: true,
                });
                self.0.send(EngineEvent::State(EngineState::Playing));
            }
        }
    }

    let (tx, rx) = mpsc::channel();
    let presenter = PlayerPresenter::start(
        |sink| Ok(Instant(sink)),
        FakeClock::at(0),
        None,
        move |s| tx.send(s).unwrap(),
        |_| {},
    )
    .unwrap();
    presenter.send(PlayerIntent::OpenFiles {
        paths: vec!["/media/Film.mkv".into()],
        start: 0,
    });

    let states: Vec<_> = std::iter::from_fn(|| rx.recv_timeout(Duration::from_secs(5)).ok())
        .take_while(|s| s.status != PlaybackStatus::Playing)
        .collect();
    assert_eq!(states.first().map(|s| s.status), Some(PlaybackStatus::Idle));
    for pair in states.windows(2) {
        assert_ne!(pair[0], pair[1], "identical states are not published twice");
    }
}

mod fit {
    use player::VideoSize;
    use presenters::{VideoRect, fit_video};

    fn size(width: u32, height: u32) -> Option<VideoSize> {
        Some(VideoSize { width, height })
    }

    #[test]
    fn a_wide_video_in_a_tall_area_fills_the_width_centered() {
        assert_eq!(
            fit_video(size(640, 360), 1080, 2000),
            VideoRect {
                x: 0,
                y: 696,
                width: 1080,
                height: 607
            }
        );
    }

    #[test]
    fn a_tall_video_in_a_wide_area_fills_the_height_centered() {
        assert_eq!(
            fit_video(size(1080, 1920), 1920, 1080),
            VideoRect {
                x: 656,
                y: 0,
                width: 607,
                height: 1080
            }
        );
    }

    #[test]
    fn an_unknown_size_takes_the_whole_area() {
        let whole = VideoRect {
            x: 0,
            y: 0,
            width: 800,
            height: 600,
        };
        assert_eq!(fit_video(None, 800, 600), whole);
        assert_eq!(fit_video(size(0, 0), 800, 600), whole);
    }
}

#[test]
fn now_playing_keeps_the_app_running_only_while_it_plays() {
    assert_eq!(screen(&Player::new()).now_playing, NowPlaying::Hidden);
    let mut p = player_with(1);
    assert_eq!(screen(&p).now_playing, NowPlaying::Playing, "opening");
    engine(&mut p, EngineEvent::State(EngineState::Playing));
    assert_eq!(screen(&p).now_playing, NowPlaying::Playing);
    engine(&mut p, EngineEvent::State(EngineState::Paused));
    assert_eq!(screen(&p).now_playing, NowPlaying::Paused);
    engine(
        &mut p,
        EngineEvent::MediaStopping {
            generation: Some(1),
            reason: StopReason::EndOfStream,
        },
    );
    assert_eq!(screen(&p).now_playing, NowPlaying::Hidden, "ended");
}

#[test]
fn the_volume_control_says_what_it_does() {
    let mut p = Player::new();
    let v = screen(&p).volume;
    assert_eq!(
        (
            v.percent,
            v.muted,
            v.icon,
            v.mute_label.as_str(),
            v.label.as_str()
        ),
        (100, false, VolumeIcon::High, "Mute", "Volume 100%")
    );
    assert_eq!(v.level, 100.0 / player::MAX_VOLUME as f32);
    p.update(Msg::Intent(Intent::SetVolume { percent: 20 }), 0);
    assert_eq!(screen(&p).volume.icon, VolumeIcon::Low);
    p.update(Msg::Intent(Intent::SetVolume { percent: 50 }), 0);
    assert_eq!(screen(&p).volume.icon, VolumeIcon::Medium);
    p.update(Msg::Intent(Intent::ToggleMute), 0);
    let v = screen(&p).volume;
    assert_eq!(
        (v.icon, v.mute_label.as_str(), v.label.as_str()),
        (VolumeIcon::Muted, "Unmute", "Volume 50%"),
        "muted keeps the level it comes back to"
    );
    p.update(Msg::Intent(Intent::SetVolume { percent: 0 }), 0);
    assert_eq!(screen(&p).volume.icon, VolumeIcon::Muted, "silent");
}

#[test]
fn a_volume_slider_maps_back_to_the_volume_it_shows() {
    for percent in 0..=player::MAX_VOLUME {
        let mut p = playing(1);
        p.update(Msg::Intent(Intent::SetVolume { percent }), 0);
        assert_eq!(volume_percent(screen(&p).volume.level), percent);
    }
    assert_eq!(volume_percent(-0.5), 0);
    assert_eq!(volume_percent(2.0), player::MAX_VOLUME);
}

#[test]
fn the_volume_keys_step_through_the_range() {
    let up: Intent = PlayerIntent::ChangeVolume { up: true }.into();
    let down: Intent = PlayerIntent::ChangeVolume { up: false }.into();
    let mut p = Player::new();
    for _ in 0..10 {
        p.update(Msg::Intent(up.clone()), 0);
    }
    assert_eq!(screen(&p).volume.percent, player::MAX_VOLUME);
    p.update(Msg::Intent(down), 0);
    assert_eq!(
        screen(&p).volume.percent,
        player::MAX_VOLUME - player::VOLUME_STEP as u32
    );
}
