//! Presenters turn core models into screen states, and shell intents into
//! core intents. Shells hold the latest screen state and forward intents:
//! every decision and every user-visible string is made here.
//!
//! The player presenter is common to both presenter sets; `mobile` and
//! `desktop` hold what differs (navigation, windows) as it arrives.

pub mod chrome;
pub mod folder;
pub mod format;
pub mod labels;
pub mod overlay;
pub mod player;

pub mod desktop;
pub mod mobile {}

pub use chrome::{ChromeInput, ChromeVisibility, HIDE_AFTER_US};
pub use folder::{FolderPresenter, FolderRow, FolderScreenState, Thumbnails};
pub use player::{
    Location, NowPlaying, PlayPause, PlaybackStatus, PlayerIntent, PlayerPresenter,
    PlayerScreenState, SKIP_US, TrackOption, VideoRect, VolumeIcon, VolumeState, fit_video,
    present, volume_percent,
};
