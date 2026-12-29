//! The desktop trash, following the freedesktop.org Trash specification 1.0,
//! so entries trashed here show up in other file managers and theirs here.
//!
//! An entry goes to a trash directory on its own filesystem: the home trash
//! (`$XDG_DATA_HOME/Trash`) when it shares a filesystem with it, otherwise
//! `.Trash/$uid` or `.Trash-$uid` at the top of its volume. Trashing is always
//! a rename; nothing is copied between filesystems and nothing is deleted.

use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    io,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    sync::Arc,
};

/// Upper bound on a `.trashinfo` record read during trash listing.
/// Real records contain only a header, a percent-encoded path and a date.
const MAX_TRASHINFO_BYTES: u64 = 64 * 1024;

use rustphin_core::{
    EntryKind, Fs,
    ops::{Trash, TrashedItem},
};

use crate::uri::{percent_decode, percent_encode};

/// One entry found in a trash directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashEntry {
    /// Where to find and restore it.
    pub item: TrashedItem,
    /// When it was trashed, as recorded: local time, `YYYY-MM-DDThh:mm:ss`.
    pub deleted: String,
}

/// The freedesktop.org trash.
pub struct FreedesktopTrash {
    fs: Arc<dyn Fs>,
    home_trash: PathBuf,
    uid: u32,
    now: fn() -> String,
    /// The kernel's list of mounts.
    mountinfo: PathBuf,
}

/// The trash directory for an entry, and the folder its recorded path is
/// relative to: none for the home trash, which records full paths.
type Bin = (PathBuf, Option<PathBuf>);

/// An entry whose record is written and that has yet to move.
struct Recorded {
    record: PathBuf,
    content: PathBuf,
}

fn local_time() -> String {
    jiff::ZonedDateTime::now()
        .strftime("%Y-%m-%dT%H:%M:%S")
        .to_string()
}

fn refuse(message: impl Into<String>) -> io::Error {
    io::Error::other(message.into())
}

impl FreedesktopTrash {
    /// The current user's trash, or `None` when the environment names no data
    /// directory to keep it in.
    pub fn for_user(fs: Arc<dyn Fs>) -> Option<Self> {
        let home_trash = crate::xdg::data_dirs().into_iter().next()?.join("Trash");
        Some(Self::new(
            fs,
            home_trash,
            rustix::process::getuid().as_raw(),
        ))
    }

    /// A trash whose home trash directory is `home_trash`, acting as user `uid`.
    pub fn new(fs: Arc<dyn Fs>, home_trash: PathBuf, uid: u32) -> Self {
        Self {
            fs,
            home_trash,
            uid,
            now: local_time,
            mountinfo: "/proc/self/mountinfo".into(),
        }
    }

    /// The home trash directory.
    pub fn home_trash(&self) -> &Path {
        &self.home_trash
    }

    /// The folder holding the home trash's contents, created if missing.
    pub fn home_files_dir(&self) -> io::Result<PathBuf> {
        self.prepare(&self.home_trash)?;
        Ok(self.home_trash.join("files"))
    }

    /// Creates `dir` and its `files` and `info` subdirectories if missing,
    /// and the folders above them: a new home has no `~/.local/share` (F-11).
    fn prepare(&self, dir: &Path) -> io::Result<()> {
        let mut missing: Vec<&Path> = dir
            .ancestors()
            .skip(1)
            .take_while(|above| {
                matches!(self.fs.info(above), Err(error) if error.kind() == io::ErrorKind::NotFound)
            })
            .collect();
        missing.reverse();
        let (files, info) = (dir.join("files"), dir.join("info"));
        for path in missing.into_iter().chain([dir, &files, &info]) {
            match self.fs.create_dir(path, 0o700) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// Picks the trash directory for an entry on `device` located in the
    /// directory `parent`, and the directory its recorded path is relative to
    /// (none for the home trash, which records absolute paths).
    fn trash_dir_for(&self, parent: &Path, device: u64) -> io::Result<Bin> {
        // The first folder that exists: `prepare` makes the others in it.
        let home = self.home_trash.ancestors().skip(1);
        let home = home.filter_map(|dir| self.fs.info(dir).ok()).next();
        if home.is_some_and(|info| info.device == device) {
            self.prepare(&self.home_trash)?;
            return Ok((self.home_trash.clone(), None));
        }
        // The top of the volume: the highest folder still on the same device.
        let top = parent
            .ancestors()
            .take_while(|dir| self.fs.info(dir).is_ok_and(|info| info.device == device))
            .last()
            .ok_or_else(|| refuse("the top of its volume could not be found"))?;
        self.volume_trash(top)
    }

    /// The trash of the mount that holds the folder `parent`. A folder that
    /// is mounted in a second place has its volume's device number, but
    /// nothing can be renamed out of the mount (F-09).
    fn mount_trash(&self, parent: &Path) -> io::Result<Bin> {
        let top = self
            .fs
            .read(&self.mountinfo)
            .map(|text| mount_points(&text))?
            .into_iter()
            .filter(|top| parent.starts_with(top))
            .max_by_key(|top| top.components().count())
            .ok_or_else(|| refuse("the top of its volume could not be found"))?;
        self.volume_trash(&top)
    }

    /// The trash at `top`, the highest folder of a volume or a mount.
    fn volume_trash(&self, top: &Path) -> io::Result<Bin> {
        // An administrator-provided `.Trash` is used only if it is a real
        // folder with the sticky bit, as the specification demands.
        let shared = top.join(".Trash");
        let shared_ok = self
            .fs
            .info(&shared)
            .is_ok_and(|info| info.kind == EntryKind::Directory && info.mode & 0o1000 != 0);
        if shared_ok {
            let dir = shared.join(self.uid.to_string());
            if self.prepare(&dir).is_ok() {
                return Ok((dir, Some(top.to_owned())));
            }
        }
        let dir = top.join(format!(".Trash-{}", self.uid));
        self.prepare(&dir).map_err(|error| {
            refuse(format!(
                "this volume has no trash and one could not be created ({error})"
            ))
        })?;
        Ok((dir, Some(top.to_owned())))
    }

    /// The entries in the trash directory `dir`. Records that cannot be read
    /// or whose content is gone are left out.
    pub fn list_dir(&self, dir: &Path) -> io::Result<Vec<TrashEntry>> {
        // `$top/.Trash-$uid` or `$top/.Trash/$uid`: recorded paths are relative to `$top`.
        let top = dir.parent().map(|parent| {
            if parent.file_name() == Some(OsStr::new(".Trash")) {
                parent.parent().unwrap_or(parent)
            } else {
                parent
            }
        });
        let mut entries = Vec::new();
        let listing = match self.fs.read_dir(&dir.join("info")) {
            Ok(listing) => listing,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(entries),
            Err(error) => return Err(error),
        };
        for raw in listing {
            let Ok(raw) = raw else { continue };
            let Some(stem) = raw.name.strip_suffix(b".trashinfo") else {
                continue;
            };
            let record = dir.join("info").join(OsStr::from_bytes(&raw.name));
            let content = dir.join("files").join(OsStr::from_bytes(stem));
            let Ok(record_info) = self.fs.info(&record) else {
                continue;
            };
            if record_info.kind != EntryKind::File || record_info.size > MAX_TRASHINFO_BYTES {
                continue;
            }
            let Ok(text) = self.fs.read(&record) else {
                continue;
            };
            let Some((path, deleted)) = parse_record(&text) else {
                continue;
            };
            if self.fs.info(&content).is_err() {
                continue;
            }
            let Some(original) = self.original_of(dir, top, path) else {
                continue;
            };
            entries.push(TrashEntry {
                item: TrashedItem {
                    original,
                    content,
                    record,
                },
                deleted,
            });
        }
        Ok(entries)
    }

    /// Where an entry of the trash directory `dir` goes back to, from the
    /// path its record gives, or `None` when that path may not be trusted.
    ///
    /// The specification forbids `..` in recorded paths and supports
    /// absolute ones only in the home trash. A volume trash, whose records
    /// anyone with the medium can write, may only restore inside its volume.
    fn original_of(&self, dir: &Path, top: Option<&Path>, path: PathBuf) -> Option<PathBuf> {
        if path
            .components()
            .any(|part| part == std::path::Component::ParentDir)
        {
            return None;
        }
        let top = top?;
        let original = top.join(&path);
        let volume_trash = dir != self.home_trash;
        (!volume_trash || original.starts_with(top)).then_some(original)
    }

    /// The entries in the home trash.
    pub fn list_home(&self) -> io::Result<Vec<TrashEntry>> {
        self.list_dir(&self.home_trash)
    }

    /// Every trash directory of this user that exists: the home trash first,
    /// then those at the top of mounted volumes.
    pub fn dirs(&self) -> Vec<PathBuf> {
        let is_dir = |path: &Path| {
            self.fs
                .info(path)
                .is_ok_and(|info| info.kind == EntryKind::Directory)
        };
        let mut dirs = vec![self.home_trash.clone()];
        let mounts = self
            .fs
            .read(&self.mountinfo)
            .map(|text| mount_points(&text))
            .unwrap_or_default();
        for top in mounts {
            let shared = top.join(".Trash");
            let shared_ok = self
                .fs
                .info(&shared)
                .is_ok_and(|info| info.kind == EntryKind::Directory && info.mode & 0o1000 != 0);
            let candidates = [
                shared_ok.then(|| shared.join(self.uid.to_string())),
                Some(top.join(format!(".Trash-{}", self.uid))),
            ];
            for dir in candidates.into_iter().flatten() {
                if is_dir(&dir.join("files")) && !dirs.contains(&dir) {
                    dirs.push(dir);
                }
            }
        }
        dirs
    }

    /// The trash directory whose contents are shown when `path` is listed:
    /// `path` is the `files` folder of one of [`Self::dirs`].
    pub fn dir_showing(&self, path: &Path) -> Option<PathBuf> {
        let dir = path.parent()?;
        (path.file_name() == Some(OsStr::new("files"))
            && self.dirs().iter().any(|known| known == dir))
        .then(|| dir.to_owned())
    }

    /// The trashed entries of `dir` whose content is one of `contents`, and
    /// how many of `contents` have no record and so no place to go back to.
    pub fn items_for(
        &self,
        dir: &Path,
        contents: &[PathBuf],
    ) -> io::Result<(Vec<TrashedItem>, usize)> {
        let wanted: HashSet<&Path> = contents.iter().map(PathBuf::as_path).collect();
        let items: Vec<TrashedItem> = self
            .list_dir(dir)?
            .into_iter()
            .map(|entry| entry.item)
            .filter(|item| wanted.contains(item.content.as_path()))
            .collect();
        let without_record = contents.len() - items.len().min(contents.len());
        Ok((items, without_record))
    }

    /// Everything that emptying the trash directory `dir` removes: the
    /// trashed contents and their records.
    pub fn everything_in(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        let mut paths = Vec::new();
        for part in ["files", "info"] {
            let folder = dir.join(part);
            let listing = match self.fs.read_dir(&folder) {
                Ok(listing) => listing,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            for entry in listing {
                paths.push(folder.join(OsStr::from_bytes(&entry?.name)));
            }
        }
        Ok(paths)
    }
}

impl FreedesktopTrash {
    /// Checks that `path` can go to a trash, and finds which. Returns its
    /// folder with the links in it resolved, so that the volume's top is
    /// found by walking real folders. The entry itself is never followed.
    fn bin_for(&self, path: &Path) -> io::Result<(PathBuf, Bin)> {
        let (Some(parent), Some(_)) = (path.parent(), path.file_name()) else {
            return Err(refuse("it has no name of its own"));
        };
        if !path.is_absolute() {
            return Err(refuse("its location is not a full path"));
        }
        if self.home_trash.starts_with(path) {
            return Err(refuse("it contains the trash itself"));
        }
        let info = self.fs.info(path)?;
        let parent = std::fs::canonicalize(parent)?;
        let bin = self.trash_dir_for(&parent, info.device)?;
        if parent.starts_with(&bin.0) {
            return Err(refuse("it is already in the trash"));
        }
        Ok((parent, bin))
    }

    /// Writes the record of the entry `name` in `parent`, which reserves its
    /// name in the trash, from the `attempt`-th name on. Without `sync` the
    /// caller syncs it before the entry moves.
    fn record(
        &self,
        parent: &Path,
        name: &OsStr,
        (dir, relative_to): &Bin,
        attempts: &mut std::ops::Range<u32>,
        sync: bool,
    ) -> io::Result<Recorded> {
        let recorded = match relative_to {
            Some(top) => parent
                .strip_prefix(top)
                .map_err(|_| refuse("it is outside its volume"))?
                .join(name),
            None => parent.join(name),
        };
        let text = format!(
            "[Trash Info]\nPath={}\nDeletionDate={}\n",
            percent_encode(recorded.as_os_str().as_bytes()),
            (self.now)()
        );
        for attempt in attempts {
            let stored = stored_name(name, attempt);
            let mut record_name = stored.clone();
            record_name.push(".trashinfo");
            let record = dir.join("info").join(record_name);
            let written = if sync {
                self.fs.write_new(&record, text.as_bytes())
            } else {
                self.fs.write_new_unsynced(&record, text.as_bytes())
            };
            match written {
                Ok(()) => {
                    let content = dir.join("files").join(&stored);
                    return Ok(Recorded { record, content });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        Err(refuse("no free name could be found in the trash"))
    }

    /// Moves `path` to where its record says. After a failure the record of
    /// what did not happen is gone.
    fn put(&self, path: &Path, recorded: Recorded) -> io::Result<TrashedItem> {
        let Recorded { record, content } = recorded;
        if let Err(error) = self.fs.rename_new(path, &content) {
            let _ = self.fs.remove_file(&record);
            return Err(error);
        }
        Ok(TrashedItem {
            original: path.to_owned(),
            content,
            record,
        })
    }

    /// Moves `path` into `bin`, under the first name that is free there.
    fn trash_into(&self, path: &Path, parent: &Path, bin: &Bin) -> io::Result<TrashedItem> {
        let name = path.file_name().unwrap_or_default();
        let mut attempts = 0..10_000;
        loop {
            let recorded = self.record(parent, name, bin, &mut attempts, true)?;
            match self.put(path, recorded) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                done => return done,
            }
        }
    }
}

impl Trash for FreedesktopTrash {
    fn trash(&self, path: &Path) -> io::Result<TrashedItem> {
        let (parent, bin) = self.bin_for(path)?;
        match self.trash_into(path, &parent, &bin) {
            Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
                self.trash_into(path, &parent, &self.mount_trash(&parent)?)
            }
            done => done,
        }
    }

    /// One sync for the records of all: a sync for each took 1.3 to 4 ms
    /// (F-07).
    fn trash_many(&self, paths: &[&Path]) -> Vec<io::Result<TrashedItem>> {
        let one_by_one = || paths.iter().map(|path| self.trash(path)).collect();
        if paths.len() < 8 {
            return one_by_one();
        }
        let mut infos: Vec<PathBuf> = Vec::new();
        let recorded: Vec<io::Result<Recorded>> = paths
            .iter()
            .map(|path| {
                let (parent, bin) = self.bin_for(path)?;
                let name = path.file_name().unwrap_or_default();
                let recorded = self.record(&parent, name, &bin, &mut (0..10_000), false)?;
                let info = bin.0.join("info");
                if !infos.contains(&info) {
                    infos.push(info);
                }
                Ok(recorded)
            })
            .collect();
        if infos
            .iter()
            .any(|info| self.fs.sync_filesystem(info).is_err())
        {
            for recorded in recorded.into_iter().flatten() {
                let _ = self.fs.remove_file(&recorded.record);
            }
            return one_by_one();
        }
        paths
            .iter()
            .zip(recorded)
            .map(|(path, recorded)| match self.put(path, recorded?) {
                // Another name, or the mount's own trash.
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::AlreadyExists | io::ErrorKind::CrossesDevices
                    ) =>
                {
                    self.trash(path)
                }
                done => done,
            })
            .collect()
    }

    fn restore(&self, item: &TrashedItem) -> io::Result<()> {
        self.fs.rename_new(&item.content, &item.original)?;
        // The entry is back; a record left behind is only clutter.
        let _ = self.fs.remove_file(&item.record);
        Ok(())
    }
}

/// The mount points listed in the text of `/proc/self/mountinfo`.
pub(crate) fn mount_points(mountinfo: &[u8]) -> Vec<PathBuf> {
    mountinfo
        .split(|&byte| byte == b'\n')
        // Fields: id, parent id, device, root, mount point, …
        .filter_map(|line| line.split(|&byte| byte == b' ').nth(4))
        .map(|field| PathBuf::from(OsString::from_vec(unescape_octal(field))))
        .filter(|path| path.is_absolute())
        .collect()
}

/// Undoes the kernel's `\040`-style escapes for spaces, tabs, newlines and
/// backslashes in mount points.
fn unescape_octal(field: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(field.len());
    let mut rest = field;
    while let [byte, tail @ ..] = rest {
        let digit = |b: u8| (b'0'..=b'7').contains(&b).then(|| b - b'0');
        match (byte, tail) {
            (b'\\', [a, b, c, after @ ..]) => match (digit(*a), digit(*b), digit(*c)) {
                (Some(a), Some(b), Some(c)) if a <= 3 => {
                    out.push(a << 6 | b << 3 | c);
                    rest = after;
                }
                _ => {
                    out.push(*byte);
                    rest = tail;
                }
            },
            _ => {
                out.push(*byte);
                rest = tail;
            }
        }
    }
    out
}

/// The name an entry gets inside the trash on the n-th try: its own name,
/// then with a number, kept short enough for the `.trashinfo` suffix.
fn stored_name(name: &OsStr, attempt: u32) -> OsString {
    const LIMIT: usize = 255 - ".trashinfo".len() - " (10000)".len();
    let bytes = name.as_bytes();
    let mut stored = bytes[..bytes.len().min(LIMIT)].to_vec();
    if attempt > 0 {
        stored.extend_from_slice(format!(" ({attempt})").as_bytes());
    }
    OsString::from_vec(stored)
}

/// Reads the original path and the deletion date out of a `.trashinfo` file.
fn parse_record(text: &[u8]) -> Option<(PathBuf, String)> {
    let mut lines = text
        .split(|&byte| byte == b'\n')
        .map(|line| line.trim_ascii());
    if lines.find(|line| !line.is_empty())? != b"[Trash Info]" {
        return None;
    }
    let (mut path, mut deleted) = (None, String::new());
    for line in lines {
        if line.starts_with(b"[") {
            break;
        }
        if let Some(value) = line.strip_prefix(b"Path=") {
            // The first occurrence counts.
            path.get_or_insert_with(|| PathBuf::from(OsString::from_vec(percent_decode(value))));
        } else if let Some(value) = line.strip_prefix(b"DeletionDate=")
            && deleted.is_empty()
        {
            deleted = String::from_utf8_lossy(value).into_owned();
        }
    }
    let path = path.filter(|path| !path.as_os_str().is_empty())?;
    Some((path, deleted))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::{fs, os::unix::fs::PermissionsExt};

    use rustphin_core::{
        RealFs,
        ops::faults::{Fault, FaultFs},
    };
    use tempfile::TempDir;

    use super::*;

    /// A home with a data directory, and a folder of files to trash.
    struct Home {
        _temp: TempDir,
        root: PathBuf,
        work: PathBuf,
        trash_dir: PathBuf,
    }

    fn home() -> Home {
        let temp = tempfile::tempdir().unwrap();
        // Canonical, as the trash resolves links in the paths it is given.
        let root = temp.path().canonicalize().unwrap();
        let work = root.join("work");
        fs::create_dir_all(&work).unwrap();
        fs::create_dir_all(root.join("data")).unwrap();
        Home {
            trash_dir: root.join("data/Trash"),
            _temp: temp,
            root,
            work,
        }
    }

    fn trash_on(home: &Home, fs: impl Fs) -> FreedesktopTrash {
        let mut trash = FreedesktopTrash::new(Arc::new(fs), home.trash_dir.clone(), 1000);
        trash.now = || "2026-10-12T14:30:00".to_owned();
        trash
    }

    fn file(path: &Path, content: &str) -> PathBuf {
        fs::write(path, content).unwrap();
        path.to_owned()
    }

    #[test]
    fn trashing_moves_the_entry_and_writes_the_record_the_specification_asks_for() {
        let h = home();
        let trash = trash_on(&h, RealFs);
        let path = file(&h.work.join("notes.txt"), "notes");

        let item = trash.trash(&path).unwrap();

        assert!(!path.exists());
        assert_eq!(item.content, h.trash_dir.join("files/notes.txt"));
        assert_eq!(fs::read_to_string(&item.content).unwrap(), "notes");
        assert_eq!(
            fs::read_to_string(h.trash_dir.join("info/notes.txt.trashinfo")).unwrap(),
            format!(
                "[Trash Info]\nPath={}\nDeletionDate=2026-10-12T14:30:00\n",
                path.display()
            )
        );
        assert_eq!(
            fs::metadata(&h.trash_dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }

    #[test]
    fn names_with_spaces_and_bytes_outside_utf8_are_percent_encoded_and_read_back() {
        let h = home();
        let trash = trash_on(&h, RealFs);
        let name = OsString::from_vec(b"caf\xe9 & 100%.txt".to_vec());
        let path = file(&h.work.join(&name), "x");

        trash.trash(&path).unwrap();

        let record = fs::read_to_string(
            h.trash_dir
                .join("info")
                .join(OsString::from_vec(b"caf\xe9 & 100%.txt.trashinfo".to_vec())),
        )
        .unwrap();
        assert!(
            record.contains("/work/caf%E9%20%26%20100%25.txt\n"),
            "{record}"
        );
        let listed = trash.list_home().unwrap();
        assert_eq!(listed[0].item.original, path);
        assert_eq!(listed[0].deleted, "2026-10-12T14:30:00");
    }

    #[test]
    fn two_entries_with_the_same_name_both_fit_and_restore_to_their_own_places() {
        let h = home();
        let trash = trash_on(&h, RealFs);
        fs::create_dir(h.work.join("other")).unwrap();
        let first = file(&h.work.join("a.txt"), "first");
        let second = file(&h.work.join("other/a.txt"), "second");

        let first_item = trash.trash(&first).unwrap();
        let second_item = trash.trash(&second).unwrap();

        assert_eq!(second_item.content, h.trash_dir.join("files/a.txt (1)"));
        trash.restore(&second_item).unwrap();
        trash.restore(&first_item).unwrap();
        assert_eq!(fs::read_to_string(&first).unwrap(), "first");
        assert_eq!(fs::read_to_string(&second).unwrap(), "second");
        assert!(trash.list_home().unwrap().is_empty());
        assert_eq!(fs::read_dir(h.trash_dir.join("info")).unwrap().count(), 0);
    }

    #[test]
    fn content_left_in_the_trash_without_a_record_is_not_replaced() {
        let h = home();
        let trash = trash_on(&h, RealFs);
        fs::create_dir_all(h.trash_dir.join("files")).unwrap();
        file(&h.trash_dir.join("files/a.txt"), "someone else's");
        let path = file(&h.work.join("a.txt"), "mine");

        let item = trash.trash(&path).unwrap();

        assert_eq!(item.content, h.trash_dir.join("files/a.txt (1)"));
        assert_eq!(
            fs::read_to_string(h.trash_dir.join("files/a.txt")).unwrap(),
            "someone else's"
        );
        // The record written for the name that turned out to be taken is gone.
        assert!(!h.trash_dir.join("info/a.txt.trashinfo").exists());
    }

    #[test]
    fn restoring_does_not_replace_what_took_the_place() {
        let h = home();
        let trash = trash_on(&h, RealFs);
        let path = file(&h.work.join("a.txt"), "trashed");
        let item = trash.trash(&path).unwrap();
        file(&path, "newer");

        let error = trash.restore(&item).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&path).unwrap(), "newer");
        assert_eq!(fs::read_to_string(&item.content).unwrap(), "trashed");
        assert_eq!(trash.list_home().unwrap().len(), 1);
    }

    #[test]
    fn a_link_is_trashed_as_a_link_and_a_folder_with_its_contents() {
        let h = home();
        let trash = trash_on(&h, RealFs);
        fs::create_dir(h.work.join("folder")).unwrap();
        file(&h.work.join("folder/inner"), "inner");
        std::os::unix::fs::symlink(h.work.join("folder"), h.work.join("link")).unwrap();

        let link = trash.trash(&h.work.join("link")).unwrap();
        let folder = trash.trash(&h.work.join("folder")).unwrap();

        assert!(fs::symlink_metadata(&link.content).unwrap().is_symlink());
        assert_eq!(
            fs::read_to_string(folder.content.join("inner")).unwrap(),
            "inner"
        );
    }

    #[test]
    fn two_longest_names_alike_up_to_the_cut_both_fit_and_restore_to_their_own_names() {
        let h = home();
        let trash = trash_on(&h, RealFs);
        // 255 bytes each, the most a name may have, alike but for the last
        // byte, with a two-byte character where the trash cuts names short.
        let stem = format!("{}é{}", "a".repeat(236), "b".repeat(16));
        let first = file(&h.work.join(format!("{stem}1")), "first");
        let second = file(&h.work.join(format!("{stem}2")), "second");

        let first_item = trash.trash(&first).unwrap();
        let second_item = trash.trash(&second).unwrap();

        assert_ne!(first_item.content, second_item.content);
        let mut listed: Vec<PathBuf> = trash
            .list_home()
            .unwrap()
            .into_iter()
            .map(|entry| entry.item.original)
            .collect();
        listed.sort();
        assert_eq!(listed, [first.clone(), second.clone()]);
        trash.restore(&second_item).unwrap();
        trash.restore(&first_item).unwrap();
        assert_eq!(fs::read_to_string(&first).unwrap(), "first");
        assert_eq!(fs::read_to_string(&second).unwrap(), "second");
    }

    #[test]
    fn the_trash_and_what_contains_it_cannot_be_trashed() {
        let h = home();
        let trash = trash_on(&h, RealFs);
        let item = trash.trash(&file(&h.work.join("a"), "a")).unwrap();

        let error = trash.trash(&h.root.join("data")).unwrap_err();
        assert!(error.to_string().contains("contains the trash"), "{error}");
        let error = trash.trash(&h.trash_dir).unwrap_err();
        assert!(error.to_string().contains("contains the trash"), "{error}");
        let error = trash.trash(&item.content).unwrap_err();
        assert!(
            error.to_string().contains("already in the trash"),
            "{error}"
        );
        assert!(item.content.exists() && h.trash_dir.exists());
    }

    /// A folder that [`FaultFs`] presents as a filesystem of its own.
    fn volume(home: &Home) -> (PathBuf, FaultFs) {
        let volume = home.root.join("volume");
        fs::create_dir_all(volume.join("docs")).unwrap();
        let fs = FaultFs::new().with_device(&volume);
        (volume, fs)
    }

    #[test]
    fn an_entry_on_another_volume_goes_to_that_volumes_own_trash() {
        let h = home();
        let (volume, fs) = volume(&h);
        let trash = trash_on(&h, fs);
        let path = file(&volume.join("docs/report.pdf"), "pdf");

        let item = trash.trash(&path).unwrap();

        assert_eq!(item.content, volume.join(".Trash-1000/files/report.pdf"));
        assert_eq!(
            fs::read_to_string(volume.join(".Trash-1000/info/report.pdf.trashinfo")).unwrap(),
            "[Trash Info]\nPath=docs/report.pdf\nDeletionDate=2026-10-12T14:30:00\n"
        );
        assert!(!h.trash_dir.exists(), "the home trash was not needed");
        let listed = trash.list_dir(&volume.join(".Trash-1000")).unwrap();
        assert_eq!(listed[0].item.original, path);
        trash.restore(&item).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "pdf");
    }

    #[test]
    fn a_shared_trash_folder_is_used_only_when_it_has_the_sticky_bit() {
        let h = home();
        let (volume, fs) = volume(&h);
        let trash = trash_on(&h, fs);
        fs::create_dir(volume.join(".Trash")).unwrap();
        let first = file(&volume.join("first"), "1");
        let second = file(&volume.join("second"), "2");

        let without_sticky = trash.trash(&first).unwrap();
        fs::set_permissions(volume.join(".Trash"), fs::Permissions::from_mode(0o1777)).unwrap();
        let with_sticky = trash.trash(&second).unwrap();

        assert_eq!(
            without_sticky.content,
            volume.join(".Trash-1000/files/first")
        );
        assert_eq!(with_sticky.content, volume.join(".Trash/1000/files/second"));
        let listed = trash.list_dir(&volume.join(".Trash/1000")).unwrap();
        assert_eq!(listed[0].item.original, second);
    }

    #[test]
    fn an_entry_stays_when_its_volume_cannot_hold_a_trash() {
        let h = home();
        let (volume, fs) = volume(&h);
        let trash = trash_on(&h, fs);
        let path = file(&volume.join("docs/a.txt"), "a");
        // Something that is not a folder sits where the trash would go.
        file(&volume.join(".Trash-1000"), "in the way");

        let error = trash.trash(&path).unwrap_err();

        assert!(error.to_string().contains("no trash"), "{error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "a");
        assert!(!h.trash_dir.exists());
    }

    /// What trashing a file left when `fault` struck at `step`.
    struct Outcome {
        result: io::Result<TrashedItem>,
        here: Option<String>,
        there: Option<String>,
        /// Records in the trash.
        records: usize,
        /// Entries the trash offers for restoring, read afterwards.
        listed: usize,
    }

    fn trash_with(fault: Fault, step: usize) -> Outcome {
        let h = home();
        let path = file(&h.work.join("a.txt"), "content");
        let failing = FreedesktopTrash::new(
            Arc::new(FaultFs::failing_at(step, fault)),
            h.trash_dir.clone(),
            1000,
        );

        let result = failing.trash(&path);

        Outcome {
            result,
            here: fs::read_to_string(&path).ok(),
            there: fs::read_to_string(h.trash_dir.join("files/a.txt")).ok(),
            records: fs::read_dir(h.trash_dir.join("info")).map_or(0, Iterator::count),
            listed: trash_on(&h, RealFs).list_home().unwrap().len(),
        }
    }

    /// Trashes with `fault` at each step until it succeeds, checking each
    /// outcome with `check`; the step it first succeeded at.
    fn sweep(fault: Fault, check: impl Fn(usize, &Outcome)) -> Option<usize> {
        // Far more steps than trashing takes; it must succeed before then.
        (0..64).find(|&step| {
            let outcome = trash_with(fault, step);
            let whole = match &outcome.result {
                Ok(_) => (None, Some("content")),
                Err(_) => (Some("content"), None),
            };
            assert_eq!(
                (outcome.here.as_deref(), outcome.there.as_deref()),
                whole,
                "step {step}: {:?}",
                outcome.result
            );
            check(step, &outcome);
            outcome.result.is_ok()
        })
    }

    #[test]
    fn a_crash_at_any_step_leaves_the_entry_where_it_was_or_whole_in_the_trash() {
        let first_success = sweep(Fault::Crash, |step, outcome| {
            // A crash may leave a record of nothing; it is never offered.
            let expected = usize::from(outcome.result.is_ok());
            assert_eq!(outcome.listed, expected, "step {step}");
        });

        assert!(
            first_success.is_some_and(|step| step >= 4),
            "trashing first succeeded at step {first_success:?}"
        );
    }

    #[test]
    fn a_failed_step_leaves_no_record_of_an_entry_that_stayed() {
        let first_success = sweep(Fault::Error, |step, outcome| {
            let expected = usize::from(outcome.result.is_ok());
            assert_eq!(outcome.records, expected, "step {step}");
        });

        assert!(
            first_success.is_some_and(|step| step >= 4),
            "trashing first succeeded at step {first_success:?}"
        );
    }

    /// Ten files in the work folder, trashed together on `fs`.
    fn trash_ten(h: &Home, fs: FaultFs) -> Vec<io::Result<TrashedItem>> {
        let paths: Vec<PathBuf> = (0..10).map(|n| h.work.join(format!("f{n}"))).collect();
        for path in &paths {
            file(path, "content");
        }
        let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
        FreedesktopTrash::new(Arc::new(fs), h.trash_dir.clone(), 1000).trash_many(&paths)
    }

    /// F-07: the records of many entries share a sync. No entry may be in
    /// the trash without its record, whenever the machine stops.
    #[test]
    fn many_entries_are_each_where_they_were_or_whole_in_the_trash_after_a_crash() {
        let mut finished = false;
        for step in 0..64 {
            let h = home();
            let results = trash_ten(&h, FaultFs::failing_at(step, Fault::Crash));
            let done = results.iter().filter(|result| result.is_ok()).count();
            assert_eq!(
                fs::read_dir(&h.work).unwrap().count(),
                10 - done,
                "step {step}"
            );
            assert_eq!(
                trash_on(&h, RealFs).list_home().unwrap().len(),
                done,
                "step {step}"
            );
            finished |= done == 10;
        }
        assert!(finished);
    }

    #[test]
    fn many_entries_leave_no_record_of_one_that_stayed() {
        for step in 0..32 {
            let h = home();
            let results = trash_ten(&h, FaultFs::failing_at(step, Fault::Error));
            let done = results.iter().filter(|result| result.is_ok()).count();
            let records = fs::read_dir(h.trash_dir.join("info")).map_or(0, Iterator::count);
            assert_eq!(records, done, "step {step}");
        }
    }

    /// F-09: a folder mounted in a second place has its volume's device
    /// number, but nothing can be renamed out of it.
    #[test]
    fn an_entry_in_a_bind_mount_goes_to_the_mount_s_own_trash() {
        let h = home();
        let mount = h.work.join("mount");
        fs::create_dir_all(mount.join("sub")).unwrap();
        let path = file(&mount.join("sub/a.txt"), "content");
        let mounts = h.root.join("mountinfo");
        let line = |at: &Path| format!("36 25 0:31 / {} rw - ext4 /dev/sda1 rw\n", at.display());
        fs::write(&mounts, line(Path::new("/")) + &line(&mount)).unwrap();
        let mut trash = trash_on(&h, FaultFs::new().with_bind_mount(&mount));
        trash.mountinfo = mounts;

        let item = trash.trash(&path).unwrap();

        let own = mount.join(".Trash-1000");
        assert_eq!(item.content, own.join("files/a.txt"));
        assert!(trash.dirs().contains(&own));
        assert_eq!(fs::read_dir(h.trash_dir.join("info")).unwrap().count(), 0);
        trash
            .restore(&trash.list_dir(&own).unwrap()[0].item)
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "content");
    }

    /// F-11: entries went to a trash at the top of the volume.
    #[test]
    fn a_new_home_without_a_data_folder_gets_its_home_trash() {
        let h = home();
        fs::remove_dir(h.root.join("data")).unwrap();
        let dir = h.root.join("data/share/Trash");
        let trash = FreedesktopTrash::new(Arc::new(RealFs), dir.clone(), 1000);
        let item = trash
            .trash(&file(&h.work.join("a.txt"), "content"))
            .unwrap();
        assert_eq!(item.content, dir.join("files/a.txt"));
        assert_eq!(trash.home_files_dir().unwrap(), dir.join("files"));
    }

    #[test]
    fn mount_points_are_read_with_their_escapes_undone() {
        let text = b"36 25 0:31 / / rw,relatime shared:1 - btrfs /dev/sda2 rw\n\
            98 36 8:17 / /mnt/My\\040Disk rw - ext4 /dev/sdb1 rw\n\
            99 36 8:18 / /mnt/back\\134slash rw - ext4 /dev/sdb2 rw\n\
            garbage\n";
        assert_eq!(
            mount_points(text),
            [
                PathBuf::from("/"),
                PathBuf::from("/mnt/My Disk"),
                PathBuf::from("/mnt/back\\slash")
            ]
        );
    }

    #[test]
    fn selected_contents_map_to_their_records_and_emptying_lists_everything() {
        let h = home();
        let trash = trash_on(&h, RealFs);
        let a = trash.trash(&file(&h.work.join("a"), "a")).unwrap();
        let b = trash.trash(&file(&h.work.join("b"), "b")).unwrap();
        let orphan = file(&h.trash_dir.join("files/orphan"), "no record");

        let (items, without_record) = trash
            .items_for(&h.trash_dir, &[b.content.clone(), orphan.clone()])
            .unwrap();
        assert_eq!(items, std::slice::from_ref(&b));
        assert_eq!(without_record, 1);

        let mut everything = trash.everything_in(&h.trash_dir).unwrap();
        everything.sort();
        let mut expected = vec![a.content, b.content, orphan, a.record, b.record];
        expected.sort();
        assert_eq!(everything, expected);

        assert_eq!(
            trash.dir_showing(&h.trash_dir.join("files")),
            Some(h.trash_dir.clone())
        );
        assert_eq!(trash.dir_showing(&h.trash_dir), None);
        assert_eq!(trash.dir_showing(&h.work), None);
        assert_eq!(trash.dirs()[0], h.trash_dir);
    }

    #[test]
    fn records_from_other_file_managers_are_read() {
        // As written by Dolphin (KIO) and by GLib: key order and extra
        // whitespace vary, and paths in a volume trash are relative.
        assert_eq!(
            parse_record(
                b"[Trash Info]\nPath=/home/u/My%20File.txt\nDeletionDate=2026-01-02T03:04:05\n"
            ),
            Some(("/home/u/My File.txt".into(), "2026-01-02T03:04:05".into()))
        );
        assert_eq!(
            parse_record(
                b"\n[Trash Info]\r\nDeletionDate=2026-01-02T03:04:05\r\nPath=docs/a%2Fb\r\n"
            ),
            Some(("docs/a/b".into(), "2026-01-02T03:04:05".into()))
        );
        assert_eq!(parse_record(b"Path=/x\n"), None);
        assert_eq!(parse_record(b"[Trash Info]\nDeletionDate=2026\n"), None);
        assert_eq!(
            parse_record(b"[Trash Info]\nPath=bad%zzescape\n"),
            Some(("bad%zzescape".into(), String::new()))
        );
    }

    /// A volume trash holding one entry per record text, named `0`, `1`, ….
    fn volume_trash_with_records(h: &Home, paths: &[&str]) -> PathBuf {
        let volume_trash = h.root.join("volume/.Trash-1000");
        fs::create_dir_all(volume_trash.join("files")).unwrap();
        fs::create_dir_all(volume_trash.join("info")).unwrap();
        for (n, path) in paths.iter().enumerate() {
            file(&volume_trash.join(format!("files/{n}")), "content");
            file(
                &volume_trash.join(format!("info/{n}.trashinfo")),
                &format!("[Trash Info]\nPath={path}\nDeletionDate=2026-01-02T03:04:05\n"),
            );
        }
        volume_trash
    }

    #[test]
    fn a_volume_trash_record_pointing_outside_its_volume_is_not_offered_for_restoring() {
        // Removable media can carry records written by anyone. The
        // specification forbids `..` in recorded paths and asks for absolute
        // ones only in the home trash.
        let h = home();
        let trash = trash_on(&h, RealFs);
        let outside = h.root.join("work/planted");
        let inside = h.root.join("volume/docs/kept");
        let volume_trash = volume_trash_with_records(
            &h,
            &[
                "../work/planted",
                "docs/../../work/planted",
                outside.to_str().unwrap(),
                &format!("{}/volume/../work/planted", h.root.display()),
                "docs/kept",
                inside.to_str().unwrap(),
            ],
        );

        let mut originals: Vec<PathBuf> = trash
            .list_dir(&volume_trash)
            .unwrap()
            .into_iter()
            .map(|entry| entry.item.original)
            .collect();
        originals.sort();

        assert_eq!(originals, [inside.clone(), inside]);
    }

    #[test]
    fn a_home_trash_record_climbing_out_with_dots_is_not_offered_for_restoring() {
        let h = home();
        let trash = trash_on(&h, RealFs);
        fs::create_dir_all(h.trash_dir.join("files")).unwrap();
        fs::create_dir_all(h.trash_dir.join("info")).unwrap();
        for (name, path) in [("climbs", "../work/a"), ("relative", "Documents/b")] {
            file(&h.trash_dir.join("files").join(name), "content");
            file(
                &h.trash_dir.join(format!("info/{name}.trashinfo")),
                &format!("[Trash Info]\nPath={path}\nDeletionDate=2026-01-02T03:04:05\n"),
            );
        }

        let listed = trash.list_home().unwrap();

        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].item.original, h.root.join("data/Documents/b"));
    }

    #[test]
    fn a_volume_trash_records_paths_relative_to_the_top_of_the_volume() {
        let h = home();
        let trash = trash_on(&h, RealFs);
        let volume_trash = h.root.join("volume/.Trash-1000");
        fs::create_dir_all(volume_trash.join("files")).unwrap();
        fs::create_dir_all(volume_trash.join("info")).unwrap();
        file(&volume_trash.join("files/report.pdf"), "pdf");
        file(
            &volume_trash.join("info/report.pdf.trashinfo"),
            "[Trash Info]\nPath=docs/report.pdf\nDeletionDate=2026-01-02T03:04:05\n",
        );
        // An orphan record, whose content is gone, is not listed.
        file(
            &volume_trash.join("info/gone.trashinfo"),
            "[Trash Info]\nPath=gone\nDeletionDate=2026-01-02T03:04:05\n",
        );

        let listed = trash.list_dir(&volume_trash).unwrap();

        assert_eq!(listed.len(), 1);
        assert_eq!(
            listed[0].item.original,
            h.root.join("volume/docs/report.pdf")
        );
    }

    #[test]
    fn oversized_trashinfo_records_are_skipped_without_reading() {
        let h = home();
        let trash = trash_on(&h, RealFs);
        fs::create_dir_all(h.trash_dir.join("files")).unwrap();
        fs::create_dir_all(h.trash_dir.join("info")).unwrap();
        file(&h.trash_dir.join("files/huge"), "content");
        let giant = format!(
            "[Trash Info]\nPath=Documents/huge\nDeletionDate=2026-01-02T03:04:05\n# {}\n",
            "x".repeat(MAX_TRASHINFO_BYTES as usize + 128)
        );
        file(&h.trash_dir.join("info/huge.trashinfo"), &giant);
        file(&h.trash_dir.join("files/ok"), "content");
        file(
            &h.trash_dir.join("info/ok.trashinfo"),
            "[Trash Info]\nPath=Documents/ok\nDeletionDate=2026-01-02T03:04:05\n",
        );

        let listed = trash.list_home().unwrap();

        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].item.original, h.root.join("data/Documents/ok"));
    }
}
