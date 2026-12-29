//! Find duplicates (I-10): a dialog that lists the files with the same
//! content below a folder, and moves the ones that the user chose to the
//! trash through the operation engine. The rules and the words are
//! `rustphin_view::duplicates`'.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use rune::{Color, El, Key, KeyEvent, Mods, Tx, col, el, icon, row, text};
use rustphin_core::display_name;
use rustphin_platform::duplicates::{Step, find, safe_to_remove};
use rustphin_view::{
    duplicates::{Duplicates, Line, progress},
    format,
    metrics::{size, space},
    questions::Style,
};

use crate::{app::Ui, icons, widgets, widgets::Squircle};

const KEY: &str = "duplicates";
const LIST: &str = "duplicates/list";
/// How often the progress is said.
const SAID_EVERY: Duration = Duration::from_millis(200);

/// The dialog's state.
pub struct Finder {
    folder: PathBuf,
    /// Ends the search; also tells one search from another.
    stop: Arc<AtomicBool>,
    step: Option<Step>,
    outcome: Option<Result<Duplicates, String>>,
    /// The line with the keyboard.
    line: usize,
    /// Said under the list until the next choice.
    note: Option<String>,
    /// The files on their way to the trash.
    trashing: Vec<PathBuf>,
    /// The chosen files are being read again.
    checking: bool,
    version: u64,
}

impl Drop for Finder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Finder {
    /// What was found, once the search is over.
    pub fn found(&self) -> Option<&Duplicates> {
        self.outcome.as_ref()?.as_ref().ok()
    }

    fn found_mut(&mut self) -> Option<&mut Duplicates> {
        self.outcome.as_mut()?.as_mut().ok()
    }

    /// Nothing is being checked or moved, so the choice can change.
    fn idle(&self) -> bool {
        !self.checking && self.trashing.is_empty()
    }
}

/// Opens the dialog and searches `folder`.
pub fn open(s: &mut Ui, folder: PathBuf) {
    let stop = Arc::new(AtomicBool::new(false));
    s.duplicates = Some(Finder {
        folder: folder.clone(),
        stop: Arc::clone(&stop),
        step: None,
        outcome: None,
        line: 0,
        note: None,
        trashing: Vec::new(),
        checking: false,
        version: 0,
    });
    let poster = s.poster();
    let to = s.poster();
    poster.spawn(
        "rustphin-duplicates",
        move || {
            let mut said = Instant::now();
            let found = find(&folder, &stop, &mut |step| {
                if said.elapsed() < SAID_EVERY {
                    return;
                }
                said = Instant::now();
                let stop = Arc::clone(&stop);
                to.post(move |s: &mut Ui| {
                    if let Some(finder) = of(s, &stop) {
                        finder.step = Some(step);
                    }
                });
            });
            (stop, found)
        },
        |s, (stop, found)| {
            let Some(finder) = of(s, &stop) else {
                return;
            };
            finder.version += 1;
            finder.outcome = Some(match found {
                Ok(Some(found)) => Ok(Duplicates::new(found)),
                Ok(None) => Err("Stopped before the end, so nothing is listed.".to_owned()),
                Err(error) => Err(rustphin_view::operations::upper_first(
                    &rustphin_view::operations::plain(&error.to_string()),
                )),
            });
            finder.line = finder.found().map_or(0, |found| found.step(0, true));
        },
    );
}

/// The dialog, if it still shows the search that `stop` ends.
fn of<'a>(s: &'a mut Ui, stop: &Arc<AtomicBool>) -> Option<&'a mut Finder> {
    s.duplicates
        .as_mut()
        .filter(|finder| Arc::ptr_eq(&finder.stop, stop))
}

/// Chooses the file on `line`, or takes the choice back.
fn toggle(s: &mut Ui, line: usize) {
    let Some(finder) = s.duplicates.as_mut().filter(|finder| finder.idle()) else {
        return;
    };
    finder.line = line;
    let chosen = finder.found_mut().is_none_or(|found| found.toggle(line));
    finder.note = (!chosen).then(|| "One copy of each file stays.".to_owned());
    finder.version += 1;
}

/// Moves the chosen files to the trash. A worker first reads each again,
/// beside a copy that stays.
fn trash(s: &mut Ui, _: &mut Tx) {
    let poster = s.poster();
    let Some(finder) = s.duplicates.as_mut().filter(|finder| finder.idle()) else {
        return;
    };
    let Some(found) = finder.found().filter(|found| !found.chosen().is_empty()) else {
        return;
    };
    let (groups, chosen) = (found.groups().to_vec(), found.chosen().clone());
    finder.checking = true;
    finder.note = Some("Reading the chosen files again\u{2026}".to_owned());
    let stop = Arc::clone(&finder.stop);
    poster.spawn(
        "rustphin-duplicates-check",
        move || (safe_to_remove(&groups, &chosen), chosen.len()),
        move |s, (safe, asked)| {
            // Closed since: nothing goes.
            let Some(finder) = of(s, &stop) else {
                return;
            };
            finder.checking = false;
            let kept = asked - safe.len();
            finder.note = (kept > 0).then(|| {
                format!(
                    "{} {} since the search and {} where {} is.",
                    format::count(kept),
                    format::plural(kept, "file changed", "files changed"),
                    format::plural(kept, "stays", "stay"),
                    format::plural(kept, "it", "each"),
                )
            });
            if !safe.is_empty() {
                finder.trashing.clone_from(&safe);
                crate::hub::start(rustphin_core::ops::Request::Trash { paths: safe }, false);
            }
        },
    );
}

/// An operation ended: files that went to the trash leave the list.
pub fn follow_trash(s: &mut Ui) {
    let Some(finder) = &mut s.duplicates else {
        return;
    };
    // Another operation can run for long: the files count once they are gone.
    if finder.trashing.is_empty()
        || crate::hub::with(|hub| hub.board.running_count()) > 0
            && finder
                .trashing
                .iter()
                .any(|path| path.symlink_metadata().is_ok())
    {
        return;
    }
    let gone: HashSet<PathBuf> = std::mem::take(&mut finder.trashing)
        .into_iter()
        .filter(|path| path.symlink_metadata().is_err())
        .collect();
    if let Some(found) = finder.found_mut() {
        found.forget(|path| gone.contains(path));
    }
    finder.line = finder.found().map_or(0, |found| found.step(0, true));
    finder.version += 1;
}

fn show_in_folder(s: &mut Ui, _: &mut Tx) {
    let path = s
        .duplicates
        .as_ref()
        .and_then(|finder| finder.found()?.file(finder.line))
        .map(Path::to_owned);
    let Some(path) = path else {
        return;
    };
    s.duplicates = None;
    if let (Some(folder), Some(name)) = (path.parent(), path.file_name()) {
        crate::properties::reveal_in(s, folder.to_owned(), name.as_encoded_bytes().to_vec());
    }
}

fn key(s: &mut Ui, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(finder) = s
        .duplicates
        .as_mut()
        .filter(|_| event.mods == Mods::default())
    else {
        return false;
    };
    let at = finder.line;
    let Some(found) = finder.found() else {
        return false;
    };
    let to = match &event.key {
        Key::Up => found.step(at, false),
        Key::Down => found.step(at, true),
        Key::Home => found.step(0, true),
        Key::End => found.lines().len().saturating_sub(1),
        Key::Delete => {
            trash(s, tx);
            return true;
        }
        Key::Text(typed) if typed == " " => {
            toggle(s, at);
            return true;
        }
        _ => return false,
    };
    finder.line = to;
    finder.version += 1;
    tx.scroll_to_y(LIST, to as f32 * size::CONTROL);
    true
}

/// The dialog, while it is open, over a window of `window` points.
pub fn view(s: &Ui, window: [f32; 2]) -> Option<El> {
    let finder = s.duplicates.as_ref()?;
    let t = &s.theme;
    let width = size::USAGE_DIALOG.min(window[0] - 2.0 * space::LG);
    let height = size::USAGE_DIALOG_HEIGHT.min(window[1] - 2.0 * space::LG);
    let name = rustphin_view::questions::label(&finder.folder);
    let title = format!("Duplicate files \u{2014} {name}");
    let message = |words: String| {
        el().grow(1.0)
            .min_h(0.0)
            .center()
            .child(text(words).font(t.body()).color(t.text_muted).wrap())
    };
    let body = match &finder.outcome {
        None => message(progress(finder.step)),
        Some(Err(words)) => message(words.clone()),
        Some(Ok(found)) if found.lines().is_empty() => {
            message("Every file here has its own content.".to_owned())
        }
        Some(Ok(found)) => list(s, finder, found),
    };
    let status = match (&finder.note, finder.found()) {
        (Some(note), _) => note.clone(),
        (None, Some(found)) => found.status(),
        (None, None) => String::new(),
    };
    let content = col()
        .h(height)
        .gap(space::SM)
        .px(space::MD)
        .py(space::MD)
        .child(
            row()
                .center_y()
                .gap(space::SM)
                .child(icon(&icons::COPY, size::ICON).color(t.accent))
                .child(
                    text(title.clone())
                        .font(t.heading())
                        .color(t.text)
                        .truncate_middle()
                        .grow(1.0)
                        .shrink()
                        .role("heading"),
                ),
        )
        .child(body)
        .child(
            el().key("duplicates/status")
                .w_full()
                .role("status")
                .label(status.clone())
                .child(text(status).font(t.body()).color(t.text_muted).wrap()),
        )
        .child(footer(s, finder));
    let card = widgets::dialog_card(t, KEY, width, title, content).on_key(key);
    Some(widgets::on_scrim(
        t,
        "duplicates/scrim",
        widgets::modal(card).modal(true, |s: &mut Ui| s.duplicates = None),
    ))
}

fn footer(s: &Ui, finder: &Finder) -> El {
    let t = &s.theme;
    let chosen = finder.found().map_or(0, |found| found.chosen().len());
    let any = finder
        .found()
        .is_some_and(|found| !found.lines().is_empty());
    let first = if finder.outcome.is_none() {
        widgets::dialog_button(
            t,
            "duplicates/stop",
            "Stop",
            Some(&icons::CIRCLE_STOP),
            Style::Plain,
            true,
            |s: &mut Ui, tx| {
                if let Some(finder) = &s.duplicates {
                    finder.stop.store(true, Ordering::Relaxed);
                }
                tx.focus_when_shown(KEY, false);
            },
        )
    } else if chosen > 0 {
        widgets::dialog_button(
            t,
            "duplicates/none",
            "Choose none",
            None,
            Style::Plain,
            finder.idle(),
            |s: &mut Ui, _| choose(s, Duplicates::clear),
        )
    } else {
        widgets::dialog_button(
            t,
            "duplicates/newer",
            "Choose all but the oldest",
            None,
            Style::Plain,
            any && finder.idle(),
            |s: &mut Ui, _| choose(s, Duplicates::choose_newer),
        )
    };
    row()
        .gap(space::SM)
        .center_y()
        .child(first)
        .child(el().grow(1.0))
        .child(widgets::dialog_button(
            t,
            "duplicates/show",
            "Show in Folder",
            Some(&icons::FOLDER_OPEN),
            Style::Plain,
            any,
            show_in_folder,
        ))
        .child(widgets::dialog_button(
            t,
            "duplicates/trash",
            &match chosen {
                0 => "Move to trash".to_owned(),
                n => format!("Move {} to trash", format::count(n)),
            },
            Some(&icons::TRASH),
            Style::Primary,
            chosen > 0 && finder.idle(),
            trash,
        ))
        .child(widgets::dialog_button(
            t,
            "duplicates/close",
            "Close",
            None,
            Style::Plain,
            true,
            |s: &mut Ui, _| s.duplicates = None,
        ))
}

fn choose(s: &mut Ui, change: impl Fn(&mut Duplicates)) {
    if let Some(finder) = &mut s.duplicates {
        if let Some(found) = finder.found_mut() {
            change(found);
        }
        finder.note = None;
        finder.version += 1;
    }
}

fn list(s: &Ui, finder: &Finder, found: &Duplicates) -> El {
    let rows = col()
        .key("duplicates/rows")
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            found.lines().len(),
            size::CONTROL,
            |_: &Ui, index| std::borrow::Cow::Owned(index.to_string()),
            line,
        )
        .virtual_rows_version(finder.version);
    col()
        .key(LIST)
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .role("listbox")
        .label("Files with the same content")
        .scroll(rune::ScrollSpec::default())
        .child(rows)
        .fill(s.theme.panel)
}

fn line(s: &Ui, index: usize) -> El {
    let found = s
        .duplicates
        .as_ref()
        .and_then(|finder| Some((finder, finder.found()?)));
    let Some((finder, found)) = found else {
        return el();
    };
    let t = &s.theme;
    let shell = row()
        .h(size::CONTROL)
        .w_full()
        .px(space::MD)
        .gap(space::SM)
        .center_y();
    let (group, file) = match found.lines().get(index) {
        Some(&Line::Group(group)) => {
            return shell
                .role("heading")
                .label(found.heading(group))
                .child(text(found.heading(group)).font(t.strong()).color(t.text));
        }
        Some(&Line::File(group, file)) => (group, file),
        None => return el(),
    };
    let copy = &found.groups()[group].files[file];
    let chosen = found.chosen().contains(&copy.path);
    let current = finder.line == index;
    let inside = copy.path.strip_prefix(&finder.folder).unwrap_or(&copy.path);
    let name = display_name(inside.as_os_str().as_encoded_bytes()).into_owned();
    let changed = format::timestamp(copy.modified, &jiff::tz::TimeZone::system());
    let (glyph, ink) = if chosen {
        (&icons::SQUARE_CHECK, t.accent)
    } else {
        (&icons::SQUARE, t.text_muted)
    };
    shell
        .key(format!("duplicates/file-{index}"))
        .role("option")
        .label(name.clone())
        .description(changed.clone())
        .checked(chosen)
        .focus_selected(current)
        .preserve_focus_on_press(true)
        .squircle(size::RADIUS)
        .fill(if chosen {
            t.selection
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if current {
                t.accent
            } else {
                Color::TRANSPARENT
            },
        )
        .hover(t.hover)
        .on_press(move |s: &mut Ui| toggle(s, index))
        .child(icon(glyph, size::ICON).color(ink))
        .child(
            text(name)
                .dir(rune::Direction::Ltr)
                .font(t.body())
                .color(if chosen { t.on_selection } else { t.text })
                .truncate_middle()
                .grow(1.0)
                .shrink(),
        )
        .child(text(changed).font(t.data()).color(t.text_muted).nowrap())
}
