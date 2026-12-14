//! The quick preview on RUNE (S16, R-023, mockup 42): Space shows the
//! focused entry on a card over the window, the arrows move through the
//! folder, Enter opens it, Space or Escape closes. What previews as what
//! and the words are `rustphin_view::preview`'s; the reads are
//! `rustphin_platform::preview`'s, off the UI thread and bounded.

use crate::widgets::Squircle;
use std::{path::PathBuf, sync::Arc, time::Instant};

use rune::{El, Key, KeyEvent, Tx, col, el, icon, row, text};
use rustphin_view::{
    metrics::{size, space},
    preview as rules,
    preview::Kind,
    questions::Style,
};

use crate::{
    app::Ui,
    icons,
    image_work::{self, Answer, Lease, Output, PictureSource, Request},
    tabs::At,
    widgets,
};

/// The id the entry's icon flies by, between its row and the card.
pub const FLIGHT: &str = "preview/flight";
/// The card.
pub const CARD: &str = "preview";
/// Where a preview is rendered and with what scheduling priority.
#[derive(Clone, Copy)]
pub enum Surface {
    Card,
    Side,
}

impl Surface {
    fn key(self, part: &str) -> String {
        let prefix = match self {
            Self::Card => "preview",
            Self::Side => "preview-panel",
        };
        format!("{prefix}/{part}")
    }

    fn text_surface(self) -> TextSurface {
        match self {
            Self::Card => TextSurface {
                prefix: "preview",
                excerpt: |s| s.preview.as_ref().and_then(Preview::text),
                blur_on_escape: false,
            },
            Self::Side => TextSurface {
                prefix: "preview-panel",
                excerpt: |s| s.preview_panel.current().and_then(Preview::text),
                blur_on_escape: true,
            },
        }
    }
}

/// An entry’s metadata and bounded read, as shown in either surface.
pub struct Preview {
    pane: At,
    location: Option<PathBuf>,
    pub name: String,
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
    surface: Surface,
    listing: u64,
    request: Request,
    lease: Option<Lease>,
}

impl Preview {
    fn text(&self) -> Option<&image_work::Text> {
        match &self.body {
            Body::Ready(answer) => match answer.as_ref() {
                Answer::Text(text) => Some(text),
                _ => None,
            },
            _ => None,
        }
    }
}

enum Body {
    Reading,
    Ready(Arc<Answer>),
    TimedOut,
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
    let number = s.preview_number.wrapping_add(1);
    let Some(mut preview) = Preview::new(s, entry, number, Surface::Card) else {
        return false;
    };
    s.preview_number = number;
    // Release this card's old subscription before refreshing the entry.
    s.preview = None;
    preview.subscribe(s.image_wake.as_ref());
    s.preview = Some(preview);
    true
}

pub fn limit() -> u64 {
    crate::prefs::with(|store| store.settings().previews().limit_bytes())
}

impl Preview {
    pub fn new(s: &Ui, entry: usize, number: u64, surface: Surface) -> Option<Self> {
        let at = s.tabs.active_at();
        let pane = s.tabs.at(at);
        let snapshot = pane.snapshot().filter(|snapshot| entry < snapshot.len())?;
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
        let window = s
            .size_seen
            .get()
            .unwrap_or([size::SETTINGS_WIDTH, size::SETTINGS_HEIGHT]);
        // Both surfaces request the card's physical size, so opening Space
        // on a side preview can join its read or reuse its decoded image.
        let room = body_room(card_size(window));
        let scale = s.scale.get();
        let request = Request {
            path: snapshot.entry_path(entry),
            output: Output::Preview(
                kind,
                (
                    (room.0 * scale).ceil() as u32,
                    (room.1 * scale).ceil() as u32,
                ),
            ),
            limit: limit(),
        };
        Some(Self {
            pane: at,
            location: pane.location(),
            name: rustphin_core::display_name(snapshot.name(entry)).into_owned(),
            type_name: types.map_or_else(String::new, |types| types.description(mime).to_string()),
            application: types
                .filter(|_| !folder && matches!(surface, Surface::Card))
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
            surface,
            listing: snapshot.listing(),
            typed,
            request,
            lease: None,
        })
    }

    pub fn detail(&self) -> String {
        let picture = match &self.body {
            Body::Ready(answer) => match answer.as_ref() {
                Answer::Picture(picture) => Some(picture),
                _ => None,
            },
            _ => None,
        };
        let original = picture
            .filter(|picture| picture.source == PictureSource::File)
            .map(|picture| picture.original);
        let mut detail = rules::detail(&self.type_name, self.bytes, original);
        let caption = picture.and_then(|picture| match picture.source {
            PictureSource::FirstPage => Some("First page"),
            PictureSource::VideoStill => Some("Video still"),
            _ => None,
        });
        if let Some(caption) = caption {
            if !detail.is_empty() {
                detail.push_str(" \u{b7} ");
            }
            detail.push_str(caption);
        }
        detail
    }

    pub fn subscribe(&mut self, wake: Option<&rune::Waker>) {
        self.lease = wake.and_then(|wake| match self.surface {
            Surface::Card => image_work::request(self.request.clone(), wake),
            Surface::Side => image_work::side_preview(self.request.clone(), wake),
        });
    }

    pub fn due(&self) -> Option<Instant> {
        matches!(self.body, Body::Reading).then_some(self.started + rules::READ_TIME)
    }

    pub fn advance(&mut self, now: Instant, wake: Option<&rune::Waker>) -> bool {
        let Some(due) = self.due() else {
            return false;
        };
        if now >= due {
            self.lease = None;
            self.body = Body::TimedOut;
            return true;
        }
        if let Some(answer) = self.lease.as_ref().and_then(Lease::take) {
            self.lease = None;
            if !matches!(*answer, Answer::Retry) {
                self.unseen.set(true);
                self.body = Body::Ready(answer);
                return true;
            }
        }
        if self.lease.is_none() {
            self.subscribe(wake);
        }
        false
    }
}

pub fn due(s: &Ui) -> Option<Instant> {
    s.preview.as_ref().and_then(Preview::due)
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
    let pane = s.pane();
    if let Some(snapshot) = pane.snapshot()
        && ((!snapshot.is_loading() && snapshot.listing() != preview.listing)
            || preview.request.limit != limit())
    {
        let row = preview.request.path.file_name().and_then(|name| {
            let name = name.as_encoded_bytes();
            pane.focus_row()
                .filter(|&row| row < snapshot.len() && snapshot.name(row) == name)
                .or_else(|| snapshot.row_of(name))
        });
        if !row.is_some_and(|row| show(s, row)) {
            close(s);
        }
        return true;
    }
    s.preview
        .as_mut()
        .is_some_and(|preview| preview.advance(now, s.image_wake.as_ref()))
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
        s.pane_mut().open(preview.request.path.clone());
    } else {
        crate::pane_ops::activate_files(s, vec![preview.request.path.clone()]);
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
        // The name first, its facts underneath, both giving way to the
        // buttons.
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(preview.name.clone())
                        .font(t.heading())
                        .color(t.text)
                        .role("heading")
                        .truncate_middle(),
                )
                .child(
                    text(preview.detail())
                        .font(t.data())
                        .color(t.text_muted)
                        .truncate(),
                ),
        );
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
                .child(body_view(s, preview, body_room((width, height)))),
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
    .on_key(|s: &mut Ui, ev: &KeyEvent, tx: &mut Tx| key(s, ev, tx));
    let card = widgets::modal(card).modal_tx(true, dismiss);
    Some(widgets::on_scrim(t, "preview/scrim", card))
}

pub fn body_view(s: &Ui, preview: &Preview, room: (f32, f32)) -> El {
    let t = &s.theme;
    let surface = preview.surface;
    match &preview.body {
        Body::Reading => col()
            .key(surface.key("reading"))
            .gap(space::MD)
            .items_center()
            .child(
                el().size(room.0 * 0.6, room.1 * 0.6)
                    .squircle(size::RADIUS)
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
        Body::Ready(answer) => match answer.as_ref() {
            Answer::Picture(picture) => {
                let room = if picture.media.is_some() {
                    (
                        room.0,
                        (room.1 - 2.0 * size::PREVIEW_LINE - space::SM).max(1.0),
                    )
                } else {
                    room
                };
                let (width, height) = rules::fitted(picture.original, room, s.scale.get());
                let label = match picture.source {
                    PictureSource::FirstPage => format!("First page of {}", preview.name),
                    PictureSource::VideoStill => format!("Video still of {}", preview.name),
                    _ => preview.name.clone(),
                };
                let image = el()
                    .key(surface.key("picture"))
                    .size(width, height)
                    .role("img")
                    .label(label)
                    .pixels_fit(picture.image.pixels(), rune::SurfaceFit::Fit);
                if let Some(details) = &picture.media {
                    col()
                        .max_w(room.0)
                        .items_center()
                        .gap(space::SM)
                        .child(image)
                        .child(
                            text(rules::media_summary(details))
                                .font(t.small_data())
                                .color(t.text_muted)
                                .wrap(),
                        )
                } else {
                    image
                }
            }
            Answer::MediaFacts(details) => {
                facts_view(s, preview, &rules::media_summary(details), room)
            }
            Answer::Text(_) => text_view(
                s,
                preview.surface.text_surface(),
                &preview.name,
                preview.number,
            ),
            Answer::Folder(folder) => folder_view(s, surface, folder, room.1),
            Answer::Facts(note) => facts_view(s, preview, note, room),
            Answer::NoThumbnail | Answer::Retry => facts_view(s, preview, rules::NO_PREVIEW, room),
        },
        Body::TimedOut => facts_view(s, preview, rules::TOO_SLOW, room),
    }
}

fn folder_view(
    s: &Ui,
    surface: Surface,
    folder: &rustphin_platform::preview::Folder,
    height: f32,
) -> El {
    let t = &s.theme;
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
        .key(surface.key("folder"))
        .max_h(height)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .gap(space::MD)
        .child(text(rules::held(folder)).font(t.strong()).color(t.text))
        .child(names)
}

#[derive(Clone, Copy)]
pub struct TextSurface {
    pub prefix: &'static str,
    pub excerpt: fn(&Ui) -> Option<&image_work::Text>,
    pub blur_on_escape: bool,
}

impl TextSurface {
    fn key(self, part: &str) -> String {
        format!("{}/{part}", self.prefix)
    }
}

pub fn text_view(s: &Ui, surface: TextSurface, name: &str, version: u64) -> El {
    let Some(excerpt) = (surface.excerpt)(s) else {
        return el();
    };
    let count = excerpt.lines.len();
    let t = &s.theme;
    let mut rows = col()
        .key(surface.key("lines"))
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            count,
            size::PREVIEW_LINE,
            move |s: &Ui, line| match (surface.excerpt)(s) {
                Some(text) => {
                    std::borrow::Cow::Borrowed(text.keys.get(line).map_or("", |key| &**key))
                }
                _ => std::borrow::Cow::Borrowed(""),
            },
            move |s, line| text_line(s, surface, line),
        )
        .virtual_rows_version(version);
    if count == 0 {
        rows = col().child(
            text("This file is empty.")
                .font(t.body())
                .color(t.text_muted),
        );
    }
    let viewport = col()
        .key(surface.key("text"))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .role("document")
        .label(format!("Text of {name}"))
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .selection_group(true)
        .focusable(true)
        .on_key(move |_: &mut Ui, event, tx| text_key(surface, event, tx))
        .child(rows);
    let mut body = col().w_full().h_full().child(viewport);
    if count != 0 {
        let copy = widgets::dialog_button(
            t,
            surface.key("copy-excerpt"),
            "Copy excerpt",
            None,
            Style::Plain,
            true,
            move |s: &mut Ui, tx| {
                if let Some(text) = (surface.excerpt)(s) {
                    tx.copy(text.lines.join("\n"));
                }
            },
        );
        let mut footer = row()
            .w_full()
            .pt(space::SM)
            .gap(space::SM)
            .center_y()
            .justify_end();
        if excerpt.cut {
            footer = footer.child(
                text(rules::TEXT_CUT)
                    .font(t.small())
                    .color(t.text_muted)
                    .wrap()
                    .grow(1.0),
            );
        }
        body = body.child(footer.child(copy));
    }
    body
}

pub fn text_key(surface: TextSurface, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.mods.alt || event.mods.logo {
        return false;
    }
    let viewport = surface.key("text");
    if event.mods.ctrl || event.mods.cmd {
        if !event.mods.shift && matches!(event.key, Key::Command('a' | 'A')) {
            tx.select_all_text(viewport);
            return true;
        }
        // RUNE copies the selected text after the window declines the shortcut.
        return false;
    }
    match event.key {
        Key::PageUp => tx.scroll_page(viewport, -1),
        Key::PageDown => tx.scroll_page(viewport, 1),
        Key::Home => tx.scroll_to_y(viewport, 0.0),
        Key::End => tx.scroll_to_bottom(viewport),
        Key::Escape if surface.blur_on_escape => tx.blur(),
        _ => return false,
    }
    true
}

fn text_line(s: &Ui, surface: TextSurface, line: usize) -> El {
    let t = &s.theme;
    let Some(preview) = (surface.excerpt)(s) else {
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
            text(preview.lines.get(line).cloned().unwrap_or_default())
                .key(surface.key(&format!("text-line/{line}")))
                .selectable(true)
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
        &preview.request.path,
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
        .key(preview.surface.key("facts"))
        .max_h(room.1)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .gap(space::MD)
        .items_center()
        .child(glyph)
        .children(matches!(preview.surface, Surface::Card).then(|| {
            text(preview.name.clone())
                .font(t.heading())
                .color(t.text)
                .truncate_middle()
        }))
        .child(
            text(note.to_owned())
                .font(t.body())
                .color(t.text_muted)
                .wrap()
                .role("status"),
        )
        .child(facts)
}
