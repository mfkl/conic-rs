//! What the two overlays over the video share: their parts, hit testing,
//! the view they draw from, and the drawing of buttons and sliders, after
//! Conic's `ControlBar`. Coordinates are DIPs; the layered surface scales
//! them.

use player::Timepoint;
use presenters::{PlayerScreenState, VolumeIcon};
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

/// Every control drawn over the video, in both overlays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    // The top overlay.
    Back,
    More,
    // The control bar.
    Seek,
    Tracks,
    SkipBack,
    Previous,
    PlayPause,
    Next,
    SkipForward,
    Mute,
    Volume,
    FullScreen,
}

/// Where a part is, and where it takes the pointer (`area`, larger than the
/// drawn `rect` for sliders).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub part: Part,
    pub rect: D2D_RECT_F,
    pub area: D2D_RECT_F,
}

impl Hit {
    pub fn new(part: Part, rect: D2D_RECT_F) -> Self {
        Hit {
            part,
            rect,
            area: rect,
        }
    }

    pub fn center(&self) -> (f32, f32) {
        (
            (self.rect.left + self.rect.right) / 2.0,
            (self.rect.top + self.rect.bottom) / 2.0,
        )
    }
}

/// The part under a point.
pub fn hit_at(hits: &[Hit], x: f32, y: f32) -> Option<Part> {
    hits.iter()
        .find(|h| x >= h.area.left && x < h.area.right && y >= h.area.top && y < h.area.bottom)
        .map(|h| h.part)
}

/// A slider's value in [0, 1] for a point `x`.
pub fn slider_value(hits: &[Hit], part: Part, x: f32) -> f32 {
    hits.iter().find(|h| h.part == part).map_or(0.0, |h| {
        ((x - h.rect.left) / (h.rect.right - h.rect.left).max(1.0)).clamp(0.0, 1.0)
    })
}

/// A slider drag in progress, with its value in [0, 1].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drag {
    Seek(f32),
    Volume(f32),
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
    fn timepoint(&self) -> Option<&Timepoint> {
        self.state.timepoint.as_ref()
    }

    /// Where the seek knob is, in [0, 1].
    pub fn position(&self) -> f32 {
        if let Some(Drag::Seek(value)) = self.drag {
            return value;
        }
        self.timepoint()
            .and_then(|t| t.position_at(self.now_us))
            .unwrap_or(0.0) as f32
    }

    /// The elapsed time shown, under the knob while dragging.
    pub fn elapsed_us(&self) -> Option<i64> {
        let t = self.timepoint()?;
        Some(match self.drag {
            Some(Drag::Seek(value)) if t.length_us > 0 => {
                (value as f64 * t.length_us as f64) as i64
            }
            _ => t.time_at(self.now_us),
        })
    }

    /// The volume slider's fill, in [0, 1].
    pub fn volume_level(&self) -> f32 {
        match self.drag {
            Some(Drag::Volume(value)) => value,
            _ => self.state.volume.level,
        }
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
        let s = self.state;
        match part {
            Part::Seek | Part::SkipBack | Part::SkipForward => s.can_seek,
            Part::Previous => s.can_previous,
            Part::Next => s.can_next,
            Part::PlayPause => s.play_pause.enabled,
            Part::Tracks => !s.audio_tracks.is_empty() || !s.subtitle_tracks.is_empty(),
            Part::Back => self.can_go_back,
            Part::More | Part::Mute | Part::Volume | Part::FullScreen => true,
        }
    }

    /// The icon a button shows.
    pub fn icon(&self, part: Part) -> Option<&'static icons::Icon> {
        Some(match part {
            Part::Back => &icons::ARROW_LEFT,
            Part::More => &icons::MORE,
            Part::Tracks => &icons::SUBTITLES,
            Part::SkipBack => &icons::BACKWARD_10_SEC,
            Part::Previous => &icons::PREVIOUS,
            Part::PlayPause if self.state.play_pause.shows_pause => &icons::PAUSE,
            Part::PlayPause => &icons::PLAY,
            Part::Next => &icons::NEXT,
            Part::SkipForward => &icons::FORWARD_10_SEC,
            Part::Mute => match self.state.volume.icon {
                VolumeIcon::Muted => &icons::VOLUME_MUTE,
                VolumeIcon::Low => &icons::VOLUME_LOW,
                VolumeIcon::Medium => &icons::VOLUME_MEDIUM,
                VolumeIcon::High => &icons::VOLUME_HIGH,
            },
            Part::FullScreen if self.full_screen => &icons::FULLSCREEN_EXIT,
            Part::FullScreen => &icons::FULLSCREEN,
            Part::Seek | Part::Volume => return None,
        })
    }

    fn active(&self, part: Part) -> bool {
        let dragging = match self.drag {
            Some(Drag::Seek(_)) => Some(Part::Seek),
            Some(Drag::Volume(_)) => Some(Part::Volume),
            None => None,
        };
        dragging == Some(part) || (dragging.is_none() && self.hover == Some(part))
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
pub fn button(rt: &ID2D1RenderTarget, g: &Graphics, view: &View, hit: &Hit, icon_size: f32) {
    let Some(icon) = view.icon(hit.part) else {
        return;
    };
    let enabled = view.enabled(hit.part);
    let (cx, cy) = hit.center();
    let size = hit.rect.right - hit.rect.left;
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
        let half = icon_size / 2.0;
        g.icon(
            rt,
            icon,
            rect(cx - half, cy - half, cx + half, cy + half),
            &b,
        );
    }
}

/// The play button: white with an orange ring and a dark icon.
pub fn play_button(rt: &ID2D1RenderTarget, g: &Graphics, view: &View, hit: &Hit, icon_size: f32) {
    let Some(icon) = view.icon(hit.part) else {
        return;
    };
    let enabled = view.enabled(hit.part);
    let (cx, cy) = hit.center();
    let ring = 3.0;
    let radius = (hit.rect.right - hit.rect.left) / 2.0 - ring / 2.0;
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
        let half = icon_size / 2.0;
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
    let track = hit.rect;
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
