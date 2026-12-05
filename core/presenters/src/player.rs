use std::path::PathBuf;

use platform::{Output, Request};
use player::resume::FileStore;
use player::runtime::{self, EventSink, PlayerHandle};
use player::{
    Clock, Engine, EngineError, Intent, MediaItem, PlayerError, PlayerModel, Status, Timepoint,
    Track, VideoSize,
};

use crate::{format, labels};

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
    /// The video's display size; place it with [`fit_video`].
    pub video_size: Option<VideoSize>,
    pub error_text: Option<String>,
    pub now_playing: NowPlaying,
    pub volume: VolumeState,
}

/// The mute button and volume slider.
#[derive(Clone, Debug, PartialEq)]
pub struct VolumeState {
    /// In percent of nominal, 0 to [`player::MAX_VOLUME`].
    pub percent: u32,
    /// The slider's fill, 0 to 1 (of the maximum volume).
    pub level: f32,
    pub muted: bool,
    pub icon: VolumeIcon,
    /// The mute button's label: what pressing it does.
    pub mute_label: String,
    /// The slider's value as read out, "Volume 80%".
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VolumeIcon {
    Muted,
    Low,
    Medium,
    High,
}

/// Whether playback shows in the system's media controls (Android's media
/// notification, iOS Now Playing, Windows' media overlay), and whether the
/// app must keep running for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NowPlaying {
    /// Nothing to control: no media, or it ended or failed.
    Hidden,
    /// Opening or playing: the app keeps running, in the background too
    /// (Android: a foreground service, whose notification cannot be swiped).
    Playing,
    /// Paused: the controls stay, to play on, but the app may stop.
    Paused,
}

/// A rectangle in the shell's units (pixels or points).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Where a video of `size` shows in a `width` x `height` area: as large as
/// fits, aspect ratio kept, centered. The whole area while the size is unknown.
pub fn fit_video(size: Option<VideoSize>, width: i32, height: i32) -> VideoRect {
    let whole = VideoRect {
        x: 0,
        y: 0,
        width,
        height,
    };
    let Some(size) = size.filter(|s| s.width > 0 && s.height > 0) else {
        return whole;
    };
    if width <= 0 || height <= 0 {
        return whole;
    }
    let (vw, vh) = (size.width as i64, size.height as i64);
    let (mut w, mut h) = (width as i64, width as i64 * vh / vw);
    if h > height as i64 {
        h = height as i64;
        w = height as i64 * vw / vh;
    }
    VideoRect {
        x: ((width as i64 - w) / 2) as i32,
        y: ((height as i64 - h) / 2) as i32,
        width: w as i32,
        height: h as i32,
    }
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

/// Media a platform handed over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    /// What libvlc opens, such as `fd://12` or `file:///...`.
    pub mrl: String,
    pub title: String,
    /// A URI the shell can open again in a later run, when `mrl` does not
    /// outlive the process (an Android `content://` URI for an `fd://`).
    pub uri: Option<String>,
}

/// What a player screen can ask for.
#[derive(Clone, Debug, PartialEq)]
pub enum PlayerIntent {
    OpenFiles {
        paths: Vec<PathBuf>,
        start: usize,
    },
    /// Open media a platform handed over as MRLs, such as `fd://12`.
    OpenLocations {
        items: Vec<Location>,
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
    /// The skip buttons and keys: [`SKIP_US`] back or forward.
    Skip {
        forward: bool,
    },
    Next,
    Previous,
    SelectAudio {
        id: String,
    },
    SelectSubtitle {
        id: Option<String>,
    },
    /// In percent of nominal, 0 to [`player::MAX_VOLUME`]; unmutes.
    SetVolume {
        percent: u32,
    },
    /// The volume keys: up or down one step.
    ChangeVolume {
        up: bool,
    },
    ToggleMute,
    /// The video surface appeared or went away (mobile shells).
    VideoSurface {
        attached: bool,
    },
}

impl From<PlayerIntent> for Intent {
    fn from(intent: PlayerIntent) -> Self {
        match intent {
            PlayerIntent::OpenFiles { paths, start } => Intent::Open {
                items: paths.iter().map(MediaItem::from_path).collect(),
                start,
            },
            PlayerIntent::OpenLocations { items, start } => Intent::Open {
                items: items
                    .into_iter()
                    .map(|l| {
                        let item = MediaItem::from_mrl(l.mrl, l.title);
                        match l.uri {
                            Some(uri) => item.with_uri(uri),
                            None => item,
                        }
                    })
                    .collect(),
                start,
            },
            PlayerIntent::PlayPause => Intent::PlayPause,
            PlayerIntent::SeekTo { time_us } => Intent::SeekTo { time_us },
            PlayerIntent::SeekBy { delta_us } => Intent::SeekBy { delta_us },
            PlayerIntent::Skip { forward } => Intent::SeekBy {
                delta_us: if forward { SKIP_US } else { -SKIP_US },
            },
            PlayerIntent::Next => Intent::Next,
            PlayerIntent::Previous => Intent::Previous,
            PlayerIntent::SelectAudio { id } => Intent::SelectAudio { id },
            PlayerIntent::SelectSubtitle { id } => Intent::SelectSubtitle { id },
            PlayerIntent::SetVolume { percent } => Intent::SetVolume { percent },
            PlayerIntent::ChangeVolume { up } => Intent::ChangeVolume {
                delta: if up {
                    player::VOLUME_STEP
                } else {
                    -player::VOLUME_STEP
                },
            },
            PlayerIntent::ToggleMute => Intent::ToggleMute,
            PlayerIntent::VideoSurface { attached } => Intent::VideoSurface { attached },
        }
    }
}

/// How far the skip buttons and keys seek (the "10" on their icon,
/// [`crate::labels::SKIP_SECONDS`]).
pub const SKIP_US: i64 = 10_000_000;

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
        video_size: model.video_size,
        error_text: model.error.as_ref().map(|e| match e {
            PlayerError::Playback { title } => format::cannot_play(title),
        }),
        volume: volume(model),
        now_playing: match model.status {
            Status::Opening | Status::Playing => NowPlaying::Playing,
            Status::Paused => NowPlaying::Paused,
            Status::Idle | Status::Ended | Status::Error => NowPlaying::Hidden,
        },
    }
}

/// The volume a slider fill of `level` (0 to 1) stands for, in percent:
/// the inverse of [`VolumeState::level`], for a volume slider's drag.
pub fn volume_percent(level: f32) -> u32 {
    (level.clamp(0.0, 1.0) * player::MAX_VOLUME as f32).round() as u32
}

fn volume(model: &PlayerModel) -> VolumeState {
    let percent = model.volume;
    VolumeState {
        percent,
        level: percent as f32 / player::MAX_VOLUME as f32,
        muted: model.muted,
        icon: match percent {
            _ if model.muted => VolumeIcon::Muted,
            0 => VolumeIcon::Muted,
            1..=33 => VolumeIcon::Low,
            34..=66 => VolumeIcon::Medium,
            _ => VolumeIcon::High,
        },
        mute_label: if model.muted {
            labels::UNMUTE
        } else {
            labels::MUTE
        }
        .to_owned(),
        label: labels::volume(percent),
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

/// The player screen's entry point: forwards intents, publishes screen states
/// and platform requests.
pub struct PlayerPresenter {
    handle: PlayerHandle,
    store: Option<FileStore>,
}

impl PlayerPresenter {
    /// Start the player thread. `on_state` runs on it after every change, and
    /// `on_request` for each platform request, to answer with
    /// [`resolve`](Self::resolve). With a `store`, the queue and position are
    /// saved to it for [`restore`](Self::restore) in a later run.
    pub fn start<E, F, C, S, R>(
        make_engine: F,
        clock: C,
        store: Option<FileStore>,
        mut on_state: S,
        on_request: R,
    ) -> Result<Self, EngineError>
    where
        E: Engine,
        F: FnOnce(EventSink) -> Result<E, EngineError> + Send + 'static,
        C: Clock + Send + 'static,
        S: FnMut(PlayerScreenState) + Send + 'static,
        R: FnMut(Request) + Send + 'static,
    {
        let mut last: Option<PlayerScreenState> = None;
        let handle = runtime::spawn(
            make_engine,
            clock,
            store.clone().map(|s| Box::new(s) as _),
            move |model| {
                let state = present(model);
                if last.as_ref() != Some(&state) {
                    last = Some(state.clone());
                    on_state(state);
                }
            },
            on_request,
        )?;
        Ok(PlayerPresenter { handle, store })
    }

    /// Bring back the session the store holds, paused where it was. Mobile
    /// shells call it after reporting their video surface, so the restored
    /// media waits for it.
    pub fn restore(&self) {
        if let Some(snapshot) = self.store.as_ref().and_then(FileStore::load) {
            self.handle.send(Intent::Restore(snapshot));
        }
    }

    /// Answer a platform request.
    pub fn resolve(&self, id: u64, output: Output) {
        self.handle.resolve(id, output);
    }

    pub fn send(&self, intent: PlayerIntent) {
        self.handle.send(intent.into());
    }
}
