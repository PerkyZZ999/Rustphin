//! KDE service menus (S15, R-022, docs/history/plans.md): finding the files
//! that add actions to a context menu, reading them, matching a selection
//! and starting an action, by KIO 6.32's rules (D-045).
//!
//! The files are untrusted: reading is bounded, anything unusable is left
//! out, and no command goes through a shell. Finding, reading and matching
//! never start anything.

use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read as _,
    os::unix::fs::{MetadataExt as _, OpenOptionsExt as _},
    path::{Path, PathBuf},
    process::Command,
};

use crate::apps::{self, LaunchError};

/// Largest service menu that is read.
const MAX_BYTES: u64 = 64 * 1024;
/// Service menus kept; the rest are left out.
const MAX_MENUS: usize = 500;
/// Files looked at in each kind of folder.
const MAX_LOOKED_AT: usize = 5_000;
/// Actions and separators kept from one file.
const MAX_ACTIONS: usize = 100;
/// Parent types followed for one match.
const MAX_PARENTS: usize = 32;
/// Programs one choice may start (`%f` starts one for each file).
pub const MAX_PROGRAMS: usize = 500;
/// The service type that marks a service menu.
const PLUGIN: &str = "KonqPopupMenu/Plugin";

/// Where a file puts its actions (`X-KDE-Priority`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    /// In the context menu itself.
    TopLevel,
    /// First in Actions.
    Important,
    /// In Actions.
    Normal,
}

/// One action of a service menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    /// The file's name and the action's key, `filelight.desktop:filelight`.
    pub id: String,
    /// The words of its menu row.
    pub name: String,
    /// Its `Icon`: a theme's icon name or an absolute path.
    pub icon: Option<String>,
    file: PathBuf,
    exec: String,
}

/// A row of a service menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// An action.
    Action(Action),
    /// A line between groups of actions.
    Separator,
}

/// One service menu file that can be used.
#[derive(Debug, Clone)]
pub struct ServiceMenu {
    /// Where its actions go.
    pub priority: Priority,
    /// The submenu that holds them, if it names one.
    pub submenu: Option<String>,
    /// Its rows, in the file's order.
    pub items: Vec<Item>,
    types: Vec<String>,
    excluded: Vec<String>,
    plugin: bool,
    local: bool,
    required: Vec<usize>,
    min: Option<usize>,
    max: Option<usize>,
}

/// One kind of selected entry: many entries share one.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Selected {
    /// Its MIME type.
    pub mime: String,
    /// It is a folder; anything else counts as a file.
    pub directory: bool,
}

/// The service menus of one reading, with what matching types needs.
#[derive(Debug, Default)]
pub struct ServiceMenus {
    menus: Vec<ServiceMenu>,
    skipped: Vec<PathBuf>,
    parents: HashMap<String, Vec<String>>,
    aliases: HashMap<String, String>,
}

impl ServiceMenus {
    /// Reads `kio/servicemenus`, then `kservices5`, under `data_dirs`. The
    /// first file of a name wins; one that is neither executable nor owned
    /// by root is not offered, nor does it uncover a later file of its name.
    /// Call it off the UI thread.
    pub fn load(data_dirs: &[PathBuf]) -> Self {
        let mut found = Self::default();
        let mut names = HashSet::new();
        for (folder, legacy) in [("kio/servicemenus", false), ("kservices5", true)] {
            let paths = data_dirs
                .iter()
                .flat_map(|dir| desktop_files(&dir.join(folder)))
                .take(MAX_LOOKED_AT);
            for (name, path) in paths {
                if found.menus.len() == MAX_MENUS {
                    break;
                }
                if names.contains(&name) {
                    continue;
                }
                let read = read(&path, MAX_BYTES);
                let menu = read.as_ref().and_then(|(_, bytes)| parse(&path, bytes));
                // kservices5 holds services of every kind.
                if legacy && !menu.as_ref().is_some_and(|menu| menu.plugin) {
                    continue;
                }
                names.insert(name);
                match (read, menu) {
                    (Some((facts, _)), Some(menu)) if may_run(facts.uid(), facts.mode()) => {
                        found.menus.push(menu);
                    }
                    _ => found.skipped.push(path),
                }
            }
        }
        for dir in data_dirs {
            let mime = dir.join("mime");
            if let Some(text) = read_database(&mime.join("subclasses")) {
                apps::merge_subclasses(&text, &mut found.parents);
            }
            if let Some(text) = read_database(&mime.join("aliases")) {
                for line in text.lines() {
                    if let Some((alias, name)) = line.trim().split_once(' ') {
                        found
                            .aliases
                            .entry(alias.to_owned())
                            .or_insert_with(|| name.to_owned());
                    }
                }
            }
        }
        found
    }

    /// The files left out as unusable or not allowed to run, for the log.
    pub fn skipped(&self) -> &[PathBuf] {
        &self.skipped
    }

    /// Every menu found, for Settings.
    pub fn menus(&self) -> &[ServiceMenu] {
        &self.menus
    }

    /// Every action found.
    pub fn actions(&self) -> impl Iterator<Item = &Action> {
        self.menus
            .iter()
            .flat_map(|menu| &menu.items)
            .filter_map(|item| match item {
                Item::Action(action) => Some(action),
                Item::Separator => None,
            })
    }

    /// The action whose [`Action::id`] is `id`.
    pub fn action(&self, id: &str) -> Option<&Action> {
        self.actions().find(|action| action.id == id)
    }

    /// The menus that apply to `count` selected local entries of `kinds`.
    pub fn offered(&self, count: usize, kinds: &[Selected]) -> Vec<&ServiceMenu> {
        if count == 0 || kinds.is_empty() {
            return Vec::new();
        }
        self.menus
            .iter()
            .filter(|menu| {
                menu.local
                    && (menu.required.is_empty() || menu.required.contains(&count))
                    && menu.min.is_none_or(|min| count >= min)
                    && menu.max.is_none_or(|max| count <= max)
                    && kinds.iter().all(|kind| {
                        self.matches(&menu.types, kind) && !self.matches(&menu.excluded, kind)
                    })
            })
            .collect()
    }

    fn canonical<'a>(&'a self, mime: &'a str) -> &'a str {
        self.aliases.get(mime).map_or(mime, String::as_str)
    }

    fn matches(&self, types: &[String], kind: &Selected) -> bool {
        types.iter().any(|wanted| match wanted.as_str() {
            "all/all" => true,
            "all/allfiles" | "allfiles" | "application/octet-stream" if !kind.directory => true,
            wanted => match wanted.strip_suffix("/*") {
                Some(group) => kind
                    .mime
                    .split_once('/')
                    .is_some_and(|(top, _)| top == group),
                None => self.is_a(&kind.mime, self.canonical(wanted)),
            },
        })
    }

    /// Whether `mime` is `wanted` or inherits it.
    fn is_a(&self, mime: &str, wanted: &str) -> bool {
        let mut seen = HashSet::new();
        let mut next = vec![self.canonical(mime)];
        while let Some(mime) = next.pop() {
            if mime == wanted {
                return true;
            }
            if seen.len() == MAX_PARENTS || !seen.insert(mime) {
                continue;
            }
            if let Some(parents) = self.parents.get(mime) {
                next.extend(parents.iter().map(|parent| self.canonical(parent)));
            }
            // Every text type is also plain text (shared MIME-info).
            if mime.starts_with("text/") {
                next.push("text/plain");
            }
        }
        false
    }
}

impl Action {
    /// The file it was read from.
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// The program it starts, by its file name, for Settings.
    pub fn program(&self) -> Option<String> {
        let program = apps::split_exec(&self.exec)?.into_iter().next()?;
        Path::new(&program)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
    }

    /// The commands for `files`, the program first in each.
    pub fn commands(&self, files: &[PathBuf]) -> Result<Vec<Vec<std::ffi::OsString>>, LaunchError> {
        let lines = apps::command_lines(&self.exec, files, &self.name, Some(&self.file))
            .ok_or_else(|| LaunchError::NoCommand(self.name.clone()))?;
        if lines.len() > MAX_PROGRAMS {
            return Err(LaunchError::Message(format!(
                "“{}” starts one program for each file. Select {MAX_PROGRAMS} or fewer.",
                self.name
            )));
        }
        for line in &lines {
            // It starts in the files' folder, where a relative program
            // would be whatever that folder holds.
            let safe = line.first().is_some_and(|program| {
                let bytes = program.as_encoded_bytes();
                bytes.starts_with(b"/")
                    || !(bytes.is_empty()
                        || bytes.contains(&b'/')
                        || bytes == b"."
                        || bytes == b"..")
            });
            if !safe {
                return Err(LaunchError::Message(format!(
                    "“{}” names its program by a relative path, so it was not started.",
                    self.name
                )));
            }
        }
        Ok(lines)
    }

    /// Starts it on `files`, in the first one's folder. Never through a
    /// shell. Only for an action the user chose.
    pub fn launch(&self, files: &[PathBuf]) -> Result<(), LaunchError> {
        for line in self.commands(files)? {
            let Some((program, args)) = line.split_first() else {
                continue;
            };
            let mut command = Command::new(program);
            command.args(args);
            if let Some(folder) = files.first().and_then(|file| file.parent()) {
                command.current_dir(folder);
            }
            apps::spawn(command, &program.to_string_lossy())?;
        }
        Ok(())
    }
}

/// Reads one service menu's bytes; `file` is where they came from. `None`
/// when they are no usable service menu. Starts nothing.
pub fn parse(file: &Path, bytes: &[u8]) -> Option<ServiceMenu> {
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let mut groups: HashMap<&str, HashMap<&str, String>> = HashMap::new();
    let mut group = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(header) = line.strip_prefix('[') {
            group = header.strip_suffix(']');
        } else if let (Some(group), Some((key, value))) = (group, line.split_once('=')) {
            let key = key.trim();
            // `Name[fr]`: Rustphin speaks English.
            if !key.contains('[') {
                groups
                    .entry(group)
                    .or_default()
                    .insert(key, unescape(value.trim()));
            }
        }
    }
    let entry = groups.get("Desktop Entry")?;
    let value = |key: &str| entry.get(key).map(String::as_str);
    let listed = |key: &str| list(value(key).unwrap_or_default(), &[',']);

    // `X-KDE-ServiceTypes` is the one addition to KIO, which reads only
    // `ServiceTypes`: Plasma's own Install Font names its types there (D-045).
    let mut services = listed("ServiceTypes");
    services.extend(listed("X-KDE-ServiceTypes"));
    let plugin = services.iter().any(|service| service == PLUGIN);
    let mut types = list(value("MimeType").unwrap_or_default(), &[';']);
    if types.is_empty() {
        types = services;
        types.retain(|service| service != PLUGIN);
    }
    if types.is_empty() {
        return None;
    }

    let name = file.file_name()?.to_string_lossy();
    let mut items = Vec::new();
    for key in list(value("Actions").unwrap_or_default(), &[';'])
        .into_iter()
        .take(MAX_ACTIONS)
    {
        if key == "_SEPARATOR_" {
            items.push(Item::Separator);
            continue;
        }
        let header = format!("Desktop Action {key}");
        let Some(action) = groups.get(header.as_str()) else {
            continue;
        };
        let (Some(words), Some(exec)) = (
            action.get("Name").and_then(|words| clean(words)),
            action.get("Exec").filter(|exec| !exec.is_empty()),
        ) else {
            continue;
        };
        items.push(Item::Action(Action {
            id: format!("{name}:{key}"),
            name: words,
            icon: action.get("Icon").filter(|icon| !icon.is_empty()).cloned(),
            file: file.to_owned(),
            exec: exec.clone(),
        }));
    }
    if !items.iter().any(|item| matches!(item, Item::Action(_))) {
        return None;
    }

    let local = match value("X-KDE-Protocol") {
        Some(protocol) => protocol
            .strip_prefix('!')
            .map_or(protocol == "file", |excluded| excluded != "file"),
        None => {
            value("X-KDE-Protocols").is_none()
                || listed("X-KDE-Protocols").iter().any(|p| p == "file")
        }
    };
    // KIO reads a bound that is no number as 0.
    let bound = |key: &str| value(key).map(|number| number.parse().unwrap_or(0));
    Some(ServiceMenu {
        priority: match value("X-KDE-Priority") {
            Some("TopLevel") => Priority::TopLevel,
            Some("Important") => Priority::Important,
            _ => Priority::Normal,
        },
        submenu: value("X-KDE-Submenu").and_then(clean),
        items,
        types,
        excluded: listed("ExcludeServiceTypes"),
        plugin,
        local,
        required: listed("X-KDE-RequiredNumberOfUrls")
            .iter()
            .filter_map(|number| number.parse().ok())
            .collect(),
        min: bound("X-KDE-MinNumberOfUrls"),
        max: bound("X-KDE-MaxNumberOfUrls"),
    })
}

/// A value's `\s`, `\n`, `\t`, `\r` and `\\`; other escapes stay for Exec's
/// own quoting.
fn unescape(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(char) = chars.next() {
        if char != '\\' {
            out.push(char);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') | None => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
        }
    }
    out
}

fn list(value: &str, separators: &[char]) -> Vec<String> {
    value
        .split(separators)
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Words fit for a menu row.
fn clean(words: &str) -> Option<String> {
    let words = words.trim();
    (!words.is_empty() && !words.chars().any(char::is_control)).then(|| words.to_owned())
}

/// KDE's rule for starting what a desktop file outside the applications
/// folders says (`KDesktopFile::isAuthorizedDesktopFile`).
fn may_run(owner: u32, mode: u32) -> bool {
    owner == 0 || mode & 0o111 != 0
}

/// The `.desktop` files directly in `dir`, by name.
fn desktop_files(dir: &Path) -> Vec<(std::ffi::OsString, PathBuf)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|entry| (entry.file_name(), entry.path()))
        .filter(|(name, _)| name.as_encoded_bytes().ends_with(b".desktop"))
        .take(MAX_LOOKED_AT)
        .collect();
    files.sort();
    files
}

/// A regular file of at most `limit` bytes. A pipe or a device put there
/// cannot hold the reader up.
fn read(path: &Path, limit: u64) -> Option<(fs::Metadata, Vec<u8>)> {
    let flags = rustix::fs::OFlags::NONBLOCK | rustix::fs::OFlags::NOCTTY;
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(i32::try_from(flags.bits()).ok()?)
        .open(path)
        .ok()?;
    let facts = file.metadata().ok()?;
    if !facts.is_file() || facts.len() > limit {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(limit).read_to_end(&mut bytes).ok()?;
    Some((facts, bytes))
}

fn read_database(path: &Path) -> Option<String> {
    String::from_utf8(read(path, 4 * 1024 * 1024)?.1).ok()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::os::unix::{ffi::OsStringExt as _, fs::PermissionsExt as _};

    use super::*;

    struct Data {
        root: tempfile::TempDir,
    }

    impl Data {
        fn new() -> Self {
            Self {
                root: tempfile::tempdir().unwrap(),
            }
        }

        fn put(&self, path: &str, text: &str, mode: u32) {
            let path = self.root.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        }

        /// An executable menu named `name` whose only action is called `name`.
        fn menu(&self, name: &str, entry: &str) {
            self.put(
                &format!("user/kio/servicemenus/{name}.desktop"),
                &format!(
                    "[Desktop Entry]\nType=Service\nActions=go;\n{entry}\n\
                     [Desktop Action go]\nName={name}\nExec=run %F\n"
                ),
                0o755,
            );
        }

        fn load(&self) -> ServiceMenus {
            ServiceMenus::load(&[
                self.root.path().join("user"),
                self.root.path().join("system"),
            ])
        }
    }

    fn file(mime: &str) -> Selected {
        Selected {
            mime: mime.to_owned(),
            directory: false,
        }
    }

    fn folder() -> Selected {
        Selected {
            mime: crate::mime::DIRECTORY.to_owned(),
            directory: true,
        }
    }

    fn names(menus: &ServiceMenus, count: usize, kinds: &[Selected]) -> Vec<String> {
        let mut names: Vec<String> = menus
            .offered(count, kinds)
            .into_iter()
            .flat_map(|menu| &menu.items)
            .filter_map(|item| match item {
                Item::Action(action) => Some(action.name.clone()),
                Item::Separator => None,
            })
            .collect();
        names.sort();
        names
    }

    /// Files shaped as the six installed on the maintainer's machine (D-045).
    fn installed() -> Data {
        let data = Data::new();
        let put = |name: &str, text: &str| {
            data.put(&format!("system/kio/servicemenus/{name}"), text, 0o755);
        };
        put(
            "ghostty.desktop",
            "[Desktop Entry]\nType=Service\nServiceTypes=KonqPopupMenu/Plugin\nMimeType=inode/directory\nActions=RunDir\n\n[Desktop Action RunDir]\nName=Open Ghostty Here\nName[fr]=Ouvrir Ghostty ici\nExec=ghostty +new-window --working-directory=%F\n",
        );
        put(
            "filelight.desktop",
            "[Desktop Entry]\nActions=filelight\nType=Service\nMimeType=inode/directory;\nX-KDE-MaxNumberOfUrls=1\n\n[Desktop Action filelight]\nName=View Disk Usage Statistics\nIcon=filelight\nExec=filelight %u\n",
        );
        put(
            "installfont.desktop",
            "[Desktop Entry]\nX-KDE-ServiceTypes=KonqPopupMenu/Plugin,application/x-font-ttf,font/otf\nActions=installFont;\nType=Service\n\n[Desktop Action installFont]\nName=Install...\nExec=kfontinst %U\n",
        );
        put(
            "konsolerun.desktop",
            "[Desktop Entry]\nType=Service\nX-KDE-ServiceTypes=KonqPopupMenu/Plugin\nMimeType=application/x-executable;\nActions=run;\nX-KDE-AuthorizeAction=shell_access\n\n[Desktop Action run]\nTryExec=konsole\nExec=konsole --hold -e %f\n\nName=Run In Konsole\n\nComment=Run within Konsole\n",
        );
        put(
            "krename_all.desktop",
            "# A comment first\n[Desktop Entry]\nType=Service\nMimeType=application/octet-stream;inode/directory\nActions=rename;\n\n[Desktop Action rename]\nExec=krename %U\nName=Rename with KRename\n",
        );
        put(
            "krename_dir.desktop",
            "[Desktop Entry]\nType=Service\nMimeType=inode/directory\nActions=rename;\n\n[Desktop Action rename]\nExec=krename -r %U\nName=Rename with KRename (with subfolders)\n",
        );
        data.put(
            "system/mime/subclasses",
            "text/x-shellscript application/x-executable\n",
            0o644,
        );
        data.put(
            "system/mime/aliases",
            "application/x-font-ttf font/ttf\n",
            0o644,
        );
        data
    }

    #[test]
    fn a_folder_gets_the_installed_menus_for_folders_in_english() {
        let menus = installed().load();
        assert_eq!(
            names(&menus, 1, &[folder()]),
            [
                "Open Ghostty Here",
                "Rename with KRename",
                "Rename with KRename (with subfolders)",
                "View Disk Usage Statistics",
            ]
        );
    }

    #[test]
    fn a_maximum_count_takes_a_menu_away() {
        let menus = installed().load();
        assert!(!names(&menus, 2, &[folder()]).contains(&"View Disk Usage Statistics".to_owned()));
    }

    #[test]
    fn a_menu_s_types_match_through_aliases() {
        let menus = installed().load();
        assert_eq!(
            names(&menus, 1, &[file("font/ttf")]),
            ["Install...", "Rename with KRename"]
        );
    }

    #[test]
    fn a_menu_s_types_match_through_parents_and_kiosk_keys_hide_nothing() {
        let menus = installed().load();
        assert_eq!(
            names(&menus, 1, &[file("text/x-shellscript")]),
            ["Rename with KRename", "Run In Konsole"]
        );
    }

    #[test]
    fn every_selected_kind_must_match() {
        let menus = installed().load();
        assert_eq!(
            names(&menus, 2, &[folder(), file("image/png")]),
            ["Rename with KRename"]
        );
    }

    #[test]
    fn the_wildcard_types_match_as_kio_matches_them() {
        let data = Data::new();
        data.menu("anything", "MimeType=all/all;");
        data.menu("files", "MimeType=all/allfiles;");
        data.menu("bare", "MimeType=allfiles;");
        data.menu("pictures", "MimeType=image/*;");
        data.menu("plain", "MimeType=text/plain;");
        let menus = data.load();

        assert_eq!(names(&menus, 1, &[folder()]), ["anything"]);
        assert_eq!(
            names(&menus, 1, &[file("image/png")]),
            ["anything", "bare", "files", "pictures"]
        );
        assert_eq!(
            names(&menus, 1, &[file("imagex/png")]),
            ["anything", "bare", "files"]
        );
        assert_eq!(
            names(&menus, 1, &[file("text/markdown")]),
            ["anything", "bare", "files", "plain"]
        );
    }

    #[test]
    fn excluded_types_take_a_menu_away() {
        let data = Data::new();
        data.menu(
            "most",
            "MimeType=all/all;\nExcludeServiceTypes=image/*,inode/directory",
        );
        let menus = data.load();
        assert_eq!(names(&menus, 1, &[file("text/plain")]), ["most"]);
        assert!(names(&menus, 1, &[file("image/png")]).is_empty());
        assert!(names(&menus, 1, &[folder()]).is_empty());
    }

    #[test]
    fn the_count_keys_bound_the_selection() {
        let data = Data::new();
        data.menu("pairs", "MimeType=all/all;\nX-KDE-RequiredNumberOfUrls=2,4");
        data.menu("several", "MimeType=all/all;\nX-KDE-MinNumberOfUrls=3");
        let menus = data.load();
        let kinds = [file("text/plain")];
        assert!(names(&menus, 1, &kinds).is_empty());
        assert_eq!(names(&menus, 2, &kinds), ["pairs"]);
        assert_eq!(names(&menus, 3, &kinds), ["several"]);
        assert_eq!(names(&menus, 4, &kinds), ["pairs", "several"]);
    }

    #[test]
    fn only_menus_for_local_files_are_offered() {
        let data = Data::new();
        data.menu("file", "MimeType=all/all;\nX-KDE-Protocols=sftp,file");
        data.menu("remote", "MimeType=all/all;\nX-KDE-Protocols=sftp");
        data.menu("trash", "MimeType=all/all;\nX-KDE-Protocol=trash");
        data.menu("not-file", "MimeType=all/all;\nX-KDE-Protocol=!file");
        data.menu("not-trash", "MimeType=all/all;\nX-KDE-Protocol=!trash");
        assert_eq!(
            names(&data.load(), 1, &[file("text/plain")]),
            ["file", "not-trash"]
        );
    }

    #[test]
    fn a_file_without_types_or_actions_is_no_menu() {
        let data = Data::new();
        data.menu("typeless", "ServiceTypes=KonqPopupMenu/Plugin");
        data.put(
            "user/kio/servicemenus/empty.desktop",
            "[Desktop Entry]\nMimeType=all/all;\nActions=gone;\n",
            0o755,
        );
        assert_eq!(data.load().actions().count(), 0);
    }

    #[test]
    fn a_user_s_menu_without_the_executable_bit_is_not_offered() {
        let data = Data::new();
        data.put(
            "user/kio/servicemenus/downloaded.desktop",
            "[Desktop Entry]\nMimeType=all/all;\nActions=go\n[Desktop Action go]\nName=Go\nExec=go\n",
            0o644,
        );
        let menus = data.load();
        assert_eq!(menus.actions().count(), 0);
        assert_eq!(menus.skipped().len(), 1, "named for the log");
        assert!(may_run(0, 0o100_644), "root's need no executable bit");
    }

    #[test]
    fn the_first_file_of_a_name_wins() {
        let data = Data::new();
        let text = |name: &str| {
            format!(
                "[Desktop Entry]\nMimeType=all/all;\nActions=go\n[Desktop Action go]\nName={name}\nExec=go\n"
            )
        };
        data.put("user/kio/servicemenus/same.desktop", &text("Mine"), 0o755);
        data.put(
            "system/kio/servicemenus/same.desktop",
            &text("Theirs"),
            0o755,
        );
        assert_eq!(names(&data.load(), 1, &[folder()]), ["Mine"]);
    }

    #[test]
    fn kservices5_gives_only_its_service_menus() {
        let data = Data::new();
        let text = |name: &str, entry: &str| {
            format!(
                "[Desktop Entry]\nMimeType=all/all;\n{entry}Actions=go\n[Desktop Action go]\nName={name}\nExec=go\n"
            )
        };
        data.put(
            "system/kservices5/old.desktop",
            &text("Old menu", "ServiceTypes=KonqPopupMenu/Plugin\n"),
            0o755,
        );
        data.put(
            "system/kservices5/other.desktop",
            &text("Other service", ""),
            0o755,
        );
        assert_eq!(names(&data.load(), 1, &[folder()]), ["Old menu"]);
    }

    #[test]
    fn a_file_says_where_its_actions_go() {
        let menu = parse(
            Path::new("/m/convert.desktop"),
            b"[Desktop Entry]\nMimeType=image/*;\nX-KDE-Priority=Important\nX-KDE-Submenu=Convert\nActions=png;_SEPARATOR_;bad;webp;\n[Desktop Action png]\nName=To\\sPNG\nExec=c %f\n[Desktop Action bad]\nExec=c\n[Desktop Action webp]\nName=To WebP\nExec=c %f\n",
        )
        .unwrap();
        assert_eq!(menu.priority, Priority::Important);
        assert_eq!(menu.submenu.as_deref(), Some("Convert"));
        let rows: Vec<&str> = menu
            .items
            .iter()
            .map(|item| match item {
                Item::Action(action) => action.id.as_str(),
                Item::Separator => "-",
            })
            .collect();
        assert_eq!(rows, ["convert.desktop:png", "-", "convert.desktop:webp"]);
        assert!(matches!(&menu.items[0], Item::Action(action) if action.name == "To PNG"));
    }

    fn action(exec: &str) -> Action {
        let text = format!(
            "[Desktop Entry]\nMimeType=all/all;\nActions=go\n[Desktop Action go]\nName=Go\nExec={exec}\n"
        );
        match parse(Path::new("/m/go.desktop"), text.as_bytes())
            .unwrap()
            .items
            .remove(0)
        {
            Item::Action(action) => action,
            Item::Separator => unreachable!(),
        }
    }

    #[test]
    fn arguments_keep_their_bytes_and_never_meet_a_shell() {
        let name = std::ffi::OsString::from_vec(b"/data/$(touch x);\xff".to_vec());
        let lines = action("run %F").commands(&[name.clone().into()]).unwrap();
        assert_eq!(lines, [vec!["run".into(), name]]);
    }

    #[test]
    fn a_relative_program_is_refused() {
        for exec in ["./run %f", "bin/run %f", "run/ %f", "../run"] {
            let refused = action(exec).commands(&["/data/a".into()]);
            assert!(
                matches!(refused, Err(LaunchError::Message(_))),
                "{exec}: {refused:?}"
            );
        }
        assert!(
            action("/usr/bin/run %f")
                .commands(&["/data/a".into()])
                .is_ok()
        );
    }

    #[test]
    fn one_choice_starts_a_bounded_number_of_programs() {
        let files: Vec<PathBuf> = (0..=MAX_PROGRAMS)
            .map(|n| format!("/d/{n}").into())
            .collect();
        assert!(matches!(
            action("run %f").commands(&files),
            Err(LaunchError::Message(_))
        ));
        assert_eq!(action("run %F").commands(&files).unwrap().len(), 1);
    }

    #[test]
    fn a_pipe_among_the_menus_holds_nothing_up() {
        let data = Data::new();
        data.menu("real", "MimeType=all/all;");
        let pipe = data.root.path().join("user/kio/servicemenus/pipe.desktop");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(pipe)
                .status()
                .unwrap()
                .success()
        );
        assert_eq!(names(&data.load(), 1, &[folder()]), ["real"]);
    }
}
