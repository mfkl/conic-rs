//! A folder of media as a list: one row per media file, its thumbnail once
//! there is one. Activating a row plays the folder from it.
//!
//! The presenter lives on the shell's UI thread and holds no lock:
//! thumbnails arrive from the thumbnailer's threads, and the shell hands
//! them back with [`FolderPresenter::thumbnail_ready`].

use std::path::{Path, PathBuf};

use library::FolderEntry;

use crate::PlayerIntent;
use crate::format;

/// What the folder screen shows. Shells render it as is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderScreenState {
    /// The folder's name.
    pub title: String,
    pub columns: Vec<String>,
    pub rows: Vec<FolderRow>,
    /// Shown instead of the rows when there are none: why.
    pub empty_text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderRow {
    pub name: String,
    pub kind: String,
    pub size: String,
    /// A PNG picture of the media, once made.
    pub thumbnail: Option<PathBuf>,
}

/// Makes thumbnails: [`player::thumbnails::Thumbnailer`], or a fake in tests.
pub trait Thumbnails {
    /// The thumbnail if it is ready; otherwise it is made and comes back to
    /// the shell with `key`.
    fn request(&self, key: u64, path: &Path) -> Option<PathBuf>;
    fn cancel_all(&self);
}

impl Thumbnails for player::thumbnails::Thumbnailer {
    fn request(&self, key: u64, path: &Path) -> Option<PathBuf> {
        player::thumbnails::Thumbnailer::request(self, key, path)
    }

    fn cancel_all(&self) {
        player::thumbnails::Thumbnailer::cancel_all(self);
    }
}

pub struct FolderPresenter<T> {
    thumbnails: Option<T>,
    entries: Vec<FolderEntry>,
    state: FolderScreenState,
    /// Counts opened folders, so thumbnails for an earlier one are dropped.
    generation: u32,
}

impl<T: Thumbnails> FolderPresenter<T> {
    /// Without `thumbnails`, rows show none.
    pub fn new(thumbnails: Option<T>) -> Self {
        FolderPresenter {
            thumbnails,
            entries: Vec::new(),
            state: FolderScreenState::default(),
            generation: 0,
        }
    }

    pub fn state(&self) -> &FolderScreenState {
        &self.state
    }

    /// List the media in `dir` and start making their thumbnails.
    pub fn open(&mut self, dir: &Path) {
        self.generation = self.generation.wrapping_add(1);
        if let Some(t) = &self.thumbnails {
            t.cancel_all();
        }
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| dir.to_string_lossy().into_owned());
        let (entries, empty_text) = match library::media_in(dir) {
            Ok(entries) if entries.is_empty() => (entries, Some(format::NO_MEDIA.to_owned())),
            Ok(entries) => (entries, None),
            Err(_) => (Vec::new(), Some(format::cannot_open_folder(&name))),
        };
        self.state = FolderScreenState {
            title: name,
            columns: [
                format::COLUMN_NAME,
                format::COLUMN_TYPE,
                format::COLUMN_SIZE,
            ]
            .map(str::to_owned)
            .to_vec(),
            rows: entries.iter().map(row).collect(),
            empty_text,
        };
        self.entries = entries;
        if let Some(t) = &self.thumbnails {
            for (i, entry) in self.entries.iter().enumerate() {
                let key = (u64::from(self.generation) << 32) | i as u64;
                self.state.rows[i].thumbnail = t.request(key, &entry.path);
            }
        }
    }

    /// A thumbnail the shell got for `key`. Returns the row it changed.
    pub fn thumbnail_ready(&mut self, key: u64, file: Option<PathBuf>) -> Option<usize> {
        if (key >> 32) as u32 != self.generation {
            return None;
        }
        let row = self.state.rows.get_mut((key & 0xFFFF_FFFF) as usize)?;
        if file.is_none() || row.thumbnail == file {
            return None;
        }
        row.thumbnail = file;
        Some((key & 0xFFFF_FFFF) as usize)
    }

    /// What activating row `index` does: play the folder from it.
    pub fn activate(&self, index: usize) -> Option<PlayerIntent> {
        (index < self.entries.len()).then(|| PlayerIntent::OpenFiles {
            paths: self.entries.iter().map(|e| e.path.clone()).collect(),
            start: index,
        })
    }
}

fn row(entry: &FolderEntry) -> FolderRow {
    let path = Path::new(&entry.name);
    FolderRow {
        name: path
            .file_stem()
            .map_or_else(|| entry.name.clone(), |s| s.to_string_lossy().into_owned()),
        kind: path
            .extension()
            .map(|e| e.to_string_lossy().to_uppercase())
            .unwrap_or_default(),
        size: format::format_size(entry.size),
        thumbnail: None,
    }
}
