//! What the Kotlin and Swift shells call. The only crate with binding
//! attributes: the records here mirror the presenters' types, so the rest of
//! the core stays plain Rust.
//!
//! Video never crosses the bindings. On Android the shell hands its
//! `Surface` to [`android`]'s one JNI entry point, then tells the session
//! with [`PlayerSession::surface_attached`].

use std::sync::{Arc, Mutex};

use player::resume::FileStore;
use player::vlc::{VideoOutput, VlcClock, VlcEngine, VlcOptions};
use player::{Clock, EngineError};
use presenters::{PlayerIntent, PlayerPresenter, PlayerScreenState};

#[cfg(target_os = "android")]
pub mod android;

uniffi::setup_scaffolding!();

#[derive(Debug, uniffi::Error)]
#[uniffi(flat_error)]
pub enum CoreError {
    Engine(String),
}

impl std::fmt::Display for CoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CoreError::Engine(e) => write!(f, "libvlc: {e}"),
        }
    }
}

impl From<EngineError> for CoreError {
    fn from(e: EngineError) -> Self {
        CoreError::Engine(e.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PlaybackStatus {
    Idle,
    Loading,
    Playing,
    Paused,
    Ended,
    Error,
}

/// See `presenters::NowPlaying`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum NowPlaying {
    Hidden,
    Playing,
    Paused,
}

/// The player controls' names (`presenters::labels`), beside the screen's
/// own changing labels.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PlayerLabels {
    pub back: String,
    pub back_10: String,
    pub forward_10: String,
    pub previous: String,
    pub next: String,
    pub seek: String,
    pub skip_seconds: String,
    pub tracks: String,
    pub audio: String,
    pub subtitles: String,
    pub full_screen: String,
    pub exit_full_screen: String,
    pub more: String,
    pub open: String,
    /// The notification channel's name.
    pub playback: String,
}

#[uniffi::export]
pub fn player_labels() -> PlayerLabels {
    use presenters::labels as l;
    PlayerLabels {
        back: l::BACK.to_owned(),
        back_10: l::BACK_10.to_owned(),
        forward_10: l::FORWARD_10.to_owned(),
        previous: l::PREVIOUS.to_owned(),
        next: l::NEXT.to_owned(),
        seek: l::SEEK.to_owned(),
        skip_seconds: l::SKIP_SECONDS.to_owned(),
        tracks: l::TRACKS.to_owned(),
        audio: l::AUDIO.to_owned(),
        subtitles: l::SUBTITLES.to_owned(),
        full_screen: l::FULL_SCREEN.to_owned(),
        exit_full_screen: l::EXIT_FULL_SCREEN.to_owned(),
        more: l::MORE.to_owned(),
        open: l::OPEN.to_owned(),
        playback: l::PLAYBACK.to_owned(),
    }
}

/// When the controls over the video show (`presenters::ChromeVisibility`).
/// Report activity, and ask `update` on a timer and after each screen.
#[derive(uniffi::Object)]
pub struct Chrome(Mutex<presenters::ChromeVisibility>);

impl Default for Chrome {
    fn default() -> Self {
        Chrome(Mutex::new(presenters::ChromeVisibility::new()))
    }
}

#[uniffi::export]
impl Chrome {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// A touch, pointer move or key press, at `now_us` ([`clock_now_us`]).
    pub fn activity(&self, now_us: i64) {
        self.lock().activity(now_us);
    }

    /// A tap on the video.
    pub fn toggle(&self, now_us: i64) {
        self.lock().toggle(now_us);
    }

    /// Whether the controls show at `now_us`. `interacting`: a seek drag or
    /// an open menu.
    pub fn update(
        &self,
        now_us: i64,
        status: PlaybackStatus,
        pointer_over_chrome: bool,
        interacting: bool,
    ) -> bool {
        use presenters::PlaybackStatus as P;
        let status = match status {
            PlaybackStatus::Idle => P::Idle,
            PlaybackStatus::Loading => P::Loading,
            PlaybackStatus::Playing => P::Playing,
            PlaybackStatus::Paused => P::Paused,
            PlaybackStatus::Ended => P::Ended,
            PlaybackStatus::Error => P::Error,
        };
        self.lock().update(
            now_us,
            presenters::ChromeInput {
                status,
                pointer_over_chrome,
                interacting,
            },
        )
    }
}

impl Chrome {
    fn lock(&self) -> std::sync::MutexGuard<'_, presenters::ChromeVisibility> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// See `presenters::VolumeState`.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Volume {
    pub percent: u32,
    pub level: f32,
    pub muted: bool,
    pub icon: VolumeIcon,
    pub mute_label: String,
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum VolumeIcon {
    Muted,
    Low,
    Medium,
    High,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct Timepoint {
    pub time_us: i64,
    pub length_us: i64,
    pub rate: f64,
    /// `None` while the clock is stopped (paused, buffering).
    pub system_date_us: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TrackOption {
    /// `None` is the "Off" option.
    pub id: Option<String>,
    pub label: String,
    pub selected: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct VideoSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct VideoRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// The player screen, rendered as is. See `presenters::PlayerScreenState`.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PlayerScreen {
    pub title: String,
    pub status: PlaybackStatus,
    pub shows_pause: bool,
    pub play_pause_label: String,
    pub play_pause_enabled: bool,
    pub timepoint: Option<Timepoint>,
    pub length_text: String,
    pub can_seek: bool,
    pub queue_text: String,
    pub can_previous: bool,
    pub can_next: bool,
    pub audio_tracks: Vec<TrackOption>,
    pub subtitle_tracks: Vec<TrackOption>,
    pub video_size: Option<VideoSize>,
    pub error_text: Option<String>,
    pub now_playing: NowPlaying,
    pub volume: Volume,
}

impl From<PlayerScreenState> for PlayerScreen {
    fn from(s: PlayerScreenState) -> Self {
        use presenters::PlaybackStatus as P;
        let tracks = |v: Vec<presenters::TrackOption>| {
            v.into_iter()
                .map(|t| TrackOption {
                    id: t.id,
                    label: t.label,
                    selected: t.selected,
                })
                .collect()
        };
        PlayerScreen {
            title: s.title,
            status: match s.status {
                P::Idle => PlaybackStatus::Idle,
                P::Loading => PlaybackStatus::Loading,
                P::Playing => PlaybackStatus::Playing,
                P::Paused => PlaybackStatus::Paused,
                P::Ended => PlaybackStatus::Ended,
                P::Error => PlaybackStatus::Error,
            },
            shows_pause: s.play_pause.shows_pause,
            play_pause_label: s.play_pause.label,
            play_pause_enabled: s.play_pause.enabled,
            timepoint: s.timepoint.map(Timepoint::from),
            length_text: s.length_text,
            can_seek: s.can_seek,
            queue_text: s.queue_text,
            can_previous: s.can_previous,
            can_next: s.can_next,
            audio_tracks: tracks(s.audio_tracks),
            subtitle_tracks: tracks(s.subtitle_tracks),
            video_size: s.video_size.map(|v| VideoSize {
                width: v.width,
                height: v.height,
            }),
            error_text: s.error_text,
            volume: Volume {
                percent: s.volume.percent,
                level: s.volume.level,
                muted: s.volume.muted,
                icon: match s.volume.icon {
                    presenters::VolumeIcon::Muted => VolumeIcon::Muted,
                    presenters::VolumeIcon::Low => VolumeIcon::Low,
                    presenters::VolumeIcon::Medium => VolumeIcon::Medium,
                    presenters::VolumeIcon::High => VolumeIcon::High,
                },
                mute_label: s.volume.mute_label,
                label: s.volume.label,
            },
            now_playing: match s.now_playing {
                presenters::NowPlaying::Hidden => NowPlaying::Hidden,
                presenters::NowPlaying::Playing => NowPlaying::Playing,
                presenters::NowPlaying::Paused => NowPlaying::Paused,
            },
        }
    }
}

impl From<player::Timepoint> for Timepoint {
    fn from(t: player::Timepoint) -> Self {
        Timepoint {
            time_us: t.time_us,
            length_us: t.length_us,
            rate: t.rate,
            system_date_us: t.system_date_us,
        }
    }
}

impl From<Timepoint> for player::Timepoint {
    fn from(t: Timepoint) -> Self {
        player::Timepoint {
            time_us: t.time_us,
            length_us: t.length_us,
            rate: t.rate,
            system_date_us: t.system_date_us,
        }
    }
}

/// Receives every new screen state and platform request, on the player
/// thread. Answer requests with [`PlayerSession::resolve`], from any thread;
/// do not block this one performing them.
#[uniffi::export(with_foreign)]
pub trait ScreenObserver: Send + Sync {
    fn on_screen(&self, screen: PlayerScreen);
    fn on_request(&self, request: PlatformRequest);
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Location {
    /// An MRL such as `fd://12` or `file:///...`.
    pub mrl: String,
    pub title: String,
    /// A URI to open the media again in a later run, when `mrl` does not
    /// outlive the process: the `content://` URI behind an `fd://`.
    pub uri: Option<String>,
}

/// A platform service the core asks for: perform it, then answer with
/// [`PlayerSession::resolve`] and this id.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PlatformRequest {
    pub id: u64,
    pub effect: PlatformEffect,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PlatformEffect {
    /// Open the document at `uri` (handed over in an earlier run) and answer
    /// with an MRL libvlc can open, such as `fd://12`.
    OpenDocument { uri: String },
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PlatformOutput {
    Opened { mrl: String },
    Failed,
}

impl From<platform::Request> for PlatformRequest {
    fn from(r: platform::Request) -> Self {
        PlatformRequest {
            id: r.id,
            effect: match r.effect {
                platform::Effect::OpenDocument { uri } => PlatformEffect::OpenDocument { uri },
            },
        }
    }
}

impl From<PlatformOutput> for platform::Output {
    fn from(o: PlatformOutput) -> Self {
        match o {
            PlatformOutput::Opened { mrl } => platform::Output::Opened { mrl },
            PlatformOutput::Failed => platform::Output::Failed,
        }
    }
}

/// One player: its thread, libvlc instance and video surface.
#[derive(uniffi::Object)]
pub struct PlayerSession {
    presenter: PlayerPresenter,
    #[cfg(target_os = "android")]
    surface_id: u64,
}

#[uniffi::export]
impl PlayerSession {
    /// Start a player. `libvlc_args` go to `libvlc_new`. With a
    /// `state_dir` (the app's private files folder), the queue and position
    /// are saved there and the last session comes back, paused, when a
    /// session starts.
    #[uniffi::constructor]
    pub fn new(
        observer: Arc<dyn ScreenObserver>,
        libvlc_args: Vec<String>,
        state_dir: Option<String>,
    ) -> Result<Arc<Self>, CoreError> {
        #[cfg(target_os = "android")]
        let (surface_id, surface) = android::register();
        let options = VlcOptions {
            args: libvlc_args,
            #[cfg(target_os = "android")]
            video: VideoOutput::Android(surface),
            #[cfg(not(target_os = "android"))]
            video: VideoOutput::Own,
        };
        let store =
            state_dir.map(|dir| FileStore::new(std::path::Path::new(&dir).join("session.json")));
        let requests = observer.clone();
        let presenter = PlayerPresenter::start(
            move |sink| VlcEngine::new(sink, options),
            VlcClock,
            store,
            move |state| observer.on_screen(state.into()),
            move |request| requests.on_request(request.into()),
        )?;
        // No surface until the shell's SurfaceView exists: loads wait for it.
        #[cfg(target_os = "android")]
        presenter.send(PlayerIntent::VideoSurface { attached: false });
        presenter.restore();
        Ok(Arc::new(PlayerSession {
            presenter,
            #[cfg(target_os = "android")]
            surface_id,
        }))
    }

    /// The id to pass to the JNI `attach` entry point with the `Surface`.
    pub fn surface_id(&self) -> u64 {
        #[cfg(target_os = "android")]
        return self.surface_id;
        #[cfg(not(target_os = "android"))]
        0
    }

    pub fn open_paths(&self, paths: Vec<String>, start: u32) {
        self.send(PlayerIntent::OpenFiles {
            paths: paths.into_iter().map(Into::into).collect(),
            start: start as usize,
        });
    }

    pub fn open_locations(&self, items: Vec<Location>, start: u32) {
        self.send(PlayerIntent::OpenLocations {
            items: items
                .into_iter()
                .map(|l| presenters::Location {
                    mrl: l.mrl,
                    title: l.title,
                    uri: l.uri,
                })
                .collect(),
            start: start as usize,
        });
    }

    /// Answer the platform request `id`.
    pub fn resolve(&self, id: u64, output: PlatformOutput) {
        self.presenter.resolve(id, output.into());
    }

    pub fn play_pause(&self) {
        self.send(PlayerIntent::PlayPause);
    }

    pub fn seek_to(&self, time_us: i64) {
        self.send(PlayerIntent::SeekTo { time_us });
    }

    pub fn seek_by(&self, delta_us: i64) {
        self.send(PlayerIntent::SeekBy { delta_us });
    }

    pub fn next(&self) {
        self.send(PlayerIntent::Next);
    }

    pub fn previous(&self) {
        self.send(PlayerIntent::Previous);
    }

    pub fn select_audio(&self, id: String) {
        self.send(PlayerIntent::SelectAudio { id });
    }

    pub fn select_subtitle(&self, id: Option<String>) {
        self.send(PlayerIntent::SelectSubtitle { id });
    }

    /// The skip buttons: 10 s back or forward.
    pub fn skip(&self, forward: bool) {
        self.send(PlayerIntent::Skip { forward });
    }

    /// In percent of nominal; unmutes.
    pub fn set_volume(&self, percent: u32) {
        self.send(PlayerIntent::SetVolume { percent });
    }

    /// The volume keys: one step up or down.
    pub fn change_volume(&self, up: bool) {
        self.send(PlayerIntent::ChangeVolume { up });
    }

    pub fn toggle_mute(&self) {
        self.send(PlayerIntent::ToggleMute);
    }

    /// Call after handing the new `Surface` to the JNI `attach` entry point.
    pub fn surface_attached(&self) {
        self.send(PlayerIntent::VideoSurface { attached: true });
    }

    /// Call from `surfaceDestroyed`: returns once libvlc stopped rendering to
    /// the surface (or after 2 s).
    pub fn surface_destroyed(&self) {
        self.send(PlayerIntent::VideoSurface { attached: false });
        #[cfg(target_os = "android")]
        android::detach(self.surface_id, std::time::Duration::from_secs(2));
    }
}

impl PlayerSession {
    fn send(&self, intent: PlayerIntent) {
        self.presenter.send(intent);
    }
}

#[cfg(target_os = "android")]
impl Drop for PlayerSession {
    fn drop(&mut self) {
        android::unregister(self.surface_id);
    }
}

/// libvlc's clock, which timepoints are dated with, in microseconds.
#[uniffi::export]
pub fn clock_now_us() -> i64 {
    VlcClock.now_us()
}

/// The time to show at `now_us`.
#[uniffi::export]
pub fn time_at(timepoint: Timepoint, now_us: i64) -> i64 {
    player::Timepoint::from(timepoint).time_at(now_us)
}

/// The seek bar position (0 to 1) at `now_us`, if the length is known.
#[uniffi::export]
pub fn position_at(timepoint: Timepoint, now_us: i64) -> Option<f64> {
    player::Timepoint::from(timepoint).position_at(now_us)
}

/// "1:23" or "1:02:03".
#[uniffi::export]
pub fn format_time(time_us: i64) -> String {
    presenters::format::format_time(time_us)
}

/// Where the video shows in an area of `width` x `height`.
#[uniffi::export]
pub fn fit_video(size: Option<VideoSize>, width: i32, height: i32) -> VideoRect {
    let r = presenters::fit_video(
        size.map(|s| player::VideoSize {
            width: s.width,
            height: s.height,
        }),
        width,
        height,
    );
    VideoRect {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    }
}

/// Panic on purpose, to check what a crash report shows: on the calling
/// thread, or on a thread of the core's own like the player thread. The app
/// reaches it only from a debuggable build.
#[uniffi::export]
pub fn panic_for_test(on_core_thread: bool) {
    if on_core_thread {
        let _ = std::thread::Builder::new()
            .name("panic-test".into())
            .spawn(|| panic!("panic_for_test on a core thread"));
    } else {
        panic!("panic_for_test on the calling thread");
    }
}
