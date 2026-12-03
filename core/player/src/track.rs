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
