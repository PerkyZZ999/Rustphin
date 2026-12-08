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

#[cfg(test)]
mod tests {
    use super::*;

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
