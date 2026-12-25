use std::{collections::BTreeMap, io::Cursor};

use super::*;

#[test]
fn formats_are_known_by_content_and_tar_streams_also_by_name() {
    assert_eq!(detect(b"a.zip", b"PK\x03\x04rest"), Some(Format::Zip));
    // A ZIP is a ZIP whatever it is called (.odt, .jar, no ending).
    assert_eq!(detect(b"report.odt", b"PK\x03\x04"), Some(Format::Zip));
    assert_eq!(
        detect(b"a.7z", b"7z\xBC\xAF\x27\x1Cxx"),
        Some(Format::SevenZ)
    );
    assert_eq!(detect(b"a.tar.gz", &[0x1F, 0x8B, 8]), Some(Format::TarGz));
    assert_eq!(detect(b"a.TGZ", &[0x1F, 0x8B, 8]), Some(Format::TarGz));
    // A lone compressed file is not a TAR: the foreign reader takes it.
    assert_eq!(detect(b"notes.txt.gz", &[0x1F, 0x8B, 8]), None);
    // A name that lies about the content is not believed.
    assert_eq!(detect(b"a.tar.xz", &[0x1F, 0x8B, 8]), None);
    let mut tar = vec![0; 512];
    tar[257..262].copy_from_slice(b"ustar");
    assert_eq!(detect(b"anything", &tar), Some(Format::Tar));
    assert_eq!(detect(b"a.rar", b"Rar!\x1A\x07"), None);
}

#[test]
fn the_folder_name_drops_the_whole_archive_ending() {
    assert_eq!(stem(b"photos.tar.gz"), b"photos");
    assert_eq!(stem(b"Backup.ZIP"), b"Backup");
    assert_eq!(stem(b"v1.2.tgz"), b"v1.2");
    assert_eq!(stem(b"plain"), b"plain");
    // A name that is only an ending keeps it.
    assert_eq!(stem(b".zip"), b".zip");
}

#[test]
fn entry_names_cannot_leave_the_destination() {
    assert_eq!(entry_path(b"a/./b/c.txt"), Ok(PathBuf::from("a/b/c.txt")));
    assert_eq!(entry_path(b"dir/"), Ok(PathBuf::from("dir")));
    assert!(entry_path(b"../evil").is_err());
    assert!(entry_path(b"a/../../evil").is_err());
    assert!(entry_path(b"/etc/passwd").is_err());
    assert!(entry_path(b"a\0b").is_err());
    assert!(entry_path(b"./").is_err());
    // Bytes that are not text are a name like any other.
    assert_eq!(
        entry_path(b"caf\xe9"),
        Ok(PathBuf::from(OsStr::from_bytes(b"caf\xe9")))
    );
}

#[test]
fn links_must_point_inside_the_destination() {
    let entry = Path::new("a/b/link");
    assert!(link_stays_inside(entry, b"../c.txt"));
    assert!(link_stays_inside(entry, b"../../top.txt"));
    assert!(!link_stays_inside(entry, b"../../../outside"));
    assert!(!link_stays_inside(entry, b"/etc/passwd"));
    assert!(!link_stays_inside(Path::new("link"), b".."));
    assert!(link_stays_inside(Path::new("link"), b"./x/y"));
    // A name before `..` may be a link the archive makes (W-133).
    assert!(!link_stays_inside(Path::new("link"), b"./x/../y"));
    assert!(!link_stays_inside(entry, b"l/../.."));
    assert!(!link_stays_inside(Path::new("link"), b""));
}

/// Five hours behind UTC, as Toronto is in winter.
fn five_hours_behind() -> TimeZone {
    TimeZone::fixed(jiff::tz::offset(-5))
}

/// 2023-11-14 22:13:20 UTC: the time `sample` gives every entry.
const SAMPLE_TIME: i64 = 1_700_000_000;

fn zip_of_sample(zone: &TimeZone) -> Vec<u8> {
    let (_dir, entries) = sample();
    let open: Open<'_> = &|path| Ok(Box::new(std::fs::File::open(path)?));
    let mut out = Cursor::new(Vec::new());
    write_zip(
        Level::Fast,
        &mut out,
        &entries,
        zone,
        open,
        None,
        &mut |_| ControlFlow::Continue(()),
        &mut |_, reason| panic!("left out: {reason}"),
        false,
    )
    .unwrap();
    out.into_inner()
}

fn zip_modified(bytes: Vec<u8>, name: &[u8], zone: &TimeZone) -> Option<i64> {
    let mut modified = None;
    read_zip(
        Box::new(Cursor::new(bytes)),
        None,
        zone,
        &mut |_, _| ControlFlow::Continue(()),
        &mut |header, _| {
            if header.name == name {
                modified = header.modified;
            }
            Ok(ControlFlow::Continue(()))
        },
    )
    .unwrap();
    modified
}

#[test]
fn zip_times_are_written_in_local_time_with_the_exact_time_beside_them() {
    // Other programs show a ZIP's plain time as it is, as local time; the
    // extended stamp beside it holds the exact moment.
    let bytes = zip_of_sample(&five_hours_behind());
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let file = archive.by_name("top/a.txt").unwrap();
    let time = file.last_modified().unwrap();
    assert_eq!(
        (
            time.year(),
            time.month(),
            time.day(),
            time.hour(),
            time.minute()
        ),
        (2023, 11, 14, 17, 13)
    );
    let stamp = file.extra_data_fields().find_map(|field| match field {
        zip::extra_fields::ExtraField::ExtendedTimestamp(stamp) => stamp.mod_time(),
        _ => None,
    });
    assert_eq!(stamp, Some(1_700_000_000));
}

#[test]
fn a_zip_time_is_read_from_its_exact_stamp_or_else_as_local_time() {
    // With the stamp, the reader's own zone does not matter.
    let bytes = zip_of_sample(&five_hours_behind());
    let far_east = TimeZone::fixed(jiff::tz::offset(9));
    assert_eq!(
        zip_modified(bytes, b"top/a.txt", &far_east),
        Some(SAMPLE_TIME)
    );
    // Without one, as most Windows tools write them, the plain time is local.
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let time = zip::DateTime::from_date_and_time(2023, 11, 14, 17, 13, 20).unwrap();
    out.start_file(
        "plain.txt",
        zip::write::SimpleFileOptions::default().last_modified_time(time),
    )
    .unwrap();
    out.write_all(b"plain").unwrap();
    let bytes = out.finish().unwrap().into_inner();
    assert_eq!(
        zip_modified(bytes, b"plain.txt", &five_hours_behind()),
        Some(SAMPLE_TIME)
    );
}

/// 300,000 bytes that vary, so a reader that drops, repeats or reorders
/// a block is caught.
fn big_content() -> Vec<u8> {
    (0..300_000u32).map(|n| (n * 31 % 251) as u8).collect()
}

/// Files to write: name → content; folders end in `/`.
fn sample() -> (tempfile::TempDir, Vec<Source>) {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str, content: &[u8]| {
        let path = dir.path().join(name.replace('/', "_"));
        std::fs::write(&path, content).unwrap();
        Source {
            path,
            name: name.as_bytes().to_vec(),
            kind: Kind::File,
            mode: 0o640,
            modified: SAMPLE_TIME,
            size: content.len() as u64,
        }
    };
    let entries = vec![
        Source {
            path: dir.path().to_path_buf(),
            name: b"top".to_vec(),
            kind: Kind::Directory,
            mode: 0o750,
            modified: SAMPLE_TIME,
            size: 0,
        },
        file("top/a.txt", b"alpha"),
        file("top/big.bin", &big_content()),
    ];
    (dir, entries)
}

fn read_back(format: Format, bytes: Vec<u8>) -> BTreeMap<Vec<u8>, (Kind, Vec<u8>, Option<u32>)> {
    let mut found = BTreeMap::new();
    read_entries(
        format,
        Path::new("test"),
        Box::new(Cursor::new(bytes)),
        None,
        &NoForeignReader,
        &mut |_, _| ControlFlow::Continue(()),
        &mut |header, content| {
            let mut data = Vec::new();
            content.read_to_end(&mut data)?;
            let name = header
                .name
                .strip_suffix(b"/")
                .unwrap_or(&header.name)
                .to_vec();
            found.insert(name, (header.kind.clone(), data, header.mode));
            Ok(ControlFlow::Continue(()))
        },
    )
    .unwrap();
    found
}

#[test]
fn every_format_rustphin_makes_reads_back_the_same() {
    let (_dir, entries) = sample();
    let open: Open<'_> = &|path| Ok(Box::new(std::fs::File::open(path)?));
    for format in [
        Format::Zip,
        Format::Tar,
        Format::TarGz,
        Format::TarXz,
        Format::TarZst,
        Format::SevenZ,
    ] {
        let mut out = Cursor::new(Vec::new());
        let mut bytes_seen = 0;
        write_archive(
            format,
            Level::Fast,
            &mut out,
            &entries,
            open,
            &mut |bytes| {
                bytes_seen += bytes;
                ControlFlow::Continue(())
            },
            &mut |_, reason| panic!("left out: {reason}"),
        )
        .unwrap();
        assert_eq!(bytes_seen, 300_005, "{format:?} reports every byte");
        let found = read_back(format, out.into_inner());
        assert_eq!(found.len(), 3, "{format:?}: {:?}", found.keys());
        assert_eq!(found[&b"top/a.txt".to_vec()].1, b"alpha", "{format:?}");
        assert!(
            found[&b"top/big.bin".to_vec()].1 == big_content(),
            "{format:?}: big.bin differs"
        );
        assert_eq!(found[&b"top".to_vec()].0, Kind::Directory, "{format:?}");
        assert_eq!(
            found[&b"top/a.txt".to_vec()].2,
            Some(0o640),
            "{format:?} keeps modes"
        );
    }
}

#[test]
fn stopping_while_writing_is_reported_as_stopped() {
    let (_dir, entries) = sample();
    let open: Open<'_> = &|path| Ok(Box::new(std::fs::File::open(path)?));
    let mut out = Cursor::new(Vec::new());
    let error = write_archive(
        Format::TarGz,
        Level::Fast,
        &mut out,
        &entries,
        open,
        &mut |_| ControlFlow::Break(()),
        &mut |_, _| {},
    )
    .unwrap_err();
    assert!(is_stopped(&error), "{error}");
}

#[test]
fn names_a_format_cannot_hold_are_left_out_with_a_reason() {
    let (_dir, mut entries) = sample();
    entries[1].name = b"top/caf\xe9.txt".to_vec();
    let open: Open<'_> = &|path| Ok(Box::new(std::fs::File::open(path)?));
    let mut left = Vec::new();
    let mut out = Cursor::new(Vec::new());
    write_archive(
        Format::Zip,
        Level::Fast,
        &mut out,
        &entries,
        open,
        &mut |_| ControlFlow::Continue(()),
        &mut |entry, reason| left.push((entry.name.clone(), reason)),
    )
    .unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].0, b"top/caf\xe9.txt");
    // TAR keeps the same name as bytes.
    let mut out = Cursor::new(Vec::new());
    write_archive(
        Format::Tar,
        Level::Fast,
        &mut out,
        &entries,
        open,
        &mut |_| ControlFlow::Continue(()),
        &mut |_, reason| panic!("left out: {reason}"),
    )
    .unwrap();
    assert!(read_back(Format::Tar, out.into_inner()).contains_key(b"top/caf\xe9.txt".as_slice()));
}

/// The sample written as `format`.
fn sample_as(format: Format) -> Vec<u8> {
    let (_dir, entries) = sample();
    let open: Open<'_> = &|path| Ok(Box::new(std::fs::File::open(path)?));
    let mut out = Cursor::new(Vec::new());
    write_archive(
        format,
        Level::Fast,
        &mut out,
        &entries,
        open,
        &mut |_| ControlFlow::Continue(()),
        &mut |_, reason| panic!("left out: {reason}"),
    )
    .unwrap();
    out.into_inner()
}

/// Reads `bytes` as `format` to the end of every entry's content.
fn read_all(format: Format, bytes: Vec<u8>) -> Result<(), ReadError> {
    read_entries(
        format,
        Path::new("test"),
        Box::new(Cursor::new(bytes)),
        None,
        &NoForeignReader,
        &mut |_, _| ControlFlow::Continue(()),
        &mut |_, content| {
            io::copy(content, &mut io::sink())?;
            Ok(ControlFlow::Continue(()))
        },
    )
}

#[test]
fn a_tar_bz2_is_read() {
    // Rustphin does not write bzip2, so this one is made here.
    let mut tar = tar::Builder::new(bzip2::write::BzEncoder::new(
        Vec::new(),
        bzip2::Compression::fast(),
    ));
    let mut header = tar::Header::new_gnu();
    header.set_size(5);
    header.set_mode(0o640);
    header.set_cksum();
    tar.append_data(&mut header, "top/a.txt", &b"alpha"[..])
        .unwrap();
    let bytes = tar.into_inner().unwrap().finish().unwrap();

    let found = read_back(Format::TarBz2, bytes);

    assert_eq!(
        found[&b"top/a.txt".to_vec()],
        (Kind::File, b"alpha".to_vec(), Some(0o640))
    );
}

#[test]
fn a_damaged_7z_says_so() {
    let mut bytes = sample_as(Format::SevenZ);
    bytes.truncate(bytes.len() / 2);

    let result = read_all(Format::SevenZ, bytes);

    assert!(matches!(result, Err(ReadError::Damaged(_))), "{result:?}");
}

#[test]
fn a_damaged_tar_xz_says_so() {
    let mut bytes = sample_as(Format::TarXz);
    bytes.truncate(bytes.len() / 2);

    let result = read_all(Format::TarXz, bytes);

    assert!(matches!(result, Err(ReadError::Damaged(_))), "{result:?}");
}

#[test]
fn a_damaged_archive_says_so() {
    let mut bytes = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(Cursor::new(&mut bytes));
        zip.start_file("a.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&[1; 1000]).unwrap();
        zip.finish().unwrap();
    }
    bytes.truncate(bytes.len() / 2);
    let result = read_entries(
        Format::Zip,
        Path::new("test.zip"),
        Box::new(Cursor::new(bytes)),
        None,
        &NoForeignReader,
        &mut |_, _| ControlFlow::Continue(()),
        &mut |_, _| Ok(ControlFlow::Continue(())),
    );
    assert!(matches!(result, Err(ReadError::Damaged(_))));
}

#[test]
fn an_encrypted_zip_asks_for_its_password_and_refuses_a_wrong_one() {
    let mut bytes = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(Cursor::new(&mut bytes));
        let options = zip::write::SimpleFileOptions::default()
            .with_aes_encryption(zip::AesMode::Aes256, "right horse");
        zip.start_file("secret.txt", options).unwrap();
        zip.write_all(b"hidden").unwrap();
        zip.finish().unwrap();
    }
    let read = |password: Option<&str>| {
        let mut content = Vec::new();
        let result = read_entries(
            Format::Zip,
            Path::new("test.zip"),
            Box::new(Cursor::new(bytes.clone())),
            password,
            &NoForeignReader,
            &mut |_, _| ControlFlow::Continue(()),
            &mut |_, data| {
                data.read_to_end(&mut content)?;
                Ok(ControlFlow::Continue(()))
            },
        );
        (result, content)
    };
    assert!(matches!(read(None).0, Err(ReadError::NeedsPassword)));
    assert!(matches!(
        read(Some("wrong")).0,
        Err(ReadError::WrongPassword)
    ));
    let (result, content) = read(Some("right horse"));
    assert!(result.is_ok());
    assert_eq!(content, b"hidden");
}

#[test]
fn only_the_formats_rustphin_writes_are_offered_for_compressing() {
    for format in [
        Format::Zip,
        Format::TarGz,
        Format::TarXz,
        Format::TarZst,
        Format::SevenZ,
    ] {
        assert!(format.writable(), "{format:?}");
    }
    for format in [Format::Tar, Format::TarBz2, Format::Foreign] {
        assert!(!format.writable(), "{format:?}");
    }
}

#[test]
fn a_name_starting_with_its_only_dot_is_extracted_into_a_folder_of_that_name() {
    assert_eq!(folder_stem(b".bashrc"), b".bashrc");
    assert_eq!(folder_stem(b"disc.iso"), b"disc");
    assert_eq!(folder_stem(b"notes.txt.gz"), b"notes.txt");
}

#[test]
fn without_a_foreign_reader_a_foreign_archive_is_refused_unread() {
    let mut visited = 0;
    let result = read_entries(
        Format::Foreign,
        Path::new("film.rar"),
        Box::new(Cursor::new(b"Rar!\x1a\x07\x00".to_vec())),
        None,
        &NoForeignReader,
        &mut |_, _| ControlFlow::Continue(()),
        &mut |_, _| {
            visited += 1;
            Ok(ControlFlow::Continue(()))
        },
    );
    assert!(
        matches!(&result, Err(ReadError::Damaged(message)) if message == "no reader for this format is available"),
        "{result:?}"
    );
    assert_eq!(visited, 0);
    assert!(!NoForeignReader.reads_any());
}

#[test]
fn seek_buf_reader_serves_in_window_start_seeks_without_rereading() {
    use std::io::SeekFrom;

    struct CountingCursor {
        inner: Cursor<Vec<u8>>,
        reads: usize,
        seeks: usize,
    }

    impl Read for CountingCursor {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.reads += 1;
            self.inner.read(buf)
        }
    }

    impl Seek for CountingCursor {
        fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
            self.seeks += 1;
            self.inner.seek(pos)
        }
    }

    let data: Vec<u8> = (0..12_000).map(|i| (i % 251) as u8).collect();
    let mut reader = SeekBufReader::with_capacity(
        4096,
        CountingCursor {
            inner: Cursor::new(data.clone()),
            reads: 0,
            seeks: 0,
        },
    );

    // Read a slice near the start, then seek forward and backward inside the
    // 4 KiB window: only a single underlying read should occur.
    let mut chunk = [0u8; 32];
    reader.read_exact(&mut chunk).unwrap();
    assert_eq!(&chunk, &data[0..32]);

    reader.seek(SeekFrom::Start(2000)).unwrap();
    reader.read_exact(&mut chunk).unwrap();
    assert_eq!(&chunk, &data[2000..2032]);

    reader.seek(SeekFrom::Start(500)).unwrap();
    reader.read_exact(&mut chunk).unwrap();
    assert_eq!(&chunk, &data[500..532]);
    assert_eq!(reader.inner.reads, 1);

    // SeekFrom::End resolves length and reads tail accurately.
    reader.seek(SeekFrom::End(-64)).unwrap();
    let mut tail = [0u8; 64];
    reader.read_exact(&mut tail).unwrap();
    assert_eq!(&tail, &data[data.len() - 64..]);

    // Large read exceeding buffer capacity bypasses the buffer cleanly.
    reader.seek(SeekFrom::Start(100)).unwrap();
    let mut big = vec![0u8; 5000];
    reader.read_exact(&mut big).unwrap();
    assert_eq!(&big, &data[100..5100]);
}

#[test]
fn parallel_targz_zip_and_sevenz_round_trip_above_parallel_thresholds() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("sub");
    std::fs::create_dir(&sub).unwrap();

    // Exceed both PARALLEL_ARCHIVE_MIN_BYTES (256 KiB) and MT_ENCODE_THRESHOLD (1 MiB)
    // so ParallelGzWriter, parallel ZipWriter::merge_archive, and parallel solid-block
    // SevenZ all exercise their multi-threaded code paths.
    let mut expected: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let mut sources: Vec<Source> = Vec::new();
    sources.push(Source {
        path: sub.clone(),
        name: b"sub".to_vec(),
        kind: Kind::Directory,
        mode: 0o755,
        modified: 1_700_000_000,
        size: 0,
    });
    for i in 0..20usize {
        let payload: Vec<u8> = if i == 0 {
            // Include an empty file to verify has_stream=false handling in 7Z.
            Vec::new()
        } else {
            (0..64 * 1024usize)
                .map(|j| ((i.wrapping_mul(31) ^ j.wrapping_mul(17)) & 0xff) as u8)
                .collect()
        };
        let rel = format!("sub/file_{i:02}.bin");
        let full = dir.path().join(&rel);
        std::fs::write(&full, &payload).unwrap();
        sources.push(Source {
            path: full,
            name: rel.as_bytes().to_vec(),
            kind: Kind::File,
            mode: 0o644,
            modified: 1_700_000_000 + i as i64,
            size: payload.len() as u64,
        });
        expected.push((rel.into_bytes(), payload));
    }

    for format in [Format::TarGz, Format::Zip, Format::SevenZ] {
        let mut out = Cursor::new(Vec::new());
        let mut left_out_count = 0usize;
        write_archive(
            format,
            Level::Normal,
            &mut out,
            &sources,
            &|path| Ok(Box::new(std::fs::File::open(path)?)),
            &mut |_| ControlFlow::Continue(()),
            &mut |_, _| left_out_count += 1,
        )
        .unwrap();
        assert_eq!(left_out_count, 0, "format={format:?}");

        let bytes = out.into_inner();
        let mut got: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
        read_entries(
            format,
            Path::new("test"),
            Box::new(Cursor::new(bytes)),
            None,
            &NoForeignReader,
            &mut |_, _| ControlFlow::Continue(()),
            &mut |header, content| {
                if header.kind == Kind::File {
                    let mut buf = Vec::new();
                    content.read_to_end(&mut buf)?;
                    got.push((header.name.clone(), buf));
                }
                Ok(ControlFlow::Continue(()))
            },
        )
        .unwrap();
        assert_eq!(got.len(), expected.len(), "format={format:?}");
        if format == Format::SevenZ {
            // 7Z separates streamless (0-byte) files from solid stream blocks on read.
            got.sort_by(|a, b| a.0.cmp(&b.0));
        }
        for ((exp_name, exp_data), (got_name, got_data)) in expected.iter().zip(got.iter()) {
            assert_eq!(got_name, exp_name, "format={format:?}");
            assert_eq!(got_data, exp_data, "format={format:?}");
        }
    }
}

fn pseudo_random(seed: u64, len: usize) -> Vec<u8> {
    let mut x = seed;
    (0..len)
        .map(|_| {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (x >> 33) as u8
        })
        .collect()
}

struct MemPread(Vec<u8>);

impl Pread for MemPread {
    fn len(&self) -> u64 {
        self.0.len() as u64
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let start = usize::try_from(offset).unwrap_or(self.0.len());
        if start >= self.0.len() {
            return Ok(0);
        }
        let take = buf.len().min(self.0.len() - start);
        buf[..take].copy_from_slice(&self.0[start..start + take]);
        Ok(take)
    }
}

#[test]
fn direct_zip_writer_round_trips_modes_mtimes_symlinks_empty_incompressible_and_large_files() {
    let dir = tempfile::tempdir().unwrap();
    let incomp_small = pseudo_random(1, 2048);
    let incomp_big = pseudo_random(2, 128 * 1024);
    let large_payload: Vec<u8> = (0..(9 * 1024 * 1024usize))
        .map(|i| ((i.wrapping_mul(17) ^ (i >> 8)) & 0xff) as u8)
        .collect();
    let make_file = |rel: &[u8], data: &[u8], mode: u32, modified: i64| {
        let safe = format!("f_{}", modified);
        let p = dir.path().join(safe);
        std::fs::write(&p, data).unwrap();
        Source {
            path: p,
            name: rel.to_vec(),
            kind: Kind::File,
            mode,
            modified,
            size: data.len() as u64,
        }
    };
    let entries = vec![
        Source {
            path: dir.path().to_path_buf(),
            name: b"pkg".to_vec(),
            kind: Kind::Directory,
            mode: 0o750,
            modified: SAMPLE_TIME,
            size: 0,
        },
        make_file(b"pkg/empty.txt", &[], 0o644, SAMPLE_TIME + 1),
        make_file(
            b"pkg/run.sh",
            b"#!/bin/sh\necho hi\n",
            0o755,
            SAMPLE_TIME + 2,
        ),
        make_file(b"pkg/rand_small.bin", &incomp_small, 0o640, SAMPLE_TIME + 3),
        make_file(b"pkg/rand_big.bin", &incomp_big, 0o640, SAMPLE_TIME + 4),
        make_file(
            b"pkg/utf8-caf\xc3\xa9.txt",
            b"coffee",
            0o644,
            SAMPLE_TIME + 5,
        ),
        make_file(b"pkg/large.bin", &large_payload, 0o644, SAMPLE_TIME + 6),
        Source {
            path: dir.path().join("sym"),
            name: b"pkg/sym".to_vec(),
            kind: Kind::Link(b"run.sh".to_vec()),
            mode: 0o777,
            modified: SAMPLE_TIME + 7,
            size: 0,
        },
        make_file(b"pkg/bad-\xff.txt", b"skip", 0o644, SAMPLE_TIME + 8),
        Source {
            path: dir.path().join("bad_sym"),
            name: b"pkg/bad_sym".to_vec(),
            kind: Kind::Link(b"target-\xff".to_vec()),
            mode: 0o777,
            modified: SAMPLE_TIME,
            size: 0,
        },
    ];

    let mut out = Cursor::new(Vec::new());
    let mut left_out = Vec::new();
    let sync_open: SyncOpen<'_> = &|path| Ok(Box::new(std::fs::File::open(path)?));
    write_zip(
        Level::Normal,
        &mut out,
        &entries,
        &five_hours_behind(),
        &|path| Ok(Box::new(std::fs::File::open(path)?)),
        Some(sync_open),
        &mut |_| ControlFlow::Continue(()),
        &mut |src, reason| left_out.push((src.name.clone(), reason)),
        false,
    )
    .unwrap();
    assert_eq!(left_out.len(), 2);
    assert_eq!(left_out[0].0, b"pkg/bad-\xff.txt");
    assert_eq!(left_out[0].1, "ZIP archives need names that are valid text");
    assert_eq!(left_out[1].0, b"pkg/bad_sym");
    assert_eq!(
        left_out[1].1,
        "ZIP archives need link targets that are valid text"
    );

    let bytes = out.into_inner();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let ut_time = |file: &zip::read::ZipFile<'_, Cursor<Vec<u8>>>| {
        file.extra_data_fields().find_map(|f| match f {
            zip::extra_fields::ExtraField::ExtendedTimestamp(t) => t.mod_time(),
            _ => None,
        })
    };

    {
        let d = archive.by_name("pkg/").unwrap();
        assert!(d.is_dir());
        assert_eq!(d.unix_mode().unwrap() & 0o7777, 0o750);
        assert_eq!(ut_time(&d), Some(SAMPLE_TIME as u32));
    }
    {
        let mut f = archive.by_name("pkg/empty.txt").unwrap();
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).unwrap();
        assert!(buf.is_empty());
        assert_eq!(ut_time(&f), Some((SAMPLE_TIME + 1) as u32));
    }
    {
        let mut f = archive.by_name("pkg/run.sh").unwrap();
        assert_eq!(f.unix_mode().unwrap() & 0o7777, 0o755);
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).unwrap();
        assert_eq!(buf, b"#!/bin/sh\necho hi\n");
    }
    {
        let mut f = archive.by_name("pkg/rand_small.bin").unwrap();
        assert_eq!(f.compression(), zip::CompressionMethod::Stored);
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).unwrap();
        assert_eq!(buf, incomp_small);
    }
    {
        let mut f = archive.by_name("pkg/rand_big.bin").unwrap();
        assert_eq!(f.compression(), zip::CompressionMethod::Stored);
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).unwrap();
        assert_eq!(buf, incomp_big);
    }
    {
        let mut f = archive.by_name("pkg/utf8-café.txt").unwrap();
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).unwrap();
        assert_eq!(buf, b"coffee");
    }
    {
        let mut f = archive.by_name("pkg/large.bin").unwrap();
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).unwrap();
        assert_eq!(buf.len(), large_payload.len());
        assert!(buf == large_payload);
        assert_eq!(ut_time(&f), Some((SAMPLE_TIME + 6) as u32));
    }
    {
        let mut s = archive.by_name("pkg/sym").unwrap();
        assert!(s.is_symlink());
        assert_eq!(s.unix_mode().unwrap() & 0o170_000, 0o120_000);
        let mut target = Vec::new();
        s.read_to_end(&mut target).unwrap();
        assert_eq!(target, b"run.sh");
    }
}

#[test]
fn direct_zip_writer_encodes_valid_zip64_headers_when_forced() {
    let (_dir, entries) = sample();
    let mut out = Cursor::new(Vec::new());
    write_zip(
        Level::Normal,
        &mut out,
        &entries,
        &five_hours_behind(),
        &|path| Ok(Box::new(std::fs::File::open(path)?)),
        None,
        &mut |_| ControlFlow::Continue(()),
        &mut |_, reason| panic!("left out: {reason}"),
        true,
    )
    .unwrap();
    let bytes = out.into_inner();
    assert!(bytes.windows(4).any(|w| w == b"PK\x06\x06"));
    assert!(bytes.windows(4).any(|w| w == b"PK\x06\x07"));

    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    assert_eq!(archive.len(), 3);
    let mut a = Vec::new();
    archive
        .by_name("top/a.txt")
        .unwrap()
        .read_to_end(&mut a)
        .unwrap();
    assert_eq!(a, b"alpha");
    let mut big = Vec::new();
    archive
        .by_name("top/big.bin")
        .unwrap()
        .read_to_end(&mut big)
        .unwrap();
    assert!(big == big_content());
}

#[test]
fn parallel_zip_plan_rejects_corrupt_crc_truncated_stream_and_zip_bomb() {
    let mut base = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(Cursor::new(&mut base));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("a.txt", opts).unwrap();
        zip.write_all(&vec![b'A'; 10_000]).unwrap();
        zip.finish().unwrap();
    }
    let cd_pos = base.windows(4).position(|w| w == b"PK\x01\x02").unwrap();

    // Helper to extract entry 0 through ZipPlan::extract_file_entry.
    let run_extract = |data: Vec<u8>, use_pread: bool| -> Result<Vec<u8>, ReadError> {
        let len = data.len() as u64;
        let plan = if use_pread {
            let shared: Arc<dyn Pread> = Arc::new(MemPread(data.clone()));
            let backing = ArchiveBacking::Pread(Arc::clone(&shared));
            let zone = TimeZone::system();
            let mut tc = TimeCache::default();
            let archive = zip::ZipArchive::new(SeekBufReader::with_capacity(
                IO_BUFFER,
                PreadCursor::new(shared),
            ))
            .unwrap();
            let (has_dup, entries) = collect_zip_plan(&archive, &zone, &mut tc).unwrap();
            ZipPlan {
                backing,
                has_duplicate_names: has_dup,
                entries,
                zone,
            }
        } else {
            ZipPlan::open(Box::new(Cursor::new(data)), || None)?.unwrap()
        };
        let _ = len;
        let mut hdr = Vec::new();
        let mut comp = Vec::new();
        let mut out = Vec::new();
        let mut dec = flate2::Decompress::new(false);
        let mut fb = None;
        let got = std::cell::RefCell::new(Vec::new());
        plan.extract_file_entry(
            0,
            &plan.entries[0],
            &mut hdr,
            &mut comp,
            &mut out,
            &mut dec,
            &mut fb,
            |_, bytes| {
                got.borrow_mut().extend_from_slice(bytes);
                Ok(())
            },
            |_, reader| {
                reader.read_to_end(&mut got.borrow_mut())?;
                Ok(())
            },
        )?;
        Ok(got.into_inner())
    };

    // Valid baseline succeeds under both Memory and Pread.
    assert_eq!(run_extract(base.clone(), false).unwrap().len(), 10_000);
    assert_eq!(run_extract(base.clone(), true).unwrap().len(), 10_000);

    // 1. Corrupt CRC32 in Central Directory -> Damaged.
    let mut bad_crc = base.clone();
    bad_crc[cd_pos + 16] ^= 0xFF;
    assert!(matches!(
        run_extract(bad_crc, false),
        Err(ReadError::Damaged(_))
    ));

    // 2. Zip-bomb size overflow (declared uncompressed size 100 < actual 10_000) -> Damaged.
    let mut bomb = base.clone();
    bomb[cd_pos + 24..cd_pos + 28].copy_from_slice(&100u32.to_le_bytes());
    assert!(matches!(
        run_extract(bomb, false),
        Err(ReadError::Damaged(_))
    ));
    let mut bomb_pread = base.clone();
    bomb_pread[cd_pos + 24..cd_pos + 28].copy_from_slice(&100u32.to_le_bytes());
    assert!(matches!(
        run_extract(bomb_pread, true),
        Err(ReadError::Damaged(_))
    ));

    // 3. Truncated deflate stream -> Damaged.
    let mut trunc = base.clone();
    let local_name_len = u16::from_le_bytes([trunc[26], trunc[27]]) as usize;
    let local_extra_len = u16::from_le_bytes([trunc[28], trunc[29]]) as usize;
    let data_start = 30 + local_name_len + local_extra_len;
    let comp_len = u32::from_le_bytes(trunc[cd_pos + 20..cd_pos + 24].try_into().unwrap()) as usize;
    assert!(comp_len > 2);
    trunc[data_start + comp_len - 1] = 0;
    trunc[cd_pos + 20..cd_pos + 24].copy_from_slice(&((comp_len - 2) as u32).to_le_bytes());
    assert!(matches!(
        run_extract(trunc, false),
        Err(ReadError::Damaged(_))
    ));
}

#[test]
fn parallel_gz_writer_is_rfc1952_compatible_and_reader_detects_corruption() {
    // Emit 6 distinct RP gzip members (at least 3 waves with threads = 2).
    let mut gz = Vec::new();
    let mut plain_expected = Vec::new();
    let mut compress = flate2::Compress::new(flate2::Compression::fast(), false);
    for i in 0..6u8 {
        let block: Vec<u8> = (0..40_000usize)
            .map(|j| i.wrapping_add((j * 13) as u8))
            .collect();
        plain_expected.extend_from_slice(&block);
        let member = encode_rp_gzip_member(&mut compress, &block, 4).unwrap();
        gz.extend_from_slice(&member);
    }

    // 1. Standard RFC 1952 MultiGzDecoder reads identical bytes.
    let mut std_out = Vec::new();
    flate2::bufread::MultiGzDecoder::new(Cursor::new(&gz))
        .read_to_end(&mut std_out)
        .unwrap();
    assert_eq!(std_out, plain_expected);

    // 2. probe_rp_gzip finds all 6 members and ParallelGzReader decodes across 3 waves.
    let mut cursor = Cursor::new(gz.clone());
    let members = probe_rp_gzip(&mut cursor).unwrap().unwrap();
    assert_eq!(members.len(), 6);
    let mut par_out = Vec::new();
    ParallelGzReader::new(Box::new(cursor), members.clone(), 2)
        .read_to_end(&mut par_out)
        .unwrap();
    assert_eq!(par_out, plain_expected);

    // 3. Flipping a bit in middle member payload -> InvalidData.
    let (mid_off, mid_len) = members[2];
    let mut bad_crc = gz.clone();
    bad_crc[(mid_off + mid_len - 8) as usize] ^= 0x01;
    let err = ParallelGzReader::new(Box::new(Cursor::new(bad_crc)), members.clone(), 2)
        .read_to_end(&mut Vec::new())
        .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);

    // 4. Corrupting ISIZE in middle member -> InvalidData.
    let mut bad_isize = gz.clone();
    bad_isize[(mid_off + mid_len - 1) as usize] ^= 0x01;
    let err = ParallelGzReader::new(Box::new(Cursor::new(bad_isize)), members.clone(), 2)
        .read_to_end(&mut Vec::new())
        .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);

    // 5. External tar.gz without RP FEXTRA still reads via threaded fallback.
    let mut ext_tar_gz = Vec::new();
    {
        let enc = flate2::write::GzEncoder::new(&mut ext_tar_gz, flate2::Compression::fast());
        let mut tar = tar::Builder::new(enc);
        let mut h = tar::Header::new_gnu();
        h.set_size(5);
        h.set_mode(0o644);
        h.set_cksum();
        tar.append_data(&mut h, "ext.txt", &b"hello"[..]).unwrap();
        tar.into_inner().unwrap().finish().unwrap();
    }
    assert!(
        probe_rp_gzip(&mut Cursor::new(ext_tar_gz.clone()))
            .unwrap()
            .is_none()
    );
    let got = read_back(Format::TarGz, ext_tar_gz);
    assert_eq!(got[b"ext.txt".as_slice()].1, b"hello");
}

#[test]
fn time_cache_matches_jiff_across_dst_transitions_and_leap_years() {
    let zone = TimeZone::get("America/Toronto").unwrap();
    let mut cache = TimeCache::default();
    let stamps = [
        1_704_067_200_i64, // 2024-01-01 winter EST (-05)
        1_709_164_800,     // 2024-02-29 leap day EST (-05)
        1_710_054_000,     // 2024-03-10 just before spring forward
        1_710_057_600,     // 2024-03-10 just after spring forward (EDT -04)
        1_719_792_000,     // 2024-07-01 summer EDT (-04)
        1_730_613_600,     // 2024-11-03 fall-back ambiguous hour
        1_730_620_800,     // 2024-11-03 after fall-back EST (-05)
    ];
    for ts in stamps {
        let civil = zone.to_datetime(jiff::Timestamp::from_second(ts).unwrap());
        let expected_time = ((civil.hour().unsigned_abs() as u16) << 11)
            | ((civil.minute().unsigned_abs() as u16) << 5)
            | ((civil.second().unsigned_abs() as u16) / 2);
        let expected_date = (((civil.year().clamp(1980, 2107) as u16) - 1980) << 9)
            | ((civil.month().unsigned_abs() as u16) << 5)
            | (civil.day().unsigned_abs() as u16);
        assert_eq!(
            cache.dos_parts(ts, &zone),
            (expected_time, expected_date),
            "ts={ts}"
        );

        let dt = zip::DateTime::from_date_and_time(
            civil.year() as u16,
            civil.month().unsigned_abs(),
            civil.day().unsigned_abs(),
            civil.hour().unsigned_abs(),
            civil.minute().unsigned_abs(),
            (civil.second().unsigned_abs() / 2) * 2,
        )
        .unwrap();
        assert_eq!(cache.zip_time(dt, &zone), zip_time(dt, &zone), "ts={ts}");
    }
}
