//! The dialogs a selection's action opens (W-111d, W-114f, W-173f), as the
//! Qt build's `BatchDialog.qml` and `CompressDialog.qml` show them over the
//! window, and Extract to…'s folder, asked of the desktop's portal (the Qt
//! build's `FolderDialog`). What is typed and chosen, what each says and the
//! requests they make are `rustphin_view::dialogs`'; the requests go to the
//! operation engine (D-011).

use crate::widgets::Squircle;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

use rune::{
    El, FileDialogOptions, Key, KeyEvent, TextEdit, Tx, col, el, icon, row, text, text_input,
};
use rustphin_core::CaseChange;
use rustphin_platform::{
    devices::Device,
    properties::{FolderSize, folder_size},
};
use rustphin_view::{
    dialogs::{BatchRename, Compress, FORMATS, LEVELS, Mode, NetworkFolder, SelectPattern},
    edit_marks::{EditMarks, STARS},
    metrics::{size, space},
    properties_several::{CLASSES, Several},
    properties_window::ACCESS_CHOICES,
    questions::Style,
    selection_actions::{Dialog, ExtractTo},
};

use crate::{app::Ui, hub, icons, widgets};

/// A field of a dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// Batch rename's text to find.
    Find,
    /// What replaces it.
    Replace,
    /// The pattern.
    Pattern,
    /// The counter's start.
    Start,
    /// Its step.
    Step,
    /// Compress to…'s archive name.
    Name,
    /// Add network folder…'s address.
    Address,
    /// Its name.
    PlaceName,
    /// The tags, with commas between them.
    Tags,
    /// The comment.
    Comment,
    /// The passphrase of an encrypted volume.
    Passphrase,
    /// Select by pattern…'s pattern.
    Names,
}

impl Field {
    /// The field's element key.
    pub fn key(self) -> &'static str {
        match self {
            Field::Find => "batch/find",
            Field::Replace => "batch/replace",
            Field::Pattern => "batch/pattern",
            Field::Start => "batch/start",
            Field::Step => "batch/step",
            Field::Name => "compress/name",
            Field::Address => "network/address",
            Field::PlaceName => "network/name",
            Field::Names => "select/pattern",
            Field::Tags => "marks/tags",
            Field::Comment => "marks/comment",
            Field::Passphrase => "unlock/passphrase",
        }
    }
}

/// The dialog open.
pub enum Open {
    /// Batch rename, with its fields' editors.
    Batch(Box<BatchRename>, Box<[TextEdit; 5]>),
    /// Compress to…, with the name's editor.
    Compress(Box<Compress>, Box<TextEdit>),
    /// Add network folder…, with the address's and the name's editors.
    Network(Box<NetworkFolder>, Box<[TextEdit; 2]>),
    /// Select by pattern…, with the pattern's editor.
    Select(Box<SelectPattern>, Box<TextEdit>),
    /// The passphrase of an encrypted volume (I-04).
    Unlock(Box<Unlock>, Box<TextEdit>),
    /// Tags, rating and comment, with the editors of the tags and the comment.
    Marks(Box<EditMarks>, Box<[TextEdit; 2]>),
    /// The Properties of several entries; the flag stops their count.
    Several(Box<Several>, Counting),
}

/// Stops the count of what is in folders when its dialog closes.
pub struct Counting(Arc<AtomicBool>);

impl Drop for Counting {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// An encrypted volume to unlock.
pub struct Unlock {
    device: Device,
    /// Its folder opens once it is unlocked.
    then_open: bool,
    /// The service works on it.
    busy: bool,
    /// Why the last passphrase did not do.
    failed: Option<String>,
}

/// An empty field that has the keyboard.
fn empty_focused() -> TextEdit {
    let mut edit = TextEdit::new("");
    edit.focused = true;
    edit
}

/// Asks for the passphrase of `device`.
pub fn open_unlock(s: &mut Ui, device: Device, then_open: bool) {
    let typed = empty_focused();
    let state = Unlock {
        device,
        then_open,
        busy: false,
        failed: None,
    };
    s.dialogs.open = Some(Open::Unlock(Box::new(state), Box::new(typed)));
}

/// The volume is unlocked: its dialog closes.
pub fn unlocked(s: &mut Ui) {
    if matches!(s.dialogs.open, Some(Open::Unlock(..))) {
        s.dialogs.open = None;
    }
}

/// The volume stays locked, for the reason `error`: another try.
pub fn unlock_failed(s: &mut Ui, error: &str) {
    if let Some(Open::Unlock(state, typed)) = &mut s.dialogs.open {
        state.busy = false;
        state.failed = Some(format!("Not unlocked: {error}."));
        **typed = empty_focused();
    }
}

/// Opens Tags and rating… for `paths`, once what is noted on them is read.
pub fn open_tags(s: &mut Ui, paths: Vec<std::path::PathBuf>) {
    s.poster().spawn(
        "rustphin-tags-read",
        move || {
            let noted = |path: std::path::PathBuf| {
                let marks = rustphin_platform::marks::read(&path);
                (path, marks)
            };
            EditMarks::new(paths.into_iter().map(noted).collect())
        },
        |ui, state| {
            let mut tags = TextEdit::new(&state.tags);
            tags.focused = true;
            let fields = [tags, TextEdit::new(&state.comment)];
            ui.dialogs.open = Some(Open::Marks(Box::new(state), Box::new(fields)));
        },
    );
}

/// Opens the Properties of `paths` together. They are read, and what is in
/// their folders counted, off the UI thread.
pub fn open_several(s: &mut Ui, paths: Vec<std::path::PathBuf>) {
    use rustphin_core::Fs as _;
    let stop = Arc::new(AtomicBool::new(false));
    let read = move || {
        let read = |path: std::path::PathBuf| {
            let info = rustphin_core::RealFs.info(&path);
            (path, info)
        };
        Several::new(paths.into_iter().map(read).collect())
    };
    s.poster()
        .spawn("rustphin-several", read, move |ui, several| {
            let folders = several.to_measure();
            ui.dialogs.open = Some(Open::Several(
                Box::new(several),
                Counting(Arc::clone(&stop)),
            ));
            if folders.is_empty() {
                return;
            }
            let count = {
                let stop = Arc::clone(&stop);
                move || {
                    let (mut all, seen) = (FolderSize::default(), AtomicU64::new(0));
                    for folder in folders {
                        match folder_size(&folder, &stop, &seen) {
                            Ok(inside) => {
                                all.bytes += inside.bytes;
                                all.unreadable += inside.unreadable;
                                all.items += inside.items;
                                all.cancelled |= inside.cancelled;
                            }
                            Err(_) => all.unreadable += 1,
                        }
                    }
                    all
                }
            };
            ui.poster()
                .spawn("rustphin-several-size", count, move |ui, all| {
                    // Another dialog may be open by now.
                    if let Some(Open::Several(several, counting)) = &mut ui.dialogs.open
                        && Arc::ptr_eq(&counting.0, &stop)
                    {
                        several.measured(all);
                    }
                });
        });
}

/// The dialog open, and an editor lent while none is.
#[derive(Default)]
pub struct Dialogs {
    /// The dialog open.
    pub open: Option<Open>,
    /// A dialog the planner asked for, opened in the next `poll` (which can
    /// move the keyboard and ask the desktop).
    pub asked: Option<Dialog>,
    spare: TextEdit,
}

/// Opens `dialog`, which the planner asked for.
pub fn open(s: &mut Ui, dialog: Dialog, tx: &mut Tx) {
    match dialog {
        Dialog::BatchRename(state) => {
            let fields = [
                TextEdit::new(&state.find),
                TextEdit::new(&state.replace),
                TextEdit::new(&state.pattern),
                TextEdit::new(&state.start),
                TextEdit::new(&state.step),
            ];
            s.dialogs.open = Some(Open::Batch(Box::new(state), Box::new(fields)));
            tx.focus_when_shown(Field::Find.key(), false);
        }
        Dialog::Compress(state) => {
            let name = Box::new(TextEdit::new(&state.name));
            s.dialogs.open = Some(Open::Compress(Box::new(state), name));
            tx.focus_when_shown(Field::Name.key(), false);
        }
        Dialog::ExtractTo(extract) => extract_to(extract, tx),
        Dialog::NetworkFolder(state) => {
            let fields = [TextEdit::new(&state.address), TextEdit::new(&state.name)];
            s.dialogs.open = Some(Open::Network(Box::new(state), Box::new(fields)));
            tx.focus_when_shown(Field::Address.key(), false);
        }
        Dialog::SelectPattern(state) => {
            s.dialogs.open = Some(Open::Select(Box::new(state), Box::default()));
            tx.focus_when_shown(Field::Names.key(), false);
        }
    }
}

/// Extract to…: the desktop's folder dialog, starting in the folder shown;
/// the archives are extracted into the folder chosen.
fn extract_to(extract: ExtractTo, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Extract to".to_owned(),
        directory: Some(extract.folder.clone()),
        ..FileDialogOptions::default()
    };
    tx.open_folder(
        options,
        move |_: &mut Ui, chosen, _: &mut Tx| match chosen {
            Ok(Some(into)) => {
                for request in extract.requests(&into) {
                    hub::start(request, false);
                }
            }
            Ok(None) => {}
            Err(error) => hub::say(format!("The folder could not be chosen: {error}."), true),
        },
    );
}

/// The editor of `field`, or a spare one while its dialog is closed.
fn editor(s: &mut Ui, field: Field) -> &mut TextEdit {
    let dialogs = &mut s.dialogs;
    match (&mut dialogs.open, field) {
        (Some(Open::Compress(_, name)), Field::Name) => name,
        (Some(Open::Network(_, fields)), Field::Address) => &mut fields[0],
        (Some(Open::Network(_, fields)), Field::PlaceName) => &mut fields[1],
        (Some(Open::Select(_, pattern)), Field::Names) => pattern,
        (Some(Open::Unlock(_, typed)), Field::Passphrase) => typed,
        (Some(Open::Marks(_, fields)), Field::Tags) => &mut fields[0],
        (Some(Open::Marks(_, fields)), Field::Comment) => &mut fields[1],
        (Some(Open::Batch(_, fields)), field)
            if !matches!(
                field,
                Field::Name
                    | Field::Address
                    | Field::PlaceName
                    | Field::Names
                    | Field::Tags
                    | Field::Comment
                    | Field::Passphrase
            ) =>
        {
            &mut fields[field as usize]
        }
        _ => &mut dialogs.spare,
    }
}

/// A field's text changed: the dialog's state takes it.
fn changed(s: &mut Ui, field: Field) {
    let typed = editor(s, field).text.clone();
    if field == Field::Names {
        let snapshot = s.pane().snapshot().cloned();
        if let (Some(Open::Select(state, _)), Some(snapshot)) = (&mut s.dialogs.open, snapshot) {
            state.typed(typed, &snapshot);
        }
        return;
    }
    match (&mut s.dialogs.open, field) {
        (Some(Open::Compress(state, _)), Field::Name) => state.name = typed,
        (Some(Open::Network(state, _)), Field::Address) => state.address = typed,
        (Some(Open::Network(state, _)), Field::PlaceName) => state.name = typed,
        (Some(Open::Marks(state, _)), Field::Tags) => state.tags = typed,
        (Some(Open::Marks(state, _)), Field::Comment) => state.comment = typed,
        (Some(Open::Batch(state, _)), field) => match field {
            Field::Find => state.find = typed,
            Field::Replace => state.replace = typed,
            Field::Pattern => state.pattern = typed,
            Field::Start => state.start = typed,
            Field::Step => state.step = typed,
            Field::Name
            | Field::Address
            | Field::PlaceName
            | Field::Names
            | Field::Tags
            | Field::Comment
            | Field::Passphrase => {}
        },
        _ => {}
    }
}

/// Rename or Compress: the request goes to the engine and the dialog
/// closes; nothing happens while the dialog says what is wrong.
pub fn accept(s: &mut Ui) {
    if let Some(Open::Network(state, _)) = &s.dialogs.open {
        if let Some(edit) = state.edit() {
            s.dialogs.open = None;
            crate::places::apply(
                s,
                vec![rustphin_view::places_panel::Effect::EditPlaces(edit)],
            );
        }
        return;
    }
    if let Some(Open::Select(state, _)) = &s.dialogs.open {
        let state = state.clone();
        if s.pane_mut().select_pattern(&state) {
            s.dialogs.open = None;
        }
        return;
    }
    if let Some(Open::Unlock(state, typed)) = &mut s.dialogs.open {
        if state.busy || typed.text.is_empty() {
            return;
        }
        state.busy = true;
        state.failed = None;
        let (device, then_open) = (state.device.clone(), state.then_open);
        let passphrase = typed.text.to_string();
        crate::places::unlock(s, device, passphrase, then_open);
        return;
    }
    let request = match &s.dialogs.open {
        Some(Open::Batch(state, _)) => state.request(),
        Some(Open::Compress(state, _)) => state.request(),
        Some(Open::Several(several, _)) => several.request(),
        Some(Open::Marks(state, _)) => state.request(),
        Some(Open::Network(..) | Open::Select(..) | Open::Unlock(..)) | None => None,
    };
    if let Some(request) = request {
        let admin = matches!(s.dialogs.open, Some(Open::Several(..))) && s.admin();
        hub::start(request, admin);
        s.dialogs.open = None;
    }
}

/// Cancel: the dialog closes.
pub fn cancel(s: &mut Ui) {
    s.dialogs.open = None;
}

/// A text field of a dialog, with its name for assistive technology and
/// Enter accepting.
fn field(s: &Ui, field: Field, label: &str, editing: &TextEdit) -> El {
    let t = &s.theme;
    let mut input = text_input(editing, t.body());
    if field == Field::Passphrase {
        input = input.secure();
    }
    // KDE's applications write comments of several lines.
    let more = match field {
        Field::Comment => editing.text.lines().count().clamp(1, 6) - 1,
        _ => 0,
    };
    let line = rustphin_view::metrics::size::PREVIEW_LINE * t.text_scale;
    crate::widgets::field_box::<Ui>(row(), field.key())
        .grow(1.0)
        .shrink()
        .min_w(size::PROPERTIES_ROW_LABEL)
        .h(size::BUTTON + more as f32 * line)
        .px(space::SM)
        .center_y()
        .squircle(size::RADIUS)
        .fill(t.content)
        .border(1.0, t.border_strong)
        .focus_within_ring(2.0, -2.0, t.accent)
        .child(
            input
                .key(field.key())
                .single_line()
                .grow(1.0)
                .color(t.text)
                .placeholder(label.to_owned(), t.text_muted)
                .label(label.to_owned())
                .on_edit(move |s: &mut Ui| editor(s, field))
                .on_input_change(move |s: &mut Ui, _| changed(s, field))
                // Escape is the dialog's (its modal's dismiss).
                .on_input_key(|s: &mut Ui, key: &KeyEvent, _| {
                    let enter = key.key == Key::Enter;
                    if enter {
                        accept(s);
                    }
                    enter
                }),
        )
}

/// A row of segments, one chosen: its words on the selection fill with the
/// accent edge under it (D-038), not colour alone.
pub fn segments(
    s: &Ui,
    key: &str,
    label: &str,
    choices: &[&str],
    chosen: usize,
    choose: impl Fn(&mut Ui, usize) + Clone + 'static,
) -> El {
    let t = &s.theme;
    let count = choices.len();
    let buttons = choices.iter().enumerate().map(|(at, words)| {
        let on = at == chosen;
        let choose = choose.clone();
        let content = el().grow(1.0).px(space::MD).center().child(
            text((*words).to_owned()).font(t.body()).color(if on {
                t.on_selection
            } else {
                t.text
            }),
        );
        crate::widgets::segment(t, at, count, on, size::BUTTON, content)
            .key(format!("{key}/{at}"))
            .role("radio")
            .label((*words).to_owned())
            .checked(on)
            .focusable(true)
            // A click leaves the keyboard in the field beside it (F-03).
            .preserve_focus_on_press(true)
            .on_press(move |s: &mut Ui| choose(s, at))
    });
    crate::widgets::segments(t, buttons)
        .key(key.to_owned())
        .role("radiogroup")
        .label(label.to_owned())
}

/// The dialog's frame: its title row with Cancel, its body, and the footer
/// with Cancel and the primary action.
/// What a dialog's frame holds.
struct Frame<'a> {
    key: &'static str,
    glyph: &'static rune::Icon,
    title: &'a str,
    description: &'a str,
    /// The primary action's words, icon and whether it can run.
    action: (&'a str, &'static rune::Icon, bool),
    width: f32,
}

fn frame(s: &Ui, frame: Frame<'_>, body: El) -> El {
    let Frame {
        key,
        glyph,
        title,
        description,
        action,
        width,
    } = frame;
    let t = &s.theme;
    let (words, action_glyph, ready) = action;
    let content = col()
        .w_full()
        .gap(space::MD)
        .child(
            row()
                .w_full()
                .h(size::DIALOG_TITLE)
                .pl(space::LG)
                .pr(space::XS)
                .gap(space::SM)
                .center_y()
                .child(icon(glyph, size::ICON).color(t.text))
                .child(
                    text(title.to_owned())
                        .font(t.title())
                        .color(t.text)
                        .truncate_middle()
                        .grow(1.0)
                        .shrink()
                        .role("heading"),
                )
                .child(widgets::dialog_icon_button(
                    t,
                    format!("{key}/cancel-x"),
                    &icons::X,
                    "Cancel",
                    "Cancel (Esc)",
                    |s: &mut Ui, _| cancel(s),
                )),
        )
        .child(body)
        .child(
            row()
                .w_full()
                .h(size::LINE)
                .pr(space::MD)
                .gap(space::SM)
                .justify_end()
                .center_y()
                .fill(t.chrome)
                .corners([0.0, 0.0, size::RADIUS_LG, size::RADIUS_LG])
                .continuous_corners()
                .child(widgets::dialog_button(
                    t,
                    format!("{key}/cancel"),
                    "Cancel (Esc)",
                    None,
                    Style::Plain,
                    true,
                    |s: &mut Ui, _| cancel(s),
                ))
                .child(widgets::dialog_button(
                    t,
                    format!("{key}/accept"),
                    words,
                    Some(action_glyph),
                    Style::Primary,
                    ready,
                    |s: &mut Ui, _| accept(s),
                )),
        );
    let card = widgets::dialog_card(t, key, width, title.to_owned(), content)
        .description(description.to_owned())
        .modal(false, |s: &mut Ui| cancel(s))
        .on_key(|s: &mut Ui, ev: &KeyEvent, _: &mut Tx| match ev.key {
            Key::Enter => {
                accept(s);
                true
            }
            _ => false,
        });
    widgets::on_scrim(t, format!("{key}/scrim"), card)
}

/// The dialog open, over a window `window` points across and high.
pub fn view(s: &Ui, window: [f32; 2]) -> Option<El> {
    match s.dialogs.open.as_ref()? {
        Open::Batch(state, fields) => Some(batch(s, state, fields, window)),
        Open::Compress(state, name) => Some(compress(s, state, name, window)),
        Open::Network(state, fields) => Some(network(s, state, fields, window)),
        Open::Select(state, pattern) => Some(select(s, state, pattern, window)),
        Open::Several(state, _) => Some(several(s, state, window)),
        Open::Marks(state, fields) => Some(marks(s, state, fields, window)),
        Open::Unlock(state, typed) => Some(unlock(s, state, typed, window)),
    }
}

fn batch(s: &Ui, state: &BatchRename, fields: &[TextEdit; 5], window: [f32; 2]) -> El {
    let t = &s.theme;
    let view = state.view();
    let mode = match state.mode {
        Mode::Replace => 0,
        Mode::Pattern => 1,
        Mode::Case => 2,
    };
    let mut rule = col().w_full().px(space::LG).gap(space::SM);
    rule = match state.mode {
        Mode::Replace => {
            let regex = state.regex;
            rule.child(
                row()
                    .w_full()
                    .gap(space::SM)
                    .center_y()
                    .child(field(s, Field::Find, "Text to find", &fields[0]))
                    .child(field(s, Field::Replace, "Replace with", &fields[1]))
                    .child(
                        row()
                            .key("batch/regex")
                            .gap(space::XS)
                            .center_y()
                            .role("checkbox")
                            .label("Regular expression")
                            .checked(regex)
                            .focusable(true)
                            .on_press(|s: &mut Ui| {
                                if let Some(Open::Batch(state, _)) = &mut s.dialogs.open {
                                    state.regex = !state.regex;
                                }
                            })
                            .child(
                                el().size(size::ICON, size::ICON)
                                    .center()
                                    .squircle(size::RADIUS_SM)
                                    .border(1.0, t.border_strong)
                                    .fill(if regex {
                                        t.accent
                                    } else {
                                        rune::Color::TRANSPARENT
                                    })
                                    .children(regex.then(|| {
                                        icon(&icons::CHECK, size::ICON_SMALL).color(t.on_button)
                                    })),
                            )
                            .child(text("Regular expression").font(t.body()).color(t.text)),
                    ),
            )
        }
        Mode::Pattern => rule
            .child(
                row()
                    .w_full()
                    .gap(space::MD)
                    .center_y()
                    .child(text("Pattern").font(t.body()).color(t.text_muted))
                    .child(field(s, Field::Pattern, "Pattern", &fields[2])),
            )
            .child(
                text("# is the counter. The number of # signs is how many digits it has. @ is the file's current name. Each file keeps its extension.")
                    .font(t.small())
                    .color(t.text_muted)
                    .wrap(),
            )
            .child(
                row()
                    .w_full()
                    .gap(space::MD)
                    .center_y()
                    .child(text("Start").font(t.body()).color(t.text_muted))
                    .child(field(s, Field::Start, "Start", &fields[3]))
                    .child(text("Step").font(t.body()).color(t.text_muted))
                    .child(field(s, Field::Step, "Step", &fields[4])),
            ),
        Mode::Case => {
            let chosen = match state.case {
                CaseChange::Lower => 0,
                CaseChange::Upper => 1,
                CaseChange::Words => 2,
            };
            rule.child(segments(
                s,
                "batch/case",
                "Case",
                &["Lower case", "Upper case", "Capitalise words"],
                chosen,
                |s, at| {
                    if let Some(Open::Batch(state, _)) = &mut s.dialogs.open {
                        state.case = [CaseChange::Lower, CaseChange::Upper, CaseChange::Words]
                            [at.min(2)];
                    }
                },
            ))
        }
    };
    let problems = format!("{} {}", view.problem, view.row_problems)
        .trim()
        .to_owned();
    if !problems.is_empty() {
        rule = rule.child(
            text(problems.clone())
                .font(t.body())
                .color(t.danger)
                .wrap()
                .role("alert")
                .label(problems),
        );
    }
    if view.unchanged {
        rule = rule.child(
            text("Nothing would change. Edit the rule to give the files new names.")
                .font(t.body())
                .color(t.text_muted)
                .wrap(),
        );
    }
    let rows = view.rows.iter().enumerate().map(|(at, preview)| {
        let ink = if !preview.problems.is_empty() {
            t.danger
        } else if preview.changes {
            t.text
        } else {
            t.text_muted
        };
        row()
            .key(format!("batch/row/{at}"))
            .w_full()
            .h(size::SETTING_ROW)
            .center_y()
            .role("listitem")
            .label(format!("{} becomes {}", preview.from, preview.to))
            .description(preview.problems.clone())
            .child(
                el().w_frac(0.5).pl(space::MD).child(
                    text(preview.from.clone())
                        .font(t.data())
                        .color(t.text_muted)
                        .truncate_middle(),
                ),
            )
            .child(
                row()
                    .w_frac(0.5)
                    .center_y()
                    .gap(space::XS)
                    // An icon, as an arrow as text loads system fonts (W-184).
                    .child(icon(&icons::ARROW_RIGHT, size::ICON_SMALL).color(ink))
                    .child(
                        text(preview.to.clone())
                            .font(t.data())
                            .color(ink)
                            .truncate_middle()
                            .shrink(),
                    ),
            )
    });
    // The dialog is at most 560 points high, as the Qt one: the preview
    // takes what the rule and the frame leave.
    let height = 560f32.min(window[1] - 2.0 * space::LG);
    let preview = el().w_full().px(space::LG).child(
        col()
            .key("batch/preview")
            .w_full()
            .h((height - 240.0).max(size::ROW + 3.0 * size::SETTING_ROW))
            .squircle(size::RADIUS)
            .fill(t.content)
            .border(1.0, t.border)
            .role("list")
            .label("Rename preview")
            .child(
                row()
                    .w_full()
                    .h(size::ROW)
                    .center_y()
                    .child(
                        el().w_frac(0.5)
                            .pl(space::MD)
                            .child(text("Current name").font(t.small()).color(t.text_muted)),
                    )
                    .child(
                        el().w_frac(0.5)
                            .child(text("New name").font(t.small()).color(t.text_muted)),
                    ),
            )
            .child(
                col()
                    .w_full()
                    .grow(1.0)
                    .shrink()
                    .min_h(0.0)
                    .scroll(rune::ScrollSpec {
                        stick_bottom: false,
                    })
                    .children(rows),
            ),
    );
    let body = col()
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .gap(space::MD)
        .child(el().px(space::LG).child(segments(
            s,
            "batch/mode",
            "Rule",
            &["Replace", "Pattern", "Case"],
            mode,
            |s, at| {
                if let Some(Open::Batch(state, _)) = &mut s.dialogs.open {
                    state.mode = [Mode::Replace, Mode::Pattern, Mode::Case][at.min(2)];
                }
            },
        )))
        .child(rule)
        .child(preview);
    let width = size::RENAME_DIALOG.min(window[0] - 2.0 * space::LG);
    frame(
        s,
        Frame {
            key: "batch",
            glyph: &icons::PENCIL,
            title: &view.title,
            description: "Review the preview before Rename; Escape cancels.",
            action: ("Rename (Enter)", &icons::PENCIL, view.ready),
            width,
        },
        body,
    )
}

fn compress(s: &Ui, state: &Compress, name: &TextEdit, window: [f32; 2]) -> El {
    let t = &s.theme;
    let (note, ready) = state.note();
    let label = |words: &str| {
        el().w(size::PROPERTIES_ROW_LABEL / 1.5)
            .child(text(words.to_owned()).font(t.body()).color(t.text_muted))
    };
    let formats: Vec<&str> = FORMATS.iter().map(|(_, words)| *words).collect();
    let levels: Vec<&str> = LEVELS.iter().map(|(_, words)| *words).collect();
    let body = col()
        .w_full()
        .px(space::LG)
        .gap(space::SM)
        .child(
            row()
                .w_full()
                .gap(space::MD)
                .center_y()
                .child(label("Name"))
                .child(field(s, Field::Name, "Archive name", name)),
        )
        .child(
            row()
                .w_full()
                .gap(space::MD)
                .center_y()
                .child(label("Format"))
                .child(segments(
                    s,
                    "compress/format",
                    "Format",
                    &formats,
                    state.format,
                    |s, at| {
                        if let Some(Open::Compress(state, _)) = &mut s.dialogs.open {
                            state.format = at.min(FORMATS.len() - 1);
                        }
                    },
                )),
        )
        .child(
            row()
                .w_full()
                .gap(space::MD)
                .center_y()
                .child(label("Compression"))
                .child(segments(
                    s,
                    "compress/level",
                    "Compression",
                    &levels,
                    state.level,
                    |s, at| {
                        if let Some(Open::Compress(state, _)) = &mut s.dialogs.open {
                            state.level = at.min(LEVELS.len() - 1);
                        }
                    },
                )),
        )
        .child(
            text(note.clone())
                .font(t.body())
                .color(if ready { t.text_muted } else { t.danger })
                .wrap()
                .role(if ready { "text" } else { "alert" })
                .label(note),
        );
    let width = size::DIALOG.min(window[0] - 2.0 * space::LG);
    frame(
        s,
        Frame {
            key: "compress",
            glyph: &icons::FILE_ARCHIVE,
            title: &state.title(),
            description: "",
            action: ("Compress (Enter)", &icons::FILE_ARCHIVE, ready),
            width,
        },
        body,
    )
}

/// Add network folder… (W-254): the address and a name, kept under Remote.
fn select(s: &Ui, state: &SelectPattern, pattern: &TextEdit, window: [f32; 2]) -> El {
    let t = &s.theme;
    let (note, ready) = state.note();
    let body = col()
        .w_full()
        .px(space::LG)
        .gap(space::SM)
        .child(
            row()
                .w_full()
                .child(field(s, Field::Names, "Pattern, such as *.jpg", pattern)),
        )
        .child(
            el().w_full()
                .role("status")
                .label(note.clone())
                .child(text(note).font(t.body()).color(t.text_muted).wrap()),
        );
    let width = size::DIALOG.min(window[0] - 2.0 * space::LG);
    frame(
        s,
        Frame {
            key: "select",
            glyph: &icons::SQUARE_CHECK,
            title: "Select by pattern",
            description: "",
            action: ("Select (Enter)", &icons::SQUARE_CHECK, ready),
            width,
        },
        body,
    )
}

fn unlock(s: &Ui, state: &Unlock, typed: &TextEdit, window: [f32; 2]) -> El {
    let t = &s.theme;
    let name = rustphin_view::places_panel::device_name(&state.device);
    let (note, failed) = match &state.failed {
        Some(words) => (words.clone(), true),
        None if state.busy => ("Unlocking\u{2026}".to_owned(), false),
        None => ("Eject or unmount locks it again.".to_owned(), false),
    };
    let body = col()
        .w_full()
        .px(space::LG)
        .gap(space::MD)
        .child(
            row()
                .w_full()
                .child(field(s, Field::Passphrase, "Passphrase", typed)),
        )
        .child(
            text(note.clone())
                .font(t.body())
                .color(if failed { t.danger } else { t.text_muted })
                .wrap()
                .role(if failed { "alert" } else { "text" })
                .label(note),
        );
    let title = format!("Unlock \u{201c}{name}\u{201d}");
    frame(
        s,
        Frame {
            key: "unlock",
            glyph: &icons::LOCK_KEYHOLE,
            title: &title,
            description: "",
            action: (
                "Unlock (Enter)",
                &icons::LOCK_KEYHOLE,
                !state.busy && !typed.text.is_empty(),
            ),
            width: size::DIALOG.min(window[0] - 2.0 * space::LG),
        },
        body,
    )
}

fn marks(s: &Ui, state: &EditMarks, fields: &[TextEdit; 2], window: [f32; 2]) -> El {
    let t = &s.theme;
    let line = |words: &str, value: El| {
        let label = text(words.to_owned()).font(t.body()).color(t.text_muted);
        row()
            .w_full()
            .gap(space::MD)
            .center_y()
            .child(el().w(size::PROPERTIES_ROW_LABEL / 1.5).child(label))
            .child(value)
    };
    let (tags_differ, comments_differ) = state.differ();
    let hint = |differ: bool, words: &'static str| {
        if differ {
            "Varies. What you type replaces all"
        } else {
            words
        }
    };
    let stars = segments(
        s,
        "marks/stars",
        "Rating",
        &STARS,
        state.stars().unwrap_or(usize::MAX),
        |s: &mut Ui, at| {
            if let Some(Open::Marks(state, _)) = &mut s.dialogs.open {
                state.choose_stars(at);
            }
        },
    );
    let mut rating = row().gap(space::SM).center_y().child(stars);
    if state.stars().is_none() {
        rating = rating.child(text("Varies").font(t.body()).color(t.text_muted));
    }
    let tags_hint = hint(tags_differ, "Tags, with commas between them");
    let body = col()
        .w_full()
        .px(space::LG)
        .gap(space::MD)
        .child(line("Tags", field(s, Field::Tags, tags_hint, &fields[0])))
        .child(line("Rating", rating))
        .child(line(
            "Comment",
            field(
                s,
                Field::Comment,
                hint(comments_differ, "Comment"),
                &fields[1],
            ),
        ))
        .child(
            text("Dolphin and other KDE applications show them too.")
                .font(t.body())
                .color(t.text_muted)
                .wrap(),
        );
    frame(
        s,
        Frame {
            key: "marks",
            glyph: &icons::BOOKMARK,
            title: &state.title(),
            description: "",
            action: ("Save (Enter)", &icons::CHECK, state.request().is_some()),
            width: size::COMPRESS_DIALOG.min(window[0] - 2.0 * space::LG),
        },
        body,
    )
}

fn several(s: &Ui, state: &Several, window: [f32; 2]) -> El {
    let t = &s.theme;
    let line = |label: &str, value: El| {
        row()
            .w_full()
            .gap(space::SM)
            .center_y()
            .child(
                el().w(size::PROPERTIES_LABEL)
                    .child(text(label.to_owned()).font(t.body()).color(t.text_muted)),
            )
            .child(value)
    };
    let mut body = col().w_full().px(space::LG).gap(space::MD);
    for (label, value) in state.facts(&jiff::tz::TimeZone::system()) {
        let shown = text(value.clone()).font(t.data()).color(t.text).wrap();
        body = body.child(
            line(label, shown.grow(1.0).shrink())
                .role("group")
                .label(format!("{label}: {value}")),
        );
    }
    if state.has_permissions() {
        body = body
            .child(widgets::divider(t))
            .child(text("Permissions").font(t.strong()).color(t.text));
        let choices = ACCESS_CHOICES.map(|choice| choice.label(false));
        for (class, who) in (0u8..).zip(CLASSES) {
            let shared = state.shared(class);
            let mut value = row().gap(space::SM).center_y().child(segments(
                s,
                &format!("several/access-{class}"),
                who,
                &choices,
                shared.unwrap_or(usize::MAX),
                move |s: &mut Ui, at| {
                    if let Some(Open::Several(state, _)) = &mut s.dialogs.open {
                        state.choose(class, at);
                    }
                },
            ));
            if shared.is_none() {
                value = value.child(text("Varies").font(t.body()).color(t.text_muted));
            }
            body = body.child(line(who, value));
        }
        body = body.child(text(state.note()).font(t.body()).color(t.text_muted).wrap());
    }
    let title = format!("{} \u{2014} Properties", state.title());
    frame(
        s,
        Frame {
            key: "several",
            glyph: &icons::INFO,
            title: &title,
            description: "",
            action: ("Apply (Enter)", &icons::CHECK, state.request().is_some()),
            width: size::RENAME_DIALOG.min(window[0] - 2.0 * space::LG),
        },
        body,
    )
}

fn network(s: &Ui, state: &NetworkFolder, fields: &[TextEdit; 2], window: [f32; 2]) -> El {
    let t = &s.theme;
    let (note, ready) = state.note();
    let label = |words: &str| {
        el().w(size::PROPERTIES_ROW_LABEL / 1.5)
            .child(text(words.to_owned()).font(t.body()).color(t.text_muted))
    };
    let line = |words: &str, field_key: Field, hint: &str, editing: &TextEdit| {
        row()
            .w_full()
            .gap(space::MD)
            .center_y()
            .child(label(words))
            .child(field(s, field_key, hint, editing))
    };
    let body = col()
        .w_full()
        .px(space::LG)
        .gap(space::SM)
        .child(line(
            "Address",
            Field::Address,
            "sftp://user@server/folder",
            &fields[0],
        ))
        .child(line(
            "Name",
            Field::PlaceName,
            "Name in the places",
            &fields[1],
        ))
        .child(
            text(note.clone())
                .font(t.body())
                .color(if ready { t.text_muted } else { t.danger })
                .wrap()
                .role(if ready { "text" } else { "alert" })
                .label(note),
        );
    let width = size::DIALOG.min(window[0] - 2.0 * space::LG);
    frame(
        s,
        Frame {
            key: "network",
            glyph: &icons::SERVER,
            title: "Add network folder",
            description: "",
            action: ("Add (Enter)", &icons::SERVER, ready),
            width,
        },
        body,
    )
}
