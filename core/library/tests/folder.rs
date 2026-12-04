use std::cmp::Ordering;
use std::fs;

use library::{is_media, media_in, natural_cmp};

#[test]
fn numbers_sort_as_numbers_and_case_does_not_matter() {
    let mut names = vec![
        "Episode 10.mkv",
        "episode 2.mkv",
        "Episode 1.mkv",
        "b.mp3",
        "A.mp4",
    ];
    names.sort_by(|a, b| natural_cmp(a, b));
    assert_eq!(
        names,
        [
            "A.mp4",
            "b.mp3",
            "Episode 1.mkv",
            "episode 2.mkv",
            "Episode 10.mkv"
        ]
    );
    assert_eq!(natural_cmp("clip 007", "clip 7"), Ordering::Equal);
    assert_eq!(natural_cmp("clip", "clip 1"), Ordering::Less);
}

#[test]
fn media_is_told_by_its_extension() {
    assert!(is_media("a/Movie.MKV".as_ref()));
    assert!(is_media("song.flac".as_ref()));
    assert!(!is_media("notes.txt".as_ref()));
    assert!(!is_media("no_extension".as_ref()));
}

#[test]
fn a_folder_lists_its_media_files_only() {
    let dir = std::env::temp_dir().join(format!("conic-folder-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("Season 2.mkv")).unwrap();
    for name in [
        "clip 10.mkv",
        "clip 9.mp4",
        "cover.jpg",
        "notes.txt",
        "song.mp3",
    ] {
        fs::write(dir.join(name), b"1234").unwrap();
    }
    let entries = media_in(&dir).unwrap();
    let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["clip 9.mp4", "clip 10.mkv", "song.mp3"]);
    assert_eq!(entries[0].size, 4);
    assert_eq!(entries[0].path, dir.join("clip 9.mp4"));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_missing_folder_is_an_error() {
    assert!(media_in("/no/such/folder/anywhere".as_ref()).is_err());
}
