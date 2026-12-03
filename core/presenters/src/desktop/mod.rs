//! Presenters for the desktop shells (Windows, Linux, macOS).

pub mod chrome;
pub mod labels;

pub use chrome::{ChromeInput, ChromeVisibility, HIDE_AFTER_US};
