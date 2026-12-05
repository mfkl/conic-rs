//! The overlay over the top of the video, after VLC 4's: back (to the
//! folder) and the title on the left, the overflow menu on the right.

use windows::Win32::Graphics::Direct2D::ID2D1RenderTarget;

use crate::gfx::{self, Graphics, rect};
use crate::overlay::{self, FOREGROUND, Hit, Part, View, brush};

pub const HEIGHT: f32 = 72.0;
const PAD: f32 = 16.0;
const ROW_Y: f32 = 32.0;
const BUTTON: f32 = 40.0;
const ICON: f32 = 22.0;
const TITLE_GAP: f32 = 12.0;
/// Without Back, the title lines up with the bar's first icon.
const GAP_BEFORE_TITLE: f32 = 8.0;

/// The overlay's parts for a `width`; Back only when it leads somewhere.
pub fn hits(width: f32, can_go_back: bool) -> Vec<Hit> {
    let square = |part, left: f32| {
        Hit::new(
            part,
            rect(
                left,
                ROW_Y - BUTTON / 2.0,
                left + BUTTON,
                ROW_Y + BUTTON / 2.0,
            ),
        )
    };
    let mut hits = Vec::new();
    if can_go_back {
        hits.push(square(Part::Back, PAD));
    }
    hits.push(square(Part::More, width - PAD - BUTTON));
    hits
}

pub fn draw(rt: &ID2D1RenderTarget, g: &Graphics, width: f32, view: &View) {
    overlay::shade(rt, width, HEIGHT, 0.7, 0.0);
    let hits = hits(width, view.can_go_back);
    let title_left = hits
        .iter()
        .find(|h| h.part == Part::Back)
        .map_or(PAD + GAP_BEFORE_TITLE, |h| h.rect.right + TITLE_GAP);
    let title_right = width - PAD - BUTTON - TITLE_GAP;
    if title_right > title_left
        && let Some(white) = brush(rt, FOREGROUND)
    {
        gfx::text(
            rt,
            &g.title,
            &view.state.title,
            rect(
                title_left,
                ROW_Y - BUTTON / 2.0,
                title_right,
                ROW_Y + BUTTON / 2.0,
            ),
            &white,
        );
    }
    for hit in &hits {
        overlay::button(rt, g, view, hit, ICON);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::hit_at;

    #[test]
    fn back_shows_only_when_it_leads_somewhere() {
        let parts = |back| -> Vec<Part> { hits(800.0, back).iter().map(|h| h.part).collect() };
        assert_eq!(parts(true), [Part::Back, Part::More]);
        assert_eq!(parts(false), [Part::More]);
    }

    #[test]
    fn more_sits_in_the_top_right_corner() {
        let hits = hits(800.0, true);
        let more = hits.iter().find(|h| h.part == Part::More).unwrap();
        assert_eq!(more.rect.right, 800.0 - PAD);
        let (x, y) = more.center();
        assert_eq!(hit_at(&hits, x, y), Some(Part::More));
    }
}
