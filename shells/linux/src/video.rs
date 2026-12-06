//! Video in GTK 4: libvlc renders through its OpenGL callbacks, on its own
//! thread, into textures of a GL context that shares them with GTK's; a
//! `GtkGLArea` copies the latest one into its own framebuffer.
//!
//! GTK 4 has no child windows to give libvlc, on Wayland or X11, so the
//! core gets this [`GlVideo`] as its surface ([`VideoOutput::OpenGl`]).
//! Frames go from libvlc to GTK on the GPU; they never pass through the
//! core.
//!
//! Three textures turn: libvlc draws into `render`, `ready` holds the
//! newest finished frame, and the GL area shows `display`. A fence made
//! when libvlc finishes a frame makes the GL area wait for it on the GPU.
//!
//! libvlc's context is a GDK context made current on libvlc's thread with
//! EGL directly (GDK's own `make_current` belongs to the main thread). So
//! video needs GDK on EGL: always on Wayland, and the default on X11.
//!
//! [`VideoOutput::OpenGl`]: player::vlc::VideoOutput::OpenGl

use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once};

use gtk::prelude::*;
use player::gl::{GlApi, GlSurface, SizeReporter};

type EglDisplay = *mut c_void;
type EglContext = *mut c_void;
type EglSurface = *mut c_void;

#[link(name = "EGL")]
unsafe extern "C" {
    fn eglGetCurrentDisplay() -> EglDisplay;
    fn eglGetCurrentContext() -> EglContext;
    fn eglGetCurrentSurface(which: i32) -> EglSurface;
    fn eglMakeCurrent(dpy: EglDisplay, draw: EglSurface, read: EglSurface, ctx: EglContext) -> u32;
    fn eglGetProcAddress(name: *const c_char) -> *mut c_void;
}

const EGL_DRAW: i32 = 0x3059;
const EGL_READ: i32 = 0x305A;

fn proc_address(name: &CStr) -> *mut c_void {
    // SAFETY: a valid C string; EGL returns null for unknown names.
    unsafe { eglGetProcAddress(name.as_ptr()) }
}

/// Load the GL functions this file calls, once, through EGL (they are the
/// same entry points in every context of the process).
fn load_gl() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        gl::load_with(|name| {
            CString::new(name).map_or(std::ptr::null(), |n| proc_address(&n) as *const c_void)
        });
    });
}

/// GDK's handles for libvlc's context.
#[derive(Clone, Copy)]
struct Egl {
    display: EglDisplay,
    context: EglContext,
    draw: EglSurface,
    read: EglSurface,
}

// SAFETY: EGL handles are process-wide; EGL lets any thread make the
// context current, one thread at a time (see `GlVideo::bind`).
unsafe impl Send for Egl {}
// SAFETY: as above; the handles are only read.
unsafe impl Sync for Egl {}

#[derive(Default)]
struct Frames {
    width: i32,
    height: i32,
    textures: [u32; 3],
    /// Framebuffers of libvlc's context, one per texture.
    fbos: [u32; 3],
    render: usize,
    ready: usize,
    display: usize,
    /// `ready` holds a frame the GL area has not shown yet.
    fresh: bool,
    /// Signalled when the frame in `ready` is drawn.
    ready_fence: Option<gl::types::GLsync>,
    /// Made when libvlc released the context after drawing into `render`.
    render_fence: Option<gl::types::GLsync>,
    /// Fences never waited on, deleted by libvlc's thread.
    stale: Vec<gl::types::GLsync>,
    /// A video output is open and has drawn at least once.
    showing: bool,
}

// SAFETY: GLsync handles are plain GL object names, usable from any thread
// with a sharing context current.
unsafe impl Send for Frames {}

/// The surface the core hands libvlc: implements libvlc's side (on its
/// video thread) and the GL area's side (on the main thread).
pub struct GlVideo {
    egl: Option<Egl>,
    api: GlApi,
    frames: Mutex<Frames>,
    reporter: Mutex<Option<SizeReporter>>,
    /// The GL area's size in pixels.
    size: Mutex<(u32, u32)>,
    /// libvlc gave a new reporter: tell it the size, from the main thread.
    report_pending: AtomicBool,
    /// A new frame or the end of video: the GL area must draw.
    dirty: AtomicBool,
}

impl GlVideo {
    /// Make libvlc's context, sharing with GDK's. Main thread, once a
    /// display is open. Without EGL the surface refuses every video
    /// output, and media play without video.
    pub fn new(display: &gtk::gdk::Display) -> Arc<Self> {
        let (egl, api) = match make_context(display) {
            Ok(made) => (Some(made.0), made.1),
            Err(e) => {
                eprintln!("conic: no video: {e}");
                (None, GlApi::OpenGl)
            }
        };
        load_gl();
        Arc::new(GlVideo {
            egl,
            api,
            frames: Mutex::new(Frames::default()),
            reporter: Mutex::new(None),
            size: Mutex::new((0, 0)),
            report_pending: AtomicBool::new(false),
            dirty: AtomicBool::new(false),
        })
    }

    fn frames(&self) -> MutexGuard<'_, Frames> {
        self.frames.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn current(&self) -> bool {
        // SAFETY: plain query.
        self.egl
            .is_some_and(|egl| unsafe { eglGetCurrentContext() } == egl.context)
    }

    fn bind(&self, current: bool) -> bool {
        let Some(egl) = self.egl else {
            return false;
        };
        // SAFETY: GDK's display and context, used by this thread only while
        // libvlc renders (GDK never makes this context current itself).
        let ok = unsafe {
            if current {
                eglMakeCurrent(egl.display, egl.draw, egl.read, egl.context)
            } else {
                eglMakeCurrent(
                    egl.display,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            }
        };
        ok != 0
    }

    /// Run `f` with libvlc's context current on this (libvlc's) thread.
    fn with_context(&self, f: impl FnOnce()) {
        if self.current() {
            f();
        } else if self.bind(true) {
            f();
            self.bind(false);
        }
    }

    /// libvlc has drawn a frame of the open video output.
    pub fn has_frame(&self) -> bool {
        self.frames().showing
    }

    /// The GL area's size in pixels changed (main thread).
    pub fn set_size(&self, width: u32, height: u32) {
        *self.size.lock().unwrap_or_else(|e| e.into_inner()) = (width, height);
        self.report_size();
    }

    fn report_size(&self) {
        let (w, h) = *self.size.lock().unwrap_or_else(|e| e.into_inner());
        if w == 0 || h == 0 {
            return;
        }
        let reporter = self.reporter.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(reporter) = reporter.as_ref() {
            reporter.report(w, h);
        }
    }

    /// On each frame clock tick (main thread): whether the GL area must
    /// draw again. Also tells a new video output the size.
    pub fn tick(&self) -> bool {
        if self.report_pending.swap(false, Ordering::AcqRel) {
            self.report_size();
        }
        self.dirty.swap(false, Ordering::AcqRel)
    }

    /// Draw the newest frame into the GL area's framebuffer, or black
    /// (main thread, the GL area's context current).
    pub fn draw(&self, area: &AreaGl, width: i32, height: i32) {
        // SAFETY: GL calls with the GL area's context current; the
        // textures are shared with libvlc's context, and the lock keeps
        // libvlc from deleting them meanwhile.
        unsafe {
            gl::Viewport(0, 0, width, height);
            gl::ClearColor(0.0, 0.0, 0.0, 1.0);
            gl::Clear(gl::COLOR_BUFFER_BIT);
            let mut f = self.frames();
            if !f.showing {
                return;
            }
            if f.fresh {
                let (ready, display) = (f.ready, f.display);
                f.ready = display;
                f.display = ready;
                f.fresh = false;
                if let Some(fence) = f.ready_fence.take() {
                    gl::WaitSync(fence, 0, gl::TIMEOUT_IGNORED);
                    gl::DeleteSync(fence);
                }
            }
            let mut target = 0;
            gl::GetIntegerv(gl::DRAW_FRAMEBUFFER_BINDING, &mut target);
            gl::BindFramebuffer(gl::READ_FRAMEBUFFER, area.read_fbo);
            gl::FramebufferTexture2D(
                gl::READ_FRAMEBUFFER,
                gl::COLOR_ATTACHMENT0,
                gl::TEXTURE_2D,
                f.textures[f.display],
                0,
            );
            gl::BlitFramebuffer(
                0,
                0,
                f.width,
                f.height,
                0,
                0,
                width,
                height,
                gl::COLOR_BUFFER_BIT,
                gl::LINEAR,
            );
            gl::FramebufferTexture2D(
                gl::READ_FRAMEBUFFER,
                gl::COLOR_ATTACHMENT0,
                gl::TEXTURE_2D,
                0,
                0,
            );
            gl::BindFramebuffer(gl::FRAMEBUFFER, target as u32);
        }
    }

    /// libvlc's thread, its context current.
    fn delete_targets(f: &mut Frames) {
        // SAFETY: names this context made; 0 is ignored by GL.
        unsafe {
            gl::DeleteFramebuffers(3, f.fbos.as_ptr());
            gl::DeleteTextures(3, f.textures.as_ptr());
            for fence in f
                .stale
                .drain(..)
                .chain(f.ready_fence.take())
                .chain(f.render_fence.take())
            {
                gl::DeleteSync(fence);
            }
        }
        f.fbos = [0; 3];
        f.textures = [0; 3];
        f.showing = false;
        f.fresh = false;
    }
}

impl GlSurface for GlVideo {
    fn api(&self) -> GlApi {
        self.api
    }

    fn setup(&self) -> bool {
        self.egl.is_some()
    }

    fn cleanup(&self) {
        self.with_context(|| Self::delete_targets(&mut self.frames()));
        let mut f = self.frames();
        f.showing = false;
        drop(f);
        self.dirty.store(true, Ordering::Release);
    }

    fn resize(&self, width: u32, height: u32) -> bool {
        let (Ok(w), Ok(h)) = (i32::try_from(width), i32::try_from(height)) else {
            return false;
        };
        let mut ok = false;
        self.with_context(|| {
            let mut f = self.frames();
            Self::delete_targets(&mut f);
            // SAFETY: libvlc's context is current; the out arrays hold 3.
            unsafe {
                gl::GenTextures(3, f.textures.as_mut_ptr());
                gl::GenFramebuffers(3, f.fbos.as_mut_ptr());
                for i in 0..3 {
                    gl::BindTexture(gl::TEXTURE_2D, f.textures[i]);
                    gl::TexImage2D(
                        gl::TEXTURE_2D,
                        0,
                        gl::RGBA8 as i32,
                        w,
                        h,
                        0,
                        gl::RGBA,
                        gl::UNSIGNED_BYTE,
                        std::ptr::null(),
                    );
                    gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::LINEAR as i32);
                    gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::LINEAR as i32);
                    gl::BindFramebuffer(gl::FRAMEBUFFER, f.fbos[i]);
                    gl::FramebufferTexture2D(
                        gl::FRAMEBUFFER,
                        gl::COLOR_ATTACHMENT0,
                        gl::TEXTURE_2D,
                        f.textures[i],
                        0,
                    );
                }
                gl::BindTexture(gl::TEXTURE_2D, 0);
                ok = gl::CheckFramebufferStatus(gl::FRAMEBUFFER) == gl::FRAMEBUFFER_COMPLETE;
                gl::BindFramebuffer(gl::FRAMEBUFFER, f.fbos[f.render]);
            }
            f.width = w;
            f.height = h;
        });
        ok
    }

    fn make_current(&self, current: bool) -> bool {
        if current {
            if !self.bind(true) {
                return false;
            }
            let mut f = self.frames();
            // SAFETY: libvlc's context is current.
            unsafe {
                for fence in f.stale.drain(..) {
                    gl::DeleteSync(fence);
                }
                // libvlc draws into whatever framebuffer is bound.
                gl::BindFramebuffer(gl::FRAMEBUFFER, f.fbos[f.render]);
            }
            true
        } else {
            {
                let mut f = self.frames();
                // SAFETY: libvlc's context is still current.
                unsafe {
                    let fence = gl::FenceSync(gl::SYNC_GPU_COMMANDS_COMPLETE, 0);
                    gl::Flush();
                    if let Some(old) = f.render_fence.replace(fence) {
                        f.stale.push(old);
                    }
                }
            }
            self.bind(false)
        }
    }

    fn proc_address(&self, name: &CStr) -> *mut c_void {
        proc_address(name)
    }

    fn swap(&self) {
        let mut f = self.frames();
        let (render, ready) = (f.render, f.ready);
        f.render = ready;
        f.ready = render;
        let fence = f.render_fence.take();
        if let Some(old) = std::mem::replace(&mut f.ready_fence, fence) {
            f.stale.push(old);
        }
        f.fresh = true;
        f.showing = true;
        drop(f);
        self.dirty.store(true, Ordering::Release);
    }

    fn set_size_reporter(&self, reporter: Option<SizeReporter>) {
        let report = reporter.is_some();
        *self.reporter.lock().unwrap_or_else(|e| e.into_inner()) = reporter;
        if report {
            // Not from here: libvlc may hold locks the report takes.
            self.report_pending.store(true, Ordering::Release);
        }
    }
}

/// The GL area's own GL objects.
#[derive(Default)]
pub struct AreaGl {
    read_fbo: u32,
}

impl AreaGl {
    /// The GL area's context is current.
    pub fn new() -> Self {
        let mut read_fbo = 0;
        // SAFETY: the GL area's context is current; one name out.
        unsafe { gl::GenFramebuffers(1, &mut read_fbo) };
        AreaGl { read_fbo }
    }

    /// The GL area's context is current.
    pub fn delete(&mut self) {
        // SAFETY: a name this context made, or 0.
        unsafe { gl::DeleteFramebuffers(1, &self.read_fbo) };
        self.read_fbo = 0;
    }
}

fn make_context(display: &gtk::gdk::Display) -> Result<(Egl, GlApi), String> {
    let context = display
        .create_gl_context()
        .map_err(|e| format!("cannot make a GL context: {e}"))?;
    context
        .realize()
        .map_err(|e| format!("cannot make a GL context: {e}"))?;
    context.make_current();
    // SAFETY: plain queries of what GDK just made current.
    let egl = unsafe {
        Egl {
            display: eglGetCurrentDisplay(),
            context: eglGetCurrentContext(),
            draw: eglGetCurrentSurface(EGL_DRAW),
            read: eglGetCurrentSurface(EGL_READ),
        }
    };
    gtk::gdk::GLContext::clear_current();
    if egl.context.is_null() {
        return Err("GDK does not use EGL (GDK_DEBUG=gl-glx?)".into());
    }
    let api = if context.api().contains(gtk::gdk::GLAPI::GLES) {
        GlApi::Gles2
    } else {
        GlApi::OpenGl
    };
    // libvlc's context must outlive the process's video: GDK keeps none
    // alive for us, so this one is leaked on purpose.
    std::mem::forget(context);
    Ok((egl, api))
}
