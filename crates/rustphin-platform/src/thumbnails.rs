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
    sync::atomic::{AtomicU64, Ordering},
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

    /// Whether the PNG at `thumb` records `mtime` as its original's
    /// modification time.
    fn is_current(thumb: &Path, stamp: Stamp) -> bool {
        let Ok(file) = fs::File::open(thumb) else {
            return false;
        };
        let Ok(reader) = png::Decoder::new(io::BufReader::new(file)).read_info() else {
            return false;
        };
        let expected = stamp.mtime.to_string();
        let chunks = &reader.info().uncompressed_latin1_text;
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

    /// Decodes `file` within the limits and scales it down to fit `size`,
    /// preserving RGB8 without alpha expansion when the source is opaque RGB8.
    fn render(file: &Path, size: ThumbSize) -> Result<RenderedThumb, ThumbError> {
        let image = decode(file, MAX_FILE_BYTES, false)?;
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
                    original,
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
                    original,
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
                    original,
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
        self.generate_with_key(file, &uri, &name, Stamp { mtime, revision }, size)
            .map(|(path, _)| path)
    }

    fn generate_with_key(
        &self,
        file: &Path,
        uri: &str,
        name: &str,
        stamp: Stamp,
        size: ThumbSize,
    ) -> Result<(PathBuf, RenderedThumb), ThumbError> {
        // Thumbnails of thumbnails would fill the cache with itself.
        if file.starts_with(&self.root) {
            return Err(ThumbError::Unreadable("it is a thumbnail".to_owned()));
        }
        // Decoders are large and parse hostile data; a panic in one must not
        // take the application down.
        let rendered = std::panic::catch_unwind(|| Self::render(file, size))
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
                    Some(thumb.original),
                )?;
                Ok((target, thumb))
            }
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
        self.generate_with_key(file, &uri, &name, stamp, size)
            .ok()
            .map(|(path, _)| path)
    }

    /// Gets or generates a thumbnail and returns RGBA pixels ready to draw
    /// directly, avoiding a redundant PNG re-decode from disk on cache misses.
    pub fn get_picture_revision(
        &self,
        file: &Path,
        size: ThumbSize,
        edge: u32,
        max_bytes: u64,
        revision: Revision,
    ) -> Option<crate::preview::Picture> {
        if revision.bytes > max_bytes {
            return None;
        }
        let stamp = revision.into();
        let (uri, name) = Self::key_for(file);
        let thumb = self.root.join(size.dir()).join(&name);
        if Self::is_current(&thumb, stamp) {
            return crate::preview::picture(&thumb, u64::MAX, (edge, edge)).ok();
        }
        let fail = self.root.join(FAIL_DIR).join(&name);
        if Self::is_current(&fail, stamp) {
            return None;
        }
        let (_, rendered) = self
            .generate_with_key(file, &uri, &name, stamp, size)
            .ok()?;
        Some(rendered.into_picture(edge))
    }
}

struct RenderedThumb {
    width: u32,
    height: u32,
    color: png::ColorType,
    pixels: Vec<u8>,
    original: (u32, u32),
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
                let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
                for px in rgb.as_chunks::<3>().0 {
                    rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
                }
                (w, h, rgba)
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
            original: self.original,
        }
    }
}

/// Scales `(w, h)` down preserving aspect ratio to fit within `edge × edge`,
/// matching `image::DynamicImage::thumbnail`. Never scales up.
fn fit_within(w: u32, h: u32, edge: u32) -> (u32, u32) {
    if w <= edge && h <= edge {
        return (w, h);
    }
    let w_f = f64::from(w);
    let h_f = f64::from(h);
    let edge_f = f64::from(edge);
    let ratio = (edge_f / w_f).min(edge_f / h_f);
    let nw = (w_f * ratio).round().max(1.0) as u32;
    let nh = (h_f * ratio).round().max(1.0) as u32;
    (nw.min(edge), nh.min(edge))
}

/// Fast integer area-averaging (box) downscaler operating directly on raw
/// packed `C`-channel 8-bit pixel buffers (`C = 3` RGB8 or `C = 4` RGBA8).
fn box_downscale<const C: usize>(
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
    for dy in 0..dh {
        let y0 = dy * sh / dh;
        let y1 = ((dy + 1) * sh / dh).max(y0 + 1).min(sh);
        let y_count = y1 - y0;
        let dst_row = &mut dst[dy * dw * C..(dy + 1) * dw * C];
        for (dx, &(x0, x1)) in x_bounds.iter().enumerate() {
            let count = ((x1 - x0) * y_count) as u32;
            let half = count / 2;
            let mut sums = [0u32; C];
            for y in y0..y1 {
                let row = &src[y * row_stride + x0 * C..y * row_stride + x1 * C];
                for px in row.as_chunks::<C>().0 {
                    for c in 0..C {
                        sums[c] += u32::from(px[c]);
                    }
                }
            }
            let out_px = &mut dst_row[dx * C..(dx + 1) * C];
            for c in 0..C {
                out_px[c] = ((sums[c] + half) / count) as u8;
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
    use image::ImageDecoder as _;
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
    let unreadable = |error: image::ImageError| match error {
        image::ImageError::Limits(_) => ThumbError::TooLarge,
        other => ThumbError::Unreadable(other.to_string()),
    };
    let mut reader = image::ImageReader::new(io::BufReader::with_capacity(64 * 1024, opened))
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
}
