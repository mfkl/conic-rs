use std::path::{Path, PathBuf};

/// One entry of the queue: a local file, or an MRL such as `fd://12` for a
/// file a platform picker handed over as a descriptor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaItem {
    pub path: PathBuf,
    /// When set, libvlc opens this instead of `path`.
    pub mrl: Option<String>,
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
        MediaItem {
            path,
            mrl: None,
            title,
        }
    }

    pub fn from_mrl(mrl: impl Into<String>, title: impl Into<String>) -> Self {
        MediaItem {
            path: PathBuf::new(),
            mrl: Some(mrl.into()),
            title: title.into(),
        }
    }
}
