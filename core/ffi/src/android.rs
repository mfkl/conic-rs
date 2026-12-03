//! The one hand-written JNI entry point: a `Surface` becomes an
//! `ANativeWindow` for the player whose `surface_id` the shell passes.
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
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jni_sys::{JNIEnv, jclass, jlong, jobject};
use player::android::AndroidSurface;

#[link(name = "android")]
unsafe extern "C" {
    fn ANativeWindow_fromSurface(env: *mut JNIEnv, surface: jobject) -> *mut c_void;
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
    if let Some(surface) = get(id) {
        surface.detach(timeout);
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
