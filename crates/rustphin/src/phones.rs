//! The devices that KDE Connect can send files to (I-22), kept for the menu:
//! asked again on a thread whenever a menu opens or a window gets the
//! keyboard, so that no menu waits for the bus.

use std::{
    path::PathBuf,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use rustphin_platform::phones::{Phone, list, send};

use crate::app::Ui;

static KNOWN: Mutex<Vec<Phone>> = Mutex::new(Vec::new());
static ASKING: AtomicBool = AtomicBool::new(false);

/// Those known at the last answer; asks again.
pub fn known() -> Vec<Phone> {
    refresh();
    KNOWN.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Asks KDE Connect again, unless an answer is on its way.
pub fn refresh() {
    if ASKING.swap(true, Ordering::Relaxed) {
        return;
    }
    let asked = std::thread::Builder::new()
        .name("rustphin-phones".into())
        .spawn(|| {
            let phones = list();
            *KNOWN.lock().unwrap_or_else(PoisonError::into_inner) = phones;
            ASKING.store(false, Ordering::Relaxed);
        });
    if asked.is_err() {
        ASKING.store(false, Ordering::Relaxed);
    }
}

/// Sends `files` to `phone` and says how it went. KDE Connect shows the
/// progress itself.
pub fn send_to(s: &mut Ui, phone: Phone, files: Vec<PathBuf>) {
    let words = rustphin_view::operations::sending(&files, &phone.name);
    s.poster().spawn(
        "rustphin-send",
        move || send(&phone, &files),
        move |ui, sent| match sent {
            Ok(()) => ui.say(words, false),
            Err(error) => ui.say(format!("Not sent: {error}."), true),
        },
    );
}
