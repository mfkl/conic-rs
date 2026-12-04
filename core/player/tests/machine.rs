//! The state machine, driven by hand: no threads, no clock, no libvlc.

use player::{
    Command, EngineEvent, EngineState, Intent, MediaItem, Msg, Player, PlayerError, Status,
    StopReason, Timepoint, Track, TrackKind, VideoSize,
};

const S: i64 = 1_000_000;

fn items(n: usize) -> Vec<MediaItem> {
    (0..n)
        .map(|i| MediaItem::from_path(format!("/media/clip{i}.mkv")))
        .collect()
}

fn intent(p: &mut Player, intent: Intent) -> Vec<Command> {
    p.update(Msg::Intent(intent), 0)
}

fn intent_at(p: &mut Player, intent: Intent, now_us: i64) -> Vec<Command> {
    p.update(Msg::Intent(intent), now_us)
}

fn event(p: &mut Player, event: EngineEvent) -> Vec<Command> {
    p.update(Msg::Engine(event), 0)
}

fn load(item: &MediaItem, generation: u64) -> Command {
    Command::Load {
        item: item.clone(),
        generation,
    }
}

/// Opens `n` items at `start` and brings the player to Playing, seekable.
fn playing(n: usize, start: usize) -> Player {
    let mut p = Player::new();
    intent(
        &mut p,
        Intent::Open {
            items: items(n),
            start,
        },
    );
    event(
        &mut p,
        EngineEvent::Capabilities {
            seekable: true,
            pausable: true,
        },
    );
    event(&mut p, EngineEvent::State(EngineState::Playing));
    p
}

fn eos(generation: u64) -> EngineEvent {
    EngineEvent::MediaStopping {
        generation: Some(generation),
        reason: StopReason::EndOfStream,
    }
}

fn track(kind: TrackKind, id: &str, selected: bool) -> Track {
    Track {
        id: id.into(),
        kind,
        name: None,
        language: None,
        description: None,
        selected,
    }
}

#[test]
fn open_loads_and_plays_the_start_item() {
    let mut p = Player::new();
    let queue = items(3);
    let cmds = intent(
        &mut p,
        Intent::Open {
            items: queue.clone(),
            start: 1,
        },
    );
    assert_eq!(cmds, vec![load(&queue[1], 1)]);
    assert_eq!(p.model().status, Status::Opening);
    assert_eq!(p.model().index, Some(1));
    assert_eq!(p.model().queue, queue);
}

#[test]
fn open_with_an_empty_queue_does_nothing() {
    let mut p = Player::new();
    assert!(
        intent(
            &mut p,
            Intent::Open {
                items: vec![],
                start: 0
            }
        )
        .is_empty()
    );
    assert_eq!(p.model().status, Status::Idle);
}

#[test]
fn open_clamps_the_start_index() {
    let mut p = Player::new();
    intent(
        &mut p,
        Intent::Open {
            items: items(2),
            start: 9,
        },
    );
    assert_eq!(p.model().index, Some(1));
}

#[test]
fn the_end_of_an_item_plays_the_next_one() {
    let mut p = playing(3, 0);
    assert_eq!(event(&mut p, eos(1)), vec![load(&items(3)[1], 2)]);
    assert_eq!(p.model().index, Some(1));
    assert_eq!(p.model().status, Status::Opening);
}

#[test]
fn the_end_of_the_last_item_ends_without_loading() {
    let mut p = playing(1, 0);
    event(
        &mut p,
        EngineEvent::Time(Timepoint {
            time_us: S,
            length_us: 2 * S,
            rate: 1.0,
            system_date_us: Some(0),
        }),
    );
    assert!(event(&mut p, eos(1)).is_empty());
    assert_eq!(p.model().status, Status::Ended);
    assert_eq!(p.model().timepoint, Some(Timepoint::paused(2 * S, 2 * S)));
}

#[test]
fn a_late_stop_from_the_previous_item_is_ignored() {
    let mut p = playing(3, 0);
    intent(&mut p, Intent::Next);
    assert!(event(&mut p, eos(1)).is_empty());
    assert_eq!(p.model().index, Some(1));
}

#[test]
fn a_stop_the_player_asked_for_is_not_an_end() {
    let mut p = playing(3, 0);
    let user_stop = EngineEvent::MediaStopping {
        generation: Some(1),
        reason: StopReason::User,
    };
    assert!(event(&mut p, user_stop).is_empty());
    assert_eq!(p.model().status, Status::Playing);
}

#[test]
fn next_and_previous_at_the_ends_send_nothing() {
    let mut p = playing(2, 0);
    assert!(intent(&mut p, Intent::Previous).is_empty());
    assert_eq!(intent(&mut p, Intent::Next), vec![load(&items(2)[1], 2)]);
    assert!(intent(&mut p, Intent::Next).is_empty());
    assert_eq!(
        intent(&mut p, Intent::Previous),
        vec![load(&items(2)[0], 3)]
    );
}

#[test]
fn a_seek_before_the_media_can_seek_is_applied_once_it_can() {
    let mut p = Player::new();
    intent(
        &mut p,
        Intent::Open {
            items: items(1),
            start: 0,
        },
    );
    assert!(intent(&mut p, Intent::SeekTo { time_us: 5 * S }).is_empty());
    assert!(event(&mut p, EngineEvent::State(EngineState::Playing)).is_empty());
    let cmds = event(
        &mut p,
        EngineEvent::Capabilities {
            seekable: true,
            pausable: true,
        },
    );
    assert_eq!(
        cmds,
        vec![Command::SeekTo {
            time_us: 5 * S,
            fast: false
        }]
    );
    // Applied once only.
    assert!(
        event(
            &mut p,
            EngineEvent::Capabilities {
                seekable: true,
                pausable: true
            }
        )
        .is_empty()
    );
}

#[test]
fn a_pending_seek_is_dropped_when_another_item_loads() {
    let mut p = Player::new();
    intent(
        &mut p,
        Intent::Open {
            items: items(2),
            start: 0,
        },
    );
    intent(&mut p, Intent::SeekTo { time_us: 5 * S });
    intent(&mut p, Intent::Next);
    event(&mut p, EngineEvent::State(EngineState::Playing));
    assert!(
        event(
            &mut p,
            EngineEvent::Capabilities {
                seekable: true,
                pausable: true
            }
        )
        .is_empty()
    );
}

#[test]
fn a_seek_moves_the_timepoint_before_libvlc_answers() {
    let mut p = playing(1, 0);
    event(
        &mut p,
        EngineEvent::Time(Timepoint {
            time_us: S,
            length_us: 10 * S,
            rate: 1.0,
            system_date_us: Some(100),
        }),
    );
    let cmds = intent_at(&mut p, Intent::SeekTo { time_us: 3 * S }, 200);
    assert_eq!(
        cmds,
        vec![Command::SeekTo {
            time_us: 3 * S,
            fast: false
        }]
    );
    let tp = p.model().timepoint.unwrap();
    assert_eq!((tp.time_us, tp.system_date_us), (3 * S, Some(200)));
}

#[test]
fn a_seek_is_clamped_to_the_media() {
    let mut p = playing(1, 0);
    event(&mut p, EngineEvent::LengthChanged { length_us: 10 * S });
    assert_eq!(
        intent(&mut p, Intent::SeekTo { time_us: 99 * S }),
        vec![Command::SeekTo {
            time_us: 10 * S,
            fast: false
        }]
    );
    assert_eq!(
        intent(&mut p, Intent::SeekTo { time_us: -S }),
        vec![Command::SeekTo {
            time_us: 0,
            fast: false
        }]
    );
}

#[test]
fn seek_by_starts_from_the_current_time() {
    let mut p = playing(1, 0);
    event(
        &mut p,
        EngineEvent::Time(Timepoint {
            time_us: S,
            length_us: 60 * S,
            rate: 1.0,
            system_date_us: Some(0),
        }),
    );
    let cmds = intent_at(&mut p, Intent::SeekBy { delta_us: 10 * S }, 2 * S);
    assert_eq!(
        cmds,
        vec![Command::SeekTo {
            time_us: 13 * S,
            fast: false
        }]
    );
}

#[test]
fn a_seek_while_paused_keeps_the_clock_stopped() {
    let mut p = playing(1, 0);
    event(&mut p, EngineEvent::State(EngineState::Paused));
    intent_at(&mut p, Intent::SeekTo { time_us: 3 * S }, 500);
    assert_eq!(p.model().timepoint.unwrap().system_date_us, None);
}

#[test]
fn play_pause_follows_the_engine_state() {
    let mut p = playing(1, 0);
    assert_eq!(intent(&mut p, Intent::PlayPause), vec![Command::Pause]);
    assert_eq!(
        p.model().status,
        Status::Playing,
        "the engine reports the pause"
    );
    event(&mut p, EngineEvent::State(EngineState::Paused));
    assert_eq!(p.model().status, Status::Paused);
    assert_eq!(intent(&mut p, Intent::PlayPause), vec![Command::Resume]);
}

#[test]
fn play_pause_does_nothing_on_a_live_stream_that_cannot_pause() {
    let mut p = playing(1, 0);
    event(
        &mut p,
        EngineEvent::Capabilities {
            seekable: false,
            pausable: false,
        },
    );
    assert!(intent(&mut p, Intent::PlayPause).is_empty());
}

#[test]
fn play_pause_after_the_end_replays_the_current_item() {
    let mut p = playing(1, 0);
    event(&mut p, eos(1));
    assert_eq!(
        intent(&mut p, Intent::PlayPause),
        vec![load(&items(1)[0], 2)]
    );
}

#[test]
fn an_engine_error_keeps_the_queue() {
    let mut p = playing(3, 1);
    event(
        &mut p,
        EngineEvent::MediaStopping {
            generation: Some(1),
            reason: StopReason::Error,
        },
    );
    let m = p.model();
    assert_eq!(m.status, Status::Error);
    assert_eq!(
        m.error,
        Some(PlayerError::Playback {
            title: "clip1".into()
        })
    );
    assert_eq!((m.queue.len(), m.index), (3, Some(1)));
}

#[test]
fn the_clock_freezes_where_it_paused() {
    let mut p = playing(1, 0);
    event(
        &mut p,
        EngineEvent::Time(Timepoint {
            time_us: S,
            length_us: 10 * S,
            rate: 1.0,
            system_date_us: Some(0),
        }),
    );
    event(
        &mut p,
        EngineEvent::TimePaused {
            system_date_us: S / 2,
        },
    );
    assert_eq!(
        p.model().timepoint,
        Some(Timepoint::paused(S + S / 2, 10 * S))
    );
}

#[test]
fn track_changes_refresh_the_track_lists() {
    let mut p = playing(1, 0);
    assert_eq!(
        event(&mut p, EngineEvent::TracksDirty),
        vec![Command::RefreshTracks]
    );
    let audio = vec![
        track(TrackKind::Audio, "audio/0", true),
        track(TrackKind::Audio, "audio/1", false),
    ];
    let subtitle = vec![track(TrackKind::Subtitle, "spu/0", false)];
    event(
        &mut p,
        EngineEvent::Tracks {
            audio: audio.clone(),
            subtitle: subtitle.clone(),
        },
    );
    assert_eq!(
        (&p.model().audio_tracks, &p.model().subtitle_tracks),
        (&audio, &subtitle)
    );
}

#[test]
fn selecting_tracks() {
    let mut p = playing(1, 0);
    let audio = vec![
        track(TrackKind::Audio, "audio/0", true),
        track(TrackKind::Audio, "audio/1", false),
    ];
    let subtitle = vec![track(TrackKind::Subtitle, "spu/0", true)];
    event(&mut p, EngineEvent::Tracks { audio, subtitle });

    assert_eq!(
        intent(
            &mut p,
            Intent::SelectAudio {
                id: "audio/1".into()
            }
        ),
        vec![Command::SelectTrack {
            kind: TrackKind::Audio,
            id: "audio/1".into()
        }]
    );
    assert!(
        intent(
            &mut p,
            Intent::SelectAudio {
                id: "audio/7".into()
            }
        )
        .is_empty(),
        "unknown id"
    );
    assert_eq!(
        intent(&mut p, Intent::SelectSubtitle { id: None }),
        vec![Command::UnselectTracks {
            kind: TrackKind::Subtitle
        }]
    );
}

#[test]
fn loading_another_item_clears_the_previous_media_state() {
    let mut p = playing(2, 0);
    event(
        &mut p,
        EngineEvent::Tracks {
            audio: vec![track(TrackKind::Audio, "audio/0", true)],
            subtitle: vec![],
        },
    );
    event(&mut p, EngineEvent::LengthChanged { length_us: 10 * S });
    intent(&mut p, Intent::Next);
    let m = p.model();
    assert!(m.audio_tracks.is_empty() && m.timepoint.is_none() && !m.seekable);
}

mod timepoint {
    use super::*;

    #[test]
    fn advances_with_the_rate() {
        let tp = Timepoint {
            time_us: 10 * S,
            length_us: 60 * S,
            rate: 2.0,
            system_date_us: Some(100 * S),
        };
        assert_eq!(tp.time_at(101 * S), 12 * S);
        assert_eq!(tp.position_at(101 * S), Some(0.2));
    }

    #[test]
    fn stays_put_while_paused() {
        let tp = Timepoint::paused(10 * S, 60 * S);
        assert_eq!(tp.time_at(999 * S), 10 * S);
    }

    #[test]
    fn stays_within_the_media() {
        let tp = Timepoint {
            time_us: 59 * S,
            length_us: 60 * S,
            rate: 1.0,
            system_date_us: Some(0),
        };
        assert_eq!(tp.time_at(5 * S), 60 * S);
        assert_eq!(tp.time_at(-5 * S), 54 * S);
        let tp = Timepoint {
            time_us: S,
            length_us: 60 * S,
            rate: 1.0,
            system_date_us: Some(10 * S),
        };
        assert_eq!(tp.time_at(0), 0);
    }

    #[test]
    fn has_no_position_without_a_length() {
        let tp = Timepoint {
            time_us: S,
            length_us: 0,
            rate: 1.0,
            system_date_us: Some(0),
        };
        assert_eq!(tp.position_at(S), None);
        assert_eq!(tp.time_at(5 * S), 6 * S);
    }
}

fn surface(p: &mut Player, attached: bool) -> Vec<Command> {
    intent(p, Intent::VideoSurface { attached })
}

#[test]
fn without_surface_reports_playback_starts_at_once() {
    let mut p = Player::new();
    let all = items(1);
    let cmds = intent(
        &mut p,
        Intent::Open {
            items: all.clone(),
            start: 0,
        },
    );
    assert_eq!(cmds, vec![load(&all[0], 1)]);
}

#[test]
fn a_load_waits_for_the_surface() {
    let mut p = Player::new();
    assert!(surface(&mut p, false).is_empty());
    let all = items(2);
    assert!(
        intent(
            &mut p,
            Intent::Open {
                items: all.clone(),
                start: 1
            }
        )
        .is_empty()
    );
    assert_eq!(p.model().status, Status::Opening);
    assert_eq!(surface(&mut p, true), vec![load(&all[1], 2)]);
    // Only once.
    assert!(surface(&mut p, true).is_empty());
}

/// Brings a playing player to 5 s of 60, with the surface attached.
fn playing_at_5s(n: usize) -> Player {
    let mut p = playing(n, 0);
    event(
        &mut p,
        EngineEvent::Time(Timepoint {
            time_us: 5 * S,
            length_us: 60 * S,
            rate: 1.0,
            system_date_us: Some(0),
        }),
    );
    assert!(
        surface(&mut p, true).is_empty(),
        "already attached: nothing to do"
    );
    p
}

fn load_paused(item: usize, generation: u64) -> Command {
    Command::LoadPaused {
        item: items(2)[item].clone(),
        generation,
    }
}

#[test]
fn losing_the_surface_while_playing_plays_on_without_video() {
    let mut p = playing_at_5s(1);
    let cmds = intent_at(&mut p, Intent::VideoSurface { attached: false }, 2 * S);
    assert_eq!(
        cmds,
        vec![Command::SetVideo { enabled: false }, load_paused(0, 2)],
        "the media reopens without video"
    );
    assert_eq!(p.model().status, Status::Playing, "to the user it plays on");
    assert!(surface(&mut p, false).is_empty());
    // Until the new player pauses on its first frame, states and times (of
    // the old player or the new one) change nothing.
    event(&mut p, eos(1));
    event(&mut p, EngineEvent::State(EngineState::Playing));
    event(
        &mut p,
        EngineEvent::Time(Timepoint {
            time_us: 0,
            length_us: 60 * S,
            rate: 1.0,
            system_date_us: Some(2 * S),
        }),
    );
    assert_eq!(p.model().status, Status::Playing);
    assert_eq!(
        p.model().timepoint.unwrap().time_at(60 * S),
        7 * S,
        "the clock stops where it was while the media reopens"
    );
    // Paused on its first frame: back to where it was, and on.
    assert_eq!(
        event(&mut p, EngineEvent::State(EngineState::Paused)),
        vec![
            Command::SeekTo {
                time_us: 7 * S,
                fast: false
            },
            Command::Resume
        ]
    );
    assert_eq!(p.model().status, Status::Playing);
    // From here its events count again.
    event(&mut p, EngineEvent::State(EngineState::Paused));
    assert_eq!(p.model().status, Status::Paused);
    event(&mut p, EngineEvent::State(EngineState::Playing));

    let cmds = intent_at(&mut p, Intent::VideoSurface { attached: true }, 10 * S);
    assert_eq!(
        cmds,
        vec![Command::SetVideo { enabled: true }, load_paused(0, 3)]
    );
    assert_eq!(p.model().status, Status::Playing);
    assert!(surface(&mut p, true).is_empty());
}

#[test]
fn the_next_item_plays_on_without_video_in_the_background() {
    let mut p = playing_at_5s(2);
    surface(&mut p, false);
    event(&mut p, EngineEvent::State(EngineState::Paused));
    let cmds = event(&mut p, eos(2));
    assert_eq!(cmds, vec![load(&items(2)[1], 3)], "video stays off");
    // Back while the next item still opens: it starts over, with video.
    let cmds = surface(&mut p, true);
    assert_eq!(
        cmds,
        vec![Command::SetVideo { enabled: true }, load_paused(1, 4)]
    );
    assert_eq!(
        event(&mut p, EngineEvent::State(EngineState::Paused)),
        vec![Command::Resume],
        "from the start: no seek"
    );
}

#[test]
fn paused_in_the_background_it_reopens_paused_when_the_surface_returns() {
    let mut p = playing_at_5s(1);
    surface(&mut p, false);
    event(&mut p, EngineEvent::State(EngineState::Paused));
    // Paused from the notification.
    event(&mut p, EngineEvent::State(EngineState::Playing));
    assert_eq!(intent(&mut p, Intent::PlayPause), vec![Command::Pause]);
    event(&mut p, EngineEvent::State(EngineState::Paused));
    event(&mut p, EngineEvent::TimePaused { system_date_us: 0 });
    let cmds = intent_at(&mut p, Intent::VideoSurface { attached: true }, 30 * S);
    assert_eq!(
        cmds,
        vec![Command::SetVideo { enabled: true }, load_paused(0, 3)]
    );
    assert_eq!(p.model().status, Status::Paused);
    assert_eq!(
        event(&mut p, EngineEvent::State(EngineState::Paused)),
        vec![Command::SeekTo {
            time_us: 5 * S,
            fast: false
        }],
        "it stays paused"
    );
}

fn time(time_us: i64, system_date_us: i64) -> EngineEvent {
    EngineEvent::Time(Timepoint {
        time_us,
        length_us: 60 * S,
        rate: 1.0,
        system_date_us: Some(system_date_us),
    })
}

#[test]
fn late_times_from_before_the_seek_back_are_ignored_a_few_times() {
    let mut p = playing_at_5s(1);
    intent_at(&mut p, Intent::VideoSurface { attached: false }, 2 * S);
    event(&mut p, EngineEvent::State(EngineState::Paused));
    // The reopened media's start, reported late from another thread.
    event(&mut p, time(50_000, 3 * S));
    assert_eq!(p.model().timepoint.unwrap().time_us, 7 * S);
    // Once the seek landed, times count again.
    event(&mut p, time(7 * S, 4 * S));
    assert_eq!(p.model().timepoint.unwrap().time_us, 7 * S);
    event(&mut p, time(100_000, 5 * S));
    assert_eq!(p.model().timepoint.unwrap().time_us, 100_000);

    // A seek that never happened shows after a few reports.
    let mut p = playing_at_5s(1);
    intent_at(&mut p, Intent::VideoSurface { attached: false }, 2 * S);
    event(&mut p, EngineEvent::State(EngineState::Paused));
    for t in 1..=4 {
        event(&mut p, time(t * S / 10, t * S));
    }
    assert_eq!(p.model().timepoint.unwrap().time_us, 4 * S / 10);
}

#[test]
fn a_reopened_media_that_fails_is_an_error() {
    let mut p = playing_at_5s(1);
    surface(&mut p, false);
    event(
        &mut p,
        EngineEvent::MediaStopping {
            generation: Some(2),
            reason: StopReason::Error,
        },
    );
    assert_eq!(p.model().status, Status::Error);
}

#[test]
fn back_after_the_end_turns_video_on_for_what_opens_next() {
    let mut p = playing_at_5s(1);
    surface(&mut p, false);
    event(&mut p, EngineEvent::State(EngineState::Paused));
    event(&mut p, eos(2));
    assert_eq!(p.model().status, Status::Ended);
    assert_eq!(
        surface(&mut p, true),
        vec![Command::SetVideo { enabled: true }]
    );
}

#[test]
fn losing_the_surface_while_paused_suspends_and_getting_it_back_resumes_there() {
    let mut p = playing_at_5s(1);
    intent(&mut p, Intent::PlayPause);
    event(&mut p, EngineEvent::State(EngineState::Paused));
    event(&mut p, EngineEvent::TimePaused { system_date_us: 0 });
    let cmds = intent_at(&mut p, Intent::VideoSurface { attached: false }, 2 * S);
    assert_eq!(cmds, vec![Command::Suspend]);
    assert_eq!(p.model().status, Status::Paused);
    assert_eq!(p.model().timepoint.unwrap().time_us, 5 * S);
    // The released player's late events change nothing.
    event(&mut p, EngineEvent::State(EngineState::Playing));
    assert_eq!(p.model().status, Status::Paused);

    let cmds = surface(&mut p, true);
    assert!(
        matches!(cmds.as_slice(), [Command::Load { generation: 2, .. }]),
        "{cmds:?}"
    );
}

#[test]
fn a_paused_player_resumes_paused() {
    let mut p = playing(1, 0);
    intent(&mut p, Intent::PlayPause);
    event(&mut p, EngineEvent::State(EngineState::Paused));
    surface(&mut p, false);
    surface(&mut p, true);
    event(
        &mut p,
        EngineEvent::Capabilities {
            seekable: true,
            pausable: true,
        },
    );
    let cmds = event(&mut p, EngineEvent::State(EngineState::Playing));
    assert!(cmds.ends_with(&[Command::Pause]), "{cmds:?}");
}

#[test]
fn surface_changes_while_idle_or_ended_send_nothing() {
    let mut p = Player::new();
    assert!(surface(&mut p, false).is_empty());
    assert!(surface(&mut p, true).is_empty());
    let mut p = playing(1, 0);
    event(&mut p, eos(1));
    assert_eq!(p.model().status, Status::Ended);
    assert!(surface(&mut p, false).is_empty());
}

#[test]
fn next_while_suspended_plays_it_without_video() {
    let mut p = playing_at_5s(2);
    intent(&mut p, Intent::PlayPause);
    event(&mut p, EngineEvent::State(EngineState::Paused));
    event(&mut p, EngineEvent::TimePaused { system_date_us: 0 });
    surface(&mut p, false);
    let cmds = intent(&mut p, Intent::Next);
    assert_eq!(
        cmds,
        vec![Command::SetVideo { enabled: false }, load(&items(2)[1], 2)]
    );
    assert_eq!(p.model().status, Status::Opening);
    // The surface back while it opens: it starts over with video.
    let cmds = surface(&mut p, true);
    assert_eq!(
        cmds,
        vec![Command::SetVideo { enabled: true }, load_paused(1, 3)]
    );
}

#[test]
fn play_while_suspended_plays_on_without_video_where_it_stopped() {
    let mut p = playing_at_5s(1);
    intent(&mut p, Intent::PlayPause);
    event(&mut p, EngineEvent::State(EngineState::Paused));
    event(&mut p, EngineEvent::TimePaused { system_date_us: 0 });
    assert_eq!(surface(&mut p, false), vec![Command::Suspend]);
    let cmds = intent(&mut p, Intent::PlayPause);
    assert_eq!(
        cmds,
        vec![Command::SetVideo { enabled: false }, load(&items(1)[0], 2)]
    );
    assert_eq!(p.model().status, Status::Opening);
    assert_eq!(p.model().timepoint.unwrap().time_us, 5 * S);
    // Once it plays, it seeks back to where it stopped.
    event(&mut p, EngineEvent::State(EngineState::Playing));
    let cmds = event(
        &mut p,
        EngineEvent::Capabilities {
            seekable: true,
            pausable: true,
        },
    );
    assert_eq!(
        cmds,
        vec![Command::SeekTo {
            time_us: 5 * S,
            fast: false
        }]
    );
}

#[test]
fn the_video_size_follows_the_engine_and_clears_on_load() {
    let mut p = playing(2, 0);
    let size = VideoSize {
        width: 1280,
        height: 720,
    };
    event(&mut p, EngineEvent::VideoSize(Some(size)));
    assert_eq!(p.model().video_size, Some(size));
    intent(&mut p, Intent::Next);
    assert_eq!(p.model().video_size, None);
}

#[test]
fn volume_changes_within_its_range_and_unmutes() {
    let mut p = Player::new();
    assert_eq!((p.model().volume, p.model().muted), (100, false));
    assert_eq!(
        intent(&mut p, Intent::ToggleMute),
        vec![Command::SetMute { muted: true }]
    );
    assert_eq!(
        intent(&mut p, Intent::ChangeVolume { delta: 30 }),
        vec![
            Command::SetVolume {
                percent: player::MAX_VOLUME
            },
            Command::SetMute { muted: false }
        ],
        "capped, and a volume change unmutes"
    );
    assert_eq!(
        intent(&mut p, Intent::ChangeVolume { delta: -500 }),
        vec![Command::SetVolume { percent: 0 }]
    );
    assert_eq!(
        intent(&mut p, Intent::SetVolume { percent: 400 }),
        vec![Command::SetVolume {
            percent: player::MAX_VOLUME
        }]
    );
}

#[test]
fn volume_follows_libvlc_whatever_changed_it() {
    let mut p = Player::new();
    event(&mut p, EngineEvent::Volume { percent: 37 });
    event(&mut p, EngineEvent::Muted(true));
    assert_eq!((p.model().volume, p.model().muted), (37, true));
    event(&mut p, EngineEvent::Volume { percent: 200 });
    assert_eq!(p.model().volume, player::MAX_VOLUME);
}
