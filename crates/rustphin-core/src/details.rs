//! Per-entry details that are loaded after the listing, only when needed.

use std::sync::Arc;

use crate::Metadata;

/// Entries whose details are read, and stored, together.
pub(crate) const BATCH: usize = 4096;

/// Compact storage for one batch of up to [`BATCH`] entries: stores a 1-bit
/// presence bitset alongside densely packed `Metadata` values instead of
/// `Option<Metadata>` (saving 8 bytes of discriminant padding per entry, ~4 MB
/// on 500,000 entries, and improving L3 cache density).
#[derive(Debug)]
pub(crate) struct Batch {
    present: Box<[u64]>,
    entries: Box<[Metadata]>,
    all_present: bool,
}

impl Batch {
    pub(crate) fn from_parts(
        present: Box<[u64]>,
        entries: Box<[Metadata]>,
        all_present: bool,
    ) -> Self {
        Self {
            present,
            entries,
            all_present,
        }
    }

    #[cfg(test)]
    fn from_options(items: Vec<Option<Metadata>>) -> Self {
        let words = items.len().div_ceil(64);
        let mut present = vec![0u64; words];
        let mut entries = Vec::with_capacity(items.len());
        let mut all_present = true;
        for (i, item) in items.into_iter().enumerate() {
            if let Some(meta) = item {
                present[i / 64] |= 1u64 << (i % 64);
                entries.push(meta);
            } else {
                all_present = false;
                entries.push(Metadata::default());
            }
        }
        Self {
            present: present.into_boxed_slice(),
            entries: entries.into_boxed_slice(),
            all_present,
        }
    }

    #[inline]
    fn get(&self, offset: usize) -> Option<Metadata> {
        if self.all_present {
            return self.entries.get(offset).copied();
        }
        let word = *self.present.get(offset / 64)?;
        if word & (1u64 << (offset % 64)) != 0 {
            self.entries.get(offset).copied()
        } else {
            None
        }
    }
}

/// Each entry's details, in the batches they were read in. The snapshots
/// published while they load share those batches: a copy of them all for
/// each would be 24 MB a time with 500,000 entries (R-102).
#[derive(Debug, Default, Clone)]
pub(crate) struct Details {
    /// Where each entry, by index, is in the order they were read in.
    position: Arc<[u32]>,
    batches: Vec<Arc<Batch>>,
    loaded: usize,
    all_present: bool,
}

impl Details {
    /// None yet, of entries that will be read in `reading_order`, which
    /// holds every entry's index once.
    pub(crate) fn reading(reading_order: &[u32]) -> Self {
        let mut position = vec![0; reading_order.len()];
        for (at, &index) in reading_order.iter().enumerate() {
            position[index as usize] = at as u32;
        }
        Self {
            position: position.into(),
            batches: Vec::with_capacity(reading_order.len().div_ceil(BATCH)),
            loaded: 0,
            all_present: true,
        }
    }

    /// Adds a pre-built batch of up to [`BATCH`] entries.
    pub(crate) fn push_batch(&mut self, batch: Batch) {
        self.loaded += batch.entries.len();
        self.all_present &= batch.all_present;
        self.batches.push(Arc::new(batch));
    }

    /// Adds the next batch read: [`BATCH`] entries, unless it is the last.
    #[cfg(test)]
    pub(crate) fn push(&mut self, batch: Vec<Option<Metadata>>) {
        self.push_batch(Batch::from_options(batch));
    }

    /// Whether every entry in this directory has loaded metadata present.
    #[inline]
    pub(crate) fn is_complete_all_present(&self) -> bool {
        self.all_present && self.loaded == self.position.len()
    }

    /// Every entry's, by index.
    #[cfg(test)]
    pub(crate) fn new(entries: Vec<Option<Metadata>>) -> Self {
        let order: Vec<u32> = (0..entries.len() as u32).collect();
        let mut details = Self::reading(&order);
        for batch in entries.chunks(BATCH) {
            details.push(batch.to_vec());
        }
        details
    }

    /// The details of one entry, or `None` if they are not read yet or
    /// could not be.
    #[inline]
    pub(crate) fn get(&self, index: u32) -> Option<Metadata> {
        let at = *self.position.get(index as usize)? as usize;
        self.batches.get(at / BATCH)?.get(at % BATCH)
    }

    /// Returns the metadata for `index` directly when [`Self::is_complete_all_present`] is true.
    #[inline]
    pub(crate) fn get_complete(&self, index: u32) -> Metadata {
        let at = self.position[index as usize] as usize;
        self.batches[at / BATCH].entries[at % BATCH]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_entry_finds_its_own_details_whatever_order_they_were_read_in() {
        let count = BATCH as u32 * 2 + 5;
        let order: Vec<u32> = (0..count).rev().collect();
        let read = |index: u32| {
            Some(Metadata {
                size: u64::from(index),
                ..Metadata::default()
            })
        };
        let mut details = Details::reading(&order);
        let mut batches = order.chunks(BATCH);
        let first = batches.next().unwrap_or_default();
        details.push(first.iter().map(|&index| read(index)).collect());
        let partial = details.clone();
        for batch in batches {
            details.push(batch.iter().map(|&index| read(index)).collect());
        }
        for index in 0..count {
            assert_eq!(details.get(index), read(index));
        }
        assert_eq!(partial.get(count - 1), read(count - 1));
        assert_eq!(partial.get(0), None, "not read when that one was shared");
        assert_eq!(details.get(count), None);
    }

    #[test]
    fn presence_bitset_preserves_none_and_some_across_word_and_batch_boundaries() {
        let count = BATCH + 130;
        let items: Vec<Option<Metadata>> = (0..count)
            .map(|i| {
                // Mix Some/None across 64-bit word and BATCH boundaries.
                if i % 3 == 0 || i == 63 || i == 64 || i == BATCH - 1 || i == BATCH {
                    None
                } else {
                    Some(Metadata {
                        size: i as u64 * 17,
                        ..Metadata::default()
                    })
                }
            })
            .collect();
        let details = Details::new(items.clone());
        for (i, expected) in items.into_iter().enumerate() {
            assert_eq!(details.get(i as u32), expected, "mismatch at index {i}");
        }
    }
}
