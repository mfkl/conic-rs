//! The control bar over the bottom of the video, laid out by the core
//! (`presenters::overlay::control_bar`).

use presenters::format::format_time;
use presenters::overlay::{CONTROL_BAR_HEIGHT, Part, control_bar};
use windows::Win32::Graphics::Direct2D::ID2D1RenderTarget;

use crate::gfx::{self, Graphics};
use crate::overlay::{self, FOREGROUND, View, brush, d2d};

pub fn draw(rt: &ID2D1RenderTarget, g: &Graphics, width: f32, view: &View) {
    let bar = control_bar(width, true);
    overlay::shade(rt, width, CONTROL_BAR_HEIGHT, 0.0, 0.8);
    let Some(white) = brush(rt, FOREGROUND) else {
        return;
    };

    if view.state.timepoint.is_some() {
        let elapsed = view.elapsed_us().map_or_else(String::new, format_time);
        gfx::text(rt, &g.time_left, &elapsed, d2d(bar.elapsed), &white);
        gfx::text(
            rt,
            &g.time_right,
            &view.state.length_text,
            d2d(bar.length),
            &white,
        );
    }

    for hit in &bar.hits {
        match hit.part {
            Part::Seek => {
                let can_seek = view.state.can_seek;
                let value = if can_seek { view.position() } else { 0.0 };
                overlay::slider(rt, view, hit, value, can_seek, false);
            }
            Part::Volume => overlay::slider(rt, view, hit, view.volume_level(), true, true),
            Part::PlayPause => overlay::play_button(rt, g, view, hit),
            _ => overlay::button(rt, g, view, hit),
        }
    }
}
