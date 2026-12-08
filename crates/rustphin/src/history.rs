//! The recent folders the palette offers (W-114e, W-173e): one history for
//! the process, read, changed and saved on its own thread by
//! `rustphin_view::history`, the same file the Qt build keeps (docs/privacy.md).
//! Nothing is read or written until [`start`]; headless tests never call it,
//! so they never touch the user's history.

use std::{
    cell::RefCell,
    path::Path,
    sync::{Arc, Mutex},
};

use rustphin_platform::remote::RemoteAddress;
use rustphin_view::{
    history::{self, HistoryCommand, Recent},
    location::Location,
};

/// What the worker last said: the folders and the palette's note.
type Latest = Arc<Mutex<(Arc<Recent>, Option<String>)>>;

struct State {
    commands: flume::Sender<HistoryCommand>,
    latest: Latest,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Starts the worker, which reads the saved folders.
pub fn start() {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state.is_none() {
            let latest = Latest::default();
            let written = Arc::clone(&latest);
            let commands = history::spawn(move |folders, status| {
                if let Ok(mut latest) = written.lock() {
                    *latest = (folders, status);
                }
            });
            *state = Some(State { commands, latest });
        }
    });
}

/// Sends `command` to the worker, if it was started.
fn send(command: HistoryCommand) {
    STATE.with(|state| {
        if let Some(state) = state.borrow().as_ref()
            && state.commands.send(command).is_err()
        {
            eprintln!("rustphin: the recent-folder worker stopped");
        }
    });
}

/// Records a visit to `folder`; a folder under a remote mount by its
/// address, as the Qt build records it.
pub fn visit(folder: &Path) {
    let location =
        match crate::remote::address_of(folder).and_then(|text| RemoteAddress::parse(&text)) {
            Some(address) => Location::Remote(address),
            None => Location::Folder(folder.to_owned()),
        };
    send(HistoryCommand::Visit(location));
}

/// Forgets every recent folder.
pub fn clear() {
    send(HistoryCommand::Clear);
}

/// The recent folders, newest first, and what the palette says about them;
/// none before [`start`].
pub fn snapshot() -> (Arc<Recent>, Option<String>) {
    STATE.with(|state| {
        state
            .borrow()
            .as_ref()
            .and_then(|state| state.latest.lock().ok().map(|latest| latest.clone()))
            .unwrap_or_default()
    })
}
