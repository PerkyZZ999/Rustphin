//! The libarchive reader against generated fixtures
//! (`tests/fixtures/archives`, see its README). libarchive is C, so these
//! tests do not run under Miri.

use std::{
    io::{self, Cursor, Seek, SeekFrom},
    path::PathBuf,
};

use super::*;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/archives")
        .join(name)
}

/// Every entry of the fixture `name`: its header and content.
fn entries(name: &str, password: Option<&str>) -> Result<Vec<(Header, Vec<u8>)>, ReadError> {
    let file = std::fs::File::open(fixture(name)).unwrap();
    let mut seen = Vec::new();
    read_entries(
        name.as_bytes(),
        Box::new(file),
        password,
        &mut |header, content| {
            let mut bytes = Vec::new();
            content.read_to_end(&mut bytes)?;
            seen.push((header.clone(), bytes));
            Ok(ControlFlow::Continue(()))
        },
    )?;
    Ok(seen)
}

fn names(entries: &[(Header, Vec<u8>)]) -> Vec<String> {
    let mut names: Vec<String> = entries
        .iter()
        .map(|(header, _)| {
            String::from_utf8_lossy(&header.name)
                .trim_end_matches('/')
                .to_owned()
        })
        .collect();
    names.sort();
    names
}

fn content_of<'a>(entries: &'a [(Header, Vec<u8>)], name: &str) -> &'a [u8] {
    &entries
        .iter()
        .find(|(header, _)| header.name == name.as_bytes())
        .unwrap_or_else(|| panic!("no entry {name}"))
        .1
}

#[test]
#[cfg_attr(miri, ignore)]
fn a_cpio_gives_its_folder_files_and_link() {
    let seen = entries("bundle.cpio", None).unwrap();

    assert_eq!(names(&seen), ["link", "notes.txt", "sub", "sub/deep.txt"]);
    assert_eq!(content_of(&seen, "notes.txt"), b"hello\n");
    assert_eq!(content_of(&seen, "sub/deep.txt"), b"deep\n");
    let kind = |name: &str| {
        seen.iter()
            .find(|(header, _)| header.name == name.as_bytes())
            .map(|(header, _)| header.kind.clone())
            .unwrap()
    };
    assert_eq!(kind("sub"), Kind::Directory);
    assert_eq!(kind("notes.txt"), Kind::File);
    assert_eq!(kind("link"), Kind::Link(b"notes.txt".to_vec()));
    let notes = seen.iter().find(|(h, _)| h.name == b"notes.txt").unwrap();
    assert_eq!(notes.0.size, 6);
    assert_eq!(notes.0.mode, Some(0o644));
    assert!(notes.0.modified.is_some());
}

#[test]
#[cfg_attr(miri, ignore)]
fn an_iso_is_read_through_its_gzip_wrapping() {
    let seen = entries("disc.iso.gz", None).unwrap();

    assert!(
        names(&seen).contains(&"notes.txt".to_owned()),
        "{:?}",
        names(&seen)
    );
    assert_eq!(content_of(&seen, "notes.txt"), b"hello\n");
    assert_eq!(content_of(&seen, "sub/deep.txt"), b"deep\n");
    // The disc's own root is not an entry to make.
    assert_eq!(names(&seen), ["notes.txt", "sub", "sub/deep.txt"]);
}

#[test]
#[cfg_attr(miri, ignore)]
fn a_lone_compressed_file_is_one_file_named_after_the_archive() {
    let seen = entries("notes.txt.gz", None).unwrap();

    assert_eq!(names(&seen), ["notes.txt"]);
    assert_eq!(seen[0].0.kind, Kind::File);
    assert_eq!(seen[0].1, b"hello\n");
}

#[test]
#[cfg_attr(miri, ignore)]
fn the_visitor_can_stop_after_any_entry() {
    let file = std::fs::File::open(fixture("bundle.cpio")).unwrap();
    let mut visited = 0;
    read_entries(b"bundle.cpio", Box::new(file), None, &mut |_, _| {
        visited += 1;
        Ok(ControlFlow::Break(()))
    })
    .unwrap();

    assert_eq!(visited, 1);
}

#[test]
#[cfg_attr(miri, ignore)]
fn the_visitors_own_failure_is_kept_apart_from_libarchives() {
    let file = std::fs::File::open(fixture("bundle.cpio")).unwrap();
    let result = read_entries(b"bundle.cpio", Box::new(file), None, &mut |_, _| {
        Err(io::Error::new(io::ErrorKind::StorageFull, "disk full"))
    });

    assert!(
        matches!(&result, Err(ReadError::Io(error)) if error.kind() == io::ErrorKind::StorageFull),
        "{result:?}"
    );
}

/// Content that fails after `good` bytes, as a failing disk would.
struct Failing {
    inner: Cursor<Vec<u8>>,
    good: u64,
}

impl io::Read for Failing {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.inner.position() >= self.good {
            return Err(io::Error::other("the disk went away"));
        }
        let left = usize::try_from(self.good - self.inner.position()).unwrap();
        let take = buffer.len().min(left);
        self.inner.read(&mut buffer[..take])
    }
}

impl Seek for Failing {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.inner.seek(to)
    }
}

#[test]
#[cfg_attr(miri, ignore)]
fn a_failing_source_is_an_io_error_not_damage() {
    let bytes = std::fs::read(fixture("bundle.cpio")).unwrap();
    let source = Failing {
        inner: Cursor::new(bytes),
        good: 0,
    };
    let result = read_entries(b"bundle.cpio", Box::new(source), None, &mut |_, _| {
        Ok(ControlFlow::Continue(()))
    });

    assert!(
        matches!(&result, Err(ReadError::Io(error)) if error.to_string() == "the disk went away"),
        "{result:?}"
    );
}

#[test]
#[cfg_attr(miri, ignore)]
fn something_that_is_no_archive_is_damaged() {
    let result = read_entries(
        b"notes.bin",
        Box::new(Cursor::new(b"\x00\x01 plainly not an archive".to_vec())),
        None,
        &mut |_, _| Ok(ControlFlow::Continue(())),
    );

    assert!(matches!(result, Err(ReadError::Damaged(_))), "{result:?}");
}

/// What [`probe`] says of the fixture `name`, given as content alone (no
/// path), and where it left that content.
fn probed(name: &str) -> (Probe, u64) {
    let mut source = Cursor::new(std::fs::read(fixture(name)).unwrap());
    let verdict = probe(&mut source).unwrap();
    (verdict, source.position())
}

#[test]
#[cfg_attr(miri, ignore)]
fn probe_accepts_what_libarchive_reads_and_sends_the_rest_to_7_zip() {
    assert_eq!(probed("bundle.cpio"), (Probe::Readable, 0));
    assert_eq!(probed("disc.iso.gz"), (Probe::Readable, 0));
    assert_eq!(probed("notes.txt.gz"), (Probe::Readable, 0));
    // 7Z encryption libarchive cannot undo.
    assert_eq!(
        probed("locked.7z"),
        (Probe::Unreadable("it is encrypted".to_owned()), 0)
    );
    assert!(matches!(probed("README.md"), (Probe::Unreadable(_), 0)));
}

#[test]
#[cfg_attr(miri, ignore)]
fn the_reader_gets_the_probed_source_whole() {
    let mut source = Cursor::new(std::fs::read(fixture("bundle.cpio")).unwrap());
    assert_eq!(probe(&mut source).unwrap(), Probe::Readable);
    let mut seen = Vec::new();

    read_entries(
        b"bundle.cpio",
        Box::new(source),
        None,
        &mut |header, content| {
            let mut bytes = Vec::new();
            content.read_to_end(&mut bytes)?;
            seen.push((header.clone(), bytes));
            Ok(ControlFlow::Continue(()))
        },
    )
    .unwrap();

    assert_eq!(seen, entries("bundle.cpio", None).unwrap());
}

#[test]
#[cfg_attr(miri, ignore)]
fn try_read_entries_reads_in_one_pass_and_reports_unreadable_archives() {
    let source = Cursor::new(std::fs::read(fixture("bundle.cpio")).unwrap());
    let mut seen = Vec::new();
    let fallback = try_read_entries(
        b"bundle.cpio",
        Box::new(source),
        None,
        &mut |header, content| {
            let mut bytes = Vec::new();
            content.read_to_end(&mut bytes)?;
            seen.push((header.clone(), bytes));
            Ok(ControlFlow::Continue(()))
        },
    )
    .unwrap();
    assert_eq!(fallback, None);
    assert_eq!(seen, entries("bundle.cpio", None).unwrap());

    let locked = Cursor::new(std::fs::read(fixture("locked.7z")).unwrap());
    let reason = try_read_entries(b"locked.7z", Box::new(locked), None, &mut |_, _| {
        Ok(ControlFlow::Continue(()))
    })
    .unwrap();
    assert_eq!(reason.as_deref(), Some("it is encrypted"));

    let plain = Cursor::new(std::fs::read(fixture("README.md")).unwrap());
    let reason = try_read_entries(b"README.md", Box::new(plain), None, &mut |_, _| {
        Ok(ControlFlow::Continue(()))
    })
    .unwrap();
    assert!(reason.is_some());
}

#[test]
#[cfg_attr(miri, ignore)]
fn a_failing_source_fails_the_probe_rather_than_go_to_7_zip() {
    let bytes = std::fs::read(fixture("bundle.cpio")).unwrap();
    let mut source = Failing {
        inner: Cursor::new(bytes),
        good: 0,
    };

    let result = probe(&mut source);

    assert!(
        matches!(&result, Err(error) if error.to_string() == "the disk went away"),
        "{result:?}"
    );
}

#[test]
#[cfg_attr(miri, ignore)]
fn a_hard_link_is_never_read_as_a_file() {
    // libarchive gives a TAR hard link no file type, only a link name.
    let seen = entries("hardlink.tar", None).unwrap();

    let kinds: Vec<_> = seen
        .iter()
        .map(|(header, content)| (header.name.clone(), header.kind.clone(), content.clone()))
        .collect();
    assert_eq!(
        kinds,
        [
            (b"notes.txt".to_vec(), Kind::File, b"hello\n".to_vec()),
            (b"again.txt".to_vec(), Kind::Special, Vec::new()),
        ]
    );
}

#[test]
#[cfg_attr(miri, ignore)]
fn a_name_libarchive_cannot_convert_to_the_locale_still_arrives_as_its_bytes() {
    // Tests run in the C locale, where libarchive warns that "café"
    // cannot be converted, and still gives the name.
    let seen = entries("pax-cafe.tar", None).unwrap();

    assert_eq!(names(&seen), ["café.txt"]);
    assert_eq!(content_of(&seen, "café.txt"), b"hello\n");
}

#[test]
#[cfg_attr(miri, ignore)]
fn a_damaged_block_between_entries_is_passed_over() {
    // libarchive asks to be called again after a bad TAR header.
    let seen = entries("gap.tar", None).unwrap();

    assert_eq!(names(&seen), ["deep.txt", "notes.txt"]);
    assert_eq!(content_of(&seen, "notes.txt"), b"hello\n");
    assert_eq!(content_of(&seen, "deep.txt"), b"deep\n");
}

#[test]
#[cfg_attr(miri, ignore)]
fn nothing_at_all_is_no_archive() {
    let result = read_entries(
        b"empty",
        Box::new(Cursor::new(Vec::new())),
        None,
        &mut |_, _| Ok(ControlFlow::Continue(())),
    );

    assert!(
        matches!(&result, Err(ReadError::Damaged(message)) if message.contains("Unrecognized")),
        "{result:?}"
    );
}

/// Where `notes.txt`'s content starts in `bundle.cpio`.
const NOTES_AT: usize = 86;

#[test]
#[cfg_attr(miri, ignore)]
fn a_source_failing_inside_an_entry_is_an_io_error() {
    let bytes = std::fs::read(fixture("bundle.cpio")).unwrap();
    assert_eq!(&bytes[NOTES_AT..NOTES_AT + 6], b"hello\n");
    let source = Failing {
        inner: Cursor::new(bytes),
        good: NOTES_AT as u64 + 3,
    };

    let result = read_entries(b"bundle.cpio", Box::new(source), None, &mut |_, content| {
        content.read_to_end(&mut Vec::new())?;
        Ok(ControlFlow::Continue(()))
    });

    assert!(
        matches!(&result, Err(ReadError::Io(error)) if error.to_string() == "the disk went away"),
        "{result:?}"
    );
}

#[test]
#[cfg_attr(miri, ignore)]
fn an_archive_cut_short_inside_an_entry_is_damaged() {
    let bytes = std::fs::read(fixture("bundle.cpio")).unwrap();
    let cut = bytes[..NOTES_AT + 3].to_vec();

    let result = read_entries(
        b"bundle.cpio",
        Box::new(Cursor::new(cut)),
        None,
        &mut |_, content| {
            content.read_to_end(&mut Vec::new())?;
            Ok(ControlFlow::Continue(()))
        },
    );

    assert!(matches!(result, Err(ReadError::Damaged(_))), "{result:?}");
}

#[test]
#[cfg_attr(miri, ignore)]
fn a_compressed_stream_cut_short_is_damaged_in_libarchives_words() {
    let bytes = std::fs::read(fixture("disc.iso.gz")).unwrap();
    let cut = bytes[..bytes.len() / 2].to_vec();

    let result = read_entries(
        b"disc.iso.gz",
        Box::new(Cursor::new(cut)),
        None,
        &mut |_, content| {
            content.read_to_end(&mut Vec::new())?;
            Ok(ControlFlow::Continue(()))
        },
    );

    assert!(
        matches!(&result, Err(ReadError::Damaged(message)) if message.contains("truncated")),
        "{result:?}"
    );
}

#[test]
#[cfg_attr(miri, ignore)]
fn what_is_no_archive_is_probed_unreadable_saying_why() {
    assert_eq!(
        probed("README.md"),
        (Probe::Unreadable("it is not an archive".to_owned()), 0)
    );
}

/// Content that records when it is let go.
struct Watched {
    inner: Cursor<Vec<u8>>,
    dropped: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl io::Read for Watched {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buffer)
    }
}

impl Seek for Watched {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.inner.seek(to)
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        self.dropped
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

#[test]
#[cfg_attr(miri, ignore)]
fn the_content_is_let_go_when_reading_ends() {
    let dropped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let source = Watched {
        inner: Cursor::new(std::fs::read(fixture("bundle.cpio")).unwrap()),
        dropped: std::sync::Arc::clone(&dropped),
    };

    read_entries(b"bundle.cpio", Box::new(source), None, &mut |_, _| {
        Ok(ControlFlow::Continue(()))
    })
    .unwrap();

    assert!(
        dropped.load(std::sync::atomic::Ordering::SeqCst),
        "the archive file would stay open"
    );
}

#[test]
fn only_words_about_a_password_are_password_errors() {
    let wrong = Some("guess");
    let cases: [(&str, Option<&str>, Option<ReadError>); 7] = [
        (
            "Passphrase required for this entry",
            None,
            Some(ReadError::NeedsPassword),
        ),
        (
            "Incorrect passphrase",
            wrong,
            Some(ReadError::WrongPassword),
        ),
        ("Wrong PASSWORD", wrong, Some(ReadError::WrongPassword)),
        ("Encryption is not supported", wrong, None),
        ("Passphrase encryption not supported", wrong, None),
        ("Unsupported passphrase method", None, None),
        ("Truncated input file", None, None),
    ];

    for (message, password, expected) in cases {
        assert_eq!(
            format!("{:?}", password_error(message, password)),
            format!("{expected:?}"),
            "{message}"
        );
    }
}
