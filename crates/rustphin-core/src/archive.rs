//! Archive formats for the operation engine (W-111, D-032): which formats
//! there are, which names an entry may have, and reading and writing them.
//!
//! Archives are untrusted. Every entry name is checked by [`entry_path`]
//! before anything is written, links must stay inside the destination
//! ([`link_stays_inside`]), and only files, folders and such links are ever
//! made. The engine (`ops::archive`) does the writing, through `Fs`.

use std::{
    collections::HashSet,
    ffi::OsStr,
    io::{self, BufReader, BufWriter, Cursor, Read, Seek, Write},
    ops::ControlFlow,
    os::unix::ffi::OsStrExt as _,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use jiff::tz::TimeZone;
use rayon::prelude::*;

use crate::fs::ReadSeek;

/// Read buffer capacity for archive codecs so they do not issue tiny syscalls
/// against raw `fs::File` handles.
const IO_BUFFER: usize = 256 * 1024;
/// Buffer size for copying file payloads into new archives.
const COPY_BUFFER: usize = 128 * 1024;
/// Minimum uncompressed size before multi-threaded encoders spin up workers.
const MT_ENCODE_THRESHOLD: u64 = 1024 * 1024;
/// Minimum uncompressed size before parallel ZIP/GZIP/7Z chunked encoding kicks in.
const PARALLEL_ARCHIVE_MIN_BYTES: u64 = 256 * 1024;
/// Maximum single file buffered in memory for parallel ZIP/7Z chunk encoding;
/// larger files stream directly so huge archives keep bounded RAM.
const PARALLEL_SINGLE_FILE_MAX: u64 = 8 * 1024 * 1024;
/// Maximum total uncompressed bytes buffered per parallel compression wave.
const PARALLEL_WAVE_MAX_BYTES: u64 = 48 * 1024 * 1024;
/// Independent block/chunk size ceiling for multi-threaded XZ and 7Z compression.
const MT_BLOCK_SIZE: u64 = 4 * 1024 * 1024;

/// Worker thread count for parallel archive decoding/encoding, capped to keep
/// memory bounded while saturating multi-core CPUs.
pub(crate) fn archive_threads() -> u32 {
    std::thread::available_parallelism().map_or(1, |count| (count.get() as u32).clamp(1, 16))
}

/// A seek-aware buffered reader for random-access archive formats (ZIP, 7Z).
///
/// Unlike `std::io::BufReader`, whose `seek(SeekFrom::Start(_))` always
/// discards the entire buffer and forces a fresh 256 KiB kernel read on every
/// ZIP entry, this reader tracks the file offset of its buffer window and
/// satisfies seeks inside that window in memory with zero syscalls.
struct SeekBufReader<R> {
    inner: R,
    buf: Vec<u8>,
    /// File offset corresponding to `buf[0]`.
    buf_start: u64,
    /// Number of valid bytes currently loaded in `buf[..buf_len]`.
    buf_len: usize,
    /// Current logical stream position.
    pos: u64,
    /// Last known cursor position of `inner`; `None` forces a seek before reading.
    inner_pos: Option<u64>,
    /// Known total length of the stream, cached on the first `SeekFrom::End`.
    len: Option<u64>,
}

impl<R: Read + Seek> SeekBufReader<R> {
    fn with_capacity(capacity: usize, mut inner: R) -> Self {
        let pos = inner.stream_position().ok();
        Self {
            inner,
            buf: vec![0u8; capacity.max(4096)],
            buf_start: pos.unwrap_or(0),
            buf_len: 0,
            pos: pos.unwrap_or(0),
            inner_pos: pos,
            len: None,
        }
    }

    fn sync_inner(&mut self) -> io::Result<()> {
        if self.inner_pos != Some(self.pos) {
            let actual = self.inner.seek(io::SeekFrom::Start(self.pos))?;
            self.inner_pos = Some(actual);
        }
        Ok(())
    }

    fn refill(&mut self) -> io::Result<()> {
        self.sync_inner()?;
        self.buf_start = self.pos;
        self.buf_len = 0;
        loop {
            match self.inner.read(&mut self.buf) {
                Ok(n) => {
                    self.buf_len = n;
                    self.inner_pos = Some(self.pos.saturating_add(n as u64));
                    return Ok(());
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    self.inner_pos = None;
                    return Err(error);
                }
            }
        }
    }
}

impl<R: Read + Seek> Read for SeekBufReader<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        let buf_end = self.buf_start.saturating_add(self.buf_len as u64);
        if self.pos < self.buf_start || self.pos >= buf_end {
            // Bypass the buffer for reads at least as large as the buffer.
            if out.len() >= self.buf.len() {
                self.sync_inner()?;
                let n = match self.inner.read(out) {
                    Ok(n) => n,
                    Err(error) => {
                        self.inner_pos = None;
                        return Err(error);
                    }
                };
                self.pos = self.pos.saturating_add(n as u64);
                self.inner_pos = Some(self.pos);
                return Ok(n);
            }
            self.refill()?;
            if self.buf_len == 0 {
                return Ok(0);
            }
        }
        let offset = (self.pos - self.buf_start) as usize;
        let available = self.buf_len - offset;
        let take = available.min(out.len());
        out[..take].copy_from_slice(&self.buf[offset..offset + take]);
        self.pos += take as u64;
        Ok(take)
    }
}

impl<R: Read + Seek> Seek for SeekBufReader<R> {
    fn seek(&mut self, target: io::SeekFrom) -> io::Result<u64> {
        let next = match target {
            io::SeekFrom::Start(offset) => offset,
            io::SeekFrom::Current(delta) => {
                self.pos.checked_add_signed(delta).ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "invalid seek to a negative or overflowing position",
                    )
                })?
            }
            io::SeekFrom::End(delta) => {
                let len = match self.len {
                    Some(len) => len,
                    None => {
                        let len = self.inner.seek(io::SeekFrom::End(0))?;
                        self.inner_pos = Some(len);
                        self.len = Some(len);
                        len
                    }
                };
                len.checked_add_signed(delta).ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "invalid seek to a negative or overflowing position",
                    )
                })?
            }
        };
        self.pos = next;
        Ok(self.pos)
    }
}

/// The archive formats Rustphin reads, and writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// ZIP.
    Zip,
    /// TAR, uncompressed.
    Tar,
    /// TAR with gzip.
    TarGz,
    /// TAR with bzip2.
    TarBz2,
    /// TAR with xz.
    TarXz,
    /// TAR with Zstandard.
    TarZst,
    /// 7-Zip.
    SevenZ,
    /// Any other format, read (never written) by the reader the
    /// application's [`ForeignReader`]: libarchive (D-036).
    Foreign,
}

/// How hard to compress.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Level {
    /// Quick, larger.
    Fast,
    /// The formats' usual balance.
    #[default]
    Normal,
    /// Slow, smallest.
    Smallest,
}

/// Name endings for each format, longest first, matched without case.
const SUFFIXES: [(&str, Format); 13] = [
    (".tar.gz", Format::TarGz),
    (".tar.bz2", Format::TarBz2),
    (".tar.xz", Format::TarXz),
    (".tar.zst", Format::TarZst),
    (".tgz", Format::TarGz),
    (".tbz2", Format::TarBz2),
    (".tbz", Format::TarBz2),
    (".txz", Format::TarXz),
    (".tzst", Format::TarZst),
    (".tar", Format::Tar),
    (".zip", Format::Zip),
    (".7z", Format::SevenZ),
    (".jar", Format::Zip),
];

impl Format {
    /// The usual ending of a new archive's name: `zip`, `tar.gz`…
    pub fn extension(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::Tar => "tar",
            Self::TarGz => "tar.gz",
            Self::TarBz2 => "tar.bz2",
            Self::TarXz => "tar.xz",
            Self::TarZst => "tar.zst",
            Self::SevenZ => "7z",
            // Never written; names have no one ending.
            Self::Foreign => "",
        }
    }

    /// The format a name's ending suggests.
    pub fn from_name(name: &[u8]) -> Option<Self> {
        suffix(name).map(|(_, format)| format)
    }

    /// Whether Rustphin can make archives of this format.
    pub fn writable(self) -> bool {
        !matches!(self, Self::TarBz2 | Self::Tar | Self::Foreign)
    }
}

/// The format and length of the archive ending of `name`, if any.
fn suffix(name: &[u8]) -> Option<(usize, Format)> {
    SUFFIXES.iter().find_map(|(ending, format)| {
        let ending = ending.as_bytes();
        (name.len() > ending.len()
            && name[name.len() - ending.len()..].eq_ignore_ascii_case(ending))
        .then_some((ending.len(), *format))
    })
}

/// `name` without its archive ending: the folder name Extract makes.
/// A name with no known ending is kept whole.
pub fn stem(name: &[u8]) -> &[u8] {
    match suffix(name) {
        Some((length, _)) => &name[..name.len() - length],
        None => name,
    }
}

/// The folder "Extract into" makes for the archive called `name`: the name
/// without its archive ending, or else without its last ending, as Ark
/// names it ("notes.txt.gz" gives "notes.txt", "disc.iso" gives "disc").
pub fn folder_stem(name: &[u8]) -> &[u8] {
    let short = stem(name);
    if short.len() < name.len() {
        return short;
    }
    match name.iter().rposition(|&byte| byte == b'.') {
        Some(dot) if dot > 0 => &name[..dot],
        _ => name,
    }
}

/// The format of the archive called `name` that starts with `head`, judged
/// by its content: a ZIP or 7Z is recognised whatever its name; a
/// compressed stream counts as a TAR when its name says so. `None` when
/// Rustphin cannot open it itself (another format, or a lone compressed
/// file).
pub fn detect(name: &[u8], head: &[u8]) -> Option<Format> {
    let starts = |magic: &[u8]| head.starts_with(magic);
    if starts(b"PK\x03\x04") || starts(b"PK\x05\x06") {
        return Some(Format::Zip);
    }
    if starts(b"7z\xBC\xAF\x27\x1C") {
        return Some(Format::SevenZ);
    }
    let named = Format::from_name(name);
    let compressed = if starts(&[0x1F, 0x8B]) {
        Some(Format::TarGz)
    } else if starts(b"BZh") {
        Some(Format::TarBz2)
    } else if starts(&[0xFD, b'7', b'z', b'X', b'Z', 0]) {
        Some(Format::TarXz)
    } else if starts(&[0x28, 0xB5, 0x2F, 0xFD]) {
        Some(Format::TarZst)
    } else {
        None
    };
    match compressed {
        Some(format) => (named == Some(format)).then_some(format),
        // Old TAR files have no "ustar" mark; their name says what they are.
        None => (named == Some(Format::Tar) || head.len() > 262 && &head[257..262] == b"ustar")
            .then_some(Format::Tar),
    }
}

/// Where an entry called `raw` goes, relative to the destination, or why it
/// may not be written. `.` parts are dropped; an absolute name, a `..` part,
/// a NUL byte or an empty name is refused, so nothing can be written
/// outside the destination.
pub fn entry_path(raw: &[u8]) -> Result<PathBuf, &'static str> {
    if raw.contains(&0) {
        return Err("its name holds a NUL byte");
    }
    if raw.starts_with(b"/") {
        return Err("its name starts at the root of the disk");
    }
    let mut path = PathBuf::new();
    for part in raw.split(|byte| *byte == b'/') {
        match part {
            b"" | b"." => {}
            b".." => return Err("its name leads outside the folder"),
            part => path.push(OsStr::from_bytes(part)),
        }
    }
    if path.as_os_str().is_empty() {
        return Err("it has no name");
    }
    Ok(path)
}

/// Whether a link at `entry` (relative to the destination) pointing to
/// `target` stays inside the destination. An absolute target never does.
///
/// The rule (W-133): `..` parts may only come first, and no more of them
/// than `entry` has folders above it; after the first name, only names
/// follow (`../../lib/a.so`, never `x/../y`). Counting `..` alone is not
/// enough, because a name on the way may be a link the same archive makes:
/// with `d/l -> ..`, the target `l/../..` of `d/m` climbs from where `l`
/// leads, not from `d/l`. With this rule every link in an extracted tree
/// stays inside, whatever the order of its entries: its `..` parts climb
/// real folders (the engine makes every folder that holds an entry a real
/// folder, never a link), and each name after them is a folder, a file or
/// a link that itself stays inside.
pub fn link_stays_inside(entry: &Path, target: &[u8]) -> bool {
    if target.is_empty() || target.starts_with(b"/") || target.contains(&0) {
        return false;
    }
    let mut depth: usize = entry
        .parent()
        .map_or(0, |parent| parent.components().count());
    let mut named = false;
    for part in Path::new(OsStr::from_bytes(target)).components() {
        match part {
            Component::Normal(_) => named = true,
            Component::CurDir => {}
            Component::ParentDir if named => return false,
            Component::ParentDir => match depth.checked_sub(1) {
                Some(up) => depth = up,
                None => return false,
            },
            Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    true
}

/// What an entry is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// A regular file.
    File,
    /// A folder.
    Directory,
    /// A symbolic link to this target.
    Link(Vec<u8>),
    /// Anything else: a device, a pipe or a hard link. Never made.
    Special,
}

/// One entry as an archive describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// Its name in the archive, `/`-separated bytes.
    pub name: Vec<u8>,
    /// What it is.
    pub kind: Kind,
    /// Its permission bits, when the archive keeps them.
    pub mode: Option<u32>,
    /// When it was last changed, in seconds since 1970, if known.
    pub modified: Option<i64>,
    /// Its size in bytes.
    pub size: u64,
}

/// Why an archive could not be read.
#[derive(Debug)]
pub enum ReadError {
    /// It is encrypted and no password was given.
    NeedsPassword,
    /// The password given is wrong.
    WrongPassword,
    /// It is damaged or not what its format says.
    Damaged(String),
    /// Reading or the visitor failed.
    Io(io::Error),
}

impl From<io::Error> for ReadError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// What the visitor of [`read_entries`] is called with first: how many
/// entries and bytes the archive declares, when its format says so (ZIP
/// and 7Z) before reading it.
pub type Totals<'a> = &'a mut dyn FnMut(u64, u64) -> ControlFlow<()>;

/// Called for each entry with its header and its content.
pub type Visit<'a> = &'a mut dyn FnMut(&Header, &mut dyn Read) -> io::Result<ControlFlow<()>>;

/// How a reader hands a regular file's payload to the extraction engine.
pub enum EntryData<'a> {
    /// Bytes streamed from a codec or libarchive.
    Stream(&'a mut dyn Read),
    /// A regular file already extracted on disk in a private temporary folder
    /// (for example by 7-Zip or unrar). The engine can move it into place on
    /// the same filesystem without copying its bytes a second time, and falls
    /// back to reading it otherwise.
    Staged(&'a Path),
}

/// Called for each entry when a reader may supply already-staged files.
pub type VisitStaged<'a> = &'a mut dyn FnMut(&Header, EntryData<'_>) -> io::Result<ControlFlow<()>>;

/// Reads archives of [`Format::Foreign`], the formats Rustphin does not
/// read itself (D-036). The application hands one to the engine beside its
/// `Fs` and `Trash`, so the core keeps no C dependency of its own.
pub trait ForeignReader: Send + Sync {
    /// Whether it reads any format at all. When not, a file Rustphin does
    /// not recognise is not an archive.
    fn reads_any(&self) -> bool {
        true
    }

    /// Reads the archive `source`, found at `path`, calling `visit` for
    /// each entry in order until it breaks. `source` was opened through the
    /// engine's `Fs` and is at its start; `path` names a lone compressed
    /// file's entry and is there for a tool that opens the archive itself.
    /// Declares no totals.
    fn read_entries(
        &self,
        path: &Path,
        source: Box<dyn ReadSeek>,
        password: Option<&str>,
        visit: Visit<'_>,
    ) -> Result<(), ReadError>;

    /// Like [`Self::read_entries`], but tells the reader which destination
    /// directory (`staging_parent`) the extraction is staging into so an
    /// external tool can stage on the same filesystem and hand regular files
    /// over as [`EntryData::Staged`] for zero-copy moves.
    fn read_entries_staged(
        &self,
        path: &Path,
        source: Box<dyn ReadSeek>,
        password: Option<&str>,
        _staging_parent: &Path,
        visit: VisitStaged<'_>,
    ) -> Result<(), ReadError> {
        self.read_entries(path, source, password, &mut |header, content| {
            visit(header, EntryData::Stream(content))
        })
    }
}

/// No reader of other formats: Rustphin reads only its own.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoForeignReader;

impl ForeignReader for NoForeignReader {
    fn reads_any(&self) -> bool {
        false
    }

    fn read_entries(
        &self,
        _: &Path,
        _: Box<dyn ReadSeek>,
        _: Option<&str>,
        _: Visit<'_>,
    ) -> Result<(), ReadError> {
        Err(ReadError::Damaged(
            "no reader for this format is available".to_owned(),
        ))
    }
}

/// Reads the archive `source` of `format`, found at `path`, calling
/// `visit` for each entry in order until it breaks. [`Format::Foreign`]
/// goes to `foreign`.
pub fn read_entries(
    format: Format,
    path: &Path,
    source: Box<dyn ReadSeek>,
    password: Option<&str>,
    foreign: &dyn ForeignReader,
    totals: Totals<'_>,
    visit: Visit<'_>,
) -> Result<(), ReadError> {
    read_entries_staged(
        format,
        path,
        source,
        password,
        foreign,
        None,
        totals,
        &mut |header, data| match data {
            EntryData::Stream(content) => visit(header, content),
            EntryData::Staged(staged) => {
                let mut file = std::fs::File::open(staged)?;
                visit(header, &mut file)
            }
        },
    )
}

/// Like [`read_entries`], but passes `staging_parent` to [`ForeignReader`] so
/// external archive tools can stage on the destination filesystem and deliver
/// regular files via [`EntryData::Staged`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn read_entries_staged(
    format: Format,
    path: &Path,
    source: Box<dyn ReadSeek>,
    password: Option<&str>,
    foreign: &dyn ForeignReader,
    staging_parent: Option<&Path>,
    totals: Totals<'_>,
    visit: VisitStaged<'_>,
) -> Result<(), ReadError> {
    if format == Format::Foreign {
        return match staging_parent {
            Some(parent) => foreign.read_entries_staged(path, source, password, parent, visit),
            None => foreign.read_entries(path, source, password, &mut |header, content| {
                visit(header, EntryData::Stream(content))
            }),
        };
    }
    let mut stream_visit =
        |header: &Header, content: &mut dyn Read| -> io::Result<ControlFlow<()>> {
            visit(header, EntryData::Stream(content))
        };
    match format {
        Format::Foreign => unreachable!(),
        Format::Zip => read_zip(
            SeekBufReader::with_capacity(IO_BUFFER, source),
            password,
            &TimeZone::system(),
            totals,
            &mut stream_visit,
        ),
        Format::SevenZ => read_seven_z(
            SeekBufReader::with_capacity(IO_BUFFER, source),
            password,
            totals,
            &mut stream_visit,
        ),
        Format::Tar => read_tar(
            BufReader::with_capacity(IO_BUFFER, source),
            &mut stream_visit,
        ),
        Format::TarGz => read_tar(
            flate2::bufread::MultiGzDecoder::new(BufReader::with_capacity(IO_BUFFER, source)),
            &mut stream_visit,
        ),
        Format::TarBz2 => read_tar(
            bzip2::bufread::MultiBzDecoder::new(BufReader::with_capacity(IO_BUFFER, source)),
            &mut stream_visit,
        ),
        Format::TarXz => {
            let threads = archive_threads();
            if threads > 1 {
                let buffered = SeekBufReader::with_capacity(IO_BUFFER, source);
                match lzma_rust2::XzReaderMt::new(buffered, true, threads) {
                    Ok(reader) => read_tar(reader, &mut stream_visit),
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
                        ) =>
                    {
                        Err(ReadError::Damaged(error.to_string()))
                    }
                    Err(error) => Err(ReadError::Io(error)),
                }
            } else {
                read_tar(
                    lzma_rust2::XzReader::new(BufReader::with_capacity(IO_BUFFER, source), true),
                    &mut stream_visit,
                )
            }
        }
        Format::TarZst => read_tar(
            zstd::stream::read::Decoder::with_buffer(BufReader::with_capacity(IO_BUFFER, source))
                .map_err(ReadError::Io)?,
            &mut stream_visit,
        ),
    }
}

/// Central-directory metadata of one ZIP entry, read without disk seeks.
pub(crate) struct ZipEntryMeta {
    pub name: Vec<u8>,
    pub size: u64,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub is_special: bool,
    pub encrypted: bool,
    pub mode: Option<u32>,
    pub modified: Option<i64>,
}

/// Maximum ZIP file size read once into shared memory so parallel extraction
/// workers clone the parsed central directory without re-opening or re-parsing.
const ZIP_SHARED_MEMORY_MAX: u64 = 2 * 1024 * 1024;

enum ZipArchiveSource {
    Memory(zip::ZipArchive<Cursor<Arc<[u8]>>>),
    Stream(zip::ZipArchive<SeekBufReader<Box<dyn ReadSeek>>>),
}

/// A buffered ZIP archive handle for parallel extraction workers.
pub(crate) struct ZipWorker {
    archive: ZipArchiveSource,
    zone: TimeZone,
}

impl ZipWorker {
    pub(crate) fn open(mut source: Box<dyn ReadSeek>) -> Result<Self, ReadError> {
        let len = source.seek(io::SeekFrom::End(0)).ok();
        let _ = source.seek(io::SeekFrom::Start(0));
        let archive = if let Some(len) = len
            && len <= ZIP_SHARED_MEMORY_MAX
        {
            let mut data = Vec::with_capacity(len as usize);
            source.read_to_end(&mut data)?;
            let shared: Arc<[u8]> = data.into();
            ZipArchiveSource::Memory(
                zip::ZipArchive::new(Cursor::new(shared))
                    .map_err(|error| ReadError::Damaged(error.to_string()))?,
            )
        } else {
            ZipArchiveSource::Stream(
                zip::ZipArchive::new(SeekBufReader::with_capacity(IO_BUFFER, source))
                    .map_err(|error| ReadError::Damaged(error.to_string()))?,
            )
        };
        Ok(Self {
            archive,
            zone: TimeZone::system(),
        })
    }

    /// Cheaply clones an in-memory worker (sharing the parsed Central Directory
    /// and bytes with zero re-parsing); returns `None` for streaming archives.
    pub(crate) fn try_clone(&self) -> Option<Self> {
        match &self.archive {
            ZipArchiveSource::Memory(archive) => Some(Self {
                archive: ZipArchiveSource::Memory(archive.clone()),
                zone: self.zone.clone(),
            }),
            ZipArchiveSource::Stream(_) => None,
        }
    }

    pub(crate) fn len(&self) -> usize {
        match &self.archive {
            ZipArchiveSource::Memory(a) => a.len(),
            ZipArchiveSource::Stream(a) => a.len(),
        }
    }

    pub(crate) fn has_duplicate_names(&self) -> bool {
        match &self.archive {
            ZipArchiveSource::Memory(a) => a.has_duplicate_names(),
            ZipArchiveSource::Stream(a) => a.has_duplicate_names(),
        }
    }

    pub(crate) fn entry_meta(&self, index: usize) -> Result<ZipEntryMeta, ReadError> {
        let entry = match &self.archive {
            ZipArchiveSource::Memory(a) => a.by_index_data(index),
            ZipArchiveSource::Stream(a) => a.by_index_data(index),
        }
        .map_err(|error| ReadError::Damaged(error.to_string()))?;
        let mode = entry.unix_mode();
        let is_dir = entry.is_dir();
        let is_symlink = !is_dir && entry.is_symlink();
        let is_special = !is_dir
            && !is_symlink
            && mode.is_some_and(|m| m & 0o170_000 != 0 && m & 0o170_000 != 0o100_000);
        let modified = entry
            .last_modified()
            .and_then(|time| zip_time(time, &self.zone));
        Ok(ZipEntryMeta {
            name: entry.name_raw().to_vec(),
            size: entry.size(),
            is_dir,
            is_symlink,
            is_special,
            encrypted: entry.encrypted(),
            mode: mode.map(|m| m & 0o7777),
            modified,
        })
    }

    pub(crate) fn read_dir_modified(&mut self, index: usize) -> Result<Option<i64>, ReadError> {
        match &mut self.archive {
            ZipArchiveSource::Memory(a) => {
                let file = a
                    .by_index(index)
                    .map_err(|error| ReadError::Damaged(error.to_string()))?;
                Ok(modified_of(&file, &self.zone))
            }
            ZipArchiveSource::Stream(a) => {
                let file = a
                    .by_index(index)
                    .map_err(|error| ReadError::Damaged(error.to_string()))?;
                Ok(modified_of(&file, &self.zone))
            }
        }
    }

    pub(crate) fn read_symlink_target(&mut self, index: usize) -> Result<Vec<u8>, ReadError> {
        let mut target = Vec::new();
        match &mut self.archive {
            ZipArchiveSource::Memory(a) => {
                let mut file = a
                    .by_index(index)
                    .map_err(|error| ReadError::Damaged(error.to_string()))?;
                (&mut file).take(4096).read_to_end(&mut target)?;
            }
            ZipArchiveSource::Stream(a) => {
                let mut file = a
                    .by_index(index)
                    .map_err(|error| ReadError::Damaged(error.to_string()))?;
                (&mut file).take(4096).read_to_end(&mut target)?;
            }
        }
        Ok(target)
    }

    pub(crate) fn read_file_entry(
        &mut self,
        index: usize,
        f: impl FnOnce(Option<i64>, &mut dyn Read) -> io::Result<()>,
    ) -> Result<(), ReadError> {
        match &mut self.archive {
            ZipArchiveSource::Memory(a) => {
                let mut file = a
                    .by_index(index)
                    .map_err(|error| ReadError::Damaged(error.to_string()))?;
                let modified = modified_of(&file, &self.zone);
                f(modified, &mut file)?;
            }
            ZipArchiveSource::Stream(a) => {
                let mut file = a
                    .by_index(index)
                    .map_err(|error| ReadError::Damaged(error.to_string()))?;
                let modified = modified_of(&file, &self.zone);
                f(modified, &mut file)?;
            }
        }
        Ok(())
    }
}

fn read_zip<R: Read + Seek>(
    source: R,
    password: Option<&str>,
    zone: &TimeZone,
    totals: Totals<'_>,
    visit: Visit<'_>,
) -> Result<(), ReadError> {
    let damaged = |error: zip::result::ZipError| ReadError::Damaged(error.to_string());
    let mut archive = zip::ZipArchive::new(source).map_err(damaged)?;
    // Sum uncompressed sizes straight from the in-memory Central Directory
    // without seeking to every local file header on disk.
    let mut bytes: u64 = 0;
    for index in 0..archive.len() {
        if let Ok(entry) = archive.by_index_data(index) {
            bytes = bytes.saturating_add(entry.size());
        }
    }
    if totals(archive.len() as u64, bytes).is_break() {
        return Ok(());
    }
    for index in 0..archive.len() {
        let opened = match password {
            Some(password) => archive.by_index_decrypt(index, password.as_bytes()),
            None => archive.by_index(index),
        };
        let mut file = match opened {
            Ok(file) => file,
            Err(zip::result::ZipError::UnsupportedArchive(reason))
                if reason == zip::result::ZipError::PASSWORD_REQUIRED =>
            {
                return Err(ReadError::NeedsPassword);
            }
            Err(zip::result::ZipError::InvalidPassword) => return Err(ReadError::WrongPassword),
            Err(error) => return Err(damaged(error)),
        };
        let mode = file.unix_mode();
        let kind = if file.is_dir() {
            Kind::Directory
        } else if file.is_symlink() {
            let mut target = Vec::new();
            (&mut file).take(4096).read_to_end(&mut target)?;
            Kind::Link(target)
        } else if mode.is_some_and(|mode| mode & 0o170_000 != 0 && mode & 0o170_000 != 0o100_000) {
            Kind::Special
        } else {
            Kind::File
        };
        let header = Header {
            name: file.name_raw().to_vec(),
            kind,
            mode: mode.map(|mode| mode & 0o7777),
            modified: modified_of(&file, zone),
            size: file.size(),
        };
        if visit(&header, &mut file)?.is_break() {
            break;
        }
    }
    Ok(())
}

/// When a ZIP entry was last changed, in seconds since 1970: its extended
/// stamp, which is exact, or else its plain time read as local time.
fn modified_of<R: Read>(file: &zip::read::ZipFile<'_, R>, zone: &TimeZone) -> Option<i64> {
    file.extra_data_fields()
        .find_map(|field| match field {
            zip::extra_fields::ExtraField::ExtendedTimestamp(stamp) => stamp.mod_time(),
            _ => None,
        })
        .map(i64::from)
        .or_else(|| file.last_modified().and_then(|time| zip_time(time, zone)))
}

/// A ZIP time, which has no zone, as seconds since 1970 when read in `zone`.
fn zip_time(time: zip::DateTime, zone: &TimeZone) -> Option<i64> {
    let civil = jiff::civil::DateTime::new(
        i16::try_from(time.year()).ok()?,
        i8::try_from(time.month()).ok()?,
        i8::try_from(time.day()).ok()?,
        i8::try_from(time.hour()).ok()?,
        i8::try_from(time.minute()).ok()?,
        i8::try_from(time.second()).ok()?,
        0,
    )
    .ok()?;
    zone.to_ambiguous_timestamp(civil)
        .compatible()
        .ok()
        .map(jiff::Timestamp::as_second)
}

/// The ZIP time of `modified` (seconds since 1970) in `zone`, kept within
/// the years a ZIP time can hold.
fn dos_time(modified: i64, zone: &TimeZone) -> zip::DateTime {
    let Ok(stamp) = jiff::Timestamp::from_second(modified) else {
        return zip::DateTime::default();
    };
    let civil = zone.to_datetime(stamp);
    zip::DateTime::from_date_and_time(
        u16::try_from(civil.year().clamp(1980, 2107)).unwrap_or(1980),
        civil.month().unsigned_abs(),
        civil.day().unsigned_abs(),
        civil.hour().unsigned_abs(),
        civil.minute().unsigned_abs(),
        civil.second().unsigned_abs(),
    )
    .unwrap_or_default()
}

fn read_tar(reader: impl Read, visit: Visit<'_>) -> Result<(), ReadError> {
    let damaged = |error: io::Error| ReadError::Damaged(error.to_string());
    let mut archive = tar::Archive::new(reader);
    for entry in archive.entries().map_err(damaged)? {
        let mut entry = entry.map_err(damaged)?;
        let header = entry.header();
        let kind = match header.entry_type() {
            tar::EntryType::Regular | tar::EntryType::Continuous => Kind::File,
            tar::EntryType::Directory => Kind::Directory,
            tar::EntryType::Symlink => match entry.link_name_bytes() {
                Some(target) => Kind::Link(target.into_owned()),
                None => Kind::Special,
            },
            // Long names and extended headers are read by the tar crate
            // itself; anything else is not made.
            _ => Kind::Special,
        };
        let header = Header {
            name: entry.path_bytes().into_owned(),
            kind,
            mode: header.mode().ok().map(|mode| mode & 0o7777),
            modified: header
                .mtime()
                .ok()
                .and_then(|time| i64::try_from(time).ok()),
            size: header.size().unwrap_or(0),
        };
        if visit(&header, &mut entry)?.is_break() {
            break;
        }
    }
    Ok(())
}

fn read_seven_z<R: Read + Seek>(
    source: R,
    password: Option<&str>,
    totals: Totals<'_>,
    visit: Visit<'_>,
) -> Result<(), ReadError> {
    use sevenz_rust2::{ArchiveReader, Error, Password};
    let map = |error: Error| match error {
        Error::PasswordRequired => ReadError::NeedsPassword,
        Error::MaybeBadPassword(_) => ReadError::WrongPassword,
        other => ReadError::Damaged(other.to_string()),
    };
    let password = password.map_or_else(Password::empty, Password::from);
    let mut archive = ArchiveReader::new(source, password).map_err(map)?;
    let entries = &archive.archive().files;
    let bytes = entries.iter().map(|entry| entry.size).sum();
    if totals(entries.len() as u64, bytes).is_break() {
        return Ok(());
    }
    let mut failure: Option<io::Error> = None;
    archive
        .for_each_entries(|entry, content| {
            if entry.is_anti_item {
                return Ok(true);
            }
            let unix = (entry.has_windows_attributes && entry.windows_attributes & 0x8000 != 0)
                .then_some(entry.windows_attributes >> 16);
            let kind = if entry.is_directory {
                Kind::Directory
            } else if unix.is_some_and(|mode| mode & 0o170_000 == 0o120_000) {
                let mut target = Vec::new();
                content.take(4096).read_to_end(&mut target)?;
                Kind::Link(target)
            } else if unix
                .is_some_and(|mode| mode & 0o170_000 != 0 && mode & 0o170_000 != 0o100_000)
            {
                Kind::Special
            } else {
                Kind::File
            };
            let modified = entry.has_last_modified_date.then(|| {
                let time: std::time::SystemTime = entry.last_modified_date.into();
                time.duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |since| since.as_secs() as i64)
            });
            let header = Header {
                name: entry.name.as_bytes().to_vec(),
                kind,
                mode: unix.map(|mode| mode & 0o7777),
                modified,
                size: entry.size,
            };
            match visit(&header, content) {
                Ok(ControlFlow::Continue(())) => Ok(true),
                Ok(ControlFlow::Break(())) => Ok(false),
                Err(error) => {
                    failure = Some(error);
                    Ok(false)
                }
            }
        })
        .map_err(map)?;
    match failure {
        Some(error) => Err(ReadError::Io(error)),
        None => Ok(()),
    }
}

/// One entry to put in a new archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// Where it is on disk.
    pub path: PathBuf,
    /// Its name in the archive, `/`-separated bytes.
    pub name: Vec<u8>,
    /// What it is.
    pub kind: Kind,
    /// Its permission bits.
    pub mode: u32,
    /// When it was last changed, in seconds since 1970.
    pub modified: i64,
    /// Its size in bytes.
    pub size: u64,
}

/// Opens an entry's content for writing it into the archive.
pub type Open<'a> = &'a dyn Fn(&Path) -> io::Result<Box<dyn Read>>;

/// Progress in bytes; breaking stops the writing.
pub type Written<'a> = &'a mut dyn FnMut(u64) -> ControlFlow<()>;

/// The error an archive operation fails with when it was asked to stop.
/// (Not [`io::ErrorKind::Interrupted`]: copying loops retry that.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("stopped")]
pub struct Stopped;

/// Whether `error` is a [`Stopped`].
pub fn is_stopped(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|inner| inner.is::<Stopped>())
}

/// Writes `entries` as a `format` archive at `level` into `out`. Entries
/// whose names a format cannot hold (not UTF-8 in ZIP and 7Z, links in 7Z)
/// are passed to `left_out` with a reason instead. Returns after the
/// archive is complete; stopping through `written` fails with [`Stopped`].
pub fn write_archive<W: Write + Seek>(
    format: Format,
    level: Level,
    out: &mut W,
    entries: &[Source],
    open: Open<'_>,
    written: Written<'_>,
    left_out: &mut dyn FnMut(&Source, &'static str),
) -> io::Result<()> {
    match format {
        Format::Zip => write_zip(
            level,
            out,
            entries,
            &TimeZone::system(),
            open,
            written,
            left_out,
        ),
        Format::SevenZ => write_seven_z(level, out, entries, open, written, left_out),
        Format::Tar => write_tar(out, entries, open, written).map(drop),
        Format::TarGz => {
            let total_bytes: u64 = entries.iter().map(|entry| entry.size).sum();
            let threads = archive_threads() as usize;
            let gz_level = flate2::Compression::new(gzip_level(level));
            if threads > 1 && (total_bytes >= PARALLEL_ARCHIVE_MIN_BYTES || entries.len() >= 128) {
                let block_size = if total_bytes < 8 * 1024 * 1024 {
                    256 * 1024
                } else {
                    512 * 1024
                };
                let writer = ParallelGzWriter::new(out, gz_level, block_size, threads * 2);
                write_tar(writer, entries, open, written)?.finish()
            } else {
                let encoder = flate2::write::GzEncoder::new(out, gz_level);
                write_tar(encoder, entries, open, written)?
                    .finish()
                    .map(drop)
            }
        }
        Format::TarXz => {
            let mut options = lzma_rust2::XzOptions::with_preset(xz_preset(level));
            let total_bytes: u64 = entries.iter().map(|entry| entry.size).sum();
            let threads = archive_threads();
            if threads > 1 && total_bytes >= MT_ENCODE_THRESHOLD {
                let block_size =
                    (total_bytes / u64::from(threads)).clamp(512 * 1024, MT_BLOCK_SIZE);
                options.set_block_size(std::num::NonZeroU64::new(block_size));
                let encoder = lzma_rust2::XzWriterMt::new(out, options, threads)?;
                let buffered = BufWriter::with_capacity(IO_BUFFER, encoder);
                write_tar(buffered, entries, open, written)?
                    .into_inner()
                    .map_err(|err| err.into_error())?
                    .finish()
                    .map(drop)
            } else {
                let encoder = lzma_rust2::XzWriter::new(out, options)?;
                let buffered = BufWriter::with_capacity(IO_BUFFER, encoder);
                write_tar(buffered, entries, open, written)?
                    .into_inner()
                    .map_err(|err| err.into_error())?
                    .finish()
                    .map(drop)
            }
        }
        Format::TarZst => {
            let mut encoder = zstd::stream::write::Encoder::new(out, zstd_level(level))?;
            let total_bytes: u64 = entries.iter().map(|entry| entry.size).sum();
            let threads = archive_threads();
            if threads > 1 && total_bytes >= MT_ENCODE_THRESHOLD {
                let _ = encoder.multithread(threads);
            }
            let buffered = BufWriter::with_capacity(IO_BUFFER, encoder);
            write_tar(buffered, entries, open, written)?
                .into_inner()
                .map_err(|err| err.into_error())?
                .finish()
                .map(drop)
        }
        Format::TarBz2 => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Rustphin does not make .tar.bz2 archives",
        )),
        Format::Foreign => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Rustphin makes only ZIP, TAR and 7Z archives",
        )),
    }
}

fn gzip_level(level: Level) -> u32 {
    match level {
        Level::Fast => 1,
        Level::Normal => 6,
        Level::Smallest => 9,
    }
}

fn xz_preset(level: Level) -> u32 {
    match level {
        Level::Fast => 1,
        Level::Normal => 6,
        Level::Smallest => 9,
    }
}

fn zstd_level(level: Level) -> i32 {
    match level {
        Level::Fast => 1,
        Level::Normal => 3,
        Level::Smallest => 19,
    }
}

/// A reader that reports its bytes and can be stopped.
struct Counted<'a, R> {
    inner: R,
    written: Written<'a>,
}

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buffer)?;
        if (self.written)(read as u64).is_break() {
            return Err(io::Error::other(Stopped));
        }
        Ok(read)
    }
}

fn write_tar<W: Write>(
    out: W,
    entries: &[Source],
    open: Open<'_>,
    written: Written<'_>,
) -> io::Result<W> {
    let mut builder = tar::Builder::new(out);
    builder.follow_symlinks(false);
    for entry in entries {
        let name = Path::new(OsStr::from_bytes(&entry.name));
        let mut header = tar::Header::new_gnu();
        header.set_mode(entry.mode & 0o7777);
        header.set_mtime(u64::try_from(entry.modified).unwrap_or(0));
        match &entry.kind {
            Kind::Directory => {
                header.set_entry_type(tar::EntryType::Directory);
                header.set_size(0);
                builder.append_data(&mut header, name, io::empty())?;
            }
            Kind::Link(target) => {
                header.set_entry_type(tar::EntryType::Symlink);
                header.set_size(0);
                builder.append_link(&mut header, name, Path::new(OsStr::from_bytes(target)))?;
            }
            Kind::File => {
                header.set_entry_type(tar::EntryType::Regular);
                header.set_size(entry.size);
                let content = open(&entry.path)?;
                // The size is fixed in the header: a file that changed
                // size while read would make a broken archive.
                let mut content = Counted {
                    inner: content.take(entry.size),
                    written: &mut *written,
                };
                builder.append_data(&mut header, name, &mut content)?;
            }
            Kind::Special => {}
        }
    }
    builder.into_inner()
}

fn zip_options(
    level: Level,
    entry: &Source,
    zone: &TimeZone,
) -> zip::write::FullFileOptions<'static, 'static> {
    let time = dos_time(entry.modified, zone);
    let compression = match level {
        Level::Fast => 1,
        Level::Normal => 6,
        Level::Smallest => 9,
    };
    let mut options = zip::write::FullFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(compression))
        .unix_permissions(entry.mode & 0o7777)
        .last_modified_time(time)
        .large_file(entry.size >= u64::from(u32::MAX));
    // The extended stamp (Info-ZIP "UT": a flag byte saying only the
    // modification time follows, then that time) says exactly when, as Ark,
    // unzip and 7-Zip read it. Times it cannot hold are left to the plain one.
    if let Ok(seconds) = u32::try_from(entry.modified) {
        let mut stamp = vec![1_u8];
        stamp.extend_from_slice(&seconds.to_le_bytes());
        // The field is well formed, so this cannot be refused; were it, the
        // plain time alone still says when.
        let _ = options.add_extra_field(EXTENDED_TIMESTAMP, stamp, false);
    }
    options
}

/// Compresses a byte stream into concatenated RFC 1952 gzip members in parallel
/// waves on rayon, bounding peak memory to `max_wave * block_size`.
struct ParallelGzWriter<W: Write> {
    out: W,
    level: flate2::Compression,
    block_size: usize,
    max_wave: usize,
    current: Vec<u8>,
    pending: Vec<Vec<u8>>,
    wrote_any: bool,
}

impl<W: Write> ParallelGzWriter<W> {
    fn new(out: W, level: flate2::Compression, block_size: usize, max_wave: usize) -> Self {
        Self {
            out,
            level,
            block_size,
            max_wave: max_wave.max(2),
            current: Vec::with_capacity(block_size),
            pending: Vec::with_capacity(max_wave.max(2)),
            wrote_any: false,
        }
    }

    fn flush_wave(&mut self) -> io::Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let level = self.level;
        let compressed: io::Result<Vec<Vec<u8>>> = self
            .pending
            .par_iter()
            .map(|block| {
                let mut enc =
                    flate2::write::GzEncoder::new(Vec::with_capacity(block.len() / 2 + 64), level);
                enc.write_all(block)?;
                enc.finish()
            })
            .collect();
        for member in compressed? {
            self.out.write_all(&member)?;
            self.wrote_any = true;
        }
        self.pending.clear();
        Ok(())
    }

    fn finish(mut self) -> io::Result<()> {
        if !self.current.is_empty() {
            let tail = std::mem::take(&mut self.current);
            self.pending.push(tail);
        }
        self.flush_wave()?;
        if !self.wrote_any {
            // Emit a valid empty gzip member if zero bytes were written.
            let enc = flate2::write::GzEncoder::new(&mut self.out, self.level);
            enc.finish()?;
        }
        self.out.flush()
    }
}

impl<W: Write> Write for ParallelGzWriter<W> {
    fn write(&mut self, mut buf: &[u8]) -> io::Result<usize> {
        let total = buf.len();
        while !buf.is_empty() {
            let room = self.block_size - self.current.len();
            let take = buf.len().min(room);
            self.current.extend_from_slice(&buf[..take]);
            buf = &buf[take..];
            if self.current.len() == self.block_size {
                let full =
                    std::mem::replace(&mut self.current, Vec::with_capacity(self.block_size));
                self.pending.push(full);
                if self.pending.len() >= self.max_wave {
                    self.flush_wave()?;
                }
            }
        }
        Ok(total)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// The Info-ZIP extended timestamp field's id.
const EXTENDED_TIMESTAMP: u16 = 0x5455;

enum ZipItem<'a> {
    Directory(&'a str, &'a Source),
    Symlink(&'a str, &'a str, &'a Source),
    File(&'a str, &'a Source, Vec<u8>),
}

fn write_zip<W: Write + Seek>(
    level: Level,
    out: &mut W,
    entries: &[Source],
    zone: &TimeZone,
    open: Open<'_>,
    written: Written<'_>,
    left_out: &mut dyn FnMut(&Source, &'static str),
) -> io::Result<()> {
    let zip_error = |error: zip::result::ZipError| match error {
        zip::result::ZipError::Io(error) => error,
        other => io::Error::other(other.to_string()),
    };
    let total_bytes: u64 = entries
        .iter()
        .filter(|e| e.kind == Kind::File)
        .map(|e| e.size)
        .sum();
    let threads = archive_threads() as usize;
    let can_parallel =
        threads > 1 && entries.len() >= 2 && total_bytes >= PARALLEL_ARCHIVE_MIN_BYTES && {
            // `ZipWriter::merge_archive` rejects duplicate entry names.
            let mut seen: HashSet<&[u8]> = HashSet::with_capacity(entries.len());
            entries.iter().all(|e| seen.insert(e.name.as_slice()))
        };

    let mut archive = zip::ZipWriter::new(out);
    let mut buffer = vec![0u8; COPY_BUFFER];

    if !can_parallel {
        for entry in entries {
            let Ok(name) = std::str::from_utf8(&entry.name) else {
                left_out(entry, "ZIP archives need names that are valid text");
                continue;
            };
            let options = zip_options(level, entry, zone);
            match &entry.kind {
                Kind::Directory => archive
                    .add_directory(format!("{name}/"), options)
                    .map_err(zip_error)?,
                Kind::Link(target) => {
                    let Ok(target) = std::str::from_utf8(target) else {
                        left_out(entry, "ZIP archives need link targets that are valid text");
                        continue;
                    };
                    archive
                        .add_symlink(name, target, options)
                        .map_err(zip_error)?;
                }
                Kind::File => {
                    archive.start_file(name, options).map_err(zip_error)?;
                    let content = open(&entry.path)?;
                    let mut content = Counted {
                        inner: content.take(entry.size),
                        written: &mut *written,
                    };
                    copy_buffered(&mut content, &mut archive, &mut buffer)?;
                }
                Kind::Special => {}
            }
        }
        archive.finish().map_err(zip_error)?;
        return Ok(());
    }

    // Parallel ZIP compression: read files on the main thread in bounded waves,
    // deflate disjoint batches concurrently on rayon into in-memory ZIP parts,
    // and merge the pre-deflated streams in exact input order via `merge_archive`.
    let batch_target_bytes =
        (total_bytes / (threads as u64 * 2)).clamp(128 * 1024, 2 * 1024 * 1024);
    let batch_target_items = (entries.len() / (threads * 2)).clamp(1, 256);
    let mut wave: Vec<Vec<ZipItem<'_>>> = Vec::new();
    let mut current_batch: Vec<ZipItem<'_>> = Vec::new();
    let mut current_batch_bytes = 0u64;
    let mut wave_bytes = 0u64;

    let flush_wave = |archive: &mut zip::ZipWriter<&mut W>,
                      wave: &mut Vec<Vec<ZipItem<'_>>>|
     -> io::Result<()> {
        if wave.is_empty() {
            return Ok(());
        }
        let parts: io::Result<Vec<Vec<u8>>> = wave
            .par_iter()
            .map(|batch| {
                let mut part = zip::ZipWriter::new(Cursor::new(Vec::new()));
                for item in batch {
                    match item {
                        ZipItem::Directory(name, entry) => {
                            let options = zip_options(level, entry, zone);
                            part.add_directory(format!("{name}/"), options)
                                .map_err(zip_error)?;
                        }
                        ZipItem::Symlink(name, target, entry) => {
                            let options = zip_options(level, entry, zone);
                            part.add_symlink(*name, *target, options)
                                .map_err(zip_error)?;
                        }
                        ZipItem::File(name, entry, data) => {
                            let options = zip_options(level, entry, zone);
                            part.start_file(*name, options).map_err(zip_error)?;
                            part.write_all(data)?;
                        }
                    }
                }
                let cursor = part.finish().map_err(zip_error)?;
                Ok(cursor.into_inner())
            })
            .collect();
        for buf in parts? {
            let reader = zip::ZipArchive::new(Cursor::new(buf)).map_err(zip_error)?;
            archive.merge_archive(reader).map_err(zip_error)?;
        }
        wave.clear();
        Ok(())
    };

    for entry in entries {
        let Ok(name) = std::str::from_utf8(&entry.name) else {
            left_out(entry, "ZIP archives need names that are valid text");
            continue;
        };
        match &entry.kind {
            Kind::Directory => {
                current_batch.push(ZipItem::Directory(name, entry));
            }
            Kind::Link(target) => {
                let Ok(target) = std::str::from_utf8(target) else {
                    left_out(entry, "ZIP archives need link targets that are valid text");
                    continue;
                };
                current_batch.push(ZipItem::Symlink(name, target, entry));
            }
            Kind::File if entry.size > PARALLEL_SINGLE_FILE_MAX => {
                // Flush pending parallel batches before streaming a very large file
                // directly so entry order is preserved and RAM stays bounded.
                if !current_batch.is_empty() {
                    wave.push(std::mem::take(&mut current_batch));
                    current_batch_bytes = 0;
                }
                flush_wave(&mut archive, &mut wave)?;
                wave_bytes = 0;
                let options = zip_options(level, entry, zone);
                archive.start_file(name, options).map_err(zip_error)?;
                let content = open(&entry.path)?;
                let mut content = Counted {
                    inner: content.take(entry.size),
                    written: &mut *written,
                };
                copy_buffered(&mut content, &mut archive, &mut buffer)?;
            }
            Kind::File => {
                let content = open(&entry.path)?;
                let mut content = Counted {
                    inner: content.take(entry.size),
                    written: &mut *written,
                };
                let mut data = Vec::with_capacity(entry.size as usize);
                copy_buffered(&mut content, &mut data, &mut buffer)?;
                let len = data.len() as u64;
                current_batch_bytes += len;
                wave_bytes += len;
                current_batch.push(ZipItem::File(name, entry, data));
            }
            Kind::Special => {}
        }
        if !current_batch.is_empty()
            && (current_batch_bytes >= batch_target_bytes
                || current_batch.len() >= batch_target_items)
        {
            wave.push(std::mem::take(&mut current_batch));
            current_batch_bytes = 0;
            if wave_bytes >= PARALLEL_WAVE_MAX_BYTES || wave.len() >= threads * 2 {
                flush_wave(&mut archive, &mut wave)?;
                wave_bytes = 0;
            }
        }
    }
    if !current_batch.is_empty() {
        wave.push(current_batch);
    }
    flush_wave(&mut archive, &mut wave)?;
    archive.finish().map_err(zip_error)?;
    Ok(())
}

/// Copies `reader` into `writer` using a caller-owned buffer instead of
/// `std::io::copy`'s fixed 8 KiB stack buffer.
fn copy_buffered(
    reader: &mut impl Read,
    writer: &mut impl Write,
    buffer: &mut [u8],
) -> io::Result<()> {
    loop {
        let read = match reader.read(buffer) {
            Ok(0) => return Ok(()),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        writer.write_all(&buffer[..read])?;
    }
}

fn seven_z_entry(name: &str, entry: &Source) -> io::Result<sevenz_rust2::ArchiveEntry> {
    let mut item = match &entry.kind {
        Kind::Directory => sevenz_rust2::ArchiveEntry::new_directory(name),
        Kind::File => sevenz_rust2::ArchiveEntry::new_file(name),
        Kind::Link(_) | Kind::Special => unreachable!(),
    };
    item.has_windows_attributes = true;
    let type_bits = if entry.kind == Kind::Directory {
        0o040_000
    } else {
        0o100_000
    };
    item.windows_attributes = 0x8000 | ((type_bits | (entry.mode & 0o7777)) << 16);
    if entry.kind == Kind::Directory {
        item.windows_attributes |= 0x10;
    }
    item.has_last_modified_date = true;
    let modified = std::time::UNIX_EPOCH
        + std::time::Duration::from_secs(u64::try_from(entry.modified).unwrap_or(0));
    item.last_modified_date = modified
        .try_into()
        .map_err(|_| io::Error::other("a modification time 7Z cannot hold"))?;
    Ok(item)
}

fn write_seven_z<W: Write + Seek>(
    level: Level,
    out: &mut W,
    entries: &[Source],
    open: Open<'_>,
    written: Written<'_>,
    left_out: &mut dyn FnMut(&Source, &'static str),
) -> io::Result<()> {
    use sevenz_rust2::{
        ArchiveEntry, ArchiveWriter, SourceReader, encoder_options::Lzma2Options, prepare_block,
    };
    let preset = xz_preset(level);
    let total_bytes: u64 = entries
        .iter()
        .filter(|e| e.kind == Kind::File)
        .map(|entry| entry.size)
        .sum();
    let threads = archive_threads();
    let mut archive =
        ArchiveWriter::new(out).map_err(|error| io::Error::other(error.to_string()))?;
    let lzma2_direct = if threads > 1 && total_bytes >= MT_ENCODE_THRESHOLD {
        let block_size = (total_bytes / u64::from(threads)).clamp(512 * 1024, MT_BLOCK_SIZE);
        Lzma2Options::from_level_mt(preset, threads, block_size)
    } else {
        Lzma2Options::from_level(preset)
    };
    archive.set_content_methods(vec![lzma2_direct.into()]);

    let single_methods = Arc::new(vec![Lzma2Options::from_level(preset).into()]);
    let file_count = entries.iter().filter(|e| e.kind == Kind::File).count();
    let use_solid_blocks = file_count >= 2 && total_bytes >= 32 * 1024;
    if !use_solid_blocks {
        for entry in entries {
            let Ok(name) = std::str::from_utf8(&entry.name) else {
                left_out(entry, "7Z archives need names that are valid text");
                continue;
            };
            match &entry.kind {
                Kind::Link(_) => {
                    left_out(entry, "7Z archives made by Rustphin do not keep links");
                    continue;
                }
                Kind::Special => continue,
                Kind::Directory => {
                    let item = seven_z_entry(name, entry)?;
                    archive
                        .push_archive_entry::<&[u8]>(item, None)
                        .map_err(|error| io::Error::other(error.to_string()))?;
                }
                Kind::File => {
                    let item = seven_z_entry(name, entry)?;
                    let content = open(&entry.path)?;
                    let content = Counted {
                        inner: content.take(entry.size),
                        written: &mut *written,
                    };
                    archive
                        .push_archive_entry(item, Some(content))
                        .map_err(|error| io::Error::other(error.to_string()))?;
                }
            }
        }
        archive.finish()?;
        return Ok(());
    }

    // Parallel solid-block 7Z compression: group small/medium files into solid
    // blocks compressed concurrently via `prepare_block`, eliminating per-file
    // LZMA2 encoder initialization overhead while also improving compression ratio.
    let block_target_bytes =
        (total_bytes / u64::from(threads.max(1))).clamp(128 * 1024, 2 * 1024 * 1024);
    let mut buffer = vec![0u8; COPY_BUFFER];
    let mut wave: Vec<(Vec<ArchiveEntry>, Vec<Vec<u8>>)> = Vec::new();
    let mut cur_entries: Vec<ArchiveEntry> = Vec::new();
    let mut cur_data: Vec<Vec<u8>> = Vec::new();
    let mut cur_bytes = 0u64;
    let mut wave_bytes = 0u64;

    let flush_wave = |archive: &mut ArchiveWriter<&mut W>,
                      wave: &mut Vec<(Vec<ArchiveEntry>, Vec<Vec<u8>>)>|
     -> io::Result<()> {
        if wave.is_empty() {
            return Ok(());
        }
        let batch = std::mem::take(wave);
        let prepared: io::Result<Vec<_>> = batch
            .into_par_iter()
            .map(|(block_entries, block_data)| {
                let readers: Vec<SourceReader<Cursor<Vec<u8>>>> = block_data
                    .into_iter()
                    .map(|bytes| SourceReader::new(Cursor::new(bytes)))
                    .collect();
                prepare_block(Arc::clone(&single_methods), block_entries, readers)
                    .map_err(|error| io::Error::other(error.to_string()))
            })
            .collect();
        for block in prepared? {
            archive
                .push_prepared_block(block)
                .map_err(|error| io::Error::other(error.to_string()))?;
        }
        Ok(())
    };

    for entry in entries {
        let Ok(name) = std::str::from_utf8(&entry.name) else {
            left_out(entry, "7Z archives need names that are valid text");
            continue;
        };
        match &entry.kind {
            Kind::Link(_) => {
                left_out(entry, "7Z archives made by Rustphin do not keep links");
                continue;
            }
            Kind::Special => continue,
            Kind::Directory => {
                let item = seven_z_entry(name, entry)?;
                // Directories carry no stream; flush any active block only if needed
                // or push directly into the current block so order is preserved.
                if cur_entries.is_empty() && wave.is_empty() {
                    archive
                        .push_archive_entry::<&[u8]>(item, None)
                        .map_err(|error| io::Error::other(error.to_string()))?;
                } else {
                    cur_entries.push(item);
                    cur_data.push(Vec::new());
                }
            }
            Kind::File if entry.size > PARALLEL_SINGLE_FILE_MAX => {
                if !cur_entries.is_empty() {
                    if cur_entries.iter().any(|e| e.has_stream) {
                        wave.push((
                            std::mem::take(&mut cur_entries),
                            std::mem::take(&mut cur_data),
                        ));
                    } else {
                        flush_wave(&mut archive, &mut wave)?;
                        cur_data.clear();
                        for item in std::mem::take(&mut cur_entries) {
                            archive
                                .push_archive_entry::<&[u8]>(item, None)
                                .map_err(|error| io::Error::other(error.to_string()))?;
                        }
                    }
                    cur_bytes = 0;
                }
                flush_wave(&mut archive, &mut wave)?;
                wave_bytes = 0;
                let item = seven_z_entry(name, entry)?;
                let content = open(&entry.path)?;
                let content = Counted {
                    inner: content.take(entry.size),
                    written: &mut *written,
                };
                archive
                    .push_archive_entry(item, Some(content))
                    .map_err(|error| io::Error::other(error.to_string()))?;
            }
            Kind::File => {
                let mut item = seven_z_entry(name, entry)?;
                let content = open(&entry.path)?;
                let mut content = Counted {
                    inner: content.take(entry.size),
                    written: &mut *written,
                };
                let mut data = Vec::with_capacity(entry.size as usize);
                copy_buffered(&mut content, &mut data, &mut buffer)?;
                if data.is_empty() {
                    item.has_stream = false;
                }
                let len = data.len() as u64;
                cur_bytes += len;
                wave_bytes += len;
                cur_entries.push(item);
                cur_data.push(data);
                if cur_bytes >= block_target_bytes {
                    wave.push((
                        std::mem::take(&mut cur_entries),
                        std::mem::take(&mut cur_data),
                    ));
                    cur_bytes = 0;
                    if wave_bytes >= PARALLEL_WAVE_MAX_BYTES || wave.len() >= threads as usize {
                        flush_wave(&mut archive, &mut wave)?;
                        wave_bytes = 0;
                    }
                }
            }
        }
    }
    if !cur_entries.is_empty() {
        // Ensure a trailing block containing only directories/empty files (no stream)
        // is pushed directly instead of passing an empty stream block to `prepare_block`.
        if cur_entries.iter().any(|e| e.has_stream) {
            wave.push((cur_entries, cur_data));
            flush_wave(&mut archive, &mut wave)?;
        } else {
            flush_wave(&mut archive, &mut wave)?;
            for item in cur_entries {
                archive
                    .push_archive_entry::<&[u8]>(item, None)
                    .map_err(|error| io::Error::other(error.to_string()))?;
            }
        }
    } else {
        flush_wave(&mut archive, &mut wave)?;
    }
    archive.finish()?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
