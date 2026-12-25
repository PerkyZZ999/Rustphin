//! Icon lookup in freedesktop icon themes.
//!
//! Follows the lookup of the Icon Theme specification: a theme, then the
//! themes it inherits, then `hicolor`; within each, a directory whose size
//! fits is preferred and otherwise the closest one is taken. Only scale-1
//! directories and SVG or PNG files are considered.

use std::{
    collections::HashSet,
    ffi::OsString,
    fs,
    os::unix::ffi::OsStrExt as _,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, AtomicUsize, Ordering},
    thread,
};

/// The theme every lookup ends in.
const FALLBACK_THEME: &str = "hicolor";
const EXTENSIONS: [&str; 2] = [".svg", ".png"];
const SHARDS: usize = 16;

/// Fast 64-bit FNV-1a hash for icon stems.
#[inline]
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Packed `AtomicU32` layout for one icon hit:
/// - bits 0..24: directory index in `IconTheme::dirs`
/// - bit 24: extension index (0 = `.svg`, 1 = `.png`)
/// - bits 25..27: symlink verification state (`LINK_*`)
const DIR_MASK: u32 = 0x00FF_FFFF;
const EXT_SHIFT: u32 = 24;
const LINK_SHIFT: u32 = 25;
const LINK_MASK: u32 = 0b11 << LINK_SHIFT;

const LINK_REGULAR: u32 = 0;
const LINK_UNCHECKED: u32 = 1;
const LINK_VALID: u32 = 2;
const LINK_BROKEN: u32 = 3;

#[inline]
fn pack_hit(dir: u32, ext: u8, symlink: bool) -> u32 {
    let link = if symlink {
        LINK_UNCHECKED
    } else {
        LINK_REGULAR
    };
    (dir & DIR_MASK) | (u32::from(ext & 1) << EXT_SHIFT) | (link << LINK_SHIFT)
}

#[inline]
fn hit_dir(packed: u32) -> u32 {
    packed & DIR_MASK
}

#[inline]
fn hit_ext(packed: u32) -> usize {
    ((packed >> EXT_SHIFT) & 1) as usize
}

#[inline]
fn hit_link_state(packed: u32) -> u32 {
    (packed & LINK_MASK) >> LINK_SHIFT
}

#[derive(Debug, Clone, Copy, Default)]
struct Slot {
    hash32: u32,
    stem_start: u32,
    stem_len: u16,
    hit_len: u16,
    hit_start: u32,
}

#[derive(Debug, Default)]
struct Shard {
    /// Flat UTF-8 arena holding every unique icon stem in this shard.
    stems: Box<[u8]>,
    /// Flat array of packed hits (`AtomicU32`) grouped contiguously per stem.
    hits: Box<[AtomicU32]>,
    /// Power-of-two open-addressed hash table mapping stem -> slice of `hits`.
    slots: Box<[Slot]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sizing {
    Fixed,
    Scalable { min: u32, max: u32 },
    Threshold(u32),
}

#[derive(Debug)]
struct ThemeDir {
    path: PathBuf,
    size: u32,
    sizing: Sizing,
    /// Position of the directory's theme in the inheritance chain.
    theme: usize,
}

impl ThemeDir {
    /// How far this directory's icons are from `size`; zero means they fit.
    fn distance(&self, size: u32) -> u32 {
        let (min, max) = match self.sizing {
            Sizing::Fixed => (self.size, self.size),
            Sizing::Scalable { min, max } => (min, max),
            Sizing::Threshold(threshold) => (
                self.size.saturating_sub(threshold),
                self.size.saturating_add(threshold),
            ),
        };
        if size < min {
            min - size
        } else {
            size.saturating_sub(max)
        }
    }
}

/// An icon theme with everything it inherits from.
#[derive(Debug, Default)]
pub struct IconTheme {
    dirs: Vec<ThemeDir>,
    shards: [Shard; SHARDS],
}

impl IconTheme {
    /// Loads the theme called `name` from the `icons` folder of each data
    /// directory. An unknown theme still yields the `hicolor` fallback.
    pub fn load(name: &str, data_dirs: &[PathBuf]) -> Self {
        let bases: Vec<PathBuf> = data_dirs
            .iter()
            .map(|dir| dir.join("icons"))
            .filter(|dir| dir.is_dir())
            .collect();
        let mut chain: Vec<String> = Vec::new();
        let mut pending = vec![name.to_owned()];
        let mut dirs = Vec::new();
        while let Some(theme) = pending.pop() {
            // A theme name comes from configuration: it must be a single path component.
            let valid = !theme.is_empty() && !theme.contains(['/', '\\']) && theme != "..";
            if !valid || chain.contains(&theme) {
                continue;
            }
            let theme_bases: Vec<PathBuf> = bases
                .iter()
                .map(|base| base.join(&theme))
                .filter(|dir| dir.is_dir())
                .collect();
            let Some(index) = theme_bases
                .iter()
                .find_map(|dir| fs::read_to_string(dir.join("index.theme")).ok())
            else {
                continue;
            };
            let rank = chain.len();
            chain.push(theme);
            let (inherits, sections) = parse_index(&index);
            for (subdir, size, sizing) in sections {
                for base in &theme_bases {
                    dirs.push(ThemeDir {
                        path: base.join(&subdir),
                        size,
                        sizing,
                        theme: rank,
                    });
                }
            }
            // Depth-first, in the order the theme lists its parents.
            pending.extend(inherits.into_iter().rev());
            if pending.is_empty() && !chain.iter().any(|theme| theme == FALLBACK_THEME) {
                pending.push(FALLBACK_THEME.to_owned());
            }
        }
        if dirs.is_empty() {
            return Self {
                dirs,
                shards: std::array::from_fn(|_| Shard::default()),
            };
        }

        // Phase 1: dynamically work-steal theme directories across worker
        // threads using `getdents64` (`RawDir`), partitioning discovered icons
        // into 16 hash shards so Phase 2 builds compact L2-resident tables in
        // parallel. Non-existent candidate directories fail `open(O_DIRECTORY)`
        // directly in workers without upfront sequential `stat()` calls.
        #[derive(Clone, Copy)]
        struct RawItem {
            hash32: u32,
            start: u32,
            len: u16,
            packed: u32,
        }
        struct WorkerOut {
            arena: Vec<u8>,
            shards: [Vec<RawItem>; SHARDS],
        }
        let dir_count = dirs.len().min(DIR_MASK as usize);
        let workers = thread::available_parallelism()
            .map_or(1, usize::from)
            .clamp(1, 8)
            .min(dir_count);
        let dirs_slice = &dirs[..dir_count];
        let next_dir = AtomicUsize::new(0);
        let worker_outputs: Vec<WorkerOut> = thread::scope(|scope| {
            let handles: Vec<_> = (0..workers)
                .map(|_| {
                    let next_dir = &next_dir;
                    scope.spawn(move || {
                        let mut arena = Vec::with_capacity(64 * 1024);
                        let mut shards: [Vec<RawItem>; SHARDS] =
                            std::array::from_fn(|_| Vec::new());
                        let mut buf: Vec<u8> = Vec::with_capacity(64 * 1024);
                        loop {
                            let dir_idx = next_dir.fetch_add(1, Ordering::Relaxed);
                            if dir_idx >= dir_count {
                                break;
                            }
                            scan_dir_raw(
                                &dirs_slice[dir_idx].path,
                                dir_idx as u32,
                                &mut buf,
                                &mut arena,
                                |hash, start, len, packed| {
                                    let shard = (hash >> 60) as usize;
                                    shards[shard].push(RawItem {
                                        hash32: hash as u32,
                                        start,
                                        len,
                                        packed,
                                    });
                                },
                            );
                        }
                        WorkerOut { arena, shards }
                    })
                })
                .collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });

        // Phase 2: build each of the 16 shards in parallel. Each shard hashes
        // into an L1/L2-sized 4-byte index table and then produces an exact
        // 2x-sized `Slot` table with packed 4-byte `AtomicU32` hits.
        let build_shard = |shard_id: usize| -> Shard {
            let total: usize = worker_outputs
                .iter()
                .map(|w| w.shards[shard_id].len())
                .sum();
            if total == 0 {
                return Shard::default();
            }
            struct UniqueStem {
                hash32: u32,
                stem_start: u32,
                stem_len: u16,
                hit_count: u16,
                hit_start: u32,
            }
            const EMPTY: u32 = u32::MAX;
            let mut table_cap = ((total / 4).max(32) * 2).next_power_of_two();
            let mut table = vec![EMPTY; table_cap];
            let mut unique: Vec<UniqueStem> = Vec::with_capacity((total / 4).max(32));
            let mut stems = Vec::with_capacity(total * 4);
            let mut item_stems = Vec::with_capacity(total);

            for w in &worker_outputs {
                for item in &w.shards[shard_id] {
                    let stem =
                        &w.arena[item.start as usize..item.start as usize + usize::from(item.len)];
                    if unique.len() * 2 >= table_cap {
                        table_cap *= 2;
                        let mask = table_cap - 1;
                        table.clear();
                        table.resize(table_cap, EMPTY);
                        for (id, u) in unique.iter().enumerate() {
                            let mut pos = (u.hash32 as usize) & mask;
                            while table[pos] != EMPTY {
                                pos = (pos + 1) & mask;
                            }
                            table[pos] = id as u32;
                        }
                    }
                    let mask = table_cap - 1;
                    let mut pos = (item.hash32 as usize) & mask;
                    let stem_id = loop {
                        let entry = table[pos];
                        if entry == EMPTY {
                            let Ok(stem_start) = u32::try_from(stems.len()) else {
                                break EMPTY;
                            };
                            let id = unique.len() as u32;
                            stems.extend_from_slice(stem);
                            unique.push(UniqueStem {
                                hash32: item.hash32,
                                stem_start,
                                stem_len: item.len,
                                hit_count: 1,
                                hit_start: 0,
                            });
                            table[pos] = id;
                            break id;
                        }
                        let u = &mut unique[entry as usize];
                        if u.hash32 == item.hash32
                            && u.stem_len == item.len
                            && &stems[u.stem_start as usize
                                ..u.stem_start as usize + usize::from(u.stem_len)]
                                == stem
                        {
                            u.hit_count = u.hit_count.saturating_add(1);
                            break entry;
                        }
                        pos = (pos + 1) & mask;
                    };
                    item_stems.push(stem_id);
                }
            }

            let mut cursor = 0u32;
            for u in &mut unique {
                u.hit_start = cursor;
                cursor = cursor.saturating_add(u32::from(u.hit_count));
                u.hit_count = 0;
            }
            let mut hits_raw = vec![0u32; cursor as usize];
            let mut stem_iter = item_stems.into_iter();
            for w in &worker_outputs {
                for item in &w.shards[shard_id] {
                    let Some(stem_id) = stem_iter.next() else {
                        break;
                    };
                    if stem_id == EMPTY {
                        continue;
                    }
                    let u = &mut unique[stem_id as usize];
                    let pos = u.hit_start as usize + usize::from(u.hit_count);
                    if pos < hits_raw.len() {
                        hits_raw[pos] = item.packed;
                        u.hit_count = u.hit_count.saturating_add(1);
                    }
                }
            }

            let slot_cap = (unique.len().max(1) * 2).next_power_of_two();
            let slot_mask = slot_cap - 1;
            let mut slots = vec![Slot::default(); slot_cap];
            for u in unique {
                let mut pos = (u.hash32 as usize) & slot_mask;
                while slots[pos].hit_len != 0 {
                    pos = (pos + 1) & slot_mask;
                }
                slots[pos] = Slot {
                    hash32: u.hash32,
                    stem_start: u.stem_start,
                    stem_len: u.stem_len,
                    hit_len: u.hit_count,
                    hit_start: u.hit_start,
                };
            }
            let hits: Vec<AtomicU32> = hits_raw.into_iter().map(AtomicU32::new).collect();
            Shard {
                stems: stems.into_boxed_slice(),
                hits: hits.into_boxed_slice(),
                slots: slots.into_boxed_slice(),
            }
        };

        let shard_workers = workers.min(SHARDS);
        let mut shards_vec: Vec<Option<Shard>> = (0..SHARDS).map(|_| None).collect();
        thread::scope(|scope| {
            let shard_chunk = SHARDS.div_ceil(shard_workers);
            let mut handles = Vec::with_capacity(shard_workers);
            for (w_idx, slice) in shards_vec.chunks_mut(shard_chunk).enumerate() {
                let base = w_idx * shard_chunk;
                let build = &build_shard;
                handles.push(scope.spawn(move || {
                    for (offset, slot) in slice.iter_mut().enumerate() {
                        *slot = Some(build(base + offset));
                    }
                }));
            }
            for h in handles {
                let _ = h.join();
            }
        });
        let mut iter = shards_vec.into_iter();
        let shards: [Shard; SHARDS] =
            std::array::from_fn(|_| iter.next().flatten().unwrap_or_default());

        Self { dirs, shards }
    }

    /// Finds the file for the first of `names` the theme has, drawn at `size`
    /// pixels. Lock-free and zero-syscall for regular icon files.
    pub fn find(&self, names: &[String], size: u32) -> Option<PathBuf> {
        names.iter().find_map(|name| self.find_one(name, size))
    }

    /// Finds an application's icon from its desktop file's `Icon` key: an
    /// absolute path to an existing file is used as it is; otherwise it is
    /// an icon name, looked up like any other (a file extension some desktop
    /// files add is ignored). A relative path is not an icon name and finds
    /// nothing.
    pub fn find_app_icon(&self, icon: &str, size: u32) -> Option<PathBuf> {
        let path = Path::new(icon);
        if path.is_absolute() {
            return path.is_file().then(|| path.to_path_buf());
        }
        if icon.contains('/') {
            return None;
        }
        let name = EXTENSIONS
            .iter()
            .find_map(|extension| icon.strip_suffix(extension))
            .unwrap_or(icon);
        self.find_one(name, size)
    }

    #[inline]
    fn lookup_hits(&self, name: &str) -> Option<&[AtomicU32]> {
        let key = name.as_bytes();
        let Ok(key_len) = u16::try_from(key.len()) else {
            return None;
        };
        let hash = fnv1a(key);
        let shard = &self.shards[(hash >> 60) as usize];
        if shard.slots.is_empty() {
            return None;
        }
        let hash32 = hash as u32;
        let mask = shard.slots.len() - 1;
        let mut idx = (hash32 as usize) & mask;
        loop {
            let slot = shard.slots[idx];
            if slot.hit_len == 0 {
                return None;
            }
            if slot.hash32 == hash32
                && slot.stem_len == key_len
                && &shard.stems[slot.stem_start as usize
                    ..slot.stem_start as usize + usize::from(slot.stem_len)]
                    == key
            {
                let start = slot.hit_start as usize;
                return Some(&shard.hits[start..start + usize::from(slot.hit_len)]);
            }
            idx = (idx + 1) & mask;
        }
    }

    fn hit_path(&self, packed: u32, name: &str) -> PathBuf {
        let dir = &self.dirs[hit_dir(packed) as usize].path;
        let ext = EXTENSIONS[hit_ext(packed)];
        let dir_bytes = dir.as_os_str().as_bytes();
        let mut out = OsString::with_capacity(dir_bytes.len() + 1 + name.len() + ext.len());
        out.push(dir.as_os_str());
        out.push("/");
        out.push(name);
        out.push(ext);
        PathBuf::from(out)
    }

    fn hit_is_valid(cell: &AtomicU32, packed: u32, path: &Path) -> bool {
        match hit_link_state(packed) {
            LINK_REGULAR | LINK_VALID => true,
            LINK_BROKEN => false,
            _ => {
                let valid = path.is_file();
                let next = (packed & !LINK_MASK)
                    | ((if valid { LINK_VALID } else { LINK_BROKEN }) << LINK_SHIFT);
                cell.store(next, Ordering::Relaxed);
                valid
            }
        }
    }

    fn find_one(&self, name: &str, size: u32) -> Option<PathBuf> {
        let hits = self.lookup_hits(name)?;
        let rank = |packed: u32| {
            let dir_id = hit_dir(packed);
            let dir = &self.dirs[dir_id as usize];
            // Same priority as the Icon Theme spec: theme inheritance rank,
            // closest size distance, exact size before scalable, larger size
            // before smaller, theme section order, then svg before png.
            (
                dir.theme,
                dir.distance(size),
                dir.size != size,
                u32::MAX - dir.size,
                dir_id,
                hit_ext(packed),
            )
        };
        // Fast path: when the winning candidate is valid (regular file or
        // verified symlink), avoid allocating/sorting a Vec completely.
        let mut best: Option<(usize, u32, _)> = None;
        for (i, cell) in hits.iter().enumerate() {
            let packed = cell.load(Ordering::Relaxed);
            if hit_link_state(packed) == LINK_BROKEN {
                continue;
            }
            let r = rank(packed);
            if best.is_none_or(|(_, _, cur_rank)| r < cur_rank) {
                best = Some((i, packed, r));
            }
        }
        let (best_idx, best_packed, _) = best?;
        let best_path = self.hit_path(best_packed, name);
        if Self::hit_is_valid(&hits[best_idx], best_packed, &best_path) {
            return Some(best_path);
        }
        // Fallback when the winning candidate was a broken symlink: check
        // remaining candidates in exact priority order.
        let mut ordered: Vec<(usize, u32)> = hits
            .iter()
            .enumerate()
            .filter_map(|(i, cell)| {
                let packed = cell.load(Ordering::Relaxed);
                (hit_link_state(packed) != LINK_BROKEN).then_some((i, packed))
            })
            .collect();
        ordered.sort_by_key(|&(_, packed)| rank(packed));
        ordered.into_iter().find_map(|(i, packed)| {
            let path = self.hit_path(packed, name);
            Self::hit_is_valid(&hits[i], packed, &path).then_some(path)
        })
    }
}

/// Scans one theme directory via `getdents64` (`RawDir`), pushing `.svg`/`.png`
/// stems directly into `arena` and invoking `on_hit`.
fn scan_dir_raw(
    dir_path: &Path,
    dir_id: u32,
    buf: &mut Vec<u8>,
    arena: &mut Vec<u8>,
    mut on_hit: impl FnMut(u64, u32, u16, u32),
) {
    use rustix::fs::{FileType, Mode, OFlags, RawDir, open};
    let Ok(fd) = open(
        dir_path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    ) else {
        return;
    };
    let mut raw = RawDir::new(&fd, buf.spare_capacity_mut());
    while let Some(entry) = raw.next() {
        let Ok(entry) = entry else { continue };
        let bytes = entry.file_name().to_bytes();
        let (stem, ext) = if let Some(stem) = bytes.strip_suffix(b".svg") {
            (stem, 0u8)
        } else if let Some(stem) = bytes.strip_suffix(b".png") {
            (stem, 1u8)
        } else {
            continue;
        };
        let symlink = match entry.file_type() {
            FileType::RegularFile => false,
            FileType::Symlink | FileType::Unknown => true,
            _ => continue,
        };
        if std::str::from_utf8(stem).is_err() {
            continue;
        }
        let (Ok(start), Ok(len)) = (u32::try_from(arena.len()), u16::try_from(stem.len())) else {
            continue;
        };
        arena.extend_from_slice(stem);
        on_hit(fnv1a(stem), start, len, pack_hit(dir_id, ext, symlink));
    }
}

/// Reads an `index.theme`: the inherited themes and, for each scale-1 icon
/// directory, its path, nominal size and sizing rule.
fn parse_index(index: &str) -> (Vec<String>, Vec<(String, u32, Sizing)>) {
    #[derive(Default)]
    struct Section<'a> {
        name: &'a str,
        size: Option<u32>,
        scale: Option<u32>,
        kind: Option<&'a str>,
        min_size: Option<u32>,
        max_size: Option<u32>,
        threshold: Option<u32>,
    }

    let mut inherits = Vec::new();
    let mut listed: HashSet<&str> = HashSet::new();
    let mut sections: Vec<Section<'_>> = Vec::new();
    let mut in_header = false;

    for line in index.lines().map(str::trim) {
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            in_header = name == "Icon Theme";
            if !in_header {
                sections.push(Section {
                    name,
                    ..Section::default()
                });
            }
        } else if let Some((raw_key, raw_value)) = line.split_once('=') {
            let key = raw_key.trim();
            let value = raw_value.trim();
            if in_header {
                match key {
                    "Inherits" => {
                        inherits = value
                            .split(',')
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .collect();
                    }
                    "Directories" => {
                        listed = value
                            .split(',')
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .collect();
                    }
                    _ => {}
                }
            } else if let Some(sec) = sections.last_mut() {
                match key {
                    "Size" => sec.size = value.parse::<u32>().ok(),
                    "Scale" => sec.scale = value.parse::<u32>().ok(),
                    "Type" => sec.kind = Some(value),
                    "MinSize" => sec.min_size = value.parse::<u32>().ok(),
                    "MaxSize" => sec.max_size = value.parse::<u32>().ok(),
                    "Threshold" => sec.threshold = value.parse::<u32>().ok(),
                    _ => {}
                }
            }
        }
    }

    let mut dirs = Vec::with_capacity(sections.len());
    for sec in sections {
        // A directory is a relative path inside the theme; never let it climb out.
        let safe = !sec.name.starts_with('/') && !sec.name.split('/').any(|part| part == "..");
        let (Some(size), true, true) = (sec.size, safe, listed.contains(sec.name)) else {
            continue;
        };
        if sec.scale.unwrap_or(1) != 1 {
            continue;
        }
        let sizing = match sec.kind {
            Some("Fixed") => Sizing::Fixed,
            Some("Scalable") => Sizing::Scalable {
                min: sec.min_size.unwrap_or(size),
                max: sec.max_size.unwrap_or(size),
            },
            _ => Sizing::Threshold(sec.threshold.unwrap_or(2)),
        };
        dirs.push((sec.name.to_owned(), size, sizing));
    }
    (inherits, dirs)
}

/// The icon theme chosen in the KDE settings under `config_home`, if any.
pub fn system_theme_name(config_home: &Path) -> Option<String> {
    let config = fs::read_to_string(config_home.join("kdeglobals")).ok()?;
    let mut in_icons = false;
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') {
            in_icons = line == "[Icons]";
        } else if in_icons && let Some(theme) = line.strip_prefix("Theme=") {
            return Some(theme.trim().to_owned()).filter(|theme| !theme.is_empty());
        }
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Writes a theme with the given `index.theme` body and icon files.
    fn theme(root: &Path, name: &str, index: &str, files: &[&str]) {
        let dir = root.join("icons").join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("index.theme"), index).unwrap();
        for file in files {
            let path = dir.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"").unwrap();
        }
    }

    const BASE: &str = "[Icon Theme]\nName=Base\nDirectories=mime/16,mime/32,mime/scalable,mime/16@2x\n\
        [mime/16]\nSize=16\nType=Fixed\n\
        [mime/32]\nSize=32\nType=Fixed\n\
        [mime/scalable]\nSize=64\nType=Scalable\nMinSize=48\nMaxSize=256\n\
        [mime/16@2x]\nSize=16\nScale=2\nType=Fixed\n";

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    fn relative(root: &Path, found: Option<PathBuf>) -> Option<String> {
        found.map(|path| {
            path.strip_prefix(root.join("icons"))
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
    }

    #[test]
    fn prefers_the_directory_whose_size_fits() {
        let root = tempfile::tempdir().unwrap();
        theme(
            root.path(),
            "base",
            BASE,
            &[
                "mime/16/text.svg",
                "mime/32/text.svg",
                "mime/scalable/text.svg",
            ],
        );
        let icons = IconTheme::load("base", &[root.path().to_path_buf()]);

        let find = |size| relative(root.path(), icons.find(&names(&["text"]), size));
        assert_eq!(find(16).as_deref(), Some("base/mime/16/text.svg"));
        assert_eq!(find(32).as_deref(), Some("base/mime/32/text.svg"));
        assert_eq!(find(128).as_deref(), Some("base/mime/scalable/text.svg"));
    }

    #[test]
    fn an_application_icon_is_a_theme_name_or_an_absolute_path() {
        let root = tempfile::tempdir().unwrap();
        theme(
            root.path(),
            "base",
            BASE,
            &["mime/16/org.example.viewer.svg"],
        );
        let own = root.path().join("icons").join("own-icon.png");
        fs::write(&own, b"png").unwrap();
        let icons = IconTheme::load("base", &[root.path().to_path_buf()]);

        let find = |icon: &str| relative(root.path(), icons.find_app_icon(icon, 16));
        let themed = Some("base/mime/16/org.example.viewer.svg");
        assert_eq!(find("org.example.viewer").as_deref(), themed);
        assert_eq!(find("org.example.viewer.png").as_deref(), themed);
        assert_eq!(find(own.to_str().unwrap()).as_deref(), Some("own-icon.png"));
        assert_eq!(find("/no/such/icon.png"), None);
        assert_eq!(find("base/mime/16/org.example.viewer.svg"), None);
    }

    #[test]
    fn an_icon_drawn_for_the_size_beats_a_scalable_one_that_also_fits() {
        let root = tempfile::tempdir().unwrap();
        let index = "[Icon Theme]\nDirectories=apps/16,apps/scalable\n\
            [apps/16]\nSize=16\nType=Fixed\n\
            [apps/scalable]\nSize=128\nType=Scalable\nMinSize=1\nMaxSize=256\n";
        theme(
            root.path(),
            "base",
            index,
            &["apps/16/app.png", "apps/scalable/app.svg"],
        );
        let icons = IconTheme::load("base", &[root.path().to_path_buf()]);

        let find = |size| relative(root.path(), icons.find(&names(&["app"]), size));
        assert_eq!(find(16).as_deref(), Some("base/apps/16/app.png"));
        assert_eq!(find(48).as_deref(), Some("base/apps/scalable/app.svg"));
    }

    #[test]
    fn takes_the_closest_size_when_none_fits() {
        let root = tempfile::tempdir().unwrap();
        theme(
            root.path(),
            "base",
            BASE,
            &["mime/16/text.svg", "mime/32/text.png"],
        );
        let icons = IconTheme::load("base", &[root.path().to_path_buf()]);

        let find = |size| relative(root.path(), icons.find(&names(&["text"]), size));
        assert_eq!(find(22).as_deref(), Some("base/mime/16/text.svg"));
        assert_eq!(find(28).as_deref(), Some("base/mime/32/text.png"));
    }

    #[test]
    fn ignores_directories_for_other_scales() {
        let root = tempfile::tempdir().unwrap();
        theme(root.path(), "base", BASE, &["mime/16@2x/only-hidpi.svg"]);
        let icons = IconTheme::load("base", &[root.path().to_path_buf()]);
        assert_eq!(icons.find(&names(&["only-hidpi"]), 16), None);
    }

    #[test]
    fn falls_back_through_inherited_themes_then_hicolor() {
        let root = tempfile::tempdir().unwrap();
        let child =
            "[Icon Theme]\nInherits=base\nDirectories=mime/16\n[mime/16]\nSize=16\nType=Fixed\n";
        theme(root.path(), "child", child, &["mime/16/own.svg"]);
        theme(
            root.path(),
            "base",
            BASE,
            &["mime/16/parent.svg", "mime/16/own.svg"],
        );
        theme(root.path(), "hicolor", BASE, &["mime/16/last-resort.png"]);
        let icons = IconTheme::load("child", &[root.path().to_path_buf()]);

        let find = |name| relative(root.path(), icons.find(&names(&[name]), 16));
        assert_eq!(find("own").as_deref(), Some("child/mime/16/own.svg"));
        assert_eq!(find("parent").as_deref(), Some("base/mime/16/parent.svg"));
        assert_eq!(
            find("last-resort").as_deref(),
            Some("hicolor/mime/16/last-resort.png")
        );
        assert_eq!(find("nowhere"), None);
    }

    #[test]
    fn tries_names_in_order_across_the_whole_chain() {
        let root = tempfile::tempdir().unwrap();
        let child =
            "[Icon Theme]\nInherits=base\nDirectories=mime/16\n[mime/16]\nSize=16\nType=Fixed\n";
        theme(root.path(), "child", child, &["mime/16/generic.svg"]);
        theme(root.path(), "base", BASE, &["mime/16/specific.svg"]);
        let icons = IconTheme::load("child", &[root.path().to_path_buf()]);

        // The specific icon in a parent beats the generic one in the theme itself.
        let found = icons.find(&names(&["missing", "specific", "generic"]), 16);
        assert_eq!(
            relative(root.path(), found).as_deref(),
            Some("base/mime/16/specific.svg")
        );
    }

    #[test]
    fn survives_inheritance_cycles_and_unknown_or_unsafe_theme_names() {
        let root = tempfile::tempdir().unwrap();
        let looped = |parent: &str| {
            format!(
                "[Icon Theme]\nInherits={parent}\nDirectories=mime/16\n[mime/16]\nSize=16\nType=Fixed\n"
            )
        };
        theme(root.path(), "a", &looped("b"), &["mime/16/in-a.svg"]);
        theme(
            root.path(),
            "b",
            &looped("a,../a,missing"),
            &["mime/16/in-b.svg"],
        );
        let dirs = [root.path().to_path_buf()];

        let icons = IconTheme::load("a", &dirs);
        assert!(icons.find(&names(&["in-b"]), 16).is_some());
        assert_eq!(
            IconTheme::load("no-such-theme", &dirs).find(&names(&["in-a"]), 16),
            None
        );
        assert_eq!(
            IconTheme::load("../icons/a", &dirs).find(&names(&["in-a"]), 16),
            None
        );
    }

    #[test]
    fn a_directory_section_cannot_point_outside_the_theme() {
        let root = tempfile::tempdir().unwrap();
        let index = "[Icon Theme]\nDirectories=../other/16\n[../other/16]\nSize=16\nType=Fixed\n";
        theme(root.path(), "sneaky", index, &[]);
        theme(root.path(), "other", "", &["16/secret.svg"]);
        let icons = IconTheme::load("sneaky", &[root.path().to_path_buf()]);
        assert_eq!(icons.find(&names(&["secret"]), 16), None);
    }

    #[test]
    fn reads_the_theme_name_from_the_kde_settings() {
        let config = tempfile::tempdir().unwrap();
        assert_eq!(system_theme_name(config.path()), None);
        fs::write(
            config.path().join("kdeglobals"),
            "[General]\nTheme=not-this\n\n[Icons]\nTheme=breeze-dark\n\n[KDE]\nTheme=nor-this\n",
        )
        .unwrap();
        assert_eq!(
            system_theme_name(config.path()).as_deref(),
            Some("breeze-dark")
        );
    }

    #[test]
    fn broken_symlink_is_skipped_in_favor_of_valid_fallback() {
        let root = tempfile::tempdir().unwrap();
        theme(root.path(), "base", BASE, &["mime/32/doc.svg"]);
        let bad_dir = root.path().join("icons/base/mime/16");
        fs::create_dir_all(&bad_dir).unwrap();
        std::os::unix::fs::symlink("/nonexistent/icon.svg", bad_dir.join("doc.svg")).unwrap();
        let icons = IconTheme::load("base", &[root.path().to_path_buf()]);

        assert_eq!(
            relative(root.path(), icons.find(&names(&["doc"]), 16)).as_deref(),
            Some("base/mime/32/doc.svg")
        );
    }
}
