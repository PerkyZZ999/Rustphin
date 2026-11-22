//! The Settings dialog's object (W-106, W-114f): the pages come from
//! `rustphin_view::settings_form` as JSON; each change goes through the
//! shared store and every window takes it up.

// cxx-qt generates the unsafe FFI glue for the object; the bridge file
// holds declarations only (AGENTS.md, D-034).
#[allow(unsafe_code)]
#[path = "settings_bridge.rs"]
mod bridge;

pub use bridge::qobject;

use std::pin::Pin;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use rustphin_view::{
    location::Location,
    settings_form::{self, Applied, Facts, Page, read_facts},
    toolbar_items::available,
};

use crate::{preferences, prefs};

/// Rustphin's licence, shown on the About page.
const LICENCE: &str = include_str!("../../../LICENSE");

/// The Rust side of `SettingsModel`.
#[derive(Default)]
pub struct SettingsModelRust {
    page: i32,
    pages: QString,
    groups: QString,
    toolbar: QString,
    about: QString,
    revision: i32,
    facts: Facts,
}

fn text(words: &str) -> QString {
    QString::from(words)
}

impl qobject::SettingsModel {
    fn start(mut self: Pin<&mut Self>, shown: &QString) {
        self.as_mut().rust_mut().facts.shown_folder =
            crate::qml_path::from_qml(shown).map(|shown| Location::Folder(shown).to_saved());
        let pages: Vec<serde_json::Value> = Page::ALL
            .iter()
            .map(|page| {
                serde_json::json!({
                    "title": page.title(),
                    "description": page.description(),
                    "icon": page.icon(),
                    "section": page.section(),
                    "resettable": page.resettable(),
                })
            })
            .collect();
        self.as_mut()
            .set_pages(text(&serde_json::Value::Array(pages).to_string()));
        let about = serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "settings": prefs::with(|store| store.saving()),
        });
        self.as_mut().set_about(text(&about.to_string()));
        self.as_mut().refresh();
        let thread = self.qt_thread();
        std::thread::spawn(move || {
            let facts = read_facts();
            let _ = thread.queue(move |mut model| {
                let shown = model.rust().facts.shown_folder.clone();
                model.as_mut().rust_mut().facts = Facts {
                    shown_folder: shown,
                    ..facts
                };
                model.refresh();
            });
        });
    }

    /// Builds the page shown and the toolbar's list again.
    fn refresh(mut self: Pin<&mut Self>) {
        let page = Page::from_number(*self.page()).unwrap_or(Page::General);
        let settings = prefs::settings();
        let groups = settings_form::page(page, &settings, &self.rust().facts);
        self.as_mut()
            .set_groups(text(&serde_json::to_string(&groups).unwrap_or_default()));
        let toolbar = settings.toolbar();
        let items: Vec<serde_json::Value> = toolbar
            .items
            .iter()
            .map(|(item, words)| {
                serde_json::json!({
                    "id": item.id(),
                    "name": item.name(),
                    "icon": item.icon().lucide_name(),
                    "fixed": item.is_fixed(),
                    "words": words,
                    "canShowWords": item.can_show_words(),
                })
            })
            .collect();
        self.as_mut()
            .set_toolbar(text(&serde_json::Value::Array(items).to_string()));
        let next = self.revision().wrapping_add(1);
        self.as_mut().set_revision(next);
    }

    fn choose_page(mut self: Pin<&mut Self>, page: i32) {
        if Page::from_number(page).is_some() {
            self.as_mut().set_page(page);
            self.refresh();
        }
    }

    fn set(mut self: Pin<&mut Self>, key: &QString, value: &QString) {
        let (key, value) = (key.to_string(), value.to_string());
        match key.as_str() {
            "terminal-other" => {
                self.as_mut().rust_mut().facts.editing_terminal = true;
                return self.refresh();
            }
            "terminal-kde" => self.as_mut().rust_mut().facts.editing_terminal = false,
            "make-default" => return self.make_default(),
            _ => {}
        }
        let facts = self.rust().facts.clone();
        let mut applied = Applied::Nothing;
        prefs::with(|store| {
            let change = |settings: &mut rustphin_view::settings::Settings| {
                applied = settings_form::apply(settings, &key, &value, &facts);
            };
            if settings_form::changes_default_view(&key) {
                store.update_default_view(change);
            } else {
                store.update(change);
            }
        });
        self.settled(applied);
    }

    /// Tells the windows, and the login entry when it changed.
    fn settled(self: Pin<&mut Self>, applied: Applied) {
        if let Applied::Login(on) = applied {
            std::thread::spawn(move || {
                if let Err(error) = rustphin_platform::autostart::set_for_this_program(on) {
                    crate::hub::say(
                        format!(
                            "Could not change starting at login: {error}. Check ~/.config/autostart."
                        ),
                        true,
                    );
                }
            });
        }
        if applied != Applied::Nothing {
            preferences::changed();
            crate::follow_keep_running();
        }
        self.refresh();
    }

    fn make_default(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().facts.make_default = Some(String::new());
        self.as_mut().refresh();
        let shown = self.rust().facts.shown_folder.clone();
        let thread = self.qt_thread();
        std::thread::spawn(move || {
            let facts = settings_form::make_default(shown);
            let _ = thread.queue(move |mut model| {
                model.as_mut().rust_mut().facts = facts;
                model.refresh();
            });
        });
    }

    fn reset(self: Pin<&mut Self>) {
        let page = Page::from_number(*self.page()).unwrap_or(Page::General);
        let mut applied = Applied::Nothing;
        prefs::with(|store| {
            let change = |settings: &mut rustphin_view::settings::Settings| {
                applied = settings_form::reset(settings, page);
            };
            if page == Page::Views {
                store.update_default_view(change);
            } else {
                store.update(change);
            }
        });
        self.settled(applied);
    }

    fn shortcuts(&self, search: &QString) -> QString {
        let groups: Vec<serde_json::Value> = settings_form::shortcut_groups(&search.to_string())
            .into_iter()
            .map(|(category, list)| serde_json::json!({ "category": category, "shortcuts": list }))
            .collect();
        text(&serde_json::Value::Array(groups).to_string())
    }

    fn matching(&self, query: &QString) -> QString {
        text(
            &serde_json::to_string(&settings_form::matching_pages(&query.to_string()))
                .unwrap_or_default(),
        )
    }

    fn available(&self, search: &QString) -> QString {
        let toolbar = prefs::settings().toolbar();
        let items: Vec<serde_json::Value> = available(&toolbar, &search.to_string())
            .iter()
            .map(|item| serde_json::json!({ "name": item.name(), "icon": item.icon().lucide_name() }))
            .collect();
        text(&serde_json::Value::Array(items).to_string())
    }

    /// Changes the toolbar and saves it.
    fn change_toolbar(
        self: Pin<&mut Self>,
        edit: impl FnOnce(&mut rustphin_view::toolbar_items::Toolbar),
    ) {
        let changed = prefs::update(|settings| {
            let mut toolbar = settings.toolbar();
            edit(&mut toolbar);
            settings.set_toolbar(&toolbar);
        });
        self.settled(if changed.any {
            Applied::Changed
        } else {
            Applied::Nothing
        });
    }

    fn add_item(self: Pin<&mut Self>, search: &QString, index: i32, after: i32) -> i32 {
        let toolbar = prefs::settings().toolbar();
        let Some(item) = usize::try_from(index).ok().and_then(|index| {
            available(&toolbar, &search.to_string())
                .into_iter()
                .nth(index)
        }) else {
            return -1;
        };
        let mut placed = None;
        self.change_toolbar(|toolbar| placed = toolbar.add(item, usize::try_from(after).ok()));
        placed.and_then(|at| i32::try_from(at).ok()).unwrap_or(-1)
    }

    fn remove_item(self: Pin<&mut Self>, index: i32) {
        if let Ok(index) = usize::try_from(index) {
            self.change_toolbar(|toolbar| {
                toolbar.remove(index);
            });
        }
    }

    fn shift_item(self: Pin<&mut Self>, index: i32, delta: i32) -> i32 {
        let Ok(index) = usize::try_from(index) else {
            return -1;
        };
        let mut to = index;
        self.change_toolbar(|toolbar| to = toolbar.shift(index, delta as isize));
        i32::try_from(to).unwrap_or(-1)
    }

    fn set_words(self: Pin<&mut Self>, index: i32, words: bool) {
        if let Ok(index) = usize::try_from(index) {
            self.change_toolbar(|toolbar| toolbar.set_words(index, words));
        }
    }

    fn licence(&self) -> QString {
        text(LICENCE)
    }

    fn open_folder(&self) {
        let folder = prefs::with(|store| {
            store
                .path()
                .and_then(|path| path.parent().map(ToOwned::to_owned))
        });
        if let Some(folder) = folder {
            std::thread::spawn(move || {
                let _ = std::fs::create_dir_all(&folder);
                if let Err(error) = rustphin_platform::apps::open_with_default(&folder) {
                    crate::hub::say(error.to_string(), true);
                }
            });
        }
    }
}
