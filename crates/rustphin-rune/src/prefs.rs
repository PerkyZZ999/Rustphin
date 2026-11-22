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
    static WATCHERS: RefCell<Vec<rune::Waker>> = const { RefCell::new(Vec::new()) };
}

/// The settings' revision: it changes with every change made in Settings.
pub fn revision() -> u64 {
    REVISION.with(Cell::get)
}

/// Wakes the window of `wake` whenever the settings change.
pub fn watch(wake: rune::Waker) {
    WATCHERS.with(|watchers| watchers.borrow_mut().push(wake));
}

/// The settings changed: every window takes the change up.
pub fn changed() {
    REVISION.with(|revision| revision.set(revision.get().wrapping_add(1)));
    WATCHERS.with(|watchers| {
        for wake in watchers.borrow().iter() {
            wake();
        }
    });
}

/// Runs `look` on the store, reading it the first time.
pub fn with<R>(look: impl FnOnce(&mut Store) -> R) -> R {
    STORE.with(|store| {
        let mut store = store.borrow_mut();
        let store = store.get_or_insert_with(|| Store::new(Loaded::read()));
        look(store)
    })
}

/// Uses `store` from now on (tests give one that never touches the disk).
#[cfg(test)]
pub fn install(store: Store) {
    STORE.with(|slot| *slot.borrow_mut() = Some(store));
}
