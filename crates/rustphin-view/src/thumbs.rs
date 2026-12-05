//! A pane's thumbnails (S7, W-151), shared by both interfaces: which pictures
//! may be shown small instead of their type's icon, which thumbnails are made,
//! and which are being made by the platform's `Thumbnailer`.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use rustphin_platform::thumbnails::{ThumbSize, Thumbnail, ThumbnailCache, Thumbnailer};

/// Threads making thumbnails for one pane: scale modestly with available cores
/// so image folders decode faster without oversubscribing background work.
fn worker_count() -> usize {
    std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(2, 4))
}
/// Thumbnail answers remembered before the oldest are thrown away.
const MAX_KNOWN: usize = 8192;

/// Which pictures may be shown small instead of their type's icon: those the
/// thumbnailer can decode.
pub fn has_thumbnail(mime: &str) -> bool {
    matches!(
        mime,
        "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/bmp" | "image/x-bmp"
    )
}

/// The pane's thumbnails: which are ready, which are being made.
#[derive(Default)]
pub struct Thumbs {
    thumbnailer: Option<Thumbnailer>,
    known: HashMap<(PathBuf, ThumbSize), Option<PathBuf>>,
    waiting: HashSet<(PathBuf, ThumbSize)>,
    limit: u64,
    shown: bool,
}

impl Thumbs {
    /// Thumbnails of files up to `limit` bytes, shown when `shown` (Settings,
    /// Views); nothing is made until [`Thumbs::start`].
    pub fn new(limit: u64, shown: bool) -> Self {
        Self {
            limit,
            shown,
            ..Self::default()
        }
    }

    /// Starts the worker threads over the user's thumbnail cache; finished
    /// thumbnails arrive on the receiver, for [`Thumbs::remember`]. `None`
    /// when the user has no cache folder.
    pub fn start(&mut self) -> Option<flume::Receiver<Thumbnail>> {
        let cache = ThumbnailCache::for_user()?;
        let (thumbnailer, results) = Thumbnailer::start(cache, worker_count());
        thumbnailer.set_limit(self.limit);
        self.thumbnailer = Some(thumbnailer);
        Some(results)
    }

    /// Whether thumbnails are shown at all.
    pub fn shown(&self) -> bool {
        self.shown
    }

    /// Shows or hides thumbnails; rows are drawn again by the caller.
    pub fn set_shown(&mut self, shown: bool) {
        self.shown = shown;
    }

    /// Changes the largest file given a thumbnail; what was known is
    /// forgotten so the new limit applies everywhere.
    pub fn set_limit(&mut self, limit: u64) {
        if self.limit == limit {
            return;
        }
        self.limit = limit;
        if let Some(thumbnailer) = &self.thumbnailer {
            thumbnailer.set_limit(limit);
        }
        self.known.clear();
        self.waiting.clear();
    }

    /// The thumbnail of `file` if made; asks for it otherwise.
    pub fn get(&mut self, file: PathBuf, size: ThumbSize) -> Option<PathBuf> {
        let key = (file, size);
        if let Some(known) = self.known.get(&key) {
            return known.clone();
        }
        if let Some(thumbnailer) = &self.thumbnailer
            && self.waiting.insert(key.clone())
            && let Some(dropped) = thumbnailer.request(key.0, key.1)
        {
            self.waiting.remove(&dropped);
        }
        None
    }

    /// Notes a finished request.
    pub fn remember(&mut self, done: Thumbnail) {
        let key = (done.file, done.size);
        self.waiting.remove(&key);
        if self.known.len() >= MAX_KNOWN {
            self.known.clear();
        }
        self.known.insert(key, done.thumb);
    }

    /// Drops the requests not started yet (another folder opened).
    pub fn drop_waiting(&mut self) {
        if let Some(thumbnailer) = &self.thumbnailer {
            for dropped in thumbnailer.clear() {
                self.waiting.remove(&dropped);
            }
        }
    }

    /// Forgets what is known about the files in `folder` (it was read again).
    pub fn forget_folder(&mut self, folder: &Path) {
        self.known
            .retain(|(file, _), _| file.parent() != Some(folder));
    }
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

    fn done(file: &str, thumb: Option<&str>) -> Thumbnail {
        Thumbnail {
            file: PathBuf::from(file),
            size: ThumbSize::Normal,
            thumb: thumb.map(PathBuf::from),
        }
    }

    #[test]
    fn a_finished_thumbnail_is_known_and_a_new_limit_forgets_it() {
        let mut thumbs = Thumbs::new(1_000, true);
        thumbs.remember(done("/p/a.png", Some("/cache/a.png")));
        assert_eq!(
            thumbs.get(PathBuf::from("/p/a.png"), ThumbSize::Normal),
            Some(PathBuf::from("/cache/a.png"))
        );
        thumbs.set_limit(2_000);
        assert_eq!(
            thumbs.get(PathBuf::from("/p/a.png"), ThumbSize::Normal),
            None
        );
    }

    #[test]
    fn reading_a_folder_again_forgets_only_its_files() {
        let mut thumbs = Thumbs::new(1_000, true);
        thumbs.remember(done("/p/a.png", Some("/cache/a.png")));
        thumbs.remember(done("/q/b.png", Some("/cache/b.png")));
        thumbs.forget_folder(Path::new("/p"));
        assert_eq!(
            thumbs.get(PathBuf::from("/p/a.png"), ThumbSize::Normal),
            None
        );
        assert!(
            thumbs
                .get(PathBuf::from("/q/b.png"), ThumbSize::Normal)
                .is_some()
        );
    }
}
