//! The quick preview's rules and words (S16, R-023, docs/history/plans.md),
//! free of any toolkit. What is read is `rustphin_platform::preview`'s.

use std::{path::Path, time::Duration};

use jiff::tz::TimeZone;
use rustphin_platform::{
    preview::{Folder, MediaDetails, RenderError},
    thumbnails::ThumbError,
};

use crate::format;

/// A read longer than this gives way to the facts.
pub const READ_TIME: Duration = Duration::from_secs(2);
/// Space reads running at once across the process.
pub const READS: usize = 2;
/// How far a picture may be drawn larger than it is.
pub const UPSCALE: f32 = 2.0;
/// The share of the window the card fills (D-044).
pub const SHARE: f32 = 0.8;
/// The keys under the preview, as they are read out.
pub const KEYS: &str =
    "Left or Up previous, Right or Down next, Enter opens, Space or Escape closes";
/// What follows the footer's left and up arrows, which are icons (W-184).
pub const KEYS_PREVIOUS: &str = "previous \u{b7}";
/// What follows the footer's right and down arrows.
pub const KEYS_NEXT: &str = "next \u{b7} Enter opens \u{b7} Space or Escape closes";
/// What the facts say of a type that has no preview.
pub const NO_PREVIEW: &str = "No preview for this type.";
/// What the facts say of a read that took longer than [`READ_TIME`].
pub const TOO_SLOW: &str = "Taking too long to preview.";
/// What follows a text that was cut.
pub const TEXT_CUT: &str = "Showing up to 512 KiB or 8,192 lines.";

/// What an entry previews as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Decoded: the types the thumbnailer reads.
    Picture,
    /// The first page of a PDF, rendered separately.
    Pdf,
    /// A still from the first decodable video frame.
    Video,
    /// Media facts and an existing cached thumbnail, where available.
    Audio,
    /// The head of the file, as text.
    Text,
    /// What it holds.
    Folder,
    /// A thumbnail already in the cache, else the facts.
    Cached,
    /// Its name tells no type: its first bytes say text or not.
    Sniff,
}

/// What an entry of type `mime` previews as. `is_text`: whether that type
/// is a kind of plain text.
pub fn kind(mime: &str, is_folder: bool, is_text: bool) -> Kind {
    if is_folder {
        return Kind::Folder;
    }
    if crate::thumbs::has_thumbnail(mime) {
        return Kind::Picture;
    }
    if mime == "application/pdf" {
        return Kind::Pdf;
    }
    if mime.starts_with("video/") {
        return Kind::Video;
    }
    if mime.starts_with("audio/") && !mime.ends_with("mpegurl") {
        return Kind::Audio;
    }
    if mime == rustphin_platform::mime::UNKNOWN {
        return Kind::Sniff;
    }
    // SVG's parent is XML, which is text; it previews as the picture it is.
    let media = ["image/", "audio/"]
        .iter()
        .any(|group| mime.starts_with(group));
    if is_text && !media {
        Kind::Text
    } else {
        Kind::Cached
    }
}

/// [`Kind::Sniff`] answered by the type its content tells.
pub fn sniffed(mime: &str) -> Kind {
    if mime == "application/pdf" {
        Kind::Pdf
    } else if mime.starts_with("video/") {
        Kind::Video
    } else if mime.starts_with("audio/") && !mime.ends_with("mpegurl") {
        Kind::Audio
    } else if mime.starts_with("text/") {
        Kind::Text
    } else {
        Kind::Cached
    }
}

/// What the body says while `kind` is read.
pub fn reading(kind: Kind) -> &'static str {
    match kind {
        Kind::Audio => "Reading audio details\u{2026}",
        Kind::Video => "Rendering a video still\u{2026}",
        Kind::Pdf => "Rendering the first page\u{2026}",
        Kind::Picture => "Reading the picture\u{2026}",
        Kind::Text => "Reading the text\u{2026}",
        Kind::Folder => "Reading the folder\u{2026}",
        Kind::Cached | Kind::Sniff => "Reading the file\u{2026}",
    }
}

/// The quiet line after the name: the type, the size, a picture's own
/// dimensions.
pub fn detail(type_name: &str, size: Option<u64>, original: Option<(u32, u32)>) -> String {
    let mut parts = Vec::new();
    if !type_name.is_empty() {
        parts.push(type_name.to_owned());
    }
    if let Some(size) = size {
        parts.push(format::size(size));
    }
    if let Some((width, height)) = original {
        parts.push(format!("{width} \u{d7} {height}"));
    }
    parts.join(" \u{b7} ")
}

/// A compact line of known audio or video facts.
pub fn media_summary(details: &MediaDetails) -> String {
    let mut parts = Vec::new();
    if let Some(duration) = details.duration {
        let seconds = duration.as_secs();
        let hours = seconds / 3600;
        let minutes = (seconds / 60) % 60;
        let seconds = seconds % 60;
        parts.push(if hours > 0 {
            format!("{hours}:{minutes:02}:{seconds:02}")
        } else {
            format!("{minutes}:{seconds:02}")
        });
    }
    if let Some((width, height)) = details.dimensions {
        parts.push(format!("{width} \u{d7} {height}"));
    }
    if let Some(codec) = &details.codec {
        parts.push(codec.to_ascii_uppercase());
    }
    if let Some(rate) = details.sample_rate {
        parts.push(format!("{} kHz", f64::from(rate) / 1000.0));
    }
    if let Some(channels) = details.channels {
        let words = format::plural(usize::from(channels), "channel", "channels");
        parts.push(format!("{channels} {words}"));
    }
    parts.join(" \u{b7} ")
}

/// "3 of 24".
pub fn position(row: usize, count: usize) -> String {
    format!("{} of {}", format::count(row + 1), format::count(count))
}

/// The button that opens the entry: with `application`, the type's default.
pub fn open_label(is_folder: bool, application: Option<&str>) -> String {
    match application {
        _ if is_folder => "Open folder".to_owned(),
        Some(name) => format!("Open with {name}"),
        None => "Open".to_owned(),
    }
}

/// How large a picture of `pixels` (as read) and `original` (as it is) is
/// drawn in `room`, in points at `scale`: fitted, never past [`UPSCALE`]
/// times its own size.
pub fn fitted(original: (u32, u32), room: (f32, f32), scale: f32) -> (f32, f32) {
    let (width, height) = (original.0.max(1) as f32, original.1.max(1) as f32);
    let factor = (room.0.max(1.0) / width)
        .min(room.1.max(1.0) / height)
        .min(UPSCALE / scale.max(0.1));
    (width * factor, height * factor)
}

/// A folder's count in words.
pub fn held(folder: &Folder) -> String {
    let words = format::plural(folder.count, "item", "items");
    let count = format::count(folder.count);
    match (folder.count, folder.more) {
        (0, _) => "This folder is empty.".to_owned(),
        (_, true) => format!("More than {count} {words}"),
        (_, false) => format!("{count} {words}"),
    }
}

/// Why a picture was not shown.
pub fn picture_failed(error: &ThumbError) -> String {
    match error {
        ThumbError::TooLarge => {
            "This picture is over the preview limit (Settings \u{203a} Views). Open it to see it."
                .to_owned()
        }
        // The decoder's own words say nothing to the user (F-16).
        ThumbError::Unreadable(_) => {
            "This picture could not be read. It may be damaged.".to_owned()
        }
        ThumbError::Unfinished => TOO_SLOW.to_owned(),
        ThumbError::Io(error) => format!(
            "This picture could not be read: {}.",
            crate::operations::plain(&error.to_string())
        ),
    }
}

/// What the fallback says when a page or frame could not be rendered.
pub fn render_failed(kind: Kind, error: RenderError) -> &'static str {
    match (kind, error) {
        (Kind::Pdf, RenderError::Unavailable) => {
            "PDF preview requires Poppler, Bubblewrap and prlimit."
        }
        (_, RenderError::Unavailable) => "Video stills require FFmpeg, Bubblewrap and prlimit.",
        (Kind::Pdf, RenderError::TooLarge) => {
            "This PDF is over the preview limit (Settings \u{203a} Views)."
        }
        (_, RenderError::TooLarge) => {
            "This video is over the preview limit (Settings \u{203a} Views)."
        }
        (_, RenderError::Deadline) => TOO_SLOW,
        (Kind::Pdf, _) => {
            "Could not show the first page. The PDF may be damaged or password-protected."
        }
        (_, _) => "Could not show a still from this video.",
    }
}

/// Why a text or a folder was not shown.
pub fn read_failed(kind: Kind, error: &std::io::Error) -> String {
    let what = if kind == Kind::Folder {
        "folder"
    } else {
        "file"
    };
    format!("This {what} could not be read: {error}.")
}

/// The facts under an entry with no preview.
pub fn facts(
    type_name: &str,
    size: Option<u64>,
    modified: Option<i64>,
    path: &Path,
    zone: &TimeZone,
) -> Vec<(&'static str, String)> {
    let mut facts = Vec::new();
    if !type_name.is_empty() {
        facts.push(("Type", type_name.to_owned()));
    }
    if let Some(size) = size {
        facts.push(("Size", format::size(size)));
    }
    if let Some(modified) = modified {
        facts.push(("Modified", format::timestamp(modified, zone)));
    }
    if let Some(folder) = path.parent() {
        facts.push((
            "Location",
            rustphin_core::display_name(folder.as_os_str().as_encoded_bytes()).into_owned(),
        ));
    }
    facts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_type_previews_as_the_plan_says() {
        assert_eq!(kind("image/jpeg", false, false), Kind::Picture);
        assert_eq!(kind("text/markdown", false, true), Kind::Text);
        assert_eq!(kind("application/json", false, true), Kind::Text);
        assert_eq!(kind("application/pdf", false, false), Kind::Pdf);
        assert_eq!(kind("video/mp4", false, false), Kind::Video);
        assert_eq!(kind("audio/flac", false, false), Kind::Audio);
        assert_eq!(kind("inode/directory", true, false), Kind::Folder);
        assert_eq!(kind("application/octet-stream", false, false), Kind::Sniff);
    }

    #[test]
    fn a_picture_or_film_that_is_text_underneath_shows_no_source() {
        assert_eq!(kind("image/svg+xml", false, true), Kind::Cached);
        assert_eq!(kind("audio/x-mpegurl", false, true), Kind::Cached);
    }

    #[test]
    fn a_name_that_tells_nothing_is_told_by_content() {
        assert_eq!(sniffed("text/x-shellscript"), Kind::Text);
        assert_eq!(sniffed("application/x-executable"), Kind::Cached);
    }

    #[test]
    fn a_picture_is_fitted_and_never_drawn_past_twice_its_size() {
        assert_eq!(fitted((4000, 3000), (800.0, 800.0), 1.0), (800.0, 600.0));
        assert_eq!(fitted((100, 50), (800.0, 800.0), 1.0), (200.0, 100.0));
        assert_eq!(fitted((100, 50), (800.0, 800.0), 2.0), (100.0, 50.0));
    }

    #[test]
    fn the_header_and_footer_say_what_and_where() {
        let said = detail("JPEG image", Some(4096), Some((4032, 3024)));
        assert!(said.starts_with("JPEG image \u{b7} "), "{said}");
        assert!(said.ends_with(" \u{b7} 4032 \u{d7} 3024"), "{said}");
        assert_eq!(position(2, 24), "3 of 24");
        assert_eq!(open_label(false, Some("Kate")), "Open with Kate");
        assert_eq!(open_label(true, Some("Dolphin")), "Open folder");
    }

    #[test]
    fn a_folder_counted_to_the_limit_says_more_than() {
        let folder = |count, more| Folder {
            count,
            more,
            first: Vec::new(),
        };
        assert!(held(&folder(100_000, true)).starts_with("More than 100"));
        assert_eq!(held(&folder(1, false)), "1 item");
        assert_eq!(held(&folder(0, false)), "This folder is empty.");
    }

    #[test]
    fn a_damaged_picture_says_it_could_not_be_read() {
        let said = picture_failed(&ThumbError::Unreadable("bad header".into()));
        assert_eq!(said, "This picture could not be read. It may be damaged.");
    }
}
