use std::path::{Path, PathBuf};

/// One entry of the queue: a local file for now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaItem {
    pub path: PathBuf,
    /// Shown until the media's own metadata says otherwise.
    pub title: String,
}

impl MediaItem {
    pub fn from_path(path: impl AsRef<Path>) -> Self {
        let path = path.as_ref().to_path_buf();
        let title = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        MediaItem { path, title }
    }
}
