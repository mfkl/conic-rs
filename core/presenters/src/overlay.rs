//! The controls drawn over the video, after VLC 4's: the top overlay (back,
//! the title, the overflow menu) and the control bar (the times over a seek
//! bar from edge to edge; the tracks on the left, the transport centered on
//! the window, mute, volume and full screen on the right). Where each one
//! is for a width, what it shows, and what pressing and dragging it does.
//! Points from each overlay's top left.

use icons::Icon;
use player::Timepoint;

use crate::{PlayerIntent, PlayerScreenState, VolumeIcon, labels, volume_percent};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    pub const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn width(&self) -> f32 {
        self.right - self.left
    }

    pub fn center(&self) -> (f32, f32) {
        (
            (self.left + self.right) / 2.0,
            (self.top + self.bottom) / 2.0,
        )
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

/// Where a part is drawn, and where it takes the pointer (`area`, larger
/// than `rect` for sliders).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub part: Part,
    pub rect: Rect,
    pub area: Rect,
    /// The icon's size; 0 for sliders.
    pub icon: f32,
}

impl Hit {
    fn button(part: Part, left: f32, center_y: f32, size: f32, icon: f32) -> Self {
        let rect = Rect::new(
            left,
            center_y - size / 2.0,
            left + size,
            center_y + size / 2.0,
        );
        Hit {
            part,
            rect,
            area: rect,
            icon,
        }
    }

    fn slider(part: Part, rect: Rect, area: Rect) -> Self {
        Hit {
            part,
            rect,
            area,
            icon: 0.0,
        }
    }
}

pub fn hit_at(hits: &[Hit], x: f32, y: f32) -> Option<Part> {
    hits.iter().find(|h| h.area.contains(x, y)).map(|h| h.part)
}

/// A slider's value in [0, 1] at `x`.
pub fn slider_value(track: Rect, x: f32) -> f32 {
    ((x - track.left) / track.width().max(1.0)).clamp(0.0, 1.0)
}

pub const TOP_BAR_HEIGHT: f32 = 72.0;
pub const CONTROL_BAR_HEIGHT: f32 = 128.0;
const BUTTON: f32 = 40.0;
const ICON: f32 = 22.0;

#[derive(Clone, Debug, PartialEq)]
pub struct TopBar {
    pub hits: Vec<Hit>,
    /// None when there is no room for it.
    pub title: Option<Rect>,
}

/// The top overlay for a `width`; Back only when it leads somewhere.
pub fn top_bar(width: f32, can_go_back: bool) -> TopBar {
    const PAD: f32 = 16.0;
    const ROW_Y: f32 = 32.0;
    const TITLE_GAP: f32 = 12.0;
    // Without Back, the title lines up with the control bar's first icon.
    const GAP_BEFORE_TITLE: f32 = 8.0;

    let mut hits = Vec::new();
    if can_go_back {
        hits.push(Hit::button(Part::Back, PAD, ROW_Y, BUTTON, ICON));
    }
    let more = Hit::button(Part::More, width - PAD - BUTTON, ROW_Y, BUTTON, ICON);
    hits.push(more);
    let left = hits
        .iter()
        .find(|h| h.part == Part::Back)
        .map_or(PAD + GAP_BEFORE_TITLE, |h| h.rect.right + TITLE_GAP);
    let right = more.rect.left - TITLE_GAP;
    TopBar {
        hits,
        title: (right > left).then(|| Rect::new(left, more.rect.top, right, more.rect.bottom)),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ControlBar {
    pub hits: Vec<Hit>,
    pub elapsed: Rect,
    pub length: Rect,
}

/// The control bar for a `width`. When narrow, the volume slider goes
/// first, then the 10 s skips. Without `volume_controls` (phones, which
/// have volume keys) there is no mute button or volume slider.
pub fn control_bar(width: f32, volume_controls: bool) -> ControlBar {
    const PAD: f32 = 24.0;
    const TIME_TOP: f32 = 20.0;
    const TIME_HEIGHT: f32 = 20.0;
    const TIME_WIDTH: f32 = 80.0;
    const SEEK_Y: f32 = 54.0;
    const SEEK_HIT: f32 = 10.0;
    const ROW_Y: f32 = 96.0;
    const PLAY: f32 = 52.0;
    const PLAY_ICON: f32 = 26.0;
    const GAP: f32 = 8.0;
    const SLIDER: f32 = 100.0;

    let button = |part, left| Hit::button(part, left, ROW_Y, BUTTON, ICON);
    let mut hits = vec![Hit::slider(
        Part::Seek,
        Rect::new(0.0, SEEK_Y - 2.0, width, SEEK_Y + 2.0),
        Rect::new(0.0, SEEK_Y - SEEK_HIT, width, SEEK_Y + SEEK_HIT),
    )];

    let left = PAD - GAP;
    hits.push(button(Part::Tracks, left));
    let left_end = left + BUTTON;

    let center = width / 2.0;
    let transport = PLAY / 2.0 + GAP + BUTTON;
    let skip = GAP + BUTTON;
    let full_screen = width - PAD + GAP - BUTTON;
    let slider_left = full_screen - 16.0 - SLIDER;
    let with_slider =
        volume_controls && center + transport + skip + GAP <= slider_left - 6.0 - BUTTON;
    let mute = if !volume_controls {
        full_screen
    } else if with_slider {
        slider_left - 6.0 - BUTTON
    } else {
        full_screen - BUTTON
    };
    let with_skips =
        center - transport - skip - GAP >= left_end && center + transport + skip + GAP <= mute;

    if with_skips {
        hits.push(button(Part::SkipBack, center - transport - skip));
    }
    hits.push(button(Part::Previous, center - transport));
    hits.push(Hit::button(
        Part::PlayPause,
        center - PLAY / 2.0,
        ROW_Y,
        PLAY,
        PLAY_ICON,
    ));
    hits.push(button(Part::Next, center + PLAY / 2.0 + GAP));
    if with_skips {
        hits.push(button(Part::SkipForward, center + transport + GAP));
    }
    if volume_controls {
        hits.push(button(Part::Mute, mute));
    }
    if with_slider {
        let track = Rect::new(slider_left, ROW_Y - 2.0, slider_left + SLIDER, ROW_Y + 2.0);
        let area = Rect::new(
            track.left - 6.0,
            ROW_Y - 12.0,
            track.right + 6.0,
            ROW_Y + 12.0,
        );
        hits.push(Hit::slider(Part::Volume, track, area));
    }
    hits.push(button(Part::FullScreen, full_screen));

    let (top, bottom) = (TIME_TOP, TIME_TOP + TIME_HEIGHT);
    ControlBar {
        hits,
        elapsed: Rect::new(PAD, top, PAD + TIME_WIDTH, bottom),
        length: Rect::new(width - PAD - TIME_WIDTH, top, width - PAD, bottom),
    }
}

/// What the controls show for a screen state, besides where they are.
pub struct Controls<'a> {
    pub state: &'a PlayerScreenState,
    pub full_screen: bool,
    pub can_go_back: bool,
}

impl Controls<'_> {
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

    pub fn icon(&self, part: Part) -> Option<&'static Icon> {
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

    /// The accessible name.
    pub fn label(&self, part: Part) -> String {
        match part {
            Part::Back => labels::BACK,
            Part::More => labels::MORE,
            Part::Seek => labels::SEEK,
            Part::Tracks => labels::TRACKS,
            Part::SkipBack => labels::BACK_10,
            Part::Previous => labels::PREVIOUS,
            Part::PlayPause => &self.state.play_pause.label,
            Part::Next => labels::NEXT,
            Part::SkipForward => labels::FORWARD_10,
            Part::Mute => &self.state.volume.mute_label,
            Part::Volume => &self.state.volume.label,
            Part::FullScreen => labels::full_screen(self.full_screen),
        }
        .to_owned()
    }
}

/// What pressing a button does in the core; None for the shell's own
/// (menus, back, full screen) and for sliders.
pub fn press(part: Part) -> Option<PlayerIntent> {
    Some(match part {
        Part::SkipBack => PlayerIntent::Skip { forward: false },
        Part::SkipForward => PlayerIntent::Skip { forward: true },
        Part::Previous => PlayerIntent::Previous,
        Part::Next => PlayerIntent::Next,
        Part::PlayPause => PlayerIntent::PlayPause,
        Part::Mute => PlayerIntent::ToggleMute,
        Part::Back | Part::More | Part::Tracks | Part::FullScreen | Part::Seek | Part::Volume => {
            return None;
        }
    })
}

/// A slider drag in progress, with its value in [0, 1]. The volume changes
/// as it goes; the seek waits for the release.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drag {
    Seek(f32),
    Volume(f32),
}

impl Drag {
    pub fn part(self) -> Part {
        match self {
            Drag::Seek(_) => Part::Seek,
            Drag::Volume(_) => Part::Volume,
        }
    }

    /// The drag of `part` at `value`, and what it does now.
    pub fn to(part: Part, value: f32) -> Option<(Drag, Option<PlayerIntent>)> {
        let value = value.clamp(0.0, 1.0);
        match part {
            Part::Seek => Some((Drag::Seek(value), None)),
            Part::Volume => Some((
                Drag::Volume(value),
                Some(PlayerIntent::SetVolume {
                    percent: volume_percent(value),
                }),
            )),
            _ => None,
        }
    }

    /// What the release does.
    pub fn end(self, state: &PlayerScreenState) -> Option<PlayerIntent> {
        let Drag::Seek(value) = self else {
            return None;
        };
        let length = state.timepoint?.length_us;
        (length > 0).then_some(PlayerIntent::SeekTo {
            time_us: (value as f64 * length as f64) as i64,
        })
    }
}

/// Where the seek knob is, in [0, 1], at `now_us`.
pub fn seek_position(timepoint: Option<&Timepoint>, drag: Option<Drag>, now_us: i64) -> f32 {
    if let Some(Drag::Seek(value)) = drag {
        return value;
    }
    timepoint.and_then(|t| t.position_at(now_us)).unwrap_or(0.0) as f32
}

/// The elapsed time shown, under the knob while seeking.
pub fn elapsed_us(timepoint: Option<&Timepoint>, drag: Option<Drag>, now_us: i64) -> Option<i64> {
    let t = timepoint?;
    Some(match drag {
        Some(Drag::Seek(value)) if t.length_us > 0 => (value as f64 * t.length_us as f64) as i64,
        _ => t.time_at(now_us),
    })
}

/// The volume slider's fill, in [0, 1].
pub fn volume_level(state: &PlayerScreenState, drag: Option<Drag>) -> f32 {
    match drag {
        Some(Drag::Volume(value)) => value,
        _ => state.volume.level,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(hits: &[Hit]) -> Vec<Part> {
        hits.iter().map(|h| h.part).collect()
    }

    #[test]
    fn wide_bars_have_every_control_left_to_right() {
        let hits = control_bar(1280.0, true).hits;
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
            let hits = control_bar(width, true).hits;
            let play = hits.iter().find(|h| h.part == Part::PlayPause).unwrap();
            assert_eq!(play.rect.center().0, width / 2.0);
        }
    }

    #[test]
    fn narrow_bars_drop_the_volume_slider_then_the_skips() {
        let medium = order(&control_bar(560.0, true).hits);
        assert!(!medium.contains(&Part::Volume));
        assert!(medium.contains(&Part::SkipBack));
        let narrow = order(&control_bar(400.0, true).hits);
        assert!(!narrow.contains(&Part::SkipBack) && !narrow.contains(&Part::SkipForward));
        assert!(narrow.contains(&Part::Mute) && narrow.contains(&Part::FullScreen));
    }

    #[test]
    fn phones_have_no_volume_controls() {
        let phone = order(&control_bar(390.0, false).hits);
        assert!(!phone.contains(&Part::Mute) && !phone.contains(&Part::Volume));
        assert_eq!(phone.last(), Some(&Part::FullScreen));
        assert!(order(&control_bar(844.0, false).hits).contains(&Part::SkipBack));
    }

    #[test]
    fn every_part_is_hit_at_its_center_and_the_seek_row_spans_the_width() {
        let hits = control_bar(1280.0, true).hits;
        for h in &hits {
            let (x, y) = h.rect.center();
            assert_eq!(hit_at(&hits, x, y), Some(h.part));
        }
        assert_eq!(hit_at(&hits, 0.0, 63.0), Some(Part::Seek));
        assert_eq!(hit_at(&hits, 640.0, 2.0), None);
        assert_eq!(slider_value(hits[0].rect, 320.0), 0.25);
        assert_eq!(slider_value(hits[0].rect, -10.0), 0.0);
    }

    #[test]
    fn the_top_bar_has_back_only_when_it_leads_somewhere() {
        let parts = |back| order(&top_bar(800.0, back).hits);
        assert_eq!(parts(true), [Part::Back, Part::More]);
        assert_eq!(parts(false), [Part::More]);
        let top = top_bar(800.0, false);
        assert_eq!(top.hits[0].rect.right, 784.0);
        assert!(top.title.unwrap().right < top.hits[0].rect.left);
        assert_eq!(top_bar(60.0, true).title, None);
    }

    fn state() -> PlayerScreenState {
        crate::present(player::Player::new().model())
    }

    #[test]
    fn controls_follow_the_screen_and_the_window() {
        let state = state();
        let c = Controls {
            state: &state,
            full_screen: true,
            can_go_back: false,
        };
        assert!(!c.enabled(Part::Seek) && !c.enabled(Part::Back) && c.enabled(Part::More));
        assert_eq!(
            c.icon(Part::FullScreen).map(|i| i.name),
            Some("FullscreenExit")
        );
        assert_eq!(c.label(Part::FullScreen), labels::EXIT_FULL_SCREEN);
        assert_eq!(c.icon(Part::Seek), None);
    }

    #[test]
    fn the_volume_follows_its_drag_and_the_seek_waits_for_the_release() {
        let (volume, intent) = Drag::to(Part::Volume, 1.5).unwrap();
        assert_eq!(volume, Drag::Volume(1.0));
        assert!(matches!(intent, Some(PlayerIntent::SetVolume { .. })));
        assert_eq!(volume_level(&state(), Some(volume)), 1.0);

        let (seek, intent) = Drag::to(Part::Seek, 0.5).unwrap();
        assert_eq!(intent, None);
        let t = Timepoint {
            time_us: 0,
            length_us: 10_000_000,
            rate: 1.0,
            system_date_us: None,
        };
        assert_eq!(seek_position(Some(&t), Some(seek), 0), 0.5);
        assert_eq!(elapsed_us(Some(&t), Some(seek), 0), Some(5_000_000));
        let mut state = state();
        state.timepoint = Some(t);
        assert_eq!(
            seek.end(&state),
            Some(PlayerIntent::SeekTo { time_us: 5_000_000 })
        );
        assert_eq!(volume.end(&state), None);
        assert_eq!(Drag::to(Part::Next, 0.5), None);
    }
}
