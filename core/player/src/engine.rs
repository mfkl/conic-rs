use std::fmt;

use crate::{MediaItem, Timepoint, Track, TrackKind, VideoSize};

/// What the player asks the engine to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Replace the current media and start it. Events about this media carry
    /// `generation`, so late events about an older media can be told apart.
    Load {
        item: MediaItem,
        generation: u64,
    },
    /// Load as [`Command::Load`] does, but stay paused on the first frame
    /// (the engine then reports [`EngineState::Paused`]). For a media
    /// reopened to swap its video in or out, which then seeks back.
    LoadPaused {
        item: MediaItem,
        generation: u64,
    },
    Pause,
    Resume,
    SeekTo {
        time_us: i64,
        fast: bool,
    },
    SelectTrack {
        kind: TrackKind,
        id: String,
    },
    UnselectTracks {
        kind: TrackKind,
    },
    /// Read the track lists and answer with [`EngineEvent::Tracks`] and
    /// [`EngineEvent::VideoSize`].
    RefreshTracks,
    /// Stop and let go of every video resource: the video surface went away
    /// (Android). A later Load starts over.
    Suspend,
    /// Whether the loads that follow open video. Off while the video
    /// surface is gone and playback goes on (Android background playback).
    /// libvlc 4 keeps a video output across track changes, so video only
    /// comes and goes with a reload.
    SetVideo {
        enabled: bool,
    },
    /// In percent of nominal (100 is 0 dB).
    SetVolume {
        percent: u32,
    },
    SetMute {
        muted: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineState {
    Idle,
    Opening,
    Playing,
    Paused,
    Stopping,
    Stopped,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    EndOfStream,
    Error,
    User,
}

/// What the engine reports, from whatever thread libvlc calls it on.
#[derive(Clone, Debug, PartialEq)]
pub enum EngineEvent {
    State(EngineState),
    /// The media is stopping. `generation` is that of the [`Command::Load`]
    /// that started it, when the engine can tell.
    MediaStopping {
        generation: Option<u64>,
        reason: StopReason,
    },
    LengthChanged {
        length_us: i64,
    },
    Capabilities {
        seekable: bool,
        pausable: bool,
    },
    Time(Timepoint),
    /// The clock stopped (pause or stop) at this date.
    TimePaused {
        system_date_us: i64,
    },
    /// A seek started, towards this point.
    SeekStarted(Timepoint),
    /// Tracks were added, removed or (un)selected.
    TracksDirty,
    Tracks {
        audio: Vec<Track>,
        subtitle: Vec<Track>,
    },
    /// The selected video track's display size, if any.
    VideoSize(Option<VideoSize>),
    /// The volume changed, in percent of nominal.
    Volume {
        percent: u32,
    },
    Muted(bool),
}

/// Runs [`Command`]s. Events go back through the sink it was created with.
pub trait Engine {
    fn execute(&mut self, command: Command);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineError(pub String);

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for EngineError {}
