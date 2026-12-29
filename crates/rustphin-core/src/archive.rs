//! Archive formats for the operation engine (W-111, D-032): which formats
//! there are, which names an entry may have, and reading and writing them.
//!
//! Archives are untrusted. Every entry name is checked by [`entry_path`]
//! before anything is written, links must stay inside the destination
//! ([`link_stays_inside`]), and only files, folders and such links are ever
//! made. The engine (`ops::archive`) does the writing, through `Fs`.

use std::{
    collections::VecDeque,
    ffi::OsStr,
    io::{self, BufReader, BufWriter, Cursor, Read, Seek, Write},
    ops::ControlFlow,
    os::unix::ffi::OsStrExt as _,
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use jiff::tz::TimeZone;
use rayon::prelude::*;

use crate::fs::{Pread, ReadSeek};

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
/// Maximum ZIP/7Z archive size buffered once in shared memory before falling
/// back to concurrent `pread` reads.
const ZIP_SHARED_MEMORY_MAX: u64 = 64 * 1024 * 1024;
/// Maximum single ZIP entry inflated into a reusable worker buffer before
/// streaming in L2-hot chunks through `VerifyingReader`.
const ZIP_SMALL_DECOMPRESS_MAX: u64 = 256 * 1024;
/// Maximum compressed ZIP entry size loaded into the worker buffer for the
/// reused `flate2::Decompress` slice reader before falling back to streaming.
const ZIP_REUSED_DEFLATE_MAX_COMPRESSED: u64 = 2 * 1024 * 1024;
/// Headroom below `u32::MAX` for streaming ZIP entries so incompressible files
/// near 4 GiB reserve ZIP64 fields upfront before local-header patch-back.
const ZIP64_STREAM_HEADROOM: u64 = 32 * 1024 * 1024;
/// Maximum member count accepted when probing multi-member `RP` gzip streams.
const RP_MAX_MEMBERS: usize = 1_000_000;
/// Maximum compressed bytes read per parallel `RP` gzip decompression wave.
const RP_WAVE_MAX_COMPRESSED: u64 = 8 * 1024 * 1024;
/// Hard uncompressed cap per `RP` gzip member to bound memory on hostile input.
const RP_MEMBER_MAX_UNCOMPRESSED: usize = 64 * 1024 * 1024;
/// Minimum entry count before `write_tar` pre-reads files in parallel batches.
const TAR_PREFETCH_MIN_ENTRIES: usize = 64;
/// Maximum file size eligible for `write_tar` parallel pre-reading.
const TAR_PREFETCH_MAX_FILE: u64 = 2 * 1024 * 1024;
/// Maximum bytes buffered per `write_tar` parallel pre-read batch.
const TAR_PREFETCH_WAVE_BYTES: u64 = 16 * 1024 * 1024;
/// Maximum files buffered per `write_tar` parallel pre-read batch.
const TAR_PREFETCH_WAVE_FILES: usize = 64;
/// Chunk size used by the background `MultiGzDecoder` reader thread.
const GZ_FALLBACK_CHUNK: usize = 256 * 1024;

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

/// Why [`entry_path`] refuses a name with nothing in it. A folder with such a
/// name is the archive's own top, `./`, as `tar -c .` writes it: nothing is
/// left out with it.
pub const NO_NAME: &str = "it has no name";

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
        return Err(NO_NAME);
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
        Format::TarGz => {
            let threads = archive_threads() as usize;
            if threads > 1 {
                let mut source = source;
                match probe_rp_gzip(&mut source) {
                    Ok(Some(members)) => {
                        let reader = ParallelGzReader::new(source, members, threads);
                        read_tar_threaded(reader, &mut stream_visit)
                    }
                    Ok(None) => read_tar_threaded(
                        flate2::bufread::MultiGzDecoder::new(BufReader::with_capacity(
                            IO_BUFFER, source,
                        )),
                        &mut stream_visit,
                    ),
                    Err(error) => Err(ReadError::Io(error)),
                }
            } else {
                read_tar(
                    flate2::bufread::MultiGzDecoder::new(BufReader::with_capacity(
                        IO_BUFFER, source,
                    )),
                    &mut stream_visit,
                )
            }
        }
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
        Format::TarZst => {
            let decoder = zstd::stream::read::Decoder::with_buffer(BufReader::with_capacity(
                IO_BUFFER, source,
            ))
            .map_err(ReadError::Io)?;
            if archive_threads() > 1 {
                read_tar_threaded(decoder, &mut stream_visit)
            } else {
                read_tar(decoder, &mut stream_visit)
            }
        }
    }
}

/// Seekable cursor over a shared [`Pread`] handle so concurrent workers never
/// reopen the archive or share a kernel file offset.
struct PreadCursor {
    pread: Arc<dyn Pread>,
    pos: u64,
}

impl PreadCursor {
    fn new(pread: Arc<dyn Pread>) -> Self {
        Self { pread, pos: 0 }
    }
}

impl Read for PreadCursor {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.pread.read_at(self.pos, buf)?;
        self.pos = self.pos.saturating_add(n as u64);
        Ok(n)
    }
}

impl Seek for PreadCursor {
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
                self.pread.len().checked_add_signed(delta).ok_or_else(|| {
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

/// Bounded streaming reader over `[offset, offset + remaining)` of a [`Pread`].
struct PreadRangeReader<'a> {
    pread: &'a dyn Pread,
    offset: u64,
    remaining: u64,
}

impl Read for PreadRangeReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 || buf.is_empty() {
            return Ok(0);
        }
        let max_len = buf.len().min(self.remaining as usize);
        let n = self.pread.read_at(self.offset, &mut buf[..max_len])?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "truncated archive entry",
            ));
        }
        self.offset = self.offset.saturating_add(n as u64);
        self.remaining -= n as u64;
        Ok(n)
    }
}

/// Reader that enforces an exact declared uncompressed size (aborting
/// immediately on overflow to block zip bombs) and verifies CRC32 at EOF.
struct VerifyingReader<R> {
    inner: R,
    expected_size: u64,
    expected_crc: u32,
    read_bytes: u64,
    crc: flate2::Crc,
}

impl<R: Read> VerifyingReader<R> {
    fn new(inner: R, expected_size: u64, expected_crc: u32) -> Self {
        Self {
            inner,
            expected_size,
            expected_crc,
            read_bytes: 0,
            crc: flate2::Crc::new(),
        }
    }
}

impl<R: Read> Read for VerifyingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        // Always allow reading up to 1 byte past `expected_size` so overflow
        // is detected promptly without decompressing an entire zip bomb.
        let allowed = self
            .expected_size
            .saturating_sub(self.read_bytes)
            .saturating_add(1);
        let cap = buf
            .len()
            .min(usize::try_from(allowed).unwrap_or(usize::MAX));
        let n = self.inner.read(&mut buf[..cap])?;
        if n == 0 {
            if self.read_bytes != self.expected_size {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "zip entry size does not match header",
                ));
            }
            if self.crc.sum() != self.expected_crc {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "zip entry CRC32 mismatch",
                ));
            }
            return Ok(0);
        }
        self.read_bytes = self.read_bytes.saturating_add(n as u64);
        if self.read_bytes > self.expected_size {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "zip entry exceeds declared size",
            ));
        }
        self.crc.update(&buf[..n]);
        Ok(n)
    }
}

/// Shared backing store for single-parse parallel ZIP and 7Z extraction.
enum ArchiveBacking {
    Memory(Arc<[u8]>),
    Pread(Arc<dyn Pread>),
}

impl ArchiveBacking {
    fn len(&self) -> u64 {
        match self {
            Self::Memory(bytes) => bytes.len() as u64,
            Self::Pread(pread) => pread.len(),
        }
    }

    fn read_exact_into(&self, offset: u64, len: usize, buf: &mut Vec<u8>) -> Result<(), ReadError> {
        let end = offset
            .checked_add(len as u64)
            .filter(|&end| end <= self.len())
            .ok_or_else(|| ReadError::Damaged("truncated archive entry".to_owned()))?;
        match self {
            Self::Memory(bytes) => {
                buf.clear();
                buf.extend_from_slice(&bytes[offset as usize..end as usize]);
                Ok(())
            }
            Self::Pread(pread) => {
                buf.resize(len, 0);
                pread
                    .read_exact_at(offset, &mut buf[..len])
                    .map_err(|error| {
                        if error.kind() == io::ErrorKind::UnexpectedEof {
                            ReadError::Damaged("truncated archive entry".to_owned())
                        } else {
                            ReadError::Io(error)
                        }
                    })
            }
        }
    }

    fn slice_or_read<'a>(
        &'a self,
        offset: u64,
        len: usize,
        buf: &'a mut Vec<u8>,
    ) -> Result<&'a [u8], ReadError> {
        let end = offset
            .checked_add(len as u64)
            .filter(|&end| end <= self.len())
            .ok_or_else(|| ReadError::Damaged("truncated archive entry".to_owned()))?;
        match self {
            Self::Memory(bytes) => Ok(&bytes[offset as usize..end as usize]),
            Self::Pread(pread) => {
                buf.resize(len, 0);
                pread
                    .read_exact_at(offset, &mut buf[..len])
                    .map_err(|error| {
                        if error.kind() == io::ErrorKind::UnexpectedEof {
                            ReadError::Damaged("truncated archive entry".to_owned())
                        } else {
                            ReadError::Io(error)
                        }
                    })?;
                Ok(&buf[..len])
            }
        }
    }

    fn open_zip_fallback(&self) -> Result<ZipFallbackArchive, ReadError> {
        let damaged = |error: zip::result::ZipError| ReadError::Damaged(error.to_string());
        match self {
            Self::Memory(bytes) => Ok(ZipFallbackArchive(ZipFallbackInner::Memory(
                zip::ZipArchive::new(Cursor::new(Arc::clone(bytes))).map_err(damaged)?,
            ))),
            Self::Pread(pread) => Ok(ZipFallbackArchive(ZipFallbackInner::Pread(
                zip::ZipArchive::new(SeekBufReader::with_capacity(
                    IO_BUFFER,
                    PreadCursor::new(Arc::clone(pread)),
                ))
                .map_err(damaged)?,
            ))),
        }
    }
}

/// Lazily opened `zip::ZipArchive` used only for exotic codecs (BZip2, LZMA,
/// Zstd, Deflate64, etc.) inside parallel ZIP extraction.
pub(crate) struct ZipFallbackArchive(ZipFallbackInner);

enum ZipFallbackInner {
    Memory(zip::ZipArchive<Cursor<Arc<[u8]>>>),
    Pread(zip::ZipArchive<SeekBufReader<PreadCursor>>),
}

/// Central-directory metadata of one ZIP entry, parsed exactly once.
pub(crate) struct ZipEntryMeta {
    pub name: Vec<u8>,
    pub size: u64,
    pub compressed_size: u64,
    pub header_start: u64,
    pub crc32: u32,
    pub compression: zip::CompressionMethod,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub is_special: bool,
    pub encrypted: bool,
    pub mode: Option<u32>,
    pub modified: Option<i64>,
}

/// Parsed Central Directory plus shared byte backing for lock-free parallel
/// ZIP extraction (zero `ZipArchive::clone()` calls and zero CD re-parses).
pub(crate) struct ZipPlan {
    backing: ArchiveBacking,
    pub has_duplicate_names: bool,
    pub entries: Vec<ZipEntryMeta>,
    zone: TimeZone,
}

impl ZipPlan {
    /// Opens `source` (using `open_pread` if larger than
    /// [`ZIP_SHARED_MEMORY_MAX`]), parses the Central Directory once, and drops
    /// the `ZipArchive`. Returns `Ok(None)` if the archive is unseekable or
    /// exceeds [`ZIP_SHARED_MEMORY_MAX`] with no `Pread` support.
    pub(crate) fn open(
        mut source: Box<dyn ReadSeek>,
        open_pread: impl FnOnce() -> Option<io::Result<Arc<dyn Pread>>>,
    ) -> Result<Option<Self>, ReadError> {
        let len = match source.seek(io::SeekFrom::End(0)) {
            Ok(len) => len,
            Err(_) => return Ok(None),
        };
        let _ = source.seek(io::SeekFrom::Start(0));
        // For small archives (<= 2 MiB), one sequential read into shared memory
        // is fast and eliminates per-entry `pread` syscalls. Above 2 MiB,
        // prefer concurrent `pread` when available so the main thread skips
        // copying and page-faulting the entire archive before workers start.
        let backing = if len <= 2 * 1024 * 1024 {
            let mut data = Vec::with_capacity(len as usize);
            source.read_to_end(&mut data)?;
            ArchiveBacking::Memory(data.into())
        } else if let Some(pread_res) = open_pread() {
            ArchiveBacking::Pread(pread_res.map_err(ReadError::Io)?)
        } else if len <= ZIP_SHARED_MEMORY_MAX {
            let mut data = Vec::with_capacity(len as usize);
            source.read_to_end(&mut data)?;
            ArchiveBacking::Memory(data.into())
        } else {
            return Ok(None);
        };
        let zone = TimeZone::system();
        let mut time_cache = TimeCache::default();
        let damaged = |error: zip::result::ZipError| ReadError::Damaged(error.to_string());
        let (has_duplicate_names, entries) = match &backing {
            ArchiveBacking::Memory(bytes) => {
                let archive =
                    zip::ZipArchive::new(Cursor::new(Arc::clone(bytes))).map_err(damaged)?;
                collect_zip_plan(&archive, &zone, &mut time_cache)?
            }
            ArchiveBacking::Pread(pread) => {
                let archive = zip::ZipArchive::new(SeekBufReader::with_capacity(
                    IO_BUFFER,
                    PreadCursor::new(Arc::clone(pread)),
                ))
                .map_err(damaged)?;
                collect_zip_plan(&archive, &zone, &mut time_cache)?
            }
        };
        Ok(Some(Self {
            backing,
            has_duplicate_names,
            entries,
            zone,
        }))
    }

    /// Reads the 30-byte Local File Header at `header_start`, validates
    /// `PK\x03\x04`, extracts any Info-ZIP `0x5455` (`UT`) modification time,
    /// and returns `(data_start, ut_modified)`.
    pub(crate) fn read_local_header(
        &self,
        header_start: u64,
        buf: &mut Vec<u8>,
    ) -> Result<(u64, Option<i64>), ReadError> {
        // For `Pread`, grab a small speculative window (256 B) so typical
        // local header + name + UT extra bytes finish in a single syscall.
        let (hdr_slice, preloaded_len): (&[u8], usize) = match &self.backing {
            ArchiveBacking::Memory(bytes) => {
                let end = header_start
                    .checked_add(30)
                    .filter(|&e| e <= bytes.len() as u64)
                    .ok_or_else(|| ReadError::Damaged("truncated archive entry".to_owned()))?;
                (&bytes[header_start as usize..end as usize], 30)
            }
            ArchiveBacking::Pread(pread) => {
                let avail = pread.len().saturating_sub(header_start);
                if avail < 30 {
                    return Err(ReadError::Damaged("truncated archive entry".to_owned()));
                }
                let want = avail.min(256) as usize;
                buf.resize(want, 0);
                pread
                    .read_exact_at(header_start, &mut buf[..want])
                    .map_err(|error| {
                        if error.kind() == io::ErrorKind::UnexpectedEof {
                            ReadError::Damaged("truncated archive entry".to_owned())
                        } else {
                            ReadError::Io(error)
                        }
                    })?;
                (&buf[..want], want)
            }
        };
        if &hdr_slice[0..4] != b"PK\x03\x04" {
            return Err(ReadError::Damaged(
                "invalid ZIP local file header signature".to_owned(),
            ));
        }
        let name_len = u64::from(u16::from_le_bytes([hdr_slice[26], hdr_slice[27]]));
        let extra_len = u64::from(u16::from_le_bytes([hdr_slice[28], hdr_slice[29]]));
        let name_end = header_start
            .checked_add(30)
            .and_then(|v| v.checked_add(name_len))
            .ok_or_else(|| ReadError::Damaged("ZIP local header offset overflow".to_owned()))?;
        let data_start = name_end
            .checked_add(extra_len)
            .filter(|&end| end <= self.backing.len())
            .ok_or_else(|| ReadError::Damaged("ZIP local header extends past EOF".to_owned()))?;
        let ut_modified = if extra_len > 0 {
            let rel_start = (30 + name_len) as usize;
            let rel_end = rel_start + extra_len as usize;
            if rel_end <= preloaded_len && matches!(self.backing, ArchiveBacking::Pread(_)) {
                parse_ut_mod_time(&buf[rel_start..rel_end])
            } else {
                let extra = self
                    .backing
                    .slice_or_read(name_end, extra_len as usize, buf)?;
                parse_ut_mod_time(extra)
            }
        } else {
            None
        };
        Ok((data_start, ut_modified))
    }

    /// Reads a symlink entry's target bytes (capped at 4096 bytes).
    pub(crate) fn read_symlink_target(
        &self,
        index: usize,
        meta: &ZipEntryMeta,
        fallback: &mut Option<ZipFallbackArchive>,
        hdr_buf: &mut Vec<u8>,
        comp_buf: &mut Vec<u8>,
        decompress: &mut flate2::Decompress,
    ) -> Result<Vec<u8>, ReadError> {
        let mut target = Vec::new();
        match meta.compression {
            zip::CompressionMethod::Stored => {
                let (data_start, _) = self.read_local_header(meta.header_start, hdr_buf)?;
                let take = meta.compressed_size.min(4096) as usize;
                let end = data_start
                    .checked_add(meta.compressed_size)
                    .filter(|&e| e <= self.backing.len())
                    .ok_or_else(|| ReadError::Damaged("truncated ZIP symlink entry".to_owned()))?;
                let _ = end;
                self.backing
                    .read_exact_into(data_start, take, &mut target)?;
            }
            zip::CompressionMethod::Deflated => {
                let (data_start, _) = self.read_local_header(meta.header_start, hdr_buf)?;
                let end = data_start
                    .checked_add(meta.compressed_size)
                    .filter(|&e| e <= self.backing.len())
                    .ok_or_else(|| ReadError::Damaged("truncated ZIP symlink entry".to_owned()))?;
                let _ = end;
                let raw = self.backing.slice_or_read(
                    data_start,
                    meta.compressed_size as usize,
                    comp_buf,
                )?;
                decompress.reset(false);
                target.resize(meta.size.min(4096) as usize, 0);
                let mut written = 0usize;
                let mut in_pos = 0usize;
                while written < target.len() {
                    let before_in = in_pos;
                    let before_out = written;
                    let status = decompress
                        .decompress(
                            &raw[in_pos..],
                            &mut target[written..],
                            flate2::FlushDecompress::None,
                        )
                        .map_err(|error| ReadError::Damaged(error.to_string()))?;
                    in_pos = decompress.total_in() as usize;
                    written = decompress.total_out() as usize;
                    if status == flate2::Status::StreamEnd {
                        break;
                    }
                    if status == flate2::Status::BufError
                        && in_pos == before_in
                        && written == before_out
                    {
                        return Err(ReadError::Damaged("truncated deflate stream".to_owned()));
                    }
                }
                target.truncate(written);
            }
            _ => {
                if fallback.is_none() {
                    *fallback = Some(self.backing.open_zip_fallback()?);
                }
                if let Some(archive) = fallback.as_mut() {
                    let damaged =
                        |error: zip::result::ZipError| ReadError::Damaged(error.to_string());
                    match &mut archive.0 {
                        ZipFallbackInner::Memory(a) => {
                            let mut file = a.by_index(index).map_err(damaged)?;
                            (&mut file).take(4096).read_to_end(&mut target)?;
                        }
                        ZipFallbackInner::Pread(a) => {
                            let mut file = a.by_index(index).map_err(damaged)?;
                            (&mut file).take(4096).read_to_end(&mut target)?;
                        }
                    }
                }
            }
        }
        Ok(target)
    }

    /// Extracts one regular file entry, using lock-free `Stored`/`Deflated`
    /// paths with CRC32 + zip-bomb size checks, and lazily falling back to
    /// `zip::ZipArchive` for exotic codecs.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn extract_file_entry(
        &self,
        index: usize,
        meta: &ZipEntryMeta,
        hdr_buf: &mut Vec<u8>,
        comp_buf: &mut Vec<u8>,
        out_buf: &mut Vec<u8>,
        decompress: &mut flate2::Decompress,
        fallback: &mut Option<ZipFallbackArchive>,
        mut write_small: impl FnMut(Option<i64>, &[u8]) -> io::Result<()>,
        mut write_stream: impl FnMut(Option<i64>, &mut dyn Read) -> io::Result<()>,
    ) -> Result<(), ReadError> {
        match meta.compression {
            zip::CompressionMethod::Stored => {
                let (data_start, ut_mod) = self.read_local_header(meta.header_start, hdr_buf)?;
                let modified = ut_mod.or(meta.modified);
                if meta.compressed_size != meta.size {
                    return Err(ReadError::Damaged(
                        "stored ZIP entry compressed size does not match uncompressed size"
                            .to_owned(),
                    ));
                }
                let data_end = data_start
                    .checked_add(meta.compressed_size)
                    .filter(|&end| end <= self.backing.len())
                    .ok_or_else(|| ReadError::Damaged("truncated ZIP entry".to_owned()))?;
                let _ = data_end;
                if meta.size <= ZIP_SMALL_DECOMPRESS_MAX {
                    let slice =
                        self.backing
                            .slice_or_read(data_start, meta.size as usize, comp_buf)?;
                    let mut crc = flate2::Crc::new();
                    crc.update(slice);
                    if crc.sum() != meta.crc32 {
                        return Err(ReadError::Damaged("zip entry CRC32 mismatch".to_owned()));
                    }
                    write_small(modified, slice)?;
                } else {
                    match &self.backing {
                        ArchiveBacking::Memory(bytes) => {
                            let slice =
                                &bytes[data_start as usize..(data_start + meta.size) as usize];
                            let mut reader =
                                VerifyingReader::new(Cursor::new(slice), meta.size, meta.crc32);
                            write_stream(modified, &mut reader)?;
                        }
                        ArchiveBacking::Pread(pread) => {
                            let raw = PreadRangeReader {
                                pread: pread.as_ref(),
                                offset: data_start,
                                remaining: meta.size,
                            };
                            let mut reader = VerifyingReader::new(raw, meta.size, meta.crc32);
                            write_stream(modified, &mut reader)?;
                        }
                    }
                }
                Ok(())
            }
            zip::CompressionMethod::Deflated => {
                let (data_start, ut_mod) = self.read_local_header(meta.header_start, hdr_buf)?;
                let modified = ut_mod.or(meta.modified);
                let data_end = data_start
                    .checked_add(meta.compressed_size)
                    .filter(|&end| end <= self.backing.len())
                    .ok_or_else(|| ReadError::Damaged("truncated ZIP entry".to_owned()))?;
                let _ = data_end;
                if meta.size <= ZIP_SMALL_DECOMPRESS_MAX {
                    let raw = self.backing.slice_or_read(
                        data_start,
                        meta.compressed_size as usize,
                        comp_buf,
                    )?;
                    inflate_raw_bounded(decompress, raw, meta.size, meta.crc32, out_buf)?;
                    write_small(modified, out_buf)?;
                } else if meta.compressed_size <= ZIP_REUSED_DEFLATE_MAX_COMPRESSED {
                    let raw = self.backing.slice_or_read(
                        data_start,
                        meta.compressed_size as usize,
                        comp_buf,
                    )?;
                    decompress.reset(false);
                    let decoder = ReusedDeflateSliceReader {
                        decompress,
                        raw,
                        pos: 0,
                        done: false,
                    };
                    let mut reader = VerifyingReader::new(decoder, meta.size, meta.crc32);
                    write_stream(modified, &mut reader)?;
                } else {
                    match &self.backing {
                        ArchiveBacking::Memory(bytes) => {
                            let slice = &bytes
                                [data_start as usize..(data_start + meta.compressed_size) as usize];
                            decompress.reset(false);
                            let decoder = ReusedDeflateSliceReader {
                                decompress,
                                raw: slice,
                                pos: 0,
                                done: false,
                            };
                            let mut reader = VerifyingReader::new(decoder, meta.size, meta.crc32);
                            write_stream(modified, &mut reader)?;
                        }
                        ArchiveBacking::Pread(pread) => {
                            let raw = PreadRangeReader {
                                pread: pread.as_ref(),
                                offset: data_start,
                                remaining: meta.compressed_size,
                            };
                            let decoder = flate2::read::DeflateDecoder::new(
                                BufReader::with_capacity(COPY_BUFFER, raw),
                            );
                            let mut reader = VerifyingReader::new(decoder, meta.size, meta.crc32);
                            write_stream(modified, &mut reader)?;
                        }
                    }
                }
                Ok(())
            }
            _ => {
                if fallback.is_none() {
                    *fallback = Some(self.backing.open_zip_fallback()?);
                }
                let damaged = |error: zip::result::ZipError| ReadError::Damaged(error.to_string());
                if let Some(archive) = fallback.as_mut() {
                    match &mut archive.0 {
                        ZipFallbackInner::Memory(a) => {
                            let mut file = a.by_index(index).map_err(damaged)?;
                            let modified = modified_of(&file, &self.zone);
                            write_stream(modified, &mut file)?;
                        }
                        ZipFallbackInner::Pread(a) => {
                            let mut file = a.by_index(index).map_err(damaged)?;
                            let modified = modified_of(&file, &self.zone);
                            write_stream(modified, &mut file)?;
                        }
                    }
                }
                Ok(())
            }
        }
    }
}

fn collect_zip_plan<R: Read + Seek>(
    archive: &zip::ZipArchive<R>,
    zone: &TimeZone,
    time_cache: &mut TimeCache,
) -> Result<(bool, Vec<ZipEntryMeta>), ReadError> {
    let count = archive.len();
    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        let entry = archive
            .by_index_data(index)
            .map_err(|error| ReadError::Damaged(error.to_string()))?;
        let mode = entry.unix_mode();
        let is_dir = entry.is_dir();
        let is_symlink = !is_dir && entry.is_symlink();
        let is_special = !is_dir
            && !is_symlink
            && mode.is_some_and(|m| m & 0o170_000 != 0 && m & 0o170_000 != 0o100_000);
        let modified = entry
            .last_modified()
            .and_then(|time| time_cache.zip_time(time, zone));
        entries.push(ZipEntryMeta {
            name: entry.name_raw().to_vec(),
            size: entry.size(),
            compressed_size: entry.compressed_size(),
            header_start: entry.header_start(),
            crc32: entry.crc32(),
            compression: entry.compression(),
            is_dir,
            is_symlink,
            is_special,
            encrypted: entry.encrypted(),
            mode: mode.map(|m| m & 0o7777),
            modified,
        });
    }
    Ok((archive.has_duplicate_names(), entries))
}

/// Parses the modification timestamp from a Local File Header's extra bytes
/// if an Info-ZIP `0x5455` (`UT`) field is present with its modified bit set.
fn parse_ut_mod_time(mut extra: &[u8]) -> Option<i64> {
    while extra.len() >= 4 {
        let id = u16::from_le_bytes([extra[0], extra[1]]);
        let len = u16::from_le_bytes([extra[2], extra[3]]) as usize;
        extra = &extra[4..];
        if extra.len() < len {
            break;
        }
        let payload = &extra[..len];
        extra = &extra[len..];
        if id == EXTENDED_TIMESTAMP && payload.len() >= 5 && payload[0] & 1 != 0 {
            let secs = u32::from_le_bytes([payload[1], payload[2], payload[3], payload[4]]);
            return Some(i64::from(secs));
        }
    }
    None
}

/// Inflates a raw deflate stream into `out_buf` with strict zip-bomb size
/// protection and hardware CRC32 verification.
fn inflate_raw_bounded(
    decompress: &mut flate2::Decompress,
    raw: &[u8],
    expected_size: u64,
    expected_crc: u32,
    out_buf: &mut Vec<u8>,
) -> Result<(), ReadError> {
    let max_reserve = (raw.len() as u64)
        .saturating_mul(16)
        .clamp(64 * 1024, ZIP_SMALL_DECOMPRESS_MAX)
        .min(expected_size) as usize;
    out_buf.clear();
    if out_buf.capacity() < max_reserve {
        out_buf.reserve(max_reserve - out_buf.capacity());
    }
    decompress.reset(false);
    let mut crc = flate2::Crc::new();
    let mut in_pos = 0usize;
    loop {
        if out_buf.len() as u64 > expected_size {
            return Err(ReadError::Damaged(
                "zip entry exceeds declared size".to_owned(),
            ));
        }
        let remaining_allowed = (expected_size - out_buf.len() as u64) as usize;
        if out_buf.len() == out_buf.capacity() {
            if remaining_allowed == 0 {
                // Probe one extra byte to make sure the deflate stream ends here.
                let mut probe = [0u8; 1];
                let before_in = in_pos;
                let before_out = decompress.total_out();
                let status = decompress
                    .decompress(&raw[in_pos..], &mut probe, flate2::FlushDecompress::None)
                    .map_err(|error| ReadError::Damaged(error.to_string()))?;
                in_pos = decompress.total_in() as usize;
                if decompress.total_out() > before_out {
                    return Err(ReadError::Damaged(
                        "zip entry exceeds declared size".to_owned(),
                    ));
                }
                match status {
                    flate2::Status::StreamEnd => break,
                    flate2::Status::Ok => continue,
                    flate2::Status::BufError => {
                        if in_pos == before_in {
                            return Err(ReadError::Damaged("truncated deflate stream".to_owned()));
                        }
                        continue;
                    }
                }
            }
            out_buf.reserve(remaining_allowed.clamp(1, 64 * 1024));
        }
        let before_in = in_pos;
        let before_out = out_buf.len();
        let status = decompress
            .decompress_vec(&raw[in_pos..], out_buf, flate2::FlushDecompress::None)
            .map_err(|error| ReadError::Damaged(error.to_string()))?;
        in_pos = decompress.total_in() as usize;
        if out_buf.len() as u64 > expected_size {
            return Err(ReadError::Damaged(
                "zip entry exceeds declared size".to_owned(),
            ));
        }
        match status {
            flate2::Status::StreamEnd => break,
            flate2::Status::Ok => {}
            flate2::Status::BufError => {
                if in_pos == before_in && out_buf.len() == before_out {
                    return Err(ReadError::Damaged("truncated deflate stream".to_owned()));
                }
            }
        }
    }
    if out_buf.len() as u64 != expected_size {
        return Err(ReadError::Damaged(
            "zip entry size does not match header".to_owned(),
        ));
    }
    crc.update(out_buf);
    if crc.sum() != expected_crc {
        return Err(ReadError::Damaged("zip entry CRC32 mismatch".to_owned()));
    }
    Ok(())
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

type DosKey = (u16, u8, u8, u8, u8, u8);

/// DST-exact local-offset cache so compressing or extracting thousands of ZIP
/// entries does not repeat `jiff` timezone lookups per file.
#[derive(Default)]
struct TimeCache {
    /// Cached UTC epoch interval `[start, end)` where `offset_secs` is constant.
    offset_range: Option<(i64, i64, i64)>,
    last_dos: Option<(DosKey, Option<i64>)>,
}

impl TimeCache {
    fn offset_for_utc(&mut self, utc_secs: i64, zone: &TimeZone) -> Option<i64> {
        if let Some((start, end, offset)) = self.offset_range
            && start <= utc_secs
            && utc_secs < end
        {
            return Some(offset);
        }
        let stamp = jiff::Timestamp::from_second(utc_secs).ok()?;
        let offset = i64::from(zone.to_offset(stamp).seconds());
        // `preceding` is strictly `<`, so probing `utc_secs + 1` ensures we
        // catch a transition occurring right at `utc_secs` instead of jumping
        // across it to the previous season.
        let start = jiff::Timestamp::from_second(utc_secs.saturating_add(1))
            .ok()
            .and_then(|probe| zone.preceding(probe).next())
            .map_or(i64::MIN, |t| t.timestamp().as_second().min(utc_secs));
        let end = zone
            .following(stamp)
            .next()
            .map_or(i64::MAX, |t| t.timestamp().as_second());
        self.offset_range = Some((start, end, offset));
        Some(offset)
    }

    /// Converts a Unix timestamp to `(dos_time, dos_date)` in `zone`, clamping
    /// years to `1980..=2107` to match `dos_time`.
    fn dos_parts(&mut self, modified: i64, zone: &TimeZone) -> (u16, u16) {
        let Some(offset) = self.offset_for_utc(modified, zone) else {
            return (0, (1 << 5) | 1);
        };
        let Some(local_secs) = modified.checked_add(offset) else {
            return (0, (1 << 5) | 1);
        };
        let days = local_secs.div_euclid(86_400);
        let sod = local_secs.rem_euclid(86_400) as u32;
        let (year, month, day) = civil_from_days(days);
        let year = year.clamp(1980, 2107) as u16;
        let hour = (sod / 3600) as u16;
        let minute = ((sod % 3600) / 60) as u16;
        let second = (sod % 60) as u16;
        let time_part = (hour << 11) | (minute << 5) | (second / 2);
        let date_part = ((year - 1980) << 9) | (u16::from(month) << 5) | u16::from(day);
        (time_part, date_part)
    }

    /// Converts a zone-less ZIP DOS timestamp to Unix seconds in `zone`.
    fn zip_time(&mut self, time: zip::DateTime, zone: &TimeZone) -> Option<i64> {
        let key = (
            time.year(),
            time.month(),
            time.day(),
            time.hour(),
            time.minute(),
            time.second(),
        );
        if let Some((cached_key, cached_ts)) = self.last_dos
            && cached_key == key
        {
            return cached_ts;
        }
        let (y, m, d, hh, mm, ss) = key;
        if !(1..=12).contains(&m)
            || d == 0
            || d > days_in_month(i64::from(y), m)
            || hh >= 24
            || mm >= 60
            || ss >= 60
        {
            self.last_dos = Some((key, None));
            return None;
        }
        let days = days_from_civil(i64::from(y), m, d);
        let local_secs = days
            .checked_mul(86_400)?
            .checked_add(i64::from(hh) * 3600 + i64::from(mm) * 60 + i64::from(ss))?;
        // Shrink the cached interval inward by 24 h on both sides so no DST
        // fold/gap (including date-line jumps) can ever use the fast path.
        const MARGIN: i64 = 86_400;
        if let Some((start, end, offset)) = self.offset_range
            && let Some(candidate) = local_secs.checked_sub(offset)
            && let Some(safe_start) = start.checked_add(MARGIN)
            && let Some(safe_end) = end.checked_sub(MARGIN)
            && safe_start <= candidate
            && candidate < safe_end
        {
            self.last_dos = Some((key, Some(candidate)));
            return Some(candidate);
        }
        let result = zip_time(time, zone);
        if let Some(ts) = result {
            let _ = self.offset_for_utc(ts, zone);
        }
        self.last_dos = Some((key, result));
        result
    }
}

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Howard Hinnant's civil-to-days formula (days since 1970-01-01).
fn days_from_civil(year: i64, month: u8, day: u8) -> i64 {
    let m = i64::from(month);
    let y = year - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u64;
    let mp = (m + if m > 2 { -3 } else { 9 }) as u64;
    let doy = (153 * mp + 2) / 5 + u64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

/// Howard Hinnant's days-to-civil formula (days since 1970-01-01).
fn civil_from_days(days: i64) -> (i64, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m as u8, d as u8)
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

fn map_seven_z_error(error: sevenz_rust2::Error) -> ReadError {
    match error {
        sevenz_rust2::Error::PasswordRequired => ReadError::NeedsPassword,
        sevenz_rust2::Error::MaybeBadPassword(_) => ReadError::WrongPassword,
        other => ReadError::Damaged(other.to_string()),
    }
}

pub(crate) struct SevenZEntryProps {
    pub unix_mode: Option<u32>,
    pub is_symlink: bool,
    pub is_special: bool,
    pub modified: Option<i64>,
}

pub(crate) fn seven_z_entry_props(entry: &sevenz_rust2::ArchiveEntry) -> SevenZEntryProps {
    let unix_mode = (entry.has_windows_attributes && entry.windows_attributes & 0x8000 != 0)
        .then_some(entry.windows_attributes >> 16);
    let is_symlink =
        !entry.is_directory && unix_mode.is_some_and(|mode| mode & 0o170_000 == 0o120_000);
    let is_special = !entry.is_directory
        && !is_symlink
        && unix_mode.is_some_and(|mode| mode & 0o170_000 != 0 && mode & 0o170_000 != 0o100_000);
    let modified = entry.has_last_modified_date.then(|| {
        let time: std::time::SystemTime = entry.last_modified_date.into();
        time.duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() as i64)
    });
    SevenZEntryProps {
        unix_mode: unix_mode.map(|mode| mode & 0o7777),
        is_symlink,
        is_special,
        modified,
    }
}

/// Parsed 7Z archive metadata plus shared backing for parallel multi-block
/// extraction.
pub(crate) struct SevenZPlan {
    backing: ArchiveBacking,
    archive: sevenz_rust2::Archive,
    password: sevenz_rust2::Password,
}

impl SevenZPlan {
    /// Parses a 7Z header once. Returns `Ok(None)` when the archive has fewer
    /// than two blocks, is unseekable, or exceeds [`ZIP_SHARED_MEMORY_MAX`]
    /// without `Pread` support.
    pub(crate) fn open(
        mut source: Box<dyn ReadSeek>,
        password: Option<&str>,
        open_pread: impl FnOnce() -> Option<io::Result<Arc<dyn Pread>>>,
    ) -> Result<Option<Self>, ReadError> {
        let len = match source.seek(io::SeekFrom::End(0)) {
            Ok(len) => len,
            Err(_) => return Ok(None),
        };
        let _ = source.seek(io::SeekFrom::Start(0));
        let backing = if len <= ZIP_SHARED_MEMORY_MAX {
            let mut data = Vec::with_capacity(len as usize);
            source.read_to_end(&mut data)?;
            ArchiveBacking::Memory(data.into())
        } else {
            match open_pread() {
                Some(Ok(pread)) => ArchiveBacking::Pread(pread),
                Some(Err(error)) => return Err(ReadError::Io(error)),
                None => return Ok(None),
            }
        };
        let pw = password.map_or_else(sevenz_rust2::Password::empty, sevenz_rust2::Password::from);
        let archive = match &backing {
            ArchiveBacking::Memory(bytes) => {
                let mut cursor = Cursor::new(Arc::clone(bytes));
                sevenz_rust2::Archive::read(&mut cursor, &pw).map_err(map_seven_z_error)?
            }
            ArchiveBacking::Pread(pread) => {
                let mut cursor =
                    SeekBufReader::with_capacity(IO_BUFFER, PreadCursor::new(Arc::clone(pread)));
                sevenz_rust2::Archive::read(&mut cursor, &pw).map_err(map_seven_z_error)?
            }
        };
        if archive.blocks.len() < 2 {
            return Ok(None);
        }
        Ok(Some(Self {
            backing,
            archive,
            password: pw,
        }))
    }

    pub(crate) fn files(&self) -> &[sevenz_rust2::ArchiveEntry] {
        &self.archive.files
    }

    pub(crate) fn block_count(&self) -> usize {
        self.archive.blocks.len()
    }

    pub(crate) fn file_block_index(&self, file_index: usize) -> Option<usize> {
        self.archive
            .stream_map
            .file_block_index
            .get(file_index)
            .copied()
            .flatten()
    }

    /// Decodes one independent 7Z compression block, invoking `visit` for
    /// every non-anti, non-directory entry belonging to that block.
    pub(crate) fn decode_block(
        &self,
        block_index: usize,
        mut visit: impl FnMut(&sevenz_rust2::ArchiveEntry, &mut dyn Read) -> io::Result<ControlFlow<()>>,
    ) -> Result<(), ReadError> {
        let mut failure: Option<io::Error> = None;
        let mut callback = |entry: &sevenz_rust2::ArchiveEntry, content: &mut dyn Read| {
            if entry.is_anti_item || entry.is_directory {
                return Ok(true);
            }
            match visit(entry, content) {
                Ok(ControlFlow::Continue(())) => Ok(true),
                Ok(ControlFlow::Break(())) => Ok(false),
                Err(error) => {
                    failure = Some(error);
                    Ok(false)
                }
            }
        };
        let decoder_res = match &self.backing {
            ArchiveBacking::Memory(bytes) => {
                let mut cursor = Cursor::new(Arc::clone(bytes));
                let decoder = sevenz_rust2::BlockDecoder::new(
                    1,
                    block_index,
                    &self.archive,
                    &self.password,
                    &mut cursor,
                );
                decoder.for_each_entries(&mut callback)
            }
            ArchiveBacking::Pread(pread) => {
                let mut cursor =
                    SeekBufReader::with_capacity(IO_BUFFER, PreadCursor::new(Arc::clone(pread)));
                let decoder = sevenz_rust2::BlockDecoder::new(
                    1,
                    block_index,
                    &self.archive,
                    &self.password,
                    &mut cursor,
                );
                decoder.for_each_entries(&mut callback)
            }
        };
        decoder_res.map_err(map_seven_z_error)?;
        match failure {
            Some(error) => Err(ReadError::Io(error)),
            None => Ok(()),
        }
    }
}

fn read_seven_z<R: Read + Seek>(
    source: R,
    password: Option<&str>,
    totals: Totals<'_>,
    visit: Visit<'_>,
) -> Result<(), ReadError> {
    use sevenz_rust2::{ArchiveReader, Password};
    let password = password.map_or_else(Password::empty, Password::from);
    let mut archive = ArchiveReader::new(source, password).map_err(map_seven_z_error)?;
    archive.set_thread_count(archive_threads());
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
            let props = seven_z_entry_props(entry);
            let kind = if entry.is_directory {
                Kind::Directory
            } else if props.is_symlink {
                let mut target = Vec::new();
                content.take(4096).read_to_end(&mut target)?;
                Kind::Link(target)
            } else if props.is_special {
                Kind::Special
            } else {
                Kind::File
            };
            let header = Header {
                name: entry.name.as_bytes().to_vec(),
                kind,
                mode: props.unix_mode,
                modified: props.modified,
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
        .map_err(map_seven_z_error)?;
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

/// Thread-safe file opener allowing parallel archive compression on `RealFs`
/// while fault-injecting test filesystems stay strictly sequential.
pub(crate) type SyncOpen<'a> = &'a (dyn Fn(&Path) -> io::Result<Box<dyn Read>> + Send + Sync);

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
    write_archive_with_sync_open(format, level, out, entries, open, None, written, left_out)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn write_archive_with_sync_open<W: Write + Seek>(
    format: Format,
    level: Level,
    out: &mut W,
    entries: &[Source],
    open: Open<'_>,
    open_sync: Option<SyncOpen<'_>>,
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
            open_sync,
            written,
            left_out,
            false,
        ),
        Format::SevenZ => write_seven_z(level, out, entries, open, open_sync, written, left_out),
        Format::Tar => write_tar_with_sync_open(out, entries, open, open_sync, written).map(drop),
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
                write_tar_gz_parallel(
                    out, gz_level, block_size, threads, entries, open, open_sync, written,
                )
            } else {
                let encoder = flate2::write::GzEncoder::new(out, gz_level);
                write_tar_with_sync_open(encoder, entries, open, open_sync, written)?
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
                write_tar_with_sync_open(buffered, entries, open, open_sync, written)?
                    .into_inner()
                    .map_err(|err| err.into_error())?
                    .finish()
                    .map(drop)
            } else {
                let encoder = lzma_rust2::XzWriter::new(out, options)?;
                let buffered = BufWriter::with_capacity(IO_BUFFER, encoder);
                write_tar_with_sync_open(buffered, entries, open, open_sync, written)?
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
                let job_size =
                    (total_bytes / u64::from(threads)).clamp(512 * 1024, 4 * 1024 * 1024) as u32;
                let _ = encoder.set_parameter(zstd::zstd_safe::CParameter::JobSize(job_size));
            }
            let buffered = BufWriter::with_capacity(IO_BUFFER, encoder);
            write_tar_with_sync_open(buffered, entries, open, open_sync, written)?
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

fn write_tar_with_sync_open<W: Write>(
    out: W,
    entries: &[Source],
    open: Open<'_>,
    open_sync: Option<SyncOpen<'_>>,
    written: Written<'_>,
) -> io::Result<W> {
    let mut builder = tar::Builder::new(out);
    builder.follow_symlinks(false);
    let can_prefetch =
        open_sync.is_some() && archive_threads() > 1 && entries.len() >= TAR_PREFETCH_MIN_ENTRIES;
    let mut prefetched: VecDeque<io::Result<Vec<u8>>> = VecDeque::new();
    let mut prefetch_end = 0usize;

    for (idx, entry) in entries.iter().enumerate() {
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
                if can_prefetch
                    && entry.size <= TAR_PREFETCH_MAX_FILE
                    && let Some(sync_open) = open_sync
                {
                    if idx >= prefetch_end {
                        prefetched.clear();
                        let mut batch: Vec<&Source> = Vec::with_capacity(TAR_PREFETCH_WAVE_FILES);
                        let mut batch_bytes = 0u64;
                        let mut next_idx = idx;
                        while next_idx < entries.len() && batch.len() < TAR_PREFETCH_WAVE_FILES {
                            let cand = &entries[next_idx];
                            if cand.kind == Kind::File {
                                if cand.size > TAR_PREFETCH_MAX_FILE {
                                    break;
                                }
                                if !batch.is_empty()
                                    && batch_bytes.saturating_add(cand.size)
                                        > TAR_PREFETCH_WAVE_BYTES
                                {
                                    break;
                                }
                                batch_bytes = batch_bytes.saturating_add(cand.size);
                                batch.push(cand);
                            }
                            next_idx += 1;
                        }
                        if !batch.is_empty() {
                            let loaded: Vec<io::Result<Vec<u8>>> = batch
                                .par_iter()
                                .map(|src| {
                                    let reader = sync_open(&src.path)?;
                                    let mut limited = reader.take(src.size);
                                    let mut data = Vec::with_capacity(src.size as usize);
                                    limited.read_to_end(&mut data)?;
                                    Ok(data)
                                })
                                .collect();
                            prefetched.extend(loaded);
                            prefetch_end = next_idx;
                        }
                    }
                    if let Some(loaded) = prefetched.pop_front() {
                        let data = loaded?;
                        if !data.is_empty() && (written)(data.len() as u64).is_break() {
                            return Err(io::Error::other(Stopped));
                        }
                        builder.append_data(&mut header, name, &data[..])?;
                        continue;
                    }
                }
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

/// Encodes one RFC 1952 gzip member carrying an `RP` FEXTRA subfield with its
/// exact total byte length (`BSIZE`) so [`ParallelGzReader`] can seek directly
/// to every member boundary and decompress waves in parallel.
fn encode_rp_gzip_member(
    compress: &mut flate2::Compress,
    block: &[u8],
    xfl: u8,
) -> io::Result<Vec<u8>> {
    let mut crc = flate2::Crc::new();
    crc.update(block);
    let mut member = Vec::with_capacity(20 + (block.len() / 2).max(64) + 8);
    // 10-byte RFC 1952 header with FLG=FEXTRA (0x04), OS=Unix (0x03).
    member.extend_from_slice(&[0x1F, 0x8B, 0x08, 0x04, 0, 0, 0, 0, xfl, 0x03]);
    // 10-byte FEXTRA: XLEN=8, SI1='R', SI2='P', LEN=4, BSIZE placeholder (0).
    member.extend_from_slice(&[8, 0, b'R', b'P', 4, 0, 0, 0, 0, 0]);
    deflate_bytes_append(compress, block, &mut member)?;
    member.extend_from_slice(&crc.sum().to_le_bytes());
    member.extend_from_slice(&(block.len() as u32).to_le_bytes());
    let total_len =
        u32::try_from(member.len()).map_err(|_| io::Error::other("gzip member exceeds 4 GiB"))?;
    member[16..20].copy_from_slice(&total_len.to_le_bytes());
    Ok(member)
}

fn deflate_bytes_append(
    compress: &mut flate2::Compress,
    raw: &[u8],
    out: &mut Vec<u8>,
) -> io::Result<()> {
    compress.reset();
    let reserve = (raw.len() / 2).max(64) + 64;
    out.reserve(reserve);
    loop {
        if out.len() == out.capacity() {
            out.reserve(out.len().clamp(4096, 256 * 1024));
        }
        let before_in = compress.total_in();
        let before_out = out.len();
        let status = compress
            .compress_vec(
                &raw[before_in as usize..],
                out,
                flate2::FlushCompress::Finish,
            )
            .map_err(|error| io::Error::other(error.to_string()))?;
        match status {
            flate2::Status::StreamEnd => return Ok(()),
            flate2::Status::Ok => {}
            flate2::Status::BufError => {
                if compress.total_in() == before_in && out.len() == before_out {
                    if out.len() == out.capacity() {
                        out.reserve(out.len().clamp(4096, 256 * 1024));
                    } else {
                        return Err(io::Error::other("deflate made no progress"));
                    }
                }
            }
        }
    }
}

fn gzip_xfl(level: flate2::Compression) -> u8 {
    match level.level() {
        9 => 2,
        1 => 4,
        _ => 0,
    }
}

fn compress_gz_wave(
    blocks: &[Vec<u8>],
    level: flate2::Compression,
    xfl: u8,
) -> io::Result<Vec<Vec<u8>>> {
    blocks
        .par_iter()
        .map_init(
            || flate2::Compress::new(level, false),
            |compress, block| encode_rp_gzip_member(compress, block, xfl),
        )
        .collect()
}

/// Pipelined writer that frames TAR blocks on the calling thread while a
/// scoped background thread compresses the previous wave in parallel on rayon.
/// Keeping `out` on the calling thread avoids requiring `W: Send`.
struct PipelinedGzWriter<'a, W: Write> {
    out: &'a mut W,
    level: flate2::Compression,
    block_size: usize,
    max_wave: usize,
    current: Vec<u8>,
    pending: Vec<Vec<u8>>,
    job_tx: Option<flume::Sender<Vec<Vec<u8>>>>,
    res_rx: flume::Receiver<io::Result<Vec<Vec<u8>>>>,
    in_flight: usize,
    wrote_any: bool,
}

impl<W: Write> PipelinedGzWriter<'_, W> {
    fn drain_ready(&mut self) -> io::Result<()> {
        while let Ok(res) = self.res_rx.try_recv() {
            self.in_flight = self.in_flight.saturating_sub(1);
            for member in res? {
                self.out.write_all(&member)?;
                self.wrote_any = true;
            }
        }
        Ok(())
    }

    fn drain_one(&mut self) -> io::Result<()> {
        if self.in_flight == 0 {
            return Ok(());
        }
        let res = self
            .res_rx
            .recv()
            .map_err(|_| io::Error::other("gzip compressor thread exited unexpectedly"))?;
        self.in_flight = self.in_flight.saturating_sub(1);
        for member in res? {
            self.out.write_all(&member)?;
            self.wrote_any = true;
        }
        Ok(())
    }

    fn flush_wave(&mut self) -> io::Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        self.drain_ready()?;
        if self.in_flight >= 2 {
            self.drain_one()?;
        }
        let wave = std::mem::replace(&mut self.pending, Vec::with_capacity(self.max_wave));
        if let Some(tx) = &self.job_tx {
            tx.send(wave)
                .map_err(|_| io::Error::other("gzip compressor thread exited unexpectedly"))?;
            self.in_flight += 1;
        }
        Ok(())
    }

    fn finish(mut self) -> io::Result<()> {
        if !self.current.is_empty() {
            let tail = std::mem::take(&mut self.current);
            self.pending.push(tail);
        }
        self.flush_wave()?;
        self.job_tx.take();
        while self.in_flight > 0 {
            self.drain_one()?;
        }
        if !self.wrote_any {
            let enc = flate2::write::GzEncoder::new(&mut *self.out, self.level);
            enc.finish()?;
        }
        self.out.flush()
    }
}

impl<W: Write> Write for PipelinedGzWriter<'_, W> {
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

#[allow(clippy::too_many_arguments)]
fn write_tar_gz_parallel<W: Write>(
    out: &mut W,
    level: flate2::Compression,
    block_size: usize,
    threads: usize,
    entries: &[Source],
    open: Open<'_>,
    open_sync: Option<SyncOpen<'_>>,
    written: Written<'_>,
) -> io::Result<()> {
    let max_wave = threads.max(2);
    let xfl = gzip_xfl(level);
    let (job_tx, job_rx) = flume::bounded::<Vec<Vec<u8>>>(2);
    let (res_tx, res_rx) = flume::bounded::<io::Result<Vec<Vec<u8>>>>(2);
    std::thread::scope(|scope| {
        scope.spawn(move || {
            while let Ok(wave) = job_rx.recv() {
                let compressed = compress_gz_wave(&wave, level, xfl);
                if res_tx.send(compressed).is_err() {
                    break;
                }
            }
        });
        let writer = PipelinedGzWriter {
            out,
            level,
            block_size,
            max_wave,
            current: Vec::with_capacity(block_size),
            pending: Vec::with_capacity(max_wave),
            job_tx: Some(job_tx),
            res_rx,
            in_flight: 0,
            wrote_any: false,
        };
        let tar_res = write_tar_with_sync_open(writer, entries, open, open_sync, written);
        match tar_res {
            Ok(writer) => writer.finish(),
            Err(error) => Err(error),
        }
    })
}

/// Validates and indexes every member of a Rustphin `RP` multi-member gzip
/// stream. Rewinds `source` to byte 0 in all cases.
fn probe_rp_gzip(source: &mut dyn ReadSeek) -> io::Result<Option<Vec<(u64, u64)>>> {
    let file_len = match source.seek(io::SeekFrom::End(0)) {
        Ok(len) => len,
        Err(_) => {
            let _ = source.seek(io::SeekFrom::Start(0));
            return Ok(None);
        }
    };
    if file_len < 56 {
        source.seek(io::SeekFrom::Start(0))?;
        return Ok(None);
    }
    let mut members = Vec::new();
    let mut offset = 0u64;
    let mut hdr = [0u8; 20];
    while offset < file_len {
        if members.len() >= RP_MAX_MEMBERS || file_len - offset < 28 {
            source.seek(io::SeekFrom::Start(0))?;
            return Ok(None);
        }
        source.seek(io::SeekFrom::Start(offset))?;
        if source.read_exact(&mut hdr).is_err() {
            source.seek(io::SeekFrom::Start(0))?;
            return Ok(None);
        }
        if hdr[0] != 0x1F
            || hdr[1] != 0x8B
            || hdr[2] != 0x08
            || hdr[3] != 0x04
            || u16::from_le_bytes([hdr[10], hdr[11]]) != 8
            || hdr[12] != b'R'
            || hdr[13] != b'P'
            || u16::from_le_bytes([hdr[14], hdr[15]]) != 4
        {
            source.seek(io::SeekFrom::Start(0))?;
            return Ok(None);
        }
        let bsize = u64::from(u32::from_le_bytes([hdr[16], hdr[17], hdr[18], hdr[19]]));
        let Some(next) = offset.checked_add(bsize) else {
            source.seek(io::SeekFrom::Start(0))?;
            return Ok(None);
        };
        if bsize < 28 || next > file_len {
            source.seek(io::SeekFrom::Start(0))?;
            return Ok(None);
        }
        members.push((offset, bsize));
        offset = next;
    }
    source.seek(io::SeekFrom::Start(0))?;
    if offset == file_len && members.len() >= 2 {
        Ok(Some(members))
    } else {
        Ok(None)
    }
}

/// Decompresses waves of `RP` multi-member gzip blocks in parallel on rayon
/// while verifying each member's CRC32 and `ISIZE` trailer.
struct ParallelGzReader {
    source: Box<dyn ReadSeek>,
    members: Vec<(u64, u64)>,
    next_member: usize,
    threads: usize,
    raw_wave: Vec<u8>,
    ready: VecDeque<Vec<u8>>,
    front_pos: usize,
}

impl ParallelGzReader {
    fn new(source: Box<dyn ReadSeek>, members: Vec<(u64, u64)>, threads: usize) -> Self {
        Self {
            source,
            members,
            next_member: 0,
            threads: threads.max(2),
            raw_wave: Vec::new(),
            ready: VecDeque::new(),
            front_pos: 0,
        }
    }

    fn refill(&mut self) -> io::Result<()> {
        if self.next_member >= self.members.len() {
            return Ok(());
        }
        let start_idx = self.next_member;
        let mut end_idx = start_idx;
        let mut total_compressed = 0u64;
        while end_idx < self.members.len() && (end_idx - start_idx) < self.threads {
            let bsize = self.members[end_idx].1;
            if end_idx > start_idx
                && total_compressed.saturating_add(bsize) > RP_WAVE_MAX_COMPRESSED
            {
                break;
            }
            total_compressed = total_compressed.saturating_add(bsize);
            end_idx += 1;
        }
        let total_len = usize::try_from(total_compressed)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "gzip wave too large"))?;
        self.raw_wave.resize(total_len, 0);
        self.source.read_exact(&mut self.raw_wave[..total_len])?;

        let mut spans: Vec<(usize, usize)> = Vec::with_capacity(end_idx - start_idx);
        let mut cursor = 0usize;
        for &(_, bsize) in &self.members[start_idx..end_idx] {
            let len = bsize as usize;
            spans.push((cursor, cursor + len));
            cursor += len;
        }
        let raw = &self.raw_wave[..total_len];
        let decoded: io::Result<Vec<Vec<u8>>> = spans
            .par_iter()
            .map_init(
                || flate2::Decompress::new(false),
                |decompress, &(s, e)| inflate_rp_gzip_member(decompress, &raw[s..e]),
            )
            .collect();
        self.ready.extend(decoded?);
        self.next_member = end_idx;
        self.front_pos = 0;
        Ok(())
    }
}

fn inflate_rp_gzip_member(
    decompress: &mut flate2::Decompress,
    member: &[u8],
) -> io::Result<Vec<u8>> {
    if member.len() < 28
        || member[0] != 0x1F
        || member[1] != 0x8B
        || member[2] != 0x08
        || member[3] != 0x04
        || u16::from_le_bytes([member[10], member[11]]) != 8
        || member[12] != b'R'
        || member[13] != b'P'
        || u16::from_le_bytes([member[14], member[15]]) != 4
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid gzip member header",
        ));
    }
    let deflate = &member[20..member.len() - 8];
    let trailer = &member[member.len() - 8..];
    let expected_crc = u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
    let expected_isize = u32::from_le_bytes([trailer[4], trailer[5], trailer[6], trailer[7]]);
    let reserve_hint = (expected_isize as usize)
        .min((deflate.len()).saturating_mul(16).max(64 * 1024))
        .min(RP_MEMBER_MAX_UNCOMPRESSED);
    let mut out = Vec::with_capacity(reserve_hint);
    decompress.reset(false);
    let mut in_pos = 0usize;
    loop {
        if out.len() >= RP_MEMBER_MAX_UNCOMPRESSED {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "gzip member exceeds maximum allowed block size",
            ));
        }
        if out.len() == out.capacity() {
            let grow = out
                .len()
                .clamp(16 * 1024, 512 * 1024)
                .min(RP_MEMBER_MAX_UNCOMPRESSED - out.len());
            out.reserve(grow);
        }
        let before_in = in_pos;
        let before_out = out.len();
        let status = decompress
            .decompress_vec(&deflate[in_pos..], &mut out, flate2::FlushDecompress::None)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        in_pos = decompress.total_in() as usize;
        match status {
            flate2::Status::StreamEnd => break,
            flate2::Status::Ok => {}
            flate2::Status::BufError => {
                if in_pos == before_in && out.len() == before_out && out.len() < out.capacity() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "truncated gzip member stream",
                    ));
                }
            }
        }
    }
    if in_pos != deflate.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "trailing bytes inside gzip member",
        ));
    }
    if (out.len() as u32) != expected_isize {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "gzip member size mismatch",
        ));
    }
    let mut crc = flate2::Crc::new();
    crc.update(&out);
    if crc.sum() != expected_crc {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "gzip member CRC32 mismatch",
        ));
    }
    Ok(out)
}

impl Read for ParallelGzReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if let Some(front) = self.ready.front() {
                let avail = front.len() - self.front_pos;
                if avail > 0 {
                    let take = avail.min(buf.len());
                    buf[..take].copy_from_slice(&front[self.front_pos..self.front_pos + take]);
                    self.front_pos += take;
                    if self.front_pos == front.len() {
                        self.ready.pop_front();
                        self.front_pos = 0;
                    }
                    return Ok(take);
                }
                self.ready.pop_front();
                self.front_pos = 0;
            }
            if self.next_member >= self.members.len() {
                return Ok(0);
            }
            self.refill()?;
        }
    }
}

/// Adapts a worker-reused [`flate2::Decompress`] over an in-memory raw deflate
/// slice so large entries stream in L2-hot chunks with zero per-entry decoder
/// or `BufReader` allocations.
struct ReusedDeflateSliceReader<'a> {
    decompress: &'a mut flate2::Decompress,
    raw: &'a [u8],
    pos: usize,
    done: bool,
}

impl Read for ReusedDeflateSliceReader<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.done || out.is_empty() {
            return Ok(0);
        }
        loop {
            let before_in = self.decompress.total_in();
            let before_out = self.decompress.total_out();
            let status = self
                .decompress
                .decompress(&self.raw[self.pos..], out, flate2::FlushDecompress::None)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            let after_in = self.decompress.total_in();
            let after_out = self.decompress.total_out();
            self.pos += (after_in - before_in) as usize;
            let produced = (after_out - before_out) as usize;
            match status {
                flate2::Status::StreamEnd => {
                    self.done = true;
                    return Ok(produced);
                }
                flate2::Status::Ok if produced > 0 => return Ok(produced),
                flate2::Status::Ok => {}
                flate2::Status::BufError if produced > 0 => return Ok(produced),
                flate2::Status::BufError => {
                    if after_in == before_in {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "truncated deflate stream",
                        ));
                    }
                }
            }
        }
    }
}

/// Runs a streaming TAR decompressor on a scoped producer thread using a
/// bounded pool of recycled 256 KiB chunks so decompression overlaps with
/// `tar` entry handling and disk writes.
fn read_tar_threaded<R: Read + Send>(mut decoder: R, visit: Visit<'_>) -> Result<(), ReadError> {
    struct ChannelReader {
        rx: flume::Receiver<io::Result<Vec<u8>>>,
        recycle: flume::Sender<Vec<u8>>,
        current: Option<Vec<u8>>,
        pos: usize,
    }

    impl Read for ChannelReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if buf.is_empty() {
                return Ok(0);
            }
            loop {
                if let Some(chunk) = self.current.as_ref() {
                    let avail = chunk.len() - self.pos;
                    if avail > 0 {
                        let take = avail.min(buf.len());
                        buf[..take].copy_from_slice(&chunk[self.pos..self.pos + take]);
                        self.pos += take;
                        if self.pos == chunk.len()
                            && let Some(mut done) = self.current.take()
                        {
                            done.clear();
                            let _ = self.recycle.try_send(done);
                            self.pos = 0;
                        }
                        return Ok(take);
                    }
                    if let Some(mut done) = self.current.take() {
                        done.clear();
                        let _ = self.recycle.try_send(done);
                        self.pos = 0;
                    }
                }
                match self.rx.recv() {
                    Ok(Ok(chunk)) => {
                        self.current = Some(chunk);
                        self.pos = 0;
                    }
                    Ok(Err(error)) => return Err(error),
                    Err(_) => return Ok(0),
                }
            }
        }
    }

    let (tx, rx) = flume::bounded::<io::Result<Vec<u8>>>(8);
    let (recycle_tx, recycle_rx) = flume::bounded::<Vec<u8>>(10);
    let recycle_producer = recycle_tx.clone();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            loop {
                let mut chunk = recycle_rx
                    .try_recv()
                    .unwrap_or_else(|_| Vec::with_capacity(GZ_FALLBACK_CHUNK));
                chunk.resize(GZ_FALLBACK_CHUNK, 0);
                match decoder.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        chunk.truncate(n);
                        if tx.send(Ok(chunk)).is_err() {
                            break;
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                        chunk.clear();
                        let _ = recycle_producer.try_send(chunk);
                    }
                    Err(error) => {
                        let _ = tx.send(Err(error));
                        break;
                    }
                }
            }
        });
        let reader = ChannelReader {
            rx,
            recycle: recycle_tx,
            current: None,
            pos: 0,
        };
        read_tar(reader, visit)
    })
}

/// The Info-ZIP extended timestamp field's id.
const EXTENDED_TIMESTAMP: u16 = 0x5455;
const ZIP64_EXTRA_ID: u16 = 0x0001;
const ZIP_METHOD_STORED: u16 = 0;
const ZIP_METHOD_DEFLATED: u16 = 8;
const ZIP_FLAG_UTF8: u16 = 0x0800;
const ZIP_DOS_DIR_ATTR: u32 = 0x10;
const ZIP_U32_MAX: u64 = u32::MAX as u64;

struct ZipCentralRecord {
    name: Vec<u8>,
    method: u16,
    dos_time: u16,
    dos_date: u16,
    crc32: u32,
    comp_size: u64,
    uncomp_size: u64,
    local_offset: u64,
    external_attr: u32,
    modified_u32: Option<u32>,
    zip64_sizes: bool,
}

enum ZipWorkItem<'a> {
    Directory {
        name: String,
        entry: &'a Source,
        dos_time: u16,
        dos_date: u16,
        modified_u32: Option<u32>,
    },
    Symlink {
        name: &'a str,
        target: &'a str,
        entry: &'a Source,
        dos_time: u16,
        dos_date: u16,
        modified_u32: Option<u32>,
    },
    File {
        name: &'a str,
        entry: &'a Source,
        dos_time: u16,
        dos_date: u16,
        modified_u32: Option<u32>,
        raw: Option<Vec<u8>>,
    },
}

struct EncodedZipEntry {
    name: Vec<u8>,
    method: u16,
    dos_time: u16,
    dos_date: u16,
    crc32: u32,
    uncomp_size: u64,
    external_attr: u32,
    modified_u32: Option<u32>,
    payload: Vec<u8>,
}

fn encode_zip_item(
    item: ZipWorkItem<'_>,
    compress: &mut flate2::Compress,
    read_buf: &mut Vec<u8>,
    open_sync: Option<SyncOpen<'_>>,
    progress: &mut dyn FnMut(u64),
    stop: &AtomicBool,
) -> io::Result<EncodedZipEntry> {
    match item {
        ZipWorkItem::Directory {
            name,
            entry,
            dos_time,
            dos_date,
            modified_u32,
        } => Ok(EncodedZipEntry {
            name: name.into_bytes(),
            method: ZIP_METHOD_STORED,
            dos_time,
            dos_date,
            crc32: 0,
            uncomp_size: 0,
            external_attr: ((0o040_000 | (entry.mode & 0o7777)) << 16) | ZIP_DOS_DIR_ATTR,
            modified_u32,
            payload: Vec::new(),
        }),
        ZipWorkItem::Symlink {
            name,
            target,
            entry,
            dos_time,
            dos_date,
            modified_u32,
        } => {
            let bytes = target.as_bytes();
            let mut crc = flate2::Crc::new();
            crc.update(bytes);
            Ok(EncodedZipEntry {
                name: name.as_bytes().to_vec(),
                method: ZIP_METHOD_STORED,
                dos_time,
                dos_date,
                crc32: crc.sum(),
                uncomp_size: bytes.len() as u64,
                external_attr: (0o120_000 | (entry.mode & 0o7777)) << 16,
                modified_u32,
                payload: bytes.to_vec(),
            })
        }
        ZipWorkItem::File {
            name,
            entry,
            dos_time,
            dos_date,
            modified_u32,
            raw,
        } => {
            let data: &[u8] = match &raw {
                Some(bytes) => bytes.as_slice(),
                None if entry.size == 0 => &[],
                None => {
                    let Some(sync_open) = open_sync else {
                        return Err(io::Error::other("missing file reader for parallel ZIP"));
                    };
                    if stop.load(Ordering::Relaxed) {
                        return Err(io::Error::other(Stopped));
                    }
                    read_buf.clear();
                    let target = entry.size as usize;
                    let mut reader = sync_open(&entry.path)?.take(entry.size);
                    if target <= 256 * 1024 {
                        read_buf.reserve(target);
                        reader.read_to_end(read_buf)?;
                        progress(read_buf.len() as u64);
                    } else {
                        read_buf.resize(target, 0);
                        let mut pos = 0usize;
                        while pos < target {
                            if stop.load(Ordering::Relaxed) {
                                return Err(io::Error::other(Stopped));
                            }
                            let end = (pos + 64 * 1024).min(target);
                            let n = match reader.read(&mut read_buf[pos..end]) {
                                Ok(0) => break,
                                Ok(n) => n,
                                Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                                    continue;
                                }
                                Err(error) => return Err(error),
                            };
                            pos += n;
                            progress(n as u64);
                        }
                        read_buf.truncate(pos);
                    }
                    read_buf.as_slice()
                }
            };
            let external_attr = (0o100_000 | (entry.mode & 0o7777)) << 16;
            if data.is_empty() {
                return Ok(EncodedZipEntry {
                    name: name.as_bytes().to_vec(),
                    method: ZIP_METHOD_STORED,
                    dos_time,
                    dos_date,
                    crc32: 0,
                    uncomp_size: 0,
                    external_attr,
                    modified_u32,
                    payload: Vec::new(),
                });
            }
            let uncomp_size = data.len() as u64;
            let mut crc = flate2::Crc::new();
            crc.update(data);
            let crc32 = crc.sum();
            let mut payload = Vec::with_capacity((data.len() / 2).max(64) + 64);
            deflate_bytes_append(compress, data, &mut payload)?;
            let (method, payload) = if payload.len() < data.len() {
                (ZIP_METHOD_DEFLATED, payload)
            } else {
                (ZIP_METHOD_STORED, raw.unwrap_or_else(|| read_buf.clone()))
            };
            Ok(EncodedZipEntry {
                name: name.as_bytes().to_vec(),
                method,
                dos_time,
                dos_date,
                crc32,
                uncomp_size,
                external_attr,
                modified_u32,
                payload,
            })
        }
    }
}

struct ZipLocalHeader<'a> {
    name: &'a [u8],
    method: u16,
    dos_time: u16,
    dos_date: u16,
    crc32: u32,
    comp_size: u64,
    uncomp_size: u64,
    modified_u32: Option<u32>,
    zip64_sizes: bool,
}

fn write_zip_local_header<W: Write>(out: &mut W, meta: &ZipLocalHeader<'_>) -> io::Result<u64> {
    let mut extra = [0u8; 29];
    let mut extra_len = 0usize;
    if let Some(secs) = meta.modified_u32 {
        extra[extra_len..extra_len + 2].copy_from_slice(&EXTENDED_TIMESTAMP.to_le_bytes());
        extra[extra_len + 2..extra_len + 4].copy_from_slice(&5u16.to_le_bytes());
        extra[extra_len + 4] = 1;
        extra[extra_len + 5..extra_len + 9].copy_from_slice(&secs.to_le_bytes());
        extra_len += 9;
    }
    if meta.zip64_sizes {
        extra[extra_len..extra_len + 2].copy_from_slice(&ZIP64_EXTRA_ID.to_le_bytes());
        extra[extra_len + 2..extra_len + 4].copy_from_slice(&16u16.to_le_bytes());
        extra[extra_len + 4..extra_len + 12].copy_from_slice(&meta.uncomp_size.to_le_bytes());
        extra[extra_len + 12..extra_len + 20].copy_from_slice(&meta.comp_size.to_le_bytes());
        extra_len += 20;
    }
    let version_needed: u16 = if meta.zip64_sizes { 45 } else { 20 };
    let name_len = u16::try_from(meta.name.len())
        .map_err(|_| io::Error::other("ZIP entry name exceeds 65535 bytes"))?;
    let mut hdr = [0u8; 30];
    hdr[0..4].copy_from_slice(b"PK\x03\x04");
    hdr[4..6].copy_from_slice(&version_needed.to_le_bytes());
    hdr[6..8].copy_from_slice(&ZIP_FLAG_UTF8.to_le_bytes());
    hdr[8..10].copy_from_slice(&meta.method.to_le_bytes());
    hdr[10..12].copy_from_slice(&meta.dos_time.to_le_bytes());
    hdr[12..14].copy_from_slice(&meta.dos_date.to_le_bytes());
    hdr[14..18].copy_from_slice(&meta.crc32.to_le_bytes());
    let comp32 = if meta.zip64_sizes {
        u32::MAX
    } else {
        meta.comp_size as u32
    };
    let uncomp32 = if meta.zip64_sizes {
        u32::MAX
    } else {
        meta.uncomp_size as u32
    };
    hdr[18..22].copy_from_slice(&comp32.to_le_bytes());
    hdr[22..26].copy_from_slice(&uncomp32.to_le_bytes());
    hdr[26..28].copy_from_slice(&name_len.to_le_bytes());
    hdr[28..30].copy_from_slice(&(extra_len as u16).to_le_bytes());
    out.write_all(&hdr)?;
    out.write_all(meta.name)?;
    out.write_all(&extra[..extra_len])?;
    Ok(30 + meta.name.len() as u64 + extra_len as u64)
}

fn write_zip_central_directory<W: Write>(
    out: &mut W,
    records: &[ZipCentralRecord],
    cd_offset: u64,
    force_zip64: bool,
) -> io::Result<()> {
    let mut cd_size = 0u64;
    for rec in records {
        let need_offset64 = force_zip64 || rec.local_offset >= ZIP_U32_MAX;
        let need_sizes64 = rec.zip64_sizes;
        let mut extra = [0u8; 37];
        let mut extra_len = 0usize;
        if let Some(secs) = rec.modified_u32 {
            extra[extra_len..extra_len + 2].copy_from_slice(&EXTENDED_TIMESTAMP.to_le_bytes());
            extra[extra_len + 2..extra_len + 4].copy_from_slice(&5u16.to_le_bytes());
            extra[extra_len + 4] = 1;
            extra[extra_len + 5..extra_len + 9].copy_from_slice(&secs.to_le_bytes());
            extra_len += 9;
        }
        if need_sizes64 || need_offset64 {
            let id_pos = extra_len;
            extra[id_pos..id_pos + 2].copy_from_slice(&ZIP64_EXTRA_ID.to_le_bytes());
            extra_len += 4;
            let payload_start = extra_len;
            if need_sizes64 || rec.uncomp_size >= ZIP_U32_MAX {
                extra[extra_len..extra_len + 8].copy_from_slice(&rec.uncomp_size.to_le_bytes());
                extra_len += 8;
            }
            if need_sizes64 || rec.comp_size >= ZIP_U32_MAX {
                extra[extra_len..extra_len + 8].copy_from_slice(&rec.comp_size.to_le_bytes());
                extra_len += 8;
            }
            if need_offset64 {
                extra[extra_len..extra_len + 8].copy_from_slice(&rec.local_offset.to_le_bytes());
                extra_len += 8;
            }
            let zlen = (extra_len - payload_start) as u16;
            extra[id_pos + 2..id_pos + 4].copy_from_slice(&zlen.to_le_bytes());
        }
        let version_needed: u16 = if need_sizes64 || need_offset64 {
            45
        } else {
            20
        };
        let version_made_by: u16 = (3 << 8) | version_needed;
        let comp32 = if need_sizes64 || rec.comp_size >= ZIP_U32_MAX {
            u32::MAX
        } else {
            rec.comp_size as u32
        };
        let uncomp32 = if need_sizes64 || rec.uncomp_size >= ZIP_U32_MAX {
            u32::MAX
        } else {
            rec.uncomp_size as u32
        };
        let off32 = if need_offset64 {
            u32::MAX
        } else {
            rec.local_offset as u32
        };
        let mut hdr = [0u8; 46];
        hdr[0..4].copy_from_slice(b"PK\x01\x02");
        hdr[4..6].copy_from_slice(&version_made_by.to_le_bytes());
        hdr[6..8].copy_from_slice(&version_needed.to_le_bytes());
        hdr[8..10].copy_from_slice(&ZIP_FLAG_UTF8.to_le_bytes());
        hdr[10..12].copy_from_slice(&rec.method.to_le_bytes());
        hdr[12..14].copy_from_slice(&rec.dos_time.to_le_bytes());
        hdr[14..16].copy_from_slice(&rec.dos_date.to_le_bytes());
        hdr[16..20].copy_from_slice(&rec.crc32.to_le_bytes());
        hdr[20..24].copy_from_slice(&comp32.to_le_bytes());
        hdr[24..28].copy_from_slice(&uncomp32.to_le_bytes());
        hdr[28..30].copy_from_slice(&(rec.name.len() as u16).to_le_bytes());
        hdr[30..32].copy_from_slice(&(extra_len as u16).to_le_bytes());
        hdr[38..42].copy_from_slice(&rec.external_attr.to_le_bytes());
        hdr[42..46].copy_from_slice(&off32.to_le_bytes());
        out.write_all(&hdr)?;
        out.write_all(&rec.name)?;
        out.write_all(&extra[..extra_len])?;
        cd_size += 46 + rec.name.len() as u64 + extra_len as u64;
    }

    let count = records.len() as u64;
    let need_zip64_eocd =
        force_zip64 || count >= 0xFFFF || cd_size >= ZIP_U32_MAX || cd_offset >= ZIP_U32_MAX;
    if need_zip64_eocd {
        let zip64_eocd_offset = cd_offset + cd_size;
        let mut z = [0u8; 56];
        z[0..4].copy_from_slice(b"PK\x06\x06");
        z[4..12].copy_from_slice(&44u64.to_le_bytes());
        z[12..14].copy_from_slice(&((3u16 << 8) | 45).to_le_bytes());
        z[14..16].copy_from_slice(&45u16.to_le_bytes());
        z[24..32].copy_from_slice(&count.to_le_bytes());
        z[32..40].copy_from_slice(&count.to_le_bytes());
        z[40..48].copy_from_slice(&cd_size.to_le_bytes());
        z[48..56].copy_from_slice(&cd_offset.to_le_bytes());
        out.write_all(&z)?;

        let mut loc = [0u8; 20];
        loc[0..4].copy_from_slice(b"PK\x06\x07");
        loc[8..16].copy_from_slice(&zip64_eocd_offset.to_le_bytes());
        loc[16..20].copy_from_slice(&1u32.to_le_bytes());
        out.write_all(&loc)?;
    }

    let mut eocd = [0u8; 22];
    eocd[0..4].copy_from_slice(b"PK\x05\x06");
    let count16 = count.min(0xFFFF) as u16;
    let cd_size32 = cd_size.min(ZIP_U32_MAX) as u32;
    let cd_offset32 = cd_offset.min(ZIP_U32_MAX) as u32;
    eocd[8..10].copy_from_slice(&count16.to_le_bytes());
    eocd[10..12].copy_from_slice(&count16.to_le_bytes());
    eocd[12..16].copy_from_slice(&cd_size32.to_le_bytes());
    eocd[16..20].copy_from_slice(&cd_offset32.to_le_bytes());
    out.write_all(&eocd)?;
    Ok(())
}

/// Counts uncompressed bytes and computes CRC32 while streaming a large ZIP
/// entry through `flate2::write::DeflateEncoder`.
struct ZipStreamHash<W: Write> {
    inner: flate2::write::DeflateEncoder<W>,
    crc: flate2::Crc,
    bytes: u64,
}

impl<W: Write> Write for ZipStreamHash<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.crc.update(&buf[..n]);
        self.bytes = self.bytes.saturating_add(n as u64);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Tracks total bytes written to an underlying `Write + Seek` stream without
/// issuing a `seek` syscall per entry.
struct ByteCounter<'a, W> {
    inner: &'a mut W,
    count: u64,
}

impl<W: Write> Write for ByteCounter<'_, W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.count = self.count.saturating_add(n as u64);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[allow(clippy::too_many_arguments)]
fn write_zip<W: Write + Seek>(
    level: Level,
    out: &mut W,
    entries: &[Source],
    zone: &TimeZone,
    open: Open<'_>,
    open_sync: Option<SyncOpen<'_>>,
    written: Written<'_>,
    left_out: &mut dyn FnMut(&Source, &'static str),
    force_zip64: bool,
) -> io::Result<()> {
    let comp_level = flate2::Compression::new(gzip_level(level));
    let mut time_cache = TimeCache::default();
    let mut offset = out.stream_position()?;
    let mut records: Vec<ZipCentralRecord> = Vec::with_capacity(entries.len());
    let mut buffer = vec![0u8; COPY_BUFFER];
    let mut compress = flate2::Compress::new(comp_level, false);
    let mut comp_buf = Vec::with_capacity(64 * 1024);

    let threads = archive_threads() as usize;
    let total_bytes: u64 = entries
        .iter()
        .filter(|e| e.kind == Kind::File)
        .map(|e| e.size)
        .sum();
    let use_parallel =
        threads > 1 && entries.len() >= 2 && total_bytes >= PARALLEL_ARCHIVE_MIN_BYTES;

    let emit_encoded = |out: &mut W,
                        offset: &mut u64,
                        records: &mut Vec<ZipCentralRecord>,
                        enc: EncodedZipEntry|
     -> io::Result<()> {
        let comp_size = enc.payload.len() as u64;
        let zip64_sizes = force_zip64 || enc.uncomp_size >= ZIP_U32_MAX || comp_size >= ZIP_U32_MAX;
        let local_offset = *offset;
        let hdr_len = write_zip_local_header(
            out,
            &ZipLocalHeader {
                name: &enc.name,
                method: enc.method,
                dos_time: enc.dos_time,
                dos_date: enc.dos_date,
                crc32: enc.crc32,
                comp_size,
                uncomp_size: enc.uncomp_size,
                modified_u32: enc.modified_u32,
                zip64_sizes,
            },
        )?;
        if !enc.payload.is_empty() {
            out.write_all(&enc.payload)?;
        }
        *offset += hdr_len + comp_size;
        records.push(ZipCentralRecord {
            name: enc.name,
            method: enc.method,
            dos_time: enc.dos_time,
            dos_date: enc.dos_date,
            crc32: enc.crc32,
            comp_size,
            uncomp_size: enc.uncomp_size,
            local_offset,
            external_attr: enc.external_attr,
            modified_u32: enc.modified_u32,
            zip64_sizes,
        });
        Ok(())
    };

    let flush_wave = |wave: &mut Vec<ZipWorkItem<'_>>,
                      out: &mut W,
                      offset: &mut u64,
                      records: &mut Vec<ZipCentralRecord>,
                      written: Written<'_>|
     -> io::Result<()> {
        if wave.is_empty() {
            return Ok(());
        }
        let items = std::mem::take(wave);
        let encoded: Vec<EncodedZipEntry> = if let Some(sync_open) = open_sync {
            let worker_count = threads.min(items.len());
            let next_idx = AtomicUsize::new(0);
            let stop = AtomicBool::new(false);
            let (prog_tx, prog_rx) = flume::bounded::<u64>(128);
            let (res_tx, res_rx) =
                flume::bounded::<Vec<(usize, io::Result<EncodedZipEntry>)>>(worker_count);
            let items_ref = &items;
            let next_ref = &next_idx;
            let stop_ref = &stop;
            let mut stopped = false;

            rayon::in_place_scope(|scope| {
                for _ in 0..worker_count {
                    let ptx = prog_tx.clone();
                    let rtx = res_tx.clone();
                    scope.spawn(move |_| {
                        let mut c = flate2::Compress::new(comp_level, false);
                        let mut cbuf = Vec::with_capacity(64 * 1024);
                        let mut local = Vec::new();
                        let mut pending_bytes = 0u64;
                        loop {
                            if stop_ref.load(Ordering::Relaxed) {
                                break;
                            }
                            let idx = next_ref.fetch_add(1, Ordering::Relaxed);
                            let Some(item) = items_ref.get(idx) else {
                                break;
                            };
                            let work = match item {
                                ZipWorkItem::Directory {
                                    name,
                                    entry,
                                    dos_time,
                                    dos_date,
                                    modified_u32,
                                } => ZipWorkItem::Directory {
                                    name: name.clone(),
                                    entry,
                                    dos_time: *dos_time,
                                    dos_date: *dos_date,
                                    modified_u32: *modified_u32,
                                },
                                ZipWorkItem::Symlink {
                                    name,
                                    target,
                                    entry,
                                    dos_time,
                                    dos_date,
                                    modified_u32,
                                } => ZipWorkItem::Symlink {
                                    name,
                                    target,
                                    entry,
                                    dos_time: *dos_time,
                                    dos_date: *dos_date,
                                    modified_u32: *modified_u32,
                                },
                                ZipWorkItem::File {
                                    name,
                                    entry,
                                    dos_time,
                                    dos_date,
                                    modified_u32,
                                    ..
                                } => ZipWorkItem::File {
                                    name,
                                    entry,
                                    dos_time: *dos_time,
                                    dos_date: *dos_date,
                                    modified_u32: *modified_u32,
                                    raw: None,
                                },
                            };
                            let res = encode_zip_item(
                                work,
                                &mut c,
                                &mut cbuf,
                                Some(sync_open),
                                &mut |n| {
                                    pending_bytes += n;
                                    if pending_bytes >= COPY_BUFFER as u64 {
                                        let _ = ptx.try_send(pending_bytes);
                                        pending_bytes = 0;
                                    }
                                },
                                stop_ref,
                            );
                            if res.is_err() {
                                stop_ref.store(true, Ordering::Relaxed);
                            }
                            local.push((idx, res));
                        }
                        if pending_bytes > 0 {
                            let _ = ptx.send(pending_bytes);
                        }
                        let _ = rtx.send(local);
                    });
                }
                drop(prog_tx);
                drop(res_tx);
                while let Ok(bytes) = prog_rx.recv() {
                    if written(bytes).is_break() {
                        stopped = true;
                        stop_ref.store(true, Ordering::Relaxed);
                    }
                }
            });

            if stopped {
                return Err(io::Error::other(Stopped));
            }
            let mut slots: Vec<Option<EncodedZipEntry>> = (0..items.len()).map(|_| None).collect();
            let mut first_err: Option<io::Error> = None;
            for batch in res_rx {
                for (idx, res) in batch {
                    match res {
                        Ok(entry) => slots[idx] = Some(entry),
                        Err(error) if first_err.is_none() => first_err = Some(error),
                        Err(_) => {}
                    }
                }
            }
            if let Some(error) = first_err {
                return Err(error);
            }
            slots.into_iter().flatten().collect()
        } else {
            let stop = AtomicBool::new(false);
            let res: io::Result<Vec<EncodedZipEntry>> = items
                .into_par_iter()
                .map_init(
                    || {
                        (
                            flate2::Compress::new(comp_level, false),
                            Vec::with_capacity(64 * 1024),
                        )
                    },
                    |(c, cbuf), item| encode_zip_item(item, c, cbuf, None, &mut |_| {}, &stop),
                )
                .collect();
            res?
        };
        for enc in encoded {
            emit_encoded(out, offset, records, enc)?;
        }
        Ok(())
    };

    let mut wave: Vec<ZipWorkItem<'_>> = Vec::new();
    let mut wave_bytes = 0u64;
    let stop_unused = AtomicBool::new(false);

    for entry in entries {
        let Ok(name) = std::str::from_utf8(&entry.name) else {
            left_out(entry, "ZIP archives need names that are valid text");
            continue;
        };
        let (dos_time, dos_date) = time_cache.dos_parts(entry.modified, zone);
        let modified_u32 = u32::try_from(entry.modified).ok();
        match &entry.kind {
            Kind::Special => continue,
            Kind::Directory => {
                let dir_name = if name.ends_with('/') {
                    name.to_owned()
                } else {
                    format!("{name}/")
                };
                let item = ZipWorkItem::Directory {
                    name: dir_name,
                    entry,
                    dos_time,
                    dos_date,
                    modified_u32,
                };
                if use_parallel {
                    wave.push(item);
                } else {
                    let enc = encode_zip_item(
                        item,
                        &mut compress,
                        &mut comp_buf,
                        None,
                        &mut |_| {},
                        &stop_unused,
                    )?;
                    emit_encoded(out, &mut offset, &mut records, enc)?;
                }
            }
            Kind::Link(target) => {
                let Ok(target) = std::str::from_utf8(target) else {
                    left_out(entry, "ZIP archives need link targets that are valid text");
                    continue;
                };
                let item = ZipWorkItem::Symlink {
                    name,
                    target,
                    entry,
                    dos_time,
                    dos_date,
                    modified_u32,
                };
                if use_parallel {
                    wave.push(item);
                } else {
                    let enc = encode_zip_item(
                        item,
                        &mut compress,
                        &mut comp_buf,
                        None,
                        &mut |_| {},
                        &stop_unused,
                    )?;
                    emit_encoded(out, &mut offset, &mut records, enc)?;
                }
            }
            Kind::File if !use_parallel || entry.size > PARALLEL_SINGLE_FILE_MAX => {
                if use_parallel {
                    flush_wave(&mut wave, out, &mut offset, &mut records, &mut *written)?;
                    wave_bytes = 0;
                }
                let zip64_sizes = force_zip64 || entry.size >= ZIP_U32_MAX - ZIP64_STREAM_HEADROOM;
                let local_offset = offset;
                let hdr_len = write_zip_local_header(
                    out,
                    &ZipLocalHeader {
                        name: name.as_bytes(),
                        method: ZIP_METHOD_DEFLATED,
                        dos_time,
                        dos_date,
                        crc32: 0,
                        comp_size: 0,
                        uncomp_size: entry.size,
                        modified_u32,
                        zip64_sizes,
                    },
                )?;
                let data_start = offset + hdr_len;
                let (uncomp_size, crc32, comp_size) = {
                    let content = open(&entry.path)?;
                    let mut content = Counted {
                        inner: content.take(entry.size),
                        written: &mut *written,
                    };
                    let counter = ByteCounter {
                        inner: &mut *out,
                        count: 0,
                    };
                    let mut hasher = ZipStreamHash {
                        inner: flate2::write::DeflateEncoder::new(counter, comp_level),
                        crc: flate2::Crc::new(),
                        bytes: 0,
                    };
                    copy_buffered(&mut content, &mut hasher, &mut buffer)?;
                    let ZipStreamHash { inner, crc, bytes } = hasher;
                    let crc32 = crc.sum();
                    let comp_size = inner.finish()?.count;
                    (bytes, crc32, comp_size)
                };
                let end_pos = data_start + comp_size;

                out.seek(io::SeekFrom::Start(local_offset))?;
                let patched_hdr_len = write_zip_local_header(
                    out,
                    &ZipLocalHeader {
                        name: name.as_bytes(),
                        method: ZIP_METHOD_DEFLATED,
                        dos_time,
                        dos_date,
                        crc32,
                        comp_size,
                        uncomp_size,
                        modified_u32,
                        zip64_sizes,
                    },
                )?;
                debug_assert_eq!(patched_hdr_len, hdr_len);
                out.seek(io::SeekFrom::Start(end_pos))?;
                offset = end_pos;
                records.push(ZipCentralRecord {
                    name: name.as_bytes().to_vec(),
                    method: ZIP_METHOD_DEFLATED,
                    dos_time,
                    dos_date,
                    crc32,
                    comp_size,
                    uncomp_size,
                    local_offset,
                    external_attr: (0o100_000 | (entry.mode & 0o7777)) << 16,
                    modified_u32,
                    zip64_sizes,
                });
            }
            Kind::File => {
                let raw = if open_sync.is_some() {
                    None
                } else {
                    let content = open(&entry.path)?;
                    let mut content = Counted {
                        inner: content.take(entry.size),
                        written: &mut *written,
                    };
                    let mut data = Vec::with_capacity(entry.size as usize);
                    copy_buffered(&mut content, &mut data, &mut buffer)?;
                    Some(data)
                };
                let est = raw.as_ref().map_or(entry.size, |d| d.len() as u64);
                wave_bytes = wave_bytes.saturating_add(est);
                wave.push(ZipWorkItem::File {
                    name,
                    entry,
                    dos_time,
                    dos_date,
                    modified_u32,
                    raw,
                });
                if wave_bytes >= PARALLEL_WAVE_MAX_BYTES {
                    flush_wave(&mut wave, out, &mut offset, &mut records, &mut *written)?;
                    wave_bytes = 0;
                }
            }
        }
    }
    flush_wave(&mut wave, out, &mut offset, &mut records, &mut *written)?;
    write_zip_central_directory(out, &records, offset, force_zip64)?;
    out.flush()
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
    open_sync: Option<SyncOpen<'_>>,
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
    let mut sync_wave: Vec<Vec<(ArchiveEntry, Option<&Source>)>> = Vec::new();
    let mut cur_entries: Vec<ArchiveEntry> = Vec::new();
    let mut cur_data: Vec<Vec<u8>> = Vec::new();
    let mut cur_sync: Vec<(ArchiveEntry, Option<&Source>)> = Vec::new();
    let mut cur_bytes = 0u64;
    let mut wave_bytes = 0u64;

    let flush_wave = |archive: &mut ArchiveWriter<&mut W>,
                      wave: &mut Vec<(Vec<ArchiveEntry>, Vec<Vec<u8>>)>,
                      sync_wave: &mut Vec<Vec<(ArchiveEntry, Option<&Source>)>>,
                      written: Written<'_>|
     -> io::Result<()> {
        if let Some(sync_open) = open_sync
            && !sync_wave.is_empty()
        {
            let batch = std::mem::take(sync_wave);
            let stop = AtomicBool::new(false);
            let (prog_tx, prog_rx) = flume::bounded::<u64>(128);
            let (res_tx, res_rx) = flume::bounded::<(usize, io::Result<_>)>(batch.len());
            let stop_ref = &stop;
            let methods_ref = &single_methods;
            let mut stopped = false;

            rayon::in_place_scope(|scope| {
                for (block_idx, block_spec) in batch.into_iter().enumerate() {
                    let ptx = prog_tx.clone();
                    let rtx = res_tx.clone();
                    let methods = Arc::clone(methods_ref);
                    scope.spawn(move |_| {
                        let mut block_entries = Vec::with_capacity(block_spec.len());
                        let mut readers: Vec<SourceReader<Cursor<Vec<u8>>>> =
                            Vec::with_capacity(block_spec.len());
                        let mut pending_bytes = 0u64;
                        let mut err = None;
                        for (mut item, src_opt) in block_spec {
                            if stop_ref.load(Ordering::Relaxed) {
                                err = Some(io::Error::other(Stopped));
                                break;
                            }
                            let data = match src_opt {
                                None => Vec::new(),
                                Some(src) => match sync_open(&src.path) {
                                    Ok(reader) => {
                                        let mut limited = reader.take(src.size);
                                        let mut buf = Vec::with_capacity(src.size as usize);
                                        if let Err(e) = limited.read_to_end(&mut buf) {
                                            err = Some(e);
                                            break;
                                        }
                                        pending_bytes += buf.len() as u64;
                                        if pending_bytes >= COPY_BUFFER as u64 {
                                            let _ = ptx.try_send(pending_bytes);
                                            pending_bytes = 0;
                                        }
                                        buf
                                    }
                                    Err(e) => {
                                        err = Some(e);
                                        break;
                                    }
                                },
                            };
                            if src_opt.is_some() && data.is_empty() {
                                item.has_stream = false;
                            }
                            block_entries.push(item);
                            readers.push(SourceReader::new(Cursor::new(data)));
                        }
                        if pending_bytes > 0 {
                            let _ = ptx.send(pending_bytes);
                        }
                        let prepared = match err {
                            Some(e) => Err(e),
                            None if block_entries.iter().any(|e| e.has_stream) => {
                                prepare_block(methods, block_entries, readers)
                                    .map(Ok)
                                    .map_err(|error| io::Error::other(error.to_string()))
                            }
                            None => Ok(Err(block_entries)),
                        };
                        if prepared.is_err() {
                            stop_ref.store(true, Ordering::Relaxed);
                        }
                        let _ = rtx.send((block_idx, prepared));
                    });
                }
                drop(prog_tx);
                drop(res_tx);
                while let Ok(bytes) = prog_rx.recv() {
                    if written(bytes).is_break() {
                        stopped = true;
                        stop_ref.store(true, Ordering::Relaxed);
                    }
                }
            });

            if stopped {
                return Err(io::Error::other(Stopped));
            }
            let mut results: Vec<(usize, io::Result<_>)> = res_rx.into_iter().collect();
            results.sort_by_key(|(idx, _)| *idx);
            for (_, res) in results {
                match res? {
                    Ok(block) => {
                        archive
                            .push_prepared_block(block)
                            .map_err(|error| io::Error::other(error.to_string()))?;
                    }
                    Err(empty_entries) => {
                        for item in empty_entries {
                            archive
                                .push_archive_entry::<&[u8]>(item, None)
                                .map_err(|error| io::Error::other(error.to_string()))?;
                        }
                    }
                }
            }
            return Ok(());
        }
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
                if open_sync.is_some() {
                    if cur_sync.is_empty() && sync_wave.is_empty() {
                        archive
                            .push_archive_entry::<&[u8]>(item, None)
                            .map_err(|error| io::Error::other(error.to_string()))?;
                    } else {
                        cur_sync.push((item, None));
                    }
                } else if cur_entries.is_empty() && wave.is_empty() {
                    archive
                        .push_archive_entry::<&[u8]>(item, None)
                        .map_err(|error| io::Error::other(error.to_string()))?;
                } else {
                    cur_entries.push(item);
                    cur_data.push(Vec::new());
                }
            }
            Kind::File if entry.size > PARALLEL_SINGLE_FILE_MAX => {
                if open_sync.is_some() {
                    if !cur_sync.is_empty() {
                        if cur_sync.iter().any(|(e, _)| e.has_stream) {
                            sync_wave.push(std::mem::take(&mut cur_sync));
                        } else {
                            flush_wave(&mut archive, &mut wave, &mut sync_wave, &mut *written)?;
                            for (item, _) in std::mem::take(&mut cur_sync) {
                                archive
                                    .push_archive_entry::<&[u8]>(item, None)
                                    .map_err(|error| io::Error::other(error.to_string()))?;
                            }
                        }
                        cur_bytes = 0;
                    }
                } else if !cur_entries.is_empty() {
                    if cur_entries.iter().any(|e| e.has_stream) {
                        wave.push((
                            std::mem::take(&mut cur_entries),
                            std::mem::take(&mut cur_data),
                        ));
                    } else {
                        flush_wave(&mut archive, &mut wave, &mut sync_wave, &mut *written)?;
                        cur_data.clear();
                        for item in std::mem::take(&mut cur_entries) {
                            archive
                                .push_archive_entry::<&[u8]>(item, None)
                                .map_err(|error| io::Error::other(error.to_string()))?;
                        }
                    }
                    cur_bytes = 0;
                }
                flush_wave(&mut archive, &mut wave, &mut sync_wave, &mut *written)?;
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
            Kind::File if open_sync.is_some() => {
                let mut item = seven_z_entry(name, entry)?;
                let src_opt = if entry.size == 0 {
                    item.has_stream = false;
                    None
                } else {
                    Some(entry)
                };
                cur_bytes += entry.size;
                wave_bytes += entry.size;
                cur_sync.push((item, src_opt));
                if cur_bytes >= block_target_bytes {
                    sync_wave.push(std::mem::take(&mut cur_sync));
                    cur_bytes = 0;
                    if wave_bytes >= PARALLEL_WAVE_MAX_BYTES || sync_wave.len() >= threads as usize
                    {
                        flush_wave(&mut archive, &mut wave, &mut sync_wave, &mut *written)?;
                        wave_bytes = 0;
                    }
                }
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
                        flush_wave(&mut archive, &mut wave, &mut sync_wave, &mut *written)?;
                        wave_bytes = 0;
                    }
                }
            }
        }
    }
    if open_sync.is_some() {
        if !cur_sync.is_empty() {
            if cur_sync.iter().any(|(e, _)| e.has_stream) {
                sync_wave.push(cur_sync);
                flush_wave(&mut archive, &mut wave, &mut sync_wave, &mut *written)?;
            } else {
                flush_wave(&mut archive, &mut wave, &mut sync_wave, &mut *written)?;
                for (item, _) in cur_sync {
                    archive
                        .push_archive_entry::<&[u8]>(item, None)
                        .map_err(|error| io::Error::other(error.to_string()))?;
                }
            }
        } else {
            flush_wave(&mut archive, &mut wave, &mut sync_wave, &mut *written)?;
        }
    } else if !cur_entries.is_empty() {
        // Ensure a trailing block containing only directories/empty files (no stream)
        // is pushed directly instead of passing an empty stream block to `prepare_block`.
        if cur_entries.iter().any(|e| e.has_stream) {
            wave.push((cur_entries, cur_data));
            flush_wave(&mut archive, &mut wave, &mut sync_wave, &mut *written)?;
        } else {
            flush_wave(&mut archive, &mut wave, &mut sync_wave, &mut *written)?;
            for item in cur_entries {
                archive
                    .push_archive_entry::<&[u8]>(item, None)
                    .map_err(|error| io::Error::other(error.to_string()))?;
            }
        }
    } else {
        flush_wave(&mut archive, &mut wave, &mut sync_wave, &mut *written)?;
    }
    archive.finish()?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
