//! The Folders panel (W-242), as Dolphin's: a tree of folders under the home
//! folder, or under `/` for a location outside it. It reads a folder only
//! when that folder opens, and it opens the folders above the location shown.

use std::{
    collections::HashMap,
    ffi::OsString,
    path::{Path, PathBuf},
};

use rustphin_core::{display_name, natural_cmp};

/// The folder tree and the rows it shows.
#[derive(Debug)]
pub struct FolderTree {
    root: PathBuf,
    home: bool,
    hidden: bool,
    nodes: HashMap<PathBuf, Node>,
    current: Option<PathBuf>,
    rows: Vec<Row>,
    current_row: Option<usize>,
}

#[derive(Debug, Default)]
struct Node {
    open: bool,
    children: Children,
}

#[derive(Debug, Default)]
enum Children {
    #[default]
    Unread,
    Reading,
    Read(Vec<OsString>),
    Failed,
}

/// One row of the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The folder.
    pub path: PathBuf,
    /// Its name as shown: "Home" or "/" for the root.
    pub name: String,
    /// How deep below the root it is.
    pub depth: usize,
    /// Whether it shows its folders, and whether it has any.
    pub fold: Fold,
    /// Its row key: the path, lossily.
    pub key: String,
}

/// The state of a row's chevron.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fold {
    /// Closed, or not read yet: it may hold folders.
    Closed,
    /// Open, with its folders below it.
    Open,
    /// Open and being read.
    Reading,
    /// Read, with no folders, or unreadable: no chevron.
    Leaf,
}

impl FolderTree {
    /// A tree of the folders below `root`, with `root` open. `home` names
    /// the root "Home" in place of its path.
    pub fn new(root: PathBuf, home: bool) -> Self {
        let mut tree = Self {
            root: root.clone(),
            home,
            hidden: false,
            nodes: HashMap::new(),
            current: None,
            rows: Vec::new(),
            current_row: None,
        };
        tree.nodes.insert(
            root,
            Node {
                open: true,
                children: Children::Unread,
            },
        );
        tree.rebuild();
        tree
    }

    /// The folder at the top.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The rows, top to bottom.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The folder that the active view shows, when it is in the tree.
    pub fn current(&self) -> Option<&Path> {
        self.current.as_deref()
    }

    /// The row of the current folder, once it shows.
    pub fn current_row(&self) -> Option<&Row> {
        self.current_row.and_then(|at| self.rows.get(at))
    }

    /// Opens the folders above `location` and marks it current. A location
    /// outside the root starts a new tree: under `home` when the location
    /// is in it, else under `/`.
    pub fn follow(&mut self, location: &Path, home: Option<&Path>) {
        let (root, is_home) = match home {
            Some(home) if location.starts_with(home) => (home.to_path_buf(), true),
            _ => (PathBuf::from("/"), false),
        };
        if root != self.root {
            let hidden = self.hidden;
            *self = Self::new(root, is_home);
            self.hidden = hidden;
        }
        if let Ok(below) = location.strip_prefix(&self.root) {
            self.nodes.entry(self.root.clone()).or_default().open = true;
            let mut at = self.root.clone();
            for part in below.parent().into_iter().flat_map(Path::components) {
                at.push(part);
                self.nodes.entry(at.clone()).or_default().open = true;
            }
        }
        self.current = Some(location.to_path_buf());
        self.rebuild();
    }

    /// Opens a closed row or closes an open one. Opening reads it again.
    pub fn toggle(&mut self, path: &Path) {
        let node = self.nodes.entry(path.to_path_buf()).or_default();
        node.open = !node.open;
        if node.open && !matches!(node.children, Children::Reading) {
            node.children = Children::Unread;
        }
        self.rebuild();
    }

    /// The open folders that need reading. Each is marked as being read.
    pub fn wanted(&mut self) -> Vec<PathBuf> {
        let mut wanted: Vec<PathBuf> = self
            .rows
            .iter()
            .filter(|row| {
                self.nodes
                    .get(&row.path)
                    .is_some_and(|node| node.open && matches!(node.children, Children::Unread))
            })
            .map(|row| row.path.clone())
            .collect();
        wanted.dedup();
        for path in &wanted {
            if let Some(node) = self.nodes.get_mut(path) {
                node.children = Children::Reading;
            }
        }
        if !wanted.is_empty() {
            self.rebuild();
        }
        wanted
    }

    /// The folders found in `path`, or `None` when it could not be read.
    pub fn read(&mut self, path: &Path, found: Option<Vec<OsString>>) {
        let Some(node) = self.nodes.get_mut(path) else {
            return;
        };
        node.children = match found {
            Some(mut names) => {
                names.sort_by(|a, b| natural_cmp(a.as_encoded_bytes(), b.as_encoded_bytes()));
                Children::Read(names)
            }
            None => Children::Failed,
        };
        self.rebuild();
    }

    /// Shows or leaves out hidden folders. `read` gets them all; a hidden
    /// folder on the way to the current one shows either way. True when
    /// that changed.
    pub fn show_hidden(&mut self, hidden: bool) -> bool {
        let changed = self.hidden != hidden;
        if changed {
            self.hidden = hidden;
            self.rebuild();
        }
        changed
    }

    fn rebuild(&mut self) {
        let mut rows = Vec::new();
        let root = self.root.clone();
        let name = if self.home {
            "Home".to_owned()
        } else {
            display_name(root.as_os_str().as_encoded_bytes()).into_owned()
        };
        self.push(&mut rows, root, name, 0);
        self.current_row = self
            .current
            .as_ref()
            .and_then(|current| rows.iter().position(|row| &row.path == current));
        self.rows = rows;
    }

    fn push(&self, rows: &mut Vec<Row>, path: PathBuf, name: String, depth: usize) {
        let node = self.nodes.get(&path);
        let open = node.is_some_and(|node| node.open);
        let fold = match node.map(|node| &node.children) {
            Some(Children::Read(names)) if names.is_empty() => Fold::Leaf,
            Some(Children::Failed) => Fold::Leaf,
            _ if !open => Fold::Closed,
            Some(Children::Read(_)) => Fold::Open,
            _ => Fold::Reading,
        };
        rows.push(Row {
            key: path.to_string_lossy().into_owned(),
            path: path.clone(),
            name,
            depth,
            fold,
        });
        if fold == Fold::Open
            && let Some(Children::Read(names)) = node.map(|node| &node.children)
        {
            for child in names {
                let below = path.join(child);
                if !self.hidden
                    && child.as_encoded_bytes().starts_with(b".")
                    && !self
                        .current
                        .as_ref()
                        .is_some_and(|current| current.starts_with(&below))
                {
                    continue;
                }
                let name = display_name(child.as_encoded_bytes()).into_owned();
                self.push(rows, below, name, depth + 1);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Option<Vec<OsString>> {
        Some(list.iter().map(OsString::from).collect())
    }

    fn shown(tree: &FolderTree) -> Vec<(String, usize, Fold)> {
        tree.rows()
            .iter()
            .map(|row| (row.name.clone(), row.depth, row.fold))
            .collect()
    }

    #[test]
    fn following_a_location_opens_and_reads_the_folders_above_it_only() {
        let home = Path::new("/home/u");
        let mut tree = FolderTree::new(PathBuf::from("/"), false);
        tree.follow(Path::new("/home/u/Music/Rock"), Some(home));
        assert_eq!(tree.root(), home);
        assert_eq!(
            tree.wanted(),
            [PathBuf::from("/home/u")],
            "only what shows is read"
        );
        tree.read(home, names(&["Music", "docs", "Apps10", "Apps9"]));
        assert_eq!(tree.wanted(), [PathBuf::from("/home/u/Music")]);
        tree.read(Path::new("/home/u/Music"), names(&["Rock"]));
        assert!(tree.wanted().is_empty());
        assert_eq!(
            shown(&tree),
            [
                ("Home".to_owned(), 0, Fold::Open),
                ("Apps9".to_owned(), 1, Fold::Closed),
                ("Apps10".to_owned(), 1, Fold::Closed),
                ("docs".to_owned(), 1, Fold::Closed),
                ("Music".to_owned(), 1, Fold::Open),
                ("Rock".to_owned(), 2, Fold::Closed),
            ]
        );
        assert_eq!(tree.current(), Some(Path::new("/home/u/Music/Rock")));
        assert_eq!(tree.current_row().map(|row| row.depth), Some(2));
    }

    #[test]
    fn a_row_opens_closes_and_shows_no_chevron_without_folders() {
        let mut tree = FolderTree::new(PathBuf::from("/"), false);
        tree.wanted();
        tree.read(Path::new("/"), names(&["etc", "srv"]));
        tree.toggle(Path::new("/srv"));
        assert_eq!(shown(&tree)[2], ("srv".to_owned(), 1, Fold::Reading));
        assert_eq!(tree.wanted(), [PathBuf::from("/srv")]);
        tree.read(Path::new("/srv"), names(&[]));
        assert_eq!(shown(&tree)[2], ("srv".to_owned(), 1, Fold::Leaf));
        tree.toggle(Path::new("/etc"));
        tree.wanted();
        tree.read(Path::new("/etc"), None);
        assert_eq!(shown(&tree)[1], ("etc".to_owned(), 1, Fold::Leaf));
        tree.toggle(Path::new("/"));
        assert_eq!(shown(&tree), [("/".to_owned(), 0, Fold::Closed)]);
        tree.follow(Path::new("/srv"), Some(Path::new("/home/u")));
        assert_eq!(tree.root(), Path::new("/"));
        assert_eq!(shown(&tree)[0], ("/".to_owned(), 0, Fold::Open));
        assert!(tree.wanted().is_empty(), "what was read stays");
    }

    #[test]
    fn hidden_folders_show_on_request_or_on_the_way_to_the_current_one() {
        let mut tree = FolderTree::new(PathBuf::from("/"), false);
        tree.wanted();
        tree.read(Path::new("/"), names(&[".cache", ".tmpA", "srv"]));
        tree.follow(Path::new("/.tmpA/x"), None);
        let names = |tree: &FolderTree| -> Vec<String> {
            tree.rows().iter().map(|row| row.name.clone()).collect()
        };
        assert_eq!(names(&tree), ["/", ".tmpA", "srv"]);
        tree.show_hidden(true);
        assert_eq!(names(&tree), ["/", ".cache", ".tmpA", "srv"]);
    }
}
