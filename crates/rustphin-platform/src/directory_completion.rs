//! Directory names offered while the user edits a local location.

use std::{
    collections::BTreeSet,
    ffi::{OsStr, OsString},
    io,
    mem::MaybeUninit,
    os::unix::ffi::OsStrExt,
    path::Path,
};

use rustix::fs::{AtFlags, FileType, Mode, OFlags, RawDir};

/// The largest number of names a location suggestion list shows.
const LIMIT: usize = 7;

/// Buffer size for `getdents64` directory reads.
const RAW_DIR_BUF: usize = 32 * 1024;

fn is_dir_entry(dir: &rustix::fd::OwnedFd, name: &std::ffi::CStr, kind: FileType) -> bool {
    match kind {
        FileType::Directory => true,
        FileType::Symlink | FileType::Unknown => rustix::fs::statat(dir, name, AtFlags::empty())
            .is_ok_and(|st| FileType::from_raw_mode(st.st_mode) == FileType::Directory),
        _ => false,
    }
}

/// Reads at most [`LIMIT`] matching folder names into the result, in byte order.
/// A leading dot is required to match a hidden folder. Call off the UI thread.
/// A cancelled scan yields no suggestions, including any it found already.
pub fn folders(
    parent: &Path,
    prefix: &[u8],
    cancelled: impl Fn() -> bool,
) -> io::Result<Vec<OsString>> {
    if cancelled() {
        return Ok(Vec::new());
    }
    let dir = rustix::fs::open(
        parent,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(io::Error::from)?;
    let mut buf = vec![MaybeUninit::<u8>::uninit(); RAW_DIR_BUF];
    let mut raw = RawDir::new(&dir, buf.as_mut_slice());
    let mut matching: BTreeSet<OsString> = BTreeSet::new();
    while let Some(entry) = raw.next() {
        if cancelled() {
            return Ok(Vec::new());
        }
        let entry = entry.map_err(io::Error::from)?;
        let cname = entry.file_name();
        let bytes = cname.to_bytes();
        if bytes == b"." || bytes == b".." {
            continue;
        }
        if !bytes.starts_with(prefix) || (bytes.starts_with(b".") && !prefix.starts_with(b".")) {
            continue;
        }
        if matching.len() == LIMIT
            && matching
                .last()
                .is_some_and(|last| bytes > last.as_encoded_bytes())
        {
            continue;
        }
        // An entry can disappear during the scan. A broken link is not a folder.
        if is_dir_entry(&dir, cname, entry.file_type()) {
            matching.insert(OsStr::from_bytes(bytes).to_os_string());
            if matching.len() > LIMIT {
                matching.pop_last();
            }
        }
    }
    Ok(matching.into_iter().collect())
}

/// The most folders the folder tree shows in one folder.
pub const SUBFOLDER_LIMIT: usize = 10_000;

/// The folders directly in `parent`, links to folders included, for the
/// Folders panel (W-242): hidden ones too, in no order, at most
/// [`SUBFOLDER_LIMIT`]. Call off the UI thread.
pub fn subfolders(parent: &Path) -> io::Result<Vec<OsString>> {
    entries(parent, true).map(|found| found.into_iter().map(|(name, _)| name).collect())
}

/// The entries directly in `parent`, each with whether it is a folder or
/// a link to one, for the Columns view (W-245): hidden ones too, in no
/// order, at most [`SUBFOLDER_LIMIT`] of them; only folders with
/// `folders_only`. Call off the UI thread.
pub fn entries(parent: &Path, folders_only: bool) -> io::Result<Vec<(OsString, bool)>> {
    let dir = rustix::fs::open(
        parent,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(io::Error::from)?;
    let mut buf = vec![MaybeUninit::<u8>::uninit(); RAW_DIR_BUF];
    let mut raw = RawDir::new(&dir, buf.as_mut_slice());
    let mut found = Vec::new();
    while let Some(entry) = raw.next() {
        let Ok(entry) = entry else {
            continue;
        };
        let cname = entry.file_name();
        let bytes = cname.to_bytes();
        if bytes == b"." || bytes == b".." {
            continue;
        }
        // An entry can disappear during the scan. A broken link is not a folder.
        let folder = is_dir_entry(&dir, cname, entry.file_type());
        if folder || !folders_only {
            found.push((OsStr::from_bytes(bytes).to_os_string(), folder));
            if found.len() == SUBFOLDER_LIMIT {
                break;
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn subfolders_are_the_folders_and_links_to_folders_hidden_ones_included() -> std::io::Result<()>
    {
        let root = tempfile::tempdir()?;
        fs::create_dir(root.path().join("music"))?;
        fs::create_dir(root.path().join(".config"))?;
        fs::write(root.path().join("notes.txt"), b"file")?;
        std::os::unix::fs::symlink("music", root.path().join("tunes"))?;
        std::os::unix::fs::symlink("missing", root.path().join("broken"))?;
        let mut names = subfolders(root.path())?;
        names.sort();
        assert_eq!(names, [".config", "music", "tunes"]);
        let mut all = entries(root.path(), false)?;
        all.sort();
        let all: Vec<(&str, bool)> = all
            .iter()
            .map(|(name, folder)| (name.to_str().unwrap_or_default(), *folder))
            .collect();
        assert_eq!(
            all,
            [
                (".config", true),
                ("broken", false),
                ("music", true),
                ("notes.txt", false),
                ("tunes", true)
            ]
        );
        Ok(())
    }

    #[test]
    fn returns_the_first_seven_matching_folders_in_byte_order() -> std::io::Result<()> {
        let root = tempfile::tempdir()?;
        for name in [
            "item8", "item7", "item6", "item5", "item4", "item3", "item2", "item1", ".item",
        ] {
            fs::create_dir(root.path().join(name))?;
        }
        fs::write(root.path().join("item0"), b"file")?;
        let result = folders(root.path(), b"item", || false)?;
        assert_eq!(
            result,
            [
                "item1", "item2", "item3", "item4", "item5", "item6", "item7"
            ]
        );
        Ok(())
    }
}
