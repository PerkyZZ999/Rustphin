//! What Git says of the entries of a folder (W-288).
//!
//! A repository can name programs in its own settings that `git status`
//! runs: a clean filter, a file-system monitor. To open the folder of an
//! unpacked download must not let them loose. So Git runs in the namespace
//! of the preview renderers: it sees the repository and no other folder of
//! the user, all of it read-only, and has no network. A program that the
//! repository brings along can change nothing there and reach nobody.
//! Without bubblewrap or Git there are no marks.

use std::{
    collections::HashMap,
    ffi::OsStr,
    fs::File,
    io::Read as _,
    os::{fd::AsFd as _, unix::ffi::OsStrExt as _},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::Duration,
};

use crate::{preview_process, xdg};

const GIT: &str = "/usr/bin/git";
/// How long one reading may take: a very large repository gets no marks.
const TIME: Duration = Duration::from_secs(10);
/// The longest answer that is read.
const MAX_OUTPUT: usize = 16 * 1024 * 1024;

/// What Git says of one entry, the most pressing last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mark {
    /// Left out of the repository by an ignore file.
    Ignored,
    /// Not committed yet.
    New,
    /// Changed since the last commit; for a folder, something in it is.
    Modified,
    /// A merge left it in conflict.
    Conflicted,
}

/// The marks of the entries of one folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Marks {
    /// The folder itself is new or ignored, and so is all in it.
    whole: Option<Mark>,
    names: HashMap<Vec<u8>, Mark>,
}

impl Marks {
    /// The mark of the entry `name`; `None` for one without changes.
    pub fn of(&self, name: &[u8]) -> Option<Mark> {
        // Git says nothing of its own folder.
        if name == b".git" {
            return None;
        }
        self.whole.or_else(|| self.names.get(name).copied())
    }

    /// Whether no entry has a mark.
    pub fn is_empty(&self) -> bool {
        self.whole.is_none() && self.names.is_empty()
    }
}

/// Reads the marks of the entries of `folder`; none for a folder outside a
/// repository, on a network, or when Git cannot say. Call off the UI thread.
pub fn marks(folder: &Path, cancelled: &AtomicBool) -> Marks {
    read(folder, cancelled).unwrap_or_default()
}

fn read(folder: &Path, cancelled: &AtomicBool) -> Option<Marks> {
    let folder = folder.canonicalize().ok()?;
    if !crate::tree_size::local_filesystem(File::open(&folder).ok()?.as_fd()).ok()? {
        return None;
    }
    let root = folder.ancestors().find(|at| at.join(".git").exists())?;
    // Binding the whole system would show it the session's sockets.
    root.parent()?;
    let inside = folder.strip_prefix(root).ok()?;
    if inside.starts_with(".git") {
        return None;
    }
    let mut command = preview_process::namespace(GIT);
    command.arg("--ro-bind").args([root, root]);
    if let Some(elsewhere) = linked(root) {
        command.arg("--ro-bind").args([&elsewhere, &elsewhere]);
    }
    // The user's own ignore file, at the place that Git looks by itself.
    if let Some(ignore) = ignore_file(xdg::home(), xdg::config_home()) {
        command
            .arg("--ro-bind-try")
            .arg(ignore)
            .arg("/etc/rustphin-git/git/ignore");
    }
    command
        .args(["--setenv", "XDG_CONFIG_HOME", "/etc/rustphin-git"])
        .args(["--setenv", "GIT_CONFIG_NOSYSTEM", "1"])
        .args(["--setenv", "GIT_NO_LAZY_FETCH", "1"])
        .args(["--", GIT, "--no-optional-locks"])
        .args(["-c", "core.fsmonitor=false", "-C"])
        .arg(&folder)
        .args(["status", "--porcelain=v1", "-z", "--ignored"])
        .args(["--untracked-files=normal", "--ignore-submodules=all"])
        .args(["--", "."]);
    let said = preview_process::capture_within(command, MAX_OUTPUT, cancelled, TIME).ok()?;
    Some(parse(&said, inside.as_os_str().as_bytes()))
}

/// The user's own ignore file: the one that Git's configuration names, else
/// the usual one. `~/.gitconfig` counts over the file in `config`, as it does
/// for Git.
///
/// shortcut: files that the configuration includes are not read; ask Git for
/// the value when users meet that.
fn ignore_file(home: Option<PathBuf>, config: Option<PathBuf>) -> Option<PathBuf> {
    let files = [
        home.as_ref().map(|home| home.join(".gitconfig")),
        config.as_ref().map(|config| config.join("git/config")),
    ];
    let named = files.into_iter().flatten().find_map(|file| {
        let mut text = String::new();
        let file = crate::file_read::open_regular(&file).ok()?;
        file.take(256 * 1024).read_to_string(&mut text).ok()?;
        excludes_file(&text)
    });
    let Some(named) = named else {
        return Some(config?.join("git/ignore"));
    };
    let path = match named.strip_prefix("~/") {
        Some(inside) => home?.join(inside),
        None => PathBuf::from(named),
    };
    path.is_absolute().then_some(path)
}

/// The value of `core.excludesFile` in the text of a Git configuration.
fn excludes_file(text: &str) -> Option<String> {
    let (mut in_core, mut found) = (false, None);
    for line in text.lines().map(str::trim) {
        if let Some(section) = line.strip_prefix('[') {
            in_core = section
                .split(']')
                .next()
                .is_some_and(|name| name.trim().eq_ignore_ascii_case("core"));
        } else if in_core
            && let Some((key, value)) = line.split_once('=')
            && key.trim().eq_ignore_ascii_case("excludesfile")
        {
            let value = value.trim();
            found = Some(match value.strip_prefix('"') {
                Some(quoted) => quoted.split('"').next().unwrap_or_default().to_owned(),
                None => {
                    let end = value.find(['#', ';']).unwrap_or(value.len());
                    value[..end].trim().to_owned()
                }
            });
        }
    }
    // The last one counts; an empty value names no file.
    found.filter(|value| !value.is_empty())
}

/// Where the repository of a linked worktree or a submodule is: its `.git`
/// is a file that names it.
fn linked(root: &Path) -> Option<PathBuf> {
    let file = root.join(".git");
    if !file.is_file() {
        return None;
    }
    let mut said = Vec::new();
    File::open(file)
        .ok()?
        .take(4096)
        .read_to_end(&mut said)
        .ok()?;
    let named = said.strip_prefix(b"gitdir: ")?.trim_ascii_end();
    let git = root.join(OsStr::from_bytes(named)).canonicalize().ok()?;
    // A worktree's own part is in `worktrees/<name>` of the repository.
    let parent = git.parent()?;
    let whole = if parent.file_name() == Some(OsStr::new("worktrees")) {
        parent.parent()?.to_owned()
    } else {
        git
    };
    // Only what is a repository is shown to Git.
    whole.join("HEAD").exists().then_some(whole)
}

/// The marks in the answer `said` for the folder `inside` the repository:
/// "XY path" records ended by NUL, with paths from the root; a renamed
/// entry's old path is a record of its own after it.
pub fn parse(said: &[u8], inside: &[u8]) -> Marks {
    let mut marks = Marks::default();
    let mut records = said.split(|byte| *byte == 0);
    while let Some(record) = records.next() {
        let (Some(&[x, y, b' ']), Some(path)) = (record.first_chunk::<3>(), record.get(3..)) else {
            continue;
        };
        if matches!(x, b'R' | b'C') || matches!(y, b'R' | b'C') {
            records.next();
        }
        let mark = match (x, y) {
            (b'!', _) => Mark::Ignored,
            (b'U', _) | (_, b'U') | (b'A', b'A') | (b'D', b'D') => Mark::Conflicted,
            (b'?' | b'A', _) | (_, b'A') => Mark::New,
            _ => Mark::Modified,
        };
        let path = path.strip_suffix(b"/").unwrap_or(path);
        if contains(path, inside) {
            marks.whole = marks.whole.max(Some(mark));
            continue;
        }
        let Some(rest) = below(path, inside) else {
            continue;
        };
        let (name, deeper) = match rest.iter().position(|byte| *byte == b'/') {
            Some(at) => (&rest[..at], true),
            None => (rest, false),
        };
        let mark = match (deeper, mark) {
            // A folder is not ignored for one ignored file in it.
            (true, Mark::Ignored) => continue,
            (true, Mark::New) => Mark::Modified,
            (_, mark) => mark,
        };
        let held = marks.names.entry(name.to_owned()).or_insert(mark);
        *held = mark.max(*held);
    }
    marks
}

/// Whether the entry at `path` is the folder `inside` or holds it.
fn contains(path: &[u8], inside: &[u8]) -> bool {
    path == inside || below(inside, path).is_some()
}

/// `path` as seen from the folder `inside`, when it is in it.
fn below<'a>(path: &'a [u8], inside: &[u8]) -> Option<&'a [u8]> {
    if inside.is_empty() {
        return Some(path);
    }
    path.strip_prefix(inside)?.strip_prefix(b"/")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::{fs, process::Command};

    use super::*;

    fn git(at: &Path, args: &[&str]) {
        let done = Command::new(GIT)
            .current_dir(at)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args([
                "-c",
                "init.defaultBranch=main",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
    }

    /// A repository with `src/kept`, `src/changed` and an ignored `out`.
    fn repository() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        git(at, &["init", "-q"]);
        fs::create_dir_all(at.join("src")).unwrap();
        fs::create_dir_all(at.join("out")).unwrap();
        fs::create_dir_all(at.join("docs")).unwrap();
        for file in ["src/kept", "src/changed", "docs/page", "out/made"] {
            fs::write(at.join(file), "one").unwrap();
        }
        fs::write(at.join(".gitignore"), "out/\n*.tmp\n").unwrap();
        git(at, &["add", "."]);
        git(at, &["commit", "-qm", "first"]);
        dir
    }

    fn of(folder: &Path, name: &str) -> Option<Mark> {
        marks(folder, &AtomicBool::new(false)).of(name.as_bytes())
    }

    /// I-18: files that such an ignore file names had the mark of new files.
    #[test]
    fn the_ignore_file_that_the_user_s_configuration_names_is_found() {
        let text = "[user]\n excludesfile = no\n[Core]\n\tExcludesFile = ~/.ignore # mine\n";
        assert_eq!(excludes_file(text).as_deref(), Some("~/.ignore"));
        let quoted = "[core]\nexcludesfile=\"/a b/#x\"\n[alias]\nexcludesfile = y";
        assert_eq!(excludes_file(quoted).as_deref(), Some("/a b/#x"));
        assert_eq!(excludes_file("[core]\nexcludesfile =\n"), None);

        let dir = tempfile::tempdir().unwrap();
        let (home, config) = (dir.path().to_owned(), dir.path().join(".config"));
        let found = || ignore_file(Some(home.clone()), Some(config.clone()));
        assert_eq!(found(), Some(config.join("git/ignore")));
        std::fs::create_dir_all(config.join("git")).unwrap();
        std::fs::write(config.join("git/config"), quoted).unwrap();
        assert_eq!(found(), Some("/a b/#x".into()));
        std::fs::write(home.join(".gitconfig"), text).unwrap();
        assert_eq!(found(), Some(home.join(".ignore")));
    }

    #[test]
    fn entries_and_the_folders_that_hold_them_carry_what_git_says() {
        let dir = repository();
        let at = dir.path();
        assert_eq!(of(at, "src"), None);
        fs::write(at.join("src/changed"), "two two").unwrap();
        fs::write(at.join("docs/scratch.tmp"), "").unwrap();
        fs::create_dir(at.join("fresh")).unwrap();
        fs::write(at.join("fresh/a"), "").unwrap();
        for (name, mark) in [
            ("src", Some(Mark::Modified)),
            ("docs", None),
            ("out", Some(Mark::Ignored)),
            ("fresh", Some(Mark::New)),
            (".gitignore", None),
            (".git", None),
        ] {
            assert_eq!(of(at, name), mark, "{name}");
        }
        assert_eq!(of(&at.join("src"), "changed"), Some(Mark::Modified));
        assert_eq!(of(&at.join("src"), "kept"), None);
        // All in a folder that is new or ignored itself.
        assert_eq!(of(&at.join("fresh"), "a"), Some(Mark::New));
        assert_eq!(of(&at.join("out"), "made"), Some(Mark::Ignored));
        assert!(marks(&at.join(".git"), &AtomicBool::new(false)).is_empty());
    }

    #[test]
    fn a_program_that_the_repository_names_gets_nowhere() {
        let dir = repository();
        let outside = tempfile::tempdir().unwrap();
        let at = dir.path();
        let trap = |name: &str| format!("touch {}; cat", outside.path().join(name).display());
        fs::write(at.join(".gitattributes"), "* filter=trap").unwrap();
        fs::write(at.join("src/changed"), "two").unwrap();
        git(at, &["config", "filter.trap.clean", &trap("filter")]);
        git(at, &["config", "core.fsmonitor", &trap("monitor")]);
        assert_eq!(of(at, "src"), Some(Mark::Modified));
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
        // Git alone would have run it: the trap works.
        git(at, &["status"]);
        assert_ne!(fs::read_dir(outside.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_linked_worktree_is_read_through_its_repository() {
        let dir = repository();
        let beside = tempfile::tempdir().unwrap();
        let tree = beside.path().join("tree");
        git(
            dir.path(),
            &["worktree", "add", "-q", tree.to_str().unwrap()],
        );
        fs::write(tree.join("docs/page"), "two two").unwrap();
        assert_eq!(of(&tree, "docs"), Some(Mark::Modified));
        assert_eq!(of(&tree, "src"), None);
    }

    #[test]
    fn a_folder_outside_a_repository_has_no_marks() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a"), "").unwrap();
        assert!(marks(dir.path(), &AtomicBool::new(false)).is_empty());
    }

    #[test]
    fn names_with_spaces_renames_and_conflicts_are_read() {
        let marks = parse(
            b"R  a b/new\0a b/old\0UU a b/both\0 M a b/sub/x\0?? a b/sub/y\0",
            b"a b",
        );
        assert_eq!(marks.of(b"new"), Some(Mark::Modified));
        assert_eq!(marks.of(b"old"), None);
        assert_eq!(marks.of(b"both"), Some(Mark::Conflicted));
        assert_eq!(marks.of(b"sub"), Some(Mark::Modified));
        // A folder whose name only begins alike is another folder.
        assert!(parse(b" M a bc/x\0", b"a b").is_empty());
        assert!(parse(b"x\0\0?? \xff", b"").of(b"\xff").is_some());
    }
}
