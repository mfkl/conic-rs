//! Thumbnails of local media files, made by libvlc 4's thumbnailer and kept
//! as PNG files in a cache folder, so a later run (or another shell) shows
//! them at once.
//!
//! A cached file is named after the media's path, size and date and the
//! thumbnail size: a changed file gets a new thumbnail.

use std::ffi::{CString, c_char, c_void};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use vlc_sys as sys;

use crate::EngineError;
use crate::vlc::media_for_path;

/// Where in the media the picture is taken, as a fraction of its length.
const POSITION: f64 = 0.1;
/// Work on one media that takes longer than this is given up.
const TIMEOUT_US: i64 = 10_000_000;

type OnReady = Box<dyn Fn(u64, Option<PathBuf>) + Send + Sync>;

/// Makes thumbnails in the background. Dropping it cancels what is pending
/// and waits for libvlc's threads.
pub struct Thumbnailer {
    instance: *mut sys::libvlc_instance_t,
    parser: *mut sys::libvlc_parser_t,
    /// Read by libvlc's threads until the parser is destroyed.
    shared: Box<Shared>,
    cache_dir: PathBuf,
    width: u32,
    height: u32,
}

// SAFETY: the libvlc parser is thread-safe, and `shared` only holds
// thread-safe state.
unsafe impl Send for Thumbnailer {}

struct Shared {
    cbs: sys::libvlc_thumbnailer_cbs,
    on_ready: OnReady,
    /// Submitted tasks: the task's address, the caller's key, the file.
    pending: Mutex<Vec<(usize, u64, PathBuf)>>,
}

impl Thumbnailer {
    /// Thumbnails of `width` x `height` (cropped to it) go to `cache_dir`.
    /// `on_ready` gets each request's key and file, or `None` if there is no
    /// picture; it runs on a libvlc thread.
    pub fn new(
        libvlc_args: &[String],
        cache_dir: impl Into<PathBuf>,
        width: u32,
        height: u32,
        on_ready: impl Fn(u64, Option<PathBuf>) + Send + Sync + 'static,
    ) -> Result<Self, EngineError> {
        let cache_dir = cache_dir.into();
        fs::create_dir_all(&cache_dir)
            .map_err(|e| EngineError(format!("cannot create {}: {e}", cache_dir.display())))?;
        let args: Vec<CString> = libvlc_args
            .iter()
            .filter_map(|a| CString::new(a.as_str()).ok())
            .collect();
        let argv: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();
        // SAFETY: argv holds valid C strings that outlive the call.
        let instance = unsafe { sys::libvlc_new(argv.len() as i32, argv.as_ptr()) };
        if instance.is_null() {
            return Err(EngineError("libvlc_new failed".into()));
        }
        let cfg = sys::libvlc_parser_cfg {
            version: 0,
            max_parser_threads: 0,
            max_thumbnailer_threads: 2,
            timeout: TIMEOUT_US,
        };
        // SAFETY: a valid instance and configuration.
        let parser = unsafe { sys::libvlc_parser_new(instance, &cfg) };
        if parser.is_null() {
            // SAFETY: released once; nothing uses it.
            unsafe { sys::libvlc_release(instance) };
            return Err(EngineError("libvlc_parser_new failed".into()));
        }
        Ok(Thumbnailer {
            instance,
            parser,
            shared: Box::new(Shared {
                cbs: sys::libvlc_thumbnailer_cbs {
                    version: 0,
                    on_ended: Some(on_ended),
                },
                on_ready: Box::new(on_ready),
                pending: Mutex::new(Vec::new()),
            }),
            cache_dir,
            width,
            height,
        })
    }

    /// The thumbnail of `path` if it is in the cache. Otherwise it is made in
    /// the background and `on_ready` gets `key` with it, and this returns
    /// `None`.
    pub fn request(&self, key: u64, path: &Path) -> Option<PathBuf> {
        let file = self.cache_file(path)?;
        if file.is_file() {
            return Some(file);
        }
        let media = media_for_path(path);
        if media.is_null() {
            (self.shared.on_ready)(key, None);
            return None;
        }
        // SAFETY: all-zero is a valid request (no seek, ARGB, no hw decoding)
        // that the fields below complete.
        let mut req: sys::libvlc_thumbnailer_request_t = unsafe { std::mem::zeroed() };
        req.version = 0;
        req.media = media;
        req.width = self.width;
        req.height = self.height;
        req.crop = true;
        req.type_ = sys::libvlc_picture_type_t::libvlc_picture_Png;
        req.seek.type_ = sys::libvlc_thumbnailer_seek_type_t::libvlc_thumbnailer_seek_pos;
        req.seek.value.pos = POSITION;
        req.seek.speed = sys::libvlc_thumbnailer_seek_speed_t::libvlc_media_thumbnail_seek_fast;
        let opaque = &*self.shared as *const Shared as *mut c_void;
        // SAFETY: a valid parser, request and callbacks; `shared` outlives
        // the parser. The task holds the media, so ours goes.
        let task = unsafe {
            let task =
                sys::libvlc_parser_task_new_thumbnail(self.parser, &req, &self.shared.cbs, opaque);
            sys::libvlc_media_release(media);
            task
        };
        if task.is_null() {
            (self.shared.on_ready)(key, None);
            return None;
        }
        // Known before submitting: the callback may run before submit returns.
        self.shared
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((task as usize, key, file));
        // SAFETY: a task of this parser, not submitted yet.
        if unsafe { sys::libvlc_parser_submit(self.parser, task) } != 0 {
            self.shared
                .pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|p| p.0 != task as usize);
            // SAFETY: never submitted, so no callback holds it.
            unsafe { sys::libvlc_parser_task_release(task) };
            (self.shared.on_ready)(key, None);
        }
        None
    }

    /// Cancel every pending request; each still gets its `on_ready(key, None)`.
    pub fn cancel_all(&self) {
        // SAFETY: a valid parser; null means every task.
        unsafe { sys::libvlc_parser_cancel_request(self.parser, std::ptr::null_mut()) };
    }

    fn cache_file(&self, path: &Path) -> Option<PathBuf> {
        let meta = fs::metadata(path).ok()?;
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        let mut key = Fnv::new();
        key.write(path.to_string_lossy().as_bytes());
        key.write(&meta.len().to_le_bytes());
        key.write(&modified.to_le_bytes());
        key.write(&self.width.to_le_bytes());
        key.write(&self.height.to_le_bytes());
        Some(self.cache_dir.join(format!("{:016x}.png", key.0)))
    }
}

impl Drop for Thumbnailer {
    fn drop(&mut self) {
        // SAFETY: destroying the parser cancels its tasks, runs their
        // callbacks and joins its threads, so nothing reads `shared` after.
        unsafe {
            sys::libvlc_parser_destroy(self.parser);
            sys::libvlc_release(self.instance);
        }
    }
}

unsafe extern "C" fn on_ended(
    opaque: *mut c_void,
    task: *mut sys::libvlc_parser_task,
    picture: *mut sys::libvlc_picture_t,
) {
    // SAFETY: opaque is the Shared the request was made with; it outlives
    // the parser.
    let shared = unsafe { &*(opaque as *const Shared) };
    let found = {
        let mut pending = shared.pending.lock().unwrap_or_else(|e| e.into_inner());
        let at = pending.iter().position(|p| p.0 == task as usize);
        at.map(|i| pending.swap_remove(i))
    };
    // SAFETY: allowed from this callback; the task is not used after.
    unsafe { sys::libvlc_parser_task_release(task) };
    let Some((_, key, file)) = found else { return };
    // SAFETY: the picture is valid during this callback.
    let saved = !picture.is_null() && unsafe { save(picture, &file) };
    (shared.on_ready)(key, saved.then_some(file));
}

/// Write the picture beside `file`, then rename it into place, so a reader
/// never sees half a file.
unsafe fn save(picture: *mut sys::libvlc_picture_t, file: &Path) -> bool {
    let temp = file.with_extension("tmp");
    let Some(Ok(c_temp)) = temp.to_str().map(CString::new) else {
        return false;
    };
    // SAFETY: a valid picture and C string.
    if unsafe { sys::libvlc_picture_save(picture, c_temp.as_ptr()) } != 0 {
        return false;
    }
    fs::rename(&temp, file).is_ok()
}

/// FNV-1a: a hash that stays the same across Rust versions, for file names.
struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }

    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= u64::from(*b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}
