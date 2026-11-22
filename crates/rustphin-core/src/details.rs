//! Per-entry details that are loaded after the listing, only when needed.

use std::sync::Arc;

use crate::Metadata;

/// Entries whose details are read, and stored, together.
pub(crate) const BATCH: usize = 4096;

/// Each entry's details, in the batches they were read in. The snapshots
/// published while they load share those batches: a copy of them all for
/// each would be 28 MB a time with 500,000 entries (R-102).
#[derive(Debug, Default, Clone)]
pub(crate) struct Details {
    /// Where each entry, by index, is in the order they were read in.
    position: Arc<[u32]>,
    batches: Vec<Arc<[Option<Metadata>]>>,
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
            batches: Vec::new(),
        }
    }

    /// Adds the next batch read: [`BATCH`] entries, unless it is the last.
    pub(crate) fn push(&mut self, batch: Vec<Option<Metadata>>) {
        self.batches.push(batch.into());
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
    pub(crate) fn get(&self, index: u32) -> Option<Metadata> {
        let at = *self.position.get(index as usize)? as usize;
        self.batches
            .get(at / BATCH)?
            .get(at % BATCH)
            .copied()
            .flatten()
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
}
