//! File types Rustphin can decode for thumbnails.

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
}
