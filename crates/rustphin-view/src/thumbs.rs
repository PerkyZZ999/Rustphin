//! File types Rustphin can make thumbnails of.

use rustphin_platform::thumbnails::Original;

/// What the thumbnail of a file of type `mime` is made from, when it can
/// have one: a picture, a PDF's first page or a video's first frame.
pub fn original(mime: &str) -> Option<Original> {
    if has_thumbnail(mime) {
        Some(Original::Picture)
    } else if mime == "application/pdf" {
        Some(Original::Pdf)
    } else if mime.starts_with("video/") {
        Some(Original::Video)
    } else {
        None
    }
}

/// Which pictures may be shown small instead of their type's icon: those the
/// thumbnailer can decode.
pub fn has_thumbnail(mime: &str) -> bool {
    matches!(
        mime,
        "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/bmp" | "image/x-bmp"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_decodable_pictures_get_thumbnails() {
        assert!(has_thumbnail("image/png"));
        assert!(has_thumbnail("image/jpeg"));
        assert!(!has_thumbnail("image/svg+xml"));
        assert!(!has_thumbnail("video/mp4"));
    }

    #[test]
    fn pictures_pdfs_and_videos_have_thumbnails_and_other_types_keep_their_icon() {
        assert_eq!(original("image/webp"), Some(Original::Picture));
        assert_eq!(original("application/pdf"), Some(Original::Pdf));
        assert_eq!(original("video/x-matroska"), Some(Original::Video));
        assert_eq!(original("audio/mpeg"), None);
        assert_eq!(original("application/zip"), None);
    }
}
