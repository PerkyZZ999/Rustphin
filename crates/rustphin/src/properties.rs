//! An entry's Properties window on RUNE (W-170, W-173f), as the Qt build's
//! `PropertiesWindow.qml` shows it: a window of its own for each entry, its
//! title row when Rustphin draws the frame, the tabs (General, Permissions,
//! Checksums, Details: `rustphin_view::properties_window::tabs`), the tab's
//! page, and a footer with what waits for Apply. The entry's state and
//! everything shown are `rustphin_view::properties_entry`'s; this module
//! reads the entry, measures a folder and calculates checksums on threads of
//! their own, and draws.

use crate::widgets::Squircle;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use jiff::tz::TimeZone;
use rune::{Color, El, Key, KeyEvent, TextEdit, Tx, Waker, col, el, icon, row, text, text_input};
use rustphin_core::display_name;
use rustphin_platform::{
    checksum,
    properties::{self, Kind},
};
use rustphin_view::{
    metrics::{size, space},
    properties::{icon_subject, type_label},
    properties_entry::{Calculation, EntryProperties, OpensWith, Read, SumState, View},
    properties_window::Row,
    questions::Style,
};

use crate::{
    app::Ui,
    icons,
    post::{Inbox, Poster},
    theme::Theme,
    widgets,
};

/// How often a measurement or a calculation shows its progress.
const TICK: Duration = Duration::from_millis(250);

/// What shows the folder holding the entry, with the entry selected: the
/// window Properties was opened from.
pub type Reveal = Arc<dyn Fn(PathBuf, Vec<u8>) + Send + Sync>;
/// What is done with the entry, in the window that opened Properties.
pub type ChangeApp = Arc<dyn Fn(PathBuf) + Send + Sync>;

/// What the window knows of the entry.
enum Entry {
    /// Being read.
    Reading,
    /// It could not be read: why.
    Failed(String),
    /// Read.
    Read(Box<Shown>),
}

/// A read entry and how its header draws it.
struct Shown {
    entry: EntryProperties,
    /// The type shown: "PNG image".
    kind: String,
    /// The outline icon when the theme has none.
    glyph: &'static rune::Icon,
    /// The type's icon from the theme.
    theme_icon: Option<PathBuf>,
    /// A picture's thumbnail.
    thumbnail: Option<PathBuf>,
}

/// An open drop-down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choosing {
    /// What a class of users (0 owner, 1 group, 2 others) may do.
    Access(u8),
    /// The group.
    Group,
}

/// One Properties window's state.
pub struct Props {
    /// The colours and type it draws with.
    pub theme: Theme,
    path: PathBuf,
    /// The entry's name.
    pub title: String,
    entry: Entry,
    /// The tab shown.
    pub tab: usize,
    /// Advanced shows the Read/Write/Run grid.
    pub advanced: bool,
    /// "Check a download"'s field.
    pub expected: TextEdit,
    /// The drop-down open.
    pub choosing: Option<Choosing>,
    reveal: Reveal,
    /// Change…: the window that opened Properties chooses the type's
    /// default application.
    // shortcut: the chooser opens over that window, not over Properties;
    // move it here if the maintainer finds it confusing.
    pub change_app: ChangeApp,
    /// KDE's helper, when the window that opened it acts as administrator:
    /// the entry is read and changed with its rights.
    pub admin: Option<Arc<rustphin_platform::admin::AdminHelper>>,
    /// The window that opened it, when that window acted as administrator:
    /// Apply runs as root only while it still does.
    pub admin_window: Option<u64>,
    inbox: Inbox<Props>,
    icons: Option<crate::types::Icons>,
    /// The view was built with the desktop's types read.
    types_drawn: bool,
    scale: std::cell::Cell<f32>,
    zone: TimeZone,
    own_title_bar: bool,
    /// Whether the window's title was given.
    titled: bool,
}

/// What the worker read besides the entry's facts.
struct Gathered {
    target_is_folder: bool,
    picture: Option<properties::Picture>,
    thumbnail: Option<PathBuf>,
    groups: Vec<properties::Group>,
}

impl Props {
    /// The Properties of `path`; `reveal` shows it in its folder.
    pub fn new(path: PathBuf, reveal: Reveal) -> Self {
        let text_size = crate::prefs::with(|store| store.settings().text_size());
        let own_title_bar = crate::prefs::with(|store| store.settings().title_bar())
            == rustphin_view::settings::TitleBar::Rustphin;
        let title = path
            .file_name()
            .map(|name| display_name(name.as_encoded_bytes()).into_owned())
            .unwrap_or_else(|| "Properties".to_owned());
        Self {
            theme: Theme::new(
                rustphin_view::settings::Theme {
                    glass: false,
                    blur_missing: false,
                },
                text_size,
            ),
            path,
            title,
            entry: Entry::Reading,
            tab: 0,
            advanced: false,
            expected: TextEdit::default(),
            choosing: None,
            reveal,
            change_app: Arc::new(|_| {}),
            admin: None,
            admin_window: None,
            inbox: Inbox::new(None),
            icons: None,
            types_drawn: false,
            scale: std::cell::Cell::new(1.0),
            zone: TimeZone::system(),
            own_title_bar,
            titled: false,
        }
    }

    /// Starts reading the entry: in `setup` for a window, at once in tests;
    /// everything that touches the disk is read on the worker.
    pub fn start(&mut self) {
        let path = self.path.clone();
        let helper = self.admin.clone();
        self.poster().spawn(
            "rustphin-properties",
            move || {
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
                let picture = file.then(|| properties::picture(&path)).flatten();
                // The cached thumbnail, read here too: never on the UI thread.
                let thumbnail = file
                    .then(|| {
                        rustphin_platform::thumbnails::ThumbnailCache::for_user().and_then(
                            |cache| {
                                cache.get(
                                    &path,
                                    rustphin_platform::thumbnails::ThumbSize::for_edge(96),
                                )
                            },
                        )
                    })
                    .flatten();
                let read = Gathered {
                    target_is_folder,
                    picture,
                    thumbnail,
                    groups: properties::user_groups(),
                };
                (facts, read)
            },
            |props, (facts, read)| props.read(facts, read),
        );
    }

    fn poster(&self) -> Poster<Props> {
        self.inbox.poster()
    }

    fn read(&mut self, facts: std::io::Result<properties::Facts>, read: Gathered) {
        let Gathered {
            target_is_folder,
            picture,
            thumbnail,
            groups,
        } = read;
        let facts = match facts {
            Ok(facts) => facts,
            Err(error) => {
                self.entry = Entry::Failed(format!(
                    "Could not read this item: {error}. Close and try again."
                ));
                return;
            }
        };
        let (name, directory) = icon_subject(&self.path, &facts, target_is_folder);
        let types = crate::types::get();
        let (mime, description, theme_icon) =
            types.map_or((String::new(), String::new(), None), |types| {
                let mime = types.mime(name, directory).to_owned();
                let description = types.description(&mime).to_string();
                let theme_icon = types.icon_path(&mime, directory, size::ICON_HEADER as u32);
                (mime, description, theme_icon)
            });
        let image = mime.starts_with("image/");
        let glyph = if directory {
            &icons::FOLDER
        } else if image {
            &icons::IMAGE
        } else {
            &icons::FILE
        };
        let thumbnail = thumbnail.filter(|_| image);
        let kind = type_label(&facts, &description);
        let entry = EntryProperties::new(
            self.path.clone(),
            Read {
                facts,
                folder: directory,
                mime,
                kind: kind.clone(),
                picture,
                groups,
            },
        );
        if let Some((path, cancel, seen)) = entry.to_measure() {
            self.poster().spawn(
                "rustphin-folder-size",
                move || properties::folder_size(&path, &cancel, &seen),
                |props, measured| {
                    props.change(|entry| entry.measured(measured));
                },
            );
        }
        self.entry = Entry::Read(Box::new(Shown {
            entry,
            kind,
            glyph,
            theme_icon,
            thumbnail,
        }));
    }

    /// The entry's Properties, once read.
    pub fn entry(&self) -> Option<&EntryProperties> {
        match &self.entry {
            Entry::Read(shown) => Some(&shown.entry),
            _ => None,
        }
    }

    /// Changes the entry's Properties, once read.
    fn change<R>(&mut self, change: impl FnOnce(&mut EntryProperties) -> R) -> Option<R> {
        match &mut self.entry {
            Entry::Read(shown) => Some(change(&mut shown.entry)),
            _ => None,
        }
    }

    /// Everything shown, once read.
    pub fn view(&self) -> Option<View> {
        let entry = self.entry()?;
        let opens_with = crate::types::get().and_then(|types| {
            let app = types.applications(entry.mime()).into_iter().next()?;
            let icon = types
                .app_icon(&app.id)
                .map(|icon| icon.to_string_lossy().into_owned());
            Some(OpensWith {
                name: app.name,
                icon: icon.unwrap_or_default(),
            })
        });
        Some(entry.view(opens_with, &self.zone))
    }

    /// Calculates the checksum `started` on a thread of its own.
    fn run(&self, started: Option<Calculation>) {
        let Some(Calculation {
            at,
            algorithm,
            done,
            stop,
        }) = started
        else {
            return;
        };
        let path = self.path.clone();
        self.poster().spawn(
            "rustphin-checksum",
            move || checksum::calculate(&path, algorithm, &stop, &done),
            move |props, result| {
                props.change(|entry| entry.calculated(at, result));
            },
        );
    }

    /// Calculate (or Try again) on the checksum at `at`.
    pub fn calculate(&mut self, at: usize) {
        let started = self.change(|entry| entry.calculate(at)).flatten();
        self.run(started);
    }

    /// The "Check a download" field changed.
    pub fn pasted(&mut self) {
        let text = self.expected.text.clone();
        let started = self.change(|entry| entry.paste(&text)).flatten();
        self.run(started);
    }

    /// Whether Apply runs as root: only while the window that opened this
    /// one still acts as administrator.
    fn runs_as_administrator(&self) -> bool {
        self.admin_window.is_some_and(crate::admin::active)
    }

    /// Apply: the changes go to the operation engine (D-011).
    pub fn apply(&mut self) {
        let requests = self.change(EntryProperties::apply).unwrap_or_default();
        let admin = self.runs_as_administrator();
        for request in requests {
            crate::hub::start(request, admin);
        }
    }

    /// The tabs the entry has.
    fn tab_count(&self) -> usize {
        self.view().map_or(0, |view| view.tabs.len())
    }

    /// Ctrl+Tab, Ctrl+Shift+Tab: the next or the previous tab.
    pub fn step(&mut self, delta: isize) {
        let count = self.tab_count();
        if count > 0 {
            self.tab = (self.tab as isize + delta).rem_euclid(count as isize) as usize;
        }
    }

    /// The window closes: what is measured or calculated stops.
    pub fn closing(&mut self) {
        self.change(EntryProperties::close);
    }

    /// Runs what workers posted; true when anything changed.
    pub fn take_posts(&mut self) -> bool {
        let jobs = self.inbox.take();
        let posted = !jobs.is_empty();
        for job in jobs {
            job(self);
        }
        posted
    }
}

/// Opens the Properties of `path` in a window of its own, beside `s`'s;
/// test windows only note it.
pub fn open(s: &mut Ui, path: PathBuf) {
    crate::launch::launch(s, crate::launch::Launch::Properties(path));
}

/// Opens the Properties of `path` in a window of its own, beside the window
/// `s`, which closes it when it closes itself.
pub fn open_window(s: &mut Ui, path: PathBuf) {
    let poster = s.poster();
    let reveal: Reveal = Arc::new(move |folder, name| {
        poster.post(move |ui| reveal_in(ui, folder, name));
    });
    let mut props = Props::new(path.clone(), reveal);
    props.admin = crate::admin::helper(s.admin_window());
    props.admin_window = props.admin.is_some().then(|| s.admin_window());
    let poster = s.poster();
    props.change_app = Arc::new(move |path| {
        poster.post(move |ui| crate::chooser::open(ui, path, true));
    });
    let app = app(props);
    let handle = app.handle();
    let spec = rune::WindowSpec::from_app(key_for(s.window_key, &path), app);
    rune::open_window(spec);
    s.properties.push(handle);
}

/// RUNE opens no second window of a key: one for each window and path, the
/// path as bytes tell it apart, not as it reads (W-203).
pub(crate) fn key_for(window: u64, path: &std::path::Path) -> String {
    format!("properties-{window}-{path:?}")
}

/// Show in its folder: the active pane opens `folder` with `name` selected.
pub fn reveal_in(s: &mut Ui, folder: PathBuf, name: Vec<u8>) {
    // As the Qt pane's `reveal`: at once when the folder is shown in full,
    // else once it is.
    let pane = s.pane_mut();
    let shown = pane
        .snapshot()
        .filter(|snapshot| snapshot.path() == folder.as_path() && !snapshot.is_loading())
        .cloned();
    match shown {
        Some(snapshot) => {
            let names = [name];
            rustphin_view::pane::select_names(pane.state_mut().selection_mut(), &snapshot, &names);
            let [name] = names;
            pane.scroll_to(name);
        }
        None => {
            pane.open(folder);
            pane.state_mut().select_on_arrival(vec![name]);
        }
    }
}

/// The window's app over `props`.
fn app(props: Props) -> rune::App<Props> {
    let own_title_bar = props.own_title_bar;
    let spec = rune::AppSpec::<Props> {
        fonts: crate::theme::FONTS,
        families: crate::theme::FAMILIES,
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        min_size: Some((size::PROPERTIES_MIN_WIDTH, size::PROPERTIES_MIN_HEIGHT)),
        ..rune::AppSpec::new(
            "Rustphin",
            (size::PROPERTIES_WIDTH, size::PROPERTIES_HEIGHT),
            || Props::new(PathBuf::from("/"), Arc::new(|_, _| {})),
            view,
        )
    };
    rune::App::new(spec)
        .init(move || props)
        .window_options({
            let mut options = rune::WindowOptions::default();
            options.borderless = own_title_bar;
            options
        })
        .on_close(|props: &mut Props, _: &mut Tx| props.closing())
}

/// The Properties of `path` alone, for RUNE's own tools (`--snap`,
/// `--tree`, `--script`).
pub fn run_tools(path: PathBuf, rune_args: Vec<String>) {
    app(Props::new(path, Arc::new(|_, _| {})))
        .args(rune_args)
        .run();
}

fn setup(s: &mut Props, waker: Waker) {
    s.inbox = Inbox::new(Some(waker.clone()));
    s.icons = Some(crate::types::Icons::new(waker.clone()));
    crate::types::load(waker);
    s.start();
}

/// Takes what the workers found; while something is measured or
/// calculated, shows its progress every [`TICK`].
pub fn poll(s: &mut Props, _clock: f64, tx: &mut Tx) -> bool {
    if !s.titled {
        s.titled = true;
        tx.set_title(format!("{} \u{2014} Properties", s.title));
    }
    let posted = s.take_posts();
    let typed = crate::types::arrived(&mut s.types_drawn);
    let busy = s.entry().is_some_and(EntryProperties::busy);
    if busy {
        tx.wake_after(TICK);
    }
    posted || typed || busy
}

/// The window's keys: Escape closes (or the drop-down), Enter applies,
/// Ctrl+Tab and Ctrl+Shift+Tab move between the tabs.
pub fn on_key(s: &mut Props, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match &ev.key {
        Key::Escape if s.choosing.is_some() => s.choosing = None,
        Key::Escape => tx.close_window(),
        Key::Enter => s.apply(),
        Key::Tab if ev.mods.ctrl => s.step(if ev.mods.shift { -1 } else { 1 }),
        _ => return false,
    }
    true
}

/// The window.
pub fn view(s: &Props, cx: &mut rune::Cx<Props>) -> El {
    crate::motion::follow_setting(cx);
    let t = &s.theme;
    widgets::focus_rings(t, cx);
    s.scale.set(cx.env().scale);
    let shown = s.view();
    let mut window = col()
        .key("properties")
        .w_full()
        .h_full()
        .fill(t.raised)
        .border(if s.own_title_bar { 1.0 } else { 0.0 }, t.border_accent)
        // The frame stays visible round what the window holds.
        .px(if s.own_title_bar { size::HAIRLINE } else { 0.0 })
        .py(if s.own_title_bar { size::HAIRLINE } else { 0.0 })
        .role("dialog")
        .label(format!("{} \u{2014} Properties", s.title))
        .motion(crate::motion::snap())
        .hover_motion_within(crate::motion::instant(), crate::motion::hover_out());
    if s.own_title_bar {
        window = window.child(title_row(s));
    }
    if let Some(view) = &shown {
        window = window.child(tab_strip(s, view));
    }
    window = window.child(widgets::divider(t));
    let mut page = col()
        // Each tab its own page, so a tab change cross-fades (W-174g).
        .key(format!("properties/page/{}", s.tab))
        .transition(crate::motion::page())
        .w_full()
        .px(space::LG)
        .py(space::LG)
        .gap(space::LG);
    match (&s.entry, &shown) {
        (Entry::Reading, _) => {
            page = page.child(words(t, "Reading properties\u{2026}").color(t.text_muted));
        }
        (Entry::Failed(why), _) => {
            page = page.child(words(t, why).color(t.danger).role("alert"));
        }
        (Entry::Read(entry), Some(view)) => {
            let tab = view.tabs.get(s.tab).map_or("", |tab| tab.id.as_str());
            page = match tab {
                "Permissions" => permissions_page(s, view, page),
                "Checksums" => checksums_page(s, view, page),
                "Details" => view.details.iter().fold(page, |page, section| {
                    page.child(fact_section(t, &section.title, &section.rows))
                }),
                _ => general_page(s, entry, view, page),
            };
        }
        (Entry::Read(_), None) => {}
    }
    window = window
        .child(
            col()
                .key("properties/body")
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .child(page),
        )
        .child(footer(s, shown.as_ref()));
    if let (Some(choosing), Some(view)) = (s.choosing, &shown) {
        let key = choice_key(choosing);
        if let Some([x, y, w, h]) = cx.layout(&key) {
            window = window.child(choice_list(t, choosing, view, [x, y + h, w]));
        }
    }
    window
}

/// The title row, when Rustphin draws the frame: the entry's icon and name,
/// and Close; it moves the window.
fn title_row(s: &Props) -> El {
    let t = &s.theme;
    let glyph = match &s.entry {
        Entry::Read(shown) => shown.glyph,
        _ => &icons::FILE,
    };
    row()
        .key("properties/title")
        .w_full()
        .h(size::DIALOG_TITLE)
        .pl(space::LG)
        .pr(space::SM)
        .gap(space::SM)
        .center_y()
        .window_drag()
        .child(icon(glyph, size::ICON).color(t.text_muted))
        .child(
            text(format!("{} \u{2014} Properties", s.title))
                .font(t.title())
                .color(t.text)
                .truncate_middle()
                .grow(1.0)
                .shrink()
                .role("heading"),
        )
        .child(widgets::dialog_icon_button(
            t,
            "properties/close-x",
            &icons::X,
            "Close",
            "Close (Esc)",
            |_: &mut Props, tx| tx.close_window(),
        ))
}

/// The tabs: icon and name; the current one brighter and heavier, with the
/// accent edge under it (not colour alone).
fn tab_strip(s: &Props, view: &View) -> El {
    let t = &s.theme;
    let tabs = view.tabs.iter().enumerate().map(|(at, tab)| {
        let current = at == s.tab;
        let ink = if current { t.text } else { t.text_muted };
        let glyph = icons::by_name(tab.icon).unwrap_or(&icons::INFO);
        let mut button = col()
            .key(format!("properties/tab/{}", tab.id))
            .h(size::BUTTON + space::XS)
            .role("tab")
            .label(tab.label)
            .checked(current)
            .focusable(true)
            .on_press(move |s: &mut Props| s.tab = at)
            .child(
                row()
                    .grow(1.0)
                    .px(space::MD)
                    .gap(space::SM)
                    .center_y()
                    .child(icon(glyph, size::ICON).color(ink))
                    .child(
                        text(tab.label)
                            .font(if current { t.strong() } else { t.body() })
                            .color(ink),
                    ),
            );
        button = if current {
            button.child(el().w_full().h(size::SELECTION_BAR).fill(t.accent))
        } else {
            button
                .hover(t.hover)
                .child(el().w_full().h(size::SELECTION_BAR))
        };
        button
    });
    row()
        .key("properties/tabs")
        .w_full()
        .px(space::LG)
        .role("tablist")
        .children(tabs)
}

fn words(t: &Theme, words: &str) -> El {
    text(words.to_owned()).font(t.body()).color(t.text).wrap()
}

fn data(t: &Theme, words: &str) -> El {
    text(words.to_owned()).font(t.data()).color(t.text)
}

/// One line of a section: a label in its column (with a quieter second line
/// under it), then the line's content; a hairline above all but the first.
fn line(t: &Theme, first: bool, label: &str, sublabel: &str, content: Vec<El>) -> El {
    let mut out = col().w_full();
    if !first {
        out = out.child(widgets::divider(t));
    }
    let mut body = row()
        .w_full()
        .min_h(size::SETTING_LINE - size::HAIRLINE - 2.0 * space::SM)
        .px(space::MD)
        .py(space::SM)
        .gap(space::MD)
        .center_y();
    if !label.is_empty() {
        let mut labels = col().w(size::PROPERTIES_ROW_LABEL).child(
            text(label.to_owned())
                .font(t.body())
                .color(t.text_muted)
                .wrap(),
        );
        if !sublabel.is_empty() {
            labels = labels.child(
                text(sublabel.to_owned())
                    .font(t.small())
                    .color(t.text_muted)
                    .truncate(),
            );
        }
        body = body.child(labels);
    }
    out.child(
        body.child(
            row()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(space::SM)
                .center_y()
                .children(content),
        ),
    )
}

/// A label and a value, with an optional quieter aside.
fn fact(t: &Theme, first: bool, row: &Row) -> El {
    let mut content = vec![if row.data {
        data(t, &row.value).truncate_middle().shrink()
    } else {
        text(row.value.clone())
            .font(t.body())
            .color(t.text)
            .truncate()
            .shrink()
    }];
    if !row.aside.is_empty() {
        content.push(
            text(row.aside.clone())
                .font(t.data())
                .color(t.text_muted)
                .truncate(),
        );
    }
    line(t, first, &row.label, "", content)
}

fn fact_section(t: &Theme, title: &str, rows: &[Row]) -> El {
    let lines = rows
        .iter()
        .enumerate()
        .map(|(at, row)| fact(t, at == 0, row))
        .collect();
    let labels: Vec<&str> = rows.iter().map(|row| row.label.as_str()).collect();
    let title = rustphin_view::properties_window::section_title(title, &labels);
    widgets::section(t, title, "", true, lines)
}

/// General: the header, where it opens or lies, its size and dates.
fn general_page(s: &Props, shown: &Shown, view: &View, page: El) -> El {
    let t = &s.theme;
    let scale = s.scale.get();
    let mut picture = el()
        .size(size::PROPERTIES_THUMB_WIDTH, size::PROPERTIES_THUMB_HEIGHT)
        .center();
    match (&shown.thumbnail, &shown.theme_icon, s.icons.as_ref()) {
        (Some(thumb), _, Some(icons)) => {
            picture = picture.child(
                el().size(size::PROPERTIES_THUMB_WIDTH, size::PROPERTIES_THUMB_HEIGHT)
                    .pixels(
                        icons
                            .picture(thumb, size::PROPERTIES_THUMB_WIDTH, scale)
                            .pixels(),
                    ),
            );
        }
        (None, Some(theme_icon), Some(icons)) => {
            picture = picture.child(
                el().size(size::ICON_HEADER, size::ICON_HEADER)
                    .pixels(icons.picture(theme_icon, size::ICON_HEADER, scale).pixels()),
            );
        }
        _ => picture = picture.child(icon(shown.glyph, size::ICON_HEADER).color(t.text)),
    }
    let header = row()
        .key("properties/header")
        .gap(space::LG)
        .center_y()
        .child(picture)
        .child(
            col()
                .child(
                    text(s.title.clone())
                        .font(t.strong())
                        .color(t.text)
                        .truncate_middle(),
                )
                .child(words(t, &shown.kind).color(t.text_muted)),
        );
    let mut opening = Vec::new();
    if !view.folder {
        let mut content = Vec::new();
        if let (Some(app), Some(icons)) = (&view.opens_with, s.icons.as_ref())
            && !app.icon.is_empty()
        {
            content.push(
                el().size(size::ICON, size::ICON).pixels(
                    icons
                        .picture(Path::new(&app.icon), size::ICON, scale)
                        .pixels(),
                ),
            );
        }
        content.push(match &view.opens_with {
            Some(app) => text(app.name.clone())
                .font(t.body())
                .color(t.text)
                .truncate()
                .shrink(),
            None => text("No application is set for this type")
                .font(t.body())
                .color(t.text_muted)
                .truncate()
                .shrink(),
        });
        content.push(el().grow(1.0));
        content.push(widgets::dialog_button(
            t,
            "properties/change-app",
            "Change\u{2026}",
            None,
            Style::Plain,
            true,
            |s: &mut Props, _| (s.change_app)(s.path.clone()),
        ));
        opening.push(line(t, true, "Opens with", "", content));
    }
    let folder = PathBuf::from(&view.location);
    let name = s
        .path
        .file_name()
        .map(|name| name.as_encoded_bytes().to_vec())
        .unwrap_or_default();
    let reveal_folder = s.path.parent().map(Path::to_path_buf).unwrap_or(folder);
    opening.push(line(
        t,
        view.folder,
        "Location",
        "",
        vec![
            data(t, &view.location).truncate_middle().shrink(),
            el().grow(1.0),
            widgets::dialog_icon_button(
                t,
                "properties/reveal",
                &icons::FOLDER_OPEN,
                "Show in its folder",
                "Show in its folder",
                move |s: &mut Props, _| (s.reveal)(reveal_folder.clone(), name.clone()),
            ),
        ],
    ));
    if !view.points_to.is_empty() {
        opening.push(fact(
            t,
            false,
            &Row {
                label: "Points to".to_owned(),
                value: view.points_to.clone(),
                aside: String::new(),
                data: true,
            },
        ));
    }
    let dates: Vec<Row> = view
        .dates
        .iter()
        .map(|dated| Row {
            label: dated.label.to_owned(),
            value: dated.value.clone(),
            aside: String::new(),
            data: true,
        })
        .collect();
    page.child(header)
        .child(widgets::section(
            t,
            if view.folder { "Location" } else { "Opening" },
            "",
            true,
            opening,
        ))
        .child(fact_section(t, "Size", &view.size))
        .child(fact_section(t, "Dates", &dates))
}

/// A drop-down's button: the choice shown, outlined in the accent while
/// the change waits for Apply.
fn choice_button(
    t: &Theme,
    choosing: Choosing,
    label: &str,
    shown: &str,
    enabled: bool,
    changed: bool,
) -> El {
    let ink = if enabled { t.text } else { t.text_disabled };
    let mut button = row()
        .key(choice_key(choosing))
        .h(size::SETTING_CONTROL)
        // One width for every drop-down, as the Qt window's.
        .w(size::SLIDER + space::LG * 3.0)
        .px(space::SM)
        .gap(space::SM)
        .center_y()
        .squircle(size::RADIUS)
        .fill(t.content)
        .border(
            if changed { 2.0 } else { 1.0 },
            if changed { t.accent } else { t.border_strong },
        )
        .role("combobox")
        .label(label.to_owned())
        .disabled(!enabled)
        .child(
            text(shown.to_owned())
                .font(t.body())
                .color(ink)
                .truncate()
                .grow(1.0)
                .shrink(),
        )
        .child(icon(&icons::CHEVRON_DOWN, size::ICON_SMALL).color(t.text_muted));
    if enabled {
        button = button
            .focusable(true)
            .hover(t.hover)
            .on_press(move |s: &mut Props| {
                s.choosing = if s.choosing == Some(choosing) {
                    None
                } else {
                    Some(choosing)
                };
            });
    }
    button
}

fn choice_key(choosing: Choosing) -> String {
    match choosing {
        Choosing::Access(class) => format!("properties/access/{class}"),
        Choosing::Group => "properties/group".to_owned(),
    }
}

/// An open drop-down's choices under its button (`at`: left, top, width).
fn choice_list(t: &Theme, choosing: Choosing, view: &View, at: [f32; 3]) -> El {
    let (choices, current, offset): (Vec<String>, i64, usize) = match choosing {
        Choosing::Access(class) => {
            let class_view = &view.access.classes[usize::from(class)];
            let mut choices: Vec<String> = view
                .access
                .choices
                .iter()
                .map(|c| (*c).to_owned())
                .collect();
            // A custom mix is shown first, never chosen.
            if class_view.choice < 0 {
                choices.insert(0, class_view.custom.to_owned());
                (choices, 0, 1)
            } else {
                (choices, class_view.choice, 0)
            }
        }
        Choosing::Group => (view.groups.clone(), view.group_index, 0),
    };
    let rows = choices.into_iter().enumerate().map(|(at, choice)| {
        let chosen = at as i64 == current;
        let mut line = row()
            .key(format!("{}/choice/{at}", choice_key(choosing)))
            .w_full()
            .h(size::CONTROL)
            .px(space::MD)
            .center_y()
            .role("option")
            .label(choice.clone())
            .checked(chosen)
            .child(
                text(choice)
                    .font(t.body())
                    .color(if at < offset { t.text_muted } else { t.text })
                    .truncate(),
            );
        if chosen {
            line = line.fill(t.selection);
        }
        if at >= offset {
            let index = at - offset;
            line = line.hover(t.hover).on_press(move |s: &mut Props| {
                match choosing {
                    Choosing::Access(class) => {
                        s.change(|entry| entry.choose_access(class, index));
                    }
                    Choosing::Group => {
                        s.change(|entry| entry.choose_group(index));
                    }
                }
                s.choosing = None;
            });
        }
        line
    });
    let [x, y, w] = at;
    widgets::surface(t, "properties/choices", col().w_full().children(rows))
        .absolute(x - widgets::HALO, y)
        .w(w + 2.0 * widgets::HALO)
        .role("listbox")
        .transition(crate::motion::menu())
        .modal(true, |s: &mut Props| s.choosing = None)
}

/// A box with words beside it.
fn check(
    t: &Theme,
    key: String,
    label: &str,
    on: bool,
    enabled: bool,
    toggle: impl Fn(&mut Props, bool) + 'static,
) -> El {
    let mut out = row()
        .key(key)
        .gap(space::SM)
        .center_y()
        .role("checkbox")
        .label(label.to_owned())
        .checked(on)
        .disabled(!enabled)
        .child(
            el().size(size::ICON, size::ICON)
                .center()
                .squircle(size::RADIUS_SM)
                .border(1.0, t.border_strong)
                .fill(if on { t.accent } else { Color::TRANSPARENT })
                .children(on.then(|| icon(&icons::CHECK, size::ICON_SMALL).color(t.on_button))),
        );
    if enabled {
        out = out
            .focusable(true)
            .on_press(move |s: &mut Props| toggle(s, !on));
    } else {
        out = out.dim(0.5);
    }
    out
}

/// Permissions: what each class may do, running, Advanced's grid, owner
/// and group.
fn permissions_page(s: &Props, view: &View, page: El) -> El {
    let t = &s.theme;
    let access = &view.access;
    let mut lines: Vec<El> = access
        .classes
        .iter()
        .enumerate()
        .map(|(at, class)| {
            let shown = if class.choice < 0 {
                class.custom
            } else {
                access.choices[class.choice as usize]
            };
            line(
                t,
                at == 0,
                class.name,
                &class.who,
                vec![
                    el().grow(1.0),
                    choice_button(
                        t,
                        Choosing::Access(at as u8),
                        &format!("{} access", class.name),
                        shown,
                        access.editable,
                        class.changed,
                    ),
                ],
            )
        })
        .collect();
    if access.runs_shown {
        lines.push(line(
            t,
            false,
            "",
            "",
            vec![
                check(
                    t,
                    "properties/runs".to_owned(),
                    "Allow running the file as a program",
                    access.runs,
                    access.editable,
                    |s, on| {
                        s.change(|entry| entry.set_runs(on));
                    },
                )
                .child(words(t, "Allow running the file as a program")),
            ],
        ));
    }
    let advanced = s.advanced;
    lines.push(line(
        t,
        false,
        "",
        "",
        vec![
            row()
                .key("properties/advanced")
                .w_full()
                .h(size::SETTING_CONTROL)
                .gap(space::SM)
                .center_y()
                .role("button")
                .label("Advanced")
                .checked(advanced)
                .focusable(true)
                .on_press(|s: &mut Props| s.advanced = !s.advanced)
                .child(
                    icon(
                        if advanced {
                            &icons::CHEVRON_DOWN
                        } else {
                            &icons::CHEVRON_RIGHT
                        },
                        size::ICON_SMALL,
                    )
                    .color(t.text_muted),
                )
                .child(text("Advanced").font(t.body()).color(t.text))
                .child(el().grow(1.0))
                .child(data(t, &access.words).color(t.text_muted)),
        ],
    ));
    if advanced {
        let header = ["Read", "Write", if view.folder { "Enter" } else { "Run" }];
        let mut grid = col()
            .key("properties/bits")
            .w_full()
            .px(space::MD)
            .py(space::MD)
            .gap(space::XS)
            .child(
                row()
                    .gap(space::MD)
                    .child(el().w(size::PROPERTIES_ROW_LABEL - space::MD))
                    .children(header.iter().map(|word| {
                        el().w(size::PROPERTIES_ROW_LABEL / 2.0)
                            .child(text(*word).font(t.small()).color(t.text_muted))
                    })),
            );
        for (who, class) in access.classes.iter().enumerate() {
            let boxes = (0..3u8).map(|which| {
                let verb = ["read", "write", "run"][usize::from(which)];
                el().w(size::PROPERTIES_ROW_LABEL / 2.0).child(check(
                    t,
                    format!("properties/bit/{who}/{which}"),
                    &format!("{} may {verb}", class.name),
                    class.bits[usize::from(which)],
                    access.editable,
                    move |s, on| {
                        s.change(|entry| entry.set_bit(who as u8, which, on));
                    },
                ))
            });
            grid = grid.child(
                row()
                    .gap(space::MD)
                    .center_y()
                    .child(
                        el().w(size::PROPERTIES_ROW_LABEL - space::MD)
                            .child(words(t, class.name)),
                    )
                    .children(boxes),
            );
        }
        lines.push(col().w_full().child(widgets::divider(t)).child(grid));
    }
    if let Some(inside) = access.inside {
        let label = "Give everything in this folder the same permissions";
        lines.push(line(
            t,
            false,
            "",
            "",
            vec![
                check(
                    t,
                    "properties/inside".to_owned(),
                    label,
                    inside,
                    access.editable,
                    |s, on| {
                        s.change(|entry| entry.set_inside(on));
                    },
                )
                .child(
                    col().child(words(t, label)).child(
                        text("Files that cannot be run stay that way. Links do not change.")
                            .font(t.small())
                            .color(t.text_muted)
                            .wrap(),
                    ),
                ),
            ],
        ));
    }
    let group_shown = view
        .groups
        .get(usize::try_from(view.group_index).unwrap_or(0))
        .cloned()
        .unwrap_or_default();
    let ownership = vec![
        line(
            t,
            true,
            "Owner",
            "",
            vec![
                col().child(words(t, &view.owner)).child(
                    text(view.owner_note)
                        .font(t.small())
                        .color(t.text_muted)
                        .wrap(),
                ),
            ],
        ),
        line(
            t,
            false,
            "Group",
            "",
            vec![
                el().grow(1.0),
                choice_button(
                    t,
                    Choosing::Group,
                    "Group",
                    &group_shown,
                    view.group_editable,
                    view.group_changed,
                ),
            ],
        ),
    ];
    page.child(widgets::section(t, "Access", &access.note, true, lines))
        .child(widgets::section(t, "Ownership", "", true, ownership))
}

/// The "Check a download" field's key.
pub const EXPECTED: &str = "properties/expected";

/// Checksums: the pasted one with its verdict, and the four with
/// Calculate, Stop and Copy.
fn checksums_page(s: &Props, view: &View, page: El) -> El {
    let t = &s.theme;
    let field = row()
        .w_full()
        .gap(space::SM)
        .child(
            crate::widgets::field_box::<Props>(row(), EXPECTED)
                .grow(1.0)
                .shrink()
                .h(size::BUTTON)
                .px(space::SM)
                .center_y()
                .squircle(size::RADIUS)
                .fill(t.content)
                .border(1.0, t.border_strong)
                .focus_within_ring(2.0, -2.0, t.accent)
                .child(
                    text_input(&s.expected, t.body())
                        .key(EXPECTED)
                        .single_line()
                        .grow(1.0)
                        .color(t.text)
                        .placeholder(
                            "Expected checksum (MD5, SHA1, SHA256 or SHA512)",
                            t.text_muted,
                        )
                        .label("Expected checksum")
                        .on_edit(|s: &mut Props| &mut s.expected)
                        .on_input_change(|s: &mut Props, _| s.pasted()),
                ),
        )
        .child(widgets::dialog_button(
            t,
            "properties/paste",
            "Paste",
            Some(&icons::CLIPBOARD_PASTE),
            Style::Plain,
            true,
            |_: &mut Props, tx| {
                tx.read_clipboard(|s: &mut Props, content, _| {
                    s.expected = TextEdit::new(content.text().trim());
                    s.pasted();
                });
            },
        ));
    let mut check_lines = vec![field];
    if let Some(verdict) = &view.verdict {
        let ink = if verdict.matches { t.success } else { t.danger };
        check_lines.push(
            row()
                .key("properties/verdict")
                .w_full()
                .pt(space::SM)
                .gap(space::SM)
                .role("alert")
                .label(verdict.words.clone())
                .child(
                    // A match's mark pops in (W-174g).
                    el().key(format!("properties/verdict/{}", verdict.matches))
                        .transition(if verdict.matches {
                            crate::motion::confirm()
                        } else {
                            rune::Transition::opacity()
                        })
                        .child(
                            icon(
                                if verdict.matches {
                                    &icons::CIRCLE_CHECK
                                } else {
                                    &icons::TRIANGLE_ALERT
                                },
                                size::ICON,
                            )
                            .color(ink),
                        ),
                )
                .child(words(t, &verdict.words).color(ink).grow(1.0).shrink()),
        );
    }
    let sums = view
        .sums
        .iter()
        .enumerate()
        .map(|(at, sum)| {
            let key = format!("properties/sum/{}", sum.name);
            let mut content = match sum.state {
                SumState::Done => vec![data(t, &sum.value).truncate_middle().shrink()],
                SumState::Running => vec![
                    col()
                        .grow(1.0)
                        .shrink()
                        .gap(space::XS)
                        .child(
                            el().w_full()
                                .h(size::USAGE)
                                .squircle(size::RADIUS)
                                .fill(t.track)
                                .role("progressbar")
                                .label(sum.value.clone())
                                .child(
                                    el().h_full()
                                        .w_frac(sum.fraction.clamp(0.0, 1.0) as f32)
                                        .squircle(size::RADIUS)
                                        .fill(t.activity),
                                ),
                        )
                        .child(text(sum.value.clone()).font(t.small()).color(t.text_muted)),
                ],
                SumState::Failed => vec![words(t, &sum.value).color(t.danger).grow(1.0).shrink()],
                SumState::Idle => vec![],
            };
            content.push(el().grow(1.0));
            match sum.state {
                SumState::Done => {
                    let value = sum.value.clone();
                    content.push(widgets::dialog_icon_button(
                        t,
                        format!("{key}/copy"),
                        &icons::COPY,
                        &format!("Copy {}", sum.name),
                        &format!("Copy {}", sum.name),
                        move |_: &mut Props, tx| tx.copy(value.clone()),
                    ));
                }
                SumState::Running => content.push(widgets::dialog_button(
                    t,
                    format!("{key}/stop"),
                    "Stop",
                    None,
                    Style::Plain,
                    true,
                    move |s: &mut Props, _| {
                        s.change(|entry| entry.stop_sum(at));
                    },
                )),
                SumState::Idle | SumState::Failed => content.push(widgets::dialog_button(
                    t,
                    format!("{key}/calculate"),
                    if sum.state == SumState::Failed {
                        "Try again"
                    } else {
                        "Calculate"
                    },
                    None,
                    Style::Plain,
                    true,
                    move |s: &mut Props, _| s.calculate(at),
                )),
            }
            line(t, at == 0, sum.name, "", content)
        })
        .collect();
    page.child(widgets::section(
        t,
        "Check a download",
        "Paste the checksum the website gives for this file. Rustphin finds which kind it is and calculates that one.",
        false,
        check_lines,))
    .child(widgets::section(t, "Checksums", "", true, sums))
}

/// The footer: what waits for Apply, Close and Apply.
fn footer(s: &Props, view: Option<&View>) -> El {
    let t = &s.theme;
    let dirty = view.is_some_and(|view| view.dirty);
    let pending = view.map(|view| view.pending.clone()).unwrap_or_default();
    col()
        .key("properties/footer")
        .w_full()
        .fill(t.chrome)
        .child(widgets::divider(t))
        .child(
            row()
                .w_full()
                .h(size::LINE - size::HAIRLINE)
                .pl(space::LG)
                .pr(space::MD)
                .gap(space::SM)
                .center_y()
                .child(
                    text(pending)
                        .font(t.body())
                        .color(t.text_muted)
                        .truncate()
                        .grow(1.0)
                        .shrink(),
                )
                .child(widgets::dialog_button(
                    t,
                    "properties/close",
                    "Close (Esc)",
                    None,
                    Style::Plain,
                    true,
                    |_: &mut Props, tx| tx.close_window(),
                ))
                .child(widgets::dialog_button(
                    t,
                    "properties/apply",
                    "Apply (Enter)",
                    Some(&icons::CHECK),
                    Style::Primary,
                    dirty,
                    |s: &mut Props, _| s.apply(),
                )),
        )
}

#[cfg(test)]
mod admin_tests {
    use super::*;

    /// Properties opened in an administrator window, which then stops
    /// acting as administrator: Apply runs with the user's own rights.
    #[test]
    fn apply_runs_as_root_only_while_the_opening_window_acts_as_administrator() {
        let mut props = Props::new(PathBuf::from("/srv/x"), Arc::new(|_, _| {}));
        assert!(!props.runs_as_administrator());
        props.admin_window = Some(7);
        crate::admin::grant(7, Arc::new(rustphin_core::RealFs), None);
        assert!(props.runs_as_administrator());
        crate::admin::leave(7);
        assert!(!props.runs_as_administrator());
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::{fs, os::unix::fs::PermissionsExt, sync::Mutex, time::Instant};

    use rune::{Env, Mods, Runtime, Shell};
    use rustphin_view::preferences::{Loaded, Store};

    use super::*;

    type Revealed = Arc<Mutex<Vec<(PathBuf, Vec<u8>)>>>;

    /// A Properties window on `path`, with the settings and the operations
    /// of a test of its own; what Show in its folder asked for is noted.
    fn window(path: PathBuf) -> (Runtime<Props>, Revealed) {
        crate::prefs::install(Store::new(Loaded::default()));
        let trash = tempfile::tempdir().unwrap().keep().join("Trash");
        crate::hub::install_for_tests(trash);
        let revealed = Revealed::default();
        let noted = Arc::clone(&revealed);
        let mut props = Props::new(
            path,
            Arc::new(move |folder, name| noted.lock().unwrap().push((folder, name))),
        );
        props.start();
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(props, view, (560.0, 680.0), env);
        until(&mut rt, |s| s.entry().is_some());
        (rt, revealed)
    }

    /// Runs `poll` and frames until `done` holds, or fails after 20 s.
    fn until(rt: &mut Runtime<Props>, done: impl Fn(&Props) -> bool) {
        let start = Instant::now();
        while !done(&rt.state) {
            assert!(start.elapsed() < Duration::from_secs(20), "timed out");
            rt.update(|s, tx| {
                poll(s, 0.0, tx);
                crate::hub::poll(Instant::now());
            });
            rt.frame(1.0 / 60.0);
            std::thread::sleep(Duration::from_millis(5));
        }
        rt.settle_all();
        rt.frame(1.0 / 60.0);
    }

    fn texts(rt: &Runtime<Props>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    fn click(rt: &mut Runtime<Props>, key: &str) {
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    fn key(rt: &mut Runtime<Props>, key: Key, mods: Mods) {
        rt.update(|s, tx| {
            on_key(s, &KeyEvent { key, mods }, tx);
        });
        rt.frame(1.0 / 60.0);
    }

    fn file(contents: &str, mode: u32) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        fs::write(&path, contents).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        (dir, path)
    }

    #[test]
    fn general_shows_the_file_where_it_lies_and_shows_it_in_its_folder() {
        let (dir, path) = file("x", 0o644);
        let (mut rt, revealed) = window(path);
        let words = texts(&rt);
        for tab in ["General", "Permissions", "Checksums", "Details"] {
            assert!(words.contains(&tab.to_owned()), "{tab} in {words:?}");
        }
        assert!(words.contains(&dir.path().to_string_lossy().into_owned()));
        assert!(words.contains(&"Size".to_owned()) && words.contains(&"Modified".to_owned()));
        click(&mut rt, "properties/reveal");
        assert_eq!(
            *revealed.lock().unwrap(),
            vec![(dir.path().to_owned(), b"notes.txt".to_vec())]
        );
    }

    #[test]
    fn a_changed_access_waits_for_apply_which_changes_the_file() {
        let (_dir, path) = file("x", 0o644);
        let (mut rt, _) = window(path.clone());
        key(
            &mut rt,
            Key::Tab,
            Mods {
                ctrl: true,
                ..Mods::default()
            },
        );
        assert_eq!(rt.state.tab, 1, "Ctrl+Tab: Permissions");
        assert!(texts(&rt).contains(&"Ownership".to_owned()));
        // Others: Forbidden.
        click(&mut rt, "properties/access/2");
        assert_eq!(rt.state.choosing, Some(Choosing::Access(2)));
        click(&mut rt, "properties/access/2/choice/2");
        assert_eq!(rt.state.choosing, None);
        assert!(rt.state.entry().unwrap().dirty());
        assert!(
            texts(&rt).iter().any(|words| words.contains("Apply")),
            "the footer says a change waits"
        );
        key(&mut rt, Key::Enter, Mods::default());
        until(&mut rt, |_| {
            fs::metadata(&path).unwrap().permissions().mode() & 0o777 == 0o640
        });
        assert!(!rt.state.entry().unwrap().dirty());
    }

    #[test]
    fn a_folder_gives_its_permissions_to_everything_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("shared");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("page"), "x").unwrap();
        let mode =
            |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o750)).unwrap();
        fs::set_permissions(folder.join("page"), fs::Permissions::from_mode(0o600)).unwrap();
        let (mut rt, _) = window(folder.clone());
        rt.update(|s, _| s.tab = 1);
        click(&mut rt, "properties/inside");
        assert!(rt.state.entry().unwrap().dirty());
        key(&mut rt, Key::Enter, Mods::default());
        until(&mut rt, |_| mode(&folder.join("page")) == 0o640);
        assert_eq!(mode(&folder), 0o750);
    }

    #[test]
    fn a_checksum_is_calculated_and_a_pasted_one_is_compared() {
        let (_dir, path) = file("x", 0o644);
        let (mut rt, _) = window(path);
        rt.update(|s, _| s.tab = 2);
        rt.frame(1.0 / 60.0);
        click(&mut rt, "properties/sum/MD5/calculate");
        let md5 = "9dd4e461268c8034f5c8564e155c67a6";
        until(&mut rt, |s| {
            s.view()
                .is_some_and(|view| view.sums[0].state == SumState::Done)
        });
        assert!(texts(&rt).contains(&md5.to_owned()));
        // The expected SHA1 of something else, typed: calculated, then it
        // differs.
        click(&mut rt, EXPECTED);
        for _ in 0..40 {
            rt.key(KeyEvent {
                key: Key::Text("0".to_owned()),
                mods: Mods::default(),
            });
            rt.frame(1.0 / 60.0);
        }
        until(&mut rt, |s| {
            s.view()
                .is_some_and(|view| view.sums[1].state == SumState::Done)
        });
        let verdict = rt.state.view().unwrap().verdict.unwrap();
        assert!(!verdict.matches);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.role == "alert" && e.label.as_deref() == Some(verdict.words.as_str()))
        );
    }

    #[test]
    fn a_folder_has_two_tabs_and_its_size_measured() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a"), "12345").unwrap();
        fs::write(dir.path().join("b"), "12345").unwrap();
        let (mut rt, _) = window(dir.path().to_owned());
        let view = rt.state.view().unwrap();
        let tabs: Vec<&str> = view.tabs.iter().map(|tab| tab.label).collect();
        assert_eq!(tabs, ["General", "Permissions"]);
        until(&mut rt, |s| !s.entry().unwrap().busy());
        let size = rt.state.view().unwrap().size[0].value.clone();
        assert!(size.contains("2 items"), "{size}");
    }

    #[test]
    fn escape_closes_the_drop_down_then_the_window() {
        let (_dir, path) = file("x", 0o644);
        let (mut rt, _) = window(path);
        rt.update(|s, _| s.tab = 1);
        rt.frame(1.0 / 60.0);
        click(&mut rt, "properties/access/0");
        key(&mut rt, Key::Escape, Mods::default());
        assert_eq!(rt.state.choosing, None);
        assert_eq!(rt.shell_request, None, "the window stays");
        key(&mut rt, Key::Escape, Mods::default());
        assert_eq!(rt.shell_request, Some(Shell::Close));
    }
}
