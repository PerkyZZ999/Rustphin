//! Browses the selected archive's catalogue and hands selected paths to the operation engine.

use std::{
    borrow::Cow,
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use rune::{Color, El, FileDialogOptions, Key, KeyEvent, Tx, col, el, icon, row, text};
use rustphin_core::{
    display_name,
    ops::{ArchiveMember, Request},
};
use rustphin_platform::archive_browser::{self, Catalogue, LoadError, Member, MemberKind};
use rustphin_view::{
    archives, format,
    metrics::{size, space},
    questions::Style,
};

use crate::{app::Ui, icons, widgets};

const LIST: &str = "archive-browser/list";

pub struct Browser {
    title: String,
    archive: PathBuf,
    cancelled: Arc<AtomicBool>,
    outcome: Option<Result<Listing, LoadError>>,
    folder: PathBuf,
    selected: usize,
    marked: BTreeMap<usize, ArchiveMember>,
    extraction_error: Option<String>,
    preview: Option<MemberText>,
    version: u64,
}

struct MemberText {
    name: String,
    cancelled: Arc<AtomicBool>,
    outcome: Option<Result<crate::image_work::Text, LoadError>>,
}

impl Drop for MemberText {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

const MEMBER_TEXT: crate::preview::TextSurface = crate::preview::TextSurface {
    prefix: "archive-browser/member",
    excerpt: |s| {
        s.archive_browser
            .as_ref()?
            .preview
            .as_ref()?
            .outcome
            .as_ref()?
            .as_ref()
            .ok()
    },
    blur_on_escape: false,
};

struct Listing {
    catalogue: Catalogue,
    keys: Vec<String>,
}

impl Browser {
    fn listing(&self) -> Option<&Listing> {
        self.outcome.as_ref()?.as_ref().ok()
    }

    fn children(&self) -> &[Member] {
        self.listing()
            .map_or(&[], |listing| listing.catalogue.children(&self.folder))
    }

    fn show(&mut self, path: PathBuf, tx: &mut Tx) {
        self.folder = path;
        self.selected = 0;
        self.version += 1;
        tx.focus_when_shown("archive-browser", false);
        tx.scroll_to_instant(LIST, 0.0, 0.0);
    }

    fn toggle(&mut self, index: usize) {
        let Some(member) = self.children().get(index) else {
            return;
        };
        if member.kind == MemberKind::Special {
            return;
        }
        let id = member.id;
        let entry = ArchiveMember {
            path: member.path.clone(),
            directory: member.kind == MemberKind::Directory,
        };
        self.selected = index;
        if self.marked.remove(&id).is_none() {
            self.marked.insert(id, entry);
        }
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

pub fn open(s: &mut Ui) {
    let Some(path) = selected_archive(s) else {
        s.say("Select one local archive to browse.".to_owned(), false);
        return;
    };
    let title = path.file_name().map_or_else(String::new, |name| {
        display_name(name.as_encoded_bytes()).into_owned()
    });
    let cancelled = Arc::new(AtomicBool::new(false));
    s.archive_browser = Some(Browser {
        title,
        archive: path.clone(),
        cancelled: cancelled.clone(),
        outcome: None,
        folder: PathBuf::new(),
        selected: 0,
        marked: BTreeMap::new(),
        extraction_error: None,
        preview: None,
        version: 0,
    });
    let poster = s.poster();
    let worker = std::thread::Builder::new()
        .name("archive-catalogue".to_owned())
        .spawn(move || {
            let outcome = archive_browser::load(&path, &cancelled).map(|catalogue| Listing {
                keys: (0..catalogue.row_count())
                    .map(|id| id.to_string())
                    .collect(),
                catalogue,
            });
            poster.post(move |s| {
                if let Some(browser) = &mut s.archive_browser
                    && Arc::ptr_eq(&browser.cancelled, &cancelled)
                {
                    browser.outcome = Some(outcome);
                }
            });
        });
    if let Err(error) = worker {
        s.archive_browser = None;
        eprintln!("rustphin: could not start archive catalogue worker: {error}");
        s.say(
            "Could not start the archive browser. Try again.".to_owned(),
            false,
        );
    }
}

fn selected_archive(s: &Ui) -> Option<PathBuf> {
    let pane = s.pane();
    let snapshot = pane.snapshot()?;
    if s.admin()
        || pane.trash_dir().is_some()
        || crate::remote::address_of(snapshot.path()).is_some()
    {
        return None;
    }
    let &[row] = pane.selected_rows().as_slice() else {
        return None;
    };
    let name = snapshot.name(row);
    let mime = crate::types::get().map(|types| types.mime(name, false));
    (!snapshot.is_container(row) && archives::opener(name, mime).is_some())
        .then(|| snapshot.entry_path(row))
}

fn close(s: &mut Ui) {
    s.archive_browser = None;
}

fn extract(s: &mut Ui, tx: &mut Tx) {
    let Some(browser) = &mut s.archive_browser else {
        return;
    };
    let Some(expected) = browser
        .listing()
        .and_then(|listing| listing.catalogue.source())
    else {
        return;
    };
    if browser.marked.is_empty() {
        return;
    }
    browser.extraction_error = None;
    let archive = browser.archive.clone();
    let members = browser.marked.values().cloned().collect();
    let ticket = browser.cancelled.clone();
    let options = FileDialogOptions {
        title: "Extract selected archive members to".to_owned(),
        directory: archive.parent().map(std::path::Path::to_path_buf),
        ..FileDialogOptions::default()
    };
    tx.open_folder(options, move |s: &mut Ui, chosen, _| {
        if ticket.load(Ordering::Relaxed) {
            return;
        }
        match chosen {
            Ok(Some(into)) => {
                close(s);
                crate::hub::start(
                    Request::ExtractMembers {
                        archive,
                        into,
                        members,
                        expected,
                    },
                    false,
                );
            }
            Ok(None) => {}
            Err(error) => {
                if let Some(browser) = &mut s.archive_browser {
                    browser.extraction_error = Some(format!("Could not choose a folder: {error}."));
                }
            }
        }
    });
}

fn up(browser: &mut Browser, tx: &mut Tx) {
    if browser.preview.take().is_some() {
        tx.focus_when_shown("archive-browser", false);
        return;
    }
    if let Some(parent) = browser.folder.parent().map(std::path::Path::to_path_buf) {
        browser.show(parent, tx);
    }
}

fn text_member(browser: &Browser) -> Option<&Member> {
    let member = browser.children().get(browser.selected)?;
    if member.kind != MemberKind::File {
        return None;
    }
    let name = member.path.file_name()?.as_encoded_bytes();
    let is_text = match crate::types::get() {
        Some(types) => {
            let mime = types.mime(name, false);
            rustphin_view::preview::kind(mime, false, types.is_text(mime))
                == rustphin_view::preview::Kind::Text
        }
        None => name.ends_with(b".txt"),
    };
    is_text.then_some(member)
}

fn preview_text(s: &mut Ui, tx: &mut Tx) {
    let poster = s.poster();
    let Some(browser) = &mut s.archive_browser else {
        return;
    };
    let Some(member) = text_member(browser) else {
        return;
    };
    let Some(source) = browser
        .listing()
        .and_then(|listing| listing.catalogue.source())
    else {
        return;
    };
    let member = member.path.clone();
    let name = member.file_name().map_or_else(String::new, |name| {
        display_name(name.as_encoded_bytes()).into_owned()
    });
    let archive = browser.archive.clone();
    let cancelled = Arc::new(AtomicBool::new(false));
    browser.preview = Some(MemberText {
        name,
        cancelled: cancelled.clone(),
        outcome: None,
    });
    browser.version += 1;
    tx.focus_when_shown("archive-browser", false);
    let worker = std::thread::Builder::new()
        .name("archive-member-text".to_owned())
        .spawn(move || {
            let outcome =
                archive_browser::text_member(&archive, &member, source, &cancelled).map(Into::into);
            poster.post(move |s| {
                if let Some(preview) = s
                    .archive_browser
                    .as_mut()
                    .and_then(|browser| browser.preview.as_mut())
                    && Arc::ptr_eq(&preview.cancelled, &cancelled)
                {
                    preview.outcome = Some(outcome);
                }
            });
        });
    if let Err(error) = worker {
        eprintln!("rustphin: could not start archive member preview: {error}");
        if let Some(preview) = &mut browser.preview {
            preview.outcome = Some(Err(LoadError::Unreadable));
        }
    }
}

fn activate(browser: &mut Browser, index: usize, tx: &mut Tx) {
    if let Some(member) = browser.children().get(index)
        && member.kind == MemberKind::Directory
    {
        let path = member.path.clone();
        browser.show(path, tx);
    }
}

fn key(s: &mut Ui, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(browser) = &mut s.archive_browser else {
        return false;
    };
    if browser.preview.is_some() {
        if event.key == Key::Backspace {
            up(browser, tx);
            return true;
        }
        return crate::preview::text_key(MEMBER_TEXT, event, tx);
    }
    let last = browser.children().len().saturating_sub(1);
    let next = match &event.key {
        Key::Backspace => {
            up(browser, tx);
            return true;
        }
        Key::Enter => {
            if text_member(browser).is_some() {
                preview_text(s, tx);
            } else {
                activate(browser, browser.selected, tx);
            }
            return true;
        }
        Key::Text(typed) if typed == " " && !event.mods.ctrl && !event.mods.alt => {
            browser.toggle(browser.selected);
            return true;
        }
        Key::Up => browser.selected.saturating_sub(1),
        Key::Down => (browser.selected + 1).min(last),
        Key::Home => 0,
        Key::End => last,
        _ => return false,
    };
    browser.selected = next;
    tx.scroll_to_y(LIST, next as f32 * size::CONTROL);
    true
}

pub fn view(s: &Ui, window: [f32; 2]) -> Option<El> {
    let browser = s.archive_browser.as_ref()?;
    let t = &s.theme;
    let width = size::RENAME_DIALOG.min(window[0] - 2.0 * space::LG);
    let height = size::DIALOG.min(window[1] - 2.0 * space::LG);
    let at_root = browser.folder.as_os_str().is_empty();
    let path = if let Some(preview) = &browser.preview {
        Cow::Borrowed(preview.name.as_str())
    } else if at_root {
        Cow::Borrowed("Archive root")
    } else {
        display_name(browser.folder.as_os_str().as_encoded_bytes())
    };
    let body = if let Some(preview) = &browser.preview {
        match &preview.outcome {
            None => message(s, "Reading member text…"),
            Some(Err(error)) => message(s, &error.to_string()),
            Some(Ok(_)) => col().grow(1.0).min_h(0.0).child(crate::preview::text_view(
                s,
                MEMBER_TEXT,
                &preview.name,
                browser.version,
            )),
        }
    } else {
        match &browser.outcome {
            None => message(s, "Reading archive contents…"),
            Some(Err(error)) => message(s, &error.to_string()),
            Some(Ok(_)) if browser.children().is_empty() => message(s, "This folder is empty."),
            Some(Ok(_)) => rows(s, browser),
        }
    };
    let title = format!("Browse Archive — {}", browser.title);
    let mut content = col()
        .h(height)
        .gap(space::SM)
        .px(space::MD)
        .py(space::MD)
        .child(
            row()
                .center_y()
                .gap(space::SM)
                .child(icon(&icons::ARCHIVE, size::ICON).color(t.accent))
                .child(
                    text(title.clone())
                        .font(t.heading())
                        .color(t.text)
                        .truncate_middle()
                        .grow(1.0),
                ),
        )
        .child(
            row()
                .center_y()
                .gap(space::SM)
                .child(widgets::dialog_button(
                    t,
                    "archive-browser/up",
                    if browser.preview.is_some() {
                        "Contents"
                    } else {
                        "Up"
                    },
                    Some(if browser.preview.is_some() {
                        &icons::ARROW_LEFT
                    } else {
                        &icons::ARROW_UP
                    }),
                    Style::Plain,
                    !at_root || browser.preview.is_some(),
                    |s: &mut Ui, tx| {
                        if let Some(browser) = &mut s.archive_browser {
                            up(browser, tx);
                        }
                    },
                ))
                .child(
                    text(path.as_ref())
                        .font(t.body())
                        .color(t.text)
                        .truncate_middle()
                        .grow(1.0),
                ),
        )
        .child(body);
    if let Some(listing) = browser.listing() {
        let omitted = listing.catalogue.omitted();
        if omitted > 0 {
            content = content.child(
                text(format!(
                    "{} invalid member names omitted.",
                    format::count(omitted)
                ))
                .font(t.body())
                .color(t.text_muted),
            );
        }
    }
    if let Some(error) = &browser.extraction_error {
        content = content.child(text(error).font(t.body()).color(t.danger).wrap());
    }
    let marked = browser.marked.len();
    let mut footer = row().gap(space::SM).center_y().justify_end();
    if browser.listing().is_some() && browser.preview.is_none() {
        footer = footer.child(widgets::dialog_button(
            t,
            "archive-browser/preview-text",
            "Preview Text",
            Some(&icons::FILE_TEXT),
            Style::Plain,
            text_member(browser).is_some(),
            preview_text,
        ));
        let count = format!("{} selected", format::count(marked));
        footer = footer.child(
            el().grow(1.0)
                .role("status")
                .label(count.clone())
                .child(text(count).font(t.body()).color(t.text_muted)),
        );
        footer = footer.child(widgets::dialog_button(
            t,
            "archive-browser/extract",
            "Extract Selected To…",
            Some(&icons::ARCHIVE_RESTORE),
            Style::Primary,
            marked > 0,
            extract,
        ));
    }
    let content = content.child(footer.child(widgets::dialog_button(
        t,
        "archive-browser/close",
        "Close",
        None,
        Style::Plain,
        true,
        |s: &mut Ui, _| close(s),
    )));
    let card = widgets::dialog_card(t, "archive-browser", width, title, content).on_key(key);
    Some(widgets::on_scrim(
        t,
        "archive-browser/scrim",
        widgets::modal(card).modal(true, close),
    ))
}

fn message(s: &Ui, words: &str) -> El {
    el().grow(1.0).center().child(
        text(words)
            .font(s.theme.body())
            .color(s.theme.text_muted)
            .wrap(),
    )
}

fn rows(s: &Ui, browser: &Browser) -> El {
    let virtual_rows = col()
        .key("archive-browser/rows")
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            browser.children().len(),
            size::CONTROL,
            |s: &Ui, index| {
                let key = s.archive_browser.as_ref().and_then(|browser| {
                    let member = browser.children().get(index)?;
                    browser.listing()?.keys.get(member.id).map(String::as_str)
                });
                Cow::Borrowed(key.unwrap_or_default())
            },
            member_row,
        )
        .virtual_rows_version(browser.version);
    col()
        .key(LIST)
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .role("list")
        .label("Archive contents")
        .scroll(rune::ScrollSpec::default())
        .child(virtual_rows)
        .fill(s.theme.panel)
}

fn member_row(s: &Ui, index: usize) -> El {
    let Some(browser) = &s.archive_browser else {
        return el();
    };
    let Some(member) = browser.children().get(index) else {
        return el();
    };
    let t = &s.theme;
    let (glyph, kind) = match member.kind {
        MemberKind::Directory => (&icons::FOLDER, "Folder"),
        MemberKind::File => (&icons::FILE, "File"),
        MemberKind::Link => (&icons::LINK, "Link"),
        MemberKind::Special => (&icons::FILE, "Special entry"),
    };
    let name = member.path.file_name().map_or_else(
        || Cow::Borrowed(""),
        |name| display_name(name.as_encoded_bytes()),
    );
    let detail = member.size.map_or_else(|| kind.to_owned(), format::size);
    let directory = member.kind == MemberKind::Directory;
    let selected = browser.selected == index;
    let foreground = if selected { t.on_selection } else { t.text };
    let muted = if selected {
        t.on_selection
    } else {
        t.text_muted
    };
    let version = browser.version;
    let item = row()
        .h(size::CONTROL)
        .w_full()
        .pr(space::SM)
        .gap(space::SM)
        .center_y()
        .role(if directory { "button" } else { "option" })
        .label(name.as_ref())
        .description(&detail)
        .focus_selected(selected)
        .preserve_focus_on_press(true)
        .fill(if selected {
            t.selection
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { t.selection_hover } else { t.hover })
        .child(el().w(size::SELECTION_BAR).h_full().fill(if selected {
            t.accent
        } else {
            Color::TRANSPARENT
        }))
        .child(mark_box(s, browser, member, index, name.as_ref()))
        .child(icon(glyph, size::ICON).color(muted))
        .child(
            text(name.as_ref())
                .font(t.body())
                .color(foreground)
                .truncate_middle()
                .grow(1.0),
        )
        .child(text(detail).font(t.body()).color(muted));
    item.on_press_tx(move |s: &mut Ui, tx| {
        if let Some(browser) = &mut s.archive_browser
            && browser.version == version
        {
            browser.selected = index;
            activate(browser, index, tx);
        }
    })
}

fn mark_box(s: &Ui, browser: &Browser, member: &Member, index: usize, name: &str) -> El {
    let t = &s.theme;
    let box_area = el().size(size::ROW, size::ROW).center();
    if member.kind == MemberKind::Special {
        return box_area;
    }
    let version = browser.version;
    let on = browser.marked.contains_key(&member.id);
    box_area
        .key(format!("archive-browser/mark/{}", member.id))
        .role("checkbox")
        .label(format!("Select {name} for extraction"))
        .checked(on)
        .preserve_focus_on_press(true)
        .on_press(move |s: &mut Ui| {
            if let Some(browser) = &mut s.archive_browser
                && browser.version == version
            {
                browser.toggle(index);
            }
        })
        .child(
            el().size(size::ICON, size::ICON)
                .center()
                .radius(size::RADIUS)
                .border(1.0, t.border_strong)
                .fill(if on { t.accent } else { Color::TRANSPARENT })
                .children(on.then(|| icon(&icons::CHECK, size::ICON_SMALL).color(t.on_button))),
        )
}
