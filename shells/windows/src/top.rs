//! The overlay over the top of the video, laid out by the core
//! (`presenters::overlay::top_bar`).

use presenters::overlay::{TOP_BAR_HEIGHT, top_bar};
use windows::Win32::Graphics::Direct2D::ID2D1RenderTarget;

use crate::gfx::{self, Graphics};
use crate::overlay::{self, FOREGROUND, View, brush, d2d};

pub fn draw(rt: &ID2D1RenderTarget, g: &Graphics, width: f32, view: &View) {
    let top = top_bar(width, view.can_go_back);
    overlay::shade(rt, width, TOP_BAR_HEIGHT, 0.7, 0.0);
    if let Some(title) = top.title
        && let Some(white) = brush(rt, FOREGROUND)
    {
        gfx::text(rt, &g.title, &view.state.title, d2d(title), &white);
    }
    for hit in &top.hits {
        overlay::button(rt, g, view, hit);
    }
}
