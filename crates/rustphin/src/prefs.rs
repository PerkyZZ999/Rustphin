//! The settings store every RUNE window shares (D-029), on the UI thread, as
//! the Qt app's `prefs.rs`: read the first time something asks, written in
//! the background on each change. One store per process, so two windows
//! never overwrite each other's saves. A change made in Settings bumps the
//! store's revision and wakes every window, which takes the change up, as
//! the Qt app's `preferences.rs` tells its windows.

use std::cell::{Cell, RefCell};

use rustphin_view::preferences::{Loaded, Store};

thread_local! {
    static STORE: RefCell<Option<Store>> = const { RefCell::new(None) };
    static REVISION: Cell<u64> = const { Cell::new(0) };
    static NEXT_WATCHER: Cell<u64> = const { Cell::new(1) };
    static WATCHERS: RefCell<Vec<(u64, rune::Waker)>> = const { RefCell::new(Vec::new()) };
}

/// Removes a window's settings watcher when dropped (on window close).
pub struct WatchGuard(u64);

impl Drop for WatchGuard {
    fn drop(&mut self) {
        let _ = WATCHERS.try_with(|watchers| {
            if let Ok(mut watchers) = watchers.try_borrow_mut() {
                watchers.retain(|(id, _)| *id != self.0);
            }
        });
    }
}

/// The settings' revision: it changes with every change made in Settings.
pub fn revision() -> u64 {
    REVISION.with(Cell::get)
}

/// Wakes the window of `wake` whenever the settings change. Dropping the
/// returned guard unregisters the watcher.
pub fn watch(wake: rune::Waker) -> WatchGuard {
    let id = NEXT_WATCHER.with(|next| {
        let id = next.get();
        next.set(id.wrapping_add(1));
        id
    });
    WATCHERS.with(|watchers| watchers.borrow_mut().push((id, wake)));
    WatchGuard(id)
}

/// The settings changed: every window takes the change up.
pub fn changed() {
    REVISION.with(|revision| revision.set(revision.get().wrapping_add(1)));
    WATCHERS.with(|watchers| {
        for (_, wake) in watchers.borrow().iter() {
            wake();
        }
    });
}

/// Runs `look` on the store, reading it the first time.
pub fn with<R>(look: impl FnOnce(&mut Store) -> R) -> R {
    STORE.with(|store| {
        let mut store = store.borrow_mut();
        // A test that installs no store gets one that never reads or writes
        // the real home's files.
        #[cfg(test)]
        let loaded = Loaded::default;
        #[cfg(not(test))]
        let loaded = Loaded::read;
        let store = store.get_or_insert_with(|| Store::new(loaded()));
        look(store)
    })
}

/// Uses `store` from now on (tests give one that never touches the disk).
#[cfg(test)]
pub fn install(store: Store) {
    STORE.with(|slot| *slot.borrow_mut() = Some(store));
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    /// A test that installs no store must never save to the real home's
    /// settings (test runs left temporary files beside them, 2026-11-22).
    #[test]
    fn without_an_installed_store_nothing_is_saved() {
        std::thread::spawn(|| {
            assert_eq!(
                super::with(|store| store.path().map(ToOwned::to_owned)),
                None
            );
        })
        .join()
        .unwrap();
    }

    #[test]
    fn dropping_watch_guard_stops_waking_closed_windows() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&hits);
        let guard = super::watch(Arc::new(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        }));
        super::changed();
        assert_eq!(hits.load(Ordering::Relaxed), 1);
        drop(guard);
        super::changed();
        assert_eq!(hits.load(Ordering::Relaxed), 1);
    }
}
