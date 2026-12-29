//! File types from the shared MIME database, by file name.
//!
//! A name with no known pattern is reported as generic data. Where that is
//! not enough (service menus), [`by_content`] tells a program, a script or
//! plain text from the file's first bytes.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// The type reported for directories.
pub const DIRECTORY: &str = "inode/directory";
/// The type reported when a name matches no pattern.
pub const UNKNOWN: &str = "application/octet-stream";

#[derive(Debug, Clone)]
struct AsciiMimeSlot {
    hash: u64,
    key: Box<[u8]>,
    value: String,
}

/// Fast open-addressed hash table keyed by lowercased ASCII bytes, supporting
/// zero-allocation, zero-copy case-insensitive ASCII lookups via FNV-1a.
#[derive(Debug, Default)]
struct AsciiMimeTable {
    slots: Box<[Option<AsciiMimeSlot>]>,
    max_len: usize,
    first_byte_mask: u128,
}

impl AsciiMimeTable {
    #[inline]
    fn hash_ci(bytes: &[u8]) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for &b in bytes {
            h ^= u64::from(b.to_ascii_lowercase());
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h
    }

    fn from_map(map: &HashMap<String, (u32, String)>, filter: impl Fn(&str) -> bool) -> Self {
        let items: Vec<(&str, &str)> = map
            .iter()
            .filter(|(k, _)| k.is_ascii() && filter(k))
            .map(|(k, (_, v))| (k.as_str(), v.as_str()))
            .collect();
        if items.is_empty() {
            return Self::default();
        }
        let cap = (items.len() * 2 + 1).next_power_of_two();
        let mask = cap - 1;
        let mut slots: Vec<Option<AsciiMimeSlot>> = vec![None; cap];
        let mut max_len = 0usize;
        let mut first_byte_mask = 0u128;
        for (key, value) in items {
            let bytes = key.as_bytes();
            max_len = max_len.max(bytes.len());
            if let Some(&first) = bytes.first() {
                first_byte_mask |= 1u128 << first;
            }
            let h = Self::hash_ci(bytes);
            let mut idx = (h as usize) & mask;
            while slots[idx].is_some() {
                idx = (idx + 1) & mask;
            }
            slots[idx] = Some(AsciiMimeSlot {
                hash: h,
                key: bytes.to_vec().into_boxed_slice(),
                value: value.to_owned(),
            });
        }
        Self {
            slots: slots.into_boxed_slice(),
            max_len,
            first_byte_mask,
        }
    }

    #[inline]
    fn get_ci(&self, raw: &[u8]) -> Option<&str> {
        if self.slots.is_empty() || raw.is_empty() || raw.len() > self.max_len {
            return None;
        }
        let first = raw[0].to_ascii_lowercase();
        if (self.first_byte_mask & (1u128 << first)) == 0 {
            return None;
        }
        let h = Self::hash_ci(raw);
        let mask = self.slots.len() - 1;
        let mut idx = (h as usize) & mask;
        loop {
            match &self.slots[idx] {
                None => return None,
                Some(slot) if slot.hash == h && slot.key.eq_ignore_ascii_case(raw) => {
                    return Some(slot.value.as_str());
                }
                Some(_) => idx = (idx + 1) & mask,
            }
        }
    }
}

/// The name-matching part of the shared MIME database.
#[derive(Debug, Default)]
pub struct MimeDb {
    /// Lower-cased suffix after `*.` to its type and weight (full Unicode map).
    suffixes: HashMap<String, (u32, String)>,
    /// Lower-cased whole file names (such as `makefile`) to their type and weight.
    literals: HashMap<String, (u32, String)>,
    /// Fast ASCII-only FNV-1a lookup tables built once at load time.
    ascii_suffixes: AsciiMimeTable,
    ascii_plain_literals: AsciiMimeTable,
    ascii_dot_literals: AsciiMimeTable,
    generic_icons: HashMap<String, String>,
    mime_dirs: Vec<PathBuf>,
    descriptions: Mutex<HashMap<String, Option<String>>>,
}

impl MimeDb {
    /// Loads the database from the `mime` folder of each data directory.
    /// Earlier directories win when two give the same pattern the same weight.
    pub fn load(data_dirs: &[PathBuf]) -> Self {
        let mut db = Self {
            mime_dirs: data_dirs.iter().map(|dir| dir.join("mime")).collect(),
            ..Self::default()
        };
        for dir in db.mime_dirs.clone() {
            if let Ok(globs) = fs::read_to_string(dir.join("globs2")) {
                db.add_globs(&globs);
            }
            if let Ok(icons) = fs::read_to_string(dir.join("generic-icons")) {
                for (mime, icon) in icons.lines().filter_map(|line| line.split_once(':')) {
                    db.generic_icons
                        .entry(mime.to_owned())
                        .or_insert_with(|| icon.to_owned());
                }
            }
        }
        db.ascii_suffixes = AsciiMimeTable::from_map(&db.suffixes, |_| true);
        db.ascii_plain_literals = AsciiMimeTable::from_map(&db.literals, |k| !k.contains('.'));
        db.ascii_dot_literals = AsciiMimeTable::from_map(&db.literals, |k| k.contains('.'));
        db
    }

    /// Reads lines of the `globs2` format: `weight:type:pattern[:flags]`.
    /// Patterns other than `*.suffix` and plain names are skipped.
    fn add_globs(&mut self, globs: &str) {
        for line in globs.lines().filter(|line| !line.starts_with('#')) {
            let mut fields = line.splitn(4, ':');
            let (Some(weight), Some(mime), Some(pattern)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            let Ok(weight) = weight.parse::<u32>() else {
                continue;
            };
            let wildcard = |text: &str| text.contains(['*', '?', '[']);
            let (table, key) = match pattern.strip_prefix("*.") {
                Some(suffix) if !wildcard(suffix) => (&mut self.suffixes, suffix),
                None if !wildcard(pattern) && pattern != "__NOGLOBS__" => {
                    (&mut self.literals, pattern)
                }
                _ => continue,
            };
            let entry = table
                .entry(key.to_lowercase())
                .or_insert((0, String::new()));
            // Fonts share *.otf with formula templates, which hardly anyone has.
            let font = weight == entry.0 && mime == "font/otf";
            if entry.1.is_empty() || weight > entry.0 || font {
                *entry = (weight, mime.to_owned());
            }
        }
    }

    /// The MIME type for an entry with this file name.
    pub fn mime_type(&self, name: &[u8], is_dir: bool) -> &str {
        if is_dir {
            return DIRECTORY;
        }
        // Zero-copy, zero-allocation fast path for ASCII names using FNV-1a
        // case-insensitive open-addressed tables.
        if name.is_ascii() {
            if let Some(dot) = name.iter().position(|&b| b == b'.') {
                if let Some(mime) = self.ascii_dot_literals.get_ci(name) {
                    return mime;
                }
                let mut rest = &name[dot + 1..];
                loop {
                    if let Some(mime) = self.ascii_suffixes.get_ci(rest) {
                        return mime;
                    }
                    let Some(next) = rest.iter().position(|&b| b == b'.') else {
                        return UNKNOWN;
                    };
                    rest = &rest[next + 1..];
                }
            }
            return self.ascii_plain_literals.get_ci(name).unwrap_or(UNKNOWN);
        }
        let lower = String::from_utf8_lossy(name).to_lowercase();
        self.lookup_lower(&lower)
    }

    fn lookup_lower(&self, lower: &str) -> &str {
        if let Some((_, mime)) = self.literals.get(lower) {
            return mime;
        }
        // Try the longest suffix first, so "archive.tar.gz" matches "tar.gz".
        let mut rest = lower;
        while let Some((_, suffix)) = rest.split_once('.') {
            if let Some((_, mime)) = self.suffixes.get(suffix) {
                return mime;
            }
            rest = suffix;
        }
        UNKNOWN
    }

    /// Icon names to try for a type, most specific first.
    pub fn icon_names(&self, mime: &str) -> Vec<String> {
        if mime == DIRECTORY {
            return vec!["folder".to_owned(), "inode-directory".to_owned()];
        }
        let mut names = vec![mime.replace('/', "-")];
        names.extend(self.generic_icons.get(mime).cloned());
        if let Some((media, _)) = mime.split_once('/') {
            names.push(format!("{media}-x-generic"));
        }
        names.push("unknown".to_owned());
        names.dedup();
        names
    }

    /// A human-readable name for a type, such as "Plain text document".
    /// Falls back to the type itself when the database has no description.
    pub fn description(&self, mime: &str) -> String {
        let mut cache = self
            .descriptions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(found) = cache.get(mime) {
            return found.clone().unwrap_or_else(|| mime.to_owned());
        }
        let found = self
            .mime_dirs
            .iter()
            .find_map(|dir| read_comment(dir, mime));
        let answer = found.clone().unwrap_or_else(|| mime.to_owned());
        cache.insert(mime.to_owned(), found);
        answer
    }
}

/// Reads the untranslated `<comment>` of a type's definition file.
fn read_comment(mime_dir: &Path, mime: &str) -> Option<String> {
    // A type is "media/subtype"; anything else must not become a path.
    let (media, subtype) = mime.split_once('/')?;
    if [media, subtype]
        .iter()
        .any(|part| part.is_empty() || part.contains(['/', '\\']) || *part == "..")
    {
        return None;
    }
    let xml = fs::read_to_string(mime_dir.join(media).join(format!("{subtype}.xml"))).ok()?;
    let start = xml.find("<comment>")? + "<comment>".len();
    let end = start + xml[start..].find("</comment>")?;
    let text = xml[start..end]
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">");
    Some(text)
}

/// How much of a file is looked at to tell its type by content.
const SNIFFED_BYTES: u64 = 4096;

/// The type of the file at `path` by what it starts with, for one whose
/// name tells nothing ([`UNKNOWN`]): a program, a script or plain text, as
/// KDE tells them. Reads at most 4 KiB; a pipe or a device is never read.
/// Call it off the UI thread.
pub fn by_content(path: &Path) -> &'static str {
    use std::{
        io::Read as _,
        os::unix::fs::{MetadataExt as _, OpenOptionsExt as _},
    };
    let flags = rustix::fs::OFlags::NONBLOCK | rustix::fs::OFlags::NOCTTY;
    let Ok(flags) = i32::try_from(flags.bits()) else {
        return UNKNOWN;
    };
    let Ok(file) = fs::OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(path)
    else {
        return UNKNOWN;
    };
    let Ok(facts) = file.metadata() else {
        return UNKNOWN;
    };
    if !facts.is_file() {
        return UNKNOWN;
    }
    let mut head = Vec::new();
    if file.take(SNIFFED_BYTES).read_to_end(&mut head).is_err() {
        return UNKNOWN;
    }
    if head.starts_with(b"\x7fELF") && facts.mode() & 0o111 != 0 {
        return "application/x-executable";
    }
    let text = !head.is_empty()
        && !head.contains(&0)
        && match std::str::from_utf8(&head) {
            Ok(_) => true,
            // Cut inside a character at the end of what was read.
            Err(error) => error.error_len().is_none() && head.len() as u64 == SNIFFED_BYTES,
        };
    match text {
        true if head.starts_with(b"#!") => "text/x-shellscript",
        true => "text/plain",
        false => UNKNOWN,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn database() -> (tempfile::TempDir, MimeDb) {
        let dir = tempfile::tempdir().unwrap();
        let mime = dir.path().join("mime");
        fs::create_dir_all(mime.join("text")).unwrap();
        fs::write(
            mime.join("globs2"),
            "# comment\n\
             50:text/plain:*.txt\n\
             50:application/gzip:*.gz\n\
             50:application/x-compressed-tar:*.tar.gz\n\
             50:text/x-makefile:makefile\n\
             40:text/x-old:*.md\n\
             60:text/markdown:*.md\n\
             50:application/x-sharedlib:*.so.[0-9]*\n\
             0:model/materialx:__NOGLOBS__\n\
             50:application/vnd.oasis.opendocument.formula-template:*.otf\n\
             50:font/otf:*.otf\n\
             not a valid line\n",
        )
        .unwrap();
        fs::write(mime.join("generic-icons"), "text/markdown:text-x-generic\n").unwrap();
        fs::write(
            mime.join("text/plain.xml"),
            "<mime-type type=\"text/plain\">\n  <comment>Plain text &amp; notes</comment>\n  \
             <comment xml:lang=\"fr\">Texte brut</comment>\n</mime-type>",
        )
        .unwrap();
        let db = MimeDb::load(&[dir.path().to_path_buf()]);
        (dir, db)
    }

    #[test]
    #[allow(clippy::unwrap_used)] // a test
    fn a_file_whose_name_tells_nothing_is_told_by_its_content() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let told = |name: &str, bytes: &[u8], mode: u32| {
            let path = dir.path().join(name);
            fs::write(&path, bytes).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            by_content(&path)
        };
        let mut cut = vec![b'a'; 4095];
        cut.extend("\u{e9}t\u{e9}".as_bytes());

        assert_eq!(
            told("program", b"\x7fELF\0\0", 0o755),
            "application/x-executable"
        );
        assert_eq!(told("library", b"\x7fELF\0\0", 0o644), UNKNOWN);
        assert_eq!(told("script", b"#!/bin/sh\n", 0o644), "text/x-shellscript");
        assert_eq!(told("README", b"Read me\n", 0o644), "text/plain");
        assert_eq!(told("long", &cut, 0o644), "text/plain");
        assert_eq!(told("data", b"ab\0cd", 0o644), UNKNOWN);
        assert_eq!(told("latin", b"caf\xe9", 0o644), UNKNOWN);
        assert_eq!(told("empty", b"", 0o644), UNKNOWN);
        assert_eq!(by_content(dir.path()), UNKNOWN);
    }

    #[test]
    fn matches_suffixes_without_regard_to_case() {
        let (_dir, db) = database();
        assert_eq!(db.mime_type(b"notes.txt", false), "text/plain");
        assert_eq!(db.mime_type(b"NOTES.TXT", false), "text/plain");
    }

    /// The shared database gives the ending to 2 types: fonts were templates.
    #[test]
    fn an_otf_file_is_a_font() {
        let (_dir, db) = database();
        assert_eq!(db.mime_type(b"Inter.otf", false), "font/otf");
    }

    #[test]
    fn the_longest_matching_suffix_wins() {
        let (_dir, db) = database();
        assert_eq!(
            db.mime_type(b"backup.tar.gz", false),
            "application/x-compressed-tar"
        );
        assert_eq!(db.mime_type(b"log.gz", false), "application/gzip");
    }

    #[test]
    fn dots_earlier_in_the_name_do_not_hide_the_extension() {
        let (_dir, db) = database();
        assert_eq!(db.mime_type(b"report.final.v2.txt", false), "text/plain");
    }

    #[test]
    fn the_heavier_pattern_wins_for_the_same_suffix() {
        let (_dir, db) = database();
        assert_eq!(db.mime_type(b"README.md", false), "text/markdown");
    }

    #[test]
    fn whole_names_match_and_directories_are_directories() {
        let (_dir, db) = database();
        assert_eq!(db.mime_type(b"Makefile", false), "text/x-makefile");
        assert_eq!(db.mime_type(b"notes.txt", true), DIRECTORY);
    }

    #[test]
    fn unmatched_and_non_utf8_names_are_generic_data() {
        let (_dir, db) = database();
        assert_eq!(db.mime_type(b"mystery", false), UNKNOWN);
        assert_eq!(db.mime_type(b".hidden", false), UNKNOWN);
        assert_eq!(db.mime_type(b"bad\xff.bin", false), UNKNOWN);
        assert_eq!(db.mime_type(b"lib.so.6", false), UNKNOWN);
    }

    #[test]
    fn icon_names_go_from_specific_to_generic() {
        let (_dir, db) = database();
        assert_eq!(
            db.icon_names("text/markdown"),
            ["text-markdown", "text-x-generic", "unknown"]
        );
        assert_eq!(
            db.icon_names("application/gzip"),
            ["application-gzip", "application-x-generic", "unknown"]
        );
        assert_eq!(db.icon_names(DIRECTORY), ["folder", "inode-directory"]);
    }

    #[test]
    fn descriptions_come_from_the_database_or_fall_back_to_the_type() {
        let (_dir, db) = database();
        assert_eq!(db.description("text/plain"), "Plain text & notes");
        assert_eq!(db.description("text/markdown"), "text/markdown");
        assert_eq!(db.description("../../etc/passwd"), "../../etc/passwd");
    }
}
