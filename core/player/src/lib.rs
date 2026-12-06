//! Queue and playback state machine.
//!
//! [`Player`] is pure: it takes a [`Msg`] (an [`Intent`] from a shell or an
//! [`EngineEvent`] from libvlc) plus the current time, updates its
//! [`PlayerModel`] and returns the [`Command`]s for the [`Engine`] to run. It
//! has no threads, no clock and no libvlc, so it is tested with plain calls.
//!
//! [`runtime::spawn`] runs it on one thread: intents and engine events arrive
//! through a single channel, commands go to the engine, and each change of the
//! model is published to a callback. [`vlc::VlcEngine`] is the libvlc engine.
//! [`resume`] saves the queue and position so a later run can restore them.

#[cfg(target_os = "android")]
pub mod android;
mod clock;
mod engine;
pub mod gl;
mod machine;
mod media;
pub mod resume;
pub mod runtime;
pub mod thumbnails;
mod timepoint;
mod track;
pub mod vlc;

pub use clock::{Clock, FakeClock};
pub use engine::{Command, Engine, EngineError, EngineEvent, EngineState, StopReason};
pub use machine::{Intent, MAX_VOLUME, Msg, Player, PlayerError, PlayerModel, Status, VOLUME_STEP};
pub use media::MediaItem;
pub use timepoint::Timepoint;
pub use track::{Track, TrackKind, VideoSize};
