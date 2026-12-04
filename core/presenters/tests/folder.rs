//! The folder presenter with a fake thumbnailer, and the desktop navigator.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};

use presenters::desktop::{Navigator, Screen};
use presenters::format::format_size;
use presenters::{FolderPresenter, PlaybackStatus, PlayerIntent, Thumbnails};

/// Records requests; "cached.mkv" is in the cache already.
#[derive(Default)]
struct FakeThumbs {
    requests: RefCell<Vec<(u64, PathBuf)>>,
    cancels: RefCell<usize>,
}

impl Thumbnails for &FakeThumbs {
    fn request(&self, key: u64, path: &Path) -> Option<PathBuf> {
        self.requests.borrow_mut().push((key, path.to_owned()));
        (path.file_name()? == "cached.mkv").then(|| PathBuf::from("/cache/cached.png"))
    }
    fn cancel_all(&self) {
        *self.cancels.borrow_mut() += 1;
    }
}

fn folder(name: &str, files: &[&str]) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("conic-folder-presenter-{}", std::process::id()))
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    for f in files {
        fs::write(dir.join(f), vec![0u8; 2048]).unwrap();
    }
    dir
}

#[test]
fn rows_show_name_type_and_size_in_natural_order() {
    let dir = folder("rows", &["clip 10.mkv", "clip 9.mp4", "readme.txt"]);
    let mut p = FolderPresenter::<&FakeThumbs>::new(None);
    p.open(&dir);
    let s = p.state();
    assert_eq!(s.title, "rows");
    assert_eq!(s.columns, ["Name", "Type", "Size"]);
    let rows: Vec<_> = s
        .rows
        .iter()
        .map(|r| (r.name.as_str(), r.kind.as_str(), r.size.as_str()))
        .collect();
    assert_eq!(
        rows,
        [("clip 9", "MP4", "2.0 KB"), ("clip 10", "MKV", "2.0 KB")]
    );
    assert_eq!(s.empty_text, None);
}

#[test]
fn an_empty_or_missing_folder_says_why() {
    let mut p = FolderPresenter::<&FakeThumbs>::new(None);
    p.open(&folder("empty", &["notes.txt"]));
    assert_eq!(
        p.state().empty_text.as_deref(),
        Some("No media files in this folder")
    );
    p.open(Path::new("/no/such/place"));
    assert_eq!(p.state().empty_text.as_deref(), Some("Cannot open place"));
    assert!(p.state().rows.is_empty());
}

#[test]
fn thumbnails_fill_in_and_late_ones_for_another_folder_are_dropped() {
    let thumbs = FakeThumbs::default();
    let mut p = FolderPresenter::new(Some(&thumbs));
    p.open(&folder("thumbs", &["a.mkv", "cached.mkv"]));
    assert_eq!(
        p.state().rows[1].thumbnail.as_deref(),
        Some(Path::new("/cache/cached.png")),
        "a cached thumbnail shows at once"
    );
    let key_a = thumbs.requests.borrow()[0].0;
    assert_eq!(
        p.thumbnail_ready(key_a, Some("/cache/a.png".into())),
        Some(0)
    );
    assert_eq!(
        p.state().rows[0].thumbnail.as_deref(),
        Some(Path::new("/cache/a.png"))
    );
    assert_eq!(
        p.thumbnail_ready(key_a, None),
        None,
        "no picture changes nothing"
    );

    p.open(&folder("other", &["b.mkv"]));
    assert_eq!(
        *thumbs.cancels.borrow(),
        2,
        "each open cancels what is pending"
    );
    assert_eq!(p.thumbnail_ready(key_a, Some("/cache/a.png".into())), None);
    assert_eq!(p.state().rows[0].thumbnail, None);
}

#[test]
fn activating_a_row_plays_the_folder_from_it() {
    let dir = folder("play", &["1.mkv", "2.mkv", "3.mkv"]);
    let mut p = FolderPresenter::<&FakeThumbs>::new(None);
    p.open(&dir);
    assert_eq!(
        p.activate(1),
        Some(PlayerIntent::OpenFiles {
            paths: ["1.mkv", "2.mkv", "3.mkv"].map(|f| dir.join(f)).to_vec(),
            start: 1,
        })
    );
    assert_eq!(p.activate(3), None);
}

#[test]
fn sizes_read_like_explorer() {
    assert_eq!(format_size(820), "820 bytes");
    assert_eq!(format_size(12_700), "12.4 KB");
    assert_eq!(format_size(150 * 1024 * 1024), "150 MB");
    assert_eq!(format_size(1_610_612_736), "1.5 GB");
}

#[test]
fn back_returns_to_the_folder_media_was_played_from_and_pauses() {
    let mut n = Navigator::default();
    assert_eq!(n.screen(), Screen::Player);
    assert_eq!(n.back(PlaybackStatus::Idle), (false, None), "no folder yet");
    assert_eq!(n.folder_opened(), Screen::Folder);
    assert!(!n.can_go_back(), "already on the folder");
    assert_eq!(n.media_opened(), Screen::Player);
    assert!(n.can_go_back());
    assert_eq!(
        n.back(PlaybackStatus::Playing),
        (true, Some(PlayerIntent::PlayPause))
    );
    assert_eq!(n.screen(), Screen::Folder);
    n.media_opened();
    assert_eq!(n.back(PlaybackStatus::Paused), (true, None));
}
