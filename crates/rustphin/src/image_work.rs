//! Shared scheduling and decoded-image retention for thumbnails and Space previews.

use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, Weak,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
};

use rune::{Image, ImageCache, Waker};
use rustphin_platform::{
    preview as reads,
    thumbnails::{Revision, ThumbSize, ThumbnailCache},
};
use rustphin_view::preview::{self as rules, Kind};

const WAITING_BACKGROUND: usize = 96;
const WAITING_PREVIEWS: usize = 32;
const CACHE_BYTES: usize = 32 * 1024 * 1024;
const CACHE_ENTRIES: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Thumbnail(u32),
    Preview(Kind, (u32, u32)),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub path: PathBuf,
    pub output: Output,
    pub limit: u64,
}

impl Request {
    fn is_preview(&self) -> bool {
        matches!(self.output, Output::Preview(..))
    }

    fn cacheable(&self) -> bool {
        matches!(
            self.output,
            Output::Thumbnail(_) | Output::Preview(Kind::Picture | Kind::Pdf | Kind::Video, _)
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PictureSource {
    File,
    Thumbnail,
    FirstPage,
    VideoStill,
}

pub struct Picture {
    pub image: Image,
    pub original: (u32, u32),
    pub source: PictureSource,
    pub media: Option<reads::MediaDetails>,
}

pub struct Text {
    pub lines: Vec<String>,
    pub keys: Vec<Box<str>>,
    pub cut: bool,
}

impl From<reads::Text> for Text {
    fn from(text: reads::Text) -> Self {
        Self {
            keys: (0..text.lines.len())
                .map(|line| line.to_string().into_boxed_str())
                .collect(),
            lines: text.lines,
            cut: text.cut,
        }
    }
}

pub enum Answer {
    Picture(Picture),
    Text(Text),
    Folder(reads::Folder),
    MediaFacts(reads::MediaDetails),
    Facts(String),
    NoThumbnail,
    Retry,
}

struct Reply {
    value: Mutex<Option<Arc<Answer>>>,
    wake: Waker,
    explicit: bool,
}

/// A consumer's interest in queued or running work. Drop it to unsubscribe.
pub struct Lease {
    job: Arc<Job>,
    reply: Arc<Reply>,
}

impl Lease {
    pub fn take(&self) -> Option<Arc<Answer>> {
        lock(&self.reply.value).take()
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if self.reply.explicit {
            self.job.explicit.fetch_sub(1, Relaxed);
        }
        let current = Arc::downgrade(&self.reply);
        let mut listeners = lock(&self.job.listeners);
        listeners.retain(|listener| !listener.ptr_eq(&current) && listener.strong_count() != 0);
        if listeners.is_empty() {
            self.job.cancelled.store(true, Relaxed);
        }
    }
}

struct Job {
    request: Request,
    cancelled: AtomicBool,
    explicit: AtomicUsize,
    listeners: Mutex<Vec<Weak<Reply>>>,
}

impl Job {
    fn new(request: Request) -> Self {
        Self {
            request,
            cancelled: AtomicBool::new(false),
            explicit: AtomicUsize::new(0),
            listeners: Mutex::default(),
        }
    }

    fn explicit(&self) -> bool {
        self.explicit.load(Relaxed) != 0
    }

    fn subscribe(self: &Arc<Self>, wake: &Waker, explicit: bool) -> Option<Lease> {
        let mut listeners = lock(&self.listeners);
        if self.cancelled.load(Relaxed) {
            return None;
        }
        let reply = Arc::new(Reply {
            value: Mutex::default(),
            wake: wake.clone(),
            explicit,
        });
        if explicit {
            self.explicit.fetch_add(1, Relaxed);
        }
        listeners.push(Arc::downgrade(&reply));
        Some(Lease {
            job: self.clone(),
            reply,
        })
    }

    fn deliver(&self, answer: Arc<Answer>) {
        let listeners = std::mem::take(&mut *lock(&self.listeners));
        for reply in listeners
            .into_iter()
            .filter_map(|listener| listener.upgrade())
        {
            *lock(&reply.value) = Some(answer.clone());
            (reply.wake)();
        }
    }
}

struct Retained {
    request: Request,
    revision: Revision,
    answer: Arc<Answer>,
    bytes: usize,
}

#[derive(Default)]
struct Cache {
    images: VecDeque<Retained>,
    bytes: usize,
}

impl Cache {
    fn get(&mut self, request: &Request, revision: Revision) -> Option<Arc<Answer>> {
        let at = self
            .images
            .iter()
            .position(|entry| entry.request == *request && entry.revision == revision)?;
        let entry = self.images.remove(at)?;
        let answer = entry.answer.clone();
        self.images.push_back(entry);
        Some(answer)
    }

    fn keep(&mut self, request: Request, revision: Revision, answer: Arc<Answer>) {
        let Answer::Picture(picture) = &*answer else {
            return;
        };
        if matches!(request.output, Output::Preview(Kind::Pdf | Kind::Video, _))
            && picture.source == PictureSource::Thumbnail
        {
            return;
        }
        let bytes = picture.image.decoded_bytes();
        if bytes == 0 || bytes > CACHE_BYTES {
            return;
        }
        if let Some(at) = self
            .images
            .iter()
            .position(|entry| entry.request == request)
            && let Some(old) = self.images.remove(at)
        {
            self.bytes -= old.bytes;
        }
        while self.bytes + bytes > CACHE_BYTES || self.images.len() >= CACHE_ENTRIES {
            let Some(old) = self.images.pop_front() else {
                break;
            };
            self.bytes -= old.bytes;
        }
        self.images.push_back(Retained {
            request,
            revision,
            answer,
            bytes,
        });
        self.bytes += bytes;
    }
}

type WeakWake = Weak<dyn Fn() + Send + Sync>;

struct Running {
    job: Arc<Job>,
    /// The capacity this job took when scheduled, held until it returns.
    explicit: bool,
}

#[derive(Default)]
struct Queue {
    waiting: VecDeque<Arc<Job>>,
    running: Vec<Running>,
    /// Windows whose requests can be retried once a worker takes more work.
    waiting_for_space: Vec<WeakWake>,
}

impl Queue {
    fn prune(&mut self) {
        self.waiting.retain(|job| !job.cancelled.load(Relaxed));
    }

    fn submit(&mut self, request: Request, wake: &Waker, explicit: bool) -> Option<Lease> {
        self.prune();
        if let Some(lease) = self
            .waiting
            .iter()
            .chain(self.running.iter().map(|running| &running.job))
            .filter(|job| job.request == request)
            .find_map(|job| job.subscribe(wake, explicit))
        {
            return Some(lease);
        }
        let limit = if explicit {
            WAITING_PREVIEWS
        } else {
            WAITING_BACKGROUND
        };
        if self
            .waiting
            .iter()
            .filter(|job| job.explicit() == explicit)
            .count()
            >= limit
        {
            let listener = Arc::downgrade(wake);
            self.waiting_for_space
                .retain(|wake| wake.strong_count() != 0);
            if !self
                .waiting_for_space
                .iter()
                .any(|wake| wake.ptr_eq(&listener))
            {
                self.waiting_for_space.push(listener);
            }
            return None;
        }
        let job = Arc::new(Job::new(request));
        let lease = job.subscribe(wake, explicit);
        self.waiting.push_back(job);
        lease
    }

    fn next(&mut self, workers: usize) -> Option<Arc<Job>> {
        self.prune();
        let previews = self.running.iter().filter(|job| job.explicit).count();
        let background = self.running.len() - previews;
        let explicit_at = (previews < rules::READS)
            .then(|| self.waiting.iter().rposition(|job| job.explicit()))
            .flatten();
        let at = explicit_at.or_else(|| {
            if background >= workers.saturating_sub(1) {
                return None;
            }
            self.waiting
                .iter()
                .rposition(|job| !job.explicit() && job.request.is_preview())
                .or_else(|| self.waiting.iter().position(|job| !job.explicit()))
        })?;
        let job = self.waiting.remove(at)?;
        self.running.push(Running {
            job: job.clone(),
            explicit: explicit_at.is_some(),
        });
        Some(job)
    }
}

struct Pool {
    queue: Mutex<Queue>,
    available: Condvar,
    cache: Mutex<Cache>,
    frames: ImageCache,
    disk: Option<ThumbnailCache>,
    workers: usize,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

fn pool() -> &'static Arc<Pool> {
    static POOL: OnceLock<Arc<Pool>> = OnceLock::new();
    POOL.get_or_init(|| {
        let workers = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(2, 4));
        let pool = Arc::new(Pool {
            queue: Mutex::default(),
            available: Condvar::new(),
            cache: Mutex::default(),
            frames: ImageCache::new(Arc::new(|| {})),
            disk: ThumbnailCache::for_user(),
            workers,
        });
        for _ in 0..workers {
            let pool = pool.clone();
            if let Err(error) = std::thread::Builder::new()
                .name("rustphin-image-work".to_owned())
                .spawn(move || pool.run())
            {
                eprintln!("rustphin: image worker could not start: {error}");
            }
        }
        pool
    })
}

/// Subscribes a pane or preview. When full, wakes the caller when it can retry.
pub fn request(request: Request, wake: &Waker) -> Option<Lease> {
    let explicit = request.is_preview();
    subscribe(request, wake, explicit)
}

/// A side preview can share or promote to a Space read, but cannot occupy its reserved slot.
pub fn side_preview(request: Request, wake: &Waker) -> Option<Lease> {
    subscribe(request, wake, false)
}

fn subscribe(request: Request, wake: &Waker, explicit: bool) -> Option<Lease> {
    let pool = pool();
    let lease = lock(&pool.queue).submit(request, wake, explicit);
    if lease.is_some() {
        pool.available.notify_all();
    }
    lease
}

impl Pool {
    fn run(&self) {
        loop {
            let (job, retries) = {
                let mut queue = lock(&self.queue);
                loop {
                    if let Some(job) = queue.next(self.workers) {
                        break (job, std::mem::take(&mut queue.waiting_for_space));
                    }
                    queue = self
                        .available
                        .wait(queue)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            };
            for wake in retries.into_iter().filter_map(|wake| wake.upgrade()) {
                wake();
            }
            let result = self.work(&job);
            {
                let mut queue = lock(&self.queue);
                queue
                    .running
                    .retain(|running| !Arc::ptr_eq(&running.job, &job));
            }
            job.deliver(result);
            self.available.notify_all();
        }
    }

    fn work(&self, job: &Job) -> Arc<Answer> {
        let request = &job.request;
        if job.cancelled.load(Relaxed) {
            return Arc::new(Answer::Retry);
        }
        let before = Revision::read(&request.path).ok();
        let cache_revision = before.filter(|_| request.cacheable());
        let cached = cache_revision.and_then(|revision| lock(&self.cache).get(request, revision));
        let already_kept = cached.is_some();
        let answer = cached.unwrap_or_else(|| Arc::new(self.read(job, before)));
        if before != Revision::read(&request.path).ok() || job.cancelled.load(Relaxed) {
            return Arc::new(Answer::Retry);
        }
        if !already_kept && let Some(revision) = cache_revision {
            lock(&self.cache).keep(request.clone(), revision, answer.clone());
        }
        answer
    }

    fn read(&self, job: &Job, revision: Option<Revision>) -> Answer {
        let Request {
            path,
            limit,
            output,
        } = &job.request;
        let (kind, room) = match *output {
            Output::Preview(kind, room) => (kind, room),
            Output::Thumbnail(edge) => {
                let size = ThumbSize::for_edge(edge);
                return self
                    .disk
                    .as_ref()
                    .zip(revision)
                    .and_then(|(cache, revision)| cache.get_revision(path, size, *limit, revision))
                    .and_then(|png| reads::picture(&png, u64::MAX, (edge, edge)).ok())
                    .and_then(|picture| self.picture(picture, PictureSource::Thumbnail))
                    .unwrap_or(Answer::NoThumbnail);
            }
        };
        let kind = if kind == Kind::Sniff {
            rules::sniffed(rustphin_platform::mime::by_content(path))
        } else {
            kind
        };
        match kind {
            Kind::Picture => match reads::picture(path, *limit, room) {
                Ok(picture) => self
                    .picture(picture, PictureSource::File)
                    .unwrap_or_else(no_preview),
                Err(error) => Answer::Facts(rules::picture_failed(&error)),
            },
            Kind::Pdf | Kind::Video => {
                let rendered = if kind == Kind::Pdf {
                    reads::pdf(path, *limit, room, &job.cancelled)
                        .map(|picture| (picture, PictureSource::FirstPage, None))
                } else {
                    reads::video(path, *limit, room, &job.cancelled)
                        .map(|video| (video.picture, PictureSource::VideoStill, video.details))
                };
                match rendered {
                    Ok((picture, source, media)) => match self.picture(picture, source) {
                        Some(Answer::Picture(mut picture)) => {
                            picture.media = media;
                            Answer::Picture(picture)
                        }
                        _ => no_preview(),
                    },
                    Err(reads::RenderError::Cancelled) => Answer::Retry,
                    Err(error) => {
                        let cached = (error != reads::RenderError::TooLarge)
                            .then(|| self.cached(path, *limit, room))
                            .flatten();
                        cached.unwrap_or_else(|| {
                            Answer::Facts(rules::render_failed(kind, error).to_owned())
                        })
                    }
                }
            }
            Kind::Audio => {
                let media = reads::audio_details(path, *limit, &job.cancelled);
                if job.cancelled.load(Relaxed) {
                    return Answer::Retry;
                }
                match (self.cached(path, *limit, room), media) {
                    (Some(Answer::Picture(mut picture)), media) => {
                        picture.media = media;
                        Answer::Picture(picture)
                    }
                    (_, Some(media)) => Answer::MediaFacts(media),
                    _ => no_preview(),
                }
            }
            Kind::Text => match reads::text(path) {
                Ok(text) => Answer::Text(text.into()),
                Err(error) => Answer::Facts(rules::read_failed(kind, &error)),
            },
            Kind::Folder => match reads::folder(path, &job.cancelled) {
                Ok(folder) => Answer::Folder(folder),
                Err(error) => Answer::Facts(rules::read_failed(kind, &error)),
            },
            Kind::Cached | Kind::Sniff => {
                self.cached(path, *limit, room).unwrap_or_else(no_preview)
            }
        }
    }

    fn cached(&self, path: &std::path::Path, limit: u64, room: (u32, u32)) -> Option<Answer> {
        self.disk
            .as_ref()
            .and_then(|cache| reads::cached(cache, path))
            .and_then(|thumb| reads::picture(&thumb, limit, room).ok())
            .and_then(|picture| self.picture(picture, PictureSource::Thumbnail))
    }

    fn picture(&self, picture: reads::Picture, source: PictureSource) -> Option<Answer> {
        let image = self
            .frames
            .rgba(picture.width, picture.height, picture.pixels);
        image.wait().ok()?;
        Some(Answer::Picture(Picture {
            image,
            original: picture.original,
            source,
            media: None,
        }))
    }
}

fn no_preview() -> Answer {
    Answer::Facts(rules::NO_PREVIEW.to_owned())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn request(name: &str, output: Output) -> Request {
        Request {
            path: PathBuf::from(name),
            output,
            limit: u64::MAX,
        }
    }

    #[test]
    fn space_uses_a_reserved_worker_and_takes_the_newest_request_first() {
        let wake: Waker = Arc::new(|| {});
        let mut queue = Queue::default();
        let thumbnail = Output::Thumbnail(48);
        let preview = Output::Preview(Kind::Picture, (640, 480));
        let first = request("first.png", thumbnail);
        let queued = request("queued.png", thumbnail);
        let _first = queue.submit(first.clone(), &wake, false).unwrap();
        let _queued = queue.submit(queued.clone(), &wake, false).unwrap();
        let running = queue.next(2).unwrap();
        assert_eq!(running.request, first);
        assert!(queue.next(2).is_none(), "leave a worker for Space");

        let older = request("older.png", preview);
        let newer = request("newer.png", preview);
        let _older = queue.submit(older.clone(), &wake, true).unwrap();
        let _newer = queue.submit(newer.clone(), &wake, true).unwrap();
        assert_eq!(queue.next(2).unwrap().request, newer);

        queue.running.clear();
        assert_eq!(
            queue.next(2).unwrap().request,
            older,
            "preview before thumbnails"
        );
        assert_eq!(queue.next(2).unwrap().request, queued);
    }

    #[test]
    fn side_preview_shares_the_space_request_without_taking_its_reserved_slot() {
        let wake: Waker = Arc::new(|| {});
        let mut queue = Queue::default();
        let thumbnail = request("thumb.png", Output::Thumbnail(48));
        let picture = request("picture.png", Output::Preview(Kind::Picture, (640, 480)));
        let _thumbnail = queue.submit(thumbnail, &wake, false).unwrap();
        queue.next(2).unwrap();
        let side = queue.submit(picture.clone(), &wake, false).unwrap();
        assert!(queue.next(2).is_none());

        let abandoned = queue.submit(picture.clone(), &wake, true).unwrap();
        drop(abandoned);
        assert!(queue.next(2).is_none());

        let space = queue.submit(picture, &wake, true).unwrap();
        let job = queue.next(2).unwrap();
        let result = Arc::new(Answer::NoThumbnail);
        job.deliver(result.clone());
        assert!(Arc::ptr_eq(&side.take().unwrap(), &result));
        assert!(Arc::ptr_eq(&space.take().unwrap(), &result));
    }

    #[test]
    fn one_job_serves_all_viewers_and_waits_only_while_someone_needs_it() {
        let wake: Waker = Arc::new(|| {});
        let request = request("shared.png", Output::Thumbnail(48));
        let mut queue = Queue::default();
        let first = queue.submit(request.clone(), &wake, false).unwrap();
        let second = queue.submit(request.clone(), &wake, false).unwrap();
        let job = queue.next(2).unwrap();
        let third = queue.submit(request.clone(), &wake, false).unwrap();
        drop(first);
        let answer = Arc::new(Answer::NoThumbnail);
        job.deliver(answer.clone());
        assert!(Arc::ptr_eq(&second.take().unwrap(), &answer));
        assert!(Arc::ptr_eq(&third.take().unwrap(), &answer));
        assert!(queue.next(2).is_none());
        queue.running.clear();

        let superseded = queue.submit(request, &wake, false).unwrap();
        drop(superseded);
        assert!(
            queue.next(2).is_none(),
            "the last viewer left before the read"
        );
    }

    #[test]
    fn decoded_images_are_evicted_by_bytes_and_reused_only_for_the_same_revision() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("picture.png");
        std::fs::write(&path, b"first").unwrap();
        let before = Revision::read(&path).unwrap();
        std::fs::write(&path, b"second").unwrap();
        let after = Revision::read(&path).unwrap();
        let frames = ImageCache::new(Arc::new(|| {}));
        let make = |color| {
            let edge = 2048;
            let image = frames.rgba(edge, edge, vec![color; edge as usize * edge as usize * 4]);
            image.wait().unwrap();
            Arc::new(Answer::Picture(Picture {
                image,
                original: (edge, edge),
                source: PictureSource::File,
                media: None,
            }))
        };
        let request = request("picture.png", Output::Preview(Kind::Picture, (2048, 2048)));
        let first = make(127);
        let mut cache = Cache::default();
        cache.keep(request.clone(), before, first.clone());
        assert!(Arc::ptr_eq(&cache.get(&request, before).unwrap(), &first));
        assert!(cache.get(&request, after).is_none());

        let newer = Request {
            path: PathBuf::from("other.png"),
            ..request.clone()
        };
        let second = make(255);
        cache.keep(newer.clone(), after, second.clone());
        assert!(
            cache.get(&request, before).is_none(),
            "both pictures exceed the byte budget"
        );
        assert!(Arc::ptr_eq(&cache.get(&newer, after).unwrap(), &second));
    }
}
