//! Presenters turn core models into screen states, and shell intents into
//! core intents. Shells hold the latest screen state and forward intents:
//! every decision and every user-visible string is made here.
//!
//! The player presenter is common to both presenter sets; `mobile` and
//! `desktop` hold what differs (navigation, windows) as it arrives.

pub mod format;
pub mod player;

pub mod desktop;
pub mod mobile {}

pub use player::{
    Location, PlayPause, PlaybackStatus, PlayerIntent, PlayerPresenter, PlayerScreenState,
    TrackOption, VideoRect, fit_video, present,
};
