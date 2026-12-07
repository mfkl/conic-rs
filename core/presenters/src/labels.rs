//! The player controls' names: button labels and accessible names, the same
//! on every shell. English only for the slice, like [`crate::format`].

pub const BACK: &str = "Back";
pub const BACK_10: &str = "Back 10 seconds";
pub const FORWARD_10: &str = "Forward 10 seconds";
pub const PREVIOUS: &str = "Previous";
pub const NEXT: &str = "Next";
pub const SEEK: &str = "Seek";
/// The number inside the skip buttons' circular arrow.
pub const SKIP_SECONDS: &str = "10";
pub const TRACKS: &str = "Audio and subtitles";
pub const AUDIO: &str = "Audio";
pub const SUBTITLES: &str = "Subtitles";
pub const MUTE: &str = "Mute";
pub const UNMUTE: &str = "Unmute";
pub const VOLUME: &str = "Volume";
pub const FULL_SCREEN: &str = "Full screen";
pub const EXIT_FULL_SCREEN: &str = "Exit full screen";
pub const MORE: &str = "More options";
pub const OPEN: &str = "Open";
pub const OPEN_HINT_TOUCH: &str = "Open a file to play it";
/// The name of the system's notification channel (Android) for playback.
pub const PLAYBACK: &str = "Playback";

/// The full screen button, by the window's state (which the shell owns).
pub fn full_screen(is_full_screen: bool) -> &'static str {
    if is_full_screen {
        EXIT_FULL_SCREEN
    } else {
        FULL_SCREEN
    }
}

/// The volume slider's value as read out: "Volume 80%".
pub fn volume(percent: u32) -> String {
    format!("{VOLUME} {percent}%")
}
