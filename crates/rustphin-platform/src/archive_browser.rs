//! Read-only catalogue of an archive's headers. A catalogue owns no open
//! file or temporary extraction and retains paths as bytes.

use std::{
    collections::HashMap,
    fs::File,
    io::{self, Cursor, Read, Seek, SeekFrom},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use rustphin_core::{
    FileInfo,
    archive::{Header, Kind, ReadError, entry_path},
};

use crate::{
    file_read::open_regular,
    libarchive,
    preview::{Text, text_excerpt},
};

const MAX_ROWS: usize = 100_000;
const MAX_PATH_BYTES: usize = 8 * 1024 * 1024;
const MAX_DEPTH: usize = 64;
const MAX_INPUT: u64 = 64 * 1024 * 1024;
const SCAN_TIME: Duration = Duration::from_secs(5);
/// Archives inside archives that one scan may open, each held in memory.
pub const MAX_NESTING: usize = 4;

static SCANNING: AtomicBool = AtomicBool::new(false);

/// One visible row. The member number also identifies duplicate names.
#[derive(Debug)]
pub struct Member {
    /// Stable row number within the catalogue, including implicit folders.
    pub id: usize,
    /// Validated relative path inside the archive.
    pub path: PathBuf,
    /// The kind from the header, or Directory for an implicit parent.
    pub kind: MemberKind,
    /// Declared unpacked size, for regular files only.
    pub size: Option<u64>,
}

/// Displayable archive member types. Links and special files are inert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberKind {
    /// File with a data stream.
    File,
    /// Explicit or implicit folder.
    Directory,
    /// Symbolic link, without its destination.
    Link,
    /// Any other kind, including hard links and devices.
    Special,
}

/// Immediate children of each folder, sorted with folders first.
#[derive(Debug, Default)]
pub struct Catalogue {
    folders: HashMap<PathBuf, Vec<Member>>,
    rows: usize,
    path_bytes: usize,
    omitted: usize,
    source: Option<FileInfo>,
}

impl Catalogue {
    /// Members in a relative folder. An empty path names the root.
    pub fn children(&self, folder: &Path) -> &[Member] {
        self.folders.get(folder).map_or(&[], Vec::as_slice)
    }

    /// Total visible rows, including implicit folders.
    pub fn row_count(&self) -> usize {
        self.rows
    }

    /// Headers omitted because their names cannot be used as member paths.
    pub fn omitted(&self) -> usize {
        self.omitted
    }

    /// The file version whose headers were read.
    pub fn source(&self) -> Option<FileInfo> {
        self.source
    }

    fn add(&mut self, header: Header, size_known: bool) -> io::Result<()> {
        let Ok(path) = entry_path(&header.name) else {
            self.omitted += 1;
            return Ok(());
        };
        if path.components().count() > MAX_DEPTH {
            return Err(io::Error::other(LoadError::Limit));
        }
        if header.kind == Kind::Directory {
            return self.add_folder(&path);
        }
        if let Some(parent) = path.parent() {
            self.add_folder(parent)?;
        }
        // Link destinations are never followed or kept in the catalogue.
        let size = (header.kind == Kind::File && size_known).then_some(header.size);
        let kind = match header.kind {
            Kind::File => MemberKind::File,
            Kind::Directory => MemberKind::Directory,
            Kind::Link(_) => MemberKind::Link,
            Kind::Special => MemberKind::Special,
        };
        self.push(path, kind, size)
    }

    fn add_folder(&mut self, path: &Path) -> io::Result<()> {
        if path.as_os_str().is_empty() || self.folders.contains_key(path) {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            self.add_folder(parent)?;
        }
        self.push(path.to_owned(), MemberKind::Directory, None)?;
        self.folders.insert(path.to_owned(), Vec::new());
        Ok(())
    }

    fn push(&mut self, path: PathBuf, kind: MemberKind, size: Option<u64>) -> io::Result<()> {
        self.path_bytes += path.as_os_str().len();
        if self.rows == MAX_ROWS || self.path_bytes > MAX_PATH_BYTES {
            return Err(io::Error::other(LoadError::Limit));
        }
        let id = self.rows;
        self.rows += 1;
        if let Some(parent) = path.parent() {
            if let Some(rows) = self.folders.get_mut(parent) {
                rows.push(Member {
                    id,
                    path,
                    kind,
                    size,
                });
            } else {
                let key = parent.to_owned();
                self.folders.insert(
                    key,
                    vec![Member {
                        id,
                        path,
                        kind,
                        size,
                    }],
                );
            }
        }
        Ok(())
    }
}

/// Why the archive's catalogue was unavailable.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// Another catalogue is being read in this process.
    #[error("Another archive is still being read. Close this browser and try again.")]
    Busy,
    /// The window asked the worker to stop.
    #[error("Reading the archive was cancelled.")]
    Cancelled,
    /// The archive exceeded the read or catalogue budget.
    #[error("This archive is too large to browse. You can still try Extract from its file menu.")]
    Limit,
    /// The scan did not finish in its time budget.
    #[error("Reading this archive took too long. You can still try Extract from its file menu.")]
    TimedOut,
    /// A password is required before the headers can be read.
    #[error("This archive needs a password. Use Extract to enter it.")]
    Encrypted,
    /// The open file changed while its headers were read.
    #[error("This archive changed while it was being read. Close the browser and reopen it.")]
    Changed,
    /// The selected member is missing or unsuitable for a preview.
    #[error("This member could not be found as a regular file.")]
    MissingMember,
    /// The archives inside archives go deeper than [`MAX_NESTING`].
    #[error("These archives are nested too deeply to browse. Extract the outer archive first.")]
    TooDeep,
    /// The archive repeats the file path requested for preview.
    #[error(
        "This archive has more than one file with this path. Extract it to inspect the contents."
    )]
    AmbiguousMember,
    /// Opening or reading failed, or the format is unsupported.
    #[error("Could not read this archive. Check the file or try Extract from its file menu.")]
    Unreadable,
}

/// Builds a bounded catalogue on the caller's worker thread. Reads only a
/// regular archive, using one built-in reader and no external commands.
///
/// `inner` names archives inside archives: each is a unique regular member
/// of the one before, read into memory (at most 64 MiB) and never unpacked
/// onto the filesystem. The catalogue is of the last one. `expected` refuses
/// an outer file that changed since its own catalogue was read.
pub fn load(
    path: &Path,
    inner: &[PathBuf],
    expected: Option<FileInfo>,
    cancelled: &AtomicBool,
) -> Result<Catalogue, LoadError> {
    let mut catalogue = Catalogue::default();
    catalogue.source = Some(scan(
        path,
        inner,
        cancelled,
        expected,
        |header, size_known, _| catalogue.add(header, size_known),
    )?);
    for rows in catalogue.folders.values_mut() {
        rows.sort_by(|a, b| {
            (a.kind != MemberKind::Directory, a.path.file_name())
                .cmp(&(b.kind != MemberKind::Directory, b.path.file_name()))
        });
    }
    Ok(catalogue)
}

/// Reads a bounded text excerpt from a unique regular member of the archive
/// shown by the browser, inside the archives that `inner` names (see
/// [`load`]). The result lives in memory and no member is unpacked onto the
/// filesystem.
pub fn text_member(
    archive: &Path,
    inner: &[PathBuf],
    member: &Path,
    expected: FileInfo,
    cancelled: &AtomicBool,
) -> Result<Text, LoadError> {
    let mut excerpt = None;
    scan(
        archive,
        inner,
        cancelled,
        Some(expected),
        unique(member, |reader| {
            excerpt = Some(text_excerpt(reader)?);
            Ok(())
        }),
    )?;
    excerpt.ok_or(LoadError::MissingMember)
}

/// A visitor that hands the one regular member at `member` to `read`, and
/// fails if the archive repeats that path.
fn unique<'a>(
    member: &'a Path,
    mut read: impl FnMut(&mut dyn Read) -> io::Result<()> + 'a,
) -> impl FnMut(Header, bool, &mut dyn Read) -> io::Result<()> + 'a {
    let mut found = false;
    move |header, _, reader| {
        if header.kind == Kind::File && entry_path(&header.name).is_ok_and(|path| path == member) {
            if found {
                return Err(io::Error::other(LoadError::AmbiguousMember));
            }
            found = true;
            read(reader)?;
        }
        Ok(())
    }
}

fn scan(
    path: &Path,
    inner: &[PathBuf],
    cancelled: &AtomicBool,
    expected: Option<FileInfo>,
    visit: impl FnMut(Header, bool, &mut dyn Read) -> io::Result<()>,
) -> Result<FileInfo, LoadError> {
    if inner.len() > MAX_NESTING {
        return Err(LoadError::TooDeep);
    }
    if SCANNING.swap(true, Ordering::AcqRel) {
        return Err(LoadError::Busy);
    }
    let _slot = ScanSlot;
    let mut input = BoundedInput {
        file: open_regular(path).map_err(|_| LoadError::Unreadable)?,
        cancelled,
        deadline: Instant::now() + SCAN_TIME,
        remaining: MAX_INPUT,
        ops: 0,
    };
    let before = input.file.metadata().map_err(io_error)?;
    let source = FileInfo::from(&before);
    if expected.is_some_and(|expected| expected != source) {
        return Err(LoadError::Changed);
    }
    let deadline = input.deadline;
    let mut name = path.file_name().map_or(&[][..], OsStrExt::as_bytes);
    let mut held: Option<Vec<u8>> = None;
    for member in inner {
        let mut bytes = None;
        let read = unique(member, |reader| {
            bytes = Some(read_member(reader)?);
            Ok(())
        });
        match held.take() {
            None => browse(name, &mut input, cancelled, deadline, read)?,
            Some(outer) => browse(name, &mut Cursor::new(outer), cancelled, deadline, read)?,
        }
        held = Some(bytes.ok_or(LoadError::MissingMember)?);
        name = member.file_name().map_or(&[][..], OsStrExt::as_bytes);
    }
    match held {
        None => browse(name, &mut input, cancelled, deadline, visit)?,
        Some(bytes) => browse(name, &mut Cursor::new(bytes), cancelled, deadline, visit)?,
    }
    input.check_final().map_err(io_error)?;
    if FileInfo::from(&input.file.metadata().map_err(io_error)?) != source {
        return Err(LoadError::Changed);
    }
    Ok(source)
}

/// Visits the members of one archive, which `input` holds from its start.
fn browse(
    name: &[u8],
    input: &mut (impl Read + Seek + Send),
    cancelled: &AtomicBool,
    deadline: Instant,
    mut visit: impl FnMut(Header, bool, &mut dyn Read) -> io::Result<()>,
) -> Result<(), LoadError> {
    let mut head = [0; 6];
    let header_len = input.read(&mut head).map_err(io_error)?;
    input.rewind().map_err(io_error)?;
    let mut seen = 0;
    let mut ops = 0u64;
    libarchive::browse(
        name,
        &head[..header_len],
        Box::new(input),
        |header, size_known, reader| {
            check_deadline(cancelled, deadline, &mut ops)?;
            seen += 1;
            if seen > MAX_ROWS {
                return Err(io::Error::other(LoadError::Limit));
            }
            visit(header, size_known, reader)
        },
    )
    .map_err(|error| match error {
        ReadError::Io(error) => io_error(error),
        ReadError::NeedsPassword | ReadError::WrongPassword => LoadError::Encrypted,
        ReadError::Damaged(_) => LoadError::Unreadable,
    })
}

/// The whole content of an inner archive, refused above the input budget.
fn read_member(reader: &mut dyn Read) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(MAX_INPUT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_INPUT {
        return Err(io::Error::other(LoadError::Limit));
    }
    Ok(bytes)
}

struct ScanSlot;

impl Drop for ScanSlot {
    fn drop(&mut self) {
        SCANNING.store(false, Ordering::Release);
    }
}

fn io_error(error: io::Error) -> LoadError {
    error
        .downcast::<LoadError>()
        .unwrap_or(LoadError::Unreadable)
}

fn check_deadline(cancelled: &AtomicBool, deadline: Instant, ops: &mut u64) -> io::Result<()> {
    if cancelled.load(Ordering::Relaxed) {
        return Err(io::Error::other(LoadError::Cancelled));
    }
    let op = *ops;
    *ops = op.wrapping_add(1);
    if op & 63 == 0 && Instant::now() >= deadline {
        return Err(io::Error::other(LoadError::TimedOut));
    }
    Ok(())
}

struct BoundedInput<'a> {
    file: File,
    cancelled: &'a AtomicBool,
    deadline: Instant,
    remaining: u64,
    ops: u64,
}

impl BoundedInput<'_> {
    fn check(&mut self) -> io::Result<()> {
        check_deadline(self.cancelled, self.deadline, &mut self.ops)?;
        if self.remaining == 0 {
            return Err(io::Error::other(LoadError::Limit));
        }
        Ok(())
    }

    fn check_final(&self) -> io::Result<()> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(io::Error::other(LoadError::Cancelled));
        }
        if Instant::now() >= self.deadline {
            return Err(io::Error::other(LoadError::TimedOut));
        }
        if self.remaining == 0 {
            return Err(io::Error::other(LoadError::Limit));
        }
        Ok(())
    }
}

impl Read for BoundedInput<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.check()?;
        let len = (buffer.len() as u64).min(self.remaining) as usize;
        let read = self.file.read(&mut buffer[..len])?;
        self.remaining -= read as u64;
        Ok(read)
    }
}

impl Seek for BoundedInput<'_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.check()?;
        self.file.seek(position)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::{io::Cursor, ops::ControlFlow};

    use rustphin_core::archive::{Format, Level, Source, write_archive};

    use super::*;

    #[test]
    fn archive_browser_reads_a_compressed_catalogue_and_synthesizes_byte_named_parents() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("catalogue.tar.gz");
        let contents = b"sample";
        let entries = [b"top/fo\xfflder/readme".as_slice(), b"plain"];
        let entries: Vec<Source> = entries
            .iter()
            .map(|name| Source {
                path: PathBuf::new(),
                name: name.to_vec(),
                kind: Kind::File,
                mode: 0o644,
                modified: 0,
                size: contents.len() as u64,
            })
            .collect();
        write_archive(
            Format::TarGz,
            Level::Normal,
            &mut File::create(&path).unwrap(),
            &entries,
            &|_| Ok(Box::new(Cursor::new(contents))),
            &mut |_| ControlFlow::Continue(()),
            &mut |_, why| panic!("fixture member omitted: {why}"),
        )
        .unwrap();

        let catalogue = load(&path, &[], None, &AtomicBool::new(false)).unwrap();
        let root = catalogue.children(Path::new(""));
        assert_eq!(root[0].path, Path::new("top"));
        assert_eq!(root[0].kind, MemberKind::Directory);
        assert_eq!(root[1].path, Path::new("plain"));
        let nested = &catalogue.children(Path::new("top"))[0];
        assert_eq!(nested.path.as_os_str().as_bytes(), b"top/fo\xfflder");
        let member = &catalogue.children(&nested.path)[0];
        assert_eq!(member.path.file_name().unwrap(), "readme");
        assert_eq!(member.size, Some(contents.len() as u64));
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn archive_browser_omits_names_that_cannot_be_used_as_relative_paths() {
        let mut catalogue = Catalogue::default();
        for name in [b"../outside".as_slice(), b"/absolute"] {
            catalogue
                .add(
                    Header {
                        name: name.to_vec(),
                        kind: Kind::File,
                        size: 0,
                        mode: None,
                        modified: None,
                    },
                    true,
                )
                .unwrap();
        }
        assert_eq!(catalogue.omitted(), 2);
        assert!(catalogue.children(Path::new("")).is_empty());
    }

    #[test]
    fn archive_browser_honors_cancellation_before_reading_the_first_header() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), b"unreadable archive").unwrap();
        assert!(matches!(
            load(file.path(), &[], None, &AtomicBool::new(true)),
            Err(LoadError::Cancelled)
        ));
    }

    fn member_archive(path: &Path, entries: &[(&[u8], &[u8])]) -> FileInfo {
        member_archive_as(Format::Tar, path, entries)
    }

    fn member_archive_as(format: Format, path: &Path, entries: &[(&[u8], &[u8])]) -> FileInfo {
        let sources: Vec<Source> = entries
            .iter()
            .enumerate()
            .map(|(index, (name, data))| Source {
                path: PathBuf::from(index.to_string()),
                name: name.to_vec(),
                kind: Kind::File,
                mode: 0o644,
                modified: 0,
                size: data.len() as u64,
            })
            .collect();
        write_archive(
            format,
            Level::Normal,
            &mut File::create(path).unwrap(),
            &sources,
            &|index| {
                let index: usize = index.to_str().unwrap().parse().unwrap();
                Ok(Box::new(Cursor::new(entries[index].1.to_vec())))
            },
            &mut |_| ControlFlow::Continue(()),
            &mut |_, why| panic!("fixture member omitted: {why}"),
        )
        .unwrap();
        FileInfo::from(&std::fs::metadata(path).unwrap())
    }

    #[test]
    fn archive_member_preview_reads_only_the_requested_text_up_to_the_excerpt_bound() {
        let directory = tempfile::tempdir().unwrap();
        let archive = directory.path().join("sample.tar");
        let mut text = b"chosen\tline\n".to_vec();
        text.extend(std::iter::repeat_n(b'a', crate::preview::TEXT_BYTES));
        let source = member_archive(
            &archive,
            &[(b"notes.txt", b"another member"), (b"dir/notes.txt", &text)],
        );
        let excerpt = text_member(
            &archive,
            &[],
            Path::new("dir/notes.txt"),
            source,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(
            excerpt.lines.first().map(String::as_str),
            Some("chosen  line")
        );
        assert!(excerpt.cut);
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn archive_member_preview_refuses_duplicate_members_and_an_outdated_catalogue() {
        let directory = tempfile::tempdir().unwrap();
        let archive = directory.path().join("sample.tar");
        let member = Path::new("notes.txt");
        let source = member_archive(&archive, &[(b"notes.txt", b"one"), (b"notes.txt", b"two")]);
        let cancelled = AtomicBool::new(false);
        assert!(matches!(
            text_member(&archive, &[], member, source, &cancelled),
            Err(LoadError::AmbiguousMember)
        ));
        member_archive(&archive, &[(b"notes.txt", b"three")]);
        assert!(matches!(
            text_member(&archive, &[], member, source, &cancelled),
            Err(LoadError::Changed)
        ));
    }

    #[test]
    fn archive_browser_lists_and_previews_an_archive_inside_an_archive_in_memory() {
        let directory = tempfile::tempdir().unwrap();
        let innermost = directory.path().join("innermost.tar");
        member_archive(&innermost, &[(b"deep/notes.txt", b"three levels down")]);
        let middle = directory.path().join("middle.zip");
        member_archive_as(
            Format::Zip,
            &middle,
            &[(b"pack/innermost.tar", &std::fs::read(&innermost).unwrap())],
        );
        let outer = directory.path().join("outer.tar");
        let source = member_archive(
            &outer,
            &[
                (b"readme", b"outer member"),
                (b"bundles/middle.zip", &std::fs::read(&middle).unwrap()),
            ],
        );
        std::fs::remove_file(&innermost).unwrap();
        std::fs::remove_file(&middle).unwrap();
        let inner = [
            PathBuf::from("bundles/middle.zip"),
            PathBuf::from("pack/innermost.tar"),
        ];
        let cancelled = AtomicBool::new(false);

        let catalogue = load(&outer, &inner, Some(source), &cancelled).unwrap();
        assert_eq!(catalogue.source(), Some(source));
        let root = catalogue.children(Path::new(""));
        assert_eq!(root.len(), 1);
        assert_eq!(root[0].path, Path::new("deep"));
        let notes = Path::new("deep/notes.txt");
        assert_eq!(catalogue.children(Path::new("deep"))[0].path, notes);
        let excerpt = text_member(&outer, &inner, notes, source, &cancelled).unwrap();
        assert_eq!(
            excerpt.lines.first().map(String::as_str),
            Some("three levels down")
        );
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn archive_browser_refuses_a_missing_or_repeated_inner_archive_and_deep_nesting() {
        let directory = tempfile::tempdir().unwrap();
        let outer = directory.path().join("outer.tar");
        let source = member_archive(&outer, &[(b"a.tar", b"x"), (b"a.tar", b"y")]);
        let cancelled = AtomicBool::new(false);
        let load_inner =
            |inner: &[PathBuf]| load(&outer, inner, Some(source), &cancelled).map(|_| ());
        assert!(matches!(
            load_inner(&[PathBuf::from("a.tar")]),
            Err(LoadError::AmbiguousMember)
        ));
        assert!(matches!(
            load_inner(&[PathBuf::from("b.tar")]),
            Err(LoadError::MissingMember)
        ));
        assert!(matches!(
            load_inner(&vec![PathBuf::from("a.tar"); MAX_NESTING + 1]),
            Err(LoadError::TooDeep)
        ));
    }

    #[test]
    fn archive_browser_sorts_multi_folder_catalogue_and_enforces_deadline_and_cancel() {
        let directory = tempfile::tempdir().unwrap();
        let archive = directory.path().join("many.tar");
        let mut owned_names = Vec::new();
        for dir in (0..10).rev() {
            for file in (0..30).rev() {
                owned_names.push(format!("dir_{dir:02}/file_{file:02}.txt").into_bytes());
            }
        }
        let entries: Vec<(&[u8], &[u8])> = owned_names
            .iter()
            .map(|name| (name.as_slice(), b"x".as_slice()))
            .collect();
        member_archive(&archive, &entries);

        let catalogue = load(&archive, &[], None, &AtomicBool::new(false)).unwrap();
        assert_eq!(catalogue.row_count(), 310);
        let root = catalogue.children(Path::new(""));
        let root_names: Vec<_> = root.iter().map(|m| m.path.to_str().unwrap()).collect();
        let expected_root: Vec<String> = (0..10).map(|d| format!("dir_{d:02}")).collect();
        assert_eq!(root_names, expected_root);
        let first_dir = catalogue.children(Path::new("dir_00"));
        assert_eq!(first_dir.len(), 30);
        let first_names: Vec<_> = first_dir
            .iter()
            .map(|m| m.path.file_name().unwrap().to_str().unwrap())
            .collect();
        let expected_files: Vec<String> = (0..30).map(|f| format!("file_{f:02}.txt")).collect();
        assert_eq!(first_names, expected_files);

        // Throttled deadline still fires on op 0 and cancelled fires immediately.
        let past = Instant::now() - Duration::from_secs(1);
        let mut ops = 0u64;
        let err = check_deadline(&AtomicBool::new(false), past, &mut ops).unwrap_err();
        assert!(matches!(io_error(err), LoadError::TimedOut));
        let err = check_deadline(&AtomicBool::new(true), Instant::now() + SCAN_TIME, &mut ops)
            .unwrap_err();
        assert!(matches!(io_error(err), LoadError::Cancelled));
        // Between throttle intervals, deadline is skipped until op 64.
        let mut ops = 1u64;
        assert!(check_deadline(&AtomicBool::new(false), past, &mut ops).is_ok());
        assert_eq!(ops, 2);
        ops = 64;
        let err = check_deadline(&AtomicBool::new(false), past, &mut ops).unwrap_err();
        assert!(matches!(io_error(err), LoadError::TimedOut));
    }
}
