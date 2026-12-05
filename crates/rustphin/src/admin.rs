//! Acting as administrator through KDE's kio-admin helper on RUNE (W-098,
//! W-173f), as the Qt app's `admin.rs`: the mode belongs to a window
//! (D-028); its panes list and its operations run through the helper's
//! filesystem while it is on, and it ends with the window. The helper's
//! connection is shared by the process. Nothing asks for a password until
//! the user turns the mode on; the helper's own dialog asks.

use std::{
    cell::RefCell,
    collections::HashSet,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
};

use rustphin_core::Fs;
use rustphin_platform::admin::{AdminError, AdminFs, AdminHelper};

use crate::{app::Ui, hub};

/// Cached result of `rustphin_platform::admin::installed()` checked off the UI
/// thread: 0 = not yet checked, 1 = absent, 2 = installed.
static INSTALLED: AtomicU8 = AtomicU8::new(0);

/// Checks whether KDE's kio-admin helper is installed and caches the result.
/// Call off the UI thread (from `types::load`).
pub fn check_installed() {
    let found = rustphin_platform::admin::installed();
    INSTALLED.store(if found { 2 } else { 1 }, Ordering::Release);
}

/// Whether KDE's kio-admin helper is available, without doing filesystem I/O
/// on the UI thread. In test sessions (`RUSTPHIN_ADMIN_BUS=session`), checks
/// the environment variable dynamically so admin UI tests work immediately.
pub fn installed() -> bool {
    if std::env::var_os(rustphin_platform::admin::TEST_BUS_VARIABLE)
        .is_some_and(|bus| bus == "session")
    {
        return true;
    }
    match INSTALLED.load(Ordering::Acquire) {
        2 => true,
        1 => false,
        _ => false,
    }
}

#[derive(Default)]
struct State {
    fs: Option<Arc<dyn Fs>>,
    helper: Option<Arc<AdminHelper>>,
    pending: bool,
    /// The windows acting as administrator.
    windows: HashSet<u64>,
    /// The number the next window gets.
    next_window: u64,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// A number for a new window, never used before in this run.
pub fn new_window() -> u64 {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.next_window += 1;
        state.next_window
    })
}

/// Whether `window` acts as administrator.
pub fn active(window: u64) -> bool {
    STATE.with(|state| {
        let state = state.borrow();
        state.fs.is_some() && state.windows.contains(&window)
    })
}

/// Whether access is being asked for.
pub fn pending() -> bool {
    STATE.with(|state| state.borrow().pending)
}

/// The helper's filesystem, while `window` acts as administrator.
pub fn filesystem(window: u64) -> Option<Arc<dyn Fs>> {
    active(window)
        .then(|| STATE.with(|state| state.borrow().fs.clone()))
        .flatten()
}

/// The helper, to describe entries while `window` acts as administrator.
pub fn helper(window: u64) -> Option<Arc<AdminHelper>> {
    active(window)
        .then(|| STATE.with(|state| state.borrow().helper.clone()))
        .flatten()
}

/// Ends the mode of `window`, which is closing, without a word.
pub fn leave(window: u64) {
    STATE.with(|state| state.borrow_mut().windows.remove(&window));
}

/// Makes the window `s` act as administrator (asking for access) or stop.
pub fn toggle(s: &Ui) {
    let window = s.admin_window();
    if STATE.with(|state| state.borrow_mut().windows.remove(&window)) {
        hub::say("No longer acting as administrator.".into(), false);
        return;
    }
    if pending() || !installed() {
        return;
    }
    STATE.with(|state| state.borrow_mut().pending = true);
    let ticket = hub::say_until_withdrawn(
        "Asking for administrator access\u{2026} Enter your password in KDE's dialog.".into(),
    );
    let helper = STATE.with(|state| state.borrow().helper.clone());
    s.poster().spawn(
        "rustphin-admin",
        move || {
            let helper = match helper {
                Some(helper) => helper,
                None => Arc::new(AdminHelper::connect()?),
            };
            helper.stat(std::path::Path::new("/"))?;
            Ok::<_, AdminError>(helper)
        },
        move |_, granted| {
            STATE.with(|state| state.borrow_mut().pending = false);
            hub::withdraw(ticket);
            match granted {
                Ok(helper) => {
                    let fs: Arc<dyn Fs> = Arc::new(AdminFs::new(Arc::clone(&helper)));
                    grant(window, fs, Some(helper));
                }
                Err(error) => hub::say(
                    match error {
                        AdminError::Denied => {
                            "Administrator access was not granted: the password was not given."
                                .to_owned()
                        }
                        AdminError::Unavailable => "KDE's administrator helper could not be reached. Install the kio-admin package, then try again.".to_owned(),
                        other => format!("Could not act as administrator: {other}."),
                    },
                    true,
                ),
            }
        },
    );
}

/// `window` acts as administrator through `fs`; one helper connection and
/// one runner serve every window that acts as one.
pub fn grant(window: u64, fs: Arc<dyn Fs>, helper: Option<Arc<AdminHelper>>) {
    let made = STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.windows.insert(window);
        if state.fs.is_some() {
            return None;
        }
        state.fs = Some(Arc::clone(&fs));
        state.helper = helper;
        Some(fs)
    });
    if let Some(fs) = made {
        hub::set_admin(fs);
    }
}
