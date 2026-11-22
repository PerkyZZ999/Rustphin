//! Service menus in the window (S15, R-022): the process's one reading of
//! them, kept fresh off the UI thread, and what they offer for a pane's
//! selection. The rules are `rustphin_platform::service_menus`' and
//! `rustphin_view::service_menus`'.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, PoisonError, RwLock},
    time::Duration,
};

use rustphin_core::Snapshot;
use rustphin_platform::{
    mime,
    service_menus::{Selected, ServiceMenus},
};
use rustphin_view::service_menus::{Kinds, ServiceRows, kinds, rows};

use crate::{app::Ui, tabs::At, types::Types};

/// Selections up to this size are matched as the menu opens; larger ones on
/// a worker, so the UI thread never walks a long selection (R-101).
const MATCHED_AT_ONCE: usize = 256;
/// How long a menu waits for files to be looked into (a slow mount must not
/// hold it up); those not told by then count as plain files.
const LOOKING: Duration = Duration::from_millis(150);

/// One reading of the service menus.
pub struct Found {
    /// The menus.
    pub menus: ServiceMenus,
    /// The actions' icon files, by their id.
    icons: HashMap<String, Arc<Path>>,
}

impl Found {
    /// The icon file of the action `id`.
    pub fn icon(&self, id: &str) -> Option<Arc<Path>> {
        self.icons.get(id).cloned()
    }
}

static FOUND: RwLock<Option<Arc<Found>>> = RwLock::new(None);

/// The last reading; `None` before the first.
pub fn get() -> Option<Arc<Found>> {
    FOUND.read().unwrap_or_else(PoisonError::into_inner).clone()
}

fn keep(found: Found) {
    *FOUND.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(found));
}

/// Reads the service menus again on a worker, for the next menu: a new file
/// needs no restart. Tests give their own ([`install`]).
pub fn refresh() {
    #[cfg(not(test))]
    {
        use std::sync::atomic::{AtomicBool, Ordering};
        static READING: AtomicBool = AtomicBool::new(false);
        if crate::types::get().is_none() || READING.swap(true, Ordering::AcqRel) {
            return;
        }
        let spawned = std::thread::Builder::new()
            .name("rustphin-services".into())
            .spawn(|| {
                read();
                READING.store(false, Ordering::Release);
            });
        if spawned.is_err() {
            READING.store(false, Ordering::Release);
        }
    }
}

/// Reads them now, on the caller's worker, once the types are read.
#[cfg(not(test))]
pub fn read() {
    static TOLD: std::sync::Mutex<Option<std::collections::HashSet<PathBuf>>> =
        std::sync::Mutex::new(None);
    let menus = ServiceMenus::load(&rustphin_platform::xdg::data_dirs());
    let mut told = TOLD.lock().unwrap_or_else(PoisonError::into_inner);
    let told = told.get_or_insert_default();
    for path in menus.skipped() {
        if told.insert(path.clone()) {
            tracing::info!(
                path = %path.display(),
                "service menu left out: unusable, or neither executable nor root's"
            );
        }
    }
    let icons = match crate::types::get() {
        Some(types) => menus
            .actions()
            .filter_map(|action| {
                let icon = types.named_icon(action.icon.as_deref()?)?;
                Some((action.id.clone(), Arc::from(icon)))
            })
            .collect(),
        None => HashMap::new(),
    };
    keep(Found { menus, icons });
}

/// Uses `menus` as the reading (tests).
#[cfg(test)]
pub fn install(menus: ServiceMenus) {
    keep(Found {
        menus,
        icons: HashMap::new(),
    });
}

/// What is asked of the service menus for one pane's selection.
pub struct Query {
    found: Arc<Found>,
    types: Option<&'static Arc<Types>>,
    snapshot: Arc<Snapshot>,
    selected: Vec<usize>,
    hidden: Vec<String>,
}

/// The question for the selection of the pane `at`; `None` where service
/// menus offer nothing (no selection, the trash, administrator mode) or
/// before they are read.
pub fn query(s: &Ui, at: At) -> Option<Query> {
    let pane = s.tabs.at(at);
    if s.admin() || pane.trash_dir().is_some() {
        return None;
    }
    let found = get().filter(|found| found.menus.actions().next().is_some())?;
    let selected = pane.selected_rows();
    if selected.is_empty() {
        return None;
    }
    Some(Query {
        found,
        types: crate::types::get(),
        snapshot: pane.snapshot()?.clone(),
        selected,
        hidden: crate::prefs::with(|store| store.settings().hidden_services().to_vec()),
    })
}

impl Query {
    /// The answer, when it can be told at once from the names.
    pub fn at_once(&self) -> Option<ServiceRows> {
        if self.selected.len() > MATCHED_AT_ONCE {
            return None;
        }
        let kinds = self.kinds();
        kinds.unknown.is_empty().then(|| self.offered(&kinds.known))
    }

    /// The answer, looking into the files whose names tell no type; waits
    /// no longer for them than [`LOOKING`]. Call it off the UI thread.
    pub fn answer(&self) -> ServiceRows {
        let Kinds { mut known, unknown } = self.kinds();
        if !unknown.is_empty() {
            let files: Vec<PathBuf> = unknown
                .iter()
                .map(|&index| self.snapshot.entry_path(self.selected[index]))
                .collect();
            let (told, answers) = flume::bounded(files.len());
            let count = files.len();
            let spawned = std::thread::Builder::new()
                .name("rustphin-content".into())
                .spawn(move || {
                    for file in files {
                        if told.send(mime::by_content(&file)).is_err() {
                            break;
                        }
                    }
                });
            let until = std::time::Instant::now() + LOOKING;
            for _ in 0..count {
                let mime = match &spawned {
                    Ok(_) => answers.recv_deadline(until).unwrap_or(mime::UNKNOWN),
                    Err(_) => mime::UNKNOWN,
                };
                let kind = Selected {
                    mime: mime.to_owned(),
                    directory: false,
                };
                if !known.contains(&kind) {
                    known.push(kind);
                }
            }
        }
        self.offered(&known)
    }

    fn kinds(&self) -> Kinds {
        kinds(self.selected.iter().map(|&row| {
            let folder = self.snapshot.is_container(row);
            let name = self
                .snapshot
                .link_target_name(row)
                .unwrap_or(self.snapshot.name(row));
            let mime = match self.types {
                Some(types) => types.mime(name, folder),
                None if folder => mime::DIRECTORY,
                None => mime::UNKNOWN,
            };
            (mime, folder)
        }))
    }

    fn offered(&self, known: &[Selected]) -> ServiceRows {
        let menus = self.found.menus.offered(self.selected.len(), known);
        rows(&menus, &self.hidden, |action| self.found.icon(&action.id))
    }
}
