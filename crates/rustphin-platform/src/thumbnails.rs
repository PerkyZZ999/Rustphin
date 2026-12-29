//! Image thumbnails in the freedesktop.org thumbnail cache, which Dolphin and
//! other applications read and write too, so a thumbnail made by one is
//! reused by all.
//!
//! A thumbnail is a PNG in `$XDG_CACHE_HOME/thumbnails/<size>/` named by the
//! MD5 of the original's URI, carrying that URI and the original's
//! modification time in its text chunks. Images are untrusted input: decoding
//! is bounded in dimensions and memory, and a decoder failure of any kind
//! only means "no thumbnail".

use std::{
    fs,
    io::{self, BufWriter},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

use md5::{Digest, Md5};

use crate::uri::canonical_file_uri;

/// Files larger than this are not decoded for a thumbnail.
const MAX_FILE_BYTES: u64 = 128 * 1024 * 1024;
/// Images wider or taller than this are not decoded.
const MAX_IMAGE_EDGE: u32 = 16_384;
/// Memory a single decode may allocate.
const MAX_DECODE_BYTES: u64 = 512 * 1024 * 1024;
/// Marks our "could not be thumbnailed" records, as the specification asks.
const FAIL_DIR: &str = concat!("fail/rustphin-", env!("CARGO_PKG_VERSION"));

/// What a thumbnail is made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Original {
    /// A picture, decoded here.
    Picture,
    /// A PDF: its first page, from the sandboxed renderer (D-050).
    Pdf,
    /// A video: its first frame, from the sandboxed renderer (D-051).
    Video,
    /// Music: the cover in the file, from the same renderer (I-23).
    Audio,
    /// A font: a sample of it, from the same renderer.
    Font,
    /// An EPUB book: its cover, decoded here.
    Ebook,
}

/// A thumbnail size class of the cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThumbSize {
    /// Up to 128 × 128.
    Normal,
    /// Up to 256 × 256.
    Large,
    /// Up to 512 × 512.
    XLarge,
}

impl ThumbSize {
    /// The smallest class that is at least `edge` pixels, so the thumbnail
    /// is never scaled up when drawn.
    pub fn for_edge(edge: u32) -> Self {
        match edge {
            0..=128 => Self::Normal,
            129..=256 => Self::Large,
            _ => Self::XLarge,
        }
    }

    fn pixels(self) -> u32 {
        match self {
            Self::Normal => 128,
            Self::Large => 256,
            Self::XLarge => 512,
        }
    }

    fn dir(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Large => "large",
            Self::XLarge => "x-large",
        }
    }
}

/// Identity and subsecond timestamps of the file at a read boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Revision {
    device: u64,
    inode: u64,
    bytes: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl Revision {
    /// Reads the file's revision. Use on a filesystem worker.
    pub fn read(path: &Path) -> io::Result<Self> {
        let facts = fs::metadata(path)?;
        Ok(Self {
            device: facts.dev(),
            inode: facts.ino(),
            bytes: facts.len(),
            modified: (facts.mtime(), facts.mtime_nsec()),
            changed: (facts.ctime(), facts.ctime_nsec()),
        })
    }

    fn token(self) -> String {
        let Self {
            device,
            inode,
            bytes,
            modified: (sec, nano),
            changed: (change, change_nano),
        } = self;
        format!("{device}:{inode}:{bytes}:{sec}:{nano}:{change}:{change_nano}")
    }
}

#[derive(Clone, Copy)]
struct Stamp {
    mtime: i64,
    revision: Option<Revision>,
}

impl From<Revision> for Stamp {
    fn from(revision: Revision) -> Self {
        Self {
            mtime: revision.modified.0,
            revision: Some(revision),
        }
    }
}

/// Why no thumbnail could be made.
#[derive(Debug, thiserror::Error)]
pub enum ThumbError {
    /// The file is not an image this build can read, or is damaged.
    #[error("the image could not be read: {0}")]
    Unreadable(String),
    /// The file or the image is larger than the limits allow.
    #[error("the image is too large to preview")]
    TooLarge,
    /// The renderer is not installed, ran out of time or was not needed any
    /// more. Another try can work, so no failure is recorded.
    #[error("the renderer did not finish")]
    Unfinished,
    /// The file or the cache could not be accessed.
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// The thumbnail cache.
#[derive(Debug, Clone)]
pub struct ThumbnailCache {
    root: PathBuf,
}

impl ThumbnailCache {
    /// The current user's cache, or `None` when no cache directory is known.
    pub fn for_user() -> Option<Self> {
        crate::xdg::cache_home().map(|cache| Self::new(cache.join("thumbnails")))
    }

    /// A cache stored under `root`.
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Computes the canonical `file://` URI and `<md5>.png` cache filename once.
    fn key_for(file: &Path) -> (String, String) {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let uri = canonical_file_uri(file);
        let digest = Md5::digest(uri.as_bytes());
        let mut name = String::with_capacity(36);
        for byte in digest {
            name.push(HEX[(byte >> 4) as usize] as char);
            name.push(HEX[(byte & 0x0f) as usize] as char);
        }
        name.push_str(".png");
        (uri, name)
    }

    fn name(file: &Path) -> String {
        Self::key_for(file).1
    }

    /// Where the thumbnail of `file` in class `size` is, or would be.
    pub fn path_for(&self, file: &Path, size: ThumbSize) -> PathBuf {
        self.root.join(size.dir()).join(Self::name(file))
    }

    fn fail_path(&self, file: &Path) -> PathBuf {
        self.root.join(FAIL_DIR).join(Self::name(file))
    }

    /// Whether a cached PNG's text chunks match `stamp`.
    fn chunks_are_current(info: &png::Info<'_>, stamp: Stamp) -> bool {
        let expected = stamp.mtime.to_string();
        let chunks = &info.uncompressed_latin1_text;
        if !chunks
            .iter()
            .any(|chunk| chunk.keyword == "Thumb::MTime" && chunk.text == expected)
        {
            return false;
        }
        stamp.revision.is_none_or(|revision| {
            chunks.iter().all(|chunk| match chunk.keyword.as_str() {
                "Rustphin::Revision" => chunk.text == revision.token(),
                "Thumb::Size" => chunk.text.parse::<u64>() == Ok(revision.bytes),
                _ => true,
            })
        })
    }

    /// Whether the PNG at `thumb` records `mtime` as its original's
    /// modification time.
    fn is_current(thumb: &Path, stamp: Stamp) -> bool {
        let Ok(file) = fs::File::open(thumb) else {
            return false;
        };
        let Ok(reader) = png::Decoder::new(io::BufReader::new(file)).read_info() else {
            return false;
        };
        Self::chunks_are_current(reader.info(), stamp)
    }

    /// Validates and decodes a cached thumbnail PNG in a single open + header
    /// parse pass, avoiding the duplicate open and parse on cache hits.
    fn read_current_picture(thumb: &Path, stamp: Stamp, edge: u32) -> CurrentThumb {
        let Ok(file) = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(thumb)
        else {
            return CurrentThumb::StaleOrMissing;
        };
        if !file.metadata().is_ok_and(|meta| meta.is_file()) {
            return CurrentThumb::StaleOrMissing;
        }
        let mut decoder = png::Decoder::new(io::BufReader::with_capacity(32 * 1024, file));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let Ok(mut reader) = decoder.read_info() else {
            return CurrentThumb::StaleOrMissing;
        };
        if !Self::chunks_are_current(reader.info(), stamp) {
            return CurrentThumb::StaleOrMissing;
        }
        let (width, height) = (reader.info().width, reader.info().height);
        if width == 0 || height == 0 || width > MAX_IMAGE_EDGE || height > MAX_IMAGE_EDGE {
            return CurrentThumb::Corrupt;
        }
        let parse_dim = |key: &str| {
            reader
                .info()
                .uncompressed_latin1_text
                .iter()
                .find(|chunk| chunk.keyword == key)
                .and_then(|chunk| chunk.text.parse::<u32>().ok())
                .filter(|&value| value > 0)
        };
        let original = parse_dim("Thumb::Image::Width")
            .zip(parse_dim("Thumb::Image::Height"))
            .unwrap_or((width, height));
        let (color, depth) = reader.output_color_type();
        if depth != png::BitDepth::Eight {
            return CurrentThumb::Corrupt;
        }
        let Some(buf_size) = reader.output_buffer_size() else {
            return CurrentThumb::Corrupt;
        };
        if buf_size as u64 > MAX_DECODE_BYTES {
            return CurrentThumb::Corrupt;
        }
        let mut buf = vec![0u8; buf_size];
        let frame =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| reader.next_frame(&mut buf)));
        let Ok(Ok(frame_info)) = frame else {
            return CurrentThumb::Corrupt;
        };
        if frame_info.width != width || frame_info.height != height {
            return CurrentThumb::Corrupt;
        }
        let Some(raw) = buf.get(..frame_info.buffer_size()) else {
            return CurrentThumb::Corrupt;
        };
        let edge = edge.max(1);
        let (fit_w, fit_h) = fit_within(width, height, edge);
        let scaled = fit_w < width || fit_h < height;
        let pixel_count = width as usize * height as usize;
        let (out_w, out_h, pixels) = match color {
            png::ColorType::Rgb => {
                let Some(expected) = pixel_count.checked_mul(3) else {
                    return CurrentThumb::Corrupt;
                };
                let Some(src) = raw.get(..expected) else {
                    return CurrentThumb::Corrupt;
                };
                let (w, h, rgb) = if scaled {
                    box_downscale::<3>(src, width, height, fit_w, fit_h)
                } else {
                    (width, height, src.to_vec())
                };
                (w, h, expand_rgb_to_rgba(&rgb))
            }
            png::ColorType::Rgba => {
                let Some(expected) = pixel_count.checked_mul(4) else {
                    return CurrentThumb::Corrupt;
                };
                if raw.len() < expected {
                    return CurrentThumb::Corrupt;
                }
                if scaled {
                    box_downscale::<4>(&raw[..expected], width, height, fit_w, fit_h)
                } else {
                    buf.truncate(expected);
                    (width, height, buf)
                }
            }
            png::ColorType::Grayscale => {
                let Some(src) = raw.get(..pixel_count) else {
                    return CurrentThumb::Corrupt;
                };
                let (w, h, gray) = if scaled {
                    box_downscale::<1>(src, width, height, fit_w, fit_h)
                } else {
                    (width, height, src.to_vec())
                };
                let mut rgba = Vec::with_capacity(gray.len() * 4);
                for &g in &gray {
                    rgba.extend_from_slice(&[g, g, g, 255]);
                }
                (w, h, rgba)
            }
            png::ColorType::GrayscaleAlpha => {
                let Some(expected) = pixel_count.checked_mul(2) else {
                    return CurrentThumb::Corrupt;
                };
                let Some(src) = raw.get(..expected) else {
                    return CurrentThumb::Corrupt;
                };
                let (w, h, ga) = if scaled {
                    box_downscale::<2>(src, width, height, fit_w, fit_h)
                } else {
                    (width, height, src.to_vec())
                };
                let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
                for px in ga.as_chunks::<2>().0 {
                    rgba.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
                }
                (w, h, rgba)
            }
            png::ColorType::Indexed => return CurrentThumb::Corrupt,
        };
        CurrentThumb::Fresh(crate::preview::Picture {
            width: out_w,
            height: out_h,
            pixels,
            original,
        })
    }

    /// The cached thumbnail of `file` if it is still valid for a file last
    /// modified at `mtime`.
    pub fn lookup(&self, file: &Path, mtime: i64, size: ThumbSize) -> Option<PathBuf> {
        let thumb = self.path_for(file, size);
        Self::is_current(
            &thumb,
            Stamp {
                mtime,
                revision: None,
            },
        )
        .then_some(thumb)
    }

    /// A disk-cache thumbnail for the current source version. Standard
    /// entries from other applications are valid without Rustphin's stamp.
    pub fn lookup_revision(
        &self,
        file: &Path,
        revision: Revision,
        size: ThumbSize,
    ) -> Option<PathBuf> {
        let thumb = self.path_for(file, size);
        Self::is_current(&thumb, revision.into()).then_some(thumb)
    }

    /// Whether an earlier attempt on this version of the file failed, so
    /// trying again is pointless.
    pub fn has_failed(&self, file: &Path, mtime: i64) -> bool {
        Self::is_current(
            &self.fail_path(file),
            Stamp {
                mtime,
                revision: None,
            },
        )
    }

    /// Writes a thumbnail PNG atomically, readable by its owner only.
    #[allow(clippy::too_many_arguments)]
    fn store(
        &self,
        target: &Path,
        uri: &str,
        stamp: Stamp,
        (width, height): (u32, u32),
        color: png::ColorType,
        pixels: &[u8],
        original: Option<(u32, u32)>,
    ) -> Result<(), ThumbError> {
        let dir = target
            .parent()
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let temporary = dir.join(format!(".rustphin-{}-{id}", std::process::id()));
        // Optimistically create the temp file directly; only build missing
        // cache subdirectories on NotFound to avoid repeated stat walks.
        let out = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(dir)?;
                fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(&temporary)?
            }
            Err(error) => return Err(error.into()),
        };
        let written = (|| {
            let mut encoder =
                png::Encoder::new(BufWriter::with_capacity(32 * 1024, out), width, height);
            encoder.set_color(color);
            encoder.set_depth(png::BitDepth::Eight);
            // Local cache file: `Fastest` pairs `Filter::Up` with
            // `FdeflateUltraFast`, avoiding `Filter::Adaptive`'s 5-filter trial
            // per scanline while producing standard freedesktop PNGs.
            encoder.set_compression(png::Compression::Fastest);
            let encode = |error: png::EncodingError| ThumbError::Unreadable(error.to_string());
            let mut text = vec![
                ("Thumb::URI".to_owned(), uri.to_owned()),
                ("Thumb::MTime".to_owned(), stamp.mtime.to_string()),
                ("Software".to_owned(), "Rustphin".to_owned()),
            ];
            if let Some(revision) = stamp.revision {
                text.push(("Thumb::Size".to_owned(), revision.bytes.to_string()));
                text.push(("Rustphin::Revision".to_owned(), revision.token()));
            }
            if let Some((width, height)) = original {
                text.push(("Thumb::Image::Width".to_owned(), width.to_string()));
                text.push(("Thumb::Image::Height".to_owned(), height.to_string()));
            }
            for (keyword, value) in text {
                encoder.add_text_chunk(keyword, value).map_err(encode)?;
            }
            let mut writer = encoder.write_header().map_err(encode)?;
            writer.write_image_data(pixels).map_err(encode)?;
            writer.finish().map_err(encode)?;
            fs::rename(&temporary, target)?;
            Ok(())
        })();
        if written.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        written
    }

    /// Renders the first page or frame of `file` to fit `size`.
    fn render_other(
        file: &Path,
        original: Original,
        size: ThumbSize,
        max_bytes: u64,
        cancelled: &AtomicBool,
    ) -> Result<RenderedThumb, ThumbError> {
        use crate::preview::{self, RenderError};
        let room = (size.pixels(), size.pixels());
        let picture = match original {
            Original::Picture => return Self::render(file, size),
            Original::Ebook => {
                if fs::metadata(file)?.len() > max_bytes.min(MAX_FILE_BYTES) {
                    return Err(ThumbError::TooLarge);
                }
                let cover = crate::ebook::cover(file)
                    .ok_or_else(|| ThumbError::Unreadable("the book has no cover".to_owned()))?;
                let image = decode_from(io::Cursor::new(cover), true)?;
                return Self::shrink(image, size).map(|made| RenderedThumb {
                    // Not the book's: other programs would take it for a picture.
                    original: None,
                    ..made
                });
            }
            Original::Audio => preview::album_cover(file, max_bytes, room, cancelled),
            Original::Font => preview::font_sample(file, max_bytes, room, cancelled),
            Original::Pdf => preview::pdf(file, max_bytes, room, cancelled),
            Original::Video => preview::video_still(file, max_bytes, room, cancelled),
        }
        .map_err(|error| match error {
            RenderError::Unavailable | RenderError::Deadline | RenderError::Cancelled => {
                ThumbError::Unfinished
            }
            RenderError::TooLarge => ThumbError::TooLarge,
            RenderError::Unreadable => ThumbError::Unreadable("nothing was rendered".to_owned()),
        })?;
        Ok(RenderedThumb {
            width: picture.width,
            height: picture.height,
            color: png::ColorType::Rgba,
            pixels: picture.pixels,
            original: None,
        })
    }

    /// Decodes `file` within the limits and scales it down to fit `size`,
    /// preserving RGB8 without alpha expansion when the source is opaque RGB8.
    fn render(file: &Path, size: ThumbSize) -> Result<RenderedThumb, ThumbError> {
        Self::shrink(decode(file, MAX_FILE_BYTES, false)?, size)
    }

    /// Scales `image` down to fit `size`.
    fn shrink(image: image::DynamicImage, size: ThumbSize) -> Result<RenderedThumb, ThumbError> {
        let original = (image.width(), image.height());
        let edge = size.pixels();
        let (target_w, target_h) = fit_within(original.0, original.1, edge);
        let scaled = target_w < original.0 || target_h < original.1;
        match image {
            image::DynamicImage::ImageRgb8(rgb) => {
                let (width, height, pixels) = if scaled {
                    box_downscale::<3>(rgb.as_raw(), original.0, original.1, target_w, target_h)
                } else {
                    (original.0, original.1, rgb.into_raw())
                };
                Ok(RenderedThumb {
                    width,
                    height,
                    color: png::ColorType::Rgb,
                    pixels,
                    original: Some(original),
                })
            }
            image::DynamicImage::ImageRgba8(rgba) => {
                let (width, height, pixels) = if scaled {
                    box_downscale::<4>(rgba.as_raw(), original.0, original.1, target_w, target_h)
                } else {
                    (original.0, original.1, rgba.into_raw())
                };
                Ok(RenderedThumb {
                    width,
                    height,
                    color: png::ColorType::Rgba,
                    pixels,
                    original: Some(original),
                })
            }
            other => {
                let rgba = other.to_rgba8();
                let (width, height, pixels) = if scaled {
                    box_downscale::<4>(rgba.as_raw(), original.0, original.1, target_w, target_h)
                } else {
                    (original.0, original.1, rgba.into_raw())
                };
                Ok(RenderedThumb {
                    width,
                    height,
                    color: png::ColorType::Rgba,
                    pixels,
                    original: Some(original),
                })
            }
        }
    }

    /// Makes and stores the thumbnail of `file`, last modified at `mtime`.
    /// A failure is remembered, so the same file is not tried again until
    /// it changes.
    pub fn generate(
        &self,
        file: &Path,
        mtime: i64,
        size: ThumbSize,
    ) -> Result<PathBuf, ThumbError> {
        let (uri, name) = Self::key_for(file);
        let revision = Revision::read(file)
            .ok()
            .filter(|rev| rev.modified.0 == mtime);
        let render = || Self::render(file, size);
        self.generate_with_key(file, &uri, &name, Stamp { mtime, revision }, size, render)
            .map(|(path, _)| path)
    }

    fn generate_with_key(
        &self,
        file: &Path,
        uri: &str,
        name: &str,
        stamp: Stamp,
        size: ThumbSize,
        render: impl FnOnce() -> Result<RenderedThumb, ThumbError>,
    ) -> Result<(PathBuf, RenderedThumb), ThumbError> {
        // Thumbnails of thumbnails would fill the cache with itself.
        if file.starts_with(&self.root) {
            return Err(ThumbError::Unreadable("it is a thumbnail".to_owned()));
        }
        // Decoders are large and parse hostile data; a panic in one must not
        // take the application down.
        let rendered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(render))
            .unwrap_or_else(|_| Err(ThumbError::Unreadable("the decoder failed".to_owned())));
        if stamp
            .revision
            .is_some_and(|before| Revision::read(file).ok() != Some(before))
        {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "the source changed during decoding",
            )
            .into());
        }
        match rendered {
            Ok(thumb) => {
                let target = self.root.join(size.dir()).join(name);
                self.store(
                    &target,
                    uri,
                    stamp,
                    (thumb.width, thumb.height),
                    thumb.color,
                    &thumb.pixels,
                    thumb.original,
                )?;
                Ok((target, thumb))
            }
            Err(ThumbError::Unfinished) => Err(ThumbError::Unfinished),
            Err(error) => {
                // A 1 × 1 marker; only its text chunks matter.
                let fail = self.root.join(FAIL_DIR).join(name);
                let _ = self.store(
                    &fail,
                    uri,
                    stamp,
                    (1, 1),
                    png::ColorType::Rgba,
                    &[0; 4],
                    None,
                );
                Err(error)
            }
        }
    }

    /// The thumbnail of `file` in class `size`: the cached one when valid,
    /// otherwise a new one. `None` when the file cannot be thumbnailed.
    pub fn get(&self, file: &Path, size: ThumbSize) -> Option<PathBuf> {
        self.get_within(file, size, MAX_FILE_BYTES)
    }

    /// [`get`](Self::get) for files of at most `max_bytes`: a larger file
    /// gets none, and no failure is recorded, so a higher limit later
    /// brings its thumbnail back (Settings, Views, W-106c2).
    pub fn get_within(&self, file: &Path, size: ThumbSize, max_bytes: u64) -> Option<PathBuf> {
        self.get_revision(file, size, max_bytes, Revision::read(file).ok()?)
    }

    /// Gets a thumbnail using a revision just measured by the caller.
    pub fn get_revision(
        &self,
        file: &Path,
        size: ThumbSize,
        max_bytes: u64,
        revision: Revision,
    ) -> Option<PathBuf> {
        if revision.bytes > max_bytes {
            return None;
        }
        let stamp = revision.into();
        // Compute canonical URI and MD5 cache name once across lookup,
        // failure check, and generation instead of repeating canonicalize+MD5.
        let (uri, name) = Self::key_for(file);
        let thumb = self.root.join(size.dir()).join(&name);
        if Self::is_current(&thumb, stamp) {
            return Some(thumb);
        }
        let fail = self.root.join(FAIL_DIR).join(&name);
        if Self::is_current(&fail, stamp) {
            return None;
        }
        self.generate_with_key(file, &uri, &name, stamp, size, || Self::render(file, size))
            .ok()
            .map(|(path, _)| path)
    }

    /// Gets or generates a thumbnail and returns RGBA pixels ready to draw
    /// directly, avoiding a redundant PNG re-decode from disk on cache misses.
    /// A renderer stops when `cancelled` turns true.
    #[allow(clippy::too_many_arguments)]
    pub fn get_picture_revision(
        &self,
        file: &Path,
        original: Original,
        size: ThumbSize,
        edge: u32,
        max_bytes: u64,
        revision: Revision,
        cancelled: &AtomicBool,
    ) -> Option<crate::preview::Picture> {
        if revision.bytes > max_bytes {
            return None;
        }
        let stamp = revision.into();
        let (uri, name) = Self::key_for(file);
        let thumb = self.root.join(size.dir()).join(&name);
        match Self::read_current_picture(&thumb, stamp, edge) {
            CurrentThumb::Fresh(picture) => return Some(picture),
            CurrentThumb::Corrupt => return None,
            CurrentThumb::StaleOrMissing => {}
        }
        let fail = self.root.join(FAIL_DIR).join(&name);
        if Self::is_current(&fail, stamp) {
            return None;
        }
        let render = || Self::render_other(file, original, size, max_bytes, cancelled);
        let (_, rendered) = self
            .generate_with_key(file, &uri, &name, stamp, size, render)
            .ok()?;
        Some(rendered.into_picture(edge))
    }
}

enum CurrentThumb {
    Fresh(crate::preview::Picture),
    Corrupt,
    StaleOrMissing,
}

/// Expands packed RGB8 bytes into straight RGBA8 with opaque alpha.
pub(crate) fn expand_rgb_to_rgba(rgb: &[u8]) -> Vec<u8> {
    let mut rgba = Vec::with_capacity((rgb.len() / 3) * 4);
    for px in rgb.as_chunks::<3>().0 {
        rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
    }
    rgba
}

struct RenderedThumb {
    width: u32,
    height: u32,
    color: png::ColorType,
    pixels: Vec<u8>,
    /// The picture's own size; not known of a rendered page or frame.
    original: Option<(u32, u32)>,
}

impl RenderedThumb {
    fn into_picture(self, edge: u32) -> crate::preview::Picture {
        let edge = edge.max(1);
        let (fit_w, fit_h) = fit_within(self.width, self.height, edge);
        let scaled = fit_w < self.width || fit_h < self.height;
        let (width, height, rgba) = match self.color {
            png::ColorType::Rgb => {
                let (w, h, rgb) = if scaled {
                    box_downscale::<3>(&self.pixels, self.width, self.height, fit_w, fit_h)
                } else {
                    (self.width, self.height, self.pixels)
                };
                (w, h, expand_rgb_to_rgba(&rgb))
            }
            _ => {
                if scaled {
                    box_downscale::<4>(&self.pixels, self.width, self.height, fit_w, fit_h)
                } else {
                    (self.width, self.height, self.pixels)
                }
            }
        };
        crate::preview::Picture {
            width,
            height,
            pixels: rgba,
            original: self.original.unwrap_or((self.width, self.height)),
        }
    }
}

/// Scales `(w, h)` down preserving aspect ratio to fit within
/// `max_w × max_h`, matching `image::DynamicImage::thumbnail`. Never scales up.
pub(crate) fn fit_within_rect(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if w <= max_w && h <= max_h {
        return (w, h);
    }
    let w_f = f64::from(w);
    let h_f = f64::from(h);
    let ratio = (f64::from(max_w) / w_f).min(f64::from(max_h) / h_f);
    let nw = (w_f * ratio).round().max(1.0) as u32;
    let nh = (h_f * ratio).round().max(1.0) as u32;
    (nw.min(max_w), nh.min(max_h))
}

/// Scales `(w, h)` down preserving aspect ratio to fit within `edge × edge`,
/// matching `image::DynamicImage::thumbnail`. Never scales up.
fn fit_within(w: u32, h: u32, edge: u32) -> (u32, u32) {
    fit_within_rect(w, h, edge, edge)
}

/// Fast row-major integer area-averaging (box) downscaler operating directly
/// on raw packed `C`-channel 8-bit pixel buffers.
pub(crate) fn box_downscale<const C: usize>(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> (u32, u32, Vec<u8>) {
    let sw = src_w as usize;
    let sh = src_h as usize;
    let dw = dst_w as usize;
    let dh = dst_h as usize;
    let mut dst = vec![0u8; dw * dh * C];
    let x_bounds: Vec<(usize, usize)> = (0..dw)
        .map(|dx| {
            let x0 = dx * sw / dw;
            let x1 = ((dx + 1) * sw / dw).max(x0 + 1).min(sw);
            (x0, x1)
        })
        .collect();
    let row_stride = sw * C;
    let mut acc = vec![[0u32; C]; dw];
    for dy in 0..dh {
        let y0 = dy * sh / dh;
        let y1 = ((dy + 1) * sh / dh).max(y0 + 1).min(sh);
        let y_count = y1 - y0;
        acc.fill([0u32; C]);
        for y in y0..y1 {
            let src_row = &src[y * row_stride..(y + 1) * row_stride];
            for (dx, &(x0, x1)) in x_bounds.iter().enumerate() {
                let sum = &mut acc[dx];
                for px in src_row[x0 * C..x1 * C].as_chunks::<C>().0 {
                    for c in 0..C {
                        sum[c] += u32::from(px[c]);
                    }
                }
            }
        }
        let dst_row = &mut dst[dy * dw * C..(dy + 1) * dw * C];
        for ((dx, &(x0, x1)), out_px) in x_bounds
            .iter()
            .enumerate()
            .zip(dst_row.as_chunks_mut::<C>().0)
        {
            let count = ((x1 - x0) * y_count) as u32;
            let half = count / 2;
            let sum = acc[dx];
            for c in 0..C {
                out_px[c] = ((sum[c] + half) / count) as u8;
            }
        }
    }
    (dst_w, dst_h, dst)
}

/// Decodes the picture `file` of at most `max_bytes` (and never more than
/// [`MAX_FILE_BYTES`]) within the limits on its edge and memory; turned the
/// way up its EXIF says when `upright`. The caller catches a decoder's
/// panic.
pub(crate) fn decode(
    file: &Path,
    max_bytes: u64,
    upright: bool,
) -> Result<image::DynamicImage, ThumbError> {
    use std::os::unix::fs::OpenOptionsExt as _;
    // Opened without waiting, and checked on the open file: a pipe named
    // like a picture would otherwise block this worker for good.
    let opened = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(file)?;
    let facts = opened.metadata()?;
    if !facts.is_file() {
        return Err(ThumbError::Unreadable("not a regular file".to_owned()));
    }
    if facts.len() > max_bytes.min(MAX_FILE_BYTES) {
        return Err(ThumbError::TooLarge);
    }
    decode_from(io::BufReader::with_capacity(64 * 1024, opened), upright)
}

/// [`decode`] for a picture that `source` gives.
fn decode_from(
    source: impl io::BufRead + io::Seek,
    upright: bool,
) -> Result<image::DynamicImage, ThumbError> {
    use image::ImageDecoder as _;
    let unreadable = |error: image::ImageError| match error {
        image::ImageError::Limits(_) => ThumbError::TooLarge,
        other => ThumbError::Unreadable(other.to_string()),
    };
    let mut reader = image::ImageReader::new(source)
        .with_guessed_format()
        .map_err(ThumbError::Io)?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_EDGE);
    limits.max_image_height = Some(MAX_IMAGE_EDGE);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    reader.limits(limits);
    let image = if upright {
        let mut decoder = reader.into_decoder().map_err(unreadable)?;
        // `decode` holds the pixels to the memory limit; a decoder does not.
        if decoder.total_bytes() > MAX_DECODE_BYTES {
            return Err(ThumbError::TooLarge);
        }
        let turn = decoder
            .orientation()
            .unwrap_or(image::metadata::Orientation::NoTransforms);
        let mut image = image::DynamicImage::from_decoder(decoder).map_err(unreadable)?;
        image.apply_orientation(turn);
        image
    } else {
        reader.decode().map_err(unreadable)?
    };
    if image.width() == 0 || image.height() == 0 {
        return Err(ThumbError::Unreadable("the image has no pixels".to_owned()));
    }
    Ok(image)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::{os::unix::fs::PermissionsExt, time::Duration};

    use tempfile::TempDir;

    use super::*;

    struct Fixture {
        _temp: TempDir,
        dir: PathBuf,
        cache: ThumbnailCache,
    }

    fn fixture() -> Fixture {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("pictures");
        fs::create_dir(&dir).unwrap();
        Fixture {
            cache: ThumbnailCache::new(temp.path().join("cache/thumbnails")),
            dir,
            _temp: temp,
        }
    }

    /// Writes a PNG of the given size: red on the left half, blue on the right.
    fn picture(path: &Path, width: u32, height: u32) {
        let image = image::RgbaImage::from_fn(width, height, |x, _| {
            if x < width / 2 {
                image::Rgba([255, 0, 0, 255])
            } else {
                image::Rgba([0, 0, 255, 255])
            }
        });
        image.save(path).unwrap();
    }

    fn text_chunks(png_file: &Path) -> Vec<(String, String)> {
        let reader = png::Decoder::new(io::BufReader::new(fs::File::open(png_file).unwrap()))
            .read_info()
            .unwrap();
        reader
            .info()
            .uncompressed_latin1_text
            .iter()
            .map(|chunk| (chunk.keyword.clone(), chunk.text.clone()))
            .collect()
    }

    /// A pipe named like a picture: no thumbnail, and the worker is not
    /// left waiting for someone to write to it.
    #[test]
    fn a_pipe_named_like_a_picture_is_refused_at_once() {
        let f = fixture();
        let pipe = f.dir.join("a.png");
        rustix::fs::mknodat(
            rustix::fs::CWD,
            &pipe,
            rustix::fs::FileType::Fifo,
            rustix::fs::Mode::from_raw_mode(0o600),
            0,
        )
        .unwrap();
        let (done, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = done.send(f.cache.generate(&pipe, 0, ThumbSize::Normal).is_err());
        });
        assert_eq!(answer.recv_timeout(Duration::from_secs(10)), Ok(true));
    }

    #[test]
    fn the_cache_name_is_the_md5_of_the_uri_as_the_specification_gives_it() {
        // The example from the Thumbnail Managing Standard.
        let cache = ThumbnailCache::new("/c".into());
        assert_eq!(
            cache.path_for(Path::new("/home/jens/photos/me.png"), ThumbSize::Normal),
            Path::new("/c/normal/c6ee772d9e49320e97ec29a7eb5b1697.png")
        );
        assert_eq!(
            cache
                .path_for(Path::new("/home/jens/photos/me.png"), ThumbSize::XLarge)
                .parent()
                .unwrap(),
            Path::new("/c/x-large")
        );
    }

    #[test]
    fn a_thumbnail_fits_its_size_class_keeps_proportions_and_records_its_origin() {
        let f = fixture();
        let file = f.dir.join("wide photo é.png");
        picture(&file, 1000, 500);
        let mtime = fs::metadata(&file).unwrap().mtime();

        let thumb = f.cache.generate(&file, mtime, ThumbSize::Normal).unwrap();

        assert_eq!(thumb, f.cache.path_for(&file, ThumbSize::Normal));
        let image = image::open(&thumb).unwrap().to_rgba8();
        assert_eq!((image.width(), image.height()), (128, 64));
        assert_eq!(image.get_pixel(10, 32).0, [255, 0, 0, 255]);
        assert_eq!(image.get_pixel(118, 32).0, [0, 0, 255, 255]);
        let chunks = text_chunks(&thumb);
        assert!(chunks.contains(&("Thumb::URI".into(), canonical_file_uri(&file))));
        assert!(chunks.contains(&("Thumb::MTime".into(), mtime.to_string())));
        assert!(chunks.contains(&("Thumb::Image::Width".into(), "1000".into())));
        // Private, as the specification requires.
        assert_eq!(
            fs::metadata(&thumb).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let dir = fs::metadata(thumb.parent().unwrap()).unwrap();
        assert_eq!(dir.permissions().mode() & 0o777, 0o700);
    }

    #[test]
    fn a_small_image_is_not_scaled_up() {
        let f = fixture();
        let file = f.dir.join("icon.png");
        picture(&file, 20, 10);

        let thumb = f.cache.get(&file, ThumbSize::Large).unwrap();

        let image = image::open(&thumb).unwrap();
        assert_eq!((image.width(), image.height()), (20, 10));
    }

    #[test]
    fn a_file_over_the_limit_gets_no_thumbnail_until_the_limit_is_raised() {
        let f = fixture();
        let file = f.dir.join("big.png");
        picture(&file, 300, 300);
        let bytes = fs::metadata(&file).unwrap().len();
        assert_eq!(
            f.cache.get_within(&file, ThumbSize::Normal, bytes - 1),
            None
        );
        let mtime = fs::metadata(&file).unwrap().mtime();
        assert!(
            !f.cache.has_failed(&file, mtime),
            "not recorded as a failure"
        );
        assert!(
            f.cache
                .get_within(&file, ThumbSize::Normal, bytes)
                .is_some()
        );
        // A thumbnail made earlier is not shown over the limit either.
        assert_eq!(
            f.cache.get_within(&file, ThumbSize::Normal, bytes - 1),
            None
        );
    }

    #[test]
    fn a_cached_thumbnail_is_reused_until_the_file_changes() {
        let f = fixture();
        let file = f.dir.join("a.png");
        picture(&file, 300, 300);
        let mtime = fs::metadata(&file).unwrap().mtime();
        let thumb = f.cache.get(&file, ThumbSize::Normal).unwrap();
        let made = fs::metadata(&thumb).unwrap().ino();

        assert_eq!(
            f.cache.lookup(&file, mtime, ThumbSize::Normal),
            Some(thumb.clone())
        );
        f.cache.get(&file, ThumbSize::Normal).unwrap();
        assert_eq!(
            fs::metadata(&thumb).unwrap().ino(),
            made,
            "not written again"
        );

        // A newer original: the old thumbnail no longer counts.
        assert_eq!(f.cache.lookup(&file, mtime + 5, ThumbSize::Normal), None);
        // Another size class is a separate thumbnail.
        assert_eq!(f.cache.lookup(&file, mtime, ThumbSize::Large), None);
    }

    #[test]
    fn a_thumbnail_written_by_another_application_is_used() {
        let f = fixture();
        let file = f.dir.join("b.png");
        picture(&file, 400, 400);
        let mtime = fs::metadata(&file).unwrap().mtime();
        // As KDE writes it: only the two required keys, in any order.
        let theirs = f.cache.path_for(&file, ThumbSize::Normal);
        fs::create_dir_all(theirs.parent().unwrap()).unwrap();
        let mut encoder = png::Encoder::new(fs::File::create(&theirs).unwrap(), 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder
            .add_text_chunk("Thumb::MTime".into(), mtime.to_string())
            .unwrap();
        encoder
            .add_text_chunk("Thumb::URI".into(), canonical_file_uri(&file))
            .unwrap();
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[9, 9, 9, 255])
            .unwrap();

        let got = f.cache.get(&file, ThumbSize::Normal).unwrap();

        assert_eq!(got, theirs);
        assert_eq!(
            image::open(&got).unwrap().width(),
            1,
            "theirs, not regenerated"
        );
    }

    #[test]
    fn damaged_and_foreign_files_give_no_thumbnail_and_are_not_tried_twice() {
        let f = fixture();
        let truncated = f.dir.join("cut.png");
        picture(&truncated, 200, 200);
        let bytes = fs::read(&truncated).unwrap();
        fs::write(&truncated, &bytes[..bytes.len() / 2]).unwrap();
        let noise = f.dir.join("noise.jpg");
        fs::write(&noise, [0xff, 0xd8, 0xff, 0xe0, 1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        let text = f.dir.join("notes.png");
        fs::write(&text, "not an image at all").unwrap();
        let empty = f.dir.join("empty.png");
        fs::write(&empty, "").unwrap();

        for file in [&truncated, &noise, &text, &empty] {
            let mtime = fs::metadata(file).unwrap().mtime();
            assert_eq!(
                f.cache.get(file, ThumbSize::Normal),
                None,
                "{}",
                file.display()
            );
            assert!(f.cache.has_failed(file, mtime), "{}", file.display());
            assert!(!f.cache.path_for(file, ThumbSize::Normal).exists());
        }
        // Once the file changes it deserves another try.
        let mtime = fs::metadata(&text).unwrap().mtime();
        assert!(!f.cache.has_failed(&text, mtime + 1));
    }

    #[test]
    fn a_gif_with_an_empty_canvas_is_remembered_as_failed() {
        let f = fixture();
        let file = f.dir.join("zero-canvas.gif");
        let bytes = include_bytes!("../tests/fixtures/zero-canvas.gif");
        fs::write(&file, bytes).unwrap();
        let mtime = fs::metadata(&file).unwrap().mtime();

        let error = f
            .cache
            .generate(&file, mtime, ThumbSize::Normal)
            .unwrap_err();

        assert!(matches!(error, ThumbError::Unreadable(_)), "{error:?}");
        assert!(f.cache.has_failed(&file, mtime));
        assert_eq!(f.cache.lookup(&file, mtime, ThumbSize::Normal), None);
        assert_eq!(fs::read(&file).unwrap(), bytes);
    }

    #[test]
    fn an_image_claiming_enormous_dimensions_is_refused_without_decoding_it() {
        let f = fixture();
        // A valid PNG header for a 60000 × 60000 image, and nothing else.
        let mut header = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut header, 60_000, 60_000);
            encoder.set_color(png::ColorType::Rgba);
            let _ = encoder.write_header().unwrap();
        }
        let bomb = f.dir.join("bomb.png");
        fs::write(&bomb, header).unwrap();
        let mtime = fs::metadata(&bomb).unwrap().mtime();

        let error = f
            .cache
            .generate(&bomb, mtime, ThumbSize::Normal)
            .unwrap_err();

        assert!(matches!(error, ThumbError::TooLarge), "{error:?}");
        assert!(f.cache.has_failed(&bomb, mtime));
    }

    /// The thumbnail of `file`, 64 points a side.
    fn made(f: &Fixture, file: &Path, original: Original) -> Option<crate::preview::Picture> {
        let revision = Revision::read(file).unwrap();
        let cancelled = AtomicBool::new(false);
        f.cache.get_picture_revision(
            file,
            original,
            ThumbSize::Normal,
            64,
            u64::MAX,
            revision,
            &cancelled,
        )
    }

    /// I-23: only pictures, PDFs and videos had one.
    #[test]
    fn a_book_shows_its_cover() {
        let f = fixture();
        picture(&f.dir.join("cover.png"), 300, 600);
        let cover = fs::read(f.dir.join("cover.png")).unwrap();
        let package = "<item properties='cover-image' href='my images/front.png'/>";
        let book = crate::ebook::tests::book(&f.dir, package, &cover);
        let shown = made(&f, &book, Original::Ebook).unwrap();
        assert_eq!((shown.width, shown.height), (32, 64));
    }

    #[test]
    fn music_shows_its_album_cover_and_a_font_a_sample() {
        let tools = ["/usr/bin/bwrap", "/usr/bin/prlimit", "/usr/bin/ffmpeg"];
        if !tools.iter().all(|tool| Path::new(tool).is_file()) {
            return;
        }
        let f = fixture();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let song = f.dir.join("song.mp3");
        fs::copy(fixtures.join("cover.mp3"), &song).unwrap();
        let shown = made(&f, &song, Original::Audio).unwrap();
        assert_eq!((shown.width, shown.height), (64, 64));
        assert!(
            shown.pixels[0] > 200 && shown.pixels[1] < 60,
            "the red cover"
        );
        let bare = f.dir.join("bare.mp3");
        fs::copy(fixtures.join("no-cover.mp3"), &bare).unwrap();
        assert!(made(&f, &bare, Original::Audio).is_none());

        let font = f.dir.join("font.ttf");
        let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rustphin/fonts");
        let any = fs::read_dir(bundled)
            .unwrap()
            .flatten()
            .map(|entry| entry.path());
        let any = any
            .into_iter()
            .find(|path| path.extension().is_some_and(|end| end == "ttf"));
        fs::copy(any.unwrap(), &font).unwrap();
        let shown = made(&f, &font, Original::Font).unwrap();
        let dark = shown
            .pixels
            .chunks(4)
            .filter(|pixel| pixel[0] < 100)
            .count();
        assert!((50..2_000).contains(&dark), "2 letters on white: {dark}");
        // A font without these letters showed 2 empty boxes.
        let other = Path::new("/usr/share/fonts/noto/NotoSansOgham-Regular.ttf");
        if other.is_file() {
            assert!(made(&f, other, Original::Font).is_none());
        }
    }

    /// A PDF of one empty page, as small as Poppler takes.
    const PDF: &[u8] = b"%PDF-1.1\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
        2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n\
        3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]>>endobj\n\
        trailer<</Root 1 0 R>>\n";

    #[test]
    fn a_pdf_gets_its_first_page_and_a_stopped_renderer_is_no_failure() {
        let f = fixture();
        let file = f.dir.join("page.pdf");
        fs::write(&file, PDF).unwrap();
        let revision = Revision::read(&file).unwrap();
        let get = |cancelled: bool| {
            f.cache.get_picture_revision(
                &file,
                Original::Pdf,
                ThumbSize::Normal,
                64,
                u64::MAX,
                revision,
                &AtomicBool::new(cancelled),
            )
        };
        assert!(get(true).is_none());
        assert!(!f.cache.has_failed(&file, revision.modified.0));
        // The renderer is optional: without it there is no thumbnail, and
        // the file is tried again once it is installed.
        let tools = ["/usr/bin/bwrap", "/usr/bin/prlimit", "/usr/bin/pdftoppm"];
        if tools.iter().all(|tool| Path::new(tool).is_file()) {
            let made = get(false).unwrap();
            assert_eq!((made.width, made.height), (64, 32));
            assert!(
                f.cache.get(&file, ThumbSize::Normal).is_some(),
                "kept in the shared cache"
            );
        } else {
            assert!(get(false).is_none());
            assert!(!f.cache.has_failed(&file, revision.modified.0));
        }
    }

    #[test]
    fn thumbnails_are_not_made_of_the_cache_itself() {
        let f = fixture();
        let file = f.dir.join("a.png");
        picture(&file, 300, 300);
        let thumb = f.cache.get(&file, ThumbSize::Normal).unwrap();

        assert_eq!(f.cache.get(&thumb, ThumbSize::Normal), None);
    }

    #[test]
    fn size_classes_are_chosen_so_thumbnails_are_never_scaled_up() {
        assert_eq!(ThumbSize::for_edge(48), ThumbSize::Normal);
        assert_eq!(ThumbSize::for_edge(128), ThumbSize::Normal);
        assert_eq!(ThumbSize::for_edge(129), ThumbSize::Large);
        assert_eq!(ThumbSize::for_edge(256), ThumbSize::Large);
        assert_eq!(ThumbSize::for_edge(257), ThumbSize::XLarge);
    }

    #[test]
    fn a_cached_thumbnail_is_invalid_after_a_same_second_same_size_edit() {
        let f = fixture();
        let file = f.dir.join("edited.bmp");
        let write = |pixel, nanos| {
            image::RgbImage::from_pixel(16, 16, image::Rgb([pixel, 0, 0]))
                .save(&file)
                .unwrap();
            let timestamp = std::time::UNIX_EPOCH + Duration::new(1_700_000_000, nanos);
            fs::File::open(&file)
                .unwrap()
                .set_times(fs::FileTimes::new().set_modified(timestamp))
                .unwrap();
            Revision::read(&file).unwrap()
        };
        let size = ThumbSize::Normal;
        let before = write(32, 1_000);
        let thumbnail = f.cache.get(&file, size).unwrap();
        assert_eq!(
            f.cache.lookup_revision(&file, before, size),
            Some(thumbnail.clone())
        );

        let after = write(224, 2_000);
        assert_eq!(before.modified.0, after.modified.0);
        assert_eq!(before.bytes, after.bytes);
        assert_eq!(f.cache.lookup_revision(&file, after, size), None);
        assert_eq!(f.cache.get(&file, size), Some(thumbnail.clone()));
        assert_eq!(
            image::open(thumbnail).unwrap().to_rgba8().get_pixel(0, 0).0,
            [224, 0, 0, 255]
        );
    }

    #[test]
    fn get_picture_revision_cache_hit_preserves_file_and_reports_original_dimensions() {
        let f = fixture();
        let file = f.dir.join("wide.png");
        picture(&file, 400, 200);
        let rev = Revision::read(&file).unwrap();
        let first = f
            .cache
            .get_picture_revision(
                &file,
                Original::Picture,
                ThumbSize::Large,
                128,
                u64::MAX,
                rev,
                &AtomicBool::new(false),
            )
            .unwrap();
        let thumb = f.cache.path_for(&file, ThumbSize::Large);
        let inode = fs::metadata(&thumb).unwrap().ino();

        let second = f
            .cache
            .get_picture_revision(
                &file,
                Original::Picture,
                ThumbSize::Large,
                128,
                u64::MAX,
                rev,
                &AtomicBool::new(false),
            )
            .unwrap();
        assert_eq!(fs::metadata(&thumb).unwrap().ino(), inode);
        assert_eq!(second, first);
        assert_eq!((second.width, second.height), (128, 64));
        assert_eq!(second.original, (400, 200));
        assert_eq!(&second.pixels[..4], &[255, 0, 0, 255]);
        assert_eq!(&second.pixels[(127) * 4..128 * 4], &[0, 0, 255, 255]);
    }

    #[test]
    fn get_picture_revision_returns_none_for_corrupt_current_png() {
        let f = fixture();
        let file = f.dir.join("src.png");
        picture(&file, 64, 64);
        let rev = Revision::read(&file).unwrap();
        let thumb = f.cache.path_for(&file, ThumbSize::Normal);
        fs::create_dir_all(thumb.parent().unwrap()).unwrap();
        let mut raw = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut raw, 32, 32);
            encoder.set_color(png::ColorType::Rgba);
            encoder
                .add_text_chunk("Thumb::MTime".into(), rev.modified.0.to_string())
                .unwrap();
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&vec![128u8; 32 * 32 * 4]).unwrap();
        }
        // Truncate inside IDAT so header text chunks remain valid while pixel decode fails.
        raw.truncate(raw.len() - 16);
        fs::write(&thumb, raw).unwrap();

        assert_eq!(
            f.cache.get_picture_revision(
                &file,
                Original::Picture,
                ThumbSize::Normal,
                32,
                u64::MAX,
                rev,
                &AtomicBool::new(false)
            ),
            None
        );
    }

    #[test]
    fn get_picture_revision_decodes_palette_and_grayscale_foreign_thumbnails() {
        let f = fixture();
        let palette_src = f.dir.join("pal.png");
        picture(&palette_src, 32, 32);
        let pal_rev = Revision::read(&palette_src).unwrap();
        let pal_thumb = f.cache.path_for(&palette_src, ThumbSize::Normal);
        fs::create_dir_all(pal_thumb.parent().unwrap()).unwrap();
        {
            let mut encoder = png::Encoder::new(fs::File::create(&pal_thumb).unwrap(), 4, 4);
            encoder.set_color(png::ColorType::Indexed);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_palette(vec![10, 200, 30]);
            encoder
                .add_text_chunk("Thumb::MTime".into(), pal_rev.modified.0.to_string())
                .unwrap();
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&[0u8; 16])
                .unwrap();
        }
        let pal_pic = f
            .cache
            .get_picture_revision(
                &palette_src,
                Original::Picture,
                ThumbSize::Normal,
                64,
                u64::MAX,
                pal_rev,
                &AtomicBool::new(false),
            )
            .unwrap();
        assert_eq!((pal_pic.width, pal_pic.height), (4, 4));
        assert_eq!(&pal_pic.pixels[..4], &[10, 200, 30, 255]);

        let gray_src = f.dir.join("gray.png");
        picture(&gray_src, 32, 32);
        let gray_rev = Revision::read(&gray_src).unwrap();
        let gray_thumb = f.cache.path_for(&gray_src, ThumbSize::Normal);
        {
            let mut encoder = png::Encoder::new(fs::File::create(&gray_thumb).unwrap(), 4, 4);
            encoder.set_color(png::ColorType::Grayscale);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .add_text_chunk("Thumb::MTime".into(), gray_rev.modified.0.to_string())
                .unwrap();
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&[77u8; 16])
                .unwrap();
        }
        let gray_pic = f
            .cache
            .get_picture_revision(
                &gray_src,
                Original::Picture,
                ThumbSize::Normal,
                64,
                u64::MAX,
                gray_rev,
                &AtomicBool::new(false),
            )
            .unwrap();
        assert_eq!((gray_pic.width, gray_pic.height), (4, 4));
        assert_eq!(&gray_pic.pixels[..4], &[77, 77, 77, 255]);
    }

    #[test]
    fn box_downscale_matches_column_inner_reference_on_odd_dimensions() {
        fn reference<const C: usize>(
            src: &[u8],
            src_w: u32,
            src_h: u32,
            dst_w: u32,
            dst_h: u32,
        ) -> Vec<u8> {
            let (sw, sh, dw, dh) = (
                src_w as usize,
                src_h as usize,
                dst_w as usize,
                dst_h as usize,
            );
            let mut dst = vec![0u8; dw * dh * C];
            for dy in 0..dh {
                let y0 = dy * sh / dh;
                let y1 = ((dy + 1) * sh / dh).max(y0 + 1).min(sh);
                for dx in 0..dw {
                    let x0 = dx * sw / dw;
                    let x1 = ((dx + 1) * sw / dw).max(x0 + 1).min(sw);
                    let count = ((x1 - x0) * (y1 - y0)) as u32;
                    let half = count / 2;
                    let mut sums = [0u32; C];
                    for y in y0..y1 {
                        for x in x0..x1 {
                            for c in 0..C {
                                sums[c] += u32::from(src[(y * sw + x) * C + c]);
                            }
                        }
                    }
                    for c in 0..C {
                        dst[(dy * dw + dx) * C + c] = ((sums[c] + half) / count) as u8;
                    }
                }
            }
            dst
        }

        let (sw, sh, dw, dh) = (37u32, 29u32, 11u32, 9u32);
        let rgb: Vec<u8> = (0..(sw * sh * 3) as usize)
            .map(|i| ((i * 37 + 13) & 0xff) as u8)
            .collect();
        let (ow, oh, got_rgb) = box_downscale::<3>(&rgb, sw, sh, dw, dh);
        assert_eq!((ow, oh), (dw, dh));
        assert_eq!(got_rgb, reference::<3>(&rgb, sw, sh, dw, dh));

        let rgba: Vec<u8> = (0..(sw * sh * 4) as usize)
            .map(|i| ((i * 53 + 7) & 0xff) as u8)
            .collect();
        let (ow, oh, got_rgba) = box_downscale::<4>(&rgba, sw, sh, dw, dh);
        assert_eq!((ow, oh), (dw, dh));
        assert_eq!(got_rgba, reference::<4>(&rgba, sw, sh, dw, dh));
    }
}
