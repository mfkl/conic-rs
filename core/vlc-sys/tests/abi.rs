//! The libvlc that gets loaded is the one the bindings were generated from.

use std::ffi::CStr;

use vlc_sys as sys;

#[test]
fn loaded_libvlc_matches_the_bindings_abi() {
    // SAFETY: no preconditions.
    let loaded = unsafe { sys::libvlc_abi_version() };
    assert_eq!(
        loaded,
        sys::LIBVLC_ABI_VERSION_INT,
        "libvlc ABI {loaded:#x}, bindings expect {:#x}",
        sys::LIBVLC_ABI_VERSION_INT
    );
}

#[test]
fn an_instance_can_be_created_and_released() {
    // SAFETY: a valid empty argv; the instance is released once.
    unsafe {
        let instance = sys::libvlc_new(0, std::ptr::null());
        assert!(
            !instance.is_null(),
            "libvlc_new failed: are the plugins next to libvlccore.dll?"
        );
        let version = CStr::from_ptr(sys::libvlc_get_version()).to_string_lossy();
        assert!(
            version.starts_with("4."),
            "unexpected libvlc version {version}"
        );
        sys::libvlc_release(instance);
    }
}
