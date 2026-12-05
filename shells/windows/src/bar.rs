//! The control bar over the bottom of the video, after Conic's and VLC 4's:
//! the times over a seek bar from edge to edge; then the tracks on the
//! left, the transport centered on the window (back 10 s, previous, a large
//! play/pause, next, forward 10 s), and mute, volume and full screen on the
//! right. When narrow, the volume slider goes first, then the 10 s skips.

use presenters::format::format_time;
use windows::Win32::Graphics::Direct2D::ID2D1RenderTarget;

use crate::gfx::{self, Graphics, rect};
use crate::overlay::{self, FOREGROUND, Hit, Part, View, brush};

/// The bar's height.
pub const HEIGHT: f32 = 128.0;
const PAD: f32 = 24.0;
const TIME_TOP: f32 = 20.0;
const TIME_HEIGHT: f32 = 20.0;
const TIME_WIDTH: f32 = 80.0;
const SEEK_Y: f32 = 54.0;
const SEEK_HIT: f32 = 10.0;
const ROW_Y: f32 = 96.0;
const BUTTON: f32 = 40.0;
const ICON: f32 = 22.0;
const PLAY: f32 = 52.0;
const PLAY_ICON: f32 = 26.0;
const GAP: f32 = 8.0;
const SLIDER: f32 = 100.0;

/// The bar's parts for a bar `width` wide, left to right after the seek bar.
pub fn hits(width: f32) -> Vec<Hit> {
    let square = |part, left: f32, size: f32| {
        Hit::new(
            part,
            rect(left, ROW_Y - size / 2.0, left + size, ROW_Y + size / 2.0),
        )
    };
    let mut hits = vec![Hit {
        part: Part::Seek,
        rect: rect(0.0, SEEK_Y - 2.0, width, SEEK_Y + 2.0),
        area: rect(0.0, SEEK_Y - SEEK_HIT, width, SEEK_Y + SEEK_HIT),
    }];

    let left = PAD - GAP;
    hits.push(square(Part::Tracks, left, BUTTON));
    let left_end = left + BUTTON;

    let center = width / 2.0;
    let transport = PLAY / 2.0 + GAP + BUTTON;
    let skip = GAP + BUTTON;
    let full_screen = width - PAD + GAP - BUTTON;
    let slider_left = full_screen - 16.0 - SLIDER;
    let with_slider = center + transport + skip + GAP <= slider_left - 6.0 - BUTTON;
    let mute = if with_slider {
        slider_left - 6.0 - BUTTON
    } else {
        full_screen - BUTTON
    };
    let with_skips =
        center - transport - skip - GAP >= left_end && center + transport + skip + GAP <= mute;

    if with_skips {
        hits.push(square(Part::SkipBack, center - transport - skip, BUTTON));
    }
    hits.push(square(Part::Previous, center - transport, BUTTON));
    hits.push(square(Part::PlayPause, center - PLAY / 2.0, PLAY));
    hits.push(square(Part::Next, center + PLAY / 2.0 + GAP, BUTTON));
    if with_skips {
        hits.push(square(Part::SkipForward, center + transport + GAP, BUTTON));
    }
    hits.push(square(Part::Mute, mute, BUTTON));
    if with_slider {
        let track = rect(slider_left, ROW_Y - 2.0, slider_left + SLIDER, ROW_Y + 2.0);
        hits.push(Hit {
            part: Part::Volume,
            rect: track,
            area: rect(
                track.left - 6.0,
                ROW_Y - 12.0,
                track.right + 6.0,
                ROW_Y + 12.0,
            ),
        });
    }
    hits.push(square(Part::FullScreen, full_screen, BUTTON));
    hits
}

pub fn draw(rt: &ID2D1RenderTarget, g: &Graphics, width: f32, view: &View) {
    overlay::shade(rt, width, HEIGHT, 0.0, 0.8);
    let Some(white) = brush(rt, FOREGROUND) else {
        return;
    };

    // The times over the seek bar's ends.
    if view.state.timepoint.is_some() {
        let elapsed = view.elapsed_us().map_or_else(String::new, format_time);
        let (top, bottom) = (TIME_TOP, TIME_TOP + TIME_HEIGHT);
        gfx::text(
            rt,
            &g.time_left,
            &elapsed,
            rect(PAD, top, PAD + TIME_WIDTH, bottom),
            &white,
        );
        gfx::text(
            rt,
            &g.time_right,
            &view.state.length_text,
            rect(width - PAD - TIME_WIDTH, top, width - PAD, bottom),
            &white,
        );
    }

    for hit in hits(width) {
        match hit.part {
            Part::Seek => {
                let can_seek = view.state.can_seek;
                let value = if can_seek { view.position() } else { 0.0 };
                overlay::slider(rt, view, &hit, value, can_seek, false);
            }
            Part::Volume => overlay::slider(rt, view, &hit, view.volume_level(), true, true),
            Part::PlayPause => overlay::play_button(rt, g, view, &hit, PLAY_ICON),
            _ => overlay::button(rt, g, view, &hit, ICON),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::{hit_at, slider_value};

    fn order(hits: &[Hit]) -> Vec<Part> {
        hits.iter().map(|h| h.part).collect()
    }

    #[test]
    fn wide_bars_have_every_control_left_to_right() {
        let hits = hits(1280.0);
        assert_eq!(
            order(&hits),
            [
                Part::Seek,
                Part::Tracks,
                Part::SkipBack,
                Part::Previous,
                Part::PlayPause,
                Part::Next,
                Part::SkipForward,
                Part::Mute,
                Part::Volume,
                Part::FullScreen,
            ]
        );
        for pair in hits[1..].windows(2) {
            assert!(
                pair[0].rect.right <= pair[1].rect.left,
                "{:?} overlaps {:?}",
                pair[0].part,
                pair[1].part
            );
        }
    }

    #[test]
    fn play_is_centered_on_the_window() {
        for width in [480.0, 800.0, 1920.0] {
            let hits = hits(width);
            let play = hits.iter().find(|h| h.part == Part::PlayPause).unwrap();
            assert_eq!(play.center().0, width / 2.0);
        }
    }

    #[test]
    fn narrow_bars_drop_the_volume_slider_then_the_skips() {
        let medium = order(&hits(560.0));
        assert!(!medium.contains(&Part::Volume));
        assert!(medium.contains(&Part::SkipBack));
        let narrow = order(&hits(400.0));
        assert!(!narrow.contains(&Part::SkipBack) && !narrow.contains(&Part::SkipForward));
        assert!(narrow.contains(&Part::Mute) && narrow.contains(&Part::FullScreen));
    }

    #[test]
    fn every_part_is_hit_at_its_center_and_the_seek_row_spans_the_width() {
        let hits = hits(1280.0);
        for h in &hits {
            let (x, y) = h.center();
            assert_eq!(hit_at(&hits, x, y), Some(h.part));
        }
        assert_eq!(
            hit_at(&hits, 0.0, SEEK_Y + SEEK_HIT - 1.0),
            Some(Part::Seek)
        );
        assert_eq!(slider_value(&hits, Part::Seek, 320.0), 0.25);
        assert_eq!(slider_value(&hits, Part::Seek, -10.0), 0.0);
        assert_eq!(hit_at(&hits, 640.0, 2.0), None);
    }
}
