//! Presenters for the desktop shells (Windows, Linux, macOS).

pub mod keys;
pub mod labels;
pub mod navigation;

pub use keys::{Key, KeyAction, KeyContext, Modifiers, key_action};
pub use navigation::{Navigator, Screen};
