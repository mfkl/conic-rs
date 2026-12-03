//! A surface for a layered window whose every pixel, transparency included,
//! Direct2D draws: chrome that floats over the video. Direct2D renders into a
//! top-down 32-bit DIB through a DC render target, and UpdateLayeredWindow
//! puts it on screen with per-pixel alpha. Windows 7 and later.
//!
//! Ported from Conic's `LayeredWindow` (Conic.Win32).

use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, ID2D1DCRenderTarget, ID2D1Factory, ID2D1RenderTarget,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HBITMAP,
    HDC, HGDIOBJ, ReleaseDC, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow};
use windows::core::Result;

const D2DERR_RECREATE_TARGET: i32 = 0x8899000C_u32 as i32;

#[derive(Default)]
pub struct LayeredSurface {
    target: Option<ID2D1DCRenderTarget>,
    memory: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    size: (i32, i32),
}

impl LayeredSurface {
    /// Draw with `draw` (in DIPs at `dpi`) and show the result at the
    /// window's place, in screen pixels.
    #[allow(clippy::too_many_arguments)]
    pub fn present(
        &mut self,
        factory: &ID2D1Factory,
        hwnd: HWND,
        bounds: RECT,
        dpi: f32,
        draw: impl FnOnce(&ID2D1RenderTarget),
    ) -> Result<()> {
        let (w, h) = (bounds.right - bounds.left, bounds.bottom - bounds.top);
        if w <= 0 || h <= 0 {
            return Ok(());
        }
        // SAFETY: GDI and Direct2D calls on objects this surface owns; the
        // screen DC is released below.
        unsafe {
            let screen = GetDC(None);
            let result = self.render(
                factory,
                hwnd,
                screen,
                bounds.left,
                bounds.top,
                w,
                h,
                dpi,
                draw,
            );
            ReleaseDC(None, screen);
            result
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn render(
        &mut self,
        factory: &ID2D1Factory,
        hwnd: HWND,
        screen: HDC,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        dpi: f32,
        draw: impl FnOnce(&ID2D1RenderTarget),
    ) -> Result<()> {
        // SAFETY: see present.
        unsafe {
            self.ensure(factory, screen, w, h)?;
            let target = self.target.as_ref().expect("ensured");
            target.BindDC(
                self.memory,
                &RECT {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: h,
                },
            )?;
            target.SetDpi(dpi, dpi);
            target.BeginDraw();
            target.Clear(Some(&crate::gfx::color(0.0, 0.0, 0.0, 0.0)));
            draw(target);
            if let Err(e) = target.EndDraw(None, None) {
                if e.code().0 == D2DERR_RECREATE_TARGET {
                    self.target = None;
                    return Ok(());
                }
                return Err(e);
            }
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                hwnd,
                Some(screen),
                Some(&POINT { x, y }),
                Some(&SIZE { cx: w, cy: h }),
                Some(self.memory),
                Some(&POINT { x: 0, y: 0 }),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
    }

    unsafe fn ensure(&mut self, factory: &ID2D1Factory, screen: HDC, w: i32, h: i32) -> Result<()> {
        // SAFETY: see present.
        unsafe {
            if self.target.is_none() {
                let properties = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 0.0,
                    dpiY: 0.0,
                    usage: D2D1_RENDER_TARGET_USAGE_NONE,
                    minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
                };
                self.target = Some(factory.CreateDCRenderTarget(&properties)?);
            }
            if self.memory.is_invalid() {
                self.memory = CreateCompatibleDC(Some(screen));
            }
            if !self.bitmap.is_invalid() && self.size == (w, h) {
                return Ok(());
            }
            self.release_bitmap();
            // A top-down 32-bit bitmap: the premultiplied BGRA layered
            // windows take.
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            self.bitmap =
                CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            self.previous = SelectObject(self.memory, self.bitmap.into());
            self.size = (w, h);
            Ok(())
        }
    }

    fn release_bitmap(&mut self) {
        if !self.bitmap.is_invalid() {
            // SAFETY: the bitmap is ours and selected into our DC.
            unsafe {
                SelectObject(self.memory, self.previous);
                let _ = DeleteObject(self.bitmap.into());
            }
            self.bitmap = HBITMAP::default();
        }
    }
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
        self.release_bitmap();
        if !self.memory.is_invalid() {
            // SAFETY: the DC is ours.
            unsafe {
                let _ = DeleteDC(self.memory);
            }
        }
    }
}
