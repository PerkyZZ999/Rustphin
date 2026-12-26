//! Settings on RUNE (W-106, W-114f, W-173f): a change made in the Settings
//! window goes through the shared store (`prefs`), as the Qt app's
//! `settings.rs` sends it: a change to the default view through the store's
//! view epoch, starting at login through the autostart entry, keep-running
//! to the service; then every window takes it up (`prefs::changed`). The
//! pages and what a change means are `rustphin_view::settings_form`'s.

use rustphin_view::settings_form::{self, Applied, Facts, Page};

use crate::service::Service;

/// What the window does after a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum After {
    /// Draw the page again.
    Redraw,
    /// Make Rustphin the default file manager, off the UI thread.
    MakeDefault,
    /// Change starting at login (`true`: start), off the UI thread.
    Login(bool),
}

/// Changes row `key` to `value`; `facts` are the window's, the service is
/// told when keep-running may have changed.
pub fn set(
    key: &str,
    value: &str,
    facts: &mut Facts,
    service: Option<&rune::AppHandle<Service>>,
) -> After {
    match key {
        "terminal-other" => {
            facts.editing_terminal = true;
            return After::Redraw;
        }
        "terminal-kde" => facts.editing_terminal = false,
        "make-default" => return After::MakeDefault,
        _ => {}
    }
    let applied = crate::prefs::with(|store| {
        let mut applied = Applied::Nothing;
        let change = |settings: &mut rustphin_view::settings::Settings| {
            applied = settings_form::apply(settings, key, value, facts);
        };
        if settings_form::changes_default_view(key) {
            store.update_default_view(change);
        } else {
            store.update(change);
        }
        applied
    });
    settled(applied, service)
}

/// Reset `page` to its defaults.
pub fn reset(page: Page, service: Option<&rune::AppHandle<Service>>) -> After {
    let applied = crate::prefs::with(|store| {
        let mut applied = Applied::Nothing;
        let change = |settings: &mut rustphin_view::settings::Settings| {
            applied = settings_form::reset(settings, page);
        };
        if page == Page::Views {
            store.update_default_view(change);
        } else {
            store.update(change);
        }
        applied
    });
    settled(applied, service)
}

/// Switches the service menus' action `id` on or off.
pub fn show_service(id: &str, shown: bool, service: Option<&rune::AppHandle<Service>>) {
    let changed =
        crate::prefs::with(|store| store.update(|settings| settings.set_service_shown(id, shown)));
    settled(
        if changed.any {
            Applied::Changed
        } else {
            Applied::Nothing
        },
        service,
    );
}

/// Gives the command `id` the key `sequence`, empty for none; `None` puts
/// its own keys back.
pub fn set_shortcut(
    id: &str,
    sequence: Option<String>,
    service: Option<&rune::AppHandle<Service>>,
) {
    let changed =
        crate::prefs::with(|store| store.update(|settings| settings.set_shortcut(id, sequence)));
    settled(
        if changed.any {
            Applied::Changed
        } else {
            Applied::Nothing
        },
        service,
    );
}

/// Changes the toolbar's items with `edit` and saves them.
pub fn change_toolbar(
    edit: impl FnOnce(&mut rustphin_view::toolbar_items::Toolbar),
    service: Option<&rune::AppHandle<Service>>,
) {
    let changed = crate::prefs::with(|store| {
        store.update(|settings| {
            let mut toolbar = settings.toolbar();
            edit(&mut toolbar);
            settings.set_toolbar(&toolbar);
        })
    });
    settled(
        if changed.any {
            Applied::Changed
        } else {
            Applied::Nothing
        },
        service,
    );
}

/// Tells every window and the service of a change.
fn settled(applied: Applied, service: Option<&rune::AppHandle<Service>>) -> After {
    if applied != Applied::Nothing {
        crate::prefs::changed();
        if let Some(service) = service {
            service.update(|service: &mut Service, _| service.follow_keep_running());
        }
    }
    match applied {
        Applied::Login(on) => After::Login(on),
        _ => After::Redraw,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use rustphin_view::preferences::{Loaded, Store};

    use super::*;

    #[test]
    fn a_change_is_saved_bumps_the_revision_and_the_buttons_ask() {
        crate::prefs::install(Store::new(Loaded::default()));
        let mut facts = Facts::default();
        let before = crate::prefs::revision();
        assert_eq!(set("ask-trash", "true", &mut facts, None), After::Redraw);
        assert!(crate::prefs::with(|store| store
            .settings()
            .confirmations()
            .trash));
        assert_ne!(crate::prefs::revision(), before, "the windows are told");
        let now = crate::prefs::revision();
        set("ask-trash", "true", &mut facts, None);
        assert_eq!(crate::prefs::revision(), now, "no change, nothing told");
        assert_eq!(
            set("make-default", "", &mut facts, None),
            After::MakeDefault
        );
        assert_eq!(set("terminal-other", "", &mut facts, None), After::Redraw);
        assert!(facts.editing_terminal);
        assert_eq!(
            set("start-at-login", "true", &mut facts, None),
            After::Login(true)
        );
        let epoch = crate::prefs::with(|store| store.view_epoch());
        set("view-mode", "icons", &mut facts, None);
        assert_ne!(
            crate::prefs::with(|store| store.view_epoch()),
            epoch,
            "the default view's change goes through its epoch"
        );
        reset(Page::Confirmations, None);
        assert!(
            !crate::prefs::with(|store| store.settings().confirmations().trash),
            "back to Dolphin's default: no question"
        );
    }
}
