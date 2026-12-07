//! The controls over the video (`presenters::overlay`) for the shells that
//! draw them: where they are, and what each shows. Their drags and the full
//! screen state live in the session, which sends them with each screen.

use presenters::PlayerScreenState;
use presenters::overlay as o;

use crate::Timepoint;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum Part {
    Back,
    More,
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

const PARTS: [Part; 12] = [
    Part::Back,
    Part::More,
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
];

impl From<o::Part> for Part {
    fn from(p: o::Part) -> Self {
        match p {
            o::Part::Back => Part::Back,
            o::Part::More => Part::More,
            o::Part::Seek => Part::Seek,
            o::Part::Tracks => Part::Tracks,
            o::Part::SkipBack => Part::SkipBack,
            o::Part::Previous => Part::Previous,
            o::Part::PlayPause => Part::PlayPause,
            o::Part::Next => Part::Next,
            o::Part::SkipForward => Part::SkipForward,
            o::Part::Mute => Part::Mute,
            o::Part::Volume => Part::Volume,
            o::Part::FullScreen => Part::FullScreen,
        }
    }
}

impl From<Part> for o::Part {
    fn from(p: Part) -> Self {
        match p {
            Part::Back => o::Part::Back,
            Part::More => o::Part::More,
            Part::Seek => o::Part::Seek,
            Part::Tracks => o::Part::Tracks,
            Part::SkipBack => o::Part::SkipBack,
            Part::Previous => o::Part::Previous,
            Part::PlayPause => o::Part::PlayPause,
            Part::Next => o::Part::Next,
            Part::SkipForward => o::Part::SkipForward,
            Part::Mute => o::Part::Mute,
            Part::Volume => o::Part::Volume,
            Part::FullScreen => o::Part::FullScreen,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl From<o::Rect> for Rect {
    fn from(r: o::Rect) -> Self {
        Rect {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }
}

/// See `presenters::overlay::Hit`.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct Hit {
    pub part: Part,
    pub rect: Rect,
    pub area: Rect,
    pub icon: f32,
}

fn hits(hits: Vec<o::Hit>) -> Vec<Hit> {
    hits.into_iter()
        .map(|h| Hit {
            part: h.part.into(),
            rect: h.rect.into(),
            area: h.area.into(),
            icon: h.icon,
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TopBar {
    pub hits: Vec<Hit>,
    pub title: Option<Rect>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ControlBar {
    pub hits: Vec<Hit>,
    pub elapsed: Rect,
    pub length: Rect,
}

#[uniffi::export]
pub fn top_bar(width: f32, can_go_back: bool) -> TopBar {
    let top = o::top_bar(width, can_go_back);
    TopBar {
        hits: hits(top.hits),
        title: top.title.map(Rect::from),
    }
}

#[uniffi::export]
pub fn control_bar(width: f32, volume_controls: bool) -> ControlBar {
    let bar = o::control_bar(width, volume_controls);
    ControlBar {
        hits: hits(bar.hits),
        elapsed: bar.elapsed.into(),
        length: bar.length.into(),
    }
}

#[uniffi::export]
pub fn top_bar_height() -> f32 {
    o::TOP_BAR_HEIGHT
}

#[uniffi::export]
pub fn control_bar_height() -> f32 {
    o::CONTROL_BAR_HEIGHT
}

/// A slider's value in [0, 1] at `x`.
#[uniffi::export]
pub fn slider_value(track: Rect, x: f32) -> f32 {
    o::slider_value(
        o::Rect::new(track.left, track.top, track.right, track.bottom),
        x,
    )
}

/// What a control shows.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Control {
    pub part: Part,
    pub enabled: bool,
    /// The core's icon (`icon(name)`); None for sliders.
    pub icon: Option<String>,
    pub label: String,
}

pub(crate) fn controls(state: &PlayerScreenState, full_screen: bool) -> Vec<Control> {
    let c = o::Controls {
        state,
        full_screen,
        can_go_back: false,
    };
    PARTS
        .into_iter()
        .map(|part| Control {
            part,
            enabled: c.enabled(part.into()),
            icon: c.icon(part.into()).map(|i| i.name.to_owned()),
            label: c.label(part.into()),
        })
        .collect()
}

/// A slider drag in progress, with its value in [0, 1].
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum Drag {
    Seek { value: f32 },
    Volume { value: f32 },
}

impl From<o::Drag> for Drag {
    fn from(d: o::Drag) -> Self {
        match d {
            o::Drag::Seek(value) => Drag::Seek { value },
            o::Drag::Volume(value) => Drag::Volume { value },
        }
    }
}

impl From<Drag> for o::Drag {
    fn from(d: Drag) -> Self {
        match d {
            Drag::Seek { value } => o::Drag::Seek(value),
            Drag::Volume { value } => o::Drag::Volume(value),
        }
    }
}

/// Where the seek knob is, in [0, 1], at `now_us`.
#[uniffi::export]
pub fn seek_position(timepoint: Option<Timepoint>, drag: Option<Drag>, now_us: i64) -> f32 {
    o::seek_position(
        timepoint.map(Into::into).as_ref(),
        drag.map(Into::into),
        now_us,
    )
}

/// The elapsed time shown, under the knob while seeking.
#[uniffi::export]
pub fn elapsed_text(
    timepoint: Option<Timepoint>,
    drag: Option<Drag>,
    now_us: i64,
) -> Option<String> {
    o::elapsed_us(
        timepoint.map(Into::into).as_ref(),
        drag.map(Into::into),
        now_us,
    )
    .map(presenters::format::format_time)
}
