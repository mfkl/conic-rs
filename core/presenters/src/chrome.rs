//! When the player chrome (the controls over the video) shows, on every
//! shell.
//!
//! The chrome shows whenever the media is not playing. While it plays, the
//! chrome shows on pointer, key or touch activity and hides after
//! [`HIDE_AFTER_US`] without any, unless the pointer is over the chrome or
//! the user is interacting with it (a seek drag, an open menu). The pointer
//! hides with the chrome.
//!
//! On touch screens a tap on the video toggles it ([`ChromeVisibility::toggle`]):
//! hidden that way, it stays hidden, paused too, until the next tap or a
//! change of playback status.
//!
//! Shells report activity and ask [`ChromeVisibility::update`] on a timer;
//! they decide nothing themselves.

use crate::PlaybackStatus;

/// How long the chrome stays after the last activity while playing.
pub const HIDE_AFTER_US: i64 = 3_000_000;

/// What the shell knows when it asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChromeInput {
    pub status: PlaybackStatus,
    /// The pointer is over the chrome itself.
    pub pointer_over_chrome: bool,
    /// A seek drag or a menu opened from the chrome is in progress.
    pub interacting: bool,
}

#[derive(Clone, Debug)]
pub struct ChromeVisibility {
    last_activity_us: Option<i64>,
    last_status: Option<PlaybackStatus>,
    visible: bool,
    /// Hidden by a tap: stays hidden whatever the status, until the next.
    hidden_by_tap: bool,
}

impl Default for ChromeVisibility {
    fn default() -> Self {
        Self::new()
    }
}

impl ChromeVisibility {
    pub fn new() -> Self {
        ChromeVisibility {
            last_activity_us: None,
            last_status: None,
            visible: true,
            hidden_by_tap: false,
        }
    }

    /// The pointer moved over the window, or a key was pressed, at `now_us`.
    pub fn activity(&mut self, now_us: i64) {
        self.last_activity_us = Some(now_us);
        self.hidden_by_tap = false;
    }

    /// A tap on the video (touch screens): hides the chrome if it shows,
    /// shows it if not. Takes effect at the next [`update`](Self::update).
    pub fn toggle(&mut self, now_us: i64) {
        if self.visible {
            self.hidden_by_tap = true;
        } else {
            self.activity(now_us);
        }
    }

    /// Whether the chrome shows at `now_us`. Starting playback counts as
    /// activity, so the chrome stays a moment before hiding.
    pub fn update(&mut self, now_us: i64, input: ChromeInput) -> bool {
        if self.last_status != Some(input.status) {
            self.hidden_by_tap = false;
            if input.status == PlaybackStatus::Playing {
                self.last_activity_us = Some(now_us);
            }
        }
        self.last_status = Some(input.status);

        let shown = input.status != PlaybackStatus::Playing
            || input.pointer_over_chrome
            || self
                .last_activity_us
                .is_some_and(|t| now_us - t < HIDE_AFTER_US);
        self.visible = input.interacting || (shown && !self.hidden_by_tap);
        self.visible
    }

    /// The answer of the last [`update`](Self::update).
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Whether the pointer hides over the video: it does with the chrome.
    pub fn hides_pointer(&self) -> bool {
        !self.visible
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: i64 = 1_000_000;

    fn input(status: PlaybackStatus) -> ChromeInput {
        ChromeInput {
            status,
            pointer_over_chrome: false,
            interacting: false,
        }
    }

    #[test]
    fn shows_while_not_playing() {
        let mut chrome = ChromeVisibility::new();
        for status in [
            PlaybackStatus::Idle,
            PlaybackStatus::Loading,
            PlaybackStatus::Paused,
            PlaybackStatus::Ended,
            PlaybackStatus::Error,
        ] {
            assert!(chrome.update(100 * S, input(status)), "{status:?}");
        }
    }

    #[test]
    fn stays_a_moment_after_playback_starts_then_hides() {
        let mut chrome = ChromeVisibility::new();
        assert!(chrome.update(0, input(PlaybackStatus::Loading)));
        assert!(chrome.update(S, input(PlaybackStatus::Playing)));
        assert!(chrome.update(S + HIDE_AFTER_US - 1, input(PlaybackStatus::Playing)));
        assert!(!chrome.update(S + HIDE_AFTER_US, input(PlaybackStatus::Playing)));
        assert!(chrome.hides_pointer());
    }

    #[test]
    fn activity_shows_it_again_for_a_while() {
        let mut chrome = ChromeVisibility::new();
        chrome.update(0, input(PlaybackStatus::Playing));
        assert!(!chrome.update(10 * S, input(PlaybackStatus::Playing)));
        chrome.activity(10 * S);
        assert!(chrome.update(10 * S, input(PlaybackStatus::Playing)));
        assert!(!chrome.hides_pointer());
        assert!(!chrome.update(10 * S + HIDE_AFTER_US, input(PlaybackStatus::Playing)));
    }

    #[test]
    fn stays_while_the_pointer_is_over_it_or_the_user_drags() {
        let mut chrome = ChromeVisibility::new();
        chrome.update(0, input(PlaybackStatus::Playing));
        let over = ChromeInput {
            pointer_over_chrome: true,
            ..input(PlaybackStatus::Playing)
        };
        assert!(chrome.update(60 * S, over));
        let dragging = ChromeInput {
            interacting: true,
            ..input(PlaybackStatus::Playing)
        };
        assert!(chrome.update(60 * S, dragging));
        assert!(!chrome.update(60 * S, input(PlaybackStatus::Playing)));
    }

    #[test]
    fn a_tap_toggles_it_while_playing_or_paused() {
        let mut chrome = ChromeVisibility::new();
        let playing = input(PlaybackStatus::Playing);
        assert!(chrome.update(0, playing));
        chrome.toggle(S);
        assert!(!chrome.update(S, playing), "hidden at once");
        chrome.toggle(2 * S);
        assert!(chrome.update(2 * S, playing), "shown again");
        assert!(
            !chrome.update(2 * S + HIDE_AFTER_US, playing),
            "and hides on its own"
        );

        let paused = input(PlaybackStatus::Paused);
        assert!(chrome.update(60 * S, paused), "pausing shows it");
        chrome.toggle(61 * S);
        assert!(!chrome.update(61 * S, paused), "a tap hides it, paused too");
        assert!(!chrome.update(600 * S, paused));
        assert!(
            chrome.update(601 * S, input(PlaybackStatus::Ended)),
            "until the status changes"
        );
    }

    #[test]
    fn pausing_shows_it_and_resuming_restarts_the_delay() {
        let mut chrome = ChromeVisibility::new();
        chrome.update(0, input(PlaybackStatus::Playing));
        assert!(!chrome.update(10 * S, input(PlaybackStatus::Playing)));
        assert!(chrome.update(11 * S, input(PlaybackStatus::Paused)));
        assert!(chrome.update(20 * S, input(PlaybackStatus::Playing)));
        assert!(!chrome.update(20 * S + HIDE_AFTER_US, input(PlaybackStatus::Playing)));
    }
}
