//! A Rustphin window on RUNE: its state, its view and its keys (W-173c).

use std::path::PathBuf;

use rune::{Cx, El, Key, KeyEvent, Tx, Waker, col, el, row, text};
use rustphin_view::{
    metrics::{size, space},
    settings::TitleBar,
};

use crate::{
    chrome, desktop::Desktop, measure::Measure, pane::Pane, service::Service, theme::Theme,
};

/// One window's state.
pub struct Ui {
    /// The colours and type the window draws with now.
    pub theme: Theme,
    /// The browsing pane.
    pub pane: Pane,
    /// Blur and drag and drop.
    pub desktop: Desktop,
    /// The frame log and scroll benchmark, when asked for.
    pub measure: Measure,
    /// The theme's file-type icons, once RUNE gives the window its waker.
    pub icons: Option<crate::types::Icons>,
    /// Device pixels per point, as the last view saw them.
    pub scale: std::cell::Cell<f32>,
    start: PathBuf,
    /// Whether `RUSTPHIN_OPAQUE` switched the glass off for this run.
    forced_opaque: bool,
    title: String,
    /// The service that opened the window, told when it closes.
    service: Option<rune::AppHandle<Service>>,
    /// The places panel.
    pub places: crate::places::PlacesSide,
    /// The location bar.
    pub location: crate::toolbar::Location,
    /// Work posted back from other threads.
    inbox: crate::post::Inbox,
    /// The latest notice and whether it is an error, in the status line
    /// until the notice bar comes (W-173f).
    pub notice: Option<(String, bool)>,
}

impl Ui {
    /// A window that will open `start`, with the saved settings, opened by
    /// `service`.
    pub fn new(start: PathBuf, service: Option<rune::AppHandle<Service>>) -> Self {
        let mut ui = Self::opening(start);
        ui.service = service;
        ui
    }

    /// The state RUNE asks for before the window's own is given; never shown.
    pub fn placeholder() -> Self {
        Self::opening(PathBuf::from("/"))
    }

    /// A window on `start` over `store` instead of the saved settings.
    #[cfg(test)]
    pub fn with_store(start: PathBuf, store: rustphin_view::preferences::Store) -> Self {
        crate::prefs::install(store);
        let mut ui = Self::opening(start);
        ui.places = crate::places::PlacesSide::detached();
        ui
    }

    /// A window that will open `start` with the shared settings.
    fn opening(start: PathBuf) -> Self {
        let forced_opaque = std::env::var_os("RUSTPHIN_OPAQUE").is_some_and(|v| v != "0");
        let (hidden_opacity, text_size, previews, view) = crate::prefs::with(|store| {
            let settings = store.settings();
            (
                settings.hidden_opacity() as f32 / 100.0,
                settings.text_size(),
                settings.previews(),
                store.default_view(),
            )
        });
        let mut ui = Self {
            theme: Theme::new(
                rustphin_view::settings::Theme {
                    glass: false,
                    blur_missing: false,
                },
                text_size,
            ),
            pane: Pane::default(),
            desktop: Desktop::default(),
            measure: Measure::from_env(),
            icons: None,
            scale: std::cell::Cell::new(1.0),
            start,
            forced_opaque,
            title: "Rustphin".to_owned(),
            service: None,
            places: crate::places::PlacesSide::new(),
            location: crate::toolbar::Location::default(),
            inbox: crate::post::Inbox::new(None),
            notice: None,
        };
        ui.pane.hidden_opacity = hidden_opacity;
        ui.pane.take_view(view);
        *ui.pane.thumbs.get_mut() =
            rustphin_view::thumbs::Thumbs::new(previews.limit_bytes(), previews.shown);
        ui.follow_desktop();
        ui
    }

    /// Something workers post to the window with.
    pub fn poster(&self) -> crate::post::Poster {
        self.inbox.poster()
    }

    /// Tells the user something; `is_error` when it went wrong.
    pub fn say(&mut self, words: String, is_error: bool) {
        self.notice = Some((words, is_error));
    }

    /// Whether the window draws its own title bar (Settings, Title bar).
    pub fn own_title_bar(&self) -> bool {
        crate::prefs::with(|store| store.settings().title_bar()) == TitleBar::Rustphin
    }

    /// The theme the settings and the desktop give now: glass only once KWin
    /// says it blurs (R-109).
    fn follow_desktop(&mut self) {
        let (look, text_size) =
            crate::prefs::with(|store| (store.settings().look(), store.settings().text_size()));
        let look = look.theme(self.forced_opaque, self.desktop.blur_offered);
        self.theme = Theme::new(look, text_size);
    }
}

/// Starts the pane once RUNE gives the window its waker.
pub fn setup(s: &mut Ui, waker: Waker) {
    crate::types::load(waker.clone());
    s.inbox = crate::post::Inbox::new(Some(waker.clone()));
    let poster = s.poster();
    crate::places::start(s, &poster);
    s.icons = Some(crate::types::Icons::new(waker.clone()));
    let start = s.start.clone();
    s.pane.start(start, waker);
}

/// The window is closing: the service counts it.
pub fn closing(s: &mut Ui, _: &mut Tx) {
    if let Some(service) = &s.service {
        service.update(|service: &mut Service, tx| service.closed(tx));
    }
}

/// Takes what arrived from the core and the desktop since the last frame.
pub fn poll(s: &mut Ui, clock: f64, tx: &mut Tx) -> bool {
    let jobs = s.inbox.take();
    let mut posted = !jobs.is_empty();
    for job in jobs {
        job(s);
    }
    let mut changed = s.pane.take_snapshots() | s.pane.take_scroll() | s.pane.take_thumbnails();
    s.measure.poll(clock, s.pane.loaded_rows(), tx);
    changed |= posted;
    posted = crate::places::follow(s, s.pane.location());
    changed |= posted;
    if s.desktop.take_events() {
        s.follow_desktop();
        changed = true;
    }
    let title = s
        .pane
        .location()
        .map(|path| match path.file_name() {
            Some(name) => name.to_string_lossy().into_owned(),
            None => path.to_string_lossy().into_owned(),
        })
        .unwrap_or_else(|| "Rustphin".to_owned());
    if title != s.title {
        tx.set_title(title.clone());
        s.title = title;
        changed = true;
    }
    changed
}

/// The window's keys (KEYBOARD.md), then the list's. The command table
/// drives them once the toolbar and the palette come (W-173e).
pub fn on_key(s: &mut Ui, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let mods = ev.mods;
    match ev.key {
        Key::Up if mods.alt => {
            s.pane.up();
        }
        Key::Left if mods.alt => {
            s.pane.back();
        }
        Key::Right if mods.alt => {
            s.pane.forward();
        }
        Key::Backspace => {
            s.pane.back();
        }
        Key::Enter => {
            s.pane.open_focused();
        }
        Key::Function(5) => {
            s.pane.reload();
        }
        Key::Command('h') => s.pane.toggle_hidden(),
        Key::Command('l') => crate::toolbar::edit_location(s),
        Key::Command('=' | '+') => s.pane.zoom_by(1),
        Key::Command('-') => s.pane.zoom_by(-1),
        Key::Command('0') => s.pane.zoom_by(0),
        Key::Command('1') => s.pane.set_mode(rustphin_view::layout::ViewMode::Icons),
        Key::Command('2') => s.pane.set_mode(rustphin_view::layout::ViewMode::Compact),
        Key::Command('3') => s.pane.set_mode(rustphin_view::layout::ViewMode::Details),
        Key::Command('q') => tx.quit(),
        _ => return s.pane.key(ev, tx),
    }
    true
}

/// The window.
pub fn view(s: &Ui, cx: &mut Cx<Ui>) -> El {
    s.scale.set(cx.env().scale);
    let t = &s.theme;
    let mut window = col().w_full().h_full().fill(t.window);
    if s.own_title_bar() {
        window = window.child(chrome::title_bar(t, &s.title));
    }
    let status = match (
        &s.desktop.drag_over,
        s.desktop.dropped.is_empty(),
        &s.notice,
    ) {
        (Some(_), _, _) => "Drop to copy or move here".to_owned(),
        (None, false, _) => format!("Dropped {} item(s)", s.desktop.dropped.len()),
        (None, true, Some((words, _))) => words.clone(),
        (None, true, None) => s.pane.status(),
    };
    let status_line = row()
        .key("status")
        .w_full()
        .h(size::STATUS)
        .px(space::MD)
        .center_y()
        .fill(t.chrome)
        .role("status")
        .child(
            text(status)
                .font(t.small_data())
                .color(t.text_muted)
                .truncate(),
        );
    let blur_note = (t.blur_missing).then(|| {
        el().key("blur-missing")
            .w_full()
            .px(space::MD)
            .py(space::XS)
            .fill(t.chrome)
            .child(
                text("KWin offers no blur now, so the window is solid.")
                    .font(t.body())
                    .color(t.text_muted),
            )
    });
    // The crumbs shown follow the window's width, as in the Qt build.
    let width = cx.layout_size("toolbar").map_or(f32::MAX, |[w, _]| w);
    window = window.child(crate::toolbar::view(s, width));
    window = window.child(
        rune::row()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(crate::places::view(s))
            .child(
                rune::col()
                    .grow(1.0)
                    .min_w(0.0)
                    .h_full()
                    .child(crate::pane::view(s, cx)),
            ),
    );
    if let Some(note) = blur_note {
        window = window.child(note);
    }
    window = window.child(status_line);
    if s.own_title_bar() {
        chrome::resize_edges(window)
    } else {
        window
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::{
        fs,
        time::{Duration, Instant},
    };

    use rune::{Env, Mods, Runtime};
    use rustphin_view::preferences::{Loaded, Store};

    use super::*;

    /// A headless window on a folder holding two subfolders and a file.
    fn window() -> (tempfile::TempDir, Runtime<Ui>) {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("Documents")).unwrap();
        fs::create_dir(dir.path().join("Pictures")).unwrap();
        fs::write(dir.path().join("notes.txt"), "x").unwrap();
        fs::write(dir.path().join(".secret"), "x").unwrap();
        let ui = Ui::with_store(dir.path().to_owned(), Store::new(Loaded::default()));
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(ui, view, (900.0, 600.0), env);
        rt.update(|s, _| setup(s, std::sync::Arc::new(|| {})));
        (dir, rt)
    }

    /// Runs `poll` and frames until `done` holds, or fails after 5 s.
    fn until(rt: &mut Runtime<Ui>, done: impl Fn(&Ui) -> bool) {
        let start = Instant::now();
        while !done(&rt.state) {
            assert!(start.elapsed() < Duration::from_secs(5), "timed out");
            rt.update(|s, tx| {
                poll(s, 0.0, tx);
            });
            rt.frame(1.0 / 60.0);
            std::thread::sleep(Duration::from_millis(5));
        }
        rt.frame(1.0 / 60.0);
    }

    fn row_names(rt: &Runtime<Ui>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| e.role == "listitem" && !e.exiting && e.path.contains("pane/"))
            .filter_map(|e| e.label)
            .collect()
    }

    fn key(rt: &mut Runtime<Ui>, key: Key, mods: Mods) {
        rt.update(|s, tx| {
            on_key(s, &KeyEvent { key, mods }, tx);
        });
    }

    #[test]
    fn a_folder_s_entries_show_by_name_with_their_count() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane.status().starts_with("3 items"));
        assert_eq!(row_names(&rt), ["Documents", "Pictures", "notes.txt"]);
    }

    #[test]
    fn enter_opens_the_selected_folder_and_alt_up_comes_back() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane.status().starts_with("3 items"));
        key(&mut rt, Key::Down, Mods::default());
        key(&mut rt, Key::Enter, Mods::default());
        until(&mut rt, |s| s.title == "Documents");
        assert_eq!(rt.state.pane.location(), Some(dir.path().join("Documents")));
        assert_eq!(rt.state.pane.status(), "This folder is empty");
        key(
            &mut rt,
            Key::Up,
            Mods {
                alt: true,
                ..Mods::default()
            },
        );
        until(&mut rt, |s| {
            s.pane.location() == Some(dir.path().to_owned())
        });
    }

    #[test]
    fn enter_on_a_file_stays_in_the_folder() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane.status().starts_with("3 items"));
        for _ in 0..3 {
            key(&mut rt, Key::Down, Mods::default());
        }
        key(&mut rt, Key::Enter, Mods::default());
        assert_eq!(rt.state.pane.location(), Some(dir.path().to_owned()));
    }

    #[test]
    fn the_window_stays_solid_and_says_so_until_kwin_offers_blur() {
        let (_dir, mut rt) = window();
        rt.frame(1.0 / 60.0);
        assert!(
            rt.find("blur-missing").is_some(),
            "the note shows while blur is unknown"
        );
        assert_eq!(rt.state.theme.window.a, 1.0);
        rt.update(|s, _| {
            s.desktop.blur_offered = true;
            s.follow_desktop();
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("blur-missing").is_none());
        assert!(rt.state.theme.window.a < 1.0, "glass once KWin blurs");
    }

    #[test]
    fn a_drag_of_files_over_the_window_says_what_a_drop_does() {
        let (_dir, mut rt) = window();
        rt.update(|s, _| s.desktop.drag_over = Some((10.0, 10.0)));
        rt.frame(1.0 / 60.0);
        let status: Vec<_> = rt.elements().into_iter().filter_map(|e| e.text).collect();
        assert!(
            status.iter().any(|t| t == "Drop to copy or move here"),
            "{status:?}"
        );
    }

    #[test]
    fn the_own_title_bar_follows_the_setting() {
        let (_dir, mut rt) = window();
        rt.frame(1.0 / 60.0);
        assert!(rt.find("chrome/close").is_some());
        let mut kde = Store::new(Loaded::default());
        kde.update(|settings| {
            let (look, size, hidden) = (
                settings.look(),
                settings.text_size(),
                settings.hidden_opacity(),
            );
            settings.set_appearance(look, TitleBar::Kde, size, hidden);
        });
        let ui = Ui::with_store(PathBuf::from("/"), kde);
        let mut rt = Runtime::new(
            ui,
            view,
            (900.0, 600.0),
            Env {
                system_dark: true,
                scale: 1.0,
            },
        );
        rt.frame(1.0 / 60.0);
        assert!(rt.find("chrome/close").is_none());
    }

    fn names_selected(rt: &Runtime<Ui>) -> Vec<String> {
        let mut names: Vec<_> = rt
            .state
            .pane
            .selected_paths()
            .iter()
            .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .collect();
        names.sort();
        names
    }

    /// A press on `name` with `mods`, as the row's handler makes it.
    fn press(rt: &mut Runtime<Ui>, name: &str, mods: Mods) {
        let id = rt.state.pane.id_of(name).unwrap();
        rt.update(|s, _| s.pane.press(id, mods));
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn a_click_on_a_row_selects_it_alone() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane.status().starts_with("3 items"));
        let row = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "listitem" && e.label.as_deref() == Some("Pictures"))
            .unwrap();
        let [x, y, w, h] = row.rect;
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_up(x + w / 2.0, y + h / 2.0);
        rt.frame(1.0 / 60.0);
        assert_eq!(names_selected(&rt), ["Pictures"]);
    }

    #[test]
    fn ctrl_adds_to_the_selection_and_shift_extends_it() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane.status().starts_with("3 items"));
        press(&mut rt, "Documents", Mods::default());
        assert_eq!(names_selected(&rt), ["Documents"]);
        press(
            &mut rt,
            "notes.txt",
            Mods {
                ctrl: true,
                cmd: true,
                ..Mods::default()
            },
        );
        assert_eq!(names_selected(&rt), ["Documents", "notes.txt"]);
        press(&mut rt, "Documents", Mods::default());
        press(
            &mut rt,
            "notes.txt",
            Mods {
                shift: true,
                ..Mods::default()
            },
        );
        assert_eq!(names_selected(&rt), ["Documents", "Pictures", "notes.txt"]);
    }

    #[test]
    fn shift_with_the_arrows_extends_and_escape_clears() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane.status().starts_with("3 items"));
        key(&mut rt, Key::Down, Mods::default());
        key(
            &mut rt,
            Key::Down,
            Mods {
                shift: true,
                ..Mods::default()
            },
        );
        assert_eq!(names_selected(&rt), ["Documents", "Pictures"]);
        key(&mut rt, Key::Escape, Mods::default());
        assert!(names_selected(&rt).is_empty());
    }

    #[test]
    fn typing_a_name_s_first_letters_jumps_to_it() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane.status().starts_with("3 items"));
        key(&mut rt, Key::Text("n".into()), Mods::default());
        assert_eq!(names_selected(&rt), ["notes.txt"]);
    }

    #[test]
    fn the_name_heading_turns_the_order_round_folders_first() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane.status().starts_with("3 items"));
        let (x, y) = rt.find("pane/sort-Name").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        let start = Instant::now();
        while row_names(&rt) != ["Pictures", "Documents", "notes.txt"] {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "{:?}",
                row_names(&rt)
            );
            rt.update(|s, tx| {
                poll(s, 0.0, tx);
            });
            rt.frame(1.0 / 60.0);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(rt.find("pane/sort-Name").is_some());
    }

    #[test]
    fn ctrl_h_shows_the_hidden_files() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane.status().starts_with("3 items"));
        key(
            &mut rt,
            Key::Command('h'),
            Mods {
                ctrl: true,
                cmd: true,
                ..Mods::default()
            },
        );
        until(&mut rt, |s| s.pane.status().starts_with("4 items"));
        assert!(row_names(&rt).contains(&".secret".to_owned()));
    }

    #[test]
    fn a_narrow_pane_keeps_the_names_and_drops_the_columns() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane.status().starts_with("3 items"));
        assert!(rt.find("pane/sort-Size").is_some());
        rt.set_viewport((320.0, 600.0), 1.0);
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.find("pane/sort-Size").is_none());
        assert!(rt.find("pane/sort-Name").is_some());
    }

    fn row_height(rt: &Runtime<Ui>) -> f32 {
        rt.elements()
            .into_iter()
            .find(|e| e.role == "listitem")
            .map(|e| e.rect[3])
            .unwrap()
    }

    #[test]
    fn ctrl_plus_and_minus_zoom_the_rows_and_ctrl_0_resets() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane.status().starts_with("3 items"));
        let normal = row_height(&rt);
        let ctrl = Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        };
        key(&mut rt, Key::Command('='), ctrl);
        rt.frame(1.0 / 60.0);
        let larger = row_height(&rt);
        assert!(larger > normal, "{larger} > {normal}");
        key(&mut rt, Key::Command('0'), ctrl);
        key(&mut rt, Key::Command('-'), ctrl);
        rt.frame(1.0 / 60.0);
        assert!(row_height(&rt) < normal);
    }

    #[test]
    fn ctrl_1_lays_the_entries_out_side_by_side_and_ctrl_3_brings_the_details_back() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane.status().starts_with("3 items"));
        let ctrl = Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        };
        key(&mut rt, Key::Command('1'), ctrl);
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
        assert!(
            rt.find("pane/sort-Name").is_none(),
            "the icons view has no headings"
        );
        let tops: Vec<f32> = rt
            .elements()
            .into_iter()
            .filter(|e| e.role == "listitem" && !e.exiting && e.path.contains("pane/"))
            .map(|e| e.rect[1])
            .collect();
        assert_eq!(tops.len(), 3);
        assert!(
            tops.iter().all(|y| (y - tops[0]).abs() < 0.5),
            "one line: {tops:?}"
        );
        key(&mut rt, Key::Command('3'), ctrl);
        rt.frame(1.0 / 60.0);
        assert!(rt.find("pane/sort-Name").is_some());
    }

    #[test]
    fn in_the_icons_view_right_moves_to_the_neighbour() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane.status().starts_with("3 items"));
        let ctrl = Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        };
        key(&mut rt, Key::Command('1'), ctrl);
        rt.frame(1.0 / 60.0);
        key(&mut rt, Key::Right, Mods::default());
        key(&mut rt, Key::Right, Mods::default());
        assert_eq!(names_selected(&rt), ["Pictures"]);
    }

    /// A headless window on a folder of `n` files, `size` points large.
    fn big_window(n: usize, size: (f32, f32)) -> (tempfile::TempDir, Runtime<Ui>) {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..n {
            fs::write(dir.path().join(format!("file{i:04}.txt")), "x").unwrap();
        }
        let ui = Ui::with_store(dir.path().to_owned(), Store::new(Loaded::default()));
        let mut rt = Runtime::new(
            ui,
            view,
            size,
            Env {
                system_dark: true,
                scale: 1.0,
            },
        );
        rt.update(|s, _| setup(s, std::sync::Arc::new(|| {})));
        (dir, rt)
    }

    fn shown(rt: &Runtime<Ui>) -> Vec<(String, [f32; 4])> {
        rt.elements()
            .into_iter()
            .filter(|e| e.role == "listitem" && !e.exiting && e.path.contains("pane/"))
            .filter_map(|e| Some((e.label?, e.rect)))
            .collect()
    }

    #[test]
    fn compact_fills_columns_downwards_and_builds_only_those_in_view() {
        let (_dir, mut rt) = big_window(400, (700.0, 400.0));
        until(&mut rt, |s| s.pane.status().starts_with("400 items"));
        let ctrl = Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        };
        key(&mut rt, Key::Command('2'), ctrl);
        for _ in 0..3 {
            rt.frame(1.0 / 60.0);
        }
        let cells = shown(&rt);
        let first = cells.iter().find(|(n, _)| n == "file0000.txt").unwrap().1;
        let second = cells.iter().find(|(n, _)| n == "file0001.txt").unwrap().1;
        assert!(
            (first[0] - second[0]).abs() < 0.5 && second[1] > first[1],
            "down the column"
        );
        assert!(
            cells.len() < 200,
            "only the columns in view are built: {}",
            cells.len()
        );
        assert!(!cells.iter().any(|(n, _)| n == "file0399.txt"));
    }

    #[test]
    fn scrolling_compact_sideways_builds_the_columns_reached() {
        let (_dir, mut rt) = big_window(400, (700.0, 400.0));
        until(&mut rt, |s| s.pane.status().starts_with("400 items"));
        let ctrl = Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        };
        key(&mut rt, Key::Command('2'), ctrl);
        rt.frame(1.0 / 60.0);
        key(&mut rt, Key::End, Mods::default());
        for _ in 0..10 {
            rt.update(|s, tx| {
                poll(s, 0.0, tx);
            });
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(names_selected(&rt), ["file0399.txt"]);
        assert!(
            shown(&rt).iter().any(|(n, _)| n == "file0399.txt"),
            "the last column is built"
        );
    }

    fn rect_of(rt: &Runtime<Ui>, name: &str) -> [f32; 4] {
        rt.elements()
            .into_iter()
            .find(|e| {
                e.role == "listitem"
                    && !e.exiting
                    && e.path.contains("pane/")
                    && e.label.as_deref() == Some(name)
            })
            .map(|e| e.rect)
            .unwrap()
    }

    #[test]
    fn a_press_on_empty_space_clears_the_selection_and_focus() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane.status().starts_with("3 items"));
        key(&mut rt, Key::Down, Mods::default());
        assert_eq!(names_selected(&rt), ["Documents"]);
        rt.pointer_down(450.0, 500.0);
        rt.pointer_up(450.0, 500.0);
        rt.frame(1.0 / 60.0);
        assert!(names_selected(&rt).is_empty());
        key(&mut rt, Key::Down, Mods::default());
        assert_eq!(
            names_selected(&rt),
            ["Documents"],
            "arrows start again from the first entry"
        );
    }

    #[test]
    fn a_band_dragged_from_empty_space_selects_the_rows_it_crosses() {
        let (_dir, mut rt) = window();
        until(&mut rt, |s| s.pane.status().starts_with("3 items"));
        let pictures = rect_of(&rt, "Pictures");
        rt.pointer_down(450.0, 500.0);
        for y in [450.0, 300.0, 200.0, pictures[1] + 2.0] {
            rt.pointer_move(450.0, y);
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.find("pane/band").is_some(), "the band is drawn");
        rt.pointer_up(450.0, pictures[1] + 2.0);
        rt.frame(1.0 / 60.0);
        assert_eq!(names_selected(&rt), ["Pictures", "notes.txt"]);
        assert!(rt.find("pane/band").is_none());
    }

    #[test]
    fn with_a_view_per_folder_each_folder_comes_back_as_it_was_left() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("Documents")).unwrap();
        fs::write(dir.path().join("notes.txt"), "x").unwrap();
        let mut store = Store::new(Loaded::default());
        store.update(|settings| settings.set_per_folder(true));
        let ui = Ui::with_store(dir.path().to_owned(), store);
        let mut rt = Runtime::new(
            ui,
            view,
            (900.0, 600.0),
            Env {
                system_dark: true,
                scale: 1.0,
            },
        );
        rt.update(|s, _| setup(s, std::sync::Arc::new(|| {})));
        until(&mut rt, |s| s.pane.status().starts_with("2 items"));
        let ctrl = Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        };
        key(&mut rt, Key::Command('1'), ctrl);
        key(&mut rt, Key::Home, Mods::default());
        key(&mut rt, Key::Enter, Mods::default());
        until(&mut rt, |s| s.title == "Documents");
        assert!(
            rt.find("pane/sort-Name").is_some(),
            "Documents has the default view"
        );
        key(
            &mut rt,
            Key::Up,
            Mods {
                alt: true,
                ..Mods::default()
            },
        );
        until(&mut rt, |s| s.title != "Documents");
        rt.frame(1.0 / 60.0);
        assert!(
            rt.find("pane/sort-Name").is_none(),
            "the first folder is in icons again"
        );
    }

    fn crumb(rt: &Runtime<Ui>, label: &str) -> Option<rune::ElementInfo> {
        rt.elements()
            .into_iter()
            .find(|e| e.role == "link" && e.label.as_deref() == Some(label))
    }

    #[test]
    fn the_crumbs_name_the_folders_above_and_a_click_opens_one() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane.status().starts_with("3 items"));
        key(&mut rt, Key::Down, Mods::default());
        key(&mut rt, Key::Enter, Mods::default());
        until(&mut rt, |s| s.title == "Documents");
        rt.frame(1.0 / 60.0);
        let parent = dir
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let [x, y, w, h] = crumb(&rt, &parent).unwrap().rect;
        assert!(crumb(&rt, "Documents").is_some());
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_up(x + w / 2.0, y + h / 2.0);
        until(&mut rt, |s| {
            s.pane.location() == Some(dir.path().to_owned())
        });
    }

    #[test]
    fn ctrl_l_takes_a_typed_folder_and_escape_brings_the_crumbs_back() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane.status().starts_with("3 items"));
        let ctrl = Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        };
        key(&mut rt, Key::Command('l'), ctrl);
        rt.frame(1.0 / 60.0);
        let edit = rt.state.location.editing.as_ref().unwrap();
        assert_eq!(edit.selected(), edit.text, "the whole location is selected");
        rt.update(|s, _| {
            let edit = s.location.editing.as_mut().unwrap();
            edit.replace_text("Pictures");
        });
        rt.frame(1.0 / 60.0);
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        until(&mut rt, |s| {
            s.pane.location() == Some(dir.path().join("Pictures"))
        });
        assert!(rt.state.location.editing.is_none());

        key(&mut rt, Key::Command('l'), ctrl);
        rt.update(|s, _| {
            s.location
                .editing
                .as_mut()
                .unwrap()
                .replace_text("1sftp://host/srv")
        });
        rt.frame(1.0 / 60.0);
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(
            rt.state.location.editing.is_some(),
            "the field stays to be corrected"
        );
        assert!(
            matches!(&rt.state.notice, Some((words, true)) if words.contains("not an address"))
        );
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.location.editing.is_none());

        // Ctrl+L twice goes back to the crumbs, as in Dolphin.
        key(&mut rt, Key::Command('l'), ctrl);
        key(&mut rt, Key::Command('l'), ctrl);
        assert!(rt.state.location.editing.is_none());
    }

    fn tool(rt: &mut Runtime<Ui>, id: &str) {
        rt.frame(1.0 / 60.0);
        let key = format!("toolbar/{id}");
        let [x, y, w, h] = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "button" && e.path.ends_with(&key))
            .unwrap_or_else(|| panic!("no {key} button"))
            .rect;
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_up(x + w / 2.0, y + h / 2.0);
    }

    #[test]
    fn the_up_and_back_buttons_move_through_the_folders() {
        let (dir, mut rt) = window();
        until(&mut rt, |s| s.pane.status().starts_with("3 items"));
        key(&mut rt, Key::Down, Mods::default());
        key(&mut rt, Key::Enter, Mods::default());
        until(&mut rt, |s| s.title == "Documents");
        tool(&mut rt, "up");
        until(&mut rt, |s| {
            s.pane.location() == Some(dir.path().to_owned())
        });
        tool(&mut rt, "back");
        until(&mut rt, |s| {
            s.pane.location() == Some(dir.path().join("Documents"))
        });
    }
}
