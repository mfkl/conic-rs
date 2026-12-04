//! The thumbnailer over the real libvlc: PNG files in a cache folder.

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use player::thumbnails::Thumbnailer;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn cache(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("conic-thumbs-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn a_thumbnail_is_made_once_then_comes_from_the_cache() {
    let dir = cache("once");
    let (tx, rx) = mpsc::channel();
    let thumbs = Thumbnailer::new(&[], &dir, 160, 90, move |key, file| {
        let _ = tx.send((key, file));
    })
    .expect("libvlc starts");

    assert_eq!(thumbs.request(7, &fixture("tracks.mkv")), None);
    let (key, file) = rx.recv_timeout(Duration::from_secs(10)).expect("an answer");
    assert_eq!(key, 7);
    let file = file.expect("a picture");
    let bytes = std::fs::read(&file).unwrap();
    assert!(bytes.starts_with(b"\x89PNG"), "a PNG file");
    assert!(file.starts_with(&dir));

    assert_eq!(thumbs.request(8, &fixture("tracks.mkv")), Some(file));
    assert!(
        rx.try_recv().is_err(),
        "a cached thumbnail makes no callback"
    );
}

#[test]
fn a_file_with_no_picture_answers_none() {
    let dir = cache("none");
    let not_media = dir.join("not media.mkv");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&not_media, b"not a video at all").unwrap();
    let (tx, rx) = mpsc::channel();
    let thumbs = Thumbnailer::new(&[], dir.join("cache"), 160, 90, move |key, file| {
        let _ = tx.send((key, file));
    })
    .unwrap();
    assert_eq!(thumbs.request(1, &not_media), None);
    assert_eq!(rx.recv_timeout(Duration::from_secs(15)).unwrap(), (1, None));
    assert_eq!(thumbs.request(2, &dir.join("missing.mkv")), None);
}
