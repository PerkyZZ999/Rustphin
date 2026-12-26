//! A pane holds image-work leases and results only for its visible rows.

use std::{
    collections::HashMap,
    ops::Range,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};

use rune::{Image, Waker};
use rustphin_platform::thumbnails::Original;

use crate::image_work::{self, Answer, Lease, Output, Request};

enum Row {
    Waiting(Lease),
    Ready(Option<Image>),
}

#[derive(Default)]
pub struct Thumbs {
    rows: HashMap<u32, (usize, Row)>,
    visible: Range<usize>,
    scope: Option<(u64, u32)>,
    wake: Option<Waker>,
    changed: Arc<AtomicBool>,
    limit: u64,
    shown: bool,
}

impl Thumbs {
    pub fn new(limit: u64, shown: bool) -> Self {
        Self {
            limit,
            shown,
            ..Self::default()
        }
    }

    pub fn set_waker(&mut self, wake: Waker) {
        let changed = self.changed.clone();
        self.wake = Some(Arc::new(move || {
            changed.store(true, Relaxed);
            wake();
        }));
    }

    pub fn shown(&self) -> bool {
        self.shown
    }

    pub fn settings(&mut self, limit: u64, shown: bool) {
        if self.limit != limit || self.shown != shown {
            self.invalidate();
            self.limit = limit;
            self.shown = shown;
        }
    }

    /// Drop all leases when the listing, its revision or settings change.
    pub fn invalidate(&mut self) {
        self.rows.clear();
        self.scope = None;
    }

    pub fn hidden(&mut self) {
        self.invalidate();
        self.visible = 0..0;
    }

    pub fn visible(&mut self, range: Range<usize>, lanes: usize) -> bool {
        let visible = range.start.saturating_mul(lanes)..range.end.saturating_mul(lanes);
        if self.visible == visible {
            return false;
        }
        self.rows.retain(|_, (row, _)| visible.contains(row));
        self.visible = visible;
        self.shown
    }

    pub fn get(
        &mut self,
        generation: u64,
        row: usize,
        id: u32,
        original: Original,
        edge: u32,
        path: impl FnOnce() -> PathBuf,
    ) -> Option<Image> {
        if !self.visible.contains(&row) {
            return None;
        }
        if self.scope != Some((generation, edge)) {
            self.invalidate();
            self.scope = Some((generation, edge));
        }
        if let Some((at, known)) = self.rows.get_mut(&id) {
            *at = row;
            return match known {
                Row::Ready(image) => image.clone(),
                Row::Waiting(_) => None,
            };
        }
        let lease = image_work::request(
            Request {
                path: path(),
                output: Output::Thumbnail(original, edge),
                limit: self.limit,
            },
            self.wake.as_ref()?,
        )?;
        self.rows.insert(id, (row, Row::Waiting(lease)));
        None
    }

    pub fn poll(&mut self) -> bool {
        if !self.changed.swap(false, Relaxed) {
            return false;
        }
        self.rows.retain(|_, (_, row)| {
            let Row::Waiting(lease) = row else {
                return true;
            };
            match lease.take().as_deref() {
                Some(Answer::Picture(picture)) => *row = Row::Ready(Some(picture.image.clone())),
                Some(Answer::Retry) => return false,
                Some(_) => *row = Row::Ready(None),
                None => {}
            }
            true
        });
        true
    }
}
