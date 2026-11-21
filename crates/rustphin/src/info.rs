//! The Properties window's object (W-114f, W-170): the entry's facts in
//! four tabs (`rustphin_view::properties_window`), its size (a folder
//! measured in the background), its permissions and group, changed through
//! the operation engine (D-011), its checksums, calculated on demand, and
//! what Rustphin reads from the file itself. QML receives one JSON view.

// cxx-qt generates the unsafe FFI glue for the object; the bridge file
// holds declarations only (AGENTS.md, D-034).
#[allow(unsafe_code)]
#[path = "info_bridge.rs"]
mod bridge;

pub use bridge::qobject;

use std::{
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use jiff::tz::TimeZone;
use rustphin_core::display_name;
use rustphin_platform::{
    checksum,
    properties::{self, Facts, Group, Kind, Picture},
    uri::file_uri,
};
use rustphin_view::{
    properties::type_label,
    properties_entry::{Calculation, EntryProperties, OpensWith},
};

/// How often a measurement or a calculation shows its progress.
const TICK: Duration = Duration::from_millis(250);

/// The Rust side of `PropertiesModel`.
pub struct PropertiesModelRust {
    /// The number of the window that opened Properties: the entry is read
    /// and changed with that window's rights.
    window: i32,
    title: QString,
    kind: QString,
    icon: QString,
    theme_icon: QString,
    thumbnail: QString,
    view: QString,
    error: QString,
    loading: bool,
    dirty: bool,
    path: PathBuf,
    /// The entry's Properties, once read (`rustphin_view::properties_entry`).
    entry: Option<EntryProperties>,
    zone: TimeZone,
}

impl Default for PropertiesModelRust {
    fn default() -> Self {
        Self {
            window: 0,
            title: QString::default(),
            kind: QString::default(),
            icon: QString::from("file"),
            theme_icon: QString::default(),
            thumbnail: QString::default(),
            view: QString::default(),
            error: QString::default(),
            loading: true,
            dirty: false,
            path: PathBuf::new(),
            entry: None,
            zone: TimeZone::system(),
        }
    }
}

/// What the background read finds.
struct Read {
    facts: std::io::Result<Facts>,
    target_is_folder: bool,
    picture: Option<Picture>,
    groups: Vec<Group>,
}

impl qobject::PropertiesModel {
    fn open(mut self: Pin<&mut Self>, uri: &QString) {
        let Some(path) = crate::qml_path::from_qml(uri) else {
            return;
        };
        let title = path
            .file_name()
            .map(|name| display_name(name.as_encoded_bytes()).into_owned())
            .unwrap_or_else(|| "Properties".to_owned());
        self.as_mut().set_title(QString::from(&title));
        self.as_mut().rust_mut().path = path.clone();
        let thread = self.qt_thread();
        let helper = crate::admin::helper(*self.window());
        std::thread::spawn(move || {
            let facts = match helper {
                Some(helper) => helper
                    .stat(&path)
                    .map(|entry| properties::described_as_administrator(&entry))
                    .map_err(std::io::Error::from),
                None => properties::read(&path),
            };
            // A link is drawn as what it points to; following it is a read.
            let target_is_folder = facts
                .as_ref()
                .is_ok_and(|facts| facts.kind == Kind::Symlink)
                && std::fs::metadata(&path).is_ok_and(|target| target.is_dir());
            let file = facts.as_ref().is_ok_and(|facts| facts.kind == Kind::File);
            let read = Read {
                picture: file.then(|| properties::picture(&path)).flatten(),
                groups: properties::user_groups(),
                facts,
                target_is_folder,
            };
            let _ = thread.queue(move |model| model.facts_read(read));
        });
    }

    fn facts_read(mut self: Pin<&mut Self>, read: Read) {
        self.as_mut().set_loading(false);
        let facts = match read.facts {
            Ok(facts) => facts,
            Err(error) => {
                let words = format!("Could not read this item: {error}. Close and try again.");
                return self.set_error(QString::from(&words));
            }
        };
        let path = self.rust().path.clone();
        let types = crate::types::when_ready_now();
        let (name, directory) =
            rustphin_view::properties::icon_subject(&path, &facts, read.target_is_folder);
        let (mime, description, picture, theme_icon) = types.as_ref().map_or(
            (String::new(), String::new(), false, String::new()),
            |types| {
                let mime = types.mimes.mime_type(name, directory);
                // The type's icon from the theme, as the pane draws it.
                let icon = crate::folder::icon_id(&types.mimes.icon_names(mime), directory);
                (
                    mime.to_owned(),
                    types.mimes.description(mime),
                    mime.starts_with("image/"),
                    icon,
                )
            },
        );
        self.as_mut().set_theme_icon(QString::from(&theme_icon));
        let icon = match facts.kind {
            _ if directory => "folder",
            _ if picture => "image",
            _ => "file",
        };
        self.as_mut().set_icon(QString::from(icon));
        if picture
            && let Some(thumb) =
                rustphin_platform::thumbnails::ThumbnailCache::for_user().and_then(|cache| {
                    cache.get(
                        &path,
                        rustphin_platform::thumbnails::ThumbSize::for_edge(96),
                    )
                })
        {
            self.as_mut()
                .set_thumbnail(QString::from(&file_uri(&thumb)));
        }
        let kind = type_label(&facts, &description);
        self.as_mut().set_kind(QString::from(&kind));
        let entry = EntryProperties::new(
            path,
            rustphin_view::properties_entry::Read {
                facts,
                folder: directory,
                mime,
                kind,
                picture: read.picture,
                groups: read.groups,
            },
        );
        let measure = entry.to_measure();
        self.as_mut().rust_mut().entry = Some(entry);
        self.as_mut().show();
        if let Some((path, cancel, seen)) = measure {
            self.as_ref().get_ref().keep_ticking(Arc::clone(&cancel));
            let thread = self.qt_thread();
            std::thread::spawn(move || {
                let measured = properties::folder_size(&path, &cancel, &seen);
                cancel.store(true, Ordering::Relaxed);
                let _ = thread.queue(move |mut model| {
                    if let Some(entry) = model.as_mut().rust_mut().entry.as_mut() {
                        entry.measured(measured);
                    }
                    model.show();
                });
            });
        }
    }

    /// Shows the progress every [`TICK`] until `stop` is set.
    fn keep_ticking(&self, stop: Arc<AtomicBool>) {
        let ticks = self.qt_thread();
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(TICK);
                if ticks.queue(|model| model.tick()).is_err() {
                    break;
                }
            }
        });
    }

    fn tick(self: Pin<&mut Self>) {
        if self
            .rust()
            .entry
            .as_ref()
            .is_some_and(EntryProperties::busy)
        {
            self.show();
        }
    }

    /// Publishes everything the window shows, as it is now.
    fn show(mut self: Pin<&mut Self>) {
        let Some(view) = self.rust().view() else {
            return;
        };
        let dirty = view.dirty;
        let json = serde_json::to_string(&view).unwrap_or_default();
        self.as_mut().set_view(QString::from(&json));
        self.set_dirty(dirty);
    }

    /// Changes the entry's Properties, then shows them.
    fn change(mut self: Pin<&mut Self>, change: impl FnOnce(&mut EntryProperties)) {
        if let Some(entry) = self.as_mut().rust_mut().entry.as_mut() {
            change(entry);
        }
        self.show();
    }

    fn choose_access(self: Pin<&mut Self>, who: i32, index: i32) {
        let (Ok(class), Ok(index)) = (u8::try_from(who), usize::try_from(index)) else {
            return;
        };
        self.change(|entry| entry.choose_access(class, index));
    }

    fn set_runs(self: Pin<&mut Self>, on: bool) {
        self.change(|entry| entry.set_runs(on));
    }

    fn set_bit(self: Pin<&mut Self>, group: i32, which: i32, on: bool) {
        let (Ok(class), Ok(which)) = (u8::try_from(group), u8::try_from(which)) else {
            return;
        };
        self.change(|entry| entry.set_bit(class, which, on));
    }

    fn choose_group(self: Pin<&mut Self>, index: i32) {
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        self.change(|entry| entry.choose_group(index));
    }

    fn apply(mut self: Pin<&mut Self>) {
        let as_admin = crate::admin::active(*self.window());
        let requests = self
            .as_mut()
            .rust_mut()
            .entry
            .as_mut()
            .map(EntryProperties::apply)
            .unwrap_or_default();
        for request in requests {
            crate::hub::start(request, as_admin);
        }
        self.show();
    }

    fn calculate(mut self: Pin<&mut Self>, index: i32) {
        let started = usize::try_from(index).ok().and_then(|at| {
            self.as_mut()
                .rust_mut()
                .entry
                .as_mut()
                .and_then(|entry| entry.calculate(at))
        });
        self.run(started);
    }

    /// Calculates `started` on its own thread, showing its progress.
    fn run(mut self: Pin<&mut Self>, started: Option<Calculation>) {
        if let Some(Calculation {
            at,
            algorithm,
            done,
            stop,
        }) = started
        {
            let path = self.rust().path.clone();
            let finished = Arc::new(AtomicBool::new(false));
            self.as_ref().get_ref().keep_ticking(Arc::clone(&finished));
            let thread = self.qt_thread();
            std::thread::spawn(move || {
                let result = checksum::calculate(&path, algorithm, &stop, &done);
                finished.store(true, Ordering::Relaxed);
                let _ = thread.queue(move |model| {
                    model.change(|entry| entry.calculated(at, result));
                });
            });
        }
        self.as_mut().show();
    }

    fn stop_sum(self: Pin<&mut Self>, index: i32) {
        let Ok(at) = usize::try_from(index) else {
            return;
        };
        self.change(|entry| entry.stop_sum(at));
    }

    /// The text of "Check a download": a checksum Rustphin knows starts
    /// its calculation, unless it is known already.
    fn paste(mut self: Pin<&mut Self>, text: &QString) {
        let text = text.to_string();
        let started = self
            .as_mut()
            .rust_mut()
            .entry
            .as_mut()
            .and_then(|entry| entry.paste(&text));
        self.run(started);
    }

    /// The default application may have changed (Change…).
    fn refresh_app(self: Pin<&mut Self>) {
        self.show();
    }

    fn close(mut self: Pin<&mut Self>) {
        if let Some(entry) = self.as_mut().rust_mut().entry.as_mut() {
            entry.close();
        }
    }
}

impl PropertiesModelRust {
    /// Everything the window shows; `None` before the entry is read.
    fn view(&self) -> Option<rustphin_view::properties_entry::View> {
        let entry = self.entry.as_ref()?;
        let types = crate::types::when_ready_now();
        let opens_with = types.as_ref().and_then(|types| {
            let app = types.applications(entry.mime()).into_iter().next()?;
            let icon = types.app_icon(&app.id).map(|icon| file_uri(&icon));
            Some(OpensWith {
                name: app.name,
                icon: icon.unwrap_or_default(),
            })
        });
        Some(entry.view(opens_with, &self.zone))
    }
}

#[cfg(test)]
mod tests {
    /// W-170: a Properties window made from JavaScript with no parent can
    /// be taken by the collector while open (seen: the window vanished when
    /// Change… opened the chooser). It is parented to the main window.
    #[test]
    fn a_properties_window_is_owned_by_the_window_that_opened_it() {
        let main = include_str!("../qml/Main.qml");
        assert!(
            main.contains("propertiesWindow.createObject(root,"),
            "Main.qml must parent each Properties window to the main window"
        );
        assert!(!main.contains("propertiesWindow.createObject(null"));
    }

    /// W-170: a drop-down whose model is assigned again resets its index
    /// and drops a binding (seen: every class read "Can view & modify").
    /// The window sets the index whenever the model or the choice changes.
    #[test]
    fn the_access_and_group_drop_downs_set_their_index_after_their_model() {
        let window = include_str!("../qml/PropertiesWindow.qml");
        assert!(
            !window.contains("currentIndex: accessLine")
                && !window.contains("currentIndex: props.groupIndex"),
            "a bound currentIndex is lost when the model is assigned"
        );
        assert_eq!(window.matches("onModelChanged:").count(), 2);
    }
}
