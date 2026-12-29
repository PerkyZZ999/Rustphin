//! The tags and ratings that the Tags column shows (I-05): read for the rows
//! that are drawn, on one thread for the whole process. A row shows what was
//! read last until the new answer is there.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use rustphin_platform::marks::{Marks, read};

/// The most entries kept; then all are forgotten and read again when drawn.
const KEPT: usize = 20_000;

/// An entry of a pane, by the pane's number.
type Key = (u32, PathBuf);

#[derive(Default)]
struct Held {
    marks: Arc<Marks>,
    /// The listing that it was asked for with.
    generation: u64,
}

struct Shared {
    held: Mutex<HashMap<Key, Held>>,
    asked: flume::Sender<(Key, rune::Waker)>,
    /// Counts the answers.
    answers: AtomicU64,
}

fn shared() -> &'static Shared {
    static SHARED: OnceLock<Shared> = OnceLock::new();
    SHARED.get_or_init(|| {
        let (asked, asks) = flume::unbounded::<(Key, rune::Waker)>();
        let reader = std::thread::Builder::new()
            .name("rustphin-tags".into())
            .spawn(move || {
                for (key, wake) in asks.iter() {
                    let marks = Arc::new(read(&key.1));
                    let shared = shared();
                    if let Some(held) = lock(&shared.held).get_mut(&key)
                        && held.marks != marks
                    {
                        held.marks = marks;
                        shared.answers.fetch_add(1, Ordering::Relaxed);
                        wake();
                    }
                }
            });
        if let Err(error) = reader {
            tracing::warn!(%error, "tags are not read");
        }
        Shared {
            held: Mutex::default(),
            asked,
            answers: AtomicU64::new(0),
        }
    })
}

fn lock(held: &Mutex<HashMap<Key, Held>>) -> MutexGuard<'_, HashMap<Key, Held>> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What is known of the entry at `path` that the pane `serial` shows in its
/// listing `generation`; asks for it when that listing is new.
pub fn of(serial: u32, generation: u64, path: PathBuf, wake: &rune::Waker) -> Arc<Marks> {
    let shared = shared();
    let mut all = lock(&shared.held);
    if all.len() >= KEPT {
        all.clear();
    }
    let key = (serial, path);
    // Generations start at 1, so a new entry is always asked for.
    let held = all.entry(key.clone()).or_default();
    let marks = Arc::clone(&held.marks);
    if held.generation != generation {
        held.generation = generation;
        drop(all);
        let _ = shared.asked.send((key, wake.clone()));
    }
    marks
}

/// Whether answers came since `seen`, which it brings up to date.
pub fn arrived(seen: &mut u64) -> bool {
    let answers = shared().answers.load(Ordering::Relaxed);
    std::mem::replace(seen, answers) != answers
}
