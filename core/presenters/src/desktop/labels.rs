//! User-visible strings of the desktop player window: its menus (with
//! their shortcuts) and dialogs. The controls' names are in
//! [`crate::labels`]. English only for the slice, like [`crate::format`].

use crate::PlayerScreenState;

pub const APP_NAME: &str = "Conic";
pub const OPEN_HINT: &str = "Drop files or a folder here, or press Ctrl+O to open a file";
/// The button under [`OPEN_HINT`].
pub const OPEN_BUTTON: &str = "Open file\u{2026}";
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

/// The button the empty video area offers, with [`video_placeholder`]'s
/// hint: while nothing is loaded.
pub fn open_action(state: &PlayerScreenState) -> Option<&'static str> {
    (state.error_text.is_none() && state.status == crate::PlaybackStatus::Idle)
        .then_some(OPEN_BUTTON)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PlaybackStatus, present};
    use player::{Intent, Msg, Player};

    #[test]
    fn the_open_button_shows_with_the_hint_only() {
        let mut p = Player::new();
        let idle = present(p.model());
        assert_eq!(video_placeholder(&idle), Some(OPEN_HINT));
        assert_eq!(open_action(&idle), Some(OPEN_BUTTON));

        let items = vec![player::MediaItem::from_path("/media/a.mkv")];
        p.update(Msg::Intent(Intent::Open { items, start: 0 }), 0);
        let opening = present(p.model());
        assert_eq!(opening.status, PlaybackStatus::Loading);
        assert_eq!(open_action(&opening), None);
    }
}
