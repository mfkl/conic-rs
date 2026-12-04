//! Presenters for the desktop shells (Windows, Linux, macOS).

pub mod chrome;
pub mod labels;
pub mod navigation;

pub use chrome::{ChromeInput, ChromeVisibility, HIDE_AFTER_US};
pub use navigation::{Navigator, Screen};
