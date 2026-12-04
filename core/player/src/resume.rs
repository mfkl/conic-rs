//! Resuming a session in a later run: what is saved, when, and where.
//!
//! [`Autosave`] decides from each new model whether to write a [`Snapshot`]
//! (the queue and position) or clear it. It is pure; the runtime hands its
//! decisions to a [`Store`]. A shell starting a player sends the stored
//! snapshot back with [`crate::Intent::Restore`].

use std::fs;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{MediaItem, PlayerModel, Status};

/// While playing, the position is saved at most this often. Pauses, seeks
/// while paused and queue changes are saved at once.
pub const SAVE_PERIOD_US: i64 = 5_000_000;

/// The queue and the position in it, as saved between runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub items: Vec<SavedItem>,
    pub index: usize,
    pub time_us: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedItem {
    pub source: Source,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Path(PathBuf),
    /// An MRL that still opens in a later run, such as `file://` or `http://`.
    Mrl(String),
    /// A document the shell opens again by its URI
    /// ([`platform::Effect::OpenDocument`]).
    Document(String),
}

impl SavedItem {
    /// `None` when the item cannot be opened in a later run: a file
    /// descriptor the shell gave no URI for.
    pub fn of(item: &MediaItem) -> Option<Self> {
        let source = match (&item.uri, &item.mrl) {
            (Some(uri), _) => Source::Document(uri.clone()),
            (None, Some(mrl)) if mrl.starts_with("fd://") => return None,
            (None, Some(mrl)) => Source::Mrl(mrl.clone()),
            (None, None) => Source::Path(item.path.clone()),
        };
        Some(SavedItem {
            source,
            title: item.title.clone(),
        })
    }
}

impl Snapshot {
    /// The model's queue and position at `now_us`. Items that cannot be
    /// opened again are left out; `None` if the current one is among them.
    pub fn of(model: &PlayerModel, now_us: i64) -> Option<Self> {
        let current = model.index?;
        let mut items = Vec::new();
        let mut index = None;
        for (i, item) in model.queue.iter().enumerate() {
            match SavedItem::of(item) {
                Some(saved) => {
                    if i == current {
                        index = Some(items.len());
                    }
                    items.push(saved);
                }
                None if i == current => return None,
                None => {}
            }
        }
        Some(Snapshot {
            items,
            index: index?,
            time_us: model.timepoint.map(|t| t.time_at(now_us)).unwrap_or(0),
        })
    }
}

/// What to do with the store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Save {
    Write(Snapshot),
    /// Nothing to resume: the queue ended, or its current item cannot be
    /// opened again.
    Clear,
}

#[derive(Debug, Default)]
enum Stored {
    /// Whatever an earlier run left.
    #[default]
    Unknown,
    Written {
        snapshot: Snapshot,
        at_us: i64,
    },
    Cleared,
}

/// Decides when the session is saved. See [`SAVE_PERIOD_US`].
#[derive(Debug, Default)]
pub struct Autosave {
    stored: Stored,
}

impl Autosave {
    pub fn new() -> Self {
        Self::default()
    }

    /// What to store now that the model is `model`, at `now_us`.
    pub fn check(&mut self, model: &PlayerModel, now_us: i64) -> Option<Save> {
        let snapshot = match model.status {
            // Idle: nothing opened yet, and a restore may be on its way.
            // Error: keep what was saved before.
            Status::Idle | Status::Error => return None,
            Status::Ended => None,
            Status::Opening | Status::Playing | Status::Paused => Snapshot::of(model, now_us),
        };
        let Some(snapshot) = snapshot else {
            if matches!(self.stored, Stored::Cleared) {
                return None;
            }
            self.stored = Stored::Cleared;
            return Some(Save::Clear);
        };
        if let Stored::Written {
            snapshot: last,
            at_us,
        } = &self.stored
        {
            let same_place = last.items == snapshot.items && last.index == snapshot.index;
            let moved = last.time_us != snapshot.time_us;
            let due = model.status != Status::Playing || now_us - at_us >= SAVE_PERIOD_US;
            if same_place && !(moved && due) {
                return None;
            }
        }
        self.stored = Stored::Written {
            snapshot: snapshot.clone(),
            at_us: now_us,
        };
        Some(Save::Write(snapshot))
    }
}

/// Where the runtime keeps the session.
pub trait Store: Send {
    fn save(&mut self, snapshot: &Snapshot) -> io::Result<()>;
    fn clear(&mut self) -> io::Result<()>;
}

/// The session as a JSON file, replaced whole on each save.
#[derive(Clone, Debug)]
pub struct FileStore {
    path: PathBuf,
}

const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    #[serde(flatten)]
    snapshot: Snapshot,
}

impl FileStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        FileStore { path: path.into() }
    }

    /// The saved session, if there is one this version can read.
    pub fn load(&self) -> Option<Snapshot> {
        let bytes = fs::read(&self.path).ok()?;
        let file: File = serde_json::from_slice(&bytes).ok()?;
        (file.version == VERSION).then_some(file.snapshot)
    }
}

impl Store for FileStore {
    fn save(&mut self, snapshot: &Snapshot) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let file = File {
            version: VERSION,
            snapshot: snapshot.clone(),
        };
        let json = serde_json::to_vec(&file).map_err(io::Error::other)?;
        // Write aside, then rename over: a kill mid-write leaves the old file.
        let temp = self.path.with_extension("tmp");
        fs::write(&temp, json)?;
        fs::rename(&temp, &self.path)
    }

    fn clear(&mut self) -> io::Result<()> {
        match fs::remove_file(&self.path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}
