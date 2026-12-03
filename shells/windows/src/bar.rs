//! The control bar over the bottom of the video, after Conic's: times over
//! an edge-to-edge seek bar, then -10 s, previous, a round play/pause, next
//! and +10 s in the middle, the title on the left and full screen on the
//! right. Coordinates are DIPs; the layered surface scales them.

use player::Timepoint;
use presenters::PlayerScreenState;
use presenters::desktop::labels;
use presenters::format::format_time;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D1_GRADIENT_STOP};
use windows::Win32::Graphics::Direct2D::{
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, ID2D1Brush,
    ID2D1RenderTarget,
};
use windows_numerics::Vector2;

use crate::gfx::{self, Graphics, color, ellipse, pt, rect};

/// The bar's height.
pub const HEIGHT: f32 = 112.0;
const MARGIN: f32 = 16.0;
const TRACK_Y: f32 = 56.0;
const SEEK_HIT: f32 = 10.0;
const BUTTONS_Y: f32 = 88.0;
const PLAY_RADIUS: f32 = 22.0;
const BUTTON_RADIUS: f32 = 18.0;
const GAP: f32 = 10.0;
/// VLC orange, for the played part of the seek bar.
const ACCENT: D2D1_COLOR_F = D2D1_COLOR_F {
    r: 1.0,
    g: 0.533,
    b: 0.0,
    a: 1.0,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Seek,
    Back,
    Previous,
    PlayPause,
    Next,
    Forward,
    FullScreen,
}

/// What the bar shows besides the screen state.
pub struct View<'a> {
    pub state: &'a PlayerScreenState,
    pub now_us: i64,
    /// Seek bar drag in progress, as a position in [0, 1].
    pub drag: Option<f32>,
    pub hover: Option<Part>,
    pub pressed: Option<Part>,
    pub full_screen: bool,
}

impl View<'_> {
    fn timepoint(&self) -> Option<&Timepoint> {
        self.state.timepoint.as_ref()
    }

    /// Where the knob is, in [0, 1].
    pub fn position(&self) -> f32 {
        if let Some(drag) = self.drag {
            return drag;
        }
        self.timepoint()
            .and_then(|t| t.position_at(self.now_us))
            .unwrap_or(0.0) as f32
    }

    /// The elapsed time shown, under the knob while dragging.
    pub fn elapsed_us(&self) -> Option<i64> {
        let t = self.timepoint()?;
        Some(match self.drag {
            Some(drag) if t.length_us > 0 => (drag as f64 * t.length_us as f64) as i64,
            _ => t.time_at(self.now_us),
        })
    }

    /// What decides a redraw while animating: the knob's pixel and the
    /// second shown.
    pub fn redraw_key(&self, width_px: i32) -> (i32, i64) {
        (
            (self.position() * width_px as f32).round() as i32,
            self.elapsed_us().map_or(-1, |t| t / 1_000_000),
        )
    }

    fn enabled(&self, part: Part) -> bool {
        let s = self.state;
        match part {
            Part::Seek | Part::Back | Part::Forward => s.can_seek,
            Part::Previous => s.can_previous,
            Part::Next => s.can_next,
            Part::PlayPause => s.play_pause.enabled,
            Part::FullScreen => true,
        }
    }
}

const BUTTONS: [(Part, f32, f32); 5] = [
    (
        Part::Back,
        -(PLAY_RADIUS + GAP * 2.0 + BUTTON_RADIUS * 3.0 + GAP),
        BUTTON_RADIUS,
    ),
    (
        Part::Previous,
        -(PLAY_RADIUS + GAP + BUTTON_RADIUS),
        BUTTON_RADIUS,
    ),
    (Part::PlayPause, 0.0, PLAY_RADIUS),
    (Part::Next, PLAY_RADIUS + GAP + BUTTON_RADIUS, BUTTON_RADIUS),
    (
        Part::Forward,
        PLAY_RADIUS + GAP * 2.0 + BUTTON_RADIUS * 3.0 + GAP,
        BUTTON_RADIUS,
    ),
];

/// The buttons' centers and radii for a bar `width` wide.
fn buttons(width: f32) -> impl Iterator<Item = (Part, Vector2, f32)> {
    let cx = width / 2.0;
    BUTTONS
        .iter()
        .map(move |&(part, dx, r)| (part, pt(cx + dx, BUTTONS_Y), r))
        .chain(std::iter::once((
            Part::FullScreen,
            pt(width - MARGIN - BUTTON_RADIUS, BUTTONS_Y),
            BUTTON_RADIUS,
        )))
}

/// The part under a point, in DIPs.
pub fn hit(width: f32, x: f32, y: f32) -> Option<Part> {
    if (y - TRACK_Y).abs() <= SEEK_HIT {
        return Some(Part::Seek);
    }
    buttons(width).find_map(|(part, c, r)| {
        let (dx, dy) = (x - c.x, y - c.y);
        (dx * dx + dy * dy <= (r + 4.0) * (r + 4.0)).then_some(part)
    })
}

/// A seek bar position in [0, 1] for a point `x`, in DIPs.
pub fn seek_position(width: f32, x: f32) -> f32 {
    (x / width).clamp(0.0, 1.0)
}

pub fn draw(rt: &ID2D1RenderTarget, g: &Graphics, width: f32, view: &View) {
    // SAFETY: Direct2D drawing between BeginDraw and EndDraw (the caller's).
    unsafe {
        // Shade so white controls read over any video.
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: color(0.0, 0.0, 0.0, 0.0),
            },
            D2D1_GRADIENT_STOP {
                position: 0.45,
                color: color(0.0, 0.0, 0.0, 0.45),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: color(0.0, 0.0, 0.0, 0.8),
            },
        ];
        if let Ok(collection) =
            rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
        {
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: pt(0.0, 0.0),
                endPoint: pt(0.0, HEIGHT),
            };
            if let Ok(shade) = rt.CreateLinearGradientBrush(&props, None, &collection) {
                rt.FillRectangle(&rect(0.0, 0.0, width, HEIGHT), &shade);
            }
        }

        let Ok(white) = rt.CreateSolidColorBrush(&color(1.0, 1.0, 1.0, 1.0), None) else {
            return;
        };
        let white: ID2D1Brush = white.into();
        let brush = |c: D2D1_COLOR_F| -> Option<ID2D1Brush> {
            rt.CreateSolidColorBrush(&c, None).ok().map(Into::into)
        };

        // Times over the seek bar.
        let elapsed = view.elapsed_us().map_or_else(String::new, format_time);
        let top = TRACK_Y - 30.0;
        gfx::text(
            rt,
            &g.time_left,
            &elapsed,
            rect(MARGIN, top, width / 2.0, top + 20.0),
            &white,
        );
        let length = if view.state.timepoint.is_some() {
            view.state.length_text.as_str()
        } else {
            ""
        };
        gfx::text(
            rt,
            &g.time_right,
            length,
            rect(width / 2.0, top, width - MARGIN, top + 20.0),
            &white,
        );

        // Seek bar, edge to edge.
        let seek_active = view.drag.is_some() || view.hover == Some(Part::Seek);
        let thickness = if seek_active { 6.0 } else { 4.0 };
        let (t0, t1) = (TRACK_Y - thickness / 2.0, TRACK_Y + thickness / 2.0);
        if let Some(track) = brush(color(1.0, 1.0, 1.0, 0.3)) {
            rt.FillRectangle(&rect(0.0, t0, width, t1), &track);
        }
        let x = view.position() * width;
        if let Some(accent) = brush(ACCENT) {
            rt.FillRectangle(&rect(0.0, t0, x, t1), &accent);
        }
        if seek_active && view.state.can_seek {
            rt.FillEllipse(&ellipse(pt(x, TRACK_Y), 8.0), &white);
        }

        // Title, left of the buttons.
        let first = BUTTONS[0].1 + width / 2.0 - BUTTON_RADIUS - MARGIN;
        if first > MARGIN + 40.0 {
            gfx::text(
                rt,
                &g.title,
                &view.state.title,
                rect(MARGIN, BUTTONS_Y - 14.0, first, BUTTONS_Y + 14.0),
                &white,
            );
        }

        for (part, c, r) in buttons(width) {
            let alpha = if view.enabled(part) { 1.0 } else { 0.35 };
            let Some(fg) = brush(color(1.0, 1.0, 1.0, alpha)) else {
                continue;
            };
            if part == Part::PlayPause {
                let pressed = view.pressed == Some(part) && view.hover == Some(part);
                let fill = if pressed { 0.8 } else { alpha };
                if let Some(disc) = brush(color(1.0, 1.0, 1.0, fill)) {
                    rt.FillEllipse(&ellipse(c, r), &disc);
                }
                if let Some(dark) = brush(color(0.0, 0.0, 0.0, 0.9)) {
                    play_pause_icon(rt, g, c, view.state.play_pause.shows_pause, &dark);
                }
                continue;
            }
            if view.hover == Some(part) && view.enabled(part) {
                let a = if view.pressed == Some(part) {
                    0.3
                } else {
                    0.15
                };
                if let Some(halo) = brush(color(1.0, 1.0, 1.0, a)) {
                    rt.FillEllipse(&ellipse(c, r), &halo);
                }
            }
            match part {
                Part::Back | Part::Forward => skip_icon(rt, g, c, part == Part::Forward, &fg),
                Part::Previous | Part::Next => step_icon(rt, g, c, part == Part::Next, &fg),
                Part::FullScreen => full_screen_icon(rt, c, view.full_screen, &fg),
                Part::PlayPause | Part::Seek => {}
            }
        }
    }
}

fn play_pause_icon(rt: &ID2D1RenderTarget, g: &Graphics, c: Vector2, pause: bool, b: &ID2D1Brush) {
    if pause {
        // SAFETY: drawing inside BeginDraw/EndDraw.
        unsafe {
            rt.FillRectangle(&rect(c.x - 6.0, c.y - 7.5, c.x - 2.0, c.y + 7.5), b);
            rt.FillRectangle(&rect(c.x + 2.0, c.y - 7.5, c.x + 6.0, c.y + 7.5), b);
        }
    } else {
        let _ = gfx::fill_polygon(
            rt,
            &g.d2d,
            &[
                pt(c.x - 5.0, c.y - 8.5),
                pt(c.x + 8.5, c.y),
                pt(c.x - 5.0, c.y + 8.5),
            ],
            b,
        );
    }
}

fn step_icon(rt: &ID2D1RenderTarget, g: &Graphics, c: Vector2, next: bool, b: &ID2D1Brush) {
    let d = if next { 1.0 } else { -1.0 };
    let _ = gfx::fill_polygon(
        rt,
        &g.d2d,
        &[
            pt(c.x - 5.0 * d, c.y - 7.0),
            pt(c.x + 4.0 * d, c.y),
            pt(c.x - 5.0 * d, c.y + 7.0),
        ],
        b,
    );
    let bar_x = c.x + 5.0 * d;
    // SAFETY: drawing inside BeginDraw/EndDraw.
    unsafe {
        rt.FillRectangle(
            &rect(
                bar_x.min(bar_x + 2.0 * d),
                c.y - 7.0,
                bar_x.max(bar_x + 2.0 * d),
                c.y + 7.0,
            ),
            b,
        );
    }
}

/// A circular arrow around "10", turning back or forward.
fn skip_icon(rt: &ID2D1RenderTarget, g: &Graphics, c: Vector2, forward: bool, b: &ID2D1Brush) {
    // SAFETY: drawing inside BeginDraw/EndDraw.
    unsafe {
        rt.DrawEllipse(&ellipse(c, 9.5), b, 1.6, None);
    }
    let d = if forward { 1.0 } else { -1.0 };
    let tip = pt(c.x + 3.5 * d, c.y - 9.5);
    let _ = gfx::fill_polygon(
        rt,
        &g.d2d,
        &[
            pt(tip.x - 4.0 * d, tip.y - 4.0),
            pt(tip.x + 1.0 * d, tip.y),
            pt(tip.x - 4.0 * d, tip.y + 4.0),
        ],
        b,
    );
    gfx::text(
        rt,
        &g.badge,
        labels::SKIP_SECONDS,
        rect(c.x - 9.0, c.y - 7.0, c.x + 9.0, c.y + 7.0),
        b,
    );
}

/// Four corners pointing out, or in while in full screen.
fn full_screen_icon(rt: &ID2D1RenderTarget, c: Vector2, inside: bool, b: &ID2D1Brush) {
    let (o, l) = (8.0, 4.5);
    for (sx, sy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        // Out: the corner sits outside and its arms point in. In: the
        // corner sits inside and its arms point out.
        let (reach, arm) = if inside { (o - l, l) } else { (o, -l) };
        let corner = pt(c.x + reach * sx, c.y + reach * sy);
        // SAFETY: drawing inside BeginDraw/EndDraw.
        unsafe {
            rt.DrawLine(corner, pt(corner.x + arm * sx, corner.y), b, 1.8, None);
            rt.DrawLine(corner, pt(corner.x, corner.y + arm * sy), b, 1.8, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f32 = 800.0;

    #[test]
    fn the_seek_row_spans_the_whole_width() {
        assert_eq!(hit(W, 0.0, TRACK_Y), Some(Part::Seek));
        assert_eq!(hit(W, W - 1.0, TRACK_Y + SEEK_HIT), Some(Part::Seek));
        assert_eq!(seek_position(W, W / 4.0), 0.25);
        assert_eq!(seek_position(W, -10.0), 0.0);
        assert_eq!(seek_position(W, W + 10.0), 1.0);
    }

    #[test]
    fn every_button_is_hit_at_its_center_and_left_to_right() {
        let all: Vec<_> = buttons(W).collect();
        let order: Vec<Part> = all.iter().map(|b| b.0).collect();
        assert_eq!(
            order,
            [
                Part::Back,
                Part::Previous,
                Part::PlayPause,
                Part::Next,
                Part::Forward,
                Part::FullScreen
            ]
        );
        assert_eq!(all[2].1.x, W / 2.0);
        for &(part, c, _) in &all {
            assert_eq!(hit(W, c.x, c.y), Some(part));
        }
        assert_eq!(hit(W, MARGIN, BUTTONS_Y), None);
    }

    #[test]
    fn buttons_do_not_overlap() {
        let all: Vec<_> = buttons(W).collect();
        for pair in all.windows(2) {
            let ((a, ca, ra), (b, cb, rb)) = (pair[0], pair[1]);
            assert!(cb.x - ca.x >= ra + rb, "{a:?} overlaps {b:?}");
        }
    }
}
