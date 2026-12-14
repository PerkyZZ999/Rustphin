//! Ordering of entries.

use std::{cmp::Ordering, sync::Arc};

use rayon::prelude::*;

use crate::{EntryStore, FolderCount, FolderTotals, ViewOptions, details::Details};

/// What entries are ordered by. Ties always fall back to the name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortKey {
    /// Natural order of the file name.
    #[default]
    Name,
    /// Size in bytes. A folder's is its counted total; until every total is
    /// in, folders compare as equal and stay in name order, before files.
    Size,
    /// Time of last modification.
    Modified,
    /// File extension, compared without regard to case; entries without one first.
    Type,
    /// When it was made.
    Created,
    /// Last access.
    Accessed,
    /// The permission bits, by their value.
    Permissions,
    /// The owner, by its number: the core has no account names.
    Owner,
    /// The group, by its number.
    Group,
}

impl SortKey {
    /// Whether ordering by this key needs each entry's [`crate::Metadata`].
    pub fn needs_details(self) -> bool {
        !matches!(self, Self::Name | Self::Type)
    }
}

/// Natural, ASCII-case-insensitive comparison of file names.
///
/// Runs of ASCII digits compare by numeric value, so `file2` sorts before
/// `file10`. Ties are broken by raw bytes, which makes the order total.
/// Non-ASCII text currently compares by byte value, not by locale collation.
pub fn natural_cmp(a: &[u8], b: &[u8]) -> Ordering {
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let (run_a, next_i) = digit_run(a, i);
            let (run_b, next_j) = digit_run(b, j);
            match run_a.len().cmp(&run_b.len()).then_with(|| run_a.cmp(run_b)) {
                Ordering::Equal => {}
                other => return other,
            }
            (i, j) = (next_i, next_j);
        } else {
            match a[i].to_ascii_lowercase().cmp(&b[j].to_ascii_lowercase()) {
                Ordering::Equal => {}
                other => return other,
            }
            (i, j) = (i + 1, j + 1);
        }
    }
    (a.len() - i).cmp(&(b.len() - j)).then_with(|| a.cmp(b))
}

/// Returns the digit run starting at `start` without leading zeros, and the index after it.
fn digit_run(bytes: &[u8], start: usize) -> (&[u8], usize) {
    let mut end = start;
    while end < bytes.len() && bytes[end].is_ascii_digit() {
        end += 1;
    }
    let mut first = start;
    while first + 1 < end && bytes[first] == b'0' {
        first += 1;
    }
    (&bytes[first..end], end)
}

/// The extension of a file name: the text after the last dot, unless that dot
/// is the first byte (a hidden file) or the last.
fn extension(name: &[u8]) -> &[u8] {
    match name.iter().rposition(|&byte| byte == b'.') {
        Some(dot) if dot > 0 && dot + 1 < name.len() => &name[dot + 1..],
        _ => b"",
    }
}

fn extension_cmp(a: &[u8], b: &[u8]) -> Ordering {
    let lower = |name| extension(name).iter().map(u8::to_ascii_lowercase);
    lower(a).cmp(lower(b))
}

/// Packs the first 7 ASCII-lowercased bytes of `name`'s extension into the
/// high bytes of a big-endian `u64`, with the low byte set to `1` if the
/// extension is longer than 7 bytes or contains a NUL byte (`0` otherwise).
///
/// Comparing two packed keys is always order-preserving; when two keys are
/// equal and the low byte is `0`, the extensions are guaranteed identical
/// without re-scanning either file name.
#[inline]
fn extension_prefix(name: &[u8]) -> u64 {
    let ext = extension(name);
    let mut bytes = [0u8; 8];
    let n = ext.len().min(7);
    let mut has_nul = false;
    for (dst, &src) in bytes[..n].iter_mut().zip(&ext[..n]) {
        if src == 0 {
            has_nul = true;
        }
        *dst = src.to_ascii_lowercase();
    }
    if ext.len() > 7 || has_nul {
        bytes[7] = 1;
    }
    u64::from_be_bytes(bytes)
}

/// Order-preserving 16-byte natural-sort prefix key alongside its entry id.
///
/// Two 64-bit halves avoid `u128`'s 16-byte alignment padding (24 bytes total
/// instead of 32 bytes) so 500,000 keys fit densely in L3 cache.
#[derive(Clone, Copy)]
pub(crate) struct NameKey {
    hi: u64,
    lo: u64,
    id: u32,
}

/// Packs an order-preserving 16-byte big-endian natural-sort prefix of `name`:
/// - `0x00`: end of string
/// - `0x01..=0x30`: non-digit bytes `0x00..=0x2F` shifted by `+1`
/// - `0x31`: digit-run sentinel, followed by length (`1..=254`, or `0xFF` for
///   runs `>= 255`) and stripped ASCII digits (leading zeros dropped)
/// - `0x3A..=0xFF`: non-digit bytes `0x3A..=0xFF` with ASCII uppercase lowered
///
/// For any `a, b`, `natural_prefix_key(a) < natural_prefix_key(b)` strictly
/// implies `natural_cmp(a, b) == Ordering::Less`. Equal keys fall back to
/// `natural_cmp(a, b)`.
#[inline]
fn natural_prefix_key(name: &[u8]) -> (u64, u64) {
    let mut buf = [0u8; 16];
    let mut out = 0usize;
    let mut i = 0usize;
    while i < name.len() && out < 16 {
        let b = name[i];
        if b.is_ascii_digit() {
            let (run, next_i) = digit_run(name, i);
            buf[out] = 0x31;
            out += 1;
            if out >= 16 {
                break;
            }
            if run.len() >= 255 {
                buf[out] = 0xFF;
                break;
            }
            buf[out] = run.len() as u8;
            out += 1;
            let take = run.len().min(16 - out);
            buf[out..out + take].copy_from_slice(&run[..take]);
            out += take;
            if take < run.len() {
                break;
            }
            i = next_i;
        } else if b < b'0' {
            buf[out] = b + 1;
            out += 1;
            i += 1;
        } else {
            buf[out] = b.to_ascii_lowercase();
            out += 1;
            i += 1;
        }
    }
    let hi = u64::from_be_bytes([
        buf[0], buf[1], buf[2], buf[3], buf[4], buf[5], buf[6], buf[7],
    ]);
    let lo = u64::from_be_bytes([
        buf[8], buf[9], buf[10], buf[11], buf[12], buf[13], buf[14], buf[15],
    ]);
    (hi, lo)
}

#[inline]
fn make_name_key(store: &EntryStore, id: u32) -> NameKey {
    let (hi, lo) = natural_prefix_key(store.name(id));
    NameKey { hi, lo, id }
}

#[inline]
fn cmp_name_key(a: &NameKey, b: &NameKey, store: &EntryStore) -> Ordering {
    a.hi.cmp(&b.hi)
        .then_with(|| a.lo.cmp(&b.lo))
        .then_with(|| natural_cmp(store.name(a.id), store.name(b.id)))
}

/// Safe parallel merge of two sorted `NameKey` slices into `out`.
fn par_merge_name_keys_into(a: &[NameKey], b: &[NameKey], out: &mut [NameKey], store: &EntryStore) {
    if a.len() + b.len() <= 8192 || a.is_empty() || b.is_empty() {
        let (mut i, mut j, mut k) = (0, 0, 0);
        while i < a.len() && j < b.len() {
            if cmp_name_key(&a[i], &b[j], store) != Ordering::Greater {
                out[k] = a[i];
                i += 1;
            } else {
                out[k] = b[j];
                j += 1;
            }
            k += 1;
        }
        if i < a.len() {
            out[k..k + (a.len() - i)].copy_from_slice(&a[i..]);
        } else if j < b.len() {
            out[k..k + (b.len() - j)].copy_from_slice(&b[j..]);
        }
        return;
    }
    if a.len() < b.len() {
        par_merge_name_keys_into(b, a, out, store);
        return;
    }
    let mid_a = a.len() / 2;
    let pivot = a[mid_a];
    let mid_b = b.partition_point(|x| cmp_name_key(x, &pivot, store) == Ordering::Less);
    let mid_out = mid_a + mid_b;
    out[mid_out] = pivot;
    let (left_out, rest_out) = out.split_at_mut(mid_out);
    let right_out = &mut rest_out[1..];
    rayon::join(
        || par_merge_name_keys_into(&a[..mid_a], &b[..mid_b], left_out, store),
        || par_merge_name_keys_into(&a[mid_a + 1..], &b[mid_b..], right_out, store),
    );
}

fn par_merge_name_keys(a: &[NameKey], b: &[NameKey], store: &EntryStore) -> Vec<NameKey> {
    if a.is_empty() {
        return b.to_vec();
    }
    if b.is_empty() {
        return a.to_vec();
    }
    let mut out = vec![
        NameKey {
            hi: 0,
            lo: 0,
            id: 0
        };
        a.len() + b.len()
    ];
    par_merge_name_keys_into(a, b, &mut out, store);
    out
}

/// Incrementally maintains sorted container and non-container `NameKey` lists
/// across streaming directory chunks so doubling partial snapshots and the
/// final listing share work instead of re-sorting from scratch.
#[derive(Default)]
pub(crate) struct IncrementalNameSorter {
    containers: Vec<NameKey>,
    others: Vec<NameKey>,
    has_hidden: bool,
    ingested: usize,
}

impl IncrementalNameSorter {
    /// Extracts, sorts, and merges entries `self.ingested..store.len()` into
    /// the running sorted prefix. Must be invoked inside the CPU thread pool.
    pub(crate) fn ingest(&mut self, store: &EntryStore) {
        let total = store.len();
        if total <= self.ingested {
            return;
        }
        let start = self.ingested as u32;
        let end = total as u32;
        let mut new_containers: Vec<NameKey> = Vec::new();
        let mut new_others: Vec<NameKey> = Vec::new();
        // Extract keys in parallel across the new slice, recording whether any
        // newly ingested entry is hidden.
        let extracted: Vec<(NameKey, bool, bool)> = (start..end)
            .into_par_iter()
            .map(|id| {
                (
                    make_name_key(store, id),
                    store.is_container(id),
                    store.is_hidden(id),
                )
            })
            .collect();
        for (key, is_container, is_hidden) in extracted {
            if is_hidden {
                self.has_hidden = true;
            }
            if is_container {
                new_containers.push(key);
            } else {
                new_others.push(key);
            }
        }
        if new_containers.len() > 1 {
            new_containers.par_sort_unstable_by(|a, b| cmp_name_key(a, b, store));
        }
        if new_others.len() > 1 {
            new_others.par_sort_unstable_by(|a, b| cmp_name_key(a, b, store));
        }
        self.containers = par_merge_name_keys(&self.containers, &new_containers, store);
        self.others = par_merge_name_keys(&self.others, &new_others, store);
        self.ingested = total;
    }

    /// Produces the current display order for a name-sorted partial snapshot.
    pub(crate) fn name_order(&self, store: &EntryStore, options: ViewOptions) -> Arc<[u32]> {
        let filter_slice = |src: &[NameKey], desc: bool| -> Vec<u32> {
            let need_filter = !options.show_hidden && self.has_hidden;
            if desc {
                if need_filter {
                    src.iter()
                        .rev()
                        .filter(|k| !store.is_hidden(k.id))
                        .map(|k| k.id)
                        .collect()
                } else {
                    src.iter().rev().map(|k| k.id).collect()
                }
            } else if need_filter {
                src.iter()
                    .filter(|k| !store.is_hidden(k.id))
                    .map(|k| k.id)
                    .collect()
            } else {
                src.iter().map(|k| k.id).collect()
            }
        };
        if options.folders_first {
            let mut out = filter_slice(&self.containers, options.descending);
            let mut others = filter_slice(&self.others, options.descending);
            if out.is_empty() {
                return others.into();
            }
            out.append(&mut others);
            return out.into();
        }
        let merged = par_merge_name_keys(&self.containers, &self.others, store);
        filter_slice(&merged, options.descending).into()
    }

    /// Freezes the accumulated natural-name sort into a reusable [`NameIndex`].
    pub(crate) fn into_index(self) -> NameIndex {
        let containers_asc: Vec<u32> = self.containers.into_par_iter().map(|k| k.id).collect();
        let others_asc: Vec<u32> = self.others.into_par_iter().map(|k| k.id).collect();
        NameIndex {
            containers_asc: containers_asc.into(),
            others_asc: others_asc.into(),
            has_hidden: self.has_hidden,
        }
    }
}

/// Cached canonical natural-name sort order of a complete listing.
///
/// Storing all container and non-container entry ids in ascending `natural_cmp`
/// order lets `load_details` skip a redundant 500k re-sort, lets descending
/// name sorts finish by reversing in O(N), and lets every other sort key break
/// ties by integer rank without ever calling `natural_cmp` or touching entry
/// name strings.
#[derive(Debug, Clone)]
pub(crate) struct NameIndex {
    containers_asc: Arc<[u32]>,
    others_asc: Arc<[u32]>,
    has_hidden: bool,
}

impl NameIndex {
    /// Builds a [`NameIndex`] for `store`. Call inside the CPU thread pool.
    pub(crate) fn build(store: &EntryStore) -> Self {
        let mut sorter = IncrementalNameSorter::default();
        sorter.ingest(store);
        sorter.into_index()
    }

    /// Produces a visible slice in ascending natural name order from `base`.
    fn filter_hidden(
        base: &Arc<[u32]>,
        store: &EntryStore,
        show_hidden: bool,
        has_hidden: bool,
    ) -> Arc<[u32]> {
        if show_hidden || !has_hidden || base.is_empty() {
            return Arc::clone(base);
        }
        base.par_iter()
            .copied()
            .filter(|&id| !store.is_hidden(id))
            .collect::<Vec<u32>>()
            .into()
    }

    /// Merges two ascending natural-name id slices into one ascending slice.
    fn merge_ids_asc(a: &[u32], b: &[u32], store: &EntryStore) -> Vec<u32> {
        if a.is_empty() {
            return b.to_vec();
        }
        if b.is_empty() {
            return a.to_vec();
        }
        let mut out = Vec::with_capacity(a.len() + b.len());
        let (mut i, mut j) = (0, 0);
        while i < a.len() && j < b.len() {
            if natural_cmp(store.name(a[i]), store.name(b[j])) != Ordering::Greater {
                out.push(a[i]);
                i += 1;
            } else {
                out.push(b[j]);
                j += 1;
            }
        }
        out.extend_from_slice(&a[i..]);
        out.extend_from_slice(&b[j..]);
        out
    }

    /// Returns display order for `options`, reusing the cached natural-name rank.
    pub(crate) fn build_order(
        &self,
        store: &EntryStore,
        details: Option<&Details>,
        totals: Option<&FolderTotals>,
        options: ViewOptions,
    ) -> Arc<[u32]> {
        if options.folders_first {
            let containers = Self::filter_hidden(
                &self.containers_asc,
                store,
                options.show_hidden,
                self.has_hidden,
            );
            let others = Self::filter_hidden(
                &self.others_asc,
                store,
                options.show_hidden,
                self.has_hidden,
            );
            let sorted_containers =
                sort_indexed_slice(&containers, store, details, totals, options, true);
            let sorted_others = sort_indexed_slice(&others, store, details, totals, options, false);
            if sorted_containers.is_empty() {
                return sorted_others;
            }
            if sorted_others.is_empty() {
                return sorted_containers;
            }
            let mut combined = Vec::with_capacity(sorted_containers.len() + sorted_others.len());
            combined.extend_from_slice(&sorted_containers);
            combined.extend_from_slice(&sorted_others);
            return combined.into();
        }

        let merged: Arc<[u32]> = if self.containers_asc.is_empty() {
            Self::filter_hidden(
                &self.others_asc,
                store,
                options.show_hidden,
                self.has_hidden,
            )
        } else if self.others_asc.is_empty() {
            Self::filter_hidden(
                &self.containers_asc,
                store,
                options.show_hidden,
                self.has_hidden,
            )
        } else {
            let c = Self::filter_hidden(
                &self.containers_asc,
                store,
                options.show_hidden,
                self.has_hidden,
            );
            let o = Self::filter_hidden(
                &self.others_asc,
                store,
                options.show_hidden,
                self.has_hidden,
            );
            Self::merge_ids_asc(&c, &o, store).into()
        };
        sort_indexed_slice(&merged, store, details, totals, options, false)
    }
}

/// Reverses `asc` when `descending` is true, otherwise clones its `Arc` in O(1).
fn oriented(asc: &Arc<[u32]>, descending: bool) -> Arc<[u32]> {
    if !descending || asc.len() <= 1 {
        return Arc::clone(asc);
    }
    let mut out = vec![0u32; asc.len()];
    let last = asc.len() - 1;
    out.par_iter_mut().enumerate().for_each(|(i, dst)| {
        *dst = asc[last - i];
    });
    out.into()
}

/// Sorts an `asc` slice (already in ascending natural-name order) by `options`.
///
/// Because `asc[pos]` is monotonically ordered by `natural_cmp`, sorting pairs
/// `(key, pos)` breaks ties identically to `natural_cmp` with zero string
/// comparisons.
fn sort_indexed_slice(
    asc: &Arc<[u32]>,
    store: &EntryStore,
    details: Option<&Details>,
    totals: Option<&FolderTotals>,
    options: ViewOptions,
    all_containers: bool,
) -> Arc<[u32]> {
    if asc.len() <= 1 {
        return Arc::clone(asc);
    }
    let desc = options.descending;
    match options.sort {
        SortKey::Name => oriented(asc, desc),
        SortKey::Type => {
            let keyed: Vec<(u64, u32)> = asc
                .par_iter()
                .enumerate()
                .map(|(pos, &id)| (extension_prefix(store.name(id)), pos as u32))
                .collect();
            let all_same_short = keyed.first().is_some_and(|&(first, _)| {
                (first & 0xFF) == 0 && keyed.par_iter().all(|&(k, _)| k == first)
            });
            if all_same_short {
                return oriented(asc, desc);
            }
            let mut keyed = keyed;
            let cmp = |&(ka, pa): &(u64, u32), &(kb, pb): &(u64, u32)| {
                ka.cmp(&kb)
                    .then_with(|| {
                        if (ka & 0xFF) == 0 {
                            Ordering::Equal
                        } else {
                            extension_cmp(
                                store.name(asc[pa as usize]),
                                store.name(asc[pb as usize]),
                            )
                        }
                    })
                    .then_with(|| pa.cmp(&pb))
            };
            if desc {
                keyed.par_sort_unstable_by(|a, b| cmp(b, a));
            } else {
                keyed.par_sort_unstable_by(cmp);
            }
            let out: Vec<u32> = keyed
                .into_par_iter()
                .map(|(_, pos)| asc[pos as usize])
                .collect();
            out.into()
        }
        SortKey::Size => {
            if details.is_none() && totals.is_none() {
                return oriented(asc, desc);
            }
            if all_containers && totals.is_none() {
                // Every container's size key is `None`, so all compare equal.
                return oriented(asc, desc);
            }
            if !all_containers
                && options.folders_first
                && let Some(d) = details
                && d.is_complete_all_present()
            {
                return sort_by_primitive_key(asc, desc, |id| d.get_complete(id).size);
            }
            sort_by_primitive_key(asc, desc, |id| {
                if !store.is_container(id) {
                    return details.and_then(|d| d.get(id)).map(|m| m.size);
                }
                match totals.and_then(|t| t.get(id)) {
                    Some(FolderCount::Counted(total)) => Some(total.bytes),
                    _ => None,
                }
            })
        }
        SortKey::Modified
        | SortKey::Created
        | SortKey::Accessed
        | SortKey::Permissions
        | SortKey::Owner
        | SortKey::Group => {
            let Some(d) = details else {
                return oriented(asc, desc);
            };
            if d.is_complete_all_present() {
                match options.sort {
                    SortKey::Modified => {
                        sort_by_primitive_key(asc, desc, |id| d.get_complete(id).modified)
                    }
                    SortKey::Created => {
                        sort_by_primitive_key(asc, desc, |id| d.get_complete(id).created)
                    }
                    SortKey::Accessed => {
                        sort_by_primitive_key(asc, desc, |id| d.get_complete(id).accessed)
                    }
                    SortKey::Permissions => {
                        sort_by_primitive_key(asc, desc, |id| d.get_complete(id).mode)
                    }
                    SortKey::Owner => sort_by_primitive_key(asc, desc, |id| d.get_complete(id).uid),
                    SortKey::Group => sort_by_primitive_key(asc, desc, |id| d.get_complete(id).gid),
                    _ => unreachable!(),
                }
            } else {
                match options.sort {
                    SortKey::Modified => {
                        sort_by_primitive_key(asc, desc, |id| d.get(id).map(|m| m.modified))
                    }
                    SortKey::Created => {
                        sort_by_primitive_key(asc, desc, |id| d.get(id).map(|m| m.created))
                    }
                    SortKey::Accessed => {
                        sort_by_primitive_key(asc, desc, |id| d.get(id).map(|m| m.accessed))
                    }
                    SortKey::Permissions => {
                        sort_by_primitive_key(asc, desc, |id| d.get(id).map(|m| m.mode))
                    }
                    SortKey::Owner => {
                        sort_by_primitive_key(asc, desc, |id| d.get(id).map(|m| m.uid))
                    }
                    SortKey::Group => {
                        sort_by_primitive_key(asc, desc, |id| d.get(id).map(|m| m.gid))
                    }
                    _ => unreachable!(),
                }
            }
        }
    }
}

/// Extracts `(key, pos)` in parallel from `asc` (already in ascending natural
/// name order). Short-circuits in O(N) when all keys are identical, otherwise
/// sorts compact `(K, u32)` tuples without any string comparisons.
fn sort_by_primitive_key<K: Ord + Copy + Send + Sync>(
    asc: &Arc<[u32]>,
    descending: bool,
    extract: impl Fn(u32) -> K + Sync,
) -> Arc<[u32]> {
    let first_key = extract(asc[0]);
    let all_equal = asc.par_iter().all(|&id| extract(id) == first_key);
    if all_equal {
        return oriented(asc, descending);
    }
    let mut keyed: Vec<(K, u32)> = asc
        .par_iter()
        .enumerate()
        .map(|(pos, &id)| (extract(id), pos as u32))
        .collect();
    if descending {
        keyed.par_sort_unstable_by(|a, b| b.cmp(a));
    } else {
        keyed.par_sort_unstable();
    }
    let out: Vec<u32> = keyed
        .into_par_iter()
        .map(|(_, pos)| asc[pos as usize])
        .collect();
    out.into()
}

/// Builds the display order of `store` under `options`: the indices of visible
/// entries, sorted by the chosen key.
///
/// Containers come first when requested, in either direction. A key that needs
/// `details` falls back to the name for entries whose details are missing, and
/// for every entry when `details` is `None`. A folder's size is its total in
/// `totals`, never the bytes its own listing takes.
pub(crate) fn build_order(
    store: &EntryStore,
    details: Option<&Details>,
    totals: Option<&FolderTotals>,
    options: ViewOptions,
) -> Vec<u32> {
    if options.folders_first {
        let mut containers = Vec::new();
        let mut others = Vec::new();
        for i in 0..store.len() as u32 {
            if !options.show_hidden && store.is_hidden(i) {
                continue;
            }
            if store.is_container(i) {
                containers.push(i);
            } else {
                others.push(i);
            }
        }
        sort_slice(&mut containers, store, details, totals, options);
        sort_slice(&mut others, store, details, totals, options);
        if containers.is_empty() {
            return others;
        }
        containers.reserve_exact(others.len());
        containers.extend_from_slice(&others);
        return containers;
    }

    let mut order: Vec<u32> = (0..store.len() as u32)
        .into_par_iter()
        .filter(|&i| options.show_hidden || !store.is_hidden(i))
        .collect();
    sort_slice(&mut order, store, details, totals, options);
    order
}

/// Sorts a homogeneous slice of entry indices using hoisted sort-key dispatch
/// and cache-hot Schwartzian key extraction for detail/extension sorts.
fn sort_slice(
    indices: &mut [u32],
    store: &EntryStore,
    details: Option<&Details>,
    totals: Option<&FolderTotals>,
    options: ViewOptions,
) {
    if indices.len() <= 1 {
        return;
    }
    let desc = options.descending;
    match options.sort {
        SortKey::Name => sort_by_name(indices, store, desc),
        SortKey::Type => {
            let mut keyed: Vec<(u64, u32)> = indices
                .par_iter()
                .map(|&i| (extension_prefix(store.name(i)), i))
                .collect();
            let cmp = |&(ka, a): &(u64, u32), &(kb, b): &(u64, u32)| {
                ka.cmp(&kb)
                    .then_with(|| {
                        if (ka & 0xFF) == 0 {
                            Ordering::Equal
                        } else {
                            extension_cmp(store.name(a), store.name(b))
                        }
                    })
                    .then_with(|| natural_cmp(store.name(a), store.name(b)))
            };
            if desc {
                keyed.par_sort_unstable_by(|a, b| cmp(b, a));
            } else {
                keyed.par_sort_unstable_by(cmp);
            }
            for (dst, (_, id)) in indices.iter_mut().zip(keyed) {
                *dst = id;
            }
        }
        SortKey::Size => {
            if details.is_none() && totals.is_none() {
                sort_by_name(indices, store, desc);
                return;
            }
            sort_by_key(indices, store, desc, |i| {
                if !store.is_container(i) {
                    return details.and_then(|d| d.get(i)).map(|m| m.size);
                }
                match totals.and_then(|t| t.get(i)) {
                    Some(FolderCount::Counted(total)) => Some(total.bytes),
                    _ => None,
                }
            });
        }
        SortKey::Modified
        | SortKey::Created
        | SortKey::Accessed
        | SortKey::Permissions
        | SortKey::Owner
        | SortKey::Group
            if details.is_none() =>
        {
            sort_by_name(indices, store, desc);
        }
        SortKey::Modified => sort_by_key(indices, store, desc, |i| {
            details.and_then(|d| d.get(i)).map(|m| m.modified)
        }),
        SortKey::Created => sort_by_key(indices, store, desc, |i| {
            details.and_then(|d| d.get(i)).map(|m| m.created)
        }),
        SortKey::Accessed => sort_by_key(indices, store, desc, |i| {
            details.and_then(|d| d.get(i)).map(|m| m.accessed)
        }),
        SortKey::Permissions => sort_by_key(indices, store, desc, |i| {
            details.and_then(|d| d.get(i)).map(|m| m.mode)
        }),
        SortKey::Owner => sort_by_key(indices, store, desc, |i| {
            details.and_then(|d| d.get(i)).map(|m| m.uid)
        }),
        SortKey::Group => sort_by_key(indices, store, desc, |i| {
            details.and_then(|d| d.get(i)).map(|m| m.gid)
        }),
    }
}

fn sort_by_name(indices: &mut [u32], store: &EntryStore, descending: bool) {
    let mut keyed: Vec<NameKey> = indices
        .par_iter()
        .map(|&id| make_name_key(store, id))
        .collect();
    if descending {
        keyed.par_sort_unstable_by(|a, b| cmp_name_key(b, a, store));
    } else {
        keyed.par_sort_unstable_by(|a, b| cmp_name_key(a, b, store));
    }
    for (dst, key) in indices.iter_mut().zip(keyed) {
        *dst = key.id;
    }
}

/// Schwartzian sort: extracts a contiguous cache-friendly `(key, id)` array in
/// parallel, sorts by key (breaking ties with `natural_cmp`), and writes the
/// sorted ids back into `indices`.
fn sort_by_key<K: Ord + Send + Sync>(
    indices: &mut [u32],
    store: &EntryStore,
    descending: bool,
    extract: impl Fn(u32) -> K + Sync,
) {
    let mut keyed: Vec<(K, u32)> = indices.par_iter().map(|&i| (extract(i), i)).collect();
    if descending {
        keyed.par_sort_unstable_by(|(ka, a), (kb, b)| {
            kb.cmp(ka)
                .then_with(|| natural_cmp(store.name(*b), store.name(*a)))
        });
    } else {
        keyed.par_sort_unstable_by(|(ka, a), (kb, b)| {
            ka.cmp(kb)
                .then_with(|| natural_cmp(store.name(*a), store.name(*b)))
        });
    }
    for (dst, (_, id)) in indices.iter_mut().zip(keyed) {
        *dst = id;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Chunk, EntryKind, Metadata};

    fn sorted(mut names: Vec<&str>) -> Vec<&str> {
        names.sort_by(|a, b| natural_cmp(a.as_bytes(), b.as_bytes()));
        names
    }

    #[test]
    fn numbers_compare_by_value() {
        assert_eq!(
            sorted(vec!["file10", "file2", "File1", "file02", "file", "file2a"]),
            ["file", "File1", "file02", "file2", "file2a", "file10"]
        );
    }

    #[test]
    fn order_is_total_and_case_insensitive() {
        assert_eq!(sorted(vec!["b", "A", "a", "B"]), ["A", "a", "B", "b"]);
        assert_eq!(natural_cmp(b"a1", b"a01"), Ordering::Greater);
        assert_eq!(natural_cmp(b"same", b"same"), Ordering::Equal);
        assert_eq!(natural_cmp(b"", b"a"), Ordering::Less);
        assert_eq!(
            natural_cmp(b"99999999999999999999999", b"100000000000000000000000"),
            Ordering::Less
        );
    }

    #[test]
    fn extension_ignores_hidden_prefix_and_trailing_dot() {
        assert_eq!(extension(b"photo.JPG"), b"JPG");
        assert_eq!(extension(b"archive.tar.gz"), b"gz");
        assert_eq!(extension(b".bashrc"), b"");
        assert_eq!(extension(b"README"), b"");
        assert_eq!(extension(b"odd."), b"");
    }

    /// Five entries: two folders and three files, with sizes and times chosen
    /// so that every key gives a different order. The folders' own sizes run
    /// against their name order, so ordering folders by size would show.
    fn sample() -> (EntryStore, Details) {
        let mut chunk = Chunk::default();
        let mut details = Vec::new();
        for (name, kind, size, modified) in [
            ("zeta.txt", EntryKind::File, 10, 100),
            (".config", EntryKind::Directory, 9000, 400),
            ("alpha", EntryKind::Directory, 100, 300),
            ("Beta.md", EntryKind::File, 30, 500),
            ("gamma.TXT", EntryKind::File, 20, 200),
        ] {
            chunk.push(name.as_bytes(), kind, kind == EntryKind::Directory);
            details.push(Some(Metadata {
                size,
                modified,
                ..Metadata::default()
            }));
        }
        let mut store = EntryStore::default();
        store.push_chunk(chunk);
        (store, Details::new(details))
    }

    fn names(store: &EntryStore, details: Option<&Details>, options: ViewOptions) -> Vec<String> {
        build_order(store, details, None, options)
            .into_iter()
            .map(|i| String::from_utf8_lossy(store.name(i)).into_owned())
            .collect()
    }

    #[test]
    fn folders_first_and_hidden_filter() {
        let (store, _) = sample();
        assert_eq!(
            names(&store, None, ViewOptions::default()),
            ["alpha", "Beta.md", "gamma.TXT", "zeta.txt"]
        );
        let all = ViewOptions {
            show_hidden: true,
            folders_first: false,
            ..ViewOptions::default()
        };
        assert_eq!(
            names(&store, None, all),
            [".config", "alpha", "Beta.md", "gamma.TXT", "zeta.txt"]
        );
    }

    #[test]
    fn sorts_files_by_size_and_keeps_folders_in_name_order() {
        let (store, details) = sample();
        let by_size = ViewOptions {
            sort: SortKey::Size,
            show_hidden: true,
            ..ViewOptions::default()
        };
        assert_eq!(
            names(&store, Some(&details), by_size),
            [".config", "alpha", "zeta.txt", "gamma.TXT", "Beta.md"]
        );
    }

    #[test]
    fn descending_reverses_entries_but_folders_stay_first() {
        let (store, details) = sample();
        let options = ViewOptions {
            sort: SortKey::Size,
            descending: true,
            show_hidden: true,
            ..ViewOptions::default()
        };
        assert_eq!(
            names(&store, Some(&details), options),
            ["alpha", ".config", "Beta.md", "gamma.TXT", "zeta.txt"]
        );
    }

    #[test]
    fn sorts_by_modification_time() {
        let (store, details) = sample();
        let options = ViewOptions {
            sort: SortKey::Modified,
            folders_first: false,
            show_hidden: true,
            ..ViewOptions::default()
        };
        assert_eq!(
            names(&store, Some(&details), options),
            ["zeta.txt", "gamma.TXT", "alpha", ".config", "Beta.md"]
        );
    }

    #[test]
    fn sorts_by_extension_without_regard_to_case() {
        let mut chunk = Chunk::default();
        for name in ["apple.zip", "Beta.md", "gamma.TXT", "notes", "delta.txt"] {
            chunk.push(name.as_bytes(), EntryKind::File, false);
        }
        let mut store = EntryStore::default();
        store.push_chunk(chunk);
        let options = ViewOptions {
            sort: SortKey::Type,
            ..ViewOptions::default()
        };
        assert_eq!(
            names(&store, None, options),
            ["notes", "Beta.md", "delta.txt", "gamma.TXT", "apple.zip"]
        );
    }

    #[test]
    fn a_key_without_its_details_falls_back_to_the_name() {
        let (store, _) = sample();
        let options = ViewOptions {
            sort: SortKey::Size,
            descending: true,
            ..ViewOptions::default()
        };
        assert_eq!(
            names(&store, None, options),
            ["alpha", "zeta.txt", "gamma.TXT", "Beta.md"]
        );
    }

    #[test]
    fn entries_with_unreadable_details_sort_before_the_rest() {
        let (store, _) = sample();
        // zeta.txt's details could not be read; it comes first although
        // it is last by name.
        let details = Details::new(vec![
            None,
            None,
            None,
            Some(Metadata {
                size: 30,
                ..Metadata::default()
            }),
            Some(Metadata {
                size: 20,
                ..Metadata::default()
            }),
        ]);
        let options = ViewOptions {
            sort: SortKey::Size,
            ..ViewOptions::default()
        };
        assert_eq!(
            names(&store, Some(&details), options),
            ["alpha", "zeta.txt", "gamma.TXT", "Beta.md"]
        );
    }

    #[test]
    fn each_added_key_orders_by_its_own_fact() {
        let mut chunk = crate::Chunk::default();
        let mut details = Vec::new();
        // Each key's smallest is a different file.
        for (name, created, accessed, mode, uid, gid) in [
            ("a", 1, 2, 0o644, 1000, 12),
            ("b", 2, 1, 0o755, 998, 11),
            ("c", 3, 3, 0o600, 999, 13),
            ("d", 4, 4, 0o700, 0, 14),
        ] {
            chunk.push(name.as_bytes(), EntryKind::File, false);
            details.push(Some(Metadata {
                created,
                accessed,
                mode,
                uid,
                gid,
                ..Metadata::default()
            }));
        }
        let mut store = EntryStore::default();
        store.push_chunk(chunk);
        let details = Details::new(details);
        for (sort, expected) in [
            (SortKey::Created, ["a", "b", "c", "d"]),
            (SortKey::Accessed, ["b", "a", "c", "d"]),
            (SortKey::Permissions, ["c", "a", "d", "b"]),
            (SortKey::Owner, ["d", "b", "c", "a"]),
            (SortKey::Group, ["b", "a", "c", "d"]),
        ] {
            assert!(sort.needs_details(), "{sort:?}");
            let options = ViewOptions {
                sort,
                ..ViewOptions::default()
            };
            assert_eq!(names(&store, Some(&details), options), expected, "{sort:?}");
        }
    }

    #[test]
    fn by_size_a_folder_goes_by_its_total_and_without_one_before_the_files() {
        let mut chunk = crate::Chunk::default();
        for (name, folder) in [("big", true), ("file", false), ("small", true)] {
            let kind = if folder {
                EntryKind::Directory
            } else {
                EntryKind::File
            };
            chunk.push(name.as_bytes(), kind, folder);
        }
        let mut store = EntryStore::default();
        store.push_chunk(chunk);
        // The folders' own listings take more than the file.
        let of = |size| {
            Some(Metadata {
                size,
                ..Metadata::default()
            })
        };
        let details = Details::new(vec![of(8192), of(500), of(4096)]);
        let mut totals = FolderTotals::of(1);
        for (id, bytes) in [(0, 9000), (2, 40)] {
            let total = crate::FolderTotal {
                bytes,
                ..crate::FolderTotal::default()
            };
            totals.set(id, FolderCount::Counted(total));
        }
        let mixed = ViewOptions {
            sort: SortKey::Size,
            folders_first: false,
            ..ViewOptions::default()
        };
        let order = |totals| build_order(&store, Some(&details), totals, mixed);
        assert_eq!(order(None), [0, 2, 1]);
        assert_eq!(order(Some(&totals)), [2, 1, 0]);
        let first = ViewOptions {
            folders_first: true,
            descending: true,
            ..mixed
        };
        assert_eq!(
            build_order(&store, Some(&details), Some(&totals), first),
            [0, 2, 1]
        );
    }

    fn reference_order(
        store: &EntryStore,
        details: Option<&Details>,
        totals: Option<&FolderTotals>,
        options: ViewOptions,
    ) -> Vec<u32> {
        let mut order: Vec<u32> = (0..store.len() as u32)
            .filter(|&i| options.show_hidden || !store.is_hidden(i))
            .collect();
        let meta = |i| details.and_then(|d| d.get(i));
        let size_key = |i| {
            if !store.is_container(i) {
                return meta(i).map(|m| m.size);
            }
            match totals.and_then(|t| t.get(i)) {
                Some(FolderCount::Counted(total)) => Some(total.bytes),
                _ => None,
            }
        };
        order.sort_by(|&a, &b| {
            if options.folders_first {
                match store.is_container(b).cmp(&store.is_container(a)) {
                    Ordering::Equal => {}
                    ord => return ord,
                }
            }
            let primary = match options.sort {
                SortKey::Name => Ordering::Equal,
                SortKey::Type => extension_cmp(store.name(a), store.name(b)),
                SortKey::Size => size_key(a).cmp(&size_key(b)),
                SortKey::Modified => meta(a)
                    .map(|m| m.modified)
                    .cmp(&meta(b).map(|m| m.modified)),
                SortKey::Created => meta(a).map(|m| m.created).cmp(&meta(b).map(|m| m.created)),
                SortKey::Accessed => meta(a)
                    .map(|m| m.accessed)
                    .cmp(&meta(b).map(|m| m.accessed)),
                SortKey::Permissions => meta(a).map(|m| m.mode).cmp(&meta(b).map(|m| m.mode)),
                SortKey::Owner => meta(a).map(|m| m.uid).cmp(&meta(b).map(|m| m.uid)),
                SortKey::Group => meta(a).map(|m| m.gid).cmp(&meta(b).map(|m| m.gid)),
            };
            let ordered = primary.then_with(|| natural_cmp(store.name(a), store.name(b)));
            if options.descending {
                ordered.reverse()
            } else {
                ordered
            }
        });
        order
    }

    proptest::proptest! {
        #[test]
        fn schwartzian_build_order_matches_reference_for_every_sort_key(
            entries in proptest::collection::vec(
                (
                    "[.a-zA-Z0-9]{1,8}(\\.[a-zA-Z0-9]{0,12})?",
                    proptest::bool::ANY,
                    proptest::option::of((0u64..1000, -100i64..100, -100i64..100, -100i64..100, 0u32..0o7777, 0u32..10, 0u32..10)),
                    proptest::option::of(0u64..1000),
                ),
                0..40,
            ),
            has_details in proptest::bool::ANY,
            has_totals in proptest::bool::ANY,
            folders_first in proptest::bool::ANY,
            descending in proptest::bool::ANY,
            show_hidden in proptest::bool::ANY,
        ) {
            let mut chunk = Chunk::default();
            let mut meta_vec = Vec::with_capacity(entries.len());
            let mut totals = FolderTotals::of(1);
            let mut seen_names = std::collections::HashSet::new();
            for (name, is_dir, meta_fields, folder_bytes) in entries {
                // Directory entries on POSIX always have unique names.
                if !seen_names.insert(name.clone()) {
                    continue;
                }
                let idx = meta_vec.len() as u32;
                let kind = if is_dir { EntryKind::Directory } else { EntryKind::File };
                chunk.push(name.as_bytes(), kind, is_dir);
                meta_vec.push(meta_fields.map(|(size, modified, created, accessed, mode, uid, gid)| Metadata {
                    size,
                    modified,
                    created,
                    accessed,
                    mode,
                    uid,
                    gid,
                }));
                if is_dir && let Some(bytes) = folder_bytes {
                    totals.set(
                        idx,
                        FolderCount::Counted(crate::FolderTotal {
                            bytes,
                            ..crate::FolderTotal::default()
                        }),
                    );
                }
            }
            let mut store = EntryStore::default();
            store.push_chunk(chunk);
            let details = Details::new(meta_vec);
            let details_ref = has_details.then_some(&details);
            let totals_ref = has_totals.then_some(&totals);
            let index = NameIndex::build(&store);
            for sort in [
                SortKey::Name,
                SortKey::Size,
                SortKey::Modified,
                SortKey::Type,
                SortKey::Created,
                SortKey::Accessed,
                SortKey::Permissions,
                SortKey::Owner,
                SortKey::Group,
            ] {
                let options = ViewOptions {
                    sort,
                    descending,
                    folders_first,
                    show_hidden,
                    ..ViewOptions::default()
                };
                let expected = reference_order(&store, details_ref, totals_ref, options);
                proptest::prop_assert_eq!(
                    build_order(&store, details_ref, totals_ref, options),
                    expected.clone(),
                    "build_order mismatch for {:?}",
                    options
                );
                let indexed = index.build_order(&store, details_ref, totals_ref, options);
                proptest::prop_assert_eq!(
                    indexed.as_ref(),
                    expected.as_slice(),
                    "NameIndex::build_order mismatch for {:?}",
                    options
                );
            }
        }

        #[test]
        fn natural_prefix_key_is_strictly_order_preserving(
            a in proptest::collection::vec(proptest::num::u8::ANY, 0..32),
            b in proptest::collection::vec(proptest::num::u8::ANY, 0..32),
        ) {
            let ka = natural_prefix_key(&a);
            let kb = natural_prefix_key(&b);
            let cmp = natural_cmp(&a, &b);
            match ka.cmp(&kb) {
                Ordering::Less => proptest::prop_assert_eq!(cmp, Ordering::Less),
                Ordering::Greater => proptest::prop_assert_eq!(cmp, Ordering::Greater),
                Ordering::Equal => {}
            }
        }
    }
}
