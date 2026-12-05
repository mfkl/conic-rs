//! Direct2D and DirectWrite factories and small drawing helpers. Direct2D
//! 1.0 and DirectWrite 1.0 only, which Windows 7 SP1 has.

use std::cell::RefCell;
use std::collections::HashMap;

use icons::{Cap, Command, Icon, Join, Layer};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_F, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_FILL_MODE_ALTERNATE, D2D1_FILL_MODE_WINDING,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE,
    D2D1_CAP_STYLE_FLAT, D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_SQUARE, D2D1_DASH_STYLE_SOLID,
    D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_LINE_JOIN_BEVEL, D2D1_LINE_JOIN_MITER,
    D2D1_LINE_JOIN_ROUND, D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE, D2D1CreateFactory, ID2D1Brush, ID2D1Factory,
    ID2D1PathGeometry, ID2D1RenderTarget, ID2D1StrokeStyle,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory,
    IDWriteFactory, IDWriteTextFormat,
};
use windows::core::{Result, w};
use windows_numerics::{Matrix3x2, Vector2};

pub struct Graphics {
    pub d2d: ID2D1Factory,
    /// Elapsed time, left-aligned.
    pub time_left: IDWriteTextFormat,
    /// Length, right-aligned.
    pub time_right: IDWriteTextFormat,
    /// Media title, left-aligned.
    pub title: IDWriteTextFormat,
    /// Icon layers made into geometry once, by layer.
    icons: RefCell<HashMap<LayerKey, (ID2D1PathGeometry, ID2D1StrokeStyle)>>,
}

/// A layer's identity: its static path data and how it is drawn.
type LayerKey = (usize, u8, u8, bool);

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
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            time_right: format(
                13.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            )?,
            title: format(
                16.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            d2d,
            icons: RefCell::default(),
        })
    }

    /// Draw a 24 x 24 icon scaled into `area`, in `brush`'s color.
    pub fn icon(&self, rt: &ID2D1RenderTarget, icon: &Icon, area: D2D_RECT_F, brush: &ID2D1Brush) {
        let scale = (area.right - area.left) / icons::SIZE;
        let mut previous = Matrix3x2::default();
        // SAFETY: drawing inside the caller's BeginDraw/EndDraw; the
        // transform is put back.
        unsafe {
            rt.GetTransform(&mut previous);
            let place = Matrix3x2 {
                m11: scale,
                m12: 0.0,
                m21: 0.0,
                m22: scale,
                m31: area.left,
                m32: area.top,
            };
            // Placed in the area, then as the target was.
            rt.SetTransform(&(place * previous));
            for layer in icon.layers {
                let Some((geometry, stroke)) = self.layer(layer) else {
                    continue;
                };
                if layer.fill {
                    rt.FillGeometry(&geometry, brush, None);
                }
                if layer.stroke > 0.0 {
                    rt.DrawGeometry(&geometry, brush, layer.stroke, &stroke);
                }
            }
            rt.SetTransform(&previous);
        }
    }

    fn layer(&self, layer: &Layer) -> Option<(ID2D1PathGeometry, ID2D1StrokeStyle)> {
        let key = (
            layer.data.as_ptr() as usize,
            layer.cap as u8,
            layer.join as u8,
            layer.even_odd,
        );
        if let Some(cached) = self.icons.borrow().get(&key) {
            return Some(cached.clone());
        }
        let made = self.make_layer(layer).ok()?;
        self.icons.borrow_mut().insert(key, made.clone());
        Some(made)
    }

    fn make_layer(&self, layer: &Layer) -> Result<(ID2D1PathGeometry, ID2D1StrokeStyle)> {
        // SAFETY: the geometry is built and closed before it is used.
        unsafe {
            let geometry = self.d2d.CreatePathGeometry()?;
            let sink = geometry.Open()?;
            sink.SetFillMode(if layer.even_odd {
                D2D1_FILL_MODE_ALTERNATE
            } else {
                D2D1_FILL_MODE_WINDING
            });
            let mut open = false;
            for command in layer.commands() {
                match command {
                    Command::MoveTo { to } => {
                        if open {
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                        sink.BeginFigure(pt(to.x, to.y), D2D1_FIGURE_BEGIN_FILLED);
                        open = true;
                    }
                    Command::LineTo { to } => sink.AddLine(pt(to.x, to.y)),
                    Command::CubicTo { c1, c2, to } => sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: pt(c1.x, c1.y),
                        point2: pt(c2.x, c2.y),
                        point3: pt(to.x, to.y),
                    }),
                    Command::ArcTo {
                        radius,
                        rotation,
                        large_arc,
                        sweep,
                        to,
                    } => sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: pt(to.x, to.y),
                        size: D2D_SIZE_F {
                            width: radius.x,
                            height: radius.y,
                        },
                        rotationAngle: rotation,
                        // SVG's sweep flag 1 turns the positive way: clockwise
                        // with y down.
                        sweepDirection: if sweep {
                            D2D1_SWEEP_DIRECTION_CLOCKWISE
                        } else {
                            D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                        },
                        arcSize: if large_arc {
                            D2D1_ARC_SIZE_LARGE
                        } else {
                            D2D1_ARC_SIZE_SMALL
                        },
                    }),
                    Command::Close => {
                        if open {
                            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        }
                        open = false;
                    }
                }
            }
            if open {
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            sink.Close()?;

            let cap: D2D1_CAP_STYLE = match layer.cap {
                Cap::Round => D2D1_CAP_STYLE_ROUND,
                Cap::Flat => D2D1_CAP_STYLE_FLAT,
                Cap::Square => D2D1_CAP_STYLE_SQUARE,
            };
            let properties = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: cap,
                endCap: cap,
                dashCap: cap,
                lineJoin: match layer.join {
                    Join::Round => D2D1_LINE_JOIN_ROUND,
                    Join::Miter => D2D1_LINE_JOIN_MITER,
                    Join::Bevel => D2D1_LINE_JOIN_BEVEL,
                },
                miterLimit: 4.0,
                dashStyle: D2D1_DASH_STYLE_SOLID,
                dashOffset: 0.0,
            };
            let stroke = self.d2d.CreateStrokeStyle(&properties, None)?;
            Ok((geometry, stroke))
        }
    }
}

pub const fn color(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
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
