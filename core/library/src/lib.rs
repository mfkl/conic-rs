//! What media there is to play. For the slice, the media files of one local
//! folder; the media library and network browsing come later.

pub mod folder;

pub use folder::{FolderEntry, MEDIA_EXTENSIONS, is_media, media_in, natural_cmp};
