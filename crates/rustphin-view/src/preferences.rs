//! One store of settings for every window (D-029), free of any toolkit
//! (W-114d): read once at start, changed through [`Store::update`], and
//! written in the background, newest change last, so a slow disk never
//! holds the interface. Each folder's own view (W-106c2) lives beside it.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use crate::{
    folder_views::{FolderView, FolderViews},
    location::Location,
    saved_file::{FileIssue, SavedFile},
    settings::{Click, Settings},
    window_size::{Shown, WindowSize},
};

/// The saved settings as they were found.
#[derive(Debug, Default)]
pub struct Loaded {
    /// The settings, or the defaults.
    pub settings: Settings,
    /// Why the settings file must be kept as it is, if so (W-140).
    pub issue: Option<FileIssue>,
    /// Where they are saved; `None` when there is no config directory.
    pub path: Option<PathBuf>,
    /// The file existed.
    pub saved: bool,
    /// KDE's own choice of single-click opening.
    pub kde_single_click: bool,
    /// KDE's animation speed, a duration multiplier (W-174a).
    pub kde_animation_factor: Option<f32>,
    /// Each folder's own view.
    pub folder_views: FolderViews,
    /// Where they are saved.
    pub folder_path: Option<PathBuf>,
    /// Why the folders' views file is kept as it is, if so.
    pub folder_issue: Option<FileIssue>,
    /// The size new windows open at.
    pub window_size: WindowSize,
    /// Where it is saved.
    pub window_path: Option<PathBuf>,
    /// Why the window size file is kept as it is, if so.
    pub window_issue: Option<FileIssue>,
    /// Settings in the file this build did not take as written.
    pub not_understood: Vec<String>,
}

impl Loaded {
    /// Reads the settings, KDE's click setting and the folders' views.
    pub fn read() -> Self {
        let path = rustphin_platform::config::config_dir().map(|dir| dir.join("settings.toml"));
        let read = path
            .as_deref()
            .map_or(Ok(None), rustphin_platform::config::read);
        let saved = matches!(read, Ok(Some(_)));
        let not_understood = match &read {
            Ok(Some(text)) => Settings::not_understood(text),
            _ => Vec::new(),
        };
        let (settings, issue) = Settings::read(read);
        if let Some(issue) = &issue {
            tracing::warn!(%issue, "the settings file is kept for this run");
        }
        let kdeglobals =
            rustphin_platform::kdeglobals::read(rustphin_platform::xdg::config_home().as_deref());
        let kde_single_click = kdeglobals
            .as_deref()
            .is_some_and(rustphin_platform::kdeglobals::single_click);
        let kde_animation_factor = kdeglobals
            .as_deref()
            .and_then(rustphin_platform::kdeglobals::animation_factor);
        let folder_path = rustphin_platform::config::state_dir().map(|dir| dir.join("views.toml"));
        let (folder_views, folder_issue) = FolderViews::read(
            folder_path
                .as_deref()
                .map_or(Ok(None), rustphin_platform::config::read),
        );
        if let Some(issue) = &folder_issue {
            tracing::warn!(%issue, "the folder views file is kept for this run");
        }
        let window_path = rustphin_platform::config::state_dir().map(|dir| dir.join("window.toml"));
        let (window_size, window_issue) = WindowSize::read(
            window_path
                .as_deref()
                .map_or(Ok(None), rustphin_platform::config::read),
        );
        if let Some(issue) = &window_issue {
            tracing::warn!(%issue, "the window size file is kept for this run");
        }
        Self {
            settings,
            issue,
            path,
            saved,
            kde_single_click,
            kde_animation_factor,
            folder_views,
            folder_path,
            folder_issue,
            window_size,
            window_path,
            window_issue,
            not_understood,
        }
    }
}

/// What other programs can change while Rustphin runs: the settings file and
/// KDE's settings (I-17).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outside {
    /// The text of the settings file, when there is one.
    settings: Option<String>,
    kde_single_click: bool,
    kde_animation_factor: Option<f32>,
    /// The name of KDE's icon theme.
    pub icon_theme: Option<String>,
}

impl Outside {
    /// Reads both: `settings` is the settings file, `config_home` holds
    /// `kdeglobals`. Call off the UI thread.
    pub fn read(settings: Option<&Path>, config_home: Option<&Path>) -> Self {
        use rustphin_platform::{config, icons::system_theme_name, kdeglobals};
        let kde = kdeglobals::read(config_home);
        Self {
            settings: settings.and_then(|path| config::read(path).ok().flatten()),
            kde_single_click: kde.as_deref().is_some_and(kdeglobals::single_click),
            kde_animation_factor: kde.as_deref().and_then(kdeglobals::animation_factor),
            icon_theme: config_home.and_then(system_theme_name),
        }
    }
}

/// What a change to the settings asks of the interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Changed {
    /// Something changed.
    pub any: bool,
    /// Text size, hidden-file fading or formats changed: redraw everything.
    pub redraw: bool,
}

/// The settings every window shares.
#[derive(Debug)]
pub struct Store {
    settings: Settings,
    issue: Option<FileIssue>,
    told: bool,
    writer: Option<Writer>,
    /// The writer, while the file that another program changed cannot be
    /// used: nothing is saved over it until it is repaired.
    paused: Option<Writer>,
    /// That file's text.
    kept_for: Option<String>,
    /// What to tell the user of it, and whether it is a problem.
    kept_notice: Option<(String, bool)>,
    saved: bool,
    kde_single_click: bool,
    kde_animation_factor: Option<f32>,
    folder_views: FolderViews,
    folder_writer: Option<Writer>,
    folder_issue: Option<FileIssue>,
    not_understood: Vec<String>,
    view_epoch: u64,
    window_size: WindowSize,
    window_writer: Option<Writer>,
    window_issue: Option<FileIssue>,
}

impl Store {
    /// The store over what was loaded. Settings written by a newer Rustphin
    /// are used but never overwritten; a settings file that could not be
    /// read or is damaged is never overwritten either (W-140).
    pub fn new(loaded: Loaded) -> Self {
        let newer = loaded.settings.is_from_newer_version()
            || matches!(loaded.issue, Some(FileIssue::NewerVersion(_)));
        let kept = newer || loaded.issue.is_some();
        let store = Self {
            writer: loaded.path.filter(|_| !kept).map(Writer::new),
            // The folders' views are kept as the settings are: not over a
            // file this run could not read whole (W-143). Each file answers
            // for itself: a newer settings file says nothing about views.
            folder_writer: loaded
                .folder_path
                .filter(|_| loaded.folder_issue.is_none())
                .map(Writer::new),
            folder_issue: loaded.folder_issue,
            not_understood: loaded.not_understood,
            // Kept as the others are: not over a file this run could not
            // read whole (W-160).
            window_writer: loaded
                .window_path
                .filter(|_| loaded.window_issue.is_none())
                .map(Writer::new),
            window_issue: loaded.window_issue,
            window_size: loaded.window_size,
            settings: loaded.settings,
            issue: loaded.issue,
            told: false,
            paused: None,
            kept_for: None,
            kept_notice: None,
            saved: loaded.saved,
            kde_single_click: loaded.kde_single_click,
            kde_animation_factor: loaded.kde_animation_factor,
            folder_views: loaded.folder_views,
            view_epoch: 0,
        };
        store.apply_globals();
        store
    }

    fn apply_globals(&self) {
        let (dates, units) = self.settings.formats();
        crate::format::set_style(units, dates);
        crate::commands::set_custom(self.settings.shortcuts());
    }

    /// The settings.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Takes up what another program changed. True when something did. A text
    /// that this process saved is not taken: a later change can be on its way
    /// to the file. Nor is one that cannot be used: that file is kept, and
    /// nothing is saved, until it is repaired.
    pub fn adopt(&mut self, outside: &Outside) -> bool {
        let kde = (outside.kde_single_click, outside.kde_animation_factor);
        let mut changed = kde != (self.kde_single_click, self.kde_animation_factor);
        (self.kde_single_click, self.kde_animation_factor) = kde;
        // Without a writer the file is kept as it was at the start.
        // While nothing is saved here, any text is another program's.
        let writer = self.writer.as_ref();
        let theirs = outside.settings.as_ref().filter(|text| {
            self.paused.is_some() || writer.is_some_and(|writer| !writer.wrote(text))
        });
        if let Some(text) = theirs {
            let (settings, issue) = Settings::read(Ok(Some(text.clone())));
            if let Some(issue) = issue {
                if let Some(writer) = self.writer.take() {
                    self.paused = Some(writer);
                }
                let notice = match &issue {
                    FileIssue::Damaged(_) => "Settings are damaged. Saving settings is off; the file was kept. Repair settings.toml to go on.".to_owned(),
                    issue => issue.notice(SavedFile::Settings),
                };
                if self.kept_for.as_ref() != Some(text) {
                    self.kept_for = Some(text.clone());
                    self.kept_notice = Some((notice, true));
                }
                self.issue = Some(issue);
                return changed;
            }
            if let Some(writer) = self.paused.take() {
                self.writer = Some(writer);
                self.issue = None;
                self.kept_for = None;
                self.kept_notice = Some(("Settings are saved again.".to_owned(), false));
            }
            if settings != self.settings {
                self.settings = settings;
                self.saved = true;
                self.view_epoch += 1;
                self.apply_globals();
                changed = true;
            }
        }
        changed
    }

    /// Why the settings file is kept as another program left it, or that it
    /// is saved again; and whether that is a problem. Once.
    pub fn take_kept_notice(&mut self) -> Option<(String, bool)> {
        self.kept_notice.take()
    }

    /// Whether one click opens entries: the choice in Settings, or KDE's.
    pub fn opens_with_one_click(&self) -> bool {
        self.settings
            .click()
            .map_or(self.kde_single_click, |click| click == Click::Single)
    }

    /// How the window animates: Settings' choice, with KDE's speed under
    /// *Follow KDE* (W-174a).
    pub fn motion(&self) -> crate::motion::Motion {
        crate::motion::resolve(
            self.settings.animations(),
            self.settings.animation_speed(),
            self.kde_animation_factor,
        )
    }

    /// KDE's own single-click choice.
    pub fn kde_single_click(&self) -> bool {
        self.kde_single_click
    }

    /// Where the settings are saved; `None` when they are not.
    pub fn path(&self) -> Option<&Path> {
        self.writer.as_ref().map(|writer| writer.path.as_path())
    }

    /// What Settings' About page says of where the settings are saved.
    pub fn saving(&self) -> String {
        match (self.path(), &self.issue) {
            (Some(path), _) => {
                format!("{} (made when you first change a setting)", path.display())
            }
            (None, Some(issue)) => format!("Not saved: {}", issue.notice(SavedFile::Settings)),
            (None, None) if self.settings.is_from_newer_version() => {
                "Not saved: a newer Rustphin wrote the settings file.".to_owned()
            }
            (None, None) => "Not saved: there is no configuration folder.".to_owned(),
        }
    }

    /// What to tell the user, the first time this is asked: why each of
    /// the settings, folder views and window size files is kept rather
    /// than replaced, for those that are.
    pub fn take_notices(&mut self) -> Vec<String> {
        if self.told {
            return Vec::new();
        }
        self.told = true;
        let mut notices: Vec<String> = [
            (&self.issue, SavedFile::Settings),
            (&self.folder_issue, SavedFile::FolderViews),
            (&self.window_issue, SavedFile::WindowSize),
        ]
        .into_iter()
        .filter_map(|(issue, file)| issue.as_ref().map(|issue| issue.notice(file)))
        .collect();
        if !self.not_understood.is_empty() {
            notices.push(format!(
                "Some settings in settings.toml were not understood and use their defaults: {}. They are replaced the next time a setting changes.",
                self.not_understood.join(", ")
            ));
        }
        notices
    }

    /// Where the folders' views are saved; `None` when they are not.
    #[cfg(test)]
    pub fn folder_views_path(&self) -> Option<&Path> {
        self.folder_writer
            .as_ref()
            .map(|writer| writer.path.as_path())
    }

    /// Whether a settings file exists.
    pub fn saved(&self) -> bool {
        self.saved
    }

    /// Changes the settings and saves them in the background.
    pub fn update(&mut self, change: impl FnOnce(&mut Settings)) -> Changed {
        let mut next = self.settings.clone();
        change(&mut next);
        if next == self.settings {
            return Changed::default();
        }
        let redraw = (next.text_size(), next.hidden_opacity(), next.formats())
            != (
                self.settings.text_size(),
                self.settings.hidden_opacity(),
                self.settings.formats(),
            );
        self.settings = next;
        self.apply_globals();
        if let Some(writer) = &self.writer {
            writer.job(self.settings.to_toml()).spawn();
            self.saved = true;
        }
        Changed { any: true, redraw }
    }

    /// [`Self::update`] of the default view: open panes take it up.
    pub fn update_default_view(&mut self, change: impl FnOnce(&mut Settings)) -> Changed {
        self.view_epoch += 1;
        let mut changed = self.update(change);
        changed.any = true;
        changed
    }

    /// Counts changes of the default view.
    pub fn view_epoch(&self) -> u64 {
        self.view_epoch
    }

    /// The view remembered for the folder at `location`.
    pub fn folder_view(&self, location: &str) -> Option<FolderView> {
        self.folder_views.get(location)
    }

    /// Remembers a folder's view and saves the list in the background.
    pub fn set_folder_view(&mut self, location: String, view: FolderView) {
        if !self.folder_views.set(location, view) {
            return;
        }
        if let Some(writer) = &self.folder_writer {
            writer.job(self.folder_views.to_toml()).spawn();
        }
    }
}

impl Store {
    /// The view a pane takes on arriving in `folder` while each folder keeps
    /// its own view (Settings, Views): its own, or the default for one never
    /// set. `None` while every folder shares the default view.
    pub fn view_for(&self, folder: &Path) -> Option<FolderView> {
        self.settings().per_folder().then(|| {
            self.folder_view(&Location::Folder(folder.to_owned()).to_saved())
                .unwrap_or_else(|| self.default_view())
        })
    }

    /// The default view as the settings hold it.
    pub fn default_view(&self) -> FolderView {
        let settings = self.settings();
        FolderView {
            mode: settings.mode(),
            zoom: settings.zoom(),
            options: settings.options(),
        }
    }

    /// Keeps a pane's view: as `folder`'s own while each folder keeps its
    /// view, else as the default (D-029).
    pub fn save_view(&mut self, folder: &Path, view: FolderView) {
        if self.settings().per_folder() && !folder.as_os_str().is_empty() {
            self.set_folder_view(Location::Folder(folder.to_owned()).to_saved(), view);
        } else {
            self.update(|settings| settings.set_view(view.mode, view.zoom, view.options));
        }
    }
}

impl Store {
    /// The size a new window opens at.
    pub fn window_size(&self) -> WindowSize {
        self.window_size
    }

    /// Where the window size is saved; `None` when it is not.
    #[cfg(test)]
    pub fn window_size_path(&self) -> Option<&Path> {
        self.window_writer
            .as_ref()
            .map(|writer| writer.path.as_path())
    }

    /// Remembers a window's size after it changed, and saves it in the
    /// background when it differs from what is saved.
    pub fn set_window_size(&mut self, width: i32, height: i32, shown: Shown) {
        let next = self.window_size.after(width, height, shown);
        if next == self.window_size {
            return;
        }
        self.window_size = next;
        if let Some(writer) = &self.window_writer {
            writer.job(next.to_toml()).spawn();
        }
    }
}

/// Writes one file, the newest text winning.
#[derive(Debug, Clone)]
struct Writer {
    path: PathBuf,
    latest: Arc<AtomicU64>,
    lock: Arc<Mutex<()>>,
    /// The last texts that were to be written.
    texts: Arc<Mutex<VecDeque<String>>>,
}

/// How many of its texts a [`Writer`] knows again.
const KNOWN_TEXTS: usize = 32;

struct Job {
    writer: Writer,
    number: u64,
    text: String,
}

impl Writer {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            latest: Arc::new(AtomicU64::new(0)),
            lock: Arc::new(Mutex::new(())),
            texts: Arc::default(),
        }
    }

    /// Whether `text` came from here.
    fn wrote(&self, text: &str) -> bool {
        let texts = self.texts.lock().unwrap_or_else(PoisonError::into_inner);
        texts.iter().any(|known| known == text)
    }

    fn job(&self, text: String) -> Job {
        let mut texts = self.texts.lock().unwrap_or_else(PoisonError::into_inner);
        if texts.len() == KNOWN_TEXTS {
            texts.pop_front();
        }
        texts.push_back(text.clone());
        drop(texts);
        Job {
            writer: self.clone(),
            number: self.latest.fetch_add(1, Ordering::SeqCst) + 1,
            text,
        }
    }
}

impl Job {
    fn spawn(self) {
        let spawned = std::thread::Builder::new()
            .name("save-settings".into())
            .spawn(move || self.run());
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start saving the settings");
        }
    }

    /// Writes the text unless a newer job has been made since.
    fn run(self) {
        let _one_at_a_time = self
            .writer
            .lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if self.writer.latest.load(Ordering::SeqCst) != self.number {
            return;
        }
        if let Err(error) =
            rustphin_platform::config::write_atomic(&self.writer.path, self.text.as_bytes())
        {
            tracing::warn!(%error, path = %self.writer.path.display(), "could not save the settings");
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::layout::ViewMode;

    /// I-17: a change to the file showed after the next start only.
    #[test]
    fn a_change_that_another_program_made_is_taken_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let mut store = Store::new(Loaded {
            path: Some(path.clone()),
            ..Loaded::default()
        });
        let read = || Outside::read(Some(&path), Some(dir.path()));
        assert!(!store.adopt(&read()), "nothing there");
        let theirs = |limit_mb| {
            let mut settings = Settings::default();
            settings.set_previews(crate::settings::Previews {
                shown: true,
                limit_mb,
            });
            std::fs::write(&path, settings.to_toml()).unwrap();
        };
        theirs(10);
        assert!(store.adopt(&read()));
        assert_eq!(store.settings().previews().limit_mb, 10);
        assert!(!store.adopt(&read()), "once");
        // Damaged, or from a newer Rustphin: what is used stays, and so does
        // the file, which the next change here replaced.
        for text in ["[view", "version = 999\n"] {
            std::fs::write(&path, text).unwrap();
            assert!(!store.adopt(&read()));
            assert_eq!(store.settings().previews().limit_mb, 10);
            assert!(store.path().is_none(), "nothing is saved over it");
            let (notice, problem) = store.take_kept_notice().unwrap();
            assert!(problem && notice.contains("settings.toml"), "{notice}");
            assert!(!store.adopt(&read()));
            assert!(store.take_kept_notice().is_none(), "said once");
        }
        theirs(20);
        assert!(store.adopt(&read()), "repaired");
        assert_eq!(store.path(), Some(path.as_path()));
        assert!(!store.take_kept_notice().unwrap().1);
        // Also with a text that came from here.
        let ours = store.settings().to_toml();
        let _ = store.writer.as_ref().unwrap().job(ours.clone());
        std::fs::write(&path, "[view").unwrap();
        assert!(!store.adopt(&read()) && store.path().is_none());
        std::fs::write(&path, ours).unwrap();
        store.adopt(&read());
        assert!(store.path().is_some());
        std::fs::write(dir.path().join("kdeglobals"), "[KDE]\nSingleClick=true\n").unwrap();
        assert!(store.adopt(&read()));
        assert!(store.kde_single_click());
    }

    /// The file can be behind what the user chose a moment ago.
    #[test]
    fn a_text_that_was_saved_here_does_not_come_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::new(Loaded {
            path: Some(dir.path().join("settings.toml")),
            ..Loaded::default()
        });
        let limit = |limit_mb| crate::settings::Previews {
            shown: true,
            limit_mb,
        };
        store.update(|settings| settings.set_previews(limit(10)));
        let first = Outside {
            settings: Some(store.settings().to_toml()),
            ..Outside::default()
        };
        store.update(|settings| settings.set_previews(limit(100)));
        assert!(!store.adopt(&first));
        assert_eq!(store.settings().previews().limit_mb, 100);
    }

    fn icons_view(store: &Store) -> FolderView {
        let default = store.default_view();
        FolderView {
            mode: ViewMode::Icons,
            zoom: 4,
            options: rustphin_core::ViewOptions {
                details: false,
                ..default.options
            },
        }
    }

    #[test]
    fn with_one_view_for_all_folders_a_pane_s_view_becomes_the_default() {
        let mut store = Store::new(Loaded::default());
        assert_eq!(store.view_for(Path::new("/srv/a")), None);
        let view = icons_view(&store);
        store.save_view(Path::new("/srv/a"), view);
        assert_eq!(store.default_view(), view);
        assert_eq!(
            store.folder_view(&Location::Folder("/srv/a".into()).to_saved()),
            None
        );
    }

    #[test]
    fn with_a_view_per_folder_each_keeps_its_own_and_others_take_the_default() {
        let mut store = Store::new(Loaded::default());
        store.update(|settings| settings.set_per_folder(true));
        let default = store.default_view();
        assert_eq!(store.view_for(Path::new("/srv/a")), Some(default));
        let view = icons_view(&store);
        store.save_view(Path::new("/srv/a"), view);
        assert_eq!(store.view_for(Path::new("/srv/a")), Some(view));
        assert_eq!(store.view_for(Path::new("/srv/b")), Some(default));
        assert_eq!(store.default_view(), default, "the default is untouched");
    }

    #[test]
    fn only_the_newest_text_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let writer = Writer::new(dir.path().join("settings.toml"));
        let old = writer.job("old".into());
        let new = writer.job("new".into());
        old.run();
        assert!(!dir.path().join("settings.toml").exists());
        new.run();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("settings.toml")).unwrap(),
            "new"
        );
    }

    #[test]
    fn a_change_says_whether_everything_must_be_redrawn() {
        let mut store = Store::new(Loaded::default());
        assert_eq!(store.update(|_| {}), Changed::default());
        let changed = store.update(|settings| settings.set_keep_running(false));
        assert!(changed.any && !changed.redraw);
        let opacity = store.settings().hidden_opacity();
        let changed = store.update(|settings| {
            settings.set_appearance(
                settings.look(),
                settings.title_bar(),
                settings.text_size(),
                opacity + 10,
            );
        });
        assert!(changed.redraw);
    }

    fn loaded_at(dir: &Path, text: &str) -> Loaded {
        let (settings, issue) = Settings::read(Ok(Some(text.to_owned())));
        Loaded {
            settings,
            issue,
            path: Some(dir.join("settings.toml")),
            saved: true,
            ..Loaded::default()
        }
    }

    #[test]
    fn a_readable_settings_file_is_saved_to() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::new(loaded_at(dir.path(), "version = 3\n"));
        assert_eq!(
            store.path(),
            Some(dir.path().join("settings.toml").as_path())
        );
        assert!(store.take_notices().is_empty());
    }

    /// A value this build does not know stands at its default and the user
    /// is told which, once; the file is still saved to (it is only lenient).
    #[test]
    fn settings_not_understood_are_named() {
        let dir = tempfile::tempdir().unwrap();
        // Every setting as this build writes them: all understood.
        let whole = Settings::default()
            .to_toml()
            .replace("version = 0", "version = 3");
        assert!(whole.contains("version = 3"), "{whole}");
        assert!(Settings::not_understood(&whole).is_empty());
        let text = whole.replace("animations = \"follow-kde\"", "animations = \"wild\"");
        assert!(text.contains("\"wild\""), "{text}");
        let mut loaded = loaded_at(dir.path(), &text);
        loaded.not_understood = Settings::not_understood(&text);
        let mut store = Store::new(loaded);
        let notices = store.take_notices();
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert!(
            notices[0].contains(": appearance.animations."),
            "{notices:?}"
        );
        assert!(store.path().is_some(), "still saved to");
        assert!(store.take_notices().is_empty(), "told once");
    }

    #[test]
    fn a_damaged_settings_file_is_kept_and_the_user_told_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::new(loaded_at(dir.path(), "[view]\nmode = \"sideways\"\n"));
        assert_eq!(store.settings(), &Settings::default());
        store.update(|settings| settings.set_keep_running(false));
        assert_eq!(store.path(), None, "nothing is written over the file");
        let notice = store.take_notices().remove(0);
        assert!(notice.starts_with("Settings are damaged."), "{notice}");
        assert!(store.take_notices().is_empty());
        assert!(
            store
                .saving()
                .starts_with("Not saved: Settings are damaged.")
        );
    }

    #[test]
    fn a_newer_settings_file_is_used_but_never_written() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::new(loaded_at(
            dir.path(),
            "version = 4\n[general]\nkeep_running = false\n",
        ));
        assert!(!store.settings().keep_running());
        assert_eq!(store.path(), None);
        assert!(
            store
                .take_notices()
                .remove(0)
                .starts_with("Settings use a newer file format.")
        );
    }

    /// A damaged folder views file and a damaged window size file: the
    /// user hears about both, not only the first.
    #[test]
    fn every_kept_file_is_told() {
        let dir = tempfile::tempdir().unwrap();
        let (folder_views, folder_issue) = FolderViews::read(Ok(Some("[ not toml".into())));
        let (window_size, window_issue) = WindowSize::read(Ok(Some("width = [".into())));
        let mut store = Store::new(Loaded {
            folder_views,
            folder_issue,
            window_size,
            window_issue,
            path: Some(dir.path().join("settings.toml")),
            ..Loaded::default()
        });
        let notices = store.take_notices();
        assert_eq!(notices.len(), 2, "{notices:?}");
        assert!(store.take_notices().is_empty(), "told once");
    }

    #[test]
    fn an_unreadable_settings_file_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (settings, issue) = Settings::read(Err(std::io::ErrorKind::PermissionDenied.into()));
        let mut store = Store::new(Loaded {
            settings,
            issue,
            path: Some(dir.path().join("settings.toml")),
            ..Loaded::default()
        });
        assert_eq!(store.path(), None);
        assert!(
            store
                .take_notices()
                .remove(0)
                .starts_with("Settings could not be read.")
        );
    }

    fn views_at(dir: &Path, saved: std::io::Result<Option<String>>) -> Loaded {
        let (folder_views, folder_issue) = FolderViews::read(saved);
        Loaded {
            folder_views,
            folder_issue,
            folder_path: Some(dir.join("views.toml")),
            ..Loaded::default()
        }
    }

    #[test]
    fn a_readable_views_file_is_saved_to() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(views_at(dir.path(), Ok(Some("version = 1\n".to_owned()))));
        assert_eq!(
            store.folder_views_path(),
            Some(dir.path().join("views.toml").as_path())
        );
    }

    #[test]
    fn a_damaged_views_file_is_kept_and_the_user_told() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::new(views_at(
            dir.path(),
            Ok(Some("folders = [ not toml".to_owned())),
        ));
        assert_eq!(
            store.folder_views_path(),
            None,
            "nothing is written over the file"
        );
        let notice = store.take_notices().remove(0);
        assert!(notice.starts_with("Folder views are damaged."), "{notice}");
    }

    #[test]
    fn an_unreadable_or_newer_views_file_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let unreadable = Store::new(views_at(
            dir.path(),
            Err(std::io::ErrorKind::PermissionDenied.into()),
        ));
        let newer = Store::new(views_at(dir.path(), Ok(Some("version = 9\n".to_owned()))));
        assert_eq!(unreadable.folder_views_path(), None);
        assert_eq!(newer.folder_views_path(), None);
    }

    /// Settings written by a newer Rustphin are kept; a readable views
    /// file beside them is still saved to.
    #[test]
    fn a_newer_settings_file_does_not_stop_saving_folder_views() {
        let dir = tempfile::tempdir().unwrap();
        let (settings, issue) = Settings::read(Ok(Some("version = 9\n".to_owned())));
        let store = Store::new(Loaded {
            settings,
            issue,
            path: Some(dir.path().join("settings.toml")),
            ..views_at(dir.path(), Ok(None))
        });
        assert_eq!(store.path(), None, "the settings are kept");
        assert_eq!(
            store.folder_views_path(),
            Some(dir.path().join("views.toml").as_path())
        );
    }

    fn window_at(dir: &Path, text: &str) -> Loaded {
        let (window_size, window_issue) = WindowSize::read(Ok(Some(text.to_owned())));
        Loaded {
            window_size,
            window_issue,
            window_path: Some(dir.join("window.toml")),
            ..Loaded::default()
        }
    }

    #[test]
    fn new_windows_open_at_the_size_last_given_to_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::new(window_at(
            dir.path(),
            "version = 1\nwidth = 1200\nheight = 800\n",
        ));
        assert_eq!(store.window_size().width, 1200);
        assert_eq!(
            store.window_size_path(),
            Some(dir.path().join("window.toml").as_path())
        );
        store.set_window_size(1500, 950, Shown::Windowed);
        store.set_window_size(2560, 1400, Shown::Maximised);
        assert_eq!(
            store.window_size(),
            WindowSize {
                width: 1500,
                height: 950,
                maximised: true
            }
        );
    }

    #[test]
    fn a_damaged_window_size_file_is_kept_and_the_user_told() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::new(window_at(dir.path(), "width = [ not toml"));
        assert_eq!(store.window_size_path(), None);
        store.set_window_size(1500, 950, Shown::Windowed);
        assert_eq!(store.window_size().width, 1500, "used for this run");
        let notice = store.take_notices().remove(0);
        assert!(notice.starts_with("Window sizes are damaged."), "{notice}");
    }

    #[test]
    fn one_click_follows_settings_then_kde() {
        let kde = Store::new(Loaded {
            kde_single_click: true,
            ..Loaded::default()
        });
        assert!(kde.opens_with_one_click());
        let mut chosen = kde;
        chosen.update(|settings| settings.set_click(Some(Click::Double)));
        assert!(!chosen.opens_with_one_click());
    }

    #[test]
    fn motion_follows_kde_until_settings_choose() {
        let kde_off = Store::new(Loaded {
            kde_animation_factor: Some(0.0),
            ..Loaded::default()
        });
        assert!(kde_off.motion().off);
        let mut chosen = kde_off;
        chosen.update(|settings| settings.set_animations(crate::motion::Animations::Full, 200));
        assert!(!chosen.motion().off);
        assert_eq!(chosen.motion().speed, 2.0);
    }
}
