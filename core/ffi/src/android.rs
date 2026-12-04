//! The one hand-written JNI entry point: a `Surface` becomes an
//! `ANativeWindow` for the player whose `surface_id` the shell passes.
//!
//! Loading the library also installs the panic hook ([`JNI_OnLoad`]): a Rust
//! panic, on any thread, becomes a native crash Android reports with the
//! panic message and the native stack, which the unstripped libraries
//! symbolize (`ndk-stack`, or the Play Console's native debug symbols).
//!
//! Kotlin side (package org.videolan.conic.core):
//!
//! ```kotlin
//! object VideoSurfaces {
//!     init { System.loadLibrary("conic_ffi") }
//!     @JvmStatic external fun nativeAttach(surfaceId: Long, surface: Surface)
//! }
//! ```

use std::collections::BTreeMap;
use std::ffi::{CString, c_char, c_int, c_void};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use jni_sys::{JNI_VERSION_1_6, JNIEnv, JavaVM, jclass, jint, jlong, jobject};
use player::android::AndroidSurface;

#[link(name = "android")]
unsafe extern "C" {
    fn ANativeWindow_fromSurface(env: *mut JNIEnv, surface: jobject) -> *mut c_void;
}

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    fn android_set_abort_message(msg: *const c_char);
}

const ANDROID_LOG_WARN: c_int = 5;
const ANDROID_LOG_FATAL: c_int = 7;

fn log_warn(text: &str) {
    let (tag, text) = (c_string("conic"), c_string(text));
    // SAFETY: valid NUL-terminated strings, alive for the call.
    unsafe { __android_log_write(ANDROID_LOG_WARN, tag.as_ptr(), text.as_ptr()) };
}

fn c_string(text: &str) -> CString {
    CString::new(text.replace('\0', " ")).unwrap_or_default()
}

/// Runs when `System.loadLibrary("conic_ffi")` loads the core.
///
/// # Safety
/// Called once by the JVM.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JNI_OnLoad(_vm: *mut JavaVM, _reserved: *mut c_void) -> jint {
    install_panic_hook();
    JNI_VERSION_1_6
}

/// Make every panic abort the process once it is logged. Without it, a panic
/// in a call from Kotlin reaches Kotlin as an exception with no Rust frames,
/// and a panic on a core thread (the player's) only ends that thread: the
/// app goes on, silently broken.
fn install_panic_hook() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            let thread = std::thread::current();
            let message = format!(
                "Rust panic on thread '{}': {info}",
                thread.name().unwrap_or("unnamed")
            );
            let backtrace = std::backtrace::Backtrace::force_capture();
            let tag = c_string("conic");
            let text = c_string(&format!("{message}\n{backtrace}"));
            let abort_message = c_string(&message);
            // SAFETY: valid NUL-terminated strings, alive for the calls.
            unsafe {
                __android_log_write(ANDROID_LOG_FATAL, tag.as_ptr(), text.as_ptr());
                android_set_abort_message(abort_message.as_ptr());
            }
            std::process::abort();
        }));
    });
}

/// The surfaces of live sessions, by id: the JNI side finds them here.
struct Registry {
    last_id: u64,
    surfaces: BTreeMap<u64, Arc<AndroidSurface>>,
}

static SURFACES: Mutex<Registry> = Mutex::new(Registry {
    last_id: 0,
    surfaces: BTreeMap::new(),
});

fn registry() -> std::sync::MutexGuard<'static, Registry> {
    SURFACES.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn register() -> (u64, Arc<AndroidSurface>) {
    let mut r = registry();
    r.last_id += 1;
    let id = r.last_id;
    let surface = AndroidSurface::new();
    r.surfaces.insert(id, surface.clone());
    (id, surface)
}

pub(crate) fn unregister(id: u64) {
    registry().surfaces.remove(&id);
}

fn get(id: u64) -> Option<Arc<AndroidSurface>> {
    registry().surfaces.get(&id).cloned()
}

pub(crate) fn detach(id: u64, timeout: Duration) {
    if let Some(surface) = get(id)
        && !surface.detach(timeout)
    {
        // libvlc may still render to a surface Android is destroying.
        log_warn(&format!(
            "the video output kept the surface past {timeout:?}"
        ));
    }
}

/// `VideoSurfaces.nativeAttach(surfaceId, surface)`.
///
/// # Safety
/// Called by the JVM with a valid env and a `android.view.Surface`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_org_videolan_conic_core_VideoSurfaces_nativeAttach(
    env: *mut JNIEnv,
    _class: jclass,
    surface_id: jlong,
    surface: jobject,
) {
    let Some(slot) = get(surface_id as u64) else {
        return;
    };
    // SAFETY: per the contract above; returns a window with one reference.
    let window = unsafe { ANativeWindow_fromSurface(env, surface) };
    if !window.is_null() {
        // SAFETY: the reference passes to the slot.
        unsafe { slot.attach(window) };
    }
}
