//! What the quick preview reads (S16, R-023, docs/history/plans.md): a
//! picture within the thumbnailer's limits, the head of a text, a folder's
//! first names, a thumbnail another application left. Every read is bounded
//! and for a worker thread. PDF and video previews run fixed sandboxed renderers (D-050, D-051).

use std::{
    fs,
    io::{Cursor, Read},
    os::unix::ffi::OsStrExt as _,
    path::{Path, PathBuf},
    process::Stdio,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use crate::{
    file_read::open_regular,
    thumbnails::{self, ThumbError, ThumbSize, ThumbnailCache},
};

/// How much of a text is shown.
pub const TEXT_BYTES: usize = 512 * 1024;
/// A cap on the number of virtual lines and lines selected together.
pub const TEXT_LINES: usize = 8192;
/// The characters shown of one line; the rest is an ellipsis.
pub const LINE_CHARS: usize = 500;
/// Counting a folder's entries stops here.
pub const COUNTED: usize = 100_000;
/// The names shown of a folder.
pub const NAMES: usize = 20;

/// A picture as it will be drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// Pixels across.
    pub width: u32,
    /// Pixels down.
    pub height: u32,
    /// Straight RGBA, row by row.
    pub pixels: Vec<u8>,
    /// The file's own width and height, the way up it is shown.
    pub original: (u32, u32),
}

/// The head of a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text {
    /// Its lines, fit for display only.
    pub lines: Vec<String>,
    /// The file goes on past the byte or line limit.
    pub cut: bool,
}

/// What a folder holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    /// Its entries, hidden ones too, up to [`COUNTED`].
    pub count: usize,
    /// It holds more.
    pub more: bool,
    /// The first [`NAMES`] of the names not hidden, in natural order, each
    /// with whether it is a folder.
    pub first: Vec<(Vec<u8>, bool)>,
}

/// Reads the picture `file` of at most `max_bytes`, the way up it says
/// (EXIF), scaled down to fit `room` pixels; never up. A decoder's panic is
/// a picture that could not be read.
pub fn picture(file: &Path, max_bytes: u64, room: (u32, u32)) -> Result<Picture, ThumbError> {
    std::panic::catch_unwind(|| {
        let image = thumbnails::decode(file, max_bytes, true)?;
        let original = (image.width(), image.height());
        let room = (room.0.max(1), room.1.max(1));
        let (target_w, target_h) =
            thumbnails::fit_within_rect(original.0, original.1, room.0, room.1);
        let scaled = target_w < original.0 || target_h < original.1;
        let (width, height, pixels) = match image {
            image::DynamicImage::ImageRgb8(rgb) => {
                let (w, h, rgb_bytes) = if scaled {
                    thumbnails::box_downscale::<3>(
                        rgb.as_raw(),
                        original.0,
                        original.1,
                        target_w,
                        target_h,
                    )
                } else {
                    (original.0, original.1, rgb.into_raw())
                };
                (w, h, thumbnails::expand_rgb_to_rgba(&rgb_bytes))
            }
            image::DynamicImage::ImageRgba8(rgba) => {
                if scaled {
                    thumbnails::box_downscale::<4>(
                        rgba.as_raw(),
                        original.0,
                        original.1,
                        target_w,
                        target_h,
                    )
                } else {
                    (original.0, original.1, rgba.into_raw())
                }
            }
            other => {
                let rgba = other.to_rgba8();
                if scaled {
                    thumbnails::box_downscale::<4>(
                        rgba.as_raw(),
                        original.0,
                        original.1,
                        target_w,
                        target_h,
                    )
                } else {
                    (original.0, original.1, rgba.into_raw())
                }
            }
        };
        Ok(Picture {
            width,
            height,
            pixels,
            original,
        })
    })
    .unwrap_or_else(|_| Err(ThumbError::Unreadable("the decoder failed".to_owned())))
}

/// Why an optional renderer fell back to file facts.
#[derive(Debug, PartialEq, Eq)]
pub enum RenderError {
    /// The optional system tools could not be found.
    Unavailable,
    /// The file exceeded the preview size limit.
    TooLarge,
    /// The renderer reached its deadline.
    Deadline,
    /// The last view left before the renderer finished.
    Cancelled,
    /// The file could not be read or the renderer could not produce an image.
    Unreadable,
}

const PDF_RENDERER: &str = "/usr/bin/pdftoppm";
/// The largest file that a renderer reads whole. Of a video it reads only the
/// start and the index (D-058).
const READ_WHOLE: u64 = 128 * 1024 * 1024;
const RENDER_EDGE: u32 = 1536;
const RENDER_OUTPUT_BYTES: usize = 8 * 1024 * 1024;

/// Renders page one to a bounded image. Uses an already-open input descriptor
/// and a private namespace with no mounted home, session sockets or host network.
pub fn pdf(
    file: &Path,
    limit: u64,
    room: (u32, u32),
    cancelled: &AtomicBool,
) -> Result<Picture, RenderError> {
    let edge = render_edge(room);
    let mut command = renderer(file, limit.min(READ_WHOLE), PDF_RENDERER)?;
    command
        .args([
            PDF_RENDERER,
            "-f",
            "1",
            "-l",
            "1",
            "-singlefile",
            "-png",
            "-scale-to",
        ])
        .arg(edge.to_string())
        .arg("-");
    rendered_picture(command, edge, cancelled)
}

/// Optional facts about the first relevant stream in a media file.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct MediaDetails {
    /// Length of the container, if known.
    pub duration: Option<Duration>,
    /// Name of the selected stream's codec.
    pub codec: Option<String>,
    /// Coded video dimensions in pixels.
    pub dimensions: Option<(u32, u32)>,
    /// Audio sample rate in Hz.
    pub sample_rate: Option<u32>,
    /// Number of audio channels.
    pub channels: Option<u8>,
}

/// A rendered still and any metadata gathered within the same request budget.
pub struct Video {
    /// First decoded frame, reduced to the requested size.
    pub picture: Picture,
    /// Facts about the video, if its probe completed.
    pub details: Option<MediaDetails>,
}

/// Reads the first picture of a local video, with its facts.
pub fn video(
    file: &Path,
    limit: u64,
    room: (u32, u32),
    cancelled: &AtomicBool,
) -> Result<Video, RenderError> {
    let started = Instant::now();
    let picture = video_still(file, limit, room, cancelled)?;
    let remaining = crate::preview_process::WALL_TIME.saturating_sub(started.elapsed());
    let details = probe_media(file, limit, Stream::Video, remaining, cancelled);
    Ok(Video { picture, details })
}

/// Reads the first picture of a local video through FFmpeg in the preview sandbox.
pub fn video_still(
    file: &Path,
    limit: u64,
    room: (u32, u32),
    cancelled: &AtomicBool,
) -> Result<Picture, RenderError> {
    let edge = render_edge(room);
    let mut command = renderer(file, limit, FFMPEG)?;
    command
        .args([
            FFMPEG,
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-max_alloc",
            "67108864",
            "-filter_threads",
            "1",
            "-threads",
            "1",
            "-protocol_whitelist",
            "fd",
            "-format_whitelist",
            VIDEO_FORMATS,
            "-probesize",
            "1048576",
            "-analyzeduration",
            "500000",
            "-i",
            "fd:",
            "-map",
            "0:V:0",
            "-an",
            "-sn",
            "-dn",
            "-frames:v",
            "1",
            "-vf",
        ])
        .arg(fit_in(edge))
        .args(["-threads", "1", "-c:v", "png", "-f", "image2pipe", "pipe:1"]);
    rendered_picture(command, edge, cancelled)
}

/// The cover in a music file, through FFmpeg in the preview sandbox.
pub fn album_cover(
    file: &Path,
    limit: u64,
    room: (u32, u32),
    cancelled: &AtomicBool,
) -> Result<Picture, RenderError> {
    let edge = render_edge(room);
    let mut command = renderer(file, limit.min(READ_WHOLE), FFMPEG)?;
    command
        .args([FFMPEG, "-hide_banner", "-nostdin", "-v", "error"])
        .args(["-max_alloc", "67108864", "-filter_threads", "1"])
        .args(["-threads", "1", "-protocol_whitelist", "fd"])
        .arg("-format_whitelist")
        .arg(format!("{AUDIO_FORMATS},{VIDEO_FORMATS}"))
        .args(["-i", "fd:", "-map", "0:v:0", "-an", "-frames:v", "1"])
        .arg("-vf")
        .arg(fit_in(edge))
        .args(["-threads", "1", "-c:v", "png", "-f", "image2pipe", "pipe:1"]);
    rendered_picture(command, edge, cancelled)
}

/// "Aa" in the font `file`, dark on white, through FFmpeg in the preview
/// sandbox, which gets a copy of the font. [`RenderError::Unreadable`] for a
/// font without these letters, such as one of Arabic only.
pub fn font_sample(
    file: &Path,
    limit: u64,
    room: (u32, u32),
    cancelled: &AtomicBool,
) -> Result<Picture, RenderError> {
    let edge = render_edge(room);
    let bind = ["--ro-bind-data", "0", "/font"];
    let drawn = |letters: &str| {
        let mut command = renderer_with(file, limit.min(READ_WHOLE), FFMPEG, &bind)?;
        command
            .args([FFMPEG, "-hide_banner", "-nostdin", "-v", "error"])
            .args(["-filter_threads", "1", "-threads", "1", "-f", "lavfi", "-i"])
            .arg(format!("color=c=white:s={edge}x{edge}"))
            .args(["-frames:v", "1", "-vf"])
            .arg(format!(
                "drawtext=fontfile=/font:text={letters}:fontsize={}:fontcolor=0x1A1A1A:x=(w-text_w)/2:y=(h-text_h)/2",
                edge * 11 / 20
            ))
            .args(["-threads", "1", "-c:v", "png", "-f", "image2pipe", "pipe:1"]);
        rendered_picture(command, edge, cancelled)
    };
    let sample = drawn("Aa")?;
    // No font has these 2: a font draws the same for each letter it lacks.
    if sample == drawn("\u{FFFE}\u{FFFE}")? {
        return Err(RenderError::Unreadable);
    }
    Ok(sample)
}

/// FFmpeg's filter that makes a picture fit a square of `edge` pixels.
fn fit_in(edge: u32) -> String {
    format!("scale=w='min(iw,{edge})':h='min(ih,{edge})':force_original_aspect_ratio=decrease")
}

const FFMPEG: &str = "/usr/bin/ffmpeg";
const AUDIO_FORMATS: &str = "mp3,wav,flac,aac,aiff,au,ac3,ape,wv";
// Containers that store their own media. Playlist and network protocols cannot open other files.
const VIDEO_FORMATS: &str = "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,mpeg,mpegts,ogg,flv";

#[derive(Clone, Copy)]
enum Stream {
    Video,
    Audio,
}

/// Reads audio facts without playing or decoding any audio.
pub fn audio_details(file: &Path, limit: u64, cancelled: &AtomicBool) -> Option<MediaDetails> {
    probe_media(
        file,
        limit,
        Stream::Audio,
        crate::preview_process::WALL_TIME,
        cancelled,
    )
}

fn probe_media(
    file: &Path,
    limit: u64,
    stream: Stream,
    budget: Duration,
    cancelled: &AtomicBool,
) -> Option<MediaDetails> {
    if budget.is_zero() || cancelled.load(Ordering::Relaxed) {
        return None;
    }
    const FFPROBE: &str = "/usr/bin/ffprobe";
    let (which, entries, formats) = match stream {
        Stream::Video => ("V:0", "codec_name,width,height", VIDEO_FORMATS.to_owned()),
        Stream::Audio => (
            "a:0",
            "codec_name,sample_rate,channels",
            format!("{AUDIO_FORMATS},{VIDEO_FORMATS}"),
        ),
    };
    let mut command = renderer(file, limit, FFPROBE).ok()?;
    command.args([
        FFPROBE,
        "-v",
        "error",
        "-max_alloc",
        "67108864",
        "-protocol_whitelist",
        "fd",
        "-format_whitelist",
        &formats,
        "-probesize",
        "1048576",
        "-analyzeduration",
        "500000",
        "-select_streams",
        which,
        "-show_entries",
        &format!("stream={entries}:format=duration"),
        "-of",
        "default=noprint_wrappers=1",
        "-i",
        "fd:",
    ]);
    let output = crate::preview_process::capture_within(command, 4096, cancelled, budget).ok()?;
    media_details(std::str::from_utf8(&output).ok()?)
}

fn media_details(output: &str) -> Option<MediaDetails> {
    let mut details = MediaDetails::default();
    let (mut width, mut height) = (None, None);
    for (field, value) in output.lines().filter_map(|line| line.split_once('=')) {
        match field {
            "duration" => {
                details.duration = value
                    .parse::<f64>()
                    .ok()
                    .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok());
            }
            "codec_name"
                if !value.is_empty()
                    && value.len() <= 32
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') =>
            {
                details.codec = Some(value.to_owned());
            }
            "width" => width = value.parse::<u32>().ok().filter(|&value| value != 0),
            "height" => height = value.parse::<u32>().ok().filter(|&value| value != 0),
            "sample_rate" => {
                details.sample_rate = value.parse::<u32>().ok().filter(|&value| value != 0)
            }
            "channels" => details.channels = value.parse::<u8>().ok().filter(|&value| value != 0),
            _ => {}
        }
    }
    details.dimensions = width.zip(height);
    (details != MediaDetails::default()).then_some(details)
}

fn render_edge(room: (u32, u32)) -> u32 {
    room.0.max(room.1).clamp(1, RENDER_EDGE)
}

fn renderer(
    file: &Path,
    limit: u64,
    executable: &str,
) -> Result<std::process::Command, RenderError> {
    renderer_with(file, limit, executable, &[])
}

/// [`renderer`] with more arguments for the sandbox's namespace.
fn renderer_with(
    file: &Path,
    limit: u64,
    executable: &str,
    namespace: &[&str],
) -> Result<std::process::Command, RenderError> {
    let file = open_regular(file).map_err(|_| RenderError::Unreadable)?;
    if file.metadata().map_err(|_| RenderError::Unreadable)?.len() > limit {
        return Err(RenderError::TooLarge);
    }
    for tool in ["/usr/bin/bwrap", "/usr/bin/prlimit", executable] {
        if !Path::new(tool).is_file() {
            return Err(RenderError::Unavailable);
        }
    }
    let mut command = crate::preview_process::sandbox(executable, namespace);
    command.stdin(Stdio::from(file));
    Ok(command)
}

fn rendered_picture(
    command: std::process::Command,
    edge: u32,
    cancelled: &AtomicBool,
) -> Result<Picture, RenderError> {
    use crate::preview_process::{self, Failed};
    let png =
        preview_process::capture(command, RENDER_OUTPUT_BYTES, cancelled).map_err(|error| {
            match error {
                Failed::Deadline => RenderError::Deadline,
                Failed::Cancelled => RenderError::Cancelled,
                Failed::Renderer | Failed::OutputLimit => RenderError::Unreadable,
            }
        })?;
    decode_rendered_picture(&png, edge)
}

fn decode_rendered_picture(png: &[u8], edge: u32) -> Result<Picture, RenderError> {
    let mut reader = image::ImageReader::with_format(Cursor::new(png), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(edge);
    limits.max_image_height = Some(edge);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let pixels = reader
        .decode()
        .map_err(|_| RenderError::Unreadable)?
        .into_rgba8();
    let (width, height) = pixels.dimensions();
    Ok(Picture {
        width,
        height,
        pixels: pixels.into_raw(),
        original: (width, height),
    })
}

/// The largest thumbnail of `file` that is already in `cache` and current.
/// Makes none.
pub fn cached(cache: &ThumbnailCache, file: &Path) -> Option<PathBuf> {
    let revision = crate::thumbnails::Revision::read(file).ok()?;
    [ThumbSize::XLarge, ThumbSize::Large, ThumbSize::Normal]
        .into_iter()
        .find_map(|size| cache.lookup_revision(file, revision, size))
}

/// The first [`TEXT_BYTES`] of `file` as lines. Reads no further, however
/// large it is; a pipe or a device is refused unread.
pub fn text(file: &Path) -> std::io::Result<Text> {
    text_excerpt(open_regular(file)?)
}

/// Normalises the bounded prefix of a text stream for display.
pub(crate) fn text_excerpt(reader: impl Read) -> std::io::Result<Text> {
    let mut bytes = Vec::new();
    reader.take(TEXT_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    let cut = bytes.len() > TEXT_BYTES;
    bytes.truncate(TEXT_BYTES);
    let text = String::from_utf8_lossy(&bytes);
    let mut lines = text.lines();
    let shown = lines.by_ref().take(TEXT_LINES).map(shown).collect();
    Ok(Text {
        lines: shown,
        cut: cut || lines.next().is_some(),
    })
}

/// A line fit to draw: tabs as spaces, other controls replaced, cut at
/// [`LINE_CHARS`].
fn shown(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars();
    let mut count = 0;
    for char in chars.by_ref() {
        match char {
            '\t' => {
                let width = 4 - count % 4;
                out.extend(std::iter::repeat_n(' ', width));
                count += width;
            }
            char if char.is_control() => {
                out.push('\u{fffd}');
                count += 1;
            }
            char => {
                out.push(char);
                count += 1;
            }
        }
        if count >= LINE_CHARS {
            break;
        }
    }
    if chars.next().is_some() {
        out.push('\u{2026}');
    }
    out
}

/// Counts what `folder` holds and keeps its first names. Stops at
/// [`COUNTED`], or once `cancelled`.
pub fn folder(folder: &Path, cancelled: &AtomicBool) -> std::io::Result<Folder> {
    list(folder, cancelled, COUNTED)
}

fn list(folder: &Path, cancelled: &AtomicBool, limit: usize) -> std::io::Result<Folder> {
    let mut named = Vec::new();
    let mut count = 0;
    let mut more = false;
    for entry in fs::read_dir(folder)? {
        if cancelled.load(Ordering::Relaxed) {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        let entry = entry?;
        if count == limit {
            more = true;
            break;
        }
        count += 1;
        let name = entry.file_name();
        if !name.as_bytes().starts_with(b".") {
            let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            named.push((name.as_bytes().to_vec(), is_folder));
        }
    }
    let by_name = |a: &(Vec<u8>, bool), b: &(Vec<u8>, bool)| {
        rustphin_core::natural_cmp(&a.0, &b.0).then_with(|| a.0.cmp(&b.0))
    };
    if named.len() > NAMES {
        named.select_nth_unstable_by(NAMES, by_name);
        named.truncate(NAMES);
    }
    named.sort_by(by_name);
    Ok(Folder {
        count,
        more,
        first: named,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    #[test]
    fn media_details_keep_known_fields_and_discard_invalid_values() {
        let metadata = media_details(
            "duration=NaN\ncodec_name=pcm_s16le\nsample_rate=44100\nchannels=256\nwidth=192\nheight=0\n",
        ).unwrap();
        assert_eq!(metadata.codec.as_deref(), Some("pcm_s16le"));
        assert_eq!(metadata.sample_rate, Some(44_100));
        assert_eq!(metadata.duration, None);
        assert_eq!(metadata.channels, None);
        assert_eq!(metadata.dimensions, None);
        assert_eq!(
            media_details("duration=2.5\nwidth=192\nheight=108\n")
                .unwrap()
                .duration,
            Some(Duration::from_millis(2500))
        );
        assert!(media_details("codec_name=bad codec\nduration=-1\nwidth=0\n").is_none());
    }

    /// I-19: no video over 128 MiB had a picture, whatever the setting.
    #[test]
    fn a_large_video_gets_a_picture_when_the_limit_permits_it() {
        let tools = ["/usr/bin/bwrap", "/usr/bin/prlimit", FFMPEG];
        if !tools.iter().all(|tool| Path::new(tool).is_file()) {
            return;
        }
        use std::io::Write as _;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("film.mp4");
        let clip = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip.mp4");
        std::fs::copy(clip, &file).unwrap();
        // A free block of 200 MiB after the film, a hole on the disk. FFmpeg
        // jumps over it, as over the pictures of a real film.
        let mut opened = std::fs::OpenOptions::new()
            .append(true)
            .open(&file)
            .unwrap();
        let block = 200_u32 << 20;
        opened.write_all(&block.to_be_bytes()).unwrap();
        opened.write_all(b"free").unwrap();
        let end = opened.metadata().unwrap().len() + u64::from(block) - 8;
        opened.set_len(end).unwrap();
        let still = |limit| video_still(&file, limit, (64, 64), &AtomicBool::new(false));
        assert_eq!(still(100 << 20).unwrap_err(), RenderError::TooLarge);
        let picture = still(500 << 20).unwrap();
        assert_eq!((picture.width, picture.height), (64, 48));
    }

    #[test]
    fn rendered_raster_cannot_exceed_its_requested_dimensions() {
        let mut encoded = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut encoded, 2, 1);
            encoder.set_color(png::ColorType::Rgb);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&[255; 6])
                .unwrap();
        }
        assert!(matches!(
            decode_rendered_picture(&encoded, 1),
            Err(RenderError::Unreadable)
        ));
        assert_eq!(
            decode_rendered_picture(&encoded, 2).unwrap().original,
            (2, 1)
        );
    }

    use super::*;
    use std::os::unix::fs::MetadataExt as _;

    fn png(dir: &Path, width: u32, height: u32) -> PathBuf {
        let file = dir.join("picture.png");
        image::RgbaImage::from_pixel(width, height, image::Rgba([200, 10, 10, 255]))
            .save(&file)
            .unwrap();
        file
    }

    #[test]
    fn a_picture_is_scaled_down_to_the_room_and_keeps_its_own_size() {
        let dir = tempfile::tempdir().unwrap();
        let file = png(dir.path(), 400, 200);
        let picture = picture(&file, 1 << 20, (100, 100)).unwrap();
        assert_eq!((picture.width, picture.height), (100, 50));
        assert_eq!(picture.original, (400, 200));
        assert_eq!(picture.pixels.len(), 100 * 50 * 4);
    }

    #[test]
    fn a_small_picture_is_never_scaled_up() {
        let dir = tempfile::tempdir().unwrap();
        let file = png(dir.path(), 8, 4);
        let picture = picture(&file, 1 << 20, (100, 100)).unwrap();
        assert_eq!((picture.width, picture.height), (8, 4));
    }

    #[test]
    fn a_picture_over_the_limit_is_too_large() {
        let dir = tempfile::tempdir().unwrap();
        let file = png(dir.path(), 64, 64);
        assert!(matches!(
            picture(&file, 10, (100, 100)),
            Err(ThumbError::TooLarge)
        ));
    }

    #[test]
    fn a_damaged_picture_could_not_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("broken.png");
        fs::write(&file, b"\x89PNG\r\n\x1a\nnot really").unwrap();
        assert!(matches!(
            picture(&file, 1 << 20, (100, 100)),
            Err(ThumbError::Unreadable(_))
        ));
    }

    /// A camera's sideways JPEG: EXIF orientation 6, a quarter turn.
    #[test]
    fn a_photo_stands_the_way_up_it_says() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("photo.jpg");
        image::RgbImage::from_pixel(40, 20, image::Rgb([9, 9, 9]))
            .save(&file)
            .unwrap();
        let mut bytes = fs::read(&file).unwrap();
        let exif: &[u8] = b"\xff\xe1\x00\x22Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        bytes.splice(2..2, exif.iter().copied());
        fs::write(&file, bytes).unwrap();
        let picture = picture(&file, 1 << 20, (100, 100)).unwrap();
        assert_eq!(picture.original, (20, 40));
    }

    #[test]
    fn picture_downscales_rgb8_and_rgba8_preserving_colors_and_aspect_ratio() {
        let dir = tempfile::tempdir().unwrap();
        let rgb_path = dir.path().join("rgb.png");
        let rgb = image::RgbImage::from_fn(200, 100, |x, _| {
            if x < 100 {
                image::Rgb([220, 40, 10])
            } else {
                image::Rgb([15, 60, 230])
            }
        });
        rgb.save(&rgb_path).unwrap();
        let pic = picture(&rgb_path, 1 << 20, (50, 50)).unwrap();
        assert_eq!(pic.original, (200, 100));
        assert_eq!((pic.width, pic.height), (50, 25));
        assert_eq!(&pic.pixels[..4], &[220, 40, 10, 255]);
        assert_eq!(&pic.pixels[49 * 4..50 * 4], &[15, 60, 230, 255]);

        let rgba_path = dir.path().join("rgba.png");
        let rgba = image::RgbaImage::from_fn(100, 200, |_, y| {
            if y < 100 {
                image::Rgba([20, 200, 80, 180])
            } else {
                image::Rgba([190, 30, 150, 90])
            }
        });
        rgba.save(&rgba_path).unwrap();
        let pic = picture(&rgba_path, 1 << 20, (80, 50)).unwrap();
        assert_eq!(pic.original, (100, 200));
        assert_eq!((pic.width, pic.height), (25, 50));
        assert_eq!(&pic.pixels[..4], &[20, 200, 80, 180]);
        assert_eq!(
            &pic.pixels[(49 * 25) * 4..(49 * 25 + 1) * 4],
            &[190, 30, 150, 90]
        );
    }

    #[test]
    fn a_text_of_a_gibibyte_gives_only_its_head() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("big.txt");
        fs::write(&file, "first\nsecond\n").unwrap();
        // Sparse: it takes no room on the disk.
        fs::OpenOptions::new()
            .write(true)
            .open(&file)
            .unwrap()
            .set_len(1 << 30)
            .unwrap();
        let text = text(&file).unwrap();
        assert!(text.cut);
        assert_eq!(text.lines[..2], ["first", "second"]);
        assert_eq!(text.lines.len(), 3, "the zeros are one line");
        assert_eq!(text.lines[2].chars().count(), LINE_CHARS + 1);
    }

    #[test]
    fn a_text_excerpt_can_read_past_256_kib_and_limits_the_number_of_lines() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("excerpt.txt");
        let mut excerpt = format!("{}\n", "a".repeat(128)).repeat(2500);
        excerpt.push_str("Farther in\n");
        fs::write(&file, excerpt).unwrap();
        let read = text(&file).unwrap();
        assert!(!read.cut);
        assert_eq!(read.lines.last().map(String::as_str), Some("Farther in"));

        fs::write(&file, "short\n".repeat(TEXT_LINES + 1)).unwrap();
        let read = text(&file).unwrap();
        assert!(read.cut);
        assert_eq!(read.lines.len(), TEXT_LINES);
    }

    #[test]
    fn a_text_s_bytes_are_made_fit_to_draw() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("odd.txt");
        fs::write(&file, b"a\tb\r\ncaf\xe9\x1b[0m\n").unwrap();
        let text = text(&file).unwrap();
        assert!(!text.cut);
        assert_eq!(text.lines, ["a   b", "caf\u{fffd}\u{fffd}[0m"]);
    }

    #[test]
    fn a_pipe_is_not_read_as_text() {
        let dir = tempfile::tempdir().unwrap();
        let pipe = dir.path().join("pipe.txt");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&pipe)
                .status()
                .unwrap()
                .success()
        );
        assert!(text(&pipe).is_err());
    }

    #[test]
    fn a_folder_says_how_many_and_its_first_names() {
        let dir = tempfile::tempdir().unwrap();
        for n in 1..=25 {
            fs::write(dir.path().join(format!("file{n}")), "").unwrap();
        }
        fs::write(dir.path().join(".hidden"), "").unwrap();
        fs::create_dir(dir.path().join("album")).unwrap();
        let folder = folder(dir.path(), &AtomicBool::new(false)).unwrap();
        assert_eq!((folder.count, folder.more), (27, false));
        assert_eq!(folder.first.len(), NAMES);
        assert_eq!(folder.first[0], (b"album".to_vec(), true));
        assert_eq!(folder.first[2], (b"file2".to_vec(), false), "natural order");
        assert_eq!(folder.first[19], (b"file19".to_vec(), false));
    }

    #[test]
    fn counting_stops_at_its_limit_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        for n in 0..6 {
            fs::write(dir.path().join(format!("f{n}")), "").unwrap();
        }
        let folder = list(dir.path(), &AtomicBool::new(false), 5).unwrap();
        assert_eq!((folder.count, folder.more), (5, true));
    }

    #[test]
    fn a_cancelled_count_stops() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a"), "").unwrap();
        let stopped = folder(dir.path(), &AtomicBool::new(true)).unwrap_err();
        assert_eq!(stopped.kind(), std::io::ErrorKind::Interrupted);
    }

    #[test]
    fn the_largest_current_thumbnail_is_found_and_none_is_made() {
        let dir = tempfile::tempdir().unwrap();
        let file = png(dir.path(), 300, 300);
        let cache = ThumbnailCache::new(dir.path().join("cache"));
        assert_eq!(cached(&cache, &file), None);
        assert!(!dir.path().join("cache").exists(), "nothing was written");
        let mtime = fs::metadata(&file).unwrap().mtime();
        cache.generate(&file, mtime, ThumbSize::Normal).unwrap();
        let large = cache.generate(&file, mtime, ThumbSize::Large).unwrap();
        assert_eq!(cached(&cache, &file), Some(large));
    }
}
