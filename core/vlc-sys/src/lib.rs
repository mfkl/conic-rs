//! Raw bindings to the pinned prebuilt libvlc 4.
//!
//! Generated from `include/vlc` (a copy of the pinned SDK headers) and
//! committed. Safe wrappers live in the `player` crate.

#![no_std]
#![allow(non_camel_case_types, non_upper_case_globals, non_snake_case)]
#![allow(clippy::all)]

mod bindings;
pub use bindings::*;

/// `LIBVLC_VERSION(maj, min, rev, extra)` from `libvlc_version.h`.
pub const fn libvlc_version(major: u32, minor: u32, revision: u32, extra: u32) -> i32 {
    ((major << 24) | (minor << 16) | (revision << 8) | extra) as i32
}

/// `LIBVLC_ABI_VERSION_INT` for the headers these bindings were generated
/// from; compare with [`libvlc_abi_version`] at runtime.
pub const LIBVLC_ABI_VERSION_INT: i32 = libvlc_version(
    LIBVLC_VERSION_MAJOR,
    LIBVLC_ABI_VERSION_MAJOR,
    LIBVLC_ABI_VERSION_MINOR,
    LIBVLC_ABI_VERSION_MICRO,
);
