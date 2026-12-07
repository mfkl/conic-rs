//! What the two overlays over the video share: the view they draw from,
//! and the drawing of buttons and sliders, after Conic's `ControlBar`.
//! Coordinates are DIPs; the layered surface scales them.

use presenters::PlayerScreenState;
use presenters::overlay::{self, Controls, Drag, Hit, Part, Rect};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F, D2D1_GRADIENT_STOP};
use windows::Win32::Graphics::Direct2D::{
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_ROUNDED_RECT, ID2D1Brush, ID2D1RenderTarget,
};

use crate::gfx::{Graphics, color, ellipse, pt, rect};

pub const FOREGROUND: D2D1_COLOR_F = color(1.0, 1.0, 1.0, 1.0);
pub const DIMMED: D2D1_COLOR_F = color(1.0, 1.0, 1.0, 0.38);
const TRACK: D2D1_COLOR_F = color(1.0, 1.0, 1.0, 0.26);
const TRACK_DISABLED: D2D1_COLOR_F = color(1.0, 1.0, 1.0, 0.14);
const HOVER: D2D1_COLOR_F = color(1.0, 1.0, 1.0, 0.14);
const PRESSED: D2D1_COLOR_F = color(1.0, 1.0, 1.0, 0.26);
/// VLC's orange.
pub const ACCENT: D2D1_COLOR_F = color(1.0, 0.533, 0.0, 1.0);

/// A core rectangle for Direct2D.
pub fn d2d(r: Rect) -> D2D_RECT_F {
    rect(r.left, r.top, r.right, r.bottom)
}

/// What the overlays show besides the screen state.
pub struct View<'a> {
    pub state: &'a PlayerScreenState,
    pub now_us: i64,
    pub drag: Option<Drag>,
    pub hover: Option<Part>,
    pub pressed: Option<Part>,
    pub full_screen: bool,
    pub can_go_back: bool,
}

impl View<'_> {
    fn controls(&self) -> Controls<'_> {
        Controls {
            state: self.state,
            full_screen: self.full_screen,
            can_go_back: self.can_go_back,
        }
    }

    pub fn position(&self) -> f32 {
        overlay::seek_position(self.state.timepoint.as_ref(), self.drag, self.now_us)
    }

    pub fn elapsed_us(&self) -> Option<i64> {
        overlay::elapsed_us(self.state.timepoint.as_ref(), self.drag, self.now_us)
    }

    pub fn volume_level(&self) -> f32 {
        overlay::volume_level(self.state, self.drag)
    }

    /// What decides a redraw while animating: the knob's pixel and the
    /// second shown.
    pub fn redraw_key(&self, width_px: i32) -> (i32, i64) {
        (
            (self.position() * width_px as f32).round() as i32,
            self.elapsed_us().map_or(-1, |t| t / 1_000_000),
        )
    }

    pub fn enabled(&self, part: Part) -> bool {
        self.controls().enabled(part)
    }

    fn active(&self, part: Part) -> bool {
        match self.drag {
            Some(drag) => drag.part() == part,
            None => self.hover == Some(part),
        }
    }
}

/// A solid brush, or nothing if Direct2D cannot make one.
pub fn brush(rt: &ID2D1RenderTarget, c: D2D1_COLOR_F) -> Option<ID2D1Brush> {
    // SAFETY: a plain resource creation on a live target.
    unsafe { rt.CreateSolidColorBrush(&c, None).ok().map(Into::into) }
}

/// A vertical shade from `top` to `bottom` alpha, so white controls read
/// over any picture.
pub fn shade(rt: &ID2D1RenderTarget, width: f32, height: f32, top: f32, bottom: f32) {
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: color(0.0, 0.0, 0.0, top),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: color(0.0, 0.0, 0.0, bottom),
        },
    ];
    // SAFETY: Direct2D drawing between BeginDraw and EndDraw (the caller's).
    unsafe {
        let Ok(collection) =
            rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
        else {
            return;
        };
        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: pt(0.0, 0.0),
            endPoint: pt(0.0, height),
        };
        if let Ok(shade) = rt.CreateLinearGradientBrush(&props, None, &collection) {
            rt.FillRectangle(&rect(0.0, 0.0, width, height), &shade);
        }
    }
}

/// A round button: its icon, white or dimmed, on a light disc while
/// hovered or pressed.
pub fn button(rt: &ID2D1RenderTarget, g: &Graphics, view: &View, hit: &Hit) {
    let Some(icon) = view.controls().icon(hit.part) else {
        return;
    };
    let enabled = view.enabled(hit.part);
    let (cx, cy) = hit.rect.center();
    let size = hit.rect.width();
    if enabled && view.hover == Some(hit.part) {
        let fill = if view.pressed == Some(hit.part) {
            PRESSED
        } else {
            HOVER
        };
        if let Some(b) = brush(rt, fill) {
            // SAFETY: drawing inside BeginDraw/EndDraw.
            unsafe { rt.FillEllipse(&ellipse(pt(cx, cy), size / 2.0), &b) };
        }
    }
    if let Some(b) = brush(rt, if enabled { FOREGROUND } else { DIMMED }) {
        let half = hit.icon / 2.0;
        g.icon(
            rt,
            icon,
            rect(cx - half, cy - half, cx + half, cy + half),
            &b,
        );
    }
}

/// The play button: white with an orange ring and a dark icon.
pub fn play_button(rt: &ID2D1RenderTarget, g: &Graphics, view: &View, hit: &Hit) {
    let Some(icon) = view.controls().icon(hit.part) else {
        return;
    };
    let enabled = view.enabled(hit.part);
    let (cx, cy) = hit.rect.center();
    let ring = 3.0;
    let radius = hit.rect.width() / 2.0 - ring / 2.0;
    let disc = if enabled && view.hover == Some(hit.part) {
        let v = if view.pressed == Some(hit.part) {
            0.8
        } else {
            0.9
        };
        color(v, v, v, 1.0)
    } else {
        FOREGROUND
    };
    // SAFETY: drawing inside BeginDraw/EndDraw.
    unsafe {
        if let Some(b) = brush(rt, disc) {
            rt.FillEllipse(&ellipse(pt(cx, cy), radius), &b);
        }
        if let Some(b) = brush(rt, if enabled { ACCENT } else { DIMMED }) {
            rt.DrawEllipse(&ellipse(pt(cx, cy), radius), &b, ring, None);
        }
    }
    if let Some(b) = brush(rt, color(0.0, 0.0, 0.0, if enabled { 1.0 } else { 0.4 })) {
        let half = hit.icon / 2.0;
        g.icon(
            rt,
            icon,
            rect(cx - half, cy - half, cx + half, cy + half),
            &b,
        );
    }
}

/// A slider: a rounded track, orange up to `value`, and a knob while
/// active (or always, with `knob_always`).
pub fn slider(
    rt: &ID2D1RenderTarget,
    view: &View,
    hit: &Hit,
    value: f32,
    enabled: bool,
    knob_always: bool,
) {
    let track = d2d(hit.rect);
    let radius = (track.bottom - track.top) / 2.0;
    let rounded = |r: D2D_RECT_F| D2D1_ROUNDED_RECT {
        rect: r,
        radiusX: radius,
        radiusY: radius,
    };
    // SAFETY: drawing inside BeginDraw/EndDraw.
    unsafe {
        if let Some(b) = brush(rt, if enabled { TRACK } else { TRACK_DISABLED }) {
            rt.FillRoundedRectangle(&rounded(track), &b);
        }
        if !enabled {
            return;
        }
        let x = track.left + value.clamp(0.0, 1.0) * (track.right - track.left);
        if let Some(b) = brush(rt, ACCENT) {
            rt.FillRoundedRectangle(&rounded(rect(track.left, track.top, x, track.bottom)), &b);
        }
        let active = view.active(hit.part);
        if !active && !knob_always {
            return;
        }
        let knob = if active { 7.0 } else { 5.0 };
        if let Some(b) = brush(rt, FOREGROUND) {
            rt.FillEllipse(&ellipse(pt(x, (track.top + track.bottom) / 2.0), knob), &b);
        }
    }
}
