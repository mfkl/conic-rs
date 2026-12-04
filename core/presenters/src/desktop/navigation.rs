//! Which screen a desktop window shows: a folder's list or the player.

use crate::{PlaybackStatus, PlayerIntent};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    Folder,
    #[default]
    Player,
}

/// Follows what the user opened. Starts on the player, which says how to
/// open media.
#[derive(Debug, Default)]
pub struct Navigator {
    screen: Screen,
    folder_open: bool,
}

impl Navigator {
    pub fn screen(&self) -> Screen {
        self.screen
    }

    pub fn folder_opened(&mut self) -> Screen {
        self.folder_open = true;
        self.screen = Screen::Folder;
        self.screen
    }

    /// Media started from the folder, a file dialog or a drop.
    pub fn media_opened(&mut self) -> Screen {
        self.screen = Screen::Player;
        self.screen
    }

    /// Whether Back leads somewhere, for the shell's menu.
    pub fn can_go_back(&self) -> bool {
        self.screen == Screen::Player && self.folder_open
    }

    /// Back (Esc): from the player to the folder, if one is open. Playback
    /// pauses, since the folder screen has no controls for it. Returns
    /// whether the screen changed, and what to send the player.
    pub fn back(&mut self, status: PlaybackStatus) -> (bool, Option<PlayerIntent>) {
        if !self.can_go_back() {
            return (false, None);
        }
        self.screen = Screen::Folder;
        let pause = (status == PlaybackStatus::Playing).then_some(PlayerIntent::PlayPause);
        (true, pause)
    }
}
