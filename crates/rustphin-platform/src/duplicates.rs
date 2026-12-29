//! Files with the same content below a folder (I-10). Sizes are compared
//! first, then the start of each file, then all of it. Call from a
//! background thread.

use std::{
    collections::{HashMap, HashSet},
    fs, io,
    io::Read as _,
    os::unix::fs::MetadataExt as _,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

use sha2::{Digest as _, Sha256};

use crate::{
    checksum::{self, Algorithm},
    file_read::open_regular,
};

/// How much of the start of a file is compared before all of it.
const START: u64 = 64 * 1024;

/// One of several files with the same content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copy {
    /// Where it is.
    pub path: PathBuf,
    /// When it was changed last, in seconds since the Unix epoch.
    pub modified: i64,
}

/// Files with the same content, the oldest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copies {
    /// The size of each, in bytes.
    pub size: u64,
    /// The files: 2 or more.
    pub files: Vec<Copy>,
}

/// What a search found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// The files with copies, those that waste the most space first.
    pub groups: Vec<Copies>,
    /// Files and folders that could not be read.
    pub unreadable: u64,
}

/// How far a search is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Files found so far.
    Listing(u64),
    /// Files compared, of those that share their size with another.
    Comparing(u64, u64),
}

/// Finds the files below `folder` whose content is the same. Hidden files and
/// what is in hidden folders belong to programs, such as Git, that need each
/// copy: they are left out. So are links and empty files, other filesystems are not entered, and a file with
/// several names (hard links) counts once: it takes its space once. `None`
/// when `stop` was set.
pub fn find(
    folder: &Path,
    stop: &AtomicBool,
    said: &mut dyn FnMut(Step),
) -> io::Result<Option<Found>> {
    let device = fs::metadata(folder)?.dev();
    let mut found = Found::default();
    let mut by_size: HashMap<u64, Vec<Copy>> = HashMap::new();
    let mut linked: HashSet<u64> = HashSet::new();
    let mut listed = 0;
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = fs::read_dir(&folder) else {
            found.unreadable += 1;
            continue;
        };
        for entry in entries {
            if stop.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let Ok((path, meta)) = entry.and_then(|entry| Ok((entry.path(), entry.metadata()?)))
            else {
                found.unreadable += 1;
                continue;
            };
            let hidden = |name: &std::ffi::OsStr| name.as_encoded_bytes().starts_with(b".");
            if path.file_name().is_some_and(hidden) {
                continue;
            }
            if meta.is_dir() && meta.dev() == device {
                folders.push(path);
            } else if meta.is_file()
                && meta.len() > 0
                && (meta.nlink() == 1 || linked.insert(meta.ino()))
            {
                listed += 1;
                let modified = meta.mtime();
                by_size
                    .entry(meta.len())
                    .or_default()
                    .push(Copy { path, modified });
            }
        }
        said(Step::Listing(listed));
    }
    by_size.retain(|_, files| files.len() > 1);
    let total = by_size.values().map(|files| files.len() as u64).sum();
    let mut done = 0;
    for (size, files) in by_size {
        let count = files.len() as u64;
        for alike in split(files, &mut found.unreadable, |path| {
            start_of(path).map(Some)
        })? {
            let same = if size <= START {
                vec![alike]
            } else {
                split(alike, &mut found.unreadable, |path| {
                    checksum::calculate(path, Algorithm::Sha256, stop, &AtomicU64::new(0))
                })?
            };
            found.groups.extend(same.into_iter().map(|mut files| {
                files.sort_by(|a, b| (a.modified, &a.path).cmp(&(b.modified, &b.path)));
                Copies { size, files }
            }));
        }
        if stop.load(Ordering::Relaxed) {
            return Ok(None);
        }
        done += count;
        said(Step::Comparing(done, total));
    }
    let wasted = |group: &Copies| group.size.saturating_mul(group.files.len() as u64 - 1);
    found.groups.sort_by(|a, b| {
        let by_waste = wasted(b).cmp(&wasted(a));
        by_waste.then_with(|| a.files[0].path.cmp(&b.files[0].path))
    });
    Ok(Some(found))
}

/// Splits `files` by what `print` gives for each, without those that nothing
/// else equals.
fn split(
    files: Vec<Copy>,
    unreadable: &mut u64,
    print: impl Fn(&Path) -> io::Result<Option<String>>,
) -> io::Result<Vec<Vec<Copy>>> {
    let mut alike: HashMap<String, Vec<Copy>> = HashMap::new();
    for file in files {
        match print(&file.path) {
            Ok(Some(print)) => alike.entry(print).or_default().push(file),
            // Stopped: the caller sees it too.
            Ok(None) => return Ok(Vec::new()),
            Err(_) => *unreadable += 1,
        }
    }
    Ok(alike
        .into_values()
        .filter(|files| files.len() > 1)
        .collect())
}

/// A checksum of the start of a file.
fn start_of(path: &Path) -> io::Result<String> {
    let mut start = Vec::new();
    open_regular(path)?.take(START).read_to_end(&mut start)?;
    Ok(checksum::hex_encode(&Sha256::digest(&start)))
}

/// Those of `chosen` that may go: each still has the content of a file of its
/// group that stays, read again now, byte for byte. So the last copy of a
/// content never goes, whatever changed since the search.
pub fn safe_to_remove(groups: &[Copies], chosen: &HashSet<PathBuf>) -> Vec<PathBuf> {
    let mut safe = Vec::new();
    for group in groups {
        let (go, stay): (Vec<&Copy>, Vec<&Copy>) = group
            .files
            .iter()
            .partition(|file| chosen.contains(&file.path));
        for file in go {
            let twin = |kept: &&Copy| same_content(&kept.path, &file.path).unwrap_or(false);
            if stay.iter().any(twin) {
                safe.push(file.path.clone());
            }
        }
    }
    safe
}

/// Whether 2 different files hold the same bytes.
fn same_content(a: &Path, b: &Path) -> io::Result<bool> {
    let real = |path: &Path| {
        fs::symlink_metadata(path).map(|meta| (meta.dev(), meta.ino(), meta.is_file()))
    };
    let (of_a, of_b) = (real(a)?, real(b)?);
    // The same file by 2 names now, or a link in its place.
    if (of_a.0, of_a.1) == (of_b.0, of_b.1) || !of_a.2 || !of_b.2 {
        return Ok(false);
    }
    let (mut a, mut b) = (open_regular(a)?, open_regular(b)?);
    let (mut left, mut right) = (vec![0; 1 << 20], vec![0; 1 << 20]);
    loop {
        let read = a.read(&mut left)?;
        if read == 0 {
            return Ok(b.read(&mut right[..1])? == 0);
        }
        if b.read_exact(&mut right[..read]).is_err() || left[..read] != right[..read] {
            return Ok(false);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// 2 large files that differ only at their end, and copies of them.
    fn tree() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();
        let mut large = vec![7; 200_000];
        fs::write(dir.path().join("a.bin"), &large).unwrap();
        fs::write(dir.path().join("sub/b.bin"), &large).unwrap();
        large[199_999] = 8;
        fs::write(dir.path().join("end differs.bin"), &large).unwrap();
        for name in ["x", "sub/x", "sub/y"] {
            fs::write(dir.path().join(name), "small").unwrap();
        }
        fs::write(dir.path().join("alone"), "other").unwrap();
        fs::create_dir(dir.path().join(".git")).unwrap();
        fs::write(dir.path().join(".git/x"), "small").unwrap();
        fs::write(dir.path().join(".x"), "small").unwrap();
        fs::write(dir.path().join("empty 1"), "").unwrap();
        fs::write(dir.path().join("empty 2"), "").unwrap();
        fs::hard_link(dir.path().join("alone"), dir.path().join("same file")).unwrap();
        std::os::unix::fs::symlink("a.bin", dir.path().join("link")).unwrap();
        dir
    }

    fn search(folder: &Path) -> Found {
        find(folder, &AtomicBool::new(false), &mut |_| {})
            .unwrap()
            .unwrap()
    }

    #[test]
    fn only_files_with_the_same_content_are_copies_of_each_other() {
        let dir = tree();
        let found = search(dir.path());
        let names: Vec<(u64, Vec<String>)> = found
            .groups
            .iter()
            .map(|group| {
                let name = |file: &Copy| {
                    let inside = file.path.strip_prefix(dir.path()).unwrap();
                    inside.to_string_lossy().into_owned()
                };
                let mut names: Vec<_> = group.files.iter().map(name).collect();
                names.sort();
                (group.size, names)
            })
            .collect();
        let owned = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        assert_eq!(
            names,
            [
                (200_000, owned(&["a.bin", "sub/b.bin"])),
                (5, owned(&["sub/x", "sub/y", "x"]))
            ]
        );
        assert_eq!(found.unreadable, 0);
    }

    #[test]
    fn a_stopped_search_finds_nothing() {
        let dir = tree();
        let stopped = AtomicBool::new(true);
        assert_eq!(find(dir.path(), &stopped, &mut |_| {}).unwrap(), None);
    }

    #[test]
    fn the_last_copy_stays_whatever_was_chosen_or_changed_since() {
        let dir = tree();
        let groups = search(dir.path()).groups;
        let path = |name: &str| dir.path().join(name);
        let safe = |names: &[&str]| {
            let chosen = names.iter().map(|name| path(name)).collect();
            safe_to_remove(&groups, &chosen)
        };
        assert_eq!(safe(&["sub/b.bin"]), [path("sub/b.bin")]);
        assert!(safe(&["a.bin", "sub/b.bin"]).is_empty(), "both chosen");
        // The one that stays changed, at the same size.
        fs::write(path("a.bin"), vec![9; 200_000]).unwrap();
        assert!(safe(&["sub/b.bin"]).is_empty());
        // Or it is now only another name of the one that goes.
        fs::remove_file(path("a.bin")).unwrap();
        fs::hard_link(path("sub/b.bin"), path("a.bin")).unwrap();
        assert!(safe(&["sub/b.bin"]).is_empty());
    }
}
