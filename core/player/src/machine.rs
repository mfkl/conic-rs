use platform::{Effect, Output, Request};

use crate::resume::{Snapshot, Source};
use crate::{
    Command, EngineEvent, EngineState, MediaItem, StopReason, Timepoint, Track, TrackKind,
    VideoSize,
};

/// What shells ask the player for. Values are committed ones: a seek bar
/// sends `SeekTo` when the drag ends, not while it moves.
#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    /// Replace the queue and play `items[start]`.
    Open {
        items: Vec<MediaItem>,
        start: usize,
    },
    PlayPause,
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
    /// `None` turns subtitles off.
    SelectSubtitle {
        id: Option<String>,
    },
    /// The shell's video surface appeared or went away (Android). Losing it
    /// suspends playback; getting it back resumes where it was. Shells that
    /// never send it (a desktop window lives as long as the player) play
    /// without waiting for one.
    VideoSurface {
        attached: bool,
    },
    /// Set the volume, in percent of nominal (0 to [`MAX_VOLUME`]). A change
    /// of volume unmutes.
    SetVolume {
        percent: u32,
    },
    /// Raise or lower the volume by `delta` percent, within its range.
    ChangeVolume {
        delta: i32,
    },
    ToggleMute,
    /// Bring back a session saved in an earlier run, paused where it was.
    /// Ignored once something was opened. Documents are opened again through
    /// the shell first ([`Effect::OpenDocument`]); the session is restored
    /// without those that fail, unless the current one does.
    Restore(Snapshot),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Intent(Intent),
    Engine(EngineEvent),
    /// A shell's answer to a [`Request`] from [`Player::take_requests`].
    Platform {
        id: u64,
        output: Output,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Nothing queued.
    Idle,
    Opening,
    Playing,
    Paused,
    /// The last item of the queue played to its end.
    Ended,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayerError {
    /// The current item could not be opened or stopped on an error.
    Playback { title: String },
}

/// The loudest volume a shell offers, in percent: VLC's default maximum.
pub const MAX_VOLUME: u32 = 125;
/// One step of the volume keys, in percent.
pub const VOLUME_STEP: i32 = 5;

/// Everything presenters need to build a screen state.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerModel {
    pub queue: Vec<MediaItem>,
    pub index: Option<usize>,
    pub status: Status,
    pub timepoint: Option<Timepoint>,
    pub seekable: bool,
    pub pausable: bool,
    pub audio_tracks: Vec<Track>,
    pub subtitle_tracks: Vec<Track>,
    pub video_size: Option<VideoSize>,
    pub error: Option<PlayerError>,
    /// In percent of nominal, 0 to [`MAX_VOLUME`]. The player's, kept
    /// across media.
    pub volume: u32,
    pub muted: bool,
}

impl PlayerModel {
    fn new() -> Self {
        PlayerModel {
            queue: Vec::new(),
            index: None,
            status: Status::Idle,
            timepoint: None,
            seekable: false,
            pausable: false,
            audio_tracks: Vec::new(),
            subtitle_tracks: Vec::new(),
            video_size: None,
            error: None,
            volume: 100,
            muted: false,
        }
    }

    pub fn current(&self) -> Option<&MediaItem> {
        self.index.and_then(|i| self.queue.get(i))
    }

    pub fn length_us(&self) -> Option<i64> {
        self.timepoint.map(|t| t.length_us).filter(|&l| l > 0)
    }

    pub fn has_previous(&self) -> bool {
        self.index.is_some_and(|i| i > 0)
    }

    pub fn has_next(&self) -> bool {
        self.index.is_some_and(|i| i + 1 < self.queue.len())
    }
}

/// The queue and playback state machine. See the crate docs.
pub struct Player {
    model: PlayerModel,
    generation: u64,
    /// A seek asked for before the media could seek, applied once it can.
    pending_seek_us: Option<i64>,
    /// `None` until the shell reports a video surface, then whether it has one.
    surface: Option<bool>,
    /// A load held back until the video surface exists.
    load_waits_for_surface: bool,
    /// Where to resume once the surface is back.
    resume: Option<Resume>,
    /// The surface went away while playing: playback goes on with video off
    /// (background playback), and loads go ahead without video.
    video_off: bool,
    /// A media reopened paused to swap its video, and where it goes on.
    swap: Option<Swap>,
    /// After a swap's seek: time reports from before it (the reopened
    /// media's start, sent from another libvlc thread) may still come.
    settling: Option<Settling>,
    /// Pause as soon as the resumed media plays.
    pause_on_play: bool,
    /// A restore waiting for documents to open.
    restoring: Option<Restoring>,
    requests: Vec<Request>,
    next_request_id: u64,
}

#[derive(Debug)]
struct Restoring {
    index: usize,
    time_us: i64,
    /// The queue to restore; `None` where a document is not open (yet).
    items: Vec<Option<MediaItem>>,
    /// Documents still unanswered for.
    waiting: Vec<WaitingDocument>,
}

#[derive(Debug)]
struct WaitingDocument {
    request_id: u64,
    /// Where it goes in `Restoring::items`.
    index: usize,
    uri: String,
    title: String,
}

#[derive(Clone, Copy, Debug)]
struct Swap {
    time_us: i64,
    play: bool,
}

#[derive(Clone, Copy, Debug)]
struct Settling {
    target_us: i64,
    /// Reports ignored so far; a seek that did not happen shows after a few.
    ignored: u8,
}

/// How far short of a swap's seek target a time report is taken as stale.
const SETTLE_MARGIN_US: i64 = 1_000_000;
const SETTLE_MAX_IGNORED: u8 = 3;

#[derive(Clone, Copy, Debug)]
struct Resume {
    time_us: i64,
    paused: bool,
}

impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}

impl Player {
    pub fn new() -> Self {
        Player {
            model: PlayerModel::new(),
            generation: 0,
            pending_seek_us: None,
            surface: None,
            load_waits_for_surface: false,
            resume: None,
            video_off: false,
            swap: None,
            settling: None,
            pause_on_play: false,
            restoring: None,
            requests: Vec::new(),
            next_request_id: 1,
        }
    }

    pub fn model(&self) -> &PlayerModel {
        &self.model
    }

    /// The platform requests made since the last call, for the shell.
    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    /// Apply one message at `now_us` (player clock) and return what the
    /// engine must do.
    pub fn update(&mut self, msg: Msg, now_us: i64) -> Vec<Command> {
        match msg {
            Msg::Intent(intent) => self.on_intent(intent, now_us),
            Msg::Engine(event) => self.on_engine(event),
            Msg::Platform { id, output } => self.on_platform(id, output),
        }
    }

    fn on_intent(&mut self, intent: Intent, now_us: i64) -> Vec<Command> {
        match intent {
            Intent::Open { items, start } => {
                if items.is_empty() {
                    return Vec::new();
                }
                let start = start.min(items.len() - 1);
                self.restoring = None;
                self.model.queue = items;
                self.load(start)
            }
            Intent::PlayPause => match self.model.status {
                Status::Playing if self.model.pausable => vec![Command::Pause],
                Status::Paused if self.load_waits_for_surface => self.resume_in_background(),
                Status::Paused => vec![Command::Resume],
                Status::Ended | Status::Error => match self.model.index {
                    Some(i) => self.load_in_background(i),
                    None => Vec::new(),
                },
                _ => Vec::new(),
            },
            Intent::SeekTo { time_us } => self.seek(time_us, now_us),
            Intent::SeekBy { delta_us } => match self.model.timepoint {
                Some(tp) => self.seek(tp.time_at(now_us) + delta_us, now_us),
                None => Vec::new(),
            },
            Intent::Next => match self.model.index {
                Some(i) if i + 1 < self.model.queue.len() => self.load_in_background(i + 1),
                _ => Vec::new(),
            },
            Intent::Previous => match self.model.index {
                Some(i) if i > 0 => self.load_in_background(i - 1),
                _ => Vec::new(),
            },
            Intent::SetVolume { percent } => self.set_volume(percent),
            Intent::ChangeVolume { delta } => {
                let percent = (self.model.volume as i64 + delta as i64).clamp(0, MAX_VOLUME as i64);
                self.set_volume(percent as u32)
            }
            Intent::ToggleMute => {
                self.model.muted = !self.model.muted;
                vec![Command::SetMute {
                    muted: self.model.muted,
                }]
            }
            Intent::SelectAudio { id } => {
                if self.model.audio_tracks.iter().any(|t| t.id == id) {
                    vec![Command::SelectTrack {
                        kind: TrackKind::Audio,
                        id,
                    }]
                } else {
                    Vec::new()
                }
            }
            Intent::SelectSubtitle { id: Some(id) } => {
                if self.model.subtitle_tracks.iter().any(|t| t.id == id) {
                    vec![Command::SelectTrack {
                        kind: TrackKind::Subtitle,
                        id,
                    }]
                } else {
                    Vec::new()
                }
            }
            Intent::SelectSubtitle { id: None } => {
                vec![Command::UnselectTracks {
                    kind: TrackKind::Subtitle,
                }]
            }
            Intent::VideoSurface { attached } => self.video_surface(attached, now_us),
            Intent::Restore(snapshot) => self.start_restore(snapshot),
        }
    }

    fn start_restore(&mut self, snapshot: Snapshot) -> Vec<Command> {
        if self.model.index.is_some() || snapshot.index >= snapshot.items.len() {
            return Vec::new();
        }
        let mut restoring = Restoring {
            index: snapshot.index,
            time_us: snapshot.time_us.max(0),
            items: Vec::new(),
            waiting: Vec::new(),
        };
        for (i, saved) in snapshot.items.into_iter().enumerate() {
            let item = match saved.source {
                Source::Path(path) => Some(MediaItem {
                    title: saved.title,
                    ..MediaItem::from_path(path)
                }),
                Source::Mrl(mrl) => Some(MediaItem::from_mrl(mrl, saved.title)),
                Source::Document(uri) => {
                    let id = self.next_request_id;
                    self.next_request_id += 1;
                    self.requests.push(Request {
                        id,
                        effect: Effect::OpenDocument { uri: uri.clone() },
                    });
                    restoring.waiting.push(WaitingDocument {
                        request_id: id,
                        index: i,
                        uri,
                        title: saved.title,
                    });
                    None
                }
            };
            restoring.items.push(item);
        }
        self.finish_restore(restoring)
    }

    fn on_platform(&mut self, id: u64, output: Output) -> Vec<Command> {
        let Some(mut restoring) = self.restoring.take() else {
            return Vec::new();
        };
        if let Some(pos) = restoring.waiting.iter().position(|w| w.request_id == id) {
            let doc = restoring.waiting.remove(pos);
            if let Output::Opened { mrl } = output {
                restoring.items[doc.index] =
                    Some(MediaItem::from_mrl(mrl, doc.title).with_uri(doc.uri));
            }
        }
        self.finish_restore(restoring)
    }

    /// Restore once every document was answered for.
    fn finish_restore(&mut self, restoring: Restoring) -> Vec<Command> {
        if !restoring.waiting.is_empty() {
            self.restoring = Some(restoring);
            return Vec::new();
        }
        if restoring.items[restoring.index].is_none() {
            return Vec::new();
        }
        let index = restoring.items[..restoring.index]
            .iter()
            .filter(|i| i.is_some())
            .count();
        self.model.queue = restoring.items.into_iter().flatten().collect();
        let commands = self.load(index);
        let time_us = restoring.time_us;
        if self.load_waits_for_surface {
            self.resume = Some(Resume {
                time_us,
                paused: true,
            });
            self.model.status = Status::Paused;
        } else {
            self.pending_seek_us = (time_us > 0).then_some(time_us);
            self.pause_on_play = true;
        }
        self.model.timepoint = Some(Timepoint::paused(time_us, 0));
        commands
    }

    fn video_surface(&mut self, attached: bool, now_us: i64) -> Vec<Command> {
        self.surface = Some(attached);
        if attached && self.video_off {
            return self.video_back(now_us);
        }
        if attached {
            if !self.load_waits_for_surface {
                return Vec::new();
            }
            self.load_waits_for_surface = false;
            let Some(item) = self.model.current().cloned() else {
                return Vec::new();
            };
            if let Some(resume) = self.resume.take() {
                self.pending_seek_us = (resume.time_us > 0).then_some(resume.time_us);
                self.pause_on_play = resume.paused;
            }
            self.generation += 1;
            self.model.status = Status::Opening;
            return vec![Command::Load {
                item,
                generation: self.generation,
            }];
        }
        if self.video_off {
            return Vec::new();
        }
        let m = &mut self.model;
        if m.status == Status::Playing && !self.load_waits_for_surface {
            // Background playback: the media reopens without video where it
            // is, which lets go of the surface, and plays on.
            self.video_off = true;
            let time_us = m.timepoint.map(|t| t.time_at(now_us)).unwrap_or(0);
            return self.swap_video(false, time_us, false);
        }
        let active = matches!(m.status, Status::Opening | Status::Paused);
        if !active || self.load_waits_for_surface {
            return Vec::new();
        }
        let time_us = match (m.status, self.pending_seek_us) {
            (Status::Opening, Some(seek)) => seek,
            _ => m.timepoint.map(|t| t.time_at(now_us)).unwrap_or(0),
        };
        self.resume = Some(Resume {
            time_us,
            paused: m.status == Status::Paused,
        });
        self.load_waits_for_surface = true;
        self.pause_on_play = false;
        m.status = Status::Paused;
        if let Some(tp) = &mut m.timepoint {
            *tp = Timepoint::paused(time_us, tp.length_us);
        }
        vec![Command::Suspend]
    }

    /// The surface is back after background playback: the media reopens
    /// with video where it is, paused if it was (so the frame shows). One
    /// that was still opening starts over with video.
    fn video_back(&mut self, now_us: i64) -> Vec<Command> {
        self.video_off = false;
        let m = &self.model;
        let (time_us, paused) = match m.status {
            Status::Playing | Status::Paused => (
                m.timepoint.map(|t| t.time_at(now_us)).unwrap_or(0),
                m.status == Status::Paused,
            ),
            Status::Opening => (self.pending_seek_us.take().unwrap_or(0), false),
            _ => return vec![Command::SetVideo { enabled: true }],
        };
        self.swap_video(true, time_us, paused)
    }

    /// Reopen the current media with video on or off. It opens paused on
    /// its first frame, then seeks to `time_us` and plays on unless
    /// `paused` (see `on_engine`). The status stays: to the user, playback
    /// just goes on.
    fn swap_video(&mut self, video: bool, time_us: i64, paused: bool) -> Vec<Command> {
        let set = Command::SetVideo { enabled: video };
        let Some(item) = self.model.current().cloned() else {
            return vec![set];
        };
        self.generation += 1;
        self.swap = Some(Swap {
            time_us,
            play: !paused,
        });
        self.settling = None;
        // The clock stops where it was while the media reopens.
        if let Some(tp) = &mut self.model.timepoint {
            *tp = Timepoint::paused(time_us, tp.length_us);
        }
        vec![
            set,
            Command::LoadPaused {
                item,
                generation: self.generation,
            },
        ]
    }

    fn on_engine(&mut self, event: EngineEvent) -> Vec<Command> {
        if self.load_waits_for_surface {
            // Suspended: whatever the released player still reports is stale.
            return Vec::new();
        }
        if self.swap.is_some() {
            return self.on_swap_event(event);
        }
        if let (Some(settling), EngineEvent::Time(tp)) = (&mut self.settling, &event) {
            if tp.time_us + SETTLE_MARGIN_US < settling.target_us
                && settling.ignored < SETTLE_MAX_IGNORED
            {
                settling.ignored += 1;
                return Vec::new();
            }
            self.settling = None;
        }
        let m = &mut self.model;
        let active = matches!(m.status, Status::Opening | Status::Playing | Status::Paused);
        match event {
            EngineEvent::State(EngineState::Playing) if active => {
                // A frozen timepoint restarts with libvlc's next time update.
                m.status = Status::Playing;
                let mut commands = self.flush_pending_seek();
                if std::mem::take(&mut self.pause_on_play) {
                    commands.push(Command::Pause);
                }
                return commands;
            }
            EngineEvent::State(EngineState::Paused) if active => m.status = Status::Paused,
            EngineEvent::State(EngineState::Error) if active => self.fail(),
            // Stops are handled from MediaStopping, which says why.
            EngineEvent::State(_) => {}
            EngineEvent::MediaStopping { generation, reason } => {
                if generation.is_some_and(|g| g != self.generation) || !active {
                    return Vec::new();
                }
                match reason {
                    StopReason::EndOfStream => return self.advance(),
                    StopReason::Error => self.fail(),
                    StopReason::User => {}
                }
            }
            EngineEvent::LengthChanged { length_us } if active => {
                let tp = m.timepoint.get_or_insert(Timepoint::paused(0, 0));
                tp.length_us = length_us.max(0);
            }
            EngineEvent::LengthChanged { .. } => {}
            EngineEvent::Capabilities { seekable, pausable } => {
                m.seekable = seekable;
                m.pausable = pausable;
                if matches!(m.status, Status::Playing | Status::Paused) {
                    return self.flush_pending_seek();
                }
            }
            EngineEvent::Time(tp) if active => m.timepoint = Some(tp),
            EngineEvent::Time(_) => {}
            EngineEvent::TimePaused { system_date_us } => {
                if let Some(tp) = &mut m.timepoint {
                    *tp = tp.frozen_at(system_date_us);
                }
            }
            EngineEvent::SeekStarted(tp) if active => m.timepoint = Some(tp),
            EngineEvent::SeekStarted(_) => {}
            EngineEvent::TracksDirty if active => return vec![Command::RefreshTracks],
            EngineEvent::TracksDirty => {}
            EngineEvent::Tracks { audio, subtitle } if active => {
                m.audio_tracks = audio;
                m.subtitle_tracks = subtitle;
            }
            EngineEvent::Tracks { .. } => {}
            EngineEvent::VideoSize(size) if active => m.video_size = size,
            EngineEvent::VideoSize(_) => {}
            // libvlc's, whatever changed it (also the system's mixer).
            EngineEvent::Volume { percent } => m.volume = percent.min(MAX_VOLUME),
            EngineEvent::Muted(muted) => m.muted = muted,
        }
        Vec::new()
    }

    /// While a media reopens to swap its video: it paused on its first frame
    /// once it reports Paused (the media it replaces never does), so it
    /// seeks back and goes on. Until then its states and times, and the old
    /// media's, would only make the screen flicker.
    fn on_swap_event(&mut self, event: EngineEvent) -> Vec<Command> {
        match event {
            EngineEvent::State(EngineState::Paused) => {
                let swap = self.swap.take().expect("swapping");
                let mut commands = Vec::new();
                if swap.time_us > 0 {
                    commands.push(Command::SeekTo {
                        time_us: swap.time_us,
                        fast: false,
                    });
                    self.settling = Some(Settling {
                        target_us: swap.time_us,
                        ignored: 0,
                    });
                }
                if swap.play {
                    commands.push(Command::Resume);
                }
                commands
            }
            EngineEvent::State(EngineState::Error)
            | EngineEvent::MediaStopping {
                reason: StopReason::Error,
                ..
            } if self.generation_matches(&event) => {
                self.swap = None;
                self.on_engine(event)
            }
            EngineEvent::State(_)
            | EngineEvent::MediaStopping { .. }
            | EngineEvent::Time(_)
            | EngineEvent::TimePaused { .. }
            | EngineEvent::SeekStarted(_) => Vec::new(),
            // Tracks, capabilities and the rest describe the same media.
            other => {
                let swap = self.swap.take();
                let commands = self.on_engine(other);
                self.swap = swap;
                commands
            }
        }
    }

    /// Whether a stop is about the current media (states always are).
    fn generation_matches(&self, event: &EngineEvent) -> bool {
        match event {
            EngineEvent::MediaStopping { generation, .. } => {
                generation.is_none_or(|g| g == self.generation)
            }
            _ => true,
        }
    }

    fn load(&mut self, index: usize) -> Vec<Command> {
        self.generation += 1;
        self.swap = None;
        self.settling = None;
        let item = self.model.queue[index].clone();
        let m = &mut self.model;
        m.index = Some(index);
        m.status = Status::Opening;
        m.timepoint = None;
        m.seekable = false;
        m.pausable = false;
        m.audio_tracks.clear();
        m.subtitle_tracks.clear();
        m.video_size = None;
        m.error = None;
        self.pending_seek_us = None;
        self.resume = None;
        self.pause_on_play = false;
        if self.surface == Some(false) && !self.video_off {
            self.load_waits_for_surface = true;
            return Vec::new();
        }
        self.load_waits_for_surface = false;
        vec![Command::Load {
            item,
            generation: self.generation,
        }]
    }

    fn set_volume(&mut self, percent: u32) -> Vec<Command> {
        let m = &mut self.model;
        m.volume = percent.min(MAX_VOLUME);
        let mut commands = vec![Command::SetVolume { percent: m.volume }];
        if m.muted {
            m.muted = false;
            commands.push(Command::SetMute { muted: false });
        }
        commands
    }

    /// Turn video off if the surface is gone: the user asked for playback
    /// with no screen to show it (a notification's buttons), so it plays on
    /// in the background instead of waiting for the surface.
    fn video_off_without_surface(&mut self) -> Option<Command> {
        if self.surface != Some(false) || self.video_off {
            return None;
        }
        self.video_off = true;
        Some(Command::SetVideo { enabled: false })
    }

    /// Load as the user asked: without video if there is no surface.
    fn load_in_background(&mut self, index: usize) -> Vec<Command> {
        let mut commands: Vec<Command> = self.video_off_without_surface().into_iter().collect();
        commands.extend(self.load(index));
        commands
    }

    /// Play, from a suspended media, without video where it stopped.
    fn resume_in_background(&mut self) -> Vec<Command> {
        let Some(index) = self.model.index else {
            return Vec::new();
        };
        let resume = self.resume.take();
        let timepoint = self.model.timepoint;
        let commands = self.load_in_background(index);
        self.pending_seek_us = resume.map(|r| r.time_us).filter(|t| *t > 0);
        // The clock shows where it goes on while the media opens.
        self.model.timepoint = timepoint;
        commands
    }

    fn advance(&mut self) -> Vec<Command> {
        match self.model.index {
            Some(i) if i + 1 < self.model.queue.len() => self.load(i + 1),
            _ => {
                let m = &mut self.model;
                m.status = Status::Ended;
                if let Some(tp) = &mut m.timepoint {
                    *tp = Timepoint::paused(tp.length_us.max(tp.time_us), tp.length_us);
                }
                Vec::new()
            }
        }
    }

    fn fail(&mut self) {
        let m = &mut self.model;
        m.status = Status::Error;
        m.error = m.current().map(|item| PlayerError::Playback {
            title: item.title.clone(),
        });
        if let Some(tp) = &mut m.timepoint {
            tp.system_date_us = None;
        }
    }

    fn seek(&mut self, time_us: i64, now_us: i64) -> Vec<Command> {
        self.settling = None;
        let m = &mut self.model;
        let time_us = match m.length_us() {
            Some(len) => time_us.clamp(0, len),
            None => time_us.max(0),
        };
        match m.status {
            Status::Opening => {
                self.pending_seek_us = Some(time_us);
                Vec::new()
            }
            Status::Playing | Status::Paused if m.seekable => {
                // Move the bar now: libvlc's own seek point follows shortly.
                let paused = m.status == Status::Paused;
                let tp = m.timepoint.get_or_insert(Timepoint::paused(0, 0));
                tp.time_us = time_us;
                tp.system_date_us = (!paused).then_some(now_us);
                vec![Command::SeekTo {
                    time_us,
                    fast: false,
                }]
            }
            Status::Playing | Status::Paused => {
                self.pending_seek_us = Some(time_us);
                Vec::new()
            }
            Status::Idle | Status::Ended | Status::Error => Vec::new(),
        }
    }

    fn flush_pending_seek(&mut self) -> Vec<Command> {
        if !self.model.seekable {
            return Vec::new();
        }
        match self.pending_seek_us.take() {
            Some(time_us) => vec![Command::SeekTo {
                time_us,
                fast: false,
            }],
            None => Vec::new(),
        }
    }
}
