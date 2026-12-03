//! The libvlc 4 engine.
//!
//! libvlc calls the callbacks below from its own threads, and forbids calling
//! media player functions from them. So they only translate their arguments
//! into an [`EngineEvent`] and push it to the [`EventSink`]; every libvlc call
//! happens in [`VlcEngine::execute`], on the player thread.

use std::collections::VecDeque;
use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::Mutex;

use vlc_sys as sys;

use crate::runtime::EventSink;
use crate::{
    Clock, Command, Engine, EngineError, EngineEvent, EngineState, StopReason, Timepoint, Track,
    TrackKind,
};

/// How often libvlc reports the time at most. Shells animate in between.
const TIME_UPDATE_PERIOD_US: i64 = 250_000;

/// Where video goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum VideoOutput {
    /// libvlc opens a window of its own (or none, with a dummy vout).
    #[default]
    Own,
    /// Render into this Win32 window (an `HWND`).
    Hwnd(isize),
}

#[derive(Clone, Debug, Default)]
pub struct VlcOptions {
    /// Extra `libvlc_new` arguments, such as `--aout=adummy`.
    pub args: Vec<String>,
    pub video: VideoOutput,
}

/// The ABI version of the libvlc that was loaded.
pub fn loaded_abi_version() -> i32 {
    // SAFETY: no preconditions.
    unsafe { sys::libvlc_abi_version() }
}

/// The version string of the libvlc that was loaded.
pub fn loaded_version() -> String {
    // SAFETY: returns a static NUL-terminated string.
    unsafe { CStr::from_ptr(sys::libvlc_get_version()) }
        .to_string_lossy()
        .into_owned()
}

/// libvlc's clock, the one its timepoints are dated with.
#[derive(Clone, Copy, Debug, Default)]
pub struct VlcClock;

impl Clock for VlcClock {
    fn now_us(&self) -> i64 {
        // SAFETY: no preconditions.
        unsafe { sys::libvlc_clock() }
    }
}

/// State the callbacks reach through their opaque pointer. Boxed so its
/// address is stable, and dropped only after the media player is released.
struct Shared {
    sink: EventSink,
    /// Media pointers we created, with the generation that loaded them.
    generations: Mutex<Vec<(usize, u64)>>,
    player_cbs: sys::libvlc_media_player_cbs,
    watch_cbs: sys::libvlc_media_player_watch_time_cbs,
}

pub struct VlcEngine {
    instance: *mut sys::libvlc_instance_t,
    player: *mut sys::libvlc_media_player_t,
    /// Our references on the current and previous media, so their pointers
    /// cannot be reused while libvlc may still report about them.
    medias: VecDeque<*mut sys::libvlc_media_t>,
    shared: Box<Shared>,
}

impl VlcEngine {
    pub fn new(sink: EventSink, options: VlcOptions) -> Result<Self, EngineError> {
        let args: Vec<CString> = options
            .args
            .iter()
            .map(|a| {
                CString::new(a.as_str())
                    .map_err(|_| EngineError(format!("NUL in libvlc argument {a:?}")))
            })
            .collect::<Result<_, _>>()?;
        let argv: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();

        // SAFETY: argv holds argv.len() valid C strings that outlive the call.
        let instance = unsafe { sys::libvlc_new(argv.len() as i32, argv.as_ptr()) };
        if instance.is_null() {
            return Err(EngineError("libvlc_new failed".into()));
        }

        // SAFETY: all-zero is valid for these structs: version 0 and every
        // callback pointer None.
        let mut shared = Box::new(Shared {
            sink,
            generations: Mutex::new(Vec::new()),
            player_cbs: unsafe { std::mem::zeroed() },
            watch_cbs: unsafe { std::mem::zeroed() },
        });
        shared.player_cbs.version = 0;
        shared.player_cbs.on_state_changed = Some(on_state_changed);
        shared.player_cbs.on_media_stopping = Some(on_media_stopping);
        shared.player_cbs.on_capabilities_changed = Some(on_capabilities_changed);
        shared.player_cbs.on_length_changed = Some(on_length_changed);
        shared.player_cbs.on_track_list_changed = Some(on_track_list_changed);
        shared.player_cbs.on_track_selection_changed = Some(on_track_selection_changed);
        shared.watch_cbs.version = 0;
        shared.watch_cbs.on_update = Some(on_time_update);
        shared.watch_cbs.on_paused = Some(on_time_paused);
        shared.watch_cbs.on_seek = Some(on_seek);

        let opaque = &*shared as *const Shared as *mut c_void;
        // SAFETY: instance is valid; the callbacks struct and opaque live in
        // `shared`, which outlives the player (see Drop).
        let player = unsafe { sys::libvlc_media_player_new(instance, &shared.player_cbs, opaque) };
        if player.is_null() {
            // SAFETY: instance is valid and released once.
            unsafe { sys::libvlc_release(instance) };
            return Err(EngineError("libvlc_media_player_new failed".into()));
        }

        // SAFETY: player is valid; watch_cbs lives as long as `shared`.
        let watching = unsafe {
            sys::libvlc_media_player_watch_time(
                player,
                TIME_UPDATE_PERIOD_US,
                &shared.watch_cbs,
                opaque,
            )
        };
        if watching != 0 {
            // SAFETY: both are valid and released once; nothing watches yet.
            unsafe {
                sys::libvlc_media_player_release(player);
                sys::libvlc_release(instance);
            }
            return Err(EngineError("libvlc_media_player_watch_time failed".into()));
        }

        if let VideoOutput::Hwnd(hwnd) = options.video {
            // SAFETY: player is valid; the shell keeps the window alive.
            unsafe { sys::libvlc_media_player_set_hwnd(player, hwnd as *mut c_void) };
        }
        Ok(VlcEngine {
            instance,
            player,
            medias: VecDeque::new(),
            shared,
        })
    }

    fn load(&mut self, item: &crate::MediaItem, generation: u64) {
        let fail = |shared: &Shared| {
            shared.sink.send(EngineEvent::MediaStopping {
                generation: Some(generation),
                reason: StopReason::Error,
            });
        };
        let Some(path) = item.path.to_str().and_then(|p| CString::new(p).ok()) else {
            return fail(&self.shared);
        };
        // SAFETY: path is a valid UTF-8 C string, as libvlc expects on every OS.
        let media = unsafe { sys::libvlc_media_new_path(path.as_ptr()) };
        if media.is_null() {
            return fail(&self.shared);
        }

        {
            let mut generations = self
                .shared
                .generations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            generations.push((media as usize, generation));
            self.medias.push_back(media);
            while self.medias.len() > 2 {
                let old = self.medias.pop_front().unwrap();
                generations.retain(|&(p, _)| p != old as usize);
                // SAFETY: we own one reference on `old`.
                unsafe { sys::libvlc_media_release(old) };
            }
        }

        // SAFETY: player and media are valid; set_media takes its own reference.
        unsafe {
            sys::libvlc_media_player_set_media(self.player, media);
            if sys::libvlc_media_player_play(self.player) != 0 {
                fail(&self.shared);
            }
        }
    }

    fn tracks(&self, kind: TrackKind) -> Vec<Track> {
        let mut tracks = Vec::new();
        // SAFETY: player is valid; the list and its tracks are read before
        // the list is deleted.
        unsafe {
            let list = sys::libvlc_media_player_get_tracklist(self.player, track_type(kind), false);
            if list.is_null() {
                return tracks;
            }
            for i in 0..sys::libvlc_media_tracklist_count(list) {
                let t = &*sys::libvlc_media_tracklist_at(list, i);
                let Some(id) = opt_string(t.psz_id) else {
                    continue;
                };
                tracks.push(Track {
                    id,
                    kind,
                    name: opt_string(t.psz_name),
                    language: opt_string(t.psz_language),
                    description: opt_string(t.psz_description),
                    selected: t.selected,
                });
            }
            sys::libvlc_media_tracklist_delete(list);
        }
        tracks
    }
}

impl Engine for VlcEngine {
    fn execute(&mut self, command: Command) {
        // SAFETY (every block below): self.player is valid until Drop.
        match command {
            Command::Load { item, generation } => self.load(&item, generation),
            Command::Pause => unsafe { sys::libvlc_media_player_set_pause(self.player, 1) },
            Command::Resume => unsafe { sys::libvlc_media_player_set_pause(self.player, 0) },
            Command::SeekTo { time_us, fast } => unsafe {
                sys::libvlc_media_player_set_time(self.player, time_us, fast);
            },
            Command::SelectTrack { kind, id } => {
                if let Ok(id) = CString::new(id) {
                    unsafe {
                        sys::libvlc_media_player_select_tracks_by_ids(
                            self.player,
                            track_type(kind),
                            id.as_ptr(),
                        )
                    }
                }
            }
            Command::UnselectTracks { kind } => unsafe {
                sys::libvlc_media_player_unselect_track_type(self.player, track_type(kind));
            },
            Command::RefreshTracks => {
                let audio = self.tracks(TrackKind::Audio);
                let subtitle = self.tracks(TrackKind::Subtitle);
                self.shared
                    .sink
                    .send(EngineEvent::Tracks { audio, subtitle });
            }
        }
    }
}

impl Drop for VlcEngine {
    fn drop(&mut self) {
        // SAFETY: each handle is valid and released once. Releasing the player
        // stops it, so no callback runs after this and `shared` can go.
        unsafe {
            sys::libvlc_media_player_unwatch_time(self.player);
            sys::libvlc_media_player_release(self.player);
            for media in self.medias.drain(..) {
                sys::libvlc_media_release(media);
            }
            sys::libvlc_release(self.instance);
        }
    }
}

fn track_type(kind: TrackKind) -> sys::libvlc_track_type_t {
    match kind {
        TrackKind::Audio => sys::libvlc_track_type_t::libvlc_track_audio,
        TrackKind::Video => sys::libvlc_track_type_t::libvlc_track_video,
        TrackKind::Subtitle => sys::libvlc_track_type_t::libvlc_track_text,
    }
}

/// # Safety
/// `s` is null or a valid NUL-terminated string.
unsafe fn opt_string(s: *const c_char) -> Option<String> {
    if s.is_null() {
        return None;
    }
    // SAFETY: per the contract above.
    let s = unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned();
    (!s.is_empty()).then_some(s)
}

fn timepoint(p: &sys::libvlc_media_player_time_point_t) -> Timepoint {
    Timepoint {
        time_us: p.ts_us.max(0),
        length_us: p.length_us.max(0),
        rate: p.rate,
        system_date_us: (p.system_date_us != i64::MAX).then_some(p.system_date_us),
    }
}

/// # Safety
/// `opaque` is the `Shared` pointer given to libvlc, alive while it calls us.
unsafe fn shared<'a>(opaque: *mut c_void) -> &'a Shared {
    // SAFETY: per the contract above.
    unsafe { &*(opaque as *const Shared) }
}

unsafe extern "C" fn on_state_changed(opaque: *mut c_void, state: sys::libvlc_state_t) {
    use sys::libvlc_state_t as S;
    let state = match state {
        S::libvlc_Opening => EngineState::Opening,
        S::libvlc_Playing => EngineState::Playing,
        S::libvlc_Paused => EngineState::Paused,
        S::libvlc_Stopping => EngineState::Stopping,
        S::libvlc_Stopped => EngineState::Stopped,
        S::libvlc_Error => EngineState::Error,
        _ => EngineState::Idle,
    };
    // SAFETY: libvlc passes back our opaque pointer.
    unsafe { shared(opaque) }
        .sink
        .send(EngineEvent::State(state));
}

unsafe extern "C" fn on_media_stopping(
    opaque: *mut c_void,
    media: *mut sys::libvlc_media_t,
    reason: sys::libvlc_stopping_reason_t,
) {
    use sys::libvlc_stopping_reason_t as R;
    // SAFETY: libvlc passes back our opaque pointer.
    let shared = unsafe { shared(opaque) };
    let generation = shared
        .generations
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .rev()
        .find(|&&(p, _)| p == media as usize)
        .map(|&(_, g)| g);
    let reason = match reason {
        R::libvlc_stopping_reason_eos => StopReason::EndOfStream,
        R::libvlc_stopping_reason_error => StopReason::Error,
        _ => StopReason::User,
    };
    shared
        .sink
        .send(EngineEvent::MediaStopping { generation, reason });
}

unsafe extern "C" fn on_capabilities_changed(
    opaque: *mut c_void,
    _old: sys::libvlc_capability_t,
    new: sys::libvlc_capability_t,
) {
    let seekable = new.0 & sys::libvlc_capability_t::libvlc_capability_seek.0 != 0;
    let pausable = new.0 & sys::libvlc_capability_t::libvlc_capability_pause.0 != 0;
    // SAFETY: libvlc passes back our opaque pointer.
    unsafe { shared(opaque) }
        .sink
        .send(EngineEvent::Capabilities { seekable, pausable });
}

unsafe extern "C" fn on_length_changed(opaque: *mut c_void, length: sys::libvlc_time_t) {
    // SAFETY: libvlc passes back our opaque pointer.
    unsafe { shared(opaque) }
        .sink
        .send(EngineEvent::LengthChanged { length_us: length });
}

unsafe extern "C" fn on_track_list_changed(
    opaque: *mut c_void,
    _action: sys::libvlc_list_action_t,
    _kind: sys::libvlc_track_type_t,
    _id: *const c_char,
) {
    // SAFETY: libvlc passes back our opaque pointer.
    unsafe { shared(opaque) }
        .sink
        .send(EngineEvent::TracksDirty);
}

unsafe extern "C" fn on_track_selection_changed(
    opaque: *mut c_void,
    _kind: sys::libvlc_track_type_t,
    _unselected: *const c_char,
    _selected: *const c_char,
) {
    // SAFETY: libvlc passes back our opaque pointer.
    unsafe { shared(opaque) }
        .sink
        .send(EngineEvent::TracksDirty);
}

unsafe extern "C" fn on_time_update(
    opaque: *mut c_void,
    value: *const sys::libvlc_media_player_time_point_t,
) {
    // SAFETY: libvlc passes back our opaque pointer and a valid point.
    let (shared, value) = unsafe { (shared(opaque), &*value) };
    shared.sink.send(EngineEvent::Time(timepoint(value)));
}

unsafe extern "C" fn on_time_paused(opaque: *mut c_void, system_date_us: sys::libvlc_time_t) {
    // SAFETY: libvlc passes back our opaque pointer.
    unsafe { shared(opaque) }
        .sink
        .send(EngineEvent::TimePaused { system_date_us });
}

unsafe extern "C" fn on_seek(
    opaque: *mut c_void,
    value: *const sys::libvlc_media_player_time_point_t,
) {
    // SAFETY: libvlc passes back our opaque pointer; value is null or valid.
    let (shared, value) = unsafe { (shared(opaque), value.as_ref()) };
    if let Some(value) = value {
        shared.sink.send(EngineEvent::SeekStarted(timepoint(value)));
    }
}
