//! Compress and extract through the engine (W-111): layouts, hostile
//! archives, conflicts, Stop, injected faults, passwords and Undo.

use std::{
    collections::VecDeque,
    fs,
    io::{Cursor, Write as _},
    os::unix::fs::{PermissionsExt as _, symlink},
    path::{Path, PathBuf},
};

use super::{
    faults::{Fault, FaultFs},
    tests::{Dirs, FolderTrash, Item, dirs, file, names, read, tree},
    *,
};
use crate::{
    RealFs,
    archive::{ForeignReader, Format, Level, NoForeignReader, ReadError},
};

/// A controller for archive operations: scripted conflicts and passwords,
/// and Stop after a number of progress reports.
#[derive(Default)]
struct Archivist {
    conflicts: VecDeque<ConflictChoice>,
    passwords: VecDeque<Option<String>>,
    asked_passwords: Vec<bool>,
    cancel_after: Option<usize>,
    reports: usize,
    asked: Vec<Conflict>,
}

impl Controller for Archivist {
    fn progress(&mut self, _: &Progress) {
        self.reports += 1;
    }

    fn cancelled(&self) -> bool {
        self.cancel_after.is_some_and(|after| self.reports >= after)
    }

    fn conflict(&mut self, conflict: &Conflict) -> Resolution {
        self.asked.push(conflict.clone());
        Resolution {
            choice: self
                .conflicts
                .pop_front()
                .unwrap_or_else(|| panic!("unexpected conflict: {conflict:?}")),
            apply_to_all: false,
        }
    }

    fn failure(&mut self, failure: &Failure) -> Recovery {
        panic!("unexpected failure: {failure:?}")
    }

    fn password(&mut self, _: &Path, wrong: bool) -> Option<String> {
        self.asked_passwords.push(wrong);
        self.passwords.pop_front().flatten()
    }
}

/// A ZIP of `entries` (name, content; a name ending in `/` is a folder).
fn zip_of(entries: &[(&str, &str)], password: Option<&str>) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(Cursor::new(&mut bytes));
        for (name, content) in entries {
            let mut options = zip::write::SimpleFileOptions::default();
            if let Some(password) = password {
                options = options.with_aes_encryption(zip::AesMode::Aes256, password);
            }
            if let Some(folder) = name.strip_suffix('/') {
                zip.add_directory(folder, options).unwrap();
            } else {
                zip.start_file(*name, options).unwrap();
                zip.write_all(content.as_bytes()).unwrap();
            }
        }
        zip.finish().unwrap();
    }
    bytes
}

/// A TAR whose entry names are written as given, `..` and `/` included,
/// as a hostile archive would hold them.
fn raw_tar(entries: &[(&[u8], tar::EntryType, &[u8])]) -> Vec<u8> {
    let with_modes: Vec<_> = entries
        .iter()
        .map(|(name, kind, data)| (*name, *kind, *data, 0o644))
        .collect();
    raw_tar_with_modes(&with_modes)
}

/// As [`raw_tar`], each entry with its mode. A link's data is its target.
fn raw_tar_with_modes(entries: &[(&[u8], tar::EntryType, &[u8], u32)]) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for (name, kind, data, mode) in entries {
        let mut header = tar::Header::new_old();
        header.as_old_mut().name[..name.len()].copy_from_slice(name);
        header.set_entry_type(*kind);
        header.set_mode(*mode);
        if matches!(kind, tar::EntryType::Symlink | tar::EntryType::Link) {
            header.as_old_mut().linkname[..data.len()].copy_from_slice(data);
            header.set_size(0);
            header.set_cksum();
            builder.append(&header, std::io::empty()).unwrap();
        } else {
            header.set_size(data.len() as u64);
            header.set_cksum();
            builder.append(&header, *data).unwrap();
        }
    }
    builder.into_inner().unwrap()
}

fn extract(archive: &Path, into: &Path, layout: Layout) -> Request {
    Request::Extract {
        archive: archive.to_owned(),
        into: into.to_owned(),
        layout,
        trash_archive: false,
    }
}

/// Whether anything Rustphin left behind is still in `dir`.
fn no_leftovers(dir: &Path) -> bool {
    !names(dir).iter().any(|name| name.contains(TEMP_PREFIX))
}

fn extract_members(archive: &Path, into: &Path, members: &[(&str, bool)]) -> Request {
    Request::ExtractMembers {
        archive: archive.to_owned(),
        into: into.to_owned(),
        expected: RealFs.info(archive).unwrap(),
        members: members
            .iter()
            .map(|(name, directory)| ArchiveMember {
                path: PathBuf::from(name),
                directory: *directory,
            })
            .collect(),
    }
}

#[test]
fn selective_archive_extraction_keeps_only_chosen_paths_and_uses_the_conflict_question() {
    let d = dirs();
    let archive = d.src.join("pack.zip");
    let bytes = zip_of(
        &[
            ("docs/one.txt", "one"),
            ("docs/sub/two.txt", "two"),
            ("third.txt", "three"),
            ("docs-extra/skip.txt", &"x".repeat(5_000)),
        ],
        None,
    );
    fs::write(&archive, &bytes).unwrap();
    fs::create_dir(d.dst.join("pack")).unwrap();
    file(d.dst.join("pack/original.txt"), "keep me");
    let mut controller = Archivist {
        conflicts: [ConflictChoice::KeepBoth].into(),
        ..Archivist::default()
    };
    let outcome = run(
        &FaultFs::new().with_free_space(1_000),
        &NoTrash,
        &NoForeignReader,
        &extract_members(&archive, &d.dst, &[("docs", true), ("third.txt", false)]),
        &mut controller,
    )
    .unwrap();
    assert!(outcome.completed && outcome.skipped.is_empty());
    assert_eq!(controller.asked.len(), 1);
    assert_eq!(read(d.dst.join("pack/original.txt")), "keep me");
    let result = &controller.asked[0].keep_both;
    assert_eq!(
        names(result),
        [
            "docs",
            "docs/one.txt",
            "docs/sub",
            "docs/sub/two.txt",
            "third.txt"
        ]
    );
    assert_eq!(read(result.join("docs/sub/two.txt")), "two");
    assert_eq!(read(result.join("third.txt")), "three");
    assert_eq!(fs::read(&archive).unwrap(), bytes);
    assert!(matches!(&outcome.changes[..], [Change::Copied { to, .. }] if to == result));
    assert!(no_leftovers(&d.dst));
}

#[test]
fn selective_archive_extraction_refuses_a_changed_archive() {
    let d = dirs();
    let archive = d.src.join("pack.zip");
    fs::write(&archive, zip_of(&[("a.txt", "old")], None)).unwrap();
    let request = extract_members(&archive, &d.dst, &[("a.txt", false)]);
    fs::write(&archive, zip_of(&[("a.txt", "replaced data")], None)).unwrap();
    let result = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &request,
        &mut Archivist::default(),
    );
    assert!(matches!(result, Err(OpError::ArchiveChanged(path)) if path == archive));
    assert!(names(&d.dst).is_empty());

    let request = extract_members(&archive, &d.dst, &[("a.txt", false)]);
    let changing = archive.clone();
    let fs = FaultFs::new().with_meddler(move |step| {
        if step == 0 {
            fs::write(
                &changing,
                zip_of(&[("a.txt", "changed during staging")], None),
            )
            .unwrap();
        }
    });
    let result = run(
        &fs,
        &NoTrash,
        &NoForeignReader,
        &request,
        &mut Archivist::default(),
    );
    assert!(matches!(result, Err(OpError::ArchiveChanged(path)) if path == archive));
    assert!(names(&d.dst).is_empty());
}

#[test]
fn selective_archive_extraction_leaves_nothing_when_a_requested_path_is_missing() {
    let d = dirs();
    let archive = d.src.join("pack.zip");
    fs::write(
        &archive,
        zip_of(&[("a.txt", "a"), ("unselected.txt", "other")], None),
    )
    .unwrap();
    let request = extract_members(
        &archive,
        &d.dst,
        &[("a.txt", false), ("missing.txt", false)],
    );
    let result = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &request,
        &mut Archivist::default(),
    );
    assert!(matches!(result, Err(OpError::Damaged { path, .. }) if path == archive));
    assert!(names(&d.dst).is_empty());
}

#[test]
fn selective_archive_extraction_faults_leave_no_stage_or_unselected_file() {
    let d = dirs();
    let archive = d.src.join("pack.zip");
    let bytes = zip_of(&[("a.txt", "a"), ("b.txt", "b")], None);
    fs::write(&archive, &bytes).unwrap();
    for step in 0.. {
        let into = tempfile::tempdir_in(&d.dst).unwrap();
        let fs = FaultFs::failing_at(step, Fault::Error);
        let result = run(
            &fs,
            &NoTrash,
            &NoForeignReader,
            &extract_members(&archive, into.path(), &[("a.txt", false)]),
            &mut Archivist::default(),
        );
        let listed = names(into.path());
        assert!(
            listed.is_empty() || listed == ["pack", "pack/a.txt"],
            "step {step}: {listed:?}"
        );
        assert_eq!(fs::read(&archive).unwrap(), bytes);
        if !fs.hit() {
            assert!(result.unwrap().completed);
            assert_eq!(listed, ["pack", "pack/a.txt"]);
            assert!(step > 3);
            break;
        }
    }
}

#[test]
fn extract_here_keeps_one_top_folder_and_gathers_several_in_a_new_one() {
    let d = dirs();
    fs::write(
        d.src.join("one.zip"),
        zip_of(&[("docs/", ""), ("docs/a.txt", "a")], None),
    )
    .unwrap();
    fs::write(
        d.src.join("many.zip"),
        zip_of(&[("a.txt", "a"), ("b.txt", "b")], None),
    )
    .unwrap();
    let mut archivist = Archivist::default();

    let one = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&d.src.join("one.zip"), &d.dst, Layout::Here),
        &mut archivist,
    )
    .unwrap();
    let many = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&d.src.join("many.zip"), &d.dst, Layout::Here),
        &mut archivist,
    )
    .unwrap();

    assert!(one.completed && many.completed);
    assert_eq!(
        names(&d.dst),
        ["docs", "docs/a.txt", "many", "many/a.txt", "many/b.txt"]
    );
    assert_eq!(read(d.dst.join("many/b.txt")), "b");
    // Each published entry is a change Undo can take back.
    assert!(matches!(&one.changes[..], [Change::Copied { to, .. }] if to == &d.dst.join("docs")));
}

#[test]
fn extract_into_a_new_folder_always_makes_one_named_after_the_archive() {
    let d = dirs();
    fs::write(d.src.join("pack.tar.gz"), {
        let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::fast(),
        ));
        let mut header = tar::Header::new_gnu();
        header.set_size(4);
        header.set_mode(0o640);
        header.set_mtime(1_600_000_000);
        builder
            .append_data(&mut header, "solo.txt", &b"solo"[..])
            .unwrap();
        builder.into_inner().unwrap().finish().unwrap()
    })
    .unwrap();

    let outcome = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&d.src.join("pack.tar.gz"), &d.dst, Layout::NewFolder),
        &mut Archivist::default(),
    )
    .unwrap();

    assert!(outcome.completed);
    assert_eq!(names(&d.dst), ["pack", "pack/solo.txt"]);
    let meta = fs::metadata(d.dst.join("pack/solo.txt")).unwrap();
    assert_eq!(meta.permissions().mode() & 0o777, 0o640);
    assert_eq!(std::os::unix::fs::MetadataExt::mtime(&meta), 1_600_000_000);
}

#[test]
fn a_hostile_archive_writes_nothing_outside_and_says_what_it_left_out() {
    let d = dirs();
    let archive = d.src.join("evil.tar");
    fs::write(
        &archive,
        raw_tar(&[
            (b"../escaped.txt", tar::EntryType::Regular, b"x"),
            (b"/tmp/absolute.txt", tar::EntryType::Regular, b"x"),
            (b"box/fine.txt", tar::EntryType::Regular, b"fine"),
            (b"box/out", tar::EntryType::Symlink, b"../../outside"),
            (b"box/in", tar::EntryType::Symlink, b"fine.txt"),
            (b"box/dev", tar::EntryType::Char, b""),
        ]),
    )
    .unwrap();

    let outcome = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&archive, &d.dst, Layout::Here),
        &mut Archivist::default(),
    )
    .unwrap();

    assert!(outcome.completed);
    assert_eq!(names(&d.dst), ["box", "box/fine.txt", "box/in"]);
    assert_eq!(
        tree(&d.dst)[Path::new("box/in")],
        Item::Link(PathBuf::from("fine.txt"))
    );
    assert!(!d.dst.parent().unwrap().join("escaped.txt").exists());
    let reasons: Vec<&str> = outcome
        .skipped
        .iter()
        .map(|skip| skip.reason.as_str())
        .collect();
    assert_eq!(reasons.len(), 4, "{reasons:?}");
    assert!(
        reasons
            .iter()
            .any(|reason| reason.contains("outside the folder"))
    );
    assert!(
        reasons
            .iter()
            .any(|reason| reason.contains("root of the disk"))
    );
    assert!(
        reasons
            .iter()
            .any(|reason| reason.contains("link points outside"))
    );
    assert!(reasons.iter().any(|reason| reason.contains("device")));
}

/// The links under `root` whose real target, once every link on the way is
/// followed, lies outside `root`.
fn links_resolving_outside(root: &Path) -> Vec<PathBuf> {
    let inside = fs::canonicalize(root).unwrap();
    tree(root)
        .into_iter()
        .filter(|(_, item)| matches!(item, Item::Link(_)))
        .map(|(relative, _)| relative)
        .filter(|relative| {
            fs::canonicalize(root.join(relative)).is_ok_and(|real| !real.starts_with(&inside))
        })
        .collect()
}

/// W-133: each link of a chain stays inside on its own, but `d/m` walks
/// through the link `d/l` and back up, two levels above the destination.
#[test]
fn a_link_that_climbs_back_through_another_link_is_left_out() {
    let d = dirs();
    let archive = d.src.join("chain.tar");
    fs::write(
        &archive,
        raw_tar(&[
            (b"d/l", tar::EntryType::Symlink, b".."),
            (b"d/m", tar::EntryType::Symlink, b"l/../.."),
        ]),
    )
    .unwrap();

    let outcome = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&archive, &d.dst, Layout::Here),
        &mut Archivist::default(),
    )
    .unwrap();

    assert!(outcome.completed);
    assert_eq!(links_resolving_outside(&d.dst), Vec::<PathBuf>::new());
    assert_eq!(names(&d.dst), ["d", "d/l"]);
    assert_eq!(outcome.skipped.len(), 1, "{:?}", outcome.skipped);
    assert_eq!(outcome.skipped[0].path, archive.join("d/m"));
    assert!(
        outcome.skipped[0].reason.contains("link points outside"),
        "{}",
        outcome.skipped[0].reason
    );
}

/// W-133: a link made after the link that walks through it closes the same
/// chain in the other order.
#[test]
fn a_link_is_left_out_whatever_the_order_of_the_chain() {
    let d = dirs();
    let archive = d.src.join("chain.tar");
    fs::write(
        &archive,
        raw_tar(&[
            (b"d/m", tar::EntryType::Symlink, b"x/../.."),
            (b"d/x", tar::EntryType::Symlink, b".."),
        ]),
    )
    .unwrap();

    let outcome = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&archive, &d.dst, Layout::Here),
        &mut Archivist::default(),
    )
    .unwrap();

    assert_eq!(links_resolving_outside(&d.dst), Vec::<PathBuf>::new());
    assert_eq!(names(&d.dst), ["d", "d/x"]);
    assert_eq!(outcome.skipped.len(), 1, "{:?}", outcome.skipped);
    assert_eq!(outcome.skipped[0].path, archive.join("d/m"));
}

/// W-133: ordinary relative links, up and down, still extract.
#[test]
fn relative_links_that_stay_inside_are_kept() {
    let d = dirs();
    let archive = d.src.join("links.tar");
    fs::write(
        &archive,
        raw_tar(&[
            (b"top/notes.txt", tar::EntryType::Regular, b"notes"),
            (b"top/link", tar::EntryType::Symlink, b"notes.txt"),
            (b"top/sub/up", tar::EntryType::Symlink, b"../notes.txt"),
            (b"top/sub/here", tar::EntryType::Symlink, b"./up"),
            (b"top/sub/via", tar::EntryType::Symlink, b"../sub/up"),
        ]),
    )
    .unwrap();

    let outcome = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&archive, &d.dst, Layout::Here),
        &mut Archivist::default(),
    )
    .unwrap();

    assert_eq!(outcome.skipped, []);
    for link in ["top/link", "top/sub/up", "top/sub/here", "top/sub/via"] {
        assert_eq!(read(d.dst.join(link)), "notes", "{link}");
    }
}

/// W-133: an entry beneath a link is never written through it.
#[test]
fn a_file_beneath_a_link_is_not_written_through_it() {
    let d = dirs();
    let archive = d.src.join("through.tar");
    fs::write(
        &archive,
        raw_tar(&[
            (b"box/up", tar::EntryType::Symlink, b"."),
            (b"box/up/x", tar::EntryType::Regular, b"x"),
        ]),
    )
    .unwrap();

    let outcome = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&archive, &d.dst, Layout::Here),
        &mut Archivist::default(),
    )
    .unwrap();

    assert_eq!(names(&d.dst), ["box", "box/up"]);
    assert_eq!(outcome.skipped.len(), 1, "{:?}", outcome.skipped);
    assert_eq!(outcome.skipped[0].path, archive.join("box/up/x"));
    assert!(
        outcome.skipped[0].reason.contains("could not be written"),
        "{}",
        outcome.skipped[0].reason
    );
}

/// Extracts `archive` (a TAR) here into `d.dst`.
fn extract_tar(d: &Dirs, bytes: Vec<u8>) -> Outcome {
    let archive = d.src.join("a.tar");
    fs::write(&archive, bytes).unwrap();
    run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&archive, &d.dst, Layout::NewFolder),
        &mut Archivist::default(),
    )
    .unwrap()
}

fn mode_of(path: impl AsRef<Path>) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o7777
}

#[test]
fn set_id_and_sticky_bits_are_dropped_from_extracted_files() {
    let d = dirs();

    extract_tar(
        &d,
        raw_tar_with_modes(&[(b"tool", tar::EntryType::Regular, b"x", 0o7755)]),
    );

    // No set-ID or sticky bit; the owner's rights whatever the umask.
    assert_eq!(mode_of(d.dst.join("a/tool")) & 0o7700, 0o700);
}

#[test]
fn an_extracted_file_its_owner_could_not_read_gets_owner_rights() {
    let d = dirs();

    extract_tar(
        &d,
        raw_tar_with_modes(&[(b"locked", tar::EntryType::Regular, b"x", 0o000)]),
    );

    assert_eq!(mode_of(d.dst.join("a/locked")), 0o600);
}

#[test]
fn a_hard_link_entry_is_left_out_and_its_target_untouched() {
    let d = dirs();
    file(d.src.join("secret"), "secret");

    let outcome = extract_tar(
        &d,
        raw_tar(&[
            (b"fine.txt", tar::EntryType::Regular, b"fine"),
            (b"hard", tar::EntryType::Link, b"../src/secret"),
        ]),
    );

    assert_eq!(names(&d.dst), ["a", "a/fine.txt"]);
    assert_eq!(outcome.skipped.len(), 1, "{:?}", outcome.skipped);
    assert!(
        outcome.skipped[0].reason.contains("hard link"),
        "{}",
        outcome.skipped[0].reason
    );
    assert_eq!(read(d.src.join("secret")), "secret");
}

#[test]
fn a_name_held_twice_extracts_the_later_entry() {
    let d = dirs();

    let outcome = extract_tar(
        &d,
        raw_tar(&[
            (b"dup.txt", tar::EntryType::Regular, b"first"),
            (b"dup.txt", tar::EntryType::Regular, b"second"),
        ]),
    );

    assert_eq!(outcome.skipped, []);
    assert_eq!(read(d.dst.join("a/dup.txt")), "second");
}

#[test]
fn a_file_in_the_way_of_a_folder_leaves_the_folders_entries_out() {
    let d = dirs();

    let outcome = extract_tar(
        &d,
        raw_tar(&[
            (b"x", tar::EntryType::Regular, b"file"),
            (b"x/inner.txt", tar::EntryType::Regular, b"inner"),
        ]),
    );

    assert_eq!(read(d.dst.join("a/x")), "file");
    assert_eq!(outcome.skipped.len(), 1, "{:?}", outcome.skipped);
    assert!(
        outcome.skipped[0].reason.contains("file of the same name"),
        "{}",
        outcome.skipped[0].reason
    );
}

#[test]
fn a_folder_in_the_way_of_a_file_leaves_the_file_out() {
    let d = dirs();

    let outcome = extract_tar(
        &d,
        raw_tar(&[
            (b"y/inner.txt", tar::EntryType::Regular, b"inner"),
            (b"y", tar::EntryType::Regular, b"file"),
        ]),
    );

    assert_eq!(read(d.dst.join("a/y/inner.txt")), "inner");
    assert_eq!(outcome.skipped.len(), 1, "{:?}", outcome.skipped);
    assert!(
        outcome.skipped[0]
            .reason
            .contains("folder of the same name"),
        "{}",
        outcome.skipped[0].reason
    );
}

#[test]
fn a_taken_name_asks_and_keep_both_gets_a_numbered_folder() {
    let d = dirs();
    fs::write(
        d.src.join("many.zip"),
        zip_of(&[("a.txt", "new"), ("b.txt", "b")], None),
    )
    .unwrap();
    file(d.dst.join("many/a.txt"), "old");
    let mut archivist = Archivist {
        conflicts: [ConflictChoice::Overwrite, ConflictChoice::KeepBoth].into(),
        ..Archivist::default()
    };

    let outcome = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&d.src.join("many.zip"), &d.dst, Layout::Here),
        &mut archivist,
    )
    .unwrap();

    assert!(outcome.completed);
    // A folder cannot replace a folder here: asked again, then kept both.
    assert_eq!(archivist.asked.len(), 2);
    assert!(!archivist.asked[0].can_overwrite);
    assert_eq!(read(d.dst.join("many/a.txt")), "old");
    assert_eq!(read(d.dst.join("many (1)/a.txt")), "new");
    assert!(no_leftovers(&d.dst));
}

#[test]
fn skip_and_cancel_at_a_conflict_leave_only_what_was_there() {
    for choice in [ConflictChoice::Skip, ConflictChoice::Cancel] {
        let d = dirs();
        fs::write(d.src.join("a.zip"), zip_of(&[("a.txt", "new")], None)).unwrap();
        file(d.dst.join("a.txt"), "old");
        let mut archivist = Archivist {
            conflicts: [choice].into(),
            ..Archivist::default()
        };
        let outcome = run(
            &RealFs,
            &NoTrash,
            &NoForeignReader,
            &extract(&d.src.join("a.zip"), &d.dst, Layout::Here),
            &mut archivist,
        )
        .unwrap();
        assert_eq!(outcome.completed, choice == ConflictChoice::Skip);
        assert_eq!(names(&d.dst), ["a.txt"]);
        assert_eq!(read(d.dst.join("a.txt")), "old");
        assert!(outcome.changes.is_empty());
    }
}

#[test]
fn stopping_part_way_leaves_nothing_half_extracted() {
    let d = dirs();
    let big = "x".repeat(400_000);
    fs::write(
        d.src.join("big.zip"),
        zip_of(&[("a.txt", &big), ("b.txt", &big)], None),
    )
    .unwrap();
    let mut archivist = Archivist {
        cancel_after: Some(4),
        ..Archivist::default()
    };

    let outcome = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&d.src.join("big.zip"), &d.dst, Layout::Here),
        &mut archivist,
    )
    .unwrap();

    assert!(!outcome.completed);
    assert!(names(&d.dst).is_empty(), "{:?}", names(&d.dst));
    assert!(outcome.changes.is_empty());
}

#[test]
fn a_fault_at_any_step_leaves_no_partial_result_behind() {
    let template = dirs();
    fs::write(
        template.src.join("t.zip"),
        zip_of(
            &[
                ("d/", ""),
                ("d/a.txt", "a"),
                ("d/e/b.txt", "b"),
                ("c.txt", "c"),
            ],
            None,
        ),
    )
    .unwrap();
    let mut step = 0;
    loop {
        let d = dirs();
        fs::copy(template.src.join("t.zip"), d.src.join("t.zip")).unwrap();
        let fs = FaultFs::failing_at(step, Fault::Error);
        let result = run(
            &fs,
            &NoTrash,
            &NoForeignReader,
            &extract(&d.src.join("t.zip"), &d.dst, Layout::Here),
            &mut Archivist::default(),
        );
        assert!(no_leftovers(&d.dst), "step {step}: {:?}", names(&d.dst));
        let listed = names(&d.dst);
        match &result {
            Ok(outcome) if outcome.completed && outcome.skipped.is_empty() => {
                assert_eq!(
                    listed,
                    ["t", "t/c.txt", "t/d", "t/d/a.txt", "t/d/e", "t/d/e/b.txt"],
                    "step {step}"
                );
            }
            // Either nothing, or the whole result with an entry left out.
            _ => assert!(
                listed.is_empty() || listed[0] == "t",
                "step {step}: {listed:?}"
            ),
        }
        if !fs.hit() {
            break;
        }
        step += 1;
    }
    assert!(step > 5, "the extraction took only {step} steps");
}

#[test]
fn an_encrypted_archive_asks_for_the_password_and_asks_again_when_wrong() {
    let d = dirs();
    fs::write(
        d.src.join("s.zip"),
        zip_of(&[("secret.txt", "hidden")], Some("right horse")),
    )
    .unwrap();
    let mut archivist = Archivist {
        passwords: [Some("wrong".to_owned()), Some("right horse".to_owned())].into(),
        ..Archivist::default()
    };

    let outcome = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&d.src.join("s.zip"), &d.dst, Layout::Here),
        &mut archivist,
    )
    .unwrap();

    assert!(outcome.completed);
    assert_eq!(archivist.asked_passwords, [false, true]);
    assert_eq!(read(d.dst.join("secret.txt")), "hidden");
}

#[test]
fn no_password_stops_and_three_wrong_ones_refuse() {
    let d = dirs();
    fs::write(
        d.src.join("s.zip"),
        zip_of(&[("secret.txt", "hidden")], Some("right horse")),
    )
    .unwrap();
    let request = extract(&d.src.join("s.zip"), &d.dst, Layout::Here);

    let declined = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &request,
        &mut Archivist::default(),
    )
    .unwrap();
    assert!(!declined.completed);

    let mut guesses = Archivist {
        passwords: (0..3).map(|_| Some("nope".to_owned())).collect(),
        ..Archivist::default()
    };
    let refused = run(&RealFs, &NoTrash, &NoForeignReader, &request, &mut guesses);
    assert!(matches!(refused, Err(OpError::WrongPassword(_))));
    assert!(names(&d.dst).is_empty());
}

#[test]
fn an_archive_larger_than_the_free_space_is_refused_before_writing() {
    let d = dirs();
    fs::write(
        d.src.join("a.zip"),
        zip_of(&[("a.txt", &"x".repeat(5_000))], None),
    )
    .unwrap();
    let fs = FaultFs::new().with_free_space(1_000);

    let result = run(
        &fs,
        &NoTrash,
        &NoForeignReader,
        &extract(&d.src.join("a.zip"), &d.dst, Layout::Here),
        &mut Archivist::default(),
    );

    assert!(matches!(
        result,
        Err(OpError::NotEnoughSpace {
            needed: 5_000,
            free: 1_000,
            ..
        })
    ));
    assert!(names(&d.dst).is_empty());
}

#[test]
fn damaged_and_unknown_files_are_refused_with_nothing_left() {
    let d = dirs();
    let mut damaged = zip_of(&[("a.txt", &"y".repeat(2_000))], None);
    damaged.truncate(damaged.len() / 2);
    fs::write(d.src.join("broken.zip"), damaged).unwrap();
    fs::write(d.src.join("notes.txt"), "just text").unwrap();

    let broken = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&d.src.join("broken.zip"), &d.dst, Layout::Here),
        &mut Archivist::default(),
    );
    let unknown = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&d.src.join("notes.txt"), &d.dst, Layout::Here),
        &mut Archivist::default(),
    );

    assert!(matches!(broken, Err(OpError::Damaged { .. })));
    assert!(matches!(unknown, Err(OpError::NotAnArchive(_))));
    assert!(names(&d.dst).is_empty());
}

/// A content error from the decompressor reaches the engine inside an
/// entry; the archive is still refused as damaged, not extracted in part.
#[test]
fn a_truncated_tar_gz_is_refused_as_damaged_with_nothing_left() {
    let d = dirs();
    file(d.dst.join("big.bin"), &"z".repeat(200_000));
    let made = d.src.join("whole.tar.gz");
    run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &Request::Compress {
            sources: vec![d.dst.join("big.bin")],
            archive: made.clone(),
            format: Format::TarGz,
            level: Level::Fast,
        },
        &mut Archivist::default(),
    )
    .unwrap();
    fs::remove_file(d.dst.join("big.bin")).unwrap();
    let mut bytes = fs::read(&made).unwrap();
    bytes.truncate(bytes.len() / 2);
    fs::write(d.src.join("cut.tar.gz"), bytes).unwrap();

    let result = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&d.src.join("cut.tar.gz"), &d.dst, Layout::Here),
        &mut Archivist::default(),
    );

    assert!(matches!(result, Err(OpError::Damaged { .. })), "{result:?}");
    assert!(names(&d.dst).is_empty(), "{:?}", names(&d.dst));
}

#[test]
fn extract_and_trash_trashes_the_archive_and_undo_brings_it_back() {
    let d = dirs();
    let archive = d.src.join("a.zip");
    fs::write(&archive, zip_of(&[("a.txt", "a"), ("b.txt", "b")], None)).unwrap();
    let trash_dir = d.dst.parent().unwrap().join("trash");
    fs::create_dir(&trash_dir).unwrap();
    let trash = FolderTrash::new(&trash_dir);
    let request = Request::Extract {
        archive: archive.clone(),
        into: d.dst.clone(),
        layout: Layout::Here,
        trash_archive: true,
    };

    let outcome = run(
        &RealFs,
        &trash,
        &NoForeignReader,
        &request,
        &mut Archivist::default(),
    )
    .unwrap();
    assert!(!archive.exists());
    assert_eq!(names(&d.dst), ["a", "a/a.txt", "a/b.txt"]);

    undo(&RealFs, &trash, &outcome.changes, &mut Archivist::default()).unwrap();
    assert!(archive.exists());
    assert!(names(&d.dst).is_empty());
}

#[test]
fn compressing_makes_an_archive_that_extracts_to_the_same_files() {
    for format in [
        Format::Zip,
        Format::TarGz,
        Format::TarXz,
        Format::TarZst,
        Format::SevenZ,
    ] {
        let d = dirs();
        file(d.src.join("photos/a.jpg"), "picture");
        file(d.src.join("photos/deep/b.jpg"), "deeper");
        file(d.src.join("notes.txt"), "notes");
        symlink("notes.txt", d.src.join("link")).unwrap();
        let archive = d.dst.join(format!("pack.{}", format.extension()));
        let mut sources = vec![d.src.join("photos"), d.src.join("notes.txt")];
        if format != Format::SevenZ {
            sources.push(d.src.join("link"));
        }

        let made = run(
            &RealFs,
            &NoTrash,
            &NoForeignReader,
            &Request::Compress {
                sources,
                archive: archive.clone(),
                format,
                level: Level::Fast,
            },
            &mut Archivist::default(),
        )
        .unwrap();
        assert!(made.completed, "{format:?}");
        assert!(made.skipped.is_empty(), "{format:?}: {:?}", made.skipped);
        assert!(no_leftovers(&d.dst));

        let out = d.dst.join("out");
        fs::create_dir(&out).unwrap();
        run(
            &RealFs,
            &NoTrash,
            &NoForeignReader,
            &extract(&archive, &out, Layout::Here),
            &mut Archivist::default(),
        )
        .unwrap();
        let unpacked = tree(&out.join("pack"));
        assert_eq!(
            unpacked[Path::new("photos/deep/b.jpg")],
            Item::File(b"deeper".to_vec()),
            "{format:?}"
        );
        assert_eq!(
            unpacked[Path::new("notes.txt")],
            Item::File(b"notes".to_vec()),
            "{format:?}"
        );
        if format != Format::SevenZ {
            assert_eq!(
                unpacked[Path::new("link")],
                Item::Link(PathBuf::from("notes.txt")),
                "{format:?}"
            );
        }
    }
}

#[test]
fn compressing_never_replaces_and_a_stop_leaves_nothing() {
    let d = dirs();
    file(d.src.join("big.bin"), &"z".repeat(2_000_000));
    let archive = d.dst.join("big.zip");
    let request = Request::Compress {
        sources: vec![d.src.join("big.bin")],
        archive: archive.clone(),
        format: Format::Zip,
        level: Level::Fast,
    };

    let mut stopping = Archivist {
        cancel_after: Some(3),
        ..Archivist::default()
    };
    let stopped = run(&RealFs, &NoTrash, &NoForeignReader, &request, &mut stopping).unwrap();
    assert!(!stopped.completed);
    assert!(names(&d.dst).is_empty());

    file(&archive, "already here");
    let refused = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &request,
        &mut Archivist::default(),
    );
    assert!(matches!(refused, Err(OpError::AlreadyExists(_))));
    assert_eq!(read(&archive), "already here");
}

#[test]
fn undoing_a_compression_trashes_the_archive() {
    let d = dirs();
    file(d.src.join("a.txt"), "a");
    let trash_dir = d.dst.parent().unwrap().join("trash");
    fs::create_dir(&trash_dir).unwrap();
    let trash = FolderTrash::new(&trash_dir);
    let archive = d.dst.join("a.zip");
    let made = run(
        &RealFs,
        &trash,
        &NoForeignReader,
        &Request::Compress {
            sources: vec![d.src.join("a.txt")],
            archive: archive.clone(),
            format: Format::Zip,
            level: Level::Normal,
        },
        &mut Archivist::default(),
    )
    .unwrap();

    undo(&RealFs, &trash, &made.changes, &mut Archivist::default()).unwrap();
    assert!(!archive.exists());
    assert_eq!(read(d.src.join("a.txt")), "a");
}

#[test]
fn the_archive_stays_when_anything_was_left_out_or_cancelled() {
    let d = dirs();
    let trash_dir = d.dst.parent().unwrap().join("trash");
    fs::create_dir(&trash_dir).unwrap();
    let trash = FolderTrash::new(&trash_dir);
    let hostile = d.src.join("evil.tar");
    fs::write(
        &hostile,
        raw_tar(&[
            (b"fine.txt", tar::EntryType::Regular, b"fine"),
            (b"../escaped.txt", tar::EntryType::Regular, b"x"),
        ]),
    )
    .unwrap();
    let trashing = |archive: &Path| Request::Extract {
        archive: archive.to_owned(),
        into: d.dst.clone(),
        layout: Layout::Here,
        trash_archive: true,
    };

    let partial = run(
        &RealFs,
        &trash,
        &NoForeignReader,
        &trashing(&hostile),
        &mut Archivist::default(),
    )
    .unwrap();
    assert!(partial.completed && !partial.skipped.is_empty());
    assert!(hostile.exists(), "an archive with entries left out stays");

    let plain = d.src.join("a.zip");
    fs::write(&plain, zip_of(&[("fine.txt", "new")], None)).unwrap();
    let mut cancelling = Archivist {
        conflicts: [ConflictChoice::Cancel].into(),
        ..Archivist::default()
    };
    let cancelled = run(
        &RealFs,
        &trash,
        &NoForeignReader,
        &trashing(&plain),
        &mut cancelling,
    )
    .unwrap();
    assert!(!cancelled.completed);
    assert!(plain.exists(), "a cancelled extraction keeps its archive");
}

#[test]
fn folders_the_archive_only_implies_get_the_usual_rights() {
    let d = dirs();
    fs::write(
        d.src.join("deep.zip"),
        zip_of(&[("top/inner/a.txt", "a")], None),
    )
    .unwrap();

    run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&d.src.join("deep.zip"), &d.dst, Layout::Here),
        &mut Archivist::default(),
    )
    .unwrap();

    for folder in ["top", "top/inner"] {
        let mode = fs::metadata(d.dst.join(folder))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode & 0o700, 0o700, "{folder}: {mode:o}");
        assert_ne!(mode & 0o055, 0, "{folder} is not private: {mode:o}");
    }
}

/// Stands in for libarchive (D-036): a folder, a file inside it, a file at
/// the top and a hostile `../` name. The top file holds what the reader
/// read from the source it was given. "locked.iso" needs the password
/// "secret".
struct FakeForeign;

impl ForeignReader for FakeForeign {
    fn read_entries(
        &self,
        path: &Path,
        mut source: Box<dyn crate::fs::ReadSeek>,
        password: Option<&str>,
        visit: crate::archive::Visit<'_>,
    ) -> Result<(), ReadError> {
        use crate::archive::{Header, Kind};
        if path.file_name().unwrap().as_bytes() == b"locked.iso" {
            match password {
                None => return Err(ReadError::NeedsPassword),
                Some("secret") => {}
                Some(_) => return Err(ReadError::WrongPassword),
            }
        }
        let mut read = Vec::new();
        source.read_to_end(&mut read)?;
        let entries: [(&[u8], Kind, &[u8]); 4] = [
            (b"sub/", Kind::Directory, b""),
            (b"sub/deep.txt", Kind::File, b"deep"),
            (b"notes.txt", Kind::File, &read),
            (b"../escape.txt", Kind::File, b"out"),
        ];
        for (entry, kind, content) in entries {
            let header = Header {
                name: entry.to_vec(),
                kind,
                mode: Some(0o644),
                modified: None,
                size: content.len() as u64,
            };
            if visit(&header, &mut &content[..])?.is_break() {
                break;
            }
        }
        Ok(())
    }
}

#[test]
fn formats_rustphin_does_not_read_itself_go_through_the_foreign_reader() {
    let d = dirs();
    fs::write(d.src.join("disc.iso"), b"not a format Rustphin knows").unwrap();

    let outcome = run(
        &RealFs,
        &NoTrash,
        &FakeForeign,
        &extract(&d.src.join("disc.iso"), &d.dst, Layout::NewFolder),
        &mut Archivist::default(),
    )
    .unwrap();

    assert!(outcome.completed);
    // The same checks as for Rustphin's own formats: nothing outside.
    assert_eq!(
        names(&d.dst),
        ["disc", "disc/notes.txt", "disc/sub", "disc/sub/deep.txt"]
    );
    // The reader got the archive's content from its start.
    assert_eq!(
        read(d.dst.join("disc/notes.txt")),
        "not a format Rustphin knows"
    );
    assert!(!d.dst.parent().unwrap().join("escape.txt").exists());
    assert!(no_leftovers(&d.dst));
}

#[test]
fn without_a_foreign_reader_an_unknown_format_is_not_an_archive() {
    let d = dirs();
    fs::write(d.src.join("disc.iso"), b"not a format Rustphin knows").unwrap();

    let result = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&d.src.join("disc.iso"), &d.dst, Layout::NewFolder),
        &mut Archivist::default(),
    );

    assert!(
        matches!(result, Err(OpError::NotAnArchive(_))),
        "{result:?}"
    );
    assert!(names(&d.dst).is_empty());
}

#[test]
fn the_foreign_reader_reads_through_the_engines_fs() {
    let d = dirs();
    // Longer than the 512 bytes read to judge the format, so the fault is
    // met by the reader, not by that first look.
    fs::write(d.src.join("disc.iso"), vec![b'x'; 4096]).unwrap();
    let fs = FaultFs::new().failing_reads_after(1024);

    let result = run(
        &fs,
        &NoTrash,
        &FakeForeign,
        &extract(&d.src.join("disc.iso"), &d.dst, Layout::NewFolder),
        &mut Archivist::default(),
    );

    assert!(
        matches!(&result, Err(OpError::Io { source, .. }) if source.to_string() == "injected read fault"),
        "{result:?}"
    );
    assert!(names(&d.dst).is_empty());
}

#[test]
fn the_foreign_reader_gets_the_password_the_user_gives() {
    let d = dirs();
    fs::write(d.src.join("locked.iso"), b"encrypted").unwrap();
    let mut archivist = Archivist {
        passwords: [Some("guess".to_owned()), Some("secret".to_owned())].into(),
        ..Archivist::default()
    };

    let outcome = run(
        &RealFs,
        &NoTrash,
        &FakeForeign,
        &extract(&d.src.join("locked.iso"), &d.dst, Layout::NewFolder),
        &mut archivist,
    )
    .unwrap();

    assert!(outcome.completed);
    assert_eq!(archivist.asked_passwords, [false, true]);
    assert_eq!(read(d.dst.join("locked/sub/deep.txt")), "deep");
}

#[test]
fn parallel_zip_extraction_preserves_contents_links_and_rejects_hostile_entries() {
    let d = dirs();
    let mut bytes = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(Cursor::new(&mut bytes));
        let opts = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
        for i in 0..32 {
            let name = format!("pkg/sub{}/f_{i:02}.txt", i % 4);
            zip.start_file(&name, opts).unwrap();
            zip.write_all(format!("payload-{i}").as_bytes()).unwrap();
        }
        zip.add_symlink("pkg/inside_link", "sub0/f_00.txt", opts)
            .unwrap();
        zip.add_symlink("pkg/escape_link", "../../../etc/passwd", opts)
            .unwrap();
        zip.start_file("../escape.txt", opts).unwrap();
        zip.write_all(b"evil").unwrap();
        zip.finish().unwrap();
    }
    fs::write(d.src.join("many.zip"), bytes).unwrap();

    let outcome = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&d.src.join("many.zip"), &d.dst, Layout::Here),
        &mut Archivist::default(),
    )
    .unwrap();

    assert!(outcome.completed);
    assert_eq!(outcome.skipped.len(), 2);
    for i in 0..32 {
        assert_eq!(
            read(d.dst.join(format!("pkg/sub{}/f_{i:02}.txt", i % 4))),
            format!("payload-{i}")
        );
    }
    assert_eq!(
        fs::read_link(d.dst.join("pkg/inside_link")).unwrap(),
        PathBuf::from("sub0/f_00.txt")
    );
    assert!(!d.dst.join("pkg/escape_link").exists());
    assert!(!d.dst.join("escape.txt").exists());
}

#[test]
fn parallel_zip_falls_back_cleanly_on_duplicate_normalized_paths() {
    let d = dirs();
    let mut bytes = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(Cursor::new(&mut bytes));
        let opts = zip::write::SimpleFileOptions::default();
        for i in 0..20 {
            zip.start_file(format!("pkg/f_{i:02}.txt"), opts).unwrap();
            zip.write_all(b"ok").unwrap();
        }
        // Two different raw names that normalize to the same relative path:
        // must fall back to sequential so the later entry wins deterministically.
        zip.start_file("pkg/./dup.txt", opts).unwrap();
        zip.write_all(b"first").unwrap();
        zip.start_file("pkg/dup.txt", opts).unwrap();
        zip.write_all(b"second").unwrap();
        zip.finish().unwrap();
    }
    fs::write(d.src.join("dup.zip"), bytes).unwrap();

    let outcome = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&d.src.join("dup.zip"), &d.dst, Layout::Here),
        &mut Archivist::default(),
    )
    .unwrap();

    assert!(outcome.completed);
    assert_eq!(read(d.dst.join("pkg/dup.txt")), "second");
}

#[test]
fn parallel_zip_cancels_cleanly_leaving_no_partial_result() {
    let d = dirs();
    let mut bytes = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(Cursor::new(&mut bytes));
        let opts = zip::write::SimpleFileOptions::default();
        let big = vec![b'a'; 200_000];
        for i in 0..24 {
            zip.start_file(format!("pkg/big_{i:02}.bin"), opts).unwrap();
            zip.write_all(&big).unwrap();
        }
        zip.finish().unwrap();
    }
    fs::write(d.src.join("bigmany.zip"), bytes).unwrap();
    let mut archivist = Archivist {
        cancel_after: Some(2),
        ..Archivist::default()
    };

    let outcome = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&d.src.join("bigmany.zip"), &d.dst, Layout::Here),
        &mut archivist,
    )
    .unwrap();

    assert!(!outcome.completed);
    assert!(names(&d.dst).is_empty());
    assert!(outcome.changes.is_empty());
}

#[test]
fn streaming_tar_pipeline_handles_many_files_and_duplicate_override() {
    let d = dirs();
    let mut tar_gz = Vec::new();
    {
        let enc = flate2::write::GzEncoder::new(&mut tar_gz, flate2::Compression::fast());
        let mut tar = tar::Builder::new(enc);
        for i in 0..48 {
            let data = format!("entry-{i}");
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append_data(
                &mut header,
                format!("bundle/d{}/f_{i:02}.txt", i % 4),
                data.as_bytes(),
            )
            .unwrap();
        }
        // Duplicate path after the pipeline threshold: later entry must win.
        let override_data = b"override-winner";
        let mut header = tar::Header::new_gnu();
        header.set_size(override_data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append_data(&mut header, "bundle/d0/f_20.txt", &override_data[..])
            .unwrap();
        tar.into_inner().unwrap().finish().unwrap();
    }
    fs::write(d.src.join("many.tar.gz"), tar_gz).unwrap();

    let outcome = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&d.src.join("many.tar.gz"), &d.dst, Layout::Here),
        &mut Archivist::default(),
    )
    .unwrap();

    assert!(outcome.completed);
    assert!(outcome.skipped.is_empty());
    assert_eq!(read(d.dst.join("bundle/d0/f_20.txt")), "override-winner");
    assert_eq!(read(d.dst.join("bundle/d3/f_47.txt")), "entry-47");
}

#[test]
fn staged_foreign_reader_moves_file_in_place_and_strips_setid_bits() {
    use std::os::unix::fs::PermissionsExt as _;

    struct StagedForeign;
    impl ForeignReader for StagedForeign {
        fn read_entries(
            &self,
            _: &Path,
            _: Box<dyn crate::ReadSeek>,
            _: Option<&str>,
            _: crate::archive::Visit<'_>,
        ) -> Result<(), crate::archive::ReadError> {
            unreachable!("engine should call read_entries_staged")
        }

        fn read_entries_staged(
            &self,
            _: &Path,
            _: Box<dyn crate::ReadSeek>,
            _: Option<&str>,
            staging_parent: &Path,
            visit: crate::archive::VisitStaged<'_>,
        ) -> Result<(), crate::archive::ReadError> {
            let staged_dir = staging_parent.join(".test-staged-tool");
            fs::create_dir_all(&staged_dir)?;
            let staged_file = staged_dir.join("payload.bin");
            fs::write(&staged_file, b"moved-zero-copy")?;
            let header = crate::archive::Header {
                name: b"payload.bin".to_vec(),
                kind: crate::archive::Kind::File,
                mode: Some(0o4755),
                modified: None,
                size: 15,
            };
            let _ = visit(&header, crate::archive::EntryData::Staged(&staged_file))?;
            // File was renamed out of the staging folder without copying.
            assert!(!staged_file.exists());
            let _ = fs::remove_dir_all(&staged_dir);
            Ok(())
        }
    }

    let d = dirs();
    fs::write(d.src.join("packed.rar"), b"fake").unwrap();
    let outcome = run(
        &RealFs,
        &NoTrash,
        &StagedForeign,
        &extract(&d.src.join("packed.rar"), &d.dst, Layout::Here),
        &mut Archivist::default(),
    )
    .unwrap();

    assert!(outcome.completed);
    let landed = d.dst.join("payload.bin");
    assert_eq!(read(&landed), "moved-zero-copy");
    assert_eq!(
        fs::metadata(&landed).unwrap().permissions().mode() & 0o7777,
        0o755
    );
}

#[test]
fn parallel_zip_extracts_stored_deflated_and_bzip2_entries_via_single_parse() {
    let d = dirs();
    let mut bytes = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(Cursor::new(&mut bytes));
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .unix_permissions(0o640);
        let deflated = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .unix_permissions(0o755);
        let bzip = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Bzip2)
            .unix_permissions(0o644);
        let mut dir_opts = zip::write::FullFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .unix_permissions(0o755);
        let _ = dir_opts.add_extra_field(0x5455, vec![1, 0x00, 0x2f, 0x54, 0x65], false);
        zip.add_directory("mix/", dir_opts).unwrap();
        for i in 0..10 {
            zip.start_file(format!("mix/s_{i:02}.txt"), stored).unwrap();
            zip.write_all(format!("stored-{i}").as_bytes()).unwrap();
            zip.start_file(format!("mix/d_{i:02}.txt"), deflated)
                .unwrap();
            zip.write_all(format!("deflated-{i}-{}", "x".repeat(64)).as_bytes())
                .unwrap();
        }
        zip.start_file("mix/exotic.bz2.txt", bzip).unwrap();
        zip.write_all(b"bzip2-payload-content").unwrap();
        zip.add_symlink("mix/good_link", "s_00.txt", stored)
            .unwrap();
        zip.add_symlink("mix/bad_link", "../../outside", stored)
            .unwrap();
        zip.start_file("../evil.txt", stored).unwrap();
        zip.write_all(b"nope").unwrap();
        zip.finish().unwrap();
    }
    fs::write(d.src.join("mix.zip"), bytes).unwrap();

    let outcome = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&d.src.join("mix.zip"), &d.dst, Layout::Here),
        &mut Archivist::default(),
    )
    .unwrap();

    assert!(outcome.completed);
    assert_eq!(outcome.skipped.len(), 2);
    assert_eq!(read(d.dst.join("mix/s_09.txt")), "stored-9");
    assert!(read(d.dst.join("mix/d_05.txt")).starts_with("deflated-5-"));
    assert_eq!(
        read(d.dst.join("mix/exotic.bz2.txt")),
        "bzip2-payload-content"
    );
    assert_eq!(
        fs::read_link(d.dst.join("mix/good_link")).unwrap(),
        PathBuf::from("s_00.txt")
    );
    assert_eq!(
        fs::metadata(d.dst.join("mix/d_00.txt"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o755
    );
    assert_eq!(
        std::os::unix::fs::MetadataExt::mtime(&fs::metadata(d.dst.join("mix")).unwrap()),
        i64::from(u32::from_le_bytes([0x00, 0x2f, 0x54, 0x65]))
    );
    assert!(!d.dst.join("mix/bad_link").exists());
    assert!(!d.dst.join("evil.txt").exists());
}

#[test]
fn parallel_seven_z_extracts_multiblock_with_empty_files_modes_hostile_paths_and_passwords() {
    use sevenz_rust2::{
        ArchiveEntry, ArchiveWriter, Password, SourceReader, encoder_options::Lzma2Options,
        prepare_block,
    };
    use std::sync::Arc;

    let build_7z = |password: Option<&str>, include_hostile: bool| -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        let mut writer = ArchiveWriter::new(&mut out).unwrap();
        let mut methods_vec = vec![sevenz_rust2::EncoderConfiguration::from(
            Lzma2Options::from_level(1),
        )];
        if let Some(pw) = password {
            methods_vec.push(sevenz_rust2::EncoderConfiguration::from(
                sevenz_rust2::encoder_options::AesEncoderOptions::new(Password::from(pw)),
            ));
        }
        let methods = Arc::new(methods_vec);
        let make_entry = |name: &str, is_dir: bool, mode: u32, mtime: u64| {
            let mut e = if is_dir {
                ArchiveEntry::new_directory(name)
            } else {
                ArchiveEntry::new_file(name)
            };
            e.has_windows_attributes = true;
            let ty = if is_dir { 0o040_000 } else { 0o100_000 };
            e.windows_attributes = 0x8000 | ((ty | mode) << 16);
            if is_dir {
                e.windows_attributes |= 0x10;
            }
            e.has_last_modified_date = true;
            e.last_modified_date = (std::time::UNIX_EPOCH + std::time::Duration::from_secs(mtime))
                .try_into()
                .unwrap();
            e
        };
        writer
            .push_archive_entry::<&[u8]>(make_entry("bundle", true, 0o755, 1_700_000_000), None)
            .unwrap();
        let mut empty = make_entry("bundle/empty.txt", false, 0o644, 1_700_000_010);
        empty.has_stream = false;
        writer.push_archive_entry::<&[u8]>(empty, None).unwrap();
        for b in 0..3 {
            let data = format!("block-{b}-{}", "z".repeat(4096)).into_bytes();
            let entries = vec![make_entry(
                &format!("bundle/b{b}.txt"),
                false,
                if b == 1 { 0o755 } else { 0o640 },
                1_700_000_100 + b as u64,
            )];
            let readers = vec![SourceReader::new(Cursor::new(data))];
            let block = prepare_block(Arc::clone(&methods), entries, readers).unwrap();
            writer.push_prepared_block(block).unwrap();
        }
        if include_hostile {
            let entries = vec![make_entry("../escape.txt", false, 0o644, 1_700_000_200)];
            let readers = vec![SourceReader::new(Cursor::new(b"evil".to_vec()))];
            let block = prepare_block(Arc::clone(&methods), entries, readers).unwrap();
            writer.push_prepared_block(block).unwrap();
        }
        writer.finish().unwrap();
        out.into_inner()
    };

    let d = dirs();
    let plain = d.src.join("multi.7z");
    fs::write(&plain, build_7z(None, true)).unwrap();
    let outcome = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&plain, &d.dst, Layout::Here),
        &mut Archivist::default(),
    )
    .unwrap();
    assert!(outcome.completed);
    assert_eq!(outcome.skipped.len(), 1);
    assert_eq!(fs::read(d.dst.join("bundle/empty.txt")).unwrap(), b"");
    assert_eq!(
        fs::metadata(d.dst.join("bundle/b1.txt"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o755
    );
    assert_eq!(
        std::os::unix::fs::MetadataExt::mtime(&fs::metadata(d.dst.join("bundle/b2.txt")).unwrap()),
        1_700_000_102
    );
    for b in 0..3 {
        assert_eq!(
            read(d.dst.join(format!("bundle/b{b}.txt"))),
            format!("block-{b}-{}", "z".repeat(4096))
        );
    }
    assert!(!d.dst.join("escape.txt").exists());

    let locked = d.src.join("locked.7z");
    fs::write(&locked, build_7z(Some("open-sesame"), false)).unwrap();
    let out_pw = d.dst.join("pw");
    fs::create_dir(&out_pw).unwrap();
    let mut archivist = Archivist {
        passwords: [Some("nope".to_owned()), Some("open-sesame".to_owned())].into(),
        ..Archivist::default()
    };
    let pw_outcome = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&locked, &out_pw, Layout::Here),
        &mut archivist,
    )
    .unwrap();
    assert!(pw_outcome.completed);
    assert_eq!(archivist.asked_passwords, [false, true]);
    assert!(read(out_pw.join("bundle/b0.txt")).starts_with("block-0-"));
}

#[test]
fn upgraded_streaming_pipeline_handles_large_files_and_conflicts() {
    let d = dirs();
    let mut tar_gz = Vec::new();
    let large_sizes = [512 * 1024usize, 1024 * 1024, 2 * 1024 * 1024, 700 * 1024];
    {
        let enc = flate2::write::GzEncoder::new(&mut tar_gz, flate2::Compression::fast());
        let mut tar = tar::Builder::new(enc);
        // 24 pipelined small/medium files (<= 256 KiB) crossing PIPELINE_MIN_FILES (16).
        for i in 0..24usize {
            let sz = 64 * 1024 + (i % 4) * 32 * 1024;
            let data = vec![b'0' + (i as u8 % 10); sz];
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            tar.append_data(&mut h, format!("pipe/small_{i:02}.bin"), &data[..])
                .unwrap();
        }
        // Large files (> 256 KiB) interleaved after the writer pool starts.
        for (i, &sz) in large_sizes.iter().enumerate() {
            let data = vec![b'a' + (i as u8); sz];
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            tar.append_data(&mut h, format!("pipe/big_{i}.bin"), &data[..])
                .unwrap();
        }
        // Duplicate overrides for both a pipelined file and a large file.
        for name in ["pipe/small_20.bin", "pipe/big_0.bin"] {
            let win = b"winner-bytes";
            let mut h = tar::Header::new_gnu();
            h.set_size(win.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            tar.append_data(&mut h, name, &win[..]).unwrap();
        }

        // File-over-dir conflict: `pipe/slot` starts as a directory, then a file.
        let mut hd = tar::Header::new_gnu();
        hd.set_entry_type(tar::EntryType::Directory);
        hd.set_size(0);
        hd.set_mode(0o755);
        hd.set_cksum();
        tar.append_data(&mut hd, "pipe/slot", std::io::empty())
            .unwrap();
        let mut hf = tar::Header::new_gnu();
        hf.set_size(4);
        hf.set_mode(0o644);
        hf.set_cksum();
        tar.append_data(&mut hf, "pipe/slot", &b"file"[..]).unwrap();

        // Dir-over-file conflict: `pipe/filedir` starts as a file, then a dir.
        let mut hf2 = tar::Header::new_gnu();
        hf2.set_size(4);
        hf2.set_mode(0o644);
        hf2.set_cksum();
        tar.append_data(&mut hf2, "pipe/filedir", &b"orig"[..])
            .unwrap();
        let mut hd2 = tar::Header::new_gnu();
        hd2.set_entry_type(tar::EntryType::Directory);
        hd2.set_size(0);
        hd2.set_mode(0o755);
        hd2.set_cksum();
        tar.append_data(&mut hd2, "pipe/filedir", std::io::empty())
            .unwrap();
        tar.into_inner().unwrap().finish().unwrap();
    }
    fs::write(d.src.join("pipe.tar.gz"), tar_gz).unwrap();

    let outcome = run(
        &RealFs,
        &NoTrash,
        &NoForeignReader,
        &extract(&d.src.join("pipe.tar.gz"), &d.dst, Layout::Here),
        &mut Archivist::default(),
    )
    .unwrap();

    assert!(outcome.completed);
    // Both incompatible file/dir clashes are reported as skipped safely.
    assert_eq!(outcome.skipped.len(), 2);
    assert_eq!(read(d.dst.join("pipe/small_20.bin")), "winner-bytes");
    assert_eq!(
        fs::read(d.dst.join("pipe/small_23.bin")).unwrap(),
        vec![b'3'; 64 * 1024 + 3 * 32 * 1024]
    );
    assert_eq!(read(d.dst.join("pipe/big_0.bin")), "winner-bytes");
    assert_eq!(
        fs::read(d.dst.join("pipe/big_1.bin")).unwrap().len(),
        1024 * 1024
    );
    assert_eq!(
        fs::read(d.dst.join("pipe/big_2.bin")).unwrap().len(),
        2 * 1024 * 1024
    );
    assert_eq!(
        fs::read(d.dst.join("pipe/big_3.bin")).unwrap(),
        vec![b'd'; 700 * 1024]
    );
    assert!(d.dst.join("pipe/slot").is_dir());
    assert_eq!(read(d.dst.join("pipe/filedir")), "orig");
}

/// `tar -c .` writes a first entry `./`. The notice said "with problems".
#[test]
fn the_archive_s_own_top_folder_is_not_left_out() {
    let d = dirs();
    let tar = raw_tar(&[
        (b"./", tar::EntryType::Directory, b""),
        (b"./a.txt", tar::EntryType::Regular, b"a"),
    ]);
    let outcome = extract_tar(&d, tar);
    assert!(outcome.skipped.is_empty(), "{:?}", outcome.skipped);
    let d = dirs();
    let empty_name = raw_tar(&[
        (b"./", tar::EntryType::Regular, b"lost"),
        (b"./b.txt", tar::EntryType::Regular, b"b"),
    ]);
    assert_eq!(extract_tar(&d, empty_name).skipped.len(), 1, "a file is");
}
