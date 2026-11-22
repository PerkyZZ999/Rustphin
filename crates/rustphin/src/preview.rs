//! The quick preview on RUNE (S16, R-023, mockup 42): Space shows the
//! focused entry on a card over the window, the arrows move through the
//! folder, Enter opens it, Space or Escape closes. What previews as what
//! and the words are `rustphin_view::preview`'s; the reads are
//! `rustphin_platform::preview`'s, off the UI thread and bounded.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use rune::{El, Key, KeyEvent, Tx, col, el, icon, row, text};
use rustphin_platform::{preview as reads, thumbnails::ThumbnailCache};
use rustphin_view::{
    metrics::{size, space},
    preview as rules,
    preview::Kind,
    questions::Style,
};

use crate::{app::Ui, icons, tabs::At, widgets};

/// The id the entry's icon flies by, between its row and the card.
pub const FLIGHT: &str = "preview/flight";
/// The card.
pub const CARD: &str = "preview";
/// The text's scroll viewport.
const TEXT: &str = "preview/text";

/// The quick preview while it is open.
pub struct Preview {
    pane: At,
    location: Option<PathBuf>,
    path: PathBuf,
    name: String,
    typed: Vec<u8>,
    type_name: String,
    application: Option<String>,
    folder: bool,
    bytes: Option<u64>,
    modified: Option<i64>,
    kind: Kind,
    body: Body,
    started: Instant,
    /// What was read has not reached the screen yet (the frame log).
    unseen: std::cell::Cell<bool>,
    number: u64,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

enum Body {
    Reading,
    Picture {
        image: rune::Image,
        size: (u32, u32),
        /// It is the file itself, not a thumbnail of it.
        own: bool,
    },
    Text {
        lines: Vec<String>,
        /// Made on the worker: the view lends them.
        keys: Vec<Box<str>>,
        cut: bool,
    },
    Folder(reads::Folder),
    /// The facts, under what happened.
    Facts(String),
}

/// What a worker read.
enum Answer {
    Picture(reads::Picture, bool),
    Text {
        lines: Vec<String>,
        keys: Vec<Box<str>>,
        cut: bool,
    },
    Folder(reads::Folder),
    Facts(String),
}

/// One read, for a worker.
pub struct Job {
    number: u64,
    path: PathBuf,
    kind: Kind,
    room: (u32, u32),
    limit: u64,
    cancelled: Arc<AtomicBool>,
}

/// The window's reads: at most [`rules::READS`] at once, and the newest
/// waiting for a place.
#[derive(Default)]
pub struct Reads {
    running: usize,
    waiting: Option<Job>,
    last: u64,
}

#[cfg(test)]
impl Reads {
    /// How many run now.
    pub fn running(&self) -> usize {
        self.running
    }

    /// None runs or waits.
    pub fn idle(&self) -> bool {
        self.running == 0 && self.waiting.is_none()
    }
}

impl Job {
    fn read(self) -> Option<Answer> {
        if self.cancelled.load(Ordering::Relaxed) {
            return None;
        }
        let kind = match self.kind {
            Kind::Sniff => rules::sniffed(rustphin_platform::mime::by_content(&self.path)),
            kind => kind,
        };
        Some(match kind {
            Kind::Picture => match reads::picture(&self.path, self.limit, self.room) {
                Ok(picture) => Answer::Picture(picture, true),
                Err(error) => Answer::Facts(rules::picture_failed(&error)),
            },
            Kind::Text => match reads::text(&self.path) {
                Ok(text) => Answer::Text {
                    keys: (0..text.lines.len())
                        .map(|line| line.to_string().into_boxed_str())
                        .collect(),
                    lines: text.lines,
                    cut: text.cut,
                },
                Err(error) => Answer::Facts(rules::read_failed(kind, &error)),
            },
            Kind::Folder => match reads::folder(&self.path, &self.cancelled) {
                Ok(folder) => Answer::Folder(folder),
                Err(error) => Answer::Facts(rules::read_failed(kind, &error)),
            },
            Kind::Cached | Kind::Sniff => ThumbnailCache::for_user()
                .and_then(|cache| reads::cached(&cache, &self.path))
                .and_then(|thumb| reads::picture(&thumb, self.limit, self.room).ok())
                .map_or_else(
                    || Answer::Facts(rules::NO_PREVIEW.to_owned()),
                    |picture| Answer::Picture(picture, false),
                ),
        })
    }
}

/// Space, or the palette's Quick preview: shows the active pane's focused
/// entry (else its first selected one); false with neither.
pub fn open(s: &mut Ui, tx: &mut Tx) -> bool {
    let pane = s.pane();
    let selected = pane.selected_rows();
    let Some(row) = pane.focus_row().or_else(|| selected.first().copied()) else {
        return false;
    };
    if !show(s, row) {
        return false;
    }
    tx.animated();
    tx.motion(crate::motion::reflow());
    true
}

/// Puts `row` of the active pane on the card and starts reading it.
fn show(s: &mut Ui, entry: usize) -> bool {
    let at = s.tabs.active_at();
    let pane = s.tabs.at(at);
    let Some(snapshot) = pane.snapshot().filter(|snapshot| entry < snapshot.len()) else {
        return false;
    };
    let folder = snapshot.is_container(entry);
    let typed = snapshot
        .link_target_name(entry)
        .unwrap_or(snapshot.name(entry))
        .to_vec();
    let metadata = snapshot.metadata(entry);
    let types = crate::types::get();
    let mime = match types {
        Some(types) => types.mime(&typed, folder),
        None if folder => rustphin_platform::mime::DIRECTORY,
        None => rustphin_platform::mime::UNKNOWN,
    };
    let kind = rules::kind(mime, folder, types.is_some_and(|types| types.is_text(mime)));
    s.previews.last += 1;
    let number = s.previews.last;
    let cancelled = Arc::new(AtomicBool::new(false));
    let path = snapshot.entry_path(entry);
    let shown = Preview {
        pane: at,
        location: pane.location(),
        path: path.clone(),
        name: rustphin_core::display_name(snapshot.name(entry)).into_owned(),
        type_name: types.map_or_else(String::new, |types| types.description(mime).to_string()),
        application: types
            .filter(|_| !folder)
            .and_then(|types| types.applications(mime).into_iter().next())
            .map(|app| app.name),
        folder,
        bytes: metadata.filter(|_| !folder).map(|facts| facts.size),
        modified: metadata.map(|facts| facts.modified),
        kind,
        body: Body::Reading,
        started: Instant::now(),
        unseen: std::cell::Cell::new(false),
        number,
        cancelled: cancelled.clone(),
        typed,
    };
    // shortcut: a picture read for the window's size now is not read again
    // when the window grows; moving to it again reads it larger.
    let window = s
        .size_seen
        .get()
        .unwrap_or([size::SETTINGS_WIDTH, size::SETTINGS_HEIGHT]);
    let room = body_room(card_size(window));
    let scale = s.scale.get();
    let job = Job {
        number,
        path,
        kind,
        room: (
            (room.0 * scale).ceil() as u32,
            (room.1 * scale).ceil() as u32,
        ),
        limit: crate::prefs::with(|store| store.settings().previews().limit_bytes()),
        cancelled,
    };
    s.preview = Some(shown);
    read(s, job);
    true
}

fn read(s: &mut Ui, job: Job) {
    if s.previews.running >= rules::READS {
        s.previews.waiting = Some(job);
        return;
    }
    s.previews.running += 1;
    let number = job.number;
    s.poster().spawn(
        "rustphin-preview",
        move || job.read(),
        move |s, answer| finished(s, number, answer),
    );
}

fn finished(s: &mut Ui, number: u64, answer: Option<Answer>) {
    s.previews.running = s.previews.running.saturating_sub(1);
    if let Some(job) = s.previews.waiting.take()
        && !job.cancelled.load(Ordering::Relaxed)
    {
        read(s, job);
    }
    let (Some(answer), Some(preview)) = (answer, s.preview.as_mut()) else {
        return;
    };
    // An answer for an entry left, or one that came after the two seconds.
    if preview.number != number || !matches!(preview.body, Body::Reading) {
        return;
    }
    preview.unseen.set(true);
    preview.body = match answer {
        Answer::Picture(picture, own) => match s.icons.as_ref() {
            Some(loaded) => Body::Picture {
                image: loaded.decoded(picture.width, picture.height, picture.pixels),
                size: picture.original,
                own,
            },
            None => Body::Facts(rules::NO_PREVIEW.to_owned()),
        },
        Answer::Text { lines, keys, cut } => Body::Text { lines, keys, cut },
        Answer::Folder(folder) => Body::Folder(folder),
        Answer::Facts(note) => Body::Facts(note),
    };
}

/// When the read under way gives way to the facts, to wake for it.
pub fn due(s: &Ui) -> Option<Instant> {
    s.preview
        .as_ref()
        .filter(|preview| matches!(preview.body, Body::Reading))
        .map(|preview| preview.started + rules::READ_TIME)
}

/// The two seconds, and a folder changed under the preview; true when the
/// view must change.
pub fn poll(s: &mut Ui, now: Instant) -> bool {
    let Some(preview) = &s.preview else {
        return false;
    };
    if s.tabs.active_at() != preview.pane || s.pane().location() != preview.location {
        s.preview = None;
        return true;
    }
    if due(s).is_some_and(|due| now >= due)
        && let Some(preview) = s.preview.as_mut()
    {
        preview.cancelled.store(true, Ordering::Relaxed);
        preview.body = Body::Facts(rules::TOO_SLOW.to_owned());
        return true;
    }
    false
}

fn close(s: &mut Ui) {
    s.preview = None;
}

/// For the frame log: the first frame after what was read arrived gives
/// when Space or an arrow asked, and the entry's bytes.
pub fn answered(s: &Ui) -> Option<(Instant, u64)> {
    let preview = s.preview.as_ref()?;
    preview
        .unseen
        .replace(false)
        .then(|| (preview.started, preview.bytes.unwrap_or(0)))
}

/// Closes it as the keys do, the icon flying back to its row.
fn dismiss(s: &mut Ui, tx: &mut Tx) {
    close(s);
    tx.animated();
    tx.motion(crate::motion::reflow());
}

/// Opens the entry and closes the preview.
fn activate(s: &mut Ui) {
    let Some(preview) = s.preview.take() else {
        return;
    };
    if preview.folder {
        s.pane_mut().open(preview.path.clone());
    } else {
        crate::pane_ops::activate_files(s, vec![preview.path.clone()]);
    }
}

fn key(s: &mut Ui, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let mods = ev.mods;
    if mods.ctrl || mods.cmd || mods.alt || mods.logo {
        return false;
    }
    match &ev.key {
        Key::Text(typed) if typed == " " => dismiss(s, tx),
        Key::Enter => activate(s),
        Key::Left | Key::Up => step(s, -1, tx),
        Key::Right | Key::Down => step(s, 1, tx),
        // Escape is the modal's; Page Up and Down scroll a text, as RUNE
        // pages a modal's scroll view.
        _ => return false,
    }
    true
}

/// The entry before or after, in the view's order; the list follows.
fn step(s: &mut Ui, by: isize, tx: &mut Tx) {
    if let Some(entry) = s.pane_mut().step_in_order(by, tx) {
        show(s, entry);
        tx.animated();
    }
}

/// The card: about 80% of the window (D-044), more where that is too small
/// to read in.
fn card_size([width, height]: [f32; 2]) -> (f32, f32) {
    let (width, height) = if width.is_finite() && height.is_finite() && width < f32::MAX {
        (width, height)
    } else {
        (size::SETTINGS_WIDTH, size::SETTINGS_HEIGHT)
    };
    let along = |whole: f32, least: f32| {
        (whole * rules::SHARE)
            .max(least)
            .min(whole - 2.0 * space::SM)
            .max(0.0)
    };
    (
        along(width, size::DIALOG),
        along(height, size::PREVIEW_MIN_HEIGHT),
    )
}

/// What the body has of a card `size`.
fn body_room((width, height): (f32, f32)) -> (f32, f32) {
    (
        (width - 2.0 * space::LG).max(1.0),
        (height - size::DIALOG_TITLE - size::STATUS - 2.0 * space::MD).max(1.0),
    )
}

/// The preview over the window, when it is open.
pub fn view(s: &Ui, window: [f32; 2]) -> Option<El> {
    let preview = s.preview.as_ref()?;
    let t = &s.theme;
    let (width, height) = card_size(window);
    let pane = s.tabs.at(preview.pane);
    let position = pane
        .focus_row()
        .zip(pane.snapshot())
        .map(|(entry, snapshot)| rules::position(entry, snapshot.len()))
        .unwrap_or_default();
    let original = match preview.body {
        Body::Picture {
            size, own: true, ..
        } => Some(size),
        _ => None,
    };
    let glyph = s
        .icons
        .as_ref()
        .and_then(|loaded| {
            loaded.entry(
                &preview.typed,
                preview.folder,
                size::ICON_LARGE,
                s.scale.get(),
            )
        })
        .map_or_else(
            || {
                let fallback = if preview.folder {
                    &icons::FOLDER
                } else {
                    &icons::FILE
                };
                icon(fallback, size::ICON_LARGE).color(t.text_muted)
            },
            |image| {
                el().size(size::ICON_LARGE, size::ICON_LARGE)
                    .pixels(image.pixels())
            },
        );
    let mut head = row()
        .w_full()
        .h(size::DIALOG_TITLE)
        .pl(space::LG)
        .pr(space::SM)
        .gap(space::MD)
        .center_y()
        .child(
            el().key("preview/icon")
                .size(size::ICON_LARGE, size::ICON_LARGE)
                .matched(FLIGHT)
                .motion(crate::motion::reflow())
                .child(glyph),
        )
        .child(
            text(preview.name.clone())
                .font(t.heading())
                .color(t.text)
                .role("heading")
                .truncate_middle()
                .shrink(),
        );
    // The quiet line gives way where the name and the button need the room.
    head = if width >= size::SETTINGS_NARROW {
        head.child(
            text(rules::detail(&preview.type_name, preview.bytes, original))
                .font(t.data())
                .color(t.text_muted)
                .truncate()
                .grow(1.0)
                .shrink(),
        )
    } else {
        head.child(el().grow(1.0))
    };
    head = head
        .child(widgets::dialog_button(
            t,
            "preview/open",
            &rules::open_label(preview.folder, preview.application.as_deref()),
            None,
            Style::Plain,
            true,
            |s: &mut Ui, _| activate(s),
        ))
        .child(widgets::dialog_icon_button(
            t,
            "preview/close",
            &icons::X,
            "Close",
            "Close (Space)",
            dismiss,
        ));
    let state = match preview.body {
        Body::Reading => "reading",
        _ => "read",
    };
    let body = el()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        // Never see-through, in the glass look either (D-017).
        .fill(rune::Color {
            a: 1.0,
            ..t.content
        })
        .clip_rounded(0.0)
        .child(
            col()
                .key(format!("preview/body-{}-{state}", preview.number))
                .transition(crate::motion::crossfade())
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .px(space::LG)
                .py(space::MD)
                .items_center()
                .justify_center()
                .child(body_view(s, preview, (width, height))),
        );
    let foot = row()
        .w_full()
        .h(size::STATUS)
        .px(space::LG)
        .gap(space::MD)
        .center_y()
        .child(
            row()
                .grow(1.0)
                .shrink()
                .center_y()
                .gap(space::XS)
                // Not "text": AccessKit names a text by its value alone.
                .role("group")
                .label(rules::KEYS)
                // Icons, as arrows as text load the system's math fonts (W-184).
                .child(icon(&icons::ARROW_LEFT, size::ICON_SMALL).color(t.text_muted))
                .child(icon(&icons::ARROW_UP, size::ICON_SMALL).color(t.text_muted))
                .child(
                    text(rules::KEYS_PREVIOUS)
                        .font(t.small())
                        .color(t.text_muted),
                )
                .child(icon(&icons::ARROW_RIGHT, size::ICON_SMALL).color(t.text_muted))
                .child(icon(&icons::ARROW_DOWN, size::ICON_SMALL).color(t.text_muted))
                .child(
                    text(rules::KEYS_NEXT)
                        .font(t.small())
                        .color(t.text_muted)
                        .truncate()
                        .shrink(),
                ),
        )
        .child(text(position).font(t.small_data()).color(t.text_muted));
    let content = col()
        .w_full()
        .h((height - 2.0 * widgets::HALO).max(0.0))
        .child(head)
        .child(widgets::divider(t))
        .child(body)
        .child(widgets::divider(t))
        .child(foot);
    let card = widgets::dialog_card(
        t,
        CARD,
        width - 2.0 * widgets::HALO,
        format!("Preview of {}", preview.name),
        content,
    )
    .modal_tx(true, dismiss)
    .focusable(true)
    .autofocus()
    .on_key(|s: &mut Ui, ev: &KeyEvent, tx: &mut Tx| key(s, ev, tx));
    Some(widgets::on_scrim(t, "preview/scrim", card))
}

fn body_view(s: &Ui, preview: &Preview, card: (f32, f32)) -> El {
    let t = &s.theme;
    let room = body_room(card);
    match &preview.body {
        Body::Reading => col()
            .key("preview/reading")
            .gap(space::MD)
            .items_center()
            .child(
                el().size(room.0 * 0.6, room.1 * 0.6)
                    .radius(size::RADIUS)
                    .fill(t.hover)
                    .border(1.0, t.border)
                    .looping(crate::motion::loading_pulse()),
            )
            .child(
                text(rules::reading(preview.kind))
                    .font(t.body())
                    .color(t.text_muted)
                    .role("status"),
            ),
        Body::Picture { image, size, .. } => {
            let (width, height) = rules::fitted(*size, room, s.scale.get());
            el().key("preview/picture")
                .size(width, height)
                .role("img")
                .label(preview.name.clone())
                .pixels_fit(image.pixels(), rune::SurfaceFit::Fit)
        }
        Body::Text { lines, cut, .. } => text_view(s, preview, lines.len(), *cut),
        Body::Folder(folder) => {
            let mut names = col().gap(space::XS);
            for (name, is_folder) in &folder.first {
                let glyph = if *is_folder {
                    &icons::FOLDER
                } else {
                    &icons::FILE
                };
                names = names.child(
                    row()
                        .gap(space::SM)
                        .center_y()
                        .child(icon(glyph, size::ICON).color(t.text_muted))
                        .child(
                            text(rustphin_core::display_name(name).into_owned())
                                .font(t.body())
                                .color(t.text)
                                .truncate_middle()
                                .shrink(),
                        ),
                );
            }
            col()
                .key("preview/folder")
                .max_h(room.1)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .gap(space::MD)
                .child(text(rules::held(folder)).font(t.strong()).color(t.text))
                .child(names)
        }
        Body::Facts(note) => facts_view(s, preview, note, room),
    }
}

fn text_view(s: &Ui, preview: &Preview, count: usize, cut: bool) -> El {
    let t = &s.theme;
    let mut rows = col()
        .key("preview/lines")
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            count,
            size::PREVIEW_LINE,
            |s: &Ui, line| match s.preview.as_ref().map(|preview| &preview.body) {
                Some(Body::Text { keys, .. }) => {
                    std::borrow::Cow::Borrowed(keys.get(line).map_or("", |key| &**key))
                }
                _ => std::borrow::Cow::Borrowed(""),
            },
            text_line,
        )
        .virtual_rows_version(preview.number);
    if count == 0 {
        rows = col().child(
            text("This file is empty.")
                .font(t.body())
                .color(t.text_muted),
        );
    }
    let mut body = col().w_full().h_full().child(
        col()
            .key(TEXT)
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .role("document")
            .label(format!("Text of {}", preview.name))
            .scroll(rune::ScrollSpec {
                stick_bottom: false,
            })
            .child(rows),
    );
    if cut {
        body = body.child(
            el().pt(space::SM)
                .child(text(rules::TEXT_CUT).font(t.small()).color(t.text_muted)),
        );
    }
    body
}

fn text_line(s: &Ui, line: usize) -> El {
    let t = &s.theme;
    let Some(Body::Text { lines, .. }) = s.preview.as_ref().map(|preview| &preview.body) else {
        return el();
    };
    row()
        .w_full()
        .h(size::PREVIEW_LINE)
        .gap(space::LG)
        .center_y()
        .child(
            row().w(size::PREVIEW_NUMBER).justify_end().child(
                text((line + 1).to_string())
                    .font(t.data())
                    .color(t.text_muted),
            ),
        )
        .child(
            text(lines.get(line).cloned().unwrap_or_default())
                .font(t.data())
                .color(t.text)
                .truncate()
                .grow(1.0)
                .shrink(),
        )
}

/// No picture of it: the type's icon, the name, what happened and the
/// facts.
fn facts_view(s: &Ui, preview: &Preview, note: &str, room: (f32, f32)) -> El {
    let t = &s.theme;
    let side = size::ICON_HEADER;
    let glyph = s
        .icons
        .as_ref()
        .and_then(|loaded| loaded.entry(&preview.typed, preview.folder, side, s.scale.get()))
        .map_or_else(
            || {
                let fallback = if preview.folder {
                    &icons::FOLDER
                } else {
                    &icons::FILE
                };
                icon(fallback, side).color(t.text_muted)
            },
            |image| el().size(side, side).pixels(image.pixels()),
        );
    let mut facts = col().max_w(room.0.min(size::DIALOG)).gap(space::XS);
    for (label, value) in rules::facts(
        &preview.type_name,
        preview.bytes,
        preview.modified,
        &preview.path,
        s.tabs.at(preview.pane).zone(),
    ) {
        facts = facts.child(
            row()
                .gap(space::MD)
                .child(
                    el().w(size::FACT_LABEL)
                        .child(text(label).font(t.body()).color(t.text_muted)),
                )
                .child(
                    text(value)
                        .font(t.data())
                        .color(t.text)
                        .truncate_middle()
                        .shrink(),
                ),
        );
    }
    col()
        .key("preview/facts")
        .max_h(room.1)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .gap(space::MD)
        .items_center()
        .child(glyph)
        .child(
            text(preview.name.clone())
                .font(t.heading())
                .color(t.text)
                .truncate_middle(),
        )
        .child(
            text(note.to_owned())
                .font(t.body())
                .color(t.text_muted)
                .wrap()
                .role("status"),
        )
        .child(facts)
}
