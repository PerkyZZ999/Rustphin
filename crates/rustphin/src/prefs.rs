//! The settings store every RUNE window shares (D-029), on the UI thread, as
//! the Qt app's `prefs.rs`: read the first time something asks, written in
//! the background on each change. One store per process, so two windows
//! never overwrite each other's saves. A change made in Settings bumps the
//! store's revision and wakes every window, which takes the change up, as
//! the Qt app's `preferences.rs` tells its windows.

use std::{
    cell::{Cell, RefCell},
    path::Path,
    sync::{Mutex, PoisonError},
    time::Duration,
};

use rustphin_core::{Fs as _, RealFs};
use rustphin_view::preferences::{Loaded, Outside, Store};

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

/// What other programs changed last, until a window takes it up.
static OUTSIDE: Mutex<Option<Outside>> = Mutex::new(None);
/// Programs write a file in several steps: it is read once they are done.
const SETTLED: Duration = Duration::from_millis(300);

/// Follows the settings file and KDE's settings for the whole process (I-17);
/// `wake` wakes the windows. The first call starts it.
pub fn follow_files(wake: impl Fn() + Send + 'static) {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let started = std::thread::Builder::new()
            .name("rustphin-settings".into())
            .spawn(move || {
                let home = rustphin_platform::xdg::config_home();
                let folder = rustphin_platform::config::config_dir();
                follow(home.as_deref(), folder.as_deref(), &wake);
            });
        if let Err(error) = started {
            eprintln!("rustphin: changes to the settings file are not followed: {error}");
        }
    });
}

/// Reads again after each change in `home` or `folder`, for good.
fn follow(home: Option<&Path>, folder: Option<&Path>, wake: &dyn Fn()) {
    let (changed, changes) = flume::unbounded();
    let watch = |dir: &Path| {
        let changed = changed.clone();
        let news = Box::new(move || {
            let _ = changed.send(());
        });
        RealFs.watch(dir, news).ok()
    };
    let _home = home.and_then(watch);
    let mut own = folder.and_then(watch);
    let settings = folder.map(|folder| folder.join("settings.toml"));
    let read = || Outside::read(settings.as_deref(), home);
    let mut last = read();
    while changes.recv().is_ok() {
        while changes.recv_timeout(SETTLED).is_ok() {}
        // Rustphin makes its folder with the first setting that changes.
        if own.is_none() {
            own = folder.and_then(watch);
        }
        let now = read();
        if now == last {
            continue;
        }
        crate::types::follow_theme(now.icon_theme.as_deref());
        last = now.clone();
        *OUTSIDE.lock().unwrap_or_else(PoisonError::into_inner) = Some(now);
        wake();
    }
}

/// Takes up what other programs changed, for every window.
pub fn adopt_outside() {
    let outside = OUTSIDE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some(outside) = outside {
        let kept = with(|store| {
            store.adopt(&outside);
            store.take_kept_notice()
        });
        if let Some((notice, problem)) = kept {
            crate::hub::say(notice, problem);
        }
        // Also for another icon theme, which the store does not know.
        changed();
    }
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

    /// I-17, as one window of the process sees it.
    #[test]
    fn a_change_to_the_settings_file_reaches_the_store_without_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("rustphin");
        let path = folder.join("settings.toml");
        let loaded = super::Loaded {
            path: Some(path.clone()),
            ..super::Loaded::default()
        };
        super::install(super::Store::new(loaded));
        let (woke, wakes) = flume::unbounded();
        let (home, own) = (dir.path().to_owned(), folder.clone());
        std::thread::spawn(move || {
            super::follow(Some(&home), Some(&own), &|| {
                let _ = woke.send(());
            });
        });
        let revision = super::revision();
        let changed = std::time::Instant::now();
        // The folder is not there at first, and the watch starts when it can.
        while wakes
            .recv_timeout(std::time::Duration::from_millis(500))
            .is_err()
        {
            assert!(changed.elapsed() < std::time::Duration::from_secs(20));
            std::fs::create_dir_all(&folder).unwrap();
            let text = "version = 3\n[view]\nthumbnail_limit_mb = 10\n";
            std::fs::write(&path, text).unwrap();
            std::fs::write(dir.path().join("other"), "x").unwrap();
        }
        super::adopt_outside();
        assert_ne!(super::revision(), revision);
        let limit = super::with(|store| store.settings().previews().limit_mb);
        assert_eq!(limit, 10);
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
