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
    /// A URI the shell can open again in a later run (an Android
    /// `content://` URI), for an `mrl` that does not outlive the process,
    /// such as a file descriptor.
    pub uri: Option<String>,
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
            uri: None,
        }
    }

    pub fn from_mrl(mrl: impl Into<String>, title: impl Into<String>) -> Self {
        MediaItem {
            path: PathBuf::new(),
            mrl: Some(mrl.into()),
            title: title.into(),
            uri: None,
        }
    }

    /// The same item, reopened in a later run through `uri`.
    pub fn with_uri(self, uri: impl Into<String>) -> Self {
        MediaItem {
            uri: Some(uri.into()),
            ..self
        }
    }
}
