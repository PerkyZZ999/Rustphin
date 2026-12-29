//! The tags, the rating and the comment of a file, in the extended
//! attributes that KDE's applications read and write (I-05): what Dolphin
//! shows, Rustphin shows, and the other way round.

use std::path::Path;

use rustphin_core::{Fs, RealFs};

/// Tags, with commas between them.
pub const TAGS: &str = "user.xdg.tags";
/// The rating, 0 to 10: 2 for each star.
pub const RATING: &str = "user.baloo.rating";
/// The comment.
pub const COMMENT: &str = "user.xdg.comment";

/// What the user noted on a file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Marks {
    /// The tags, in their order.
    pub tags: Vec<String>,
    /// The rating, 1 to 10; 0 for none.
    pub rating: u8,
    /// The comment, or nothing.
    pub comment: String,
}

impl Marks {
    /// Whether nothing is noted.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The marks of the entry at `path`; none for a link, and where the
/// filesystem stores none. Call off the UI thread.
pub fn read(path: &Path) -> Marks {
    let text = |name| {
        let value = RealFs.attribute(path, name).ok().flatten()?;
        Some(String::from_utf8_lossy(&value).into_owned())
    };
    Marks {
        tags: text(TAGS).map(|text| tags(&text)).unwrap_or_default(),
        rating: text(RATING)
            .and_then(|text| text.trim().parse::<u8>().ok())
            .filter(|rating| *rating <= 10)
            .unwrap_or(0),
        comment: text(COMMENT).unwrap_or_default(),
    }
}

/// The tags in `text`, with commas between them: each once, without the
/// spaces around it.
pub fn tags(text: &str) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    for tag in text.split(',').map(str::trim) {
        if !tag.is_empty() && !tags.iter().any(|known| known == tag) {
            tags.push(tag.to_owned());
        }
    }
    tags
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn what_kde_writes_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, "x").unwrap();
        assert!(read(&path).is_empty());
        let set = |name, value: &str| RealFs.set_attribute(&path, name, Some(value.as_bytes()));
        set(TAGS, "holiday, Sea ,holiday,").unwrap();
        set(RATING, "7").unwrap();
        set(COMMENT, "From the boat").unwrap();
        assert_eq!(
            read(&path),
            Marks {
                tags: vec!["holiday".into(), "Sea".into()],
                rating: 7,
                comment: "From the boat".into()
            }
        );
        // Not from KDE.
        set(RATING, "200").unwrap();
        assert_eq!(read(&path).rating, 0);
        std::os::unix::fs::symlink(&path, dir.path().join("link")).unwrap();
        assert!(read(&dir.path().join("link")).is_empty());
    }
}
