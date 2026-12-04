//! User-visible strings. English only for the slice; gettext `.po` catalogs
//! come later.

use player::Track;

/// A media time as `m:ss`, or `h:mm:ss` from one hour on. Shells call this
/// when the second shown changes while they animate a timepoint.
pub fn format_time(time_us: i64) -> String {
    let total = time_us.max(0) / 1_000_000;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// A media length, or `--:--` when unknown.
pub fn format_length(length_us: Option<i64>) -> String {
    length_us.map_or_else(|| "--:--".to_owned(), format_time)
}

/// "2 / 5" for the second item of five; empty for a single item.
pub fn format_queue_position(index: usize, len: usize) -> String {
    if len > 1 {
        format!("{} / {len}", index + 1)
    } else {
        String::new()
    }
}

/// The label of a track: libvlc's name when it has one, else the language,
/// else "Track n" (1-based position in its list).
pub fn track_label(track: &Track, position: usize) -> String {
    if let Some(name) = &track.name {
        return name.clone();
    }
    match track.language.as_deref() {
        Some(code) => language_name(code).map_or_else(|| code.to_owned(), str::to_owned),
        None => format!("Track {}", position + 1),
    }
}

/// English names for ISO 639-1 and 639-2 codes. A placeholder until the
/// string catalog lands.
fn language_name(code: &str) -> Option<&'static str> {
    Some(match code.to_ascii_lowercase().as_str() {
        "en" | "eng" => "English",
        "fr" | "fra" | "fre" => "French",
        "de" | "deu" | "ger" => "German",
        "es" | "spa" => "Spanish",
        "it" | "ita" => "Italian",
        "ja" | "jpn" => "Japanese",
        "pt" | "por" => "Portuguese",
        "ru" | "rus" => "Russian",
        "zh" | "zho" | "chi" => "Chinese",
        _ => return None,
    })
}

pub const PLAY: &str = "Play";
pub const PAUSE: &str = "Pause";
pub const SUBTITLES_OFF: &str = "Off";
pub const PREVIOUS: &str = "Previous";
pub const NEXT: &str = "Next";
/// The name of the system's notification channel (Android) for playback.
pub const PLAYBACK: &str = "Playback";

pub fn cannot_play(title: &str) -> String {
    format!("Cannot play {title}")
}

/// A file size as Windows Explorer shows it: "820 bytes", "12.4 KB",
/// "1.5 GB" (units of 1024).
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} bytes");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

pub const COLUMN_NAME: &str = "Name";
pub const COLUMN_TYPE: &str = "Type";
pub const COLUMN_SIZE: &str = "Size";
pub const NO_MEDIA: &str = "No media files in this folder";

pub fn cannot_open_folder(name: &str) -> String {
    format!("Cannot open {name}")
}
