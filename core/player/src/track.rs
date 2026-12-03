#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrackKind {
    Audio,
    Video,
    Subtitle,
}

/// An elementary stream of the current media, as libvlc describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    /// libvlc's string id, used to select the track.
    pub id: String,
    pub kind: TrackKind,
    pub name: Option<String>,
    /// Language code as found in the media, such as "eng" or "fr".
    pub language: Option<String>,
    pub description: Option<String>,
    pub selected: bool,
}

/// The size a video shows at, in square pixels (its sample aspect ratio
/// applied), before any rotation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoSize {
    pub width: u32,
    pub height: u32,
}
