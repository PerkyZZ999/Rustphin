//! What takes the space in one local folder (W-276): its entries, each with
//! the blocks it has on the disk, as `du` counts them.
//!
//! The walk is the folder sizes' own (`tree_size`), so it follows no
//! symbolic link and enters no other mount. A file with several links counts
//! once in the whole folder, in the entry that the walk meets it in first.

use std::{
    ffi::OsStr,
    io,
    mem::MaybeUninit,
    os::{
        fd::{AsFd, OwnedFd},
        unix::ffi::OsStrExt,
    },
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

use rustix::{
    fs::{AtFlags, FileType, Mode, OFlags, RawDir, ResolveFlags, StatxFlags},
    io::Errno,
};
use rustphin_core::Found;

use crate::tree_size::{BLOCK, Linked, TreeWalker, local_filesystem};

/// What an entry of the folder is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartKind {
    /// A folder, whose space [`Listing::measure`] tells.
    Folder,
    /// A file, a link or a special file.
    File,
    /// A folder where another filesystem is mounted: it takes no space here.
    Mount,
}

/// One entry of the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// Its name, as the filesystem has it.
    pub name: Vec<u8>,
    /// What it is.
    pub kind: PartKind,
    /// The bytes it has on the disk; 0 for a folder until it is measured.
    pub bytes: u64,
}

/// Why a folder's disk usage cannot be told.
#[derive(Debug)]
pub enum UsageError {
    /// A remote filesystem, FUSE, or one that the kernel makes up.
    NotLocal,
    /// The folder cannot be read.
    Unreadable(io::Error),
}

impl std::fmt::Display for UsageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotLocal => {
                f.write_str("Disk Usage measures folders on local disks. Choose a local folder.")
            }
            Self::Unreadable(error) => write!(f, "This folder could not be read: {error}."),
        }
    }
}

impl std::error::Error for UsageError {}

impl From<Errno> for UsageError {
    fn from(error: Errno) -> Self {
        Self::Unreadable(error.into())
    }
}

/// The entries of a folder, its files measured and its folders not yet.
#[derive(Debug)]
pub struct Listing {
    /// The entries, in the order of the listing. The place of a folder here
    /// is the number that [`Listing::measure`] tells its space under.
    pub parts: Vec<Part>,
    /// Entries that could not be read.
    pub unreadable: u64,
    folder: PathBuf,
    linked: Linked,
}

/// Lists `folder` and measures its files. Nothing is mounted for it.
pub fn list(folder: &Path) -> Result<Listing, UsageError> {
    let dir = rustix::fs::open(
        folder,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    if !local_filesystem(dir.as_fd())? {
        return Err(UsageError::NotLocal);
    }
    let mut listing = Listing {
        parts: Vec::new(),
        unreadable: 0,
        folder: folder.to_owned(),
        linked: Linked::new(),
    };
    let mut buffer = vec![MaybeUninit::<u8>::uninit(); 64 * 1024];
    let mut entries = RawDir::new(&dir, &mut buffer);
    while let Some(entry) = entries.next() {
        let entry = entry?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        let stat = rustix::fs::statx(
            &dir,
            name,
            AtFlags::SYMLINK_NOFOLLOW | AtFlags::NO_AUTOMOUNT,
            StatxFlags::TYPE | StatxFlags::BLOCKS | StatxFlags::NLINK | StatxFlags::INO,
        );
        let stat = match stat {
            Ok(stat) => stat,
            // It went away meanwhile.
            Err(Errno::NOENT) => continue,
            Err(_) => {
                listing.unreadable += 1;
                continue;
            }
        };
        let file_type = FileType::from_raw_mode(stat.stx_mode.into());
        let (kind, bytes) = if file_type.is_dir() {
            if mounted_on(&dir, name.to_bytes()) {
                (PartKind::Mount, 0)
            } else {
                (PartKind::Folder, 0)
            }
        } else {
            let first = stat.stx_nlink < 2
                || listing
                    .linked
                    .insert((stat.stx_dev_major, stat.stx_dev_minor, stat.stx_ino));
            (
                PartKind::File,
                if first { stat.stx_blocks * BLOCK } else { 0 },
            )
        };
        listing.parts.push(Part {
            name: name.to_bytes().to_vec(),
            kind,
            bytes,
        });
    }
    Ok(listing)
}

/// Whether another filesystem, or a bind mount, is on the folder `name`.
fn mounted_on(dir: &OwnedFd, name: &[u8]) -> bool {
    rustix::fs::openat2(
        dir,
        name,
        OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::NO_XDEV | ResolveFlags::NO_SYMLINKS,
    )
    .is_err_and(|error| error == Errno::XDEV)
}

impl Listing {
    /// Measures the folders until all are done or `cancelled` says to stop,
    /// telling `found` each folder's space, so far and then in all.
    pub fn measure(self, cancelled: &dyn Fn() -> bool, found: &mut Found<'_>) {
        let folders: Vec<(u32, PathBuf)> = self
            .parts
            .iter()
            .enumerate()
            .filter(|(_, part)| part.kind == PartKind::Folder)
            .filter_map(|(at, part)| {
                let path = self.folder.join(OsStr::from_bytes(&part.name));
                Some((u32::try_from(at).ok()?, path))
            })
            .collect();
        let at = AtomicUsize::new(0);
        let next = || folders.get(at.fetch_add(1, Ordering::Relaxed)).cloned();
        TreeWalker::for_disk_usage().walk(self.linked, &next, cancelled, found);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::{collections::HashMap, fs, os::unix::fs::MetadataExt};

    use rustphin_core::{FolderCount, FolderTotal};

    use super::*;

    /// The space of each entry of `folder`, by name.
    fn space(folder: &Path) -> HashMap<Vec<u8>, u64> {
        let listing = list(folder).unwrap();
        let parts = listing.parts.clone();
        let mut space: HashMap<Vec<u8>, u64> = parts
            .iter()
            .map(|part| (part.name.clone(), part.bytes))
            .collect();
        listing.measure(&|| false, &mut |found| {
            for (id, count) in found {
                if let FolderCount::Counted(FolderTotal { bytes, .. }) = count {
                    space.insert(parts[*id as usize].name.clone(), *bytes);
                }
            }
        });
        space
    }

    fn blocks(path: &Path) -> u64 {
        fs::symlink_metadata(path).unwrap().blocks() * BLOCK
    }

    /// Writes a file through to the disk: some filesystems give it its blocks
    /// only then.
    fn write(path: impl AsRef<Path>, content: impl AsRef<[u8]>) {
        fs::write(&path, content).unwrap();
        fs::File::open(path).unwrap().sync_all().unwrap();
    }

    #[test]
    fn space_is_the_blocks_on_the_disk_and_not_the_length() {
        let dir = tempfile::tempdir().unwrap();
        let inner = dir.path().join("inner");
        fs::create_dir(&inner).unwrap();
        // Enough names that the folder itself takes blocks, where the
        // filesystem gives folders any.
        for n in 0..300 {
            fs::File::create(inner.join(format!("an empty file {n}"))).unwrap();
        }
        write(inner.join("full"), vec![7; 100_000]);
        // 1 GiB long, with nothing on the disk.
        let sparse = fs::File::create(inner.join("sparse")).unwrap();
        sparse.set_len(1 << 30).unwrap();
        sparse.sync_all().unwrap();
        write(dir.path().join("file"), vec![7; 50_000]);
        let expected = blocks(&inner) + blocks(&inner.join("full")) + blocks(&inner.join("sparse"));
        let space = space(dir.path());
        assert!(expected < 1 << 20, "the fixture's file is sparse");
        assert_eq!(space[&b"inner"[..]], expected);
        assert_eq!(
            space[&b"file"[..]],
            blocks(&dir.path().join("file")),
            "a file directly in the folder"
        );
    }

    #[test]
    fn a_file_with_several_links_counts_once_in_the_whole_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        for name in ["one", "two", "three"] {
            fs::create_dir(path(name)).unwrap();
        }
        write(path("one/data"), vec![7; 200_000]);
        fs::hard_link(path("one/data"), path("two/data")).unwrap();
        fs::hard_link(path("one/data"), path("two/again")).unwrap();
        // This one is met by the listing, before any folder.
        write(path("shared"), vec![7; 300_000]);
        fs::hard_link(path("shared"), path("three/shared")).unwrap();
        let folders: u64 = ["one", "two", "three"]
            .iter()
            .map(|name| blocks(&path(name)))
            .sum();
        let space = space(dir.path());
        assert_eq!(
            space.values().sum::<u64>(),
            folders + blocks(&path("one/data")) + blocks(&path("shared"))
        );
        assert_eq!(space[&b"shared"[..]], blocks(&path("shared")));
        assert_eq!(space[&b"three"[..]], blocks(&path("three")));
    }

    #[test]
    fn a_name_that_is_not_utf_8_is_measured_and_a_link_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let odd = dir.path().join(OsStr::from_bytes(b"caf\xe9"));
        fs::create_dir(&odd).unwrap();
        write(odd.join("file"), vec![7; 100_000]);
        std::os::unix::fs::symlink(&odd, dir.path().join("link")).unwrap();
        let space = space(dir.path());
        assert_eq!(
            space[&b"caf\xe9"[..]],
            blocks(&odd) + blocks(&odd.join("file"))
        );
        assert_eq!(space[&b"link"[..]], blocks(&dir.path().join("link")));
    }

    #[test]
    fn a_mounted_folder_is_told_apart_and_a_made_up_filesystem_is_refused() {
        // Every Linux system has /proc mounted on a folder of the root.
        let root = list(Path::new("/")).unwrap();
        let proc = root.parts.iter().find(|part| part.name == b"proc").unwrap();
        assert_eq!((proc.kind, proc.bytes), (PartKind::Mount, 0));
        assert!(matches!(
            list(Path::new("/proc")),
            Err(UsageError::NotLocal)
        ));
        assert!(matches!(
            list(Path::new("/no/such/folder")),
            Err(UsageError::Unreadable(_))
        ));
    }
}
