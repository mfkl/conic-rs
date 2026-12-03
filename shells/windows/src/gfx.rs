//! Direct2D and DirectWrite factories and small drawing helpers. Direct2D
//! 1.0 and DirectWrite 1.0 only, which Windows 7 SP1 has.

use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1CreateFactory, ID2D1Brush, ID2D1Factory,
    ID2D1RenderTarget,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::core::{Result, w};
use windows_numerics::Vector2;

pub struct Graphics {
    pub d2d: ID2D1Factory,
    /// Elapsed time, left-aligned.
    pub time_left: IDWriteTextFormat,
    /// Length, right-aligned.
    pub time_right: IDWriteTextFormat,
    /// Media title, left-aligned.
    pub title: IDWriteTextFormat,
    /// The "10" inside the skip buttons.
    pub badge: IDWriteTextFormat,
}

impl Graphics {
    pub fn new() -> Result<Self> {
        // SAFETY: plain factory creation.
        let d2d: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        // SAFETY: plain factory creation.
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let format = |size: f32, weight: DWRITE_FONT_WEIGHT, align: DWRITE_TEXT_ALIGNMENT| {
            // SAFETY: valid strings; the format is configured before use.
            unsafe {
                let f = dwrite.CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-us"),
                )?;
                f.SetTextAlignment(align)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                Ok::<_, windows::core::Error>(f)
            }
        };
        Ok(Graphics {
            time_left: format(
                13.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            time_right: format(
                13.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            )?,
            title: format(
                14.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            badge: format(8.5, DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?,
            d2d,
        })
    }
}

pub fn color(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

pub fn rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

pub fn pt(x: f32, y: f32) -> Vector2 {
    Vector2 { x, y }
}

pub fn ellipse(center: Vector2, radius: f32) -> D2D1_ELLIPSE {
    D2D1_ELLIPSE {
        point: center,
        radiusX: radius,
        radiusY: radius,
    }
}

/// Fill a closed polygon.
pub fn fill_polygon(
    rt: &ID2D1RenderTarget,
    factory: &ID2D1Factory,
    points: &[Vector2],
    brush: &ID2D1Brush,
) -> Result<()> {
    // SAFETY: the geometry is built and closed before it is drawn.
    unsafe {
        let geometry = factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        sink.BeginFigure(points[0], D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLines(&points[1..]);
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        rt.FillGeometry(&geometry, brush, None);
    }
    Ok(())
}

/// Draw one line of text in `area`, with the format's alignment.
pub fn text(
    rt: &ID2D1RenderTarget,
    format: &IDWriteTextFormat,
    s: &str,
    area: D2D_RECT_F,
    brush: &ID2D1Brush,
) {
    let wide: Vec<u16> = s.encode_utf16().collect();
    // SAFETY: wide and the format outlive the call.
    unsafe {
        rt.DrawText(
            &wide,
            format,
            &area,
            brush,
            windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP,
            windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}
