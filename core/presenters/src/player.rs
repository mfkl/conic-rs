use std::path::PathBuf;

use player::runtime::{self, EventSink, PlayerHandle};
use player::{
    Clock, Engine, EngineError, Intent, MediaItem, PlayerError, PlayerModel, Status, Timepoint,
    Track,
};

use crate::format;

/// What a player screen shows. Shells render it as is.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerScreenState {
    pub title: String,
    pub status: PlaybackStatus,
    pub play_pause: PlayPause,
    /// Animate the seek bar and time label from this, with the core clock.
    pub timepoint: Option<Timepoint>,
    pub length_text: String,
    pub can_seek: bool,
    /// "2 / 5", or empty.
    pub queue_text: String,
    pub can_previous: bool,
    pub can_next: bool,
    pub audio_tracks: Vec<TrackOption>,
    /// Starts with an "Off" option when there are subtitles.
    pub subtitle_tracks: Vec<TrackOption>,
    pub error_text: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackStatus {
    Idle,
    Loading,
    Playing,
    Paused,
    Ended,
    Error,
}

/// The play/pause button: what it does if pressed, and its label (also the
/// accessible name).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayPause {
    pub shows_pause: bool,
    pub label: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackOption {
    /// `None` is the "Off" option.
    pub id: Option<String>,
    pub label: String,
    pub selected: bool,
}

/// What a player screen can ask for.
#[derive(Clone, Debug, PartialEq)]
pub enum PlayerIntent {
    OpenFiles {
        paths: Vec<PathBuf>,
        start: usize,
    },
    PlayPause,
    /// A committed seek, such as the end of a seek bar drag.
    SeekTo {
        time_us: i64,
    },
    SeekBy {
        delta_us: i64,
    },
    Next,
    Previous,
    SelectAudio {
        id: String,
    },
    SelectSubtitle {
        id: Option<String>,
    },
}

impl From<PlayerIntent> for Intent {
    fn from(intent: PlayerIntent) -> Self {
        match intent {
            PlayerIntent::OpenFiles { paths, start } => Intent::Open {
                items: paths.iter().map(MediaItem::from_path).collect(),
                start,
            },
            PlayerIntent::PlayPause => Intent::PlayPause,
            PlayerIntent::SeekTo { time_us } => Intent::SeekTo { time_us },
            PlayerIntent::SeekBy { delta_us } => Intent::SeekBy { delta_us },
            PlayerIntent::Next => Intent::Next,
            PlayerIntent::Previous => Intent::Previous,
            PlayerIntent::SelectAudio { id } => Intent::SelectAudio { id },
            PlayerIntent::SelectSubtitle { id } => Intent::SelectSubtitle { id },
        }
    }
}

/// Build the screen state for a player model.
pub fn present(model: &PlayerModel) -> PlayerScreenState {
    let status = match model.status {
        Status::Idle => PlaybackStatus::Idle,
        Status::Opening => PlaybackStatus::Loading,
        Status::Playing => PlaybackStatus::Playing,
        Status::Paused => PlaybackStatus::Paused,
        Status::Ended => PlaybackStatus::Ended,
        Status::Error => PlaybackStatus::Error,
    };
    let shows_pause = matches!(model.status, Status::Playing | Status::Opening);
    let play_pause = PlayPause {
        shows_pause,
        label: if shows_pause {
            format::PAUSE
        } else {
            format::PLAY
        }
        .to_owned(),
        enabled: match model.status {
            Status::Playing => model.pausable,
            Status::Paused | Status::Ended | Status::Error => true,
            Status::Idle | Status::Opening => false,
        },
    };

    let audio_tracks = options(&model.audio_tracks);
    let mut subtitle_tracks = Vec::new();
    if !model.subtitle_tracks.is_empty() {
        subtitle_tracks.push(TrackOption {
            id: None,
            label: format::SUBTITLES_OFF.to_owned(),
            selected: !model.subtitle_tracks.iter().any(|t| t.selected),
        });
        subtitle_tracks.extend(options(&model.subtitle_tracks));
    }

    PlayerScreenState {
        title: model
            .current()
            .map(|item| item.title.clone())
            .unwrap_or_default(),
        status,
        play_pause,
        timepoint: model.timepoint,
        length_text: format::format_length(model.length_us()),
        can_seek: model.seekable && matches!(model.status, Status::Playing | Status::Paused),
        queue_text: model
            .index
            .map(|i| format::format_queue_position(i, model.queue.len()))
            .unwrap_or_default(),
        can_previous: model.has_previous(),
        can_next: model.has_next(),
        audio_tracks,
        subtitle_tracks,
        error_text: model.error.as_ref().map(|e| match e {
            PlayerError::Playback { title } => format::cannot_play(title),
        }),
    }
}

fn options(tracks: &[Track]) -> Vec<TrackOption> {
    tracks
        .iter()
        .enumerate()
        .map(|(i, t)| TrackOption {
            id: Some(t.id.clone()),
            label: format::track_label(t, i),
            selected: t.selected,
        })
        .collect()
}

/// The player screen's entry point: forwards intents, publishes screen states.
pub struct PlayerPresenter {
    handle: PlayerHandle,
}

impl PlayerPresenter {
    /// Start the player thread. `on_state` runs on it after every change.
    pub fn start<E, F, C, S>(make_engine: F, clock: C, mut on_state: S) -> Result<Self, EngineError>
    where
        E: Engine,
        F: FnOnce(EventSink) -> Result<E, EngineError> + Send + 'static,
        C: Clock + Send + 'static,
        S: FnMut(PlayerScreenState) + Send + 'static,
    {
        let mut last: Option<PlayerScreenState> = None;
        let handle = runtime::spawn(make_engine, clock, move |model| {
            let state = present(model);
            if last.as_ref() != Some(&state) {
                last = Some(state.clone());
                on_state(state);
            }
        })?;
        Ok(PlayerPresenter { handle })
    }

    pub fn send(&self, intent: PlayerIntent) {
        self.handle.send(intent.into());
    }
}
