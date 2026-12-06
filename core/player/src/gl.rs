//! Video into a shell's OpenGL surface, for toolkits with no native child
//! window to hand libvlc (GTK 4 on Wayland and X11).
//!
//! The shell implements [`GlSurface`] over a GL context of its own that
//! shares textures with its toolkit's, and gives it to the core in
//! [`VideoOutput::OpenGl`](crate::vlc::VideoOutput::OpenGl), as other shells
//! give a window. libvlc renders on its own thread through the callbacks
//! below into whatever framebuffer the surface binds; the shell shows the
//! result. Frames never pass through the core.

use std::ffi::{CStr, c_char, c_uint, c_void};
use std::sync::Arc;

use vlc_sys as sys;

/// Which OpenGL flavor the shell's context speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlApi {
    OpenGl,
    Gles2,
}

/// A shell's rendering target for libvlc. libvlc calls every method from
/// its video output thread, one at a time, between [`setup`](Self::setup)
/// and [`cleanup`](Self::cleanup); a surface may be set up again for the
/// next video output.
pub trait GlSurface: Send + Sync {
    fn api(&self) -> GlApi;
    /// A video output starts. False to refuse it (no video then).
    fn setup(&self) -> bool;
    /// The video output closes: release what [`resize`](Self::resize) made.
    fn cleanup(&self);
    /// Render `width` x `height` pixels from now on: make (or remake) the
    /// framebuffers and bind the one to draw into. The context is current.
    fn resize(&self, width: u32, height: u32) -> bool;
    /// Make the context current on this thread, or release it.
    fn make_current(&self, current: bool) -> bool;
    fn proc_address(&self, name: &CStr) -> *mut c_void;
    /// A frame is drawn into the bound framebuffer: show it, and bind the
    /// next one. Called with the context not current.
    fn swap(&self);
    /// How the shell tells libvlc the size it shows the video at, in
    /// pixels: libvlc then renders at that size, the video fitted in it
    /// with black around. `None` when the video output closes.
    fn set_size_reporter(&self, reporter: Option<SizeReporter>);
}

/// Tells libvlc the size the video shows at. Valid until the surface's
/// [`GlSurface::set_size_reporter`] is called again.
pub struct SizeReporter {
    report: unsafe extern "C" fn(*mut c_void, c_uint, c_uint),
    opaque: *mut c_void,
}

// SAFETY: libvlc documents report_size_change as callable from any thread.
unsafe impl Send for SizeReporter {}
// SAFETY: as above; calls are serialized by the shell (see `report`).
unsafe impl Sync for SizeReporter {}

impl SizeReporter {
    /// The surface now shows `width` x `height` pixels. Call it while
    /// holding the lock the surface keeps the reporter under, so it never
    /// runs after libvlc replaced it.
    pub fn report(&self, width: u32, height: u32) {
        // SAFETY: libvlc gave this pair, valid until it replaces it.
        unsafe { (self.report)(self.opaque, width, height) }
    }
}

/// What libvlc's callbacks reach through their opaque pointer: the surface,
/// boxed at a stable address that outlives every player using it.
pub(crate) struct GlTarget {
    surface: Arc<dyn GlSurface>,
}

impl GlTarget {
    pub(crate) fn new(surface: Arc<dyn GlSurface>) -> Box<Self> {
        Box::new(GlTarget { surface })
    }

    /// Route `player`'s video to the surface.
    ///
    /// # Safety
    /// `player` is valid, and `self` outlives it.
    pub(crate) unsafe fn attach(&self, player: *mut sys::libvlc_media_player_t) -> bool {
        let engine = match self.surface.api() {
            GlApi::OpenGl => sys::libvlc_video_engine_t::libvlc_video_engine_opengl,
            GlApi::Gles2 => sys::libvlc_video_engine_t::libvlc_video_engine_gles2,
        };
        let opaque = self as *const GlTarget as *mut c_void;
        // SAFETY: per the contract above; the callbacks match libvlc's types.
        unsafe {
            sys::libvlc_video_set_output_callbacks(
                player,
                engine,
                Some(setup),
                Some(cleanup),
                Some(set_window),
                Some(update_output),
                Some(swap),
                Some(make_current),
                Some(get_proc_address),
                None,
                None,
                opaque,
            )
        }
    }
}

/// # Safety
/// `opaque` is the `GlTarget` given to libvlc.
unsafe fn surface<'a>(opaque: *mut c_void) -> &'a dyn GlSurface {
    // SAFETY: per the contract above.
    unsafe { &*(opaque as *const GlTarget) }.surface.as_ref()
}

unsafe extern "C" fn setup(
    opaque: *mut *mut c_void,
    _cfg: *const sys::libvlc_video_setup_device_cfg_t,
    _out: *mut sys::libvlc_video_setup_device_info_t,
) -> bool {
    // SAFETY: libvlc passes our opaque pointer by reference; we keep it.
    unsafe { surface(*opaque) }.setup()
}

unsafe extern "C" fn cleanup(opaque: *mut c_void) {
    // SAFETY: libvlc passes back our opaque pointer.
    unsafe { surface(opaque) }.cleanup();
}

unsafe extern "C" fn set_window(
    opaque: *mut c_void,
    report_size_change: sys::libvlc_video_output_resize_cb,
    _mouse_move: sys::libvlc_video_output_mouse_move_cb,
    _mouse_press: sys::libvlc_video_output_mouse_press_cb,
    _mouse_release: sys::libvlc_video_output_mouse_release_cb,
    report_opaque: *mut c_void,
) {
    // The shell handles the mouse over the video, not libvlc.
    let reporter = report_size_change.map(|report| SizeReporter {
        report,
        opaque: report_opaque,
    });
    // SAFETY: libvlc passes back our opaque pointer.
    unsafe { surface(opaque) }.set_size_reporter(reporter);
}

unsafe extern "C" fn update_output(
    opaque: *mut c_void,
    cfg: *const sys::libvlc_video_render_cfg_t,
    output: *mut sys::libvlc_video_output_cfg_t,
) -> bool {
    const GL_RGBA: i32 = 0x1908;
    // SAFETY: libvlc passes valid pointers and our opaque pointer.
    let (surface, cfg, output) = unsafe { (surface(opaque), &*cfg, &mut *output) };
    if !surface.resize(cfg.width, cfg.height) {
        return false;
    }
    output.u.opengl_format = GL_RGBA;
    output.full_range = true;
    output.colorspace = sys::libvlc_video_color_space_t::libvlc_video_colorspace_BT709;
    output.primaries = sys::libvlc_video_color_primaries_t::libvlc_video_primaries_BT709;
    output.transfer = sys::libvlc_video_transfer_func_t::libvlc_video_transfer_func_SRGB;
    output.orientation = sys::libvlc_video_orient_t::libvlc_video_orient_top_left;
    true
}

unsafe extern "C" fn swap(opaque: *mut c_void) {
    // SAFETY: libvlc passes back our opaque pointer.
    unsafe { surface(opaque) }.swap();
}

unsafe extern "C" fn make_current(opaque: *mut c_void, enter: bool) -> bool {
    // SAFETY: libvlc passes back our opaque pointer.
    unsafe { surface(opaque) }.make_current(enter)
}

unsafe extern "C" fn get_proc_address(opaque: *mut c_void, name: *const c_char) -> *mut c_void {
    if name.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: libvlc passes back our opaque pointer and a C string.
    unsafe { surface(opaque).proc_address(CStr::from_ptr(name)) }
}
