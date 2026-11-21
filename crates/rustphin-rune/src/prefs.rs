//! The settings store every RUNE window shares (D-029), on the UI thread, as
//! the Qt app's `prefs.rs`: read the first time something asks, written in
//! the background on each change. One store per process, so two windows
//! never overwrite each other's saves.

use std::cell::RefCell;

use rustphin_view::preferences::{Loaded, Store};

thread_local! {
    static STORE: RefCell<Option<Store>> = const { RefCell::new(None) };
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
