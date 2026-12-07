//! What the Kotlin and Swift shells call. The only crate with binding
//! attributes: the records here mirror the presenters' types, so the rest of
//! the core stays plain Rust.
//!
//! Video never crosses the bindings. On Android the shell hands its
//! `Surface` to [`android`]'s one JNI entry point, then tells the session
//! with [`PlayerSession::surface_attached`]. On macOS and iOS the shell
//! hands its `NSView` or `UIView` to [`PlayerSession::with_view`].

use std::sync::{Arc, Mutex};

use player::resume::FileStore;
use player::vlc::{VideoOutput, VlcClock, VlcEngine, VlcOptions};
use player::{Clock, EngineError};
use presenters::overlay as o;
use presenters::{PlayerIntent, PlayerPresenter, PlayerScreenState};

#[cfg(target_os = "android")]
pub mod android;
pub mod overlay;

pub use overlay::{Control, Drag, Part};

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
    pub placeholder: Option<String>,
    pub open_action: Option<String>,
    pub now_playing: NowPlaying,
    pub volume: Volume,
    pub controls: Vec<Control>,
    pub drag: Option<Drag>,
}

fn open_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        presenters::desktop::labels::OPEN_HINT_MAC
    } else if cfg!(any(target_os = "ios", target_os = "android")) {
        presenters::labels::OPEN_HINT_TOUCH
    } else {
        presenters::desktop::labels::OPEN_HINT
    }
}

impl PlayerScreen {
    fn new(s: &PlayerScreenState, drag: Option<o::Drag>, full_screen: bool) -> Self {
        let controls = overlay::controls(s, full_screen);
        let level = o::volume_level(s, drag);
        let s = s.clone();
        use presenters::PlaybackStatus as P;
        use presenters::desktop::labels as dl;
        let placeholder = dl::placeholder(&s, open_hint()).map(str::to_owned);
        let open_action = dl::open_action(&s).map(str::to_owned);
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
            placeholder,
            open_action,
            volume: Volume {
                percent: s.volume.percent,
                level,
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
            controls,
            drag: drag.map(Drag::from),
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

/// The latest screen state, and what the shell adds to it.
#[derive(Default)]
struct Shown {
    state: Option<PlayerScreenState>,
    drag: Option<o::Drag>,
    full_screen: bool,
}

struct Screens {
    observer: Arc<dyn ScreenObserver>,
    shown: Mutex<Shown>,
}

impl Screens {
    /// Change what is shown and send the screen again, in order with the
    /// player thread's.
    fn update<R>(&self, f: impl FnOnce(&mut Shown) -> R) -> R {
        let mut shown = self.shown.lock().unwrap_or_else(|e| e.into_inner());
        let result = f(&mut shown);
        if let Some(state) = &shown.state {
            self.observer
                .on_screen(PlayerScreen::new(state, shown.drag, shown.full_screen));
        }
        result
    }

    fn read<R>(&self, f: impl FnOnce(&Shown) -> R) -> R {
        f(&self.shown.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn enabled(&self, part: o::Part) -> bool {
        self.read(|shown| {
            shown.state.as_ref().is_some_and(|state| {
                o::Controls {
                    state,
                    full_screen: shown.full_screen,
                    can_go_back: false,
                }
                .enabled(part)
            })
        })
    }
}

/// One player: its thread, libvlc instance and video surface.
#[derive(uniffi::Object)]
pub struct PlayerSession {
    presenter: PlayerPresenter,
    screens: Arc<Screens>,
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
        {
            let (surface_id, surface) = android::register();
            Self::start(
                observer,
                libvlc_args,
                state_dir,
                VideoOutput::Android(surface),
                surface_id,
            )
        }
        #[cfg(not(target_os = "android"))]
        Self::start(observer, libvlc_args, state_dir, VideoOutput::Own)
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

    /// Press a button the core acts on: playback and mute.
    pub fn press(&self, part: Part) {
        let part = part.into();
        if self.screens.enabled(part)
            && let Some(intent) = o::press(part)
        {
            self.send(intent);
        }
    }

    /// Follow a drag of the slider `part` to `value` in [0, 1]: the volume
    /// changes as it goes, the seek waits for [`Self::end_drag`].
    pub fn drag(&self, part: Part, value: f32) {
        let part = part.into();
        if !self.screens.enabled(part) {
            return;
        }
        let Some((drag, intent)) = o::Drag::to(part, value) else {
            return;
        };
        self.screens.update(|s| s.drag = Some(drag));
        if let Some(intent) = intent {
            self.send(intent);
        }
    }

    pub fn end_drag(&self) {
        let intent = self
            .screens
            .update(|s| s.drag.take()?.end(s.state.as_ref()?));
        if let Some(intent) = intent {
            self.send(intent);
        }
    }

    /// Whether the window is in full screen, which the shell owns.
    pub fn set_full_screen(&self, full_screen: bool) {
        self.screens.update(|s| s.full_screen = full_screen);
    }

    pub fn key(&self, key: Key, modifiers: Modifiers) -> KeyResult {
        use presenters::desktop::{self as d, KeyAction as A};
        let key = match key {
            Key::Space => d::Key::Space,
            Key::Left => d::Key::Left,
            Key::Right => d::Key::Right,
            Key::Up => d::Key::Up,
            Key::Down => d::Key::Down,
            Key::Escape => d::Key::Escape,
            Key::Backspace => d::Key::Backspace,
            Key::Letter { letter } => match letter.chars().next() {
                Some(c) if letter.chars().count() == 1 && c.is_ascii_alphabetic() => {
                    d::Key::Letter(c.to_ascii_uppercase())
                }
                _ => return KeyResult::Unhandled,
            },
        };
        let mods = d::Modifiers {
            ctrl: modifiers.command,
            shift: modifiers.shift,
            alt: modifiers.alt,
        };
        let ctx = d::KeyContext {
            screen: d::Screen::Player,
            full_screen: self.screens.read(|s| s.full_screen),
        };
        match d::key_action(key, mods, ctx) {
            None => KeyResult::Unhandled,
            Some(A::Player(intent)) => {
                self.send(intent);
                KeyResult::Handled
            }
            Some(A::ToggleFullScreen) => KeyResult::ToggleFullScreen,
            Some(A::ExitFullScreen) => KeyResult::ExitFullScreen,
            Some(A::Back) => KeyResult::Back,
            Some(A::OpenFiles) => KeyResult::OpenFiles,
            Some(A::OpenFolder) => KeyResult::OpenFolder,
        }
    }

    /// Call after handing the new `Surface` to the JNI `attach` entry point
    /// (Android), or when the app comes back to the foreground (iOS).
    pub fn surface_attached(&self) {
        self.send(PlayerIntent::VideoSurface { attached: true });
    }

    /// Call from `surfaceDestroyed` (Android), or when the app goes to the
    /// background (iOS, which forbids rendering there): playing media goes
    /// on without video. On Android, returns once libvlc stopped rendering
    /// to the surface (or after 2 s).
    pub fn surface_destroyed(&self) {
        self.send(PlayerIntent::VideoSurface { attached: false });
        #[cfg(target_os = "android")]
        android::detach(self.surface_id, std::time::Duration::from_secs(2));
    }
}

// Its own block: UniFFI exports every method of a block, whatever its cfg.
#[cfg(target_vendor = "apple")]
#[uniffi::export]
impl PlayerSession {
    /// libvlc adds its own view inside it. Keep `view` alive, unretained by
    /// the core, as long as the session.
    #[uniffi::constructor]
    pub fn with_view(
        observer: Arc<dyn ScreenObserver>,
        libvlc_args: Vec<String>,
        state_dir: Option<String>,
        view: u64,
    ) -> Result<Arc<Self>, CoreError> {
        Self::start(
            observer,
            libvlc_args,
            state_dir,
            VideoOutput::NsObject(view as usize),
        )
    }
}

impl PlayerSession {
    fn start(
        observer: Arc<dyn ScreenObserver>,
        libvlc_args: Vec<String>,
        state_dir: Option<String>,
        video: VideoOutput,
        #[cfg(target_os = "android")] surface_id: u64,
    ) -> Result<Arc<Self>, CoreError> {
        let options = VlcOptions {
            args: libvlc_args,
            video,
        };
        let store =
            state_dir.map(|dir| FileStore::new(std::path::Path::new(&dir).join("session.json")));
        let screens = Arc::new(Screens {
            observer: observer.clone(),
            shown: Mutex::default(),
        });
        let shown = screens.clone();
        let presenter = PlayerPresenter::start(
            move |sink| VlcEngine::new(sink, options),
            VlcClock,
            store,
            move |state| shown.update(|s| s.state = Some(state)),
            move |request| observer.on_request(request.into()),
        )?;
        // No surface until the shell's SurfaceView exists: loads wait for it.
        #[cfg(target_os = "android")]
        presenter.send(PlayerIntent::VideoSurface { attached: false });
        presenter.restore();
        Ok(Arc::new(PlayerSession {
            presenter,
            screens,
            #[cfg(target_os = "android")]
            surface_id,
        }))
    }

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

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Key {
    Space,
    Left,
    Right,
    Up,
    Down,
    Escape,
    Backspace,
    Letter { letter: String },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct Modifiers {
    pub command: bool,
    pub shift: bool,
    pub alt: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum KeyResult {
    Unhandled,
    Handled,
    ToggleFullScreen,
    ExitFullScreen,
    Back,
    OpenFiles,
    OpenFolder,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DesktopLabels {
    pub app_name: String,
    pub open_files: String,
    pub open_folder: String,
    pub full_screen: String,
    pub exit_full_screen: String,
    pub media_files: String,
}

#[uniffi::export]
pub fn desktop_labels() -> DesktopLabels {
    use presenters::desktop::labels as l;
    DesktopLabels {
        app_name: l::APP_NAME.to_owned(),
        open_files: l::menu_title(l::OPEN_FILES).to_owned(),
        open_folder: l::menu_title(l::OPEN_FOLDER).to_owned(),
        full_screen: l::menu_title(l::FULL_SCREEN).to_owned(),
        exit_full_screen: l::menu_title(l::EXIT_FULL_SCREEN).to_owned(),
        media_files: l::MEDIA_FILES.to_owned(),
    }
}

#[uniffi::export]
pub fn window_title(title: String) -> String {
    presenters::desktop::labels::titled(&title)
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct IconPoint {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum PathCommand {
    MoveTo {
        to: IconPoint,
    },
    LineTo {
        to: IconPoint,
    },
    CubicTo {
        c1: IconPoint,
        c2: IconPoint,
        to: IconPoint,
    },
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LineCap {
    Round,
    Flat,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LineJoin {
    Round,
    Miter,
    Bevel,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct IconLayer {
    pub commands: Vec<PathCommand>,
    pub fill: bool,
    pub stroke: f32,
    pub cap: LineCap,
    pub join: LineJoin,
    pub even_odd: bool,
}

#[uniffi::export]
pub fn icon(name: String) -> Vec<IconLayer> {
    let Some(icon) = icons::ALL.iter().find(|i| i.name == name) else {
        return Vec::new();
    };
    let point = |p: icons::Point| IconPoint { x: p.x, y: p.y };
    icon.layers
        .iter()
        .map(|layer| IconLayer {
            commands: layer
                .curves()
                .into_iter()
                .filter_map(|c| {
                    Some(match c {
                        icons::Command::MoveTo { to } => PathCommand::MoveTo { to: point(to) },
                        icons::Command::LineTo { to } => PathCommand::LineTo { to: point(to) },
                        icons::Command::CubicTo { c1, c2, to } => PathCommand::CubicTo {
                            c1: point(c1),
                            c2: point(c2),
                            to: point(to),
                        },
                        icons::Command::Close => PathCommand::Close,
                        icons::Command::ArcTo { .. } => return None,
                    })
                })
                .collect(),
            fill: layer.fill,
            stroke: layer.stroke,
            cap: match layer.cap {
                icons::Cap::Round => LineCap::Round,
                icons::Cap::Flat => LineCap::Flat,
                icons::Cap::Square => LineCap::Square,
            },
            join: match layer.join {
                icons::Join::Round => LineJoin::Round,
                icons::Join::Miter => LineJoin::Miter,
                icons::Join::Bevel => LineJoin::Bevel,
            },
            even_odd: layer.even_odd,
        })
        .collect()
}
