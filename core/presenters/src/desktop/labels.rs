//! User-visible strings of the desktop player window: its menus (with
//! their shortcuts) and dialogs. The controls' names are in
//! [`crate::labels`]. English only for the slice, like [`crate::format`].

use crate::PlayerScreenState;

pub const APP_NAME: &str = "Conic";
pub const OPEN_HINT: &str = "Drop files or a folder here, or press Ctrl+O to open a file";
pub const OPEN_FILES: &str = "Open file\u{2026}\tCtrl+O";
pub const OPEN_FOLDER: &str = "Open folder\u{2026}\tCtrl+Shift+O";
pub const BACK_TO_FOLDER: &str = "Back to folder\tEsc";
pub const FULL_SCREEN: &str = "Full screen\tF";
pub const EXIT_FULL_SCREEN: &str = "Exit full screen\tEsc";
pub const MEDIA_FILES: &str = "Media files";
pub const ALL_FILES: &str = "All files";
/// The file types the open dialog lists first.
pub const MEDIA_FILE_PATTERN: &str = "*.mkv;*.mp4;*.m4v;*.mov;*.avi;*.webm;*.wmv;*.ts;*.m2ts;\
    *.mpg;*.mpeg;*.ogv;*.flv;*.mp3;*.m4a;*.aac;*.flac;*.ogg;*.opus;*.wav;*.wma";

/// The window title: the media title first, then the app.
pub fn window_title(state: &PlayerScreenState) -> String {
    titled(&state.title)
}

/// A window title: what is shown (a media, a folder) first, then the app.
pub fn titled(what: &str) -> String {
    if what.is_empty() {
        APP_NAME.to_owned()
    } else {
        format!("{what} - {APP_NAME}")
    }
}

/// What the empty video area says: the error, or how to open a file while
/// nothing is loaded; nothing otherwise.
pub fn video_placeholder(state: &PlayerScreenState) -> Option<&str> {
    match (&state.error_text, state.status) {
        (Some(error), _) => Some(error),
        (None, crate::PlaybackStatus::Idle) => Some(OPEN_HINT),
        _ => None,
    }
}
