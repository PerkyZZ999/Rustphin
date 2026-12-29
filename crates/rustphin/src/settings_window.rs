//! The Settings window on RUNE (W-106, W-114f, W-173f), as the Qt build's
//! `SettingsWindow.qml` draws it: a window of its own, its title row with
//! the search across every page, the pages under their headings on the left
//! (a row of tabs in a narrow window), the page shown with its groups of
//! rows, each row's words and its control, and the foot of a page with
//! settings ("Changes apply at once.", Reset). The pages and what a change
//! means are `rustphin_view::settings_form`'s; changes go through
//! `settings::set`.

use crate::widgets::Squircle;
use std::{collections::HashMap, path::PathBuf, sync::Arc};

use rune::{
    AppHandle, El, Key, KeyEvent, TextEdit, Tx, Waker, col, el, icon, row, text, text_input,
};
use rustphin_view::{
    commands::{self, Command},
    location::Location,
    metrics::{size, space},
    questions::Style,
    settings_form::{self, Control, Facts, Group, Page, Row},
};

use crate::{
    icons,
    post::{Inbox, Poster},
    service::Service,
    settings::{self, After},
    theme::Theme,
    widgets,
};

/// What the window's owner is told when it closes.
pub type Closed = Arc<dyn Fn() + Send + Sync>;
/// What carries out a change to the places panel's groups.
pub type EditGroups = Arc<dyn Fn(GroupEdit) + Send + Sync>;

mod pages;

pub use pages::{GroupEdit, GroupLine};

/// One Settings window's state.
pub struct SettingsUi {
    /// The colours and type it draws with.
    pub theme: Theme,
    /// The page shown.
    pub page: Page,
    /// The search across every page.
    pub search: TextEdit,
    /// The pages the search finds, by number.
    pub shown: Vec<usize>,
    /// What the window knows of the desktop.
    pub facts: Facts,
    /// The row whose drop-down is open.
    pub choosing: Option<&'static str>,
    /// A slider being dragged: its row and the value under the pointer.
    pub sliding: Option<(&'static str, i64)>,
    /// The text fields' editors, by row.
    pub texts: HashMap<&'static str, TextEdit>,
    /// About shows the licence.
    pub licence: bool,
    /// Toolbar: the button picked on the toolbar, and the action picked.
    pub toolbar_cursor: Option<usize>,
    pub available_cursor: Option<usize>,
    /// Toolbar: the search of the actions.
    pub actions: TextEdit,
    /// Shortcuts: the search.
    pub keys: TextEdit,
    /// Shortcuts: the command whose new key is pressed next.
    pub capturing: Option<&'static Command>,
    /// Shortcuts: why the last change to this command was refused.
    pub refused: Option<(&'static Command, String)>,
    /// Places: the panel's groups, as the window that opened Settings has
    /// them, and the names being edited.
    pub groups: Vec<GroupLine>,
    pub group_names: HashMap<usize, TextEdit>,
    edit_groups: Option<EditGroups>,
    service: Option<AppHandle<Service>>,
    closed: Closed,
    inbox: Inbox<SettingsUi>,
    own_title_bar: bool,
    titled: bool,
    revision: u64,
    /// The icons of service menus' actions and the About logo, as loaded for this window.
    icons: Option<crate::types::Icons>,
    scale: std::cell::Cell<f32>,
    _prefs_guard: Option<crate::prefs::WatchGuard>,
}

impl SettingsUi {
    /// The Settings of the window showing `shown` (its folder, for "Start
    /// in the folder shown"); `closed` is called when it closes.
    pub fn new(
        shown: Option<PathBuf>,
        service: Option<AppHandle<Service>>,
        closed: Closed,
    ) -> Self {
        let (text_size, own_title_bar) = crate::prefs::with(|store| {
            (
                store.settings().text_size(),
                store.settings().title_bar() == rustphin_view::settings::TitleBar::Rustphin,
            )
        });
        Self {
            theme: Theme::new(
                rustphin_view::settings::Theme {
                    glass: false,
                    blur_missing: false,
                },
                text_size,
            ),
            page: Page::General,
            search: TextEdit::default(),
            shown: (0..Page::ALL.len()).collect(),
            facts: Facts {
                shown_folder: shown.map(|folder| Location::Folder(folder).to_saved()),
                ..Facts::default()
            },
            choosing: None,
            sliding: None,
            texts: HashMap::new(),
            licence: false,
            toolbar_cursor: None,
            available_cursor: None,
            actions: TextEdit::default(),
            keys: TextEdit::default(),
            capturing: None,
            refused: None,
            groups: Vec::new(),
            group_names: HashMap::new(),
            edit_groups: None,
            service,
            closed,
            inbox: Inbox::new(None),
            own_title_bar,
            titled: false,
            revision: crate::prefs::revision(),
            icons: None,
            scale: std::cell::Cell::new(1.0),
            _prefs_guard: None,
        }
    }

    fn poster(&self) -> Poster<SettingsUi> {
        self.inbox.poster()
    }

    /// Reads what the desktop says, off the UI thread.
    pub fn read_facts(&self) {
        self.poster().spawn(
            "rustphin-settings-facts",
            settings_form::read_facts,
            |s, facts| {
                s.facts = Facts {
                    shown_folder: s.facts.shown_folder.take(),
                    editing_terminal: s.facts.editing_terminal,
                    ..facts
                };
            },
        );
    }

    /// Reads the service menus again, off the UI thread, so a file just
    /// added shows on the page.
    fn read_services(&self) {
        #[cfg(not(test))]
        self.poster().spawn(
            "rustphin-settings-services",
            crate::services::read,
            |_, ()| {},
        );
    }

    /// Shows page `page`.
    pub fn choose(&mut self, page: Page) {
        self.page = page;
        self.licence = false;
        self.choosing = None;
        self.capturing = None;
        self.refused = None;
        if page == Page::ContextMenu {
            self.read_services();
        }
    }

    /// The page `delta` steps away among those the search finds.
    pub fn step(&mut self, delta: isize) {
        if self.shown.is_empty() {
            return;
        }
        let at = self.shown.iter().position(|&n| Page::ALL[n] == self.page);
        let next = match at {
            Some(at) => (at as isize + delta).clamp(0, self.shown.len() as isize - 1) as usize,
            None if delta > 0 => 0,
            None => self.shown.len() - 1,
        };
        self.choose(Page::ALL[self.shown[next]]);
    }

    /// The search changed: a page it hides gives way to the first it finds.
    pub fn searched(&mut self) {
        self.shown = settings_form::matching_pages(&self.search.text);
        let current = Page::ALL.iter().position(|&page| page == self.page);
        if let Some(&first) = self.shown.first()
            && !current.is_some_and(|at| self.shown.contains(&at))
        {
            self.choose(Page::ALL[first]);
        }
    }

    /// Changes row `key` to `value`, and carries out what follows.
    pub fn set(&mut self, key: &str, value: &str) {
        self.choosing = None;
        match settings::set(key, value, &mut self.facts, self.service.as_ref()) {
            After::Redraw => {}
            After::MakeDefault => self.make_default(),
            After::Login(on) => login(on),
        }
        if key == "terminal" {
            self.texts.remove("terminal");
        }
    }

    /// Reset: the page's settings back as they first were.
    pub fn reset(&mut self) {
        if let After::Login(on) = settings::reset(self.page, self.service.as_ref()) {
            login(on);
        }
        self.texts.clear();
        self.refused = None;
    }

    /// Waits for the new key of `command`.
    pub fn capture(&mut self, command: &'static Command, tx: &mut Tx) {
        self.capturing = Some(command);
        self.refused = None;
        tx.focus(CAPTURE, true);
    }

    /// The key pressed for the command waited for: Escape leaves it as it
    /// is, Backspace alone takes its keys away, and a key it cannot have is
    /// refused with the reason, to press another.
    pub fn captured(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let Some(command) = self.capturing else {
            return false;
        };
        let Some(sequence) = crate::keys::sequence(ev) else {
            return true;
        };
        match sequence.as_str() {
            "Escape" => {
                self.capturing = None;
                self.refused = None;
            }
            "Backspace" => self.set_shortcut(command, Some(String::new())),
            _ => match commands::check(command, &sequence) {
                Ok(()) => self.set_shortcut(command, Some(sequence)),
                Err(refusal) => self.refused = Some((command, refusal.words(&sequence))),
            },
        }
        // The keyboard goes back to the button that asked.
        if self.capturing.is_none() {
            tx.focus(change_key(command), true);
        }
        true
    }

    /// Puts the keys that `command` came with back, unless another has one.
    pub fn restore_shortcut(&mut self, command: &'static Command) {
        match commands::check_default(command) {
            Ok(()) => self.set_shortcut(command, None),
            Err((refusal, key)) => {
                self.capturing = None;
                self.refused = Some((command, refusal.words(key)));
            }
        }
    }

    fn set_shortcut(&mut self, command: &'static Command, sequence: Option<String>) {
        self.capturing = None;
        self.refused = None;
        settings::set_shortcut(command.id, sequence, self.service.as_ref());
    }

    fn make_default(&mut self) {
        self.facts.make_default = Some(String::new());
        let shown = self.facts.shown_folder.clone();
        self.poster().spawn(
            "rustphin-make-default",
            move || settings_form::make_default(shown),
            |s, facts| s.facts = facts,
        );
    }

    /// The page's groups, as the settings are now.
    pub fn groups(&self) -> Vec<Group> {
        let settings = crate::prefs::with(|store| store.settings().clone());
        settings_form::page(self.page, &settings, &self.facts)
    }
}

/// Starting at login follows the setting, off the UI thread.
fn login(on: bool) {
    let spawned = std::thread::Builder::new()
        .name("rustphin-autostart".into())
        .spawn(move || {
            if let Err(error) = rustphin_platform::autostart::set_for_this_program(on) {
                eprintln!(
                    "rustphin: could not change starting at login: {error}; check ~/.config/autostart"
                );
            }
        });
    if let Err(error) = spawned {
        eprintln!("rustphin: starting at login was not changed: {error}");
    }
}

/// Opens the Settings window of the window `s`, unless it has one open.
pub fn open_window(s: &mut crate::app::Ui, page: Option<Page>) {
    if let Some(open) = &s.settings {
        if let Some(page) = page {
            open.update(move |settings: &mut SettingsUi, _| settings.choose(page));
        }
        open.open();
        return;
    }
    let poster = s.poster();
    let closed: Closed = Arc::new(move || {
        poster.post(|ui| ui.settings = None);
    });
    let poster = s.poster();
    let mut settings = SettingsUi::new(s.pane().location(), s.service(), closed);
    settings.edit_groups = Some(Arc::new(move |edit| {
        poster.post(move |ui| crate::places::edit_group(ui, edit));
    }));
    settings.groups = crate::places::group_lines(s);
    if let Some(page) = page {
        settings.page = page;
    }
    let (spec, handle) = window(key_for(s.window_key), settings);
    rune::open_window(spec);
    s.settings = Some(handle);
}

/// RUNE opens no second window of a key, so each window's Settings has its
/// own (W-203).
pub(crate) fn key_for(window: u64) -> String {
    format!("settings-{window}")
}

/// The window's own app, and its handle.
pub fn window(
    key: String,
    settings: SettingsUi,
) -> (rune::WindowSpec<SettingsUi>, AppHandle<SettingsUi>) {
    let app = app(settings);
    let handle = app.handle();
    (rune::WindowSpec::from_app(key, app), handle)
}

/// The window's app over `settings`.
fn app(settings: SettingsUi) -> rune::App<SettingsUi> {
    let own_title_bar = settings.own_title_bar;
    let spec = rune::AppSpec::<SettingsUi> {
        fonts: crate::theme::FONTS,
        families: crate::theme::FAMILIES,
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        min_size: Some((size::SETTINGS_MIN_WIDTH, size::SETTINGS_MIN_HEIGHT)),
        ..rune::AppSpec::new(
            "Rustphin",
            (size::SETTINGS_WIDTH, size::SETTINGS_HEIGHT),
            || SettingsUi::new(None, None, Arc::new(|| {})),
            view,
        )
    };
    rune::App::new(spec)
        .init(move || settings)
        .window_options({
            let mut options = rune::WindowOptions::default();
            options.borderless = own_title_bar;
            options
        })
        .on_close(|s: &mut SettingsUi, _: &mut Tx| (s.closed)())
}

/// The Settings window alone, for RUNE's own tools (`--snap`, `--tree`,
/// `--script`).
pub fn run_tools(rune_args: Vec<String>) {
    app(SettingsUi::new(None, None, Arc::new(|| {})))
        .args(rune_args)
        .run();
}

fn setup(s: &mut SettingsUi, waker: Waker) {
    s.inbox = Inbox::new(Some(waker.clone()));
    s.icons = Some(crate::types::Icons::new(waker.clone()));
    s._prefs_guard = Some(crate::prefs::watch(waker));
    s.read_facts();
    if s.page == Page::ContextMenu {
        s.read_services();
    }
}

/// Takes what the workers found and a change of the settings.
pub fn poll(s: &mut SettingsUi, _clock: f64, tx: &mut Tx) -> bool {
    if !s.titled {
        s.titled = true;
        tx.set_title("Settings \u{2014} Rustphin");
    }
    let jobs = s.inbox.take();
    let mut changed = !jobs.is_empty();
    for job in jobs {
        job(s);
    }
    let revision = crate::prefs::revision();
    if revision != s.revision {
        s.revision = revision;
        let text_size = crate::prefs::with(|store| store.settings().text_size());
        s.theme = Theme::new(
            rustphin_view::settings::Theme {
                glass: false,
                blur_missing: false,
            },
            text_size,
        );
        changed = true;
    }
    changed
}

/// Escape closes (an open drop-down first), Ctrl+F searches.
pub fn on_key(s: &mut SettingsUi, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match &ev.key {
        Key::Escape if s.choosing.is_some() => s.choosing = None,
        Key::Escape => tx.close_window(),
        Key::Command('f') | Key::Text(_) if is_find(ev) => tx.focus(SEARCH, true),
        _ => return false,
    }
    true
}

fn is_find(ev: &KeyEvent) -> bool {
    match &ev.key {
        Key::Command(c) => *c == 'f',
        Key::Text(t) => ev.mods.ctrl && t.eq_ignore_ascii_case("f"),
        _ => false,
    }
}

/// The search field's key.
pub const SEARCH: &str = "settings/search";
/// The key of the button that changes the shortcut of `command`.
pub fn change_key(command: &Command) -> String {
    format!("settings/keys/{}/change", command.id)
}

/// The key of the field that waits for a shortcut.
pub const CAPTURE: &str = "settings/keys/capture";
/// The page list's key.
pub const NAV: &str = "settings/pages";

/// The window.
pub fn view(s: &SettingsUi, cx: &mut rune::Cx<SettingsUi>) -> El {
    s.scale.set(cx.env().scale);
    crate::motion::follow_setting(cx);
    let t = &s.theme;
    widgets::focus_rings(t, cx);
    let narrow = cx
        .layout_size("settings")
        .is_some_and(|[w, _]| w < size::SETTINGS_NARROW);
    let groups = s.groups();
    let mut window = col()
        .key("settings")
        .w_full()
        .h_full()
        .fill(t.raised)
        .border(if s.own_title_bar { 1.0 } else { 0.0 }, t.border_accent)
        // The frame stays visible round what the window holds.
        .px(if s.own_title_bar { size::HAIRLINE } else { 0.0 })
        .py(if s.own_title_bar { size::HAIRLINE } else { 0.0 })
        .role("dialog")
        .label("Settings")
        .motion(crate::motion::snap())
        .hover_motion_within(crate::motion::instant(), crate::motion::hover_out())
        .child(title_row(s, narrow))
        .child(widgets::divider(t));
    let pages = navigation(s, narrow);
    let page = page_view(s, &groups);
    let body = if narrow {
        col()
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .child(pages)
            .child(widgets::divider(t))
            .child(page)
    } else {
        row()
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .child(pages)
            .child(el().w(size::HAIRLINE).h_full().fill(t.border))
            .child(page)
    };
    window = window.child(body);
    if let Some(key) = s.choosing
        && let Some([x, y, w, h]) = cx.layout(&choice_key(key))
        && let Some(row) = groups.iter().flat_map(|g| &g.rows).find(|r| r.key == key)
        && let Control::Choice { value, options } = &row.control
    {
        window = window.child(choice_list(t, key, value, options, [x, y + h, w]));
    }
    window
}

/// The title row: the name (with Rustphin's own title bar), the search,
/// Close; it moves the window.
fn title_row(s: &SettingsUi, narrow: bool) -> El {
    let t = &s.theme;
    let mut title = row()
        .key("settings/title")
        .w_full()
        .h(size::DIALOG_TITLE)
        .pl(space::LG)
        .pr(space::SM)
        .gap(space::SM)
        .center_y();
    if s.own_title_bar {
        title = title
            .window_drag()
            .child(icon(&icons::SETTINGS, size::ICON).color(t.text_muted))
            .child(
                text("Settings")
                    .font(t.title())
                    .color(t.text)
                    .grow(1.0)
                    .role("heading"),
            );
    } else {
        title = title.child(el().grow(1.0));
    }
    let width = if narrow {
        size::SETTINGS_SEARCH / 2.0 + space::LG * 2.0
    } else {
        size::SETTINGS_SEARCH
    };
    let mut search = widgets::field_box::<SettingsUi>(row(), SEARCH)
        .w(width)
        .h(size::BUTTON)
        .px(space::SM)
        .gap(space::SM)
        .center_y()
        .squircle(size::RADIUS)
        .fill(t.content)
        .border(1.0, t.border_strong)
        .focus_within_ring(2.0, -2.0, t.accent)
        .child(icon(&icons::SEARCH, size::ICON_SMALL).color(t.text_muted))
        .child(
            text_input(&s.search, t.body())
                .key(SEARCH)
                .single_line()
                .grow(1.0)
                .color(t.text)
                .placeholder("Search settings", t.text_muted)
                .label("Search settings (Ctrl+F)")
                .on_edit(|s: &mut SettingsUi| &mut s.search)
                .on_input_change(|s: &mut SettingsUi, _| s.searched())
                .on_input_key(|_: &mut SettingsUi, key: &KeyEvent, tx| {
                    let enter = key.key == Key::Enter;
                    if enter {
                        tx.focus(NAV, true);
                    }
                    enter
                }),
        );
    if !narrow && s.search.text.is_empty() {
        search = search.child(key_cap(t, "Ctrl+F"));
    }
    title = title.child(search);
    if s.own_title_bar {
        title = title.child(widgets::dialog_icon_button(
            t,
            "settings/close",
            &icons::X,
            "Close",
            "Close (Esc)",
            |_: &mut SettingsUi, tx| tx.close_window(),
        ));
    }
    title
}

/// A key as a cap: "Ctrl+F".
fn key_cap(t: &Theme, keys: &str) -> El {
    el().px(space::XS)
        .squircle(size::RADIUS_SM)
        .border(1.0, t.border)
        .child(
            text(keys.to_owned())
                .font(t.small_data())
                .color(t.text_muted),
        )
}

/// The pages: under their headings, About at the foot; a row of tabs in a
/// narrow window. The arrows move between them.
fn navigation(s: &SettingsUi, narrow: bool) -> El {
    let t = &s.theme;
    let nav = if narrow {
        row()
            .key(NAV)
            .w_full()
            .px(space::SM)
            .py(space::SM)
            .gap(space::XS)
            .scroll_x()
            .children(s.shown.iter().map(|&n| page_row(s, n, narrow)))
    } else {
        let mut list = col()
            .key(NAV)
            .w(size::SETTINGS_NAV)
            .h_full()
            .px(space::SM)
            .pt(space::MD)
            .pb(space::XS)
            .gap(space::MD);
        let mut sections: Vec<&'static str> = Vec::new();
        for page in Page::ALL {
            if !page.section().is_empty() && !sections.contains(&page.section()) {
                sections.push(page.section());
            }
        }
        for section in sections {
            let members: Vec<usize> = s
                .shown
                .iter()
                .copied()
                .filter(|&n| Page::ALL[n].section() == section && Page::ALL[n] != Page::About)
                .collect();
            if members.is_empty() {
                continue;
            }
            list = list.child(
                col()
                    .w_full()
                    .gap(2.0)
                    .child(
                        el().pl(space::SM + size::HAIRLINE * 2.0)
                            .pb(space::XS)
                            .child(text(section).font(t.small()).color(t.text_muted)),
                    )
                    .children(members.into_iter().map(|n| page_row(s, n, narrow))),
            );
        }
        if s.shown.is_empty() {
            list = list.child(
                el().pl(space::SM).child(
                    text(format!(
                        "No settings match \u{201c}{}\u{201d}. Try another word.",
                        s.search.text.trim()
                    ))
                    .font(t.small())
                    .color(t.text_muted)
                    .wrap(),
                ),
            );
        }
        list = list.child(el().grow(1.0));
        let about = Page::ALL
            .iter()
            .position(|&p| p == Page::About)
            .unwrap_or(7);
        if s.shown.contains(&about) {
            list = list
                .child(widgets::divider(t))
                .child(page_row(s, about, narrow));
        }
        list
    };
    nav.role("listbox")
        .label("Settings pages")
        .focusable(true)
        .on_key(
            |s: &mut SettingsUi, ev: &KeyEvent, _: &mut Tx| match ev.key {
                Key::Up | Key::Left => {
                    s.step(-1);
                    true
                }
                Key::Down | Key::Right => {
                    s.step(1);
                    true
                }
                _ => false,
            },
        )
}

/// One page in the list: its icon and name; the chosen one filled, with
/// the accent edge beside it (under it in a row of tabs).
fn page_row(s: &SettingsUi, number: usize, narrow: bool) -> El {
    let t = &s.theme;
    let page = Page::ALL[number];
    let chosen = page == s.page;
    let glyph = icons::by_name(page.icon()).unwrap_or(&icons::SETTINGS);
    let mut content = row()
        .grow(1.0)
        .h_full()
        .px(space::SM + size::HAIRLINE * 2.0)
        .gap(space::SM)
        .center_y()
        .child(icon(glyph, size::ICON).color(if chosen { t.accent } else { t.text_muted }))
        .child(
            text(page.title())
                .font(if chosen { t.strong() } else { t.body() })
                .color(if chosen { t.on_selection } else { t.text })
                .grow(1.0),
        );
    if page == Page::About && !narrow {
        content = content.child(
            text(env!("CARGO_PKG_VERSION"))
                .font(t.data())
                .color(if chosen { t.on_selection } else { t.text_muted }),
        );
    }
    let edge = if narrow {
        el().w_full().h(size::SELECTION_BAR)
    } else {
        el().w(size::SELECTION_BAR).h_full()
    };
    let edge = if chosen { edge.fill(t.accent) } else { edge };
    let mut out = if narrow {
        col().child(content).child(edge)
    } else {
        row().w_full().child(edge).child(content)
    };
    out = out
        .key(format!("settings/page/{}", page.title()))
        .h(size::SETTING_ROW)
        .squircle(size::RADIUS)
        .role("option")
        .label(page.title())
        .focus_selected(chosen)
        .on_press(move |s: &mut SettingsUi| s.choose(page));
    if chosen {
        out.fill(t.selection)
    } else {
        out.hover(t.hover)
    }
}

/// The page shown: its title and description, its groups, and its foot.
fn page_view(s: &SettingsUi, groups: &[Group]) -> El {
    let t = &s.theme;
    let margin = space::LG + space::SM;
    let mut column = col()
        .w_full()
        .px(margin)
        .pt(margin - space::XS)
        .pb(margin)
        .gap(space::LG + space::SM)
        .child(
            col()
                .w_full()
                .gap(space::XS)
                .child(
                    text(s.page.title())
                        .font(t.heading())
                        .color(t.text)
                        .role("heading"),
                )
                .child(
                    text(s.page.description())
                        .font(t.small())
                        .color(t.text_muted)
                        .wrap(),
                ),
        );
    for group in groups {
        column = column.child(group_view(s, group));
    }
    column = match s.page {
        Page::Toolbar => column.child(pages::toolbar(s)),
        Page::Places => column.child(pages::groups(s)),
        Page::ContextMenu => column.child(pages::service_menus(s)),
        Page::Shortcuts => column.child(pages::shortcuts(s)),
        Page::About => column.child(pages::about(s)),
        _ => column,
    };
    let mut page = col()
        .key("settings/page")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .child(
            col()
                .key(format!("settings/body/{}", s.page.title()))
                .transition(crate::motion::page())
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .child(column),
        );
    if s.page.resettable() {
        let title = s.page.title();
        page = page.child(widgets::divider(t)).child(
            row()
                .w_full()
                .h(size::SETTING_LINE)
                .pl(margin)
                .pr(space::MD)
                .gap(space::XS)
                .center_y()
                .child(icon(&icons::CHECK, size::ICON_SMALL).color(t.success))
                .child(
                    text("Changes apply at once.")
                        .font(t.small())
                        .color(t.text_muted)
                        .grow(1.0),
                )
                .child(widgets::dialog_button(
                    t,
                    "settings/reset",
                    &format!("Reset {title} to defaults"),
                    Some(&icons::ROTATE_CCW),
                    Style::Plain,
                    true,
                    |s: &mut SettingsUi, _| s.reset(),
                )),
        );
    }
    page
}

/// A group: its title and note over a panel of rows.
fn group_view(s: &SettingsUi, group: &Group) -> El {
    let t = &s.theme;
    let mut head = col().w_full();
    if !group.title.is_empty() {
        head = head.child(
            text(group.title)
                .font(t.strong())
                .color(t.text)
                .role("heading"),
        );
    }
    if !group.note.is_empty() {
        head = head.child(text(group.note).font(t.small()).color(t.text_muted).wrap());
    }
    let rows = group
        .rows
        .iter()
        .enumerate()
        .map(|(at, row)| setting_row(s, row, at == 0));
    col().w_full().gap(space::SM).child(head).child(
        col()
            .w_full()
            .squircle(size::RADIUS_LG)
            .fill(t.panel)
            .border(1.0, t.border)
            .children(rows),
    )
}

/// One setting: its words and hint on the left, its control on the right,
/// or under the words for a wide control.
fn setting_row(s: &SettingsUi, setting: &Row, first: bool) -> El {
    let t = &s.theme;
    let enabled = !matches!(setting.control, Control::Toggle { enabled: false, .. });
    let locked = matches!(
        setting.control,
        Control::Toggle {
            enabled: false,
            on: true
        }
    );
    let mut label = row().w_full().gap(space::XS).child(
        text(setting.label.clone())
            .font(t.body())
            .color(if enabled { t.text } else { t.text_muted })
            .wrap()
            .shrink(),
    );
    if locked {
        // A setting that cannot be changed says so by a lock too.
        label = label.child(icon(&icons::LOCK, size::ICON_SMALL).color(t.text_muted));
    }
    let mut words = col().grow(1.0).shrink().min_w(0.0).gap(2.0).child(label);
    if !setting.hint.is_empty() {
        words = words.child(
            text(setting.hint.clone())
                .font(t.small())
                .color(if setting.warning {
                    t.danger
                } else {
                    t.text_muted
                })
                .wrap(),
        );
    }
    let stacked = matches!(
        setting.control,
        Control::Looks { .. }
            | Control::Chips { .. }
            | Control::Columns { .. }
            | Control::Text { .. }
    );
    let control = control_view(s, setting);
    let body = if stacked {
        col().w_full().gap(space::MD).child(words).children(control)
    } else {
        row()
            .w_full()
            .gap(space::LG)
            .center_y()
            .child(words)
            .children(control)
    };
    let mut out = col().key(format!("settings/row/{}", setting.key)).w_full();
    if !first {
        out = out.child(widgets::divider(t));
    }
    let mut line = el()
        .w_full()
        .min_h(size::SETTING_LINE - size::HAIRLINE)
        .px(space::LG)
        .py(space::MD)
        .child(body);
    // A press on a switch's words turns it too (W-274).
    if let Control::Toggle { on, enabled: true } = setting.control {
        let key = setting.key;
        line = line.role("none").on_press(move |s: &mut SettingsUi| {
            s.set(key, if on { "false" } else { "true" });
        });
    }
    out.child(line)
}

/// The key of a row's drop-down button.
fn choice_key(key: &str) -> String {
    format!("settings/choice/{key}")
}

/// A row's control, if it has one.
fn control_view(s: &SettingsUi, setting: &Row) -> Option<El> {
    let t = &s.theme;
    let key = setting.key;
    let label = setting.label.clone();
    Some(match &setting.control {
        Control::Columns { listed } => column_list(t, listed),
        Control::Toggle { on, enabled } => switch(t, key, &label, &setting.hint, *on, *enabled),
        Control::Choice { value, options } => {
            let shown = options
                .iter()
                .find(|(id, _)| id == value)
                .map(|(_, words)| words.clone())
                .unwrap_or_default();
            row()
                .key(choice_key(key))
                .h(size::SETTING_CONTROL)
                .min_w(size::SLIDER)
                .px(space::SM)
                .gap(space::SM)
                .center_y()
                .squircle(size::RADIUS)
                .fill(t.content)
                .border(1.0, t.border_strong)
                .role("combobox")
                .label(label)
                .focusable(true)
                .hover(t.hover)
                .on_press(move |s: &mut SettingsUi| {
                    s.choosing = if s.choosing == Some(key) {
                        None
                    } else {
                        Some(key)
                    };
                })
                .child(
                    text(shown)
                        .font(t.body())
                        .color(t.text)
                        .grow(1.0)
                        .truncate(),
                )
                .child(icon(&icons::CHEVRON_DOWN, size::ICON_SMALL).color(t.text_muted))
        }
        Control::Segmented { value, options } => {
            let count = options.len();
            let buttons = options.iter().enumerate().map(|(at, option)| {
                let on = option.id == *value;
                let id = option.id;
                let mut content = row().grow(1.0).px(space::MD).gap(space::XS).center_y();
                if let Some(glyph) = icons::by_name(option.icon) {
                    content = content.child(icon(glyph, size::ICON_SMALL).color(if on {
                        t.on_selection
                    } else {
                        t.text_muted
                    }));
                }
                content = content.child(text(option.words.clone()).font(t.body()).color(if on {
                    t.on_selection
                } else {
                    t.text
                }));
                crate::widgets::segment(t, at, count, on, size::SETTING_CONTROL, content)
                    .key(format!("settings/segment/{key}/{id}"))
                    .role("radio")
                    .label(option.words.clone())
                    .checked(on)
                    .focusable(true)
                    .on_press(move |s: &mut SettingsUi| s.set(key, id))
            });
            crate::widgets::segments(t, buttons)
                .role("radiogroup")
                .label(label)
        }
        Control::Slider {
            value,
            min,
            max,
            step,
            steps,
            ..
        } => slider(s, key, &label, *value, *min, *max, *step, steps),
        Control::Looks { value } => {
            let tiles = ["glass", "opaque"]
                .into_iter()
                .map(|look| look_tile(t, key, look, look == *value));
            row()
                .w_full()
                .gap(space::MD)
                .role("group")
                .label(label)
                .children(tiles)
        }
        Control::Chips { chips } => {
            let chips = chips.iter().map(|chip| {
                let on = chip.on;
                let chip_key = chip.key;
                let mut out = row()
                    .key(format!("settings/chip/{chip_key}"))
                    .h(size::SETTING_CONTROL)
                    .px(space::MD)
                    .gap(space::XS)
                    .center_y()
                    .squircle(size::RADIUS)
                    .border(1.0, if on { t.selection } else { t.border_strong })
                    .role("checkbox")
                    .label(chip.words)
                    .checked(on)
                    .focusable(true)
                    .on_press(move |s: &mut SettingsUi| {
                        s.set(chip_key, if on { "false" } else { "true" });
                    });
                if on {
                    out = out
                        .fill(t.selection)
                        .child(icon(&icons::CHECK, size::ICON_SMALL).color(t.on_selection));
                } else {
                    out = out.hover(t.hover);
                }
                out.child(text(chip.words).font(t.body()).color(if on {
                    t.on_selection
                } else {
                    t.text_muted
                }))
            });
            row()
                .w_full()
                .gap(space::SM)
                .flex_wrap()
                .role("group")
                .label(label)
                .children(chips)
        }
        Control::Text { value, placeholder } => {
            let editing = s
                .texts
                .get(key)
                .cloned()
                .unwrap_or_else(|| TextEdit::new(value));
            let first = value.clone();
            widgets::field_box::<SettingsUi>(row(), format!("settings/text/{key}"))
                .w_full()
                .max_w(size::SETTING_FIELD)
                .h(size::BUTTON)
                .px(space::SM)
                .center_y()
                .squircle(size::RADIUS)
                .fill(t.content)
                .border(1.0, t.border_strong)
                .focus_within_ring(2.0, -2.0, t.accent)
                .child(
                    text_input(&editing, t.body())
                        .key(format!("settings/text/{key}"))
                        .single_line()
                        .grow(1.0)
                        .color(t.text)
                        .placeholder(placeholder.clone(), t.text_muted)
                        .label(label)
                        .on_edit(move |s: &mut SettingsUi| {
                            s.texts.entry(key).or_insert_with(|| TextEdit::new(&first))
                        })
                        .on_input_key(move |s: &mut SettingsUi, ev: &KeyEvent, _| {
                            let enter = ev.key == Key::Enter;
                            if enter {
                                let typed = s
                                    .texts
                                    .get(key)
                                    .map(|edit| edit.text.clone())
                                    .unwrap_or_default();
                                s.set(key, &typed);
                            }
                            enter
                        }),
                )
        }
        Control::Button { label: words } => widgets::dialog_button(
            t,
            format!("settings/button/{key}"),
            words,
            None,
            Style::Plain,
            true,
            move |s: &mut SettingsUi, _| s.set(key, ""),
        ),
        Control::Badge { label: words } => row()
            .gap(space::XS)
            .center_y()
            .role("group")
            .label(format!("{}: {words}", setting.label))
            .child(icon(&icons::CIRCLE_CHECK, size::ICON).color(t.success))
            .child(text(*words).font(t.strong()).color(t.success)),
        Control::Note => return None,
    })
}

/// On or off: the track filled while on, the knob at its end.
/// The details view's columns (W-188): those on in their order, each with
/// two arrows, then the others; every one with its switch.
fn column_list(t: &Theme, listed: &[(rustphin_view::columns::Column, bool)]) -> El {
    let on_count = listed.iter().filter(|(_, on)| *on).count();
    let lines = listed.iter().enumerate().map(|(at, &(column, on))| {
        let title = column.title();
        let arrow = |key: &'static str, glyph, words: String, enabled: bool| {
            let name = format!("settings/{key}/{}", column.id());
            let button = widgets::dialog_icon_button(
                t,
                name,
                glyph,
                &words,
                &words,
                move |s: &mut SettingsUi, _| {
                    if enabled {
                        s.set(key, column.id());
                    }
                },
            );
            if enabled {
                button
            } else {
                button.disabled(true).dim(0.5)
            }
        };
        let mut line = row()
            .key(format!("settings/column/{}", column.id()))
            .w_full()
            .h(size::SETTING_LINE - size::HAIRLINE)
            .gap(space::XS)
            .center_y()
            .motion(crate::motion::reflow())
            .role("listitem")
            .label(title)
            .child(
                text(title)
                    .font(t.body())
                    .color(if on { t.text } else { t.text_muted })
                    .grow(1.0),
            );
        if on {
            line = line
                .child(arrow(
                    "column-left",
                    &icons::ARROW_UP,
                    format!("Move {title} up (further left)"),
                    at > 0,
                ))
                .child(arrow(
                    "column-right",
                    &icons::ARROW_DOWN,
                    format!("Move {title} down (further right)"),
                    at + 1 < on_count,
                ));
        }
        line.child(
            el().pl(space::SM)
                .child(switch(t, column.setting(), title, "", on, true)),
        )
    });
    col()
        .w_full()
        .role("list")
        .label("Columns")
        .children(lines.collect::<Vec<_>>())
}

fn switch(t: &Theme, key: &'static str, label: &str, hint: &str, on: bool, enabled: bool) -> El {
    switch_with(
        t,
        &format!("settings/switch/{key}"),
        label,
        hint,
        on,
        enabled,
        move |s: &mut SettingsUi, on| s.set(key, if on { "true" } else { "false" }),
    )
}

/// A switch whose turning runs `toggle` with the new state.
fn switch_with(
    t: &Theme,
    key: &str,
    label: &str,
    hint: &str,
    on: bool,
    enabled: bool,
    toggle: impl Fn(&mut SettingsUi, bool) + 'static,
) -> El {
    let knob = el()
        .size(
            size::SWITCH_HEIGHT - size::HAIRLINE * 4.0,
            size::SWITCH_HEIGHT - size::HAIRLINE * 4.0,
        )
        .squircle(size::RADIUS)
        .fill(if on { t.on_button } else { t.text_muted });
    let mut track = row()
        .key(key.to_owned())
        .size(size::SWITCH_WIDTH, size::SWITCH_HEIGHT)
        .px(size::HAIRLINE * 2.0)
        .center_y()
        .squircle(size::RADIUS)
        .fill(if on { t.button_primary } else { t.track })
        .border(if on { 0.0 } else { 1.0 }, t.border_strong)
        .role("switch")
        .label(label.to_owned())
        .description(hint.to_owned())
        .checked(on)
        .disabled(!enabled);
    track = if on {
        track.justify_end().child(knob)
    } else {
        track.child(knob)
    };
    if enabled {
        track
            .focusable(true)
            .on_press(move |s: &mut SettingsUi| toggle(s, !on))
    } else {
        track.dim(0.5)
    }
}

/// A number in steps: the track, filled to the value, the knob, and the
/// value in words; dragged, or moved a step by the arrows.
#[allow(clippy::too_many_arguments)] // One slider's parts, as `Control::Slider` holds them.
fn slider(
    s: &SettingsUi,
    key: &'static str,
    label: &str,
    value: i64,
    min: i64,
    max: i64,
    step: i64,
    steps: &[String],
) -> El {
    let t = &s.theme;
    let step = step.max(1);
    let value = match s.sliding {
        Some((sliding, dragged)) if sliding == key => dragged,
        _ => value,
    };
    let span = (max - min).max(1) as f32;
    let at = ((value - min) as f32 / span).clamp(0.0, 1.0);
    let knob = size::ICON;
    let words = steps
        .get(((value - min) / step).max(0) as usize)
        .cloned()
        .unwrap_or_default();
    let value_of = move |x: f32, w: f32| {
        let fraction = ((x - knob / 2.0) / (w - knob).max(1.0)).clamp(0.0, 1.0);
        let raw = min as f32 + fraction * (max - min) as f32;
        (min + ((raw - min as f32) / step as f32).round() as i64 * step).clamp(min, max)
    };
    let bar = el()
        .key(format!("settings/slider/{key}"))
        .w(size::SLIDER)
        .h(size::TARGET_MIN)
        .role("slider")
        .label(label.to_owned())
        .description(words.clone())
        .focusable(true)
        .on_drag(move |s: &mut SettingsUi, drag, _| {
            let dragged = value_of(drag.x, drag.w);
            match drag.phase {
                rune::Phase::Up => {
                    s.sliding = None;
                    if !drag.cancelled() {
                        s.set(key, &dragged.to_string());
                    }
                }
                _ => s.sliding = Some((key, dragged)),
            }
        })
        .on_key(move |s: &mut SettingsUi, ev: &KeyEvent, _: &mut Tx| {
            let delta = match ev.key {
                Key::Left | Key::Down => -step,
                Key::Right | Key::Up => step,
                _ => return false,
            };
            let next = (value + delta).clamp(min, max);
            if next != value {
                s.set(key, &next.to_string());
            }
            true
        })
        .child(
            el().absolute(0.0, (size::TARGET_MIN - space::XS) / 2.0)
                .w(size::SLIDER)
                .h(space::XS)
                .squircle(size::RADIUS)
                .fill(t.track)
                .child(
                    el().h_full()
                        .w_frac(at)
                        .squircle(size::RADIUS)
                        .fill(t.button_primary),
                ),
        )
        .child(
            el().absolute(at * (size::SLIDER - knob), (size::TARGET_MIN - knob) / 2.0)
                .size(knob, knob)
                .squircle(size::RADIUS)
                .fill(if s.sliding.is_some() {
                    t.on_selection
                } else {
                    t.text
                }),
        );
    row().gap(space::MD).center_y().child(bar).child(
        el().w(size::SLIDER_VALUE)
            .h(size::SETTING_CONTROL - space::XS)
            .center()
            .squircle(size::RADIUS)
            .fill(t.content)
            .border(1.0, t.border)
            .child(text(words).font(t.data()).color(t.text)),
    )
}

/// A drawing of a look, glass or opaque, chosen by a press.
fn look_tile(t: &Theme, key: &'static str, look: &'static str, chosen: bool) -> El {
    let glass = look == "glass";
    let words = if glass { "Glass" } else { "Opaque" };
    let window = col()
        .absolute(space::SM, space::SM)
        .w_frac(0.8)
        .h(size::LOOK_TILE)
        .squircle(size::RADIUS)
        .fill(t.raised)
        .border(1.0, t.border_strong)
        .opacity(if glass { 0.72 } else { 1.0 })
        .child(
            row()
                .h_full()
                .child(el().w_frac(0.25).h_full().fill(t.border))
                .child(col().px(space::SM).py(space::SM).gap(space::XS).children(
                    [0.6f32, 0.4, 0.5].map(|part| {
                        el().w(size::LOOK_TILE * 2.0 * part)
                            .h(space::XS)
                            .squircle(size::RADIUS)
                            .fill(t.border_strong)
                    }),
                )),
        );
    let drawing = el()
        .w_full()
        .h(size::LOOK_TILE)
        .squircle(size::RADIUS)
        .fill(t.track)
        .clip_rounded(size::RADIUS)
        // The desktop's wallpaper behind the window.
        .child(
            row()
                .absolute(0.0, space::MD)
                .w_full()
                .h(size::LOOK_TILE)
                .child(el().w_frac(0.5))
                .child(
                    el().w_frac(0.5)
                        .h_full()
                        .squircle(size::RADIUS)
                        .fill(t.button_primary),
                ),
        )
        .child(window);
    let mut tile = col()
        .key(format!("settings/look/{look}"))
        .grow(1.0)
        .px(space::SM)
        .py(space::SM)
        .gap(space::SM)
        .squircle(size::RADIUS)
        .border(1.0, t.border_strong)
        // The chosen look's outline: one element that glides between the
        // tiles (W-174g).
        .children(chosen.then(|| {
            el().key("settings/look/outline")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .squircle(size::RADIUS)
                .border(2.0, t.accent)
                .matched("settings/look/chosen")
                .motion(crate::motion::snap())
                .inert()
        }))
        .role("radio")
        .label(words)
        .checked(chosen)
        .focusable(true)
        .hover(t.hover)
        .on_press(move |s: &mut SettingsUi| s.set(key, look))
        .child(drawing);
    let mut caption = row()
        .w_full()
        .center_y()
        .child(text(words).font(t.body()).color(t.text).grow(1.0));
    if chosen {
        caption = caption.child(icon(&icons::CHECK, size::ICON_SMALL).color(t.accent));
    }
    tile = tile.child(caption);
    tile
}

/// An open drop-down's choices under its button (`at`: left, top, width).
fn choice_list(
    t: &Theme,
    key: &'static str,
    value: &str,
    options: &[(String, String)],
    at: [f32; 3],
) -> El {
    let rows = options.iter().map(|(id, words)| {
        let chosen = id == value;
        let id = id.clone();
        let mut line = row()
            .key(format!("settings/option/{key}/{id}"))
            .w_full()
            .h(size::CONTROL)
            .px(space::MD)
            .gap(space::SM)
            .center_y()
            .role("option")
            .label(words.clone())
            .checked(chosen)
            .hover(t.hover)
            .on_press(move |s: &mut SettingsUi| s.set(key, &id))
            .child(text(words.clone()).font(t.body()).color(t.text).grow(1.0));
        if chosen {
            line = line
                .fill(t.selection)
                .child(icon(&icons::CHECK, size::ICON_SMALL).color(t.accent));
        }
        line
    });
    let [x, y, w] = at;
    widgets::surface(t, "settings/choices", col().w_full().children(rows))
        .absolute(x - widgets::HALO, y)
        .w(w + 2.0 * widgets::HALO)
        .role("listbox")
        .transition(crate::motion::menu())
        .modal(true, |s: &mut SettingsUi| s.choosing = None)
}

#[cfg(test)]
mod tests;
