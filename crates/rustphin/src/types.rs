//! The desktop's file types, icon theme and applications on RUNE (W-173d,
//! W-173f), read once in the background and shared by every window, as the
//! Qt app's `types.rs` does: which type a name has, which theme icon draws
//! it, which applications open it. Icons are loaded
//! through RUNE's `ImageCache` and kept alive here, since the cache only shares
//! handles someone holds.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock, RwLock,
        atomic::{AtomicU64, Ordering},
    },
};

use rune::{Image, ImageCache, Waker};
use rustphin_platform::{
    apps::{Application, Associations},
    icons::IconTheme,
    mime::MimeDb,
    properties::Accounts,
    xdg,
};

/// The icon theme when the desktop names none.
const DEFAULT_THEME: &str = "breeze-dark";

/// Size of an application's icon in menus.
const APP_ICON_SIZE: u32 = rustphin_view::metrics::size::ICON as u32;

/// File types, the icon theme and the applications.
pub struct Types {
    /// File types by name.
    pub mimes: MimeDb,
    /// Users' and groups' names, for the Owner and Group columns.
    pub accounts: Accounts,
    /// The icon theme and what comes from it; KDE can change it at any time.
    themed: RwLock<Arc<Themed>>,
    /// Type descriptions already looked up, by type.
    descriptions: std::sync::Mutex<HashMap<String, Arc<str>>>,
    /// Background lookup channel so uncached MIME XML reads never block the UI thread.
    desc_tx: flume::Sender<(String, Option<Waker>)>,
    apps: Associations,
    /// Defaults the user set during this run (W-169), type to desktop id:
    /// the desktop files are not read again for them.
    chosen_defaults: std::sync::Mutex<HashMap<String, String>>,
}

/// The icon theme, and the icon file of each application in it.
struct Themed {
    name: String,
    theme: IconTheme,
    app_icons: HashMap<String, PathBuf>,
}

impl Themed {
    fn new(name: String, theme: IconTheme, apps: &Associations) -> Self {
        let app_icons = apps
            .all()
            .filter_map(|app| {
                let icon = theme.find_app_icon(app.icon.as_deref()?, APP_ICON_SIZE)?;
                Some((app.id.clone(), icon))
            })
            .collect();
        Self {
            name,
            theme,
            app_icons,
        }
    }
}

/// Counts changes of the icon theme.
static THEMES: AtomicU64 = AtomicU64::new(0);

/// KDE's icon theme is `name` now: loads it when it is another one. True when
/// it is. Call off the UI thread.
pub fn follow_theme(name: Option<&str>) -> bool {
    let Some(types) = get() else {
        // Not read yet: the reader takes the name that it finds.
        return false;
    };
    let name = name.unwrap_or(DEFAULT_THEME);
    if types.themed().name == name {
        return false;
    }
    let theme = IconTheme::load(name, &xdg::data_dirs());
    let themed = Arc::new(Themed::new(name.to_owned(), theme, &types.apps));
    *types
        .themed
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = themed;
    THEMES.fetch_add(1, Ordering::Relaxed);
    true
}

static TYPES: OnceLock<Arc<Types>> = OnceLock::new();
/// The windows to wake once it is read.
static WAITING: std::sync::Mutex<Vec<Waker>> = std::sync::Mutex::new(Vec::new());

/// Whether the database arrived since a window that had `drawn` it or not
/// last looked: that window draws again then, without an input to prompt
/// it (W-200).
pub fn arrived(drawn: &mut bool) -> bool {
    let ready = get().is_some();
    std::mem::replace(drawn, ready) != ready
}

fn waiting() -> std::sync::MutexGuard<'static, Vec<Waker>> {
    WAITING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The database once it is read; `None` until then.
pub fn get() -> Option<&'static Arc<Types>> {
    TYPES.get()
}

/// Starts reading the database in the background (once per process); each
/// window's `wake` is called when it is ready.
pub fn load(wake: Waker) {
    static STARTED: OnceLock<()> = OnceLock::new();
    {
        let mut waiting = waiting();
        // Under the lock the reader takes after setting it, so none is left.
        if get().is_some() {
            return;
        }
        waiting.push(wake);
    }
    if STARTED.set(()).is_err() {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("rustphin-types".into())
        .spawn(move || {
            let data_dirs = xdg::data_dirs();
            let config_dirs = xdg::config_dirs();
            let theme_name = xdg::config_home()
                .and_then(|config| rustphin_platform::icons::system_theme_name(&config))
                .unwrap_or_else(|| DEFAULT_THEME.to_owned());
            // Load independent desktop databases in parallel at startup.
            let (theme, apps, mimes, accounts) = std::thread::scope(|scope| {
                let admin_handle = scope.spawn(crate::admin::check_installed);
                let apps_handle = scope.spawn(|| Associations::load(&config_dirs, &data_dirs));
                let mimes_handle = scope.spawn(|| MimeDb::load(&data_dirs));
                let accounts_handle = scope.spawn(Accounts::load);
                let theme = IconTheme::load(&theme_name, &data_dirs);
                let _ = admin_handle.join();
                let apps = apps_handle
                    .join()
                    .unwrap_or_else(|_| Associations::load(&config_dirs, &data_dirs));
                let mimes = mimes_handle
                    .join()
                    .unwrap_or_else(|_| MimeDb::load(&data_dirs));
                let accounts = accounts_handle.join().unwrap_or_else(|_| Accounts::load());
                (theme, apps, mimes, accounts)
            });
            let themed = Arc::new(Themed::new(theme_name, theme, &apps));
            let (desc_tx, desc_rx) = flume::unbounded::<(String, Option<Waker>)>();
            let types = Arc::new(Types {
                mimes,
                accounts,
                themed: RwLock::new(themed),
                descriptions: std::sync::Mutex::default(),
                desc_tx,
                apps,
                chosen_defaults: std::sync::Mutex::default(),
            });
            let _ = TYPES.set(Arc::clone(&types));
            let _ = std::thread::Builder::new()
                .name("rustphin-mime-desc".into())
                .spawn(move || {
                    while let Ok((mime, wake)) = desc_rx.recv() {
                        let text: Arc<str> = types.mimes.description(&mime).into();
                        let mut known = types
                            .descriptions
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        let changed = known.get(&mime).is_none_or(|prev| prev != &text);
                        known.insert(mime, text);
                        drop(known);
                        if changed && let Some(wake) = wake {
                            wake();
                        }
                    }
                });
            #[cfg(not(test))]
            crate::services::read();
            let woken = std::mem::take(&mut *waiting());
            for wake in woken {
                wake();
            }
        });
    if let Err(error) = spawned {
        eprintln!("rustphin: file types will not be read: {error}");
    }
}

impl Types {
    /// The applications registered for `mime`, the default first.
    pub fn applications(&self, mime: &str) -> Vec<Application> {
        let mut apps = self.apps.for_type(mime);
        let chosen = self
            .chosen_defaults
            .lock()
            .ok()
            .and_then(|chosen| chosen.get(mime).cloned());
        if let Some(chosen) = chosen {
            rustphin_view::app_chooser::put_first(&mut apps, self.apps.get(&chosen), &chosen);
        }
        apps
    }

    /// Every installed application, in no particular order.
    pub fn all_applications(&self) -> Vec<Application> {
        self.apps.all().cloned().collect()
    }

    /// Notes that `id` is now the default for `mime` (written to the
    /// user's `mimeapps.list` by the caller).
    pub fn chose_default(&self, mime: &str, id: &str) {
        if let Ok(mut chosen) = self.chosen_defaults.lock() {
            chosen.insert(mime.to_owned(), id.to_owned());
        }
    }

    fn themed(&self) -> Arc<Themed> {
        let themed = self.themed.read();
        Arc::clone(&themed.unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// An application's icon file.
    pub fn app_icon(&self, id: &str) -> Option<PathBuf> {
        self.themed().app_icons.get(id).cloned()
    }

    /// The file of the icon `name` (a theme's name or a path), at a menu's
    /// size. Looks in the theme's folders: call it off the UI thread.
    #[cfg(not(test))]
    pub fn named_icon(&self, name: &str) -> Option<PathBuf> {
        self.themed().theme.find_app_icon(name, APP_ICON_SIZE)
    }

    /// Whether `mime` is a kind of plain text.
    pub fn is_text(&self, mime: &str) -> bool {
        self.apps.is_a(mime, "text/plain")
    }

    /// The type of an entry named `name`.
    pub fn mime(&self, name: &[u8], is_folder: bool) -> &str {
        self.mimes.mime_type(name, is_folder)
    }

    /// What `mime` is called ("PNG image"), reading XML synchronously when not
    /// cached yet. Prefer [`Self::description_nonblocking`] on the UI thread.
    pub fn description(&self, mime: &str) -> Arc<str> {
        let mut known = self
            .descriptions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(found) = known.get(mime) {
            return Arc::clone(found);
        }
        let text: Arc<str> = self.mimes.description(mime).into();
        known.insert(mime.to_owned(), Arc::clone(&text));
        text
    }

    /// UI-thread lookup for the Type column: returns the cached description
    /// with zero heap allocation on a hit, or queues the XML read off the UI
    /// thread and wakes the window when it arrives.
    pub fn description_nonblocking(&self, mime: &str, wake: Option<&Waker>) -> Arc<str> {
        let mut known = self
            .descriptions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(found) = known.get(mime) {
            return Arc::clone(found);
        }
        let placeholder: Arc<str> = Arc::from(mime);
        known.insert(mime.to_owned(), Arc::clone(&placeholder));
        drop(known);
        let _ = self.desc_tx.send((mime.to_owned(), wake.cloned()));
        placeholder
    }

    /// The theme's icon file for `mime` at `size` pixels: the type's own
    /// names, most specific first, then the generic folder or file icon.
    pub fn icon_path(&self, mime: &str, is_folder: bool, size: u32) -> Option<PathBuf> {
        let mut names = self.mimes.icon_names(mime);
        names.push(generic_icon(is_folder).to_owned());
        self.themed().theme.find(&names, size)
    }
}

/// The theme's name for a folder or a file of no known type.
pub fn generic_icon(is_folder: bool) -> &'static str {
    if is_folder {
        "folder"
    } else {
        "text-x-generic"
    }
}

type PathCache = HashMap<(bool, u32), HashMap<String, Option<PathBuf>>>;
type ImageMap = HashMap<(u32, u32), HashMap<PathBuf, Image>>;

/// One window's loaded icons: the theme file of each (type, size) and its
/// image, kept alive while the window lives.
pub struct Icons {
    cache: ImageCache,
    /// The change of the icon theme that `paths` is from.
    theme: Cell<u64>,
    /// Two-level cache keyed by `(is_folder, pixels)` then `mime` so lookups
    /// take `&str` with zero heap allocation on cache hits.
    paths: RefCell<PathCache>,
    /// Two-level cache keyed by `(size_bits, scale_bits)` then `PathBuf` so
    /// lookups take `&Path` with zero heap allocation on cache hits.
    images: RefCell<ImageMap>,
    /// Each running operation's speed graph, as last drawn and what from.
    graphs: RefCell<HashMap<String, (Vec<u32>, Image)>>,
    /// Rustphin's own icon, at the size and scale last asked for.
    mark: RefCell<Option<((u32, u32), Image)>>,
}

impl Icons {
    /// Icons loaded on RUNE's image worker; `wake` redraws when one is ready.
    pub fn new(wake: Waker) -> Self {
        Self {
            cache: ImageCache::new(wake),
            theme: Cell::new(THEMES.load(Ordering::Relaxed)),
            paths: RefCell::default(),
            images: RefCell::default(),
            graphs: RefCell::default(),
            mark: RefCell::default(),
        }
    }

    /// The icon of an entry named `name` at `size` points and `scale`
    /// device pixels per point, once the types are read and the theme has
    /// one; `None` means drawing the interface's own icon instead.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn entry(&self, name: &[u8], is_folder: bool, size: f32, scale: f32) -> Option<Image> {
        let types = get()?;
        let mime = types.mime(name, is_folder);
        self.entry_for_mime(types, mime, is_folder, size, scale)
    }

    /// Like [`Self::entry`], reusing an already-resolved MIME type so a row
    /// does not classify its name multiple times per frame.
    pub fn entry_for_mime(
        &self,
        types: &Types,
        mime: &str,
        is_folder: bool,
        size: f32,
        scale: f32,
    ) -> Option<Image> {
        let pixels = (size * scale).round().max(1.0) as u32;
        let bucket_key = (is_folder, pixels);
        let theme = THEMES.load(Ordering::Relaxed);
        if self.theme.replace(theme) != theme {
            self.paths.borrow_mut().clear();
        }
        {
            let paths = self.paths.borrow();
            if let Some(found) = paths.get(&bucket_key).and_then(|bucket| bucket.get(mime)) {
                return found.as_deref().map(|path| self.image(path, size, scale));
            }
        }
        let resolved = types.icon_path(mime, is_folder, pixels);
        let image = resolved
            .as_deref()
            .map(|path| self.image(path, size, scale));
        self.paths
            .borrow_mut()
            .entry(bucket_key)
            .or_default()
            .insert(mime.to_owned(), resolved);
        image
    }

    /// A picture file or icon at `size` points, kept while the window lives.
    pub fn picture(&self, path: &Path, size: f32, scale: f32) -> Image {
        self.image(path, size, scale)
    }

    /// Rustphin's own icon at `size` points, for the title bar (W-217) and
    /// About: `assets/rustphin.svg`, the brand kit's app icon.
    pub fn mark(&self, size: f32, scale: f32) -> Image {
        let key = (size.to_bits(), scale.to_bits());
        let mut mark = self.mark.borrow_mut();
        match mark.as_ref() {
            Some((kept, image)) if *kept == key => image.clone(),
            _ => {
                let svg: &[u8] = include_bytes!("../../../assets/rustphin.svg");
                let image = self.cache.svg(svg, size, scale);
                *mark = Some((key, image.clone()));
                image
            }
        }
    }

    /// A drive's usage ring `side` points square: `used` of it (0 to 1) in
    /// `fill` over `track`, or the dashed empty ring of a drive not mounted.
    /// Made once per fill (to a tenth of a percent) and colour.
    pub fn ring(
        &self,
        used: Option<f64>,
        track: rustphin_view::colors::Color,
        fill: rustphin_view::colors::Color,
        side: f32,
        scale: f32,
    ) -> Image {
        self.ring_of(
            used,
            track,
            fill,
            side,
            rustphin_view::metrics::size::PLACE_RING_STROKE,
            scale,
        )
    }

    /// A usage ring as [`Icons::ring`], with a stroke of `stroke` points
    /// (a drive's Properties draws a larger one).
    pub fn ring_of(
        &self,
        used: Option<f64>,
        track: rustphin_view::colors::Color,
        fill: rustphin_view::colors::Color,
        side: f32,
        stroke: f32,
        scale: f32,
    ) -> Image {
        let pixels = (side * scale).round().max(1.0) as u32;
        let stroke_points = stroke;
        let stroke = stroke * scale;
        let permille = used.map(|used| (used.clamp(0.0, 1.0) * 1000.0).round() as u32);
        let size_key = (side.to_bits(), scale.to_bits());
        let ring_key = PathBuf::from(format!(
            "ring:{permille:?}:{}:{:?}:{:?}",
            stroke_points,
            (fill.r.to_bits(), fill.g.to_bits(), fill.b.to_bits()),
            (track.r.to_bits(), track.g.to_bits(), track.b.to_bits())
        ));
        self.images
            .borrow_mut()
            .entry(size_key)
            .or_default()
            .entry(ring_key)
            .or_insert_with(|| {
                let used = permille.map(|permille| f64::from(permille) / 1000.0);
                let rgba = crate::ring::pixels(pixels, stroke, used, track, fill);
                self.cache.rgba(pixels, pixels, rgba)
            })
            .clone()
    }

    /// The speed graph of the operation `id`, `width` by `height` points:
    /// drawn again only when its points or size change. Graphs of operations
    /// not in `shown` are forgotten.
    pub fn graph(&self, id: &str, graph: &Graph, shown: &[&str]) -> Image {
        let Graph {
            points,
            span,
            width,
            height,
            scale,
            ink,
        } = *graph;
        let mut graphs = self.graphs.borrow_mut();
        graphs.retain(|known, _| shown.contains(&known.as_str()));
        let mut signature: Vec<u32> = points.iter().map(|point| point.to_bits()).collect();
        signature.extend([
            span as u32,
            width.to_bits(),
            height.to_bits(),
            scale.to_bits(),
        ]);
        signature.extend([ink.r, ink.g, ink.b, ink.a].map(f32::to_bits));
        if let Some((known, image)) = graphs.get(id)
            && *known == signature
        {
            return image.clone();
        }
        let (w, h) = (
            (width * scale).round().max(1.0) as u32,
            (height * scale).round().max(1.0) as u32,
        );
        let image = self
            .cache
            .rgba(w, h, crate::graph::pixels(w, h, points, span, scale, ink));
        graphs.insert(id.to_owned(), (signature, image.clone()));
        image
    }

    fn image(&self, path: &Path, size: f32, scale: f32) -> Image {
        let size_key = (size.to_bits(), scale.to_bits());
        {
            let images = self.images.borrow();
            if let Some(found) = images.get(&size_key).and_then(|bucket| bucket.get(path)) {
                return found.clone();
            }
        }
        let loaded = self.cache.file(path, size, scale);
        self.images
            .borrow_mut()
            .entry(size_key)
            .or_default()
            .insert(path.to_owned(), loaded.clone());
        loaded
    }
}

/// What a speed graph is drawn from.
pub struct Graph<'a> {
    /// Each second's speed, 0 to 1 of the peak, oldest first.
    pub points: &'a [f32],
    /// How many seconds the width holds.
    pub span: usize,
    /// Its size in points.
    pub width: f32,
    pub height: f32,
    /// Device pixels per point.
    pub scale: f32,
    /// The line's colour.
    pub ink: rustphin_view::colors::Color,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_and_unknown_files_fall_back_to_the_generic_icons() {
        assert_eq!(generic_icon(true), "folder");
        assert_eq!(generic_icon(false), "text-x-generic");
    }

    #[test]
    fn without_the_types_an_entry_has_no_theme_icon_yet() {
        if get().is_some() {
            return; // another test read them first in this process
        }
        let icons = Icons::new(Arc::new(|| {}));
        assert!(icons.entry(b"notes.txt", false, 16.0, 1.0).is_none());
    }
}

#[cfg(test)]
mod waking_tests {
    #![allow(clippy::unwrap_used)]

    use std::{sync::Arc, time::Duration};

    #[test]
    fn every_window_waiting_for_the_types_is_woken() {
        let (send, woken) = flume::unbounded();
        for window in 0..2 {
            let send = send.clone();
            super::load(Arc::new(move || {
                let _ = send.send(window);
            }));
        }
        let mut seen = [false; 2];
        for _ in 0..2 {
            let window: usize = woken.recv_timeout(Duration::from_secs(20)).unwrap();
            seen[window] = true;
        }
        assert_eq!(seen, [true, true]);
    }
}
