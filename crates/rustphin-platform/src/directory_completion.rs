//! Directory names offered while the user edits a local location.

use std::{collections::BTreeSet, ffi::OsString, fs, path::Path};

/// The largest number of names a location suggestion list shows.
const LIMIT: usize = 7;

/// Reads at most [`LIMIT`] matching folder names into the result, in byte order.
/// A leading dot is required to match a hidden folder. Call off the UI thread.
/// A cancelled scan yields no suggestions, including any it found already.
pub fn folders(
    parent: &Path,
    prefix: &[u8],
    cancelled: impl Fn() -> bool,
) -> std::io::Result<Vec<OsString>> {
    if cancelled() {
        return Ok(Vec::new());
    }
    let mut matching = BTreeSet::new();
    for entry in fs::read_dir(parent)? {
        if cancelled() {
            return Ok(Vec::new());
        }
        let entry = entry?;
        let name = entry.file_name();
        let bytes = name.as_encoded_bytes();
        if !bytes.starts_with(prefix) || (bytes.starts_with(b".") && !prefix.starts_with(b".")) {
            continue;
        }
        if matching.len() == LIMIT && matching.last().is_some_and(|last| &name > last) {
            continue;
        }
        // An entry can disappear during the scan. A broken link is not a folder.
        if entry
            .file_type()
            .is_ok_and(|kind| kind.is_dir() || (kind.is_symlink() && entry.path().is_dir()))
        {
            matching.insert(name);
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
pub fn subfolders(parent: &Path) -> std::io::Result<Vec<OsString>> {
    entries(parent, true).map(|found| found.into_iter().map(|(name, _)| name).collect())
}

/// The entries directly in `parent`, each with whether it is a folder or
/// a link to one, for the Columns view (W-245): hidden ones too, in no
/// order, at most [`SUBFOLDER_LIMIT`] of them; only folders with
/// `folders_only`. Call off the UI thread.
pub fn entries(parent: &Path, folders_only: bool) -> std::io::Result<Vec<(OsString, bool)>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(parent)? {
        let Ok(entry) = entry else {
            continue;
        };
        // An entry can disappear during the scan. A broken link is not a folder.
        let folder = entry
            .file_type()
            .is_ok_and(|kind| kind.is_dir() || (kind.is_symlink() && entry.path().is_dir()));
        if folder || !folders_only {
            found.push((entry.file_name(), folder));
            if found.len() == SUBFOLDER_LIMIT {
                break;
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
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
