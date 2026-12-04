//! The desktop keyboard: which key does what, on every desktop shell.
//!
//! Shells translate their key codes into [`Key`] and act on the
//! [`KeyAction`] they get back; a key that gives `None` is the shell's to
//! pass on (to a focused list, a menu).

use crate::PlayerIntent;
use crate::desktop::Screen;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Space,
    Left,
    Right,
    Up,
    Down,
    Escape,
    Backspace,
    /// A letter key, by its uppercase letter (`'O'`), whatever the layout
    /// types.
    Letter(char),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// What a key's meaning depends on, which the shell knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyContext {
    pub screen: Screen,
    pub full_screen: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum KeyAction {
    Player(PlayerIntent),
    ToggleFullScreen,
    ExitFullScreen,
    /// Back from the player to the folder (see `Navigator::back`).
    Back,
    OpenFiles,
    OpenFolder,
}

/// What `key` does. Playback keys work on the player screen only, and
/// without Ctrl or Alt; opening works everywhere.
pub fn key_action(key: Key, mods: Modifiers, ctx: KeyContext) -> Option<KeyAction> {
    use KeyAction as A;
    let plain = !mods.ctrl && !mods.alt;
    match key {
        Key::Letter('O') if mods.ctrl && !mods.alt => {
            return Some(if mods.shift {
                A::OpenFolder
            } else {
                A::OpenFiles
            });
        }
        _ if !plain || ctx.screen != Screen::Player => return None,
        _ => {}
    }
    let player = |intent| Some(A::Player(intent));
    match key {
        Key::Space => player(PlayerIntent::PlayPause),
        Key::Left => player(PlayerIntent::Skip { forward: false }),
        Key::Right => player(PlayerIntent::Skip { forward: true }),
        Key::Up => player(PlayerIntent::ChangeVolume { up: true }),
        Key::Down => player(PlayerIntent::ChangeVolume { up: false }),
        Key::Letter('M') => player(PlayerIntent::ToggleMute),
        Key::Letter('N') => player(PlayerIntent::Next),
        Key::Letter('P') => player(PlayerIntent::Previous),
        Key::Letter('F') => Some(A::ToggleFullScreen),
        Key::Escape if ctx.full_screen => Some(A::ExitFullScreen),
        Key::Escape | Key::Backspace => Some(A::Back),
        Key::Letter(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAYER: KeyContext = KeyContext {
        screen: Screen::Player,
        full_screen: false,
    };
    const NONE: Modifiers = Modifiers {
        ctrl: false,
        shift: false,
        alt: false,
    };
    const CTRL: Modifiers = Modifiers {
        ctrl: true,
        shift: false,
        alt: false,
    };

    #[test]
    fn playback_keys() {
        let intent = |key| match key_action(key, NONE, PLAYER) {
            Some(KeyAction::Player(i)) => Some(i),
            _ => None,
        };
        assert_eq!(intent(Key::Space), Some(PlayerIntent::PlayPause));
        assert_eq!(
            intent(Key::Right),
            Some(PlayerIntent::Skip { forward: true })
        );
        assert_eq!(
            intent(Key::Down),
            Some(PlayerIntent::ChangeVolume { up: false })
        );
        assert_eq!(intent(Key::Letter('M')), Some(PlayerIntent::ToggleMute));
        assert_eq!(intent(Key::Letter('N')), Some(PlayerIntent::Next));
        assert_eq!(intent(Key::Letter('Q')), None);
    }

    #[test]
    fn escape_leaves_full_screen_before_going_back() {
        let full = KeyContext {
            full_screen: true,
            ..PLAYER
        };
        assert_eq!(
            key_action(Key::Escape, NONE, full),
            Some(KeyAction::ExitFullScreen)
        );
        assert_eq!(key_action(Key::Escape, NONE, PLAYER), Some(KeyAction::Back));
        assert_eq!(
            key_action(Key::Letter('F'), NONE, full),
            Some(KeyAction::ToggleFullScreen)
        );
    }

    #[test]
    fn open_works_everywhere_and_playback_keys_only_on_the_player() {
        let folder = KeyContext {
            screen: Screen::Folder,
            full_screen: false,
        };
        assert_eq!(
            key_action(Key::Letter('O'), CTRL, folder),
            Some(KeyAction::OpenFiles)
        );
        let ctrl_shift = Modifiers {
            shift: true,
            ..CTRL
        };
        assert_eq!(
            key_action(Key::Letter('O'), ctrl_shift, PLAYER),
            Some(KeyAction::OpenFolder)
        );
        assert_eq!(key_action(Key::Space, NONE, folder), None, "the list's");
        assert_eq!(key_action(Key::Letter('N'), CTRL, PLAYER), None);
        assert_eq!(key_action(Key::Letter('O'), NONE, PLAYER), None);
    }
}
