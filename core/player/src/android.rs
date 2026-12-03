//! The Android video surface, for libvlc's `ANativeWindow` engine
//! (`libvlc_video_engine_anw`): no libvlcjni, no `AWindow`.
//!
//! The shell's `SurfaceView` comes and goes (rotation, Home, screen off), so
//! libvlc reads the current window each time it opens a video output, and
//! takes its own reference to it until the output closes. Detaching waits for
//! that, so a surface is never rendered to after `surfaceDestroyed` returns.

use std::ffi::c_void;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use vlc_sys as sys;

#[link(name = "android")]
unsafe extern "C" {
    fn ANativeWindow_acquire(window: *mut c_void);
    fn ANativeWindow_release(window: *mut c_void);
}

#[derive(Default)]
struct Windows {
    /// The shell's current window, with one reference of ours. 0 for none.
    current: usize,
    /// The window libvlc's video output renders to, with one reference.
    in_use: usize,
}

/// Where the shell puts its `ANativeWindow`. Shared by the shell side (JNI)
/// and the engine.
#[derive(Default)]
pub struct AndroidSurface {
    windows: Mutex<Windows>,
    released: Condvar,
}

impl AndroidSurface {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Use `window` for the next video output.
    ///
    /// # Safety
    /// `window` is a valid `ANativeWindow*` (from `ANativeWindow_fromSurface`)
    /// whose reference passes to this surface.
    pub unsafe fn attach(&self, window: *mut c_void) {
        let mut w = self.lock();
        let old = std::mem::replace(&mut w.current, window as usize);
        if old != 0 {
            // SAFETY: we owned one reference on `old`.
            unsafe { ANativeWindow_release(old as *mut c_void) };
        }
    }

    /// Forget the current window and wait up to `timeout` for libvlc's video
    /// output to let go of it. Returns false on timeout.
    pub fn detach(&self, timeout: Duration) -> bool {
        let mut w = self.lock();
        let old = std::mem::take(&mut w.current);
        if old != 0 {
            // SAFETY: we owned one reference on `old`.
            unsafe { ANativeWindow_release(old as *mut c_void) };
        }
        let (w, result) = self
            .released
            .wait_timeout_while(w, timeout, |w| w.in_use != 0)
            .unwrap_or_else(|e| e.into_inner());
        drop(w);
        !result.timed_out()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Windows> {
        self.windows.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Hand libvlc the current window. False when there is none: libvlc then
    /// gives up on this video output.
    fn take_for_output(&self) -> Option<*mut c_void> {
        let mut w = self.lock();
        if w.in_use != 0 {
            // SAFETY: libvlc's previous reference, now replaced.
            unsafe { ANativeWindow_release(w.in_use as *mut c_void) };
            w.in_use = 0;
        }
        if w.current == 0 {
            self.released.notify_all();
            return None;
        }
        // SAFETY: `current` is valid while we hold our reference.
        unsafe { ANativeWindow_acquire(w.current as *mut c_void) };
        w.in_use = w.current;
        Some(w.current as *mut c_void)
    }

    fn output_closed(&self) {
        let mut w = self.lock();
        if w.in_use != 0 {
            // SAFETY: the reference taken in take_for_output.
            unsafe { ANativeWindow_release(w.in_use as *mut c_void) };
            w.in_use = 0;
        }
        self.released.notify_all();
    }
}

impl Drop for AndroidSurface {
    fn drop(&mut self) {
        let w = self.windows.get_mut().unwrap_or_else(|e| e.into_inner());
        for window in [w.current, w.in_use] {
            if window != 0 {
                // SAFETY: references we own.
                unsafe { ANativeWindow_release(window as *mut c_void) };
            }
        }
    }
}

/// Route `player`'s video to `surface`.
///
/// # Safety
/// `player` is valid, and `surface` outlives it.
pub(crate) unsafe fn set_output(player: *mut sys::libvlc_media_player_t, surface: &AndroidSurface) {
    let opaque = surface as *const AndroidSurface as *mut c_void;
    // SAFETY: per the contract above; the other callbacks may be NULL for anw.
    unsafe {
        sys::libvlc_video_set_output_callbacks(
            player,
            sys::libvlc_video_engine_t::libvlc_video_engine_anw,
            Some(setup),
            Some(cleanup),
            None,
            Some(update_output),
            None,
            None,
            None,
            None,
            None,
            opaque,
        );
    }
}

unsafe extern "C" fn setup(
    _opaque: *mut *mut c_void,
    _cfg: *const sys::libvlc_video_setup_device_cfg_t,
    _out: *mut sys::libvlc_video_setup_device_info_t,
) -> bool {
    true
}

unsafe extern "C" fn cleanup(opaque: *mut c_void) {
    // SAFETY: the AndroidSurface given to set_output, alive while libvlc runs.
    unsafe { &*(opaque as *const AndroidSurface) }.output_closed();
}

unsafe extern "C" fn update_output(
    opaque: *mut c_void,
    _cfg: *const sys::libvlc_video_render_cfg_t,
    output: *mut sys::libvlc_video_output_cfg_t,
) -> bool {
    // SAFETY: as in cleanup; `output` is valid for writing.
    let (surface, output) = unsafe { (&*(opaque as *const AndroidSurface), &mut *output) };
    match surface.take_for_output() {
        Some(window) => {
            // anw is the union member for libvlc_video_engine_anw.
            output.u.anw.video = window;
            output.u.anw.subtitle = std::ptr::null_mut();
            true
        }
        None => false,
    }
}
