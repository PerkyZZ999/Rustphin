//! What the file operations show in a window (W-114f, W-149, W-173f), as
//! the Qt build's `NoticeBar.qml`, `QuestionDialog.qml`, `TransferDialog.qml`
//! and `ProblemsDialog.qml` show them: over the bottom of the window the
//! progress of what runs (Details, Stop) and the latest notice (Details,
//! Undo, Dismiss); over everything, the question an operation asks (a
//! conflict, a confirmation, a password), answered by its buttons or their
//! keys; every running operation on a card with its speed over the last
//! minute; what the last operation left out. The words and choices are
//! `rustphin_view::operation_board`'s.

use std::time::Instant;

use jiff::tz::TimeZone;
use rune::{El, Key, KeyEvent, TextEdit, Tx, col, el, icon, row, text, text_input};
use rustphin_view::{
    metrics::{size, space},
    questions::{Answer, Shown, Style},
};

use crate::{app::Ui, hub, icons, widgets};

/// The question's password field and its "for all" box.
#[derive(Default)]
pub struct Asking {
    /// What is typed into the password field.
    pub password: TextEdit,
    /// "Do the same for all other conflicts".
    pub apply_to_all: bool,
}

/// A dialog of the operations' over the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialog {
    /// Every running operation; `seen` once one was shown, so that it
    /// closes itself when the last one ends, as KDE's copy window does.
    Transfers { seen: bool },
    /// What the last operation left out.
    Problems,
}

/// Show running operations: the transfer dialog.
pub fn show_operations(s: &mut Ui) {
    s.ops_dialog = Some(Dialog::Transfers { seen: false });
}

/// The notice's Details: what the last operation left out, or that it left
/// nothing out.
pub fn show_problems(s: &mut Ui) {
    if hub::with(|hub| hub.board.problems().is_some()) {
        s.ops_dialog = Some(Dialog::Problems);
    } else {
        hub::say("The last operation left nothing out.".to_owned(), false);
    }
}

/// Keeps the dialog shown in step with the operations: the transfer dialog
/// closes when the last operation it showed ends, the problems dialog when
/// there are none any more. True when that changed anything.
pub fn follow_dialog(s: &mut Ui) -> bool {
    let before = s.ops_dialog;
    s.ops_dialog = match s.ops_dialog {
        Some(Dialog::Transfers { seen }) => {
            let running = hub::with(|hub| !hub.board.transfers(Instant::now()).is_empty());
            match (running, seen) {
                (true, _) => Some(Dialog::Transfers { seen: true }),
                (false, true) => None,
                (false, false) => Some(Dialog::Transfers { seen: false }),
            }
        }
        Some(Dialog::Problems) if hub::with(|hub| hub.board.problems().is_none()) => None,
        other => other,
    };
    s.ops_dialog != before
}

/// A bar of `fraction` (0 to 1) of its width; an empty track while unknown.
fn progress_track(t: &crate::theme::Theme, fraction: Option<f32>) -> El {
    let mut track = el().h(size::USAGE).radius(size::RADIUS).fill(t.track);
    if let Some(fraction) = fraction {
        track = track.child(
            el().h_full()
                .w_frac(fraction.clamp(0.0, 1.0))
                .radius(size::RADIUS)
                .fill(t.activity),
        );
    }
    track
}

/// The progress line and the notice, when there are any.
pub fn notice_bar(s: &Ui) -> Option<El> {
    let t = &s.theme;
    let (progress, running, notice) = hub::with(|hub| {
        let board = &hub.board;
        (
            board.progress(Instant::now()),
            board.running_count(),
            board.notice().cloned(),
        )
    });
    if progress.is_none() && notice.is_none() {
        return None;
    }
    let mut bar = col().key("ops").transition(crate::motion::rise()).w_full();
    if let Some(line) = progress {
        let label = if running > 1 {
            format!("{} (and {} more)", line.label, running - 1)
        } else {
            line.label.clone()
        };
        let glyph = icons::by_name(&line.icon).unwrap_or(&icons::LOADER);
        let track = progress_track(t, line.fraction).w(size::PROGRESS_MIN * 2.0);
        bar = bar.child(
            row()
                .key("ops/progress")
                .w_full()
                .h(size::LINE)
                .pl(space::MD)
                .pr(space::XS)
                .gap(space::SM)
                .center_y()
                .fill(t.chrome_raised)
                .role("progressbar")
                .label(label.clone())
                .child(icon(glyph, size::ICON).color(t.text_muted))
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text(label).font(t.body()).color(t.text).truncate())
                        .child(
                            text(line.detail)
                                .font(t.small_data())
                                .color(t.text_muted)
                                .truncate(),
                        ),
                )
                .child(track)
                .child(widgets::button(
                    t,
                    "ops/details",
                    "Details",
                    None,
                    Style::Plain,
                    true,
                    |s, _| show_operations(s),
                ))
                .child(widgets::icon_button(
                    t,
                    "ops/stop",
                    &icons::CIRCLE_STOP,
                    "Stop",
                    "Stop this operation",
                    |_: &mut Ui, _| hub::cancel(None),
                )),
        );
    }
    if let Some(notice) = notice {
        let glyph = icons::by_name(notice.icon()).unwrap_or(&icons::INFO);
        let ink = if notice.is_error {
            t.danger
        } else if notice.icon() == "circle-check" {
            t.success
        } else {
            t.text_muted
        };
        let mut line = row()
            .key("ops/notice")
            .w_full()
            .h(size::LINE)
            .pl(space::MD)
            .pr(space::XS)
            .gap(space::SM)
            .center_y()
            .fill(if notice.is_error {
                t.danger_surface
            } else {
                t.chrome_raised
            })
            .border(if notice.is_error { 1.0 } else { 0.0 }, t.danger_border)
            .role("alert")
            .label(notice.text.clone())
            .transition(crate::motion::page())
            .child(
                // A finished operation's check pops in (W-174g).
                el().key(format!("ops/mark/{}", notice.icon()))
                    .transition(if notice.icon() == "circle-check" {
                        crate::motion::confirm()
                    } else {
                        rune::Transition::opacity()
                    })
                    .child(icon(glyph, size::ICON).color(ink)),
            )
            .child(
                text(notice.text.clone())
                    .font(t.body())
                    .color(t.text)
                    .truncate()
                    .grow(1.0)
                    .shrink(),
            );
        if hub::with(|hub| hub.board.problems().is_some()) {
            line = line.child(widgets::button(
                t,
                "ops/problems",
                "Details",
                None,
                Style::Plain,
                true,
                |s, _| show_problems(s),
            ));
        }
        if notice.offers_undo {
            line = line.child(widgets::button(
                t,
                "ops/undo",
                "Undo (Ctrl+Z)",
                Some(&icons::UNDO_2),
                Style::Plain,
                true,
                |s: &mut Ui, _| hub::undo(s.admin()),
            ));
        }
        bar = bar.child(line.child(widgets::icon_button(
            t,
            "ops/dismiss",
            &icons::X,
            "Dismiss",
            "Dismiss this message",
            |_: &mut Ui, _| hub::dismiss_notice(),
        )));
    }
    Some(bar)
}

/// The question an operation asks, over the window, when there is one.
pub fn question(s: &Ui) -> Option<El> {
    let shown = asked(s)?;
    let t = &s.theme;
    let glyph = icons::by_name(shown.icon).unwrap_or(&icons::INFO);
    let mut content = col()
        .w_full()
        .gap(space::MD)
        .pt(space::LG)
        .child(
            row()
                .w_full()
                .px(space::LG)
                .gap(space::SM)
                .center_y()
                .child(icon(glyph, size::ICON_LARGE / 1.5).color(t.text))
                .child(
                    text(shown.title.clone())
                        .font(t.title())
                        .color(t.text)
                        .wrap()
                        .grow(1.0)
                        .shrink()
                        .role("heading"),
                ),
        )
        .child(
            el().w_full().px(space::LG).child(
                text(shown.sentence.clone())
                    .font(t.body())
                    .color(t.text_muted)
                    .wrap(),
            ),
        );
    for (label, value) in &shown.facts {
        content = content.child(
            row()
                .w_full()
                .px(space::LG)
                .gap(space::SM)
                .child(
                    el().w(size::FACT_LABEL)
                        .child(text(label.clone()).font(t.small()).color(t.text_muted)),
                )
                .child(
                    text(value.clone())
                        .font(t.data())
                        .color(t.text)
                        .truncate_middle()
                        .grow(1.0)
                        .shrink(),
                ),
        );
    }
    if !shown.names.is_empty() {
        let names = shown.names.iter().map(|name| {
            let mut line = row()
                .w_full()
                .h(size::CONTROL)
                .px(space::MD)
                .gap(space::SM)
                .center_y();
            if let Some(glyph) = icons::by_name(name.icon) {
                line = line.child(icon(glyph, size::ICON).color(t.text_muted));
            }
            line = line.child(
                text(name.name.clone())
                    .font(t.data())
                    .color(t.text)
                    .truncate_middle()
                    .grow(1.0)
                    .shrink(),
            );
            if !name.detail.is_empty() {
                line = line.child(
                    text(name.detail.clone())
                        .font(t.small_data())
                        .color(t.text_muted),
                );
            }
            line
        });
        content = content.child(
            el().w_full().px(space::LG).child(
                col()
                    .key("question/names")
                    .w_full()
                    .max_h(size::MENU_VISIBLE / 2.0)
                    .radius(size::RADIUS)
                    .border(1.0, t.border)
                    .scroll(rune::ScrollSpec {
                        stick_bottom: false,
                    })
                    .children(names),
            ),
        );
    }
    if !shown.note.is_empty() {
        content = content.child(
            el().w_full().px(space::LG).child(
                text(shown.note.clone())
                    .font(t.small())
                    .color(t.text_muted)
                    .wrap(),
            ),
        );
    }
    if shown.password {
        content = content.child(
            el().w_full().px(space::LG).child(
                row()
                    .w_full()
                    .h(size::BUTTON)
                    .px(space::SM)
                    .center_y()
                    .radius(size::RADIUS)
                    .fill(t.content)
                    .border(2.0, t.accent)
                    .child(
                        text_input(&s.asking.password, t.body())
                            .key(PASSWORD)
                            .single_line()
                            .secure()
                            .grow(1.0)
                            .color(t.text)
                            .label("Archive password")
                            .on_edit(|s: &mut Ui| &mut s.asking.password)
                            .on_input_key(|s: &mut Ui, key: &KeyEvent, _| match key.key {
                                Key::Enter => {
                                    answer(s, Answer::Accept);
                                    true
                                }
                                Key::Escape => {
                                    answer(s, Answer::Cancel);
                                    true
                                }
                                _ => false,
                            }),
                    ),
            ),
        );
    }
    if shown.apply_to_all {
        let on = s.asking.apply_to_all;
        content = content.child(
            row()
                .key("question/all")
                .px(space::LG)
                .gap(space::SM)
                .center_y()
                .role("checkbox")
                .label("Do the same for all other conflicts (A)")
                .checked(on)
                .on_press(|s: &mut Ui| s.asking.apply_to_all = !s.asking.apply_to_all)
                .child(
                    el().size(size::ICON, size::ICON)
                        .center()
                        .radius(size::RADIUS)
                        .border(1.0, t.border_strong)
                        .fill(if on {
                            t.accent
                        } else {
                            rune::Color::TRANSPARENT
                        })
                        .children(
                            on.then(|| icon(&icons::CHECK, size::ICON_SMALL).color(t.on_button)),
                        ),
                )
                .child(
                    text("Do the same for all other conflicts (A)")
                        .font(t.body())
                        .color(t.text),
                ),
        );
    }
    let buttons = shown.buttons.iter().map(|button| {
        let value = button.answer;
        widgets::button(
            t,
            format!("question/{}", value.number()),
            &button.label,
            icons::by_name(button.icon),
            button.style,
            button.enabled,
            move |s, _| answer(s, value),
        )
    });
    content = content.child(
        row()
            .w_full()
            .px(space::MD)
            .py(space::MD)
            .gap(space::SM)
            .justify_end()
            .fill(t.chrome)
            .radius(size::RADIUS)
            .children(buttons),
    );
    let width = size::DIALOG;
    let card = widgets::surface(t, "question", content)
        .w(width + 2.0 * widgets::HALO)
        .role("dialog")
        .label(shown.title.clone())
        .description(shown.description.clone())
        .transition(crate::motion::dialog())
        .modal(false, |_: &mut Ui| {})
        .focusable(true)
        .autofocus()
        .on_key(move |s: &mut Ui, ev: &KeyEvent, _: &mut Tx| question_key(s, ev));
    Some(
        col()
            .key("question/scrim")
            .transition(crate::motion::scrim())
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .fill(t.scrim)
            .items_center()
            .justify_center()
            .child(card),
    )
}

/// The dialog shown, the transfer or the problems dialog, over a window of
/// `window` points.
pub fn dialog(s: &Ui, window: [f32; 2]) -> Option<El> {
    let width = size::DIALOG.min(window[0] - 2.0 * space::LG);
    let (key, title, body) = match s.ops_dialog? {
        Dialog::Transfers { .. } => {
            let title = "Running operations".to_owned();
            (TRANSFERS, title, transfers(s, width, window[1]))
        }
        Dialog::Problems => {
            let (title, body) = problems(s)?;
            (PROBLEMS, title, body)
        }
    };
    let t = &s.theme;
    let content = col()
        .w_full()
        .px(space::LG)
        .py(space::LG)
        .gap(space::MD)
        .child(
            text(title.clone())
                .font(t.title())
                .color(t.text)
                .wrap()
                .role("heading"),
        )
        .child(body)
        .child(row().w_full().justify_end().child(widgets::button(
            t,
            format!("{key}/close"),
            "Close",
            None,
            Style::Plain,
            true,
            |s: &mut Ui, _| s.ops_dialog = None,
        )));
    let card = widgets::surface(t, key, content)
        .w(width + 2.0 * widgets::HALO)
        .role("dialog")
        .label(title)
        .transition(crate::motion::dialog())
        .modal(true, |s: &mut Ui| s.ops_dialog = None)
        .focusable(true)
        .autofocus();
    Some(
        col()
            .key(format!("{key}/scrim"))
            .transition(crate::motion::scrim())
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .fill(t.scrim)
            .items_center()
            .justify_center()
            .child(card),
    )
}

/// The transfer dialog's key.
pub const TRANSFERS: &str = "transfers";
/// The problems dialog's key.
pub const PROBLEMS: &str = "problems";

/// Every running operation on a card of its own, in a dialog `width`
/// points wide over a window `height` points high.
fn transfers(s: &Ui, width: f32, height: f32) -> El {
    let t = &s.theme;
    let cards = hub::with(|hub| hub.board.transfers(Instant::now()));
    if cards.is_empty() {
        return text(
            "No operation is running. A copy, move or other operation that takes a while is shown here.",
        )
        .font(t.body())
        .color(t.text_muted)
        .wrap();
    }
    // The graph fills the card inside the dialog's and the card's margins.
    let graph_width = (width - 2.0 * space::LG - 2.0 * space::MD - 2.0).max(1.0);
    let shown: Vec<&str> = cards.iter().map(|card| card.id.as_str()).collect();
    let room = (height - size::DIALOG_TITLE - size::BUTTON - 6.0 * space::LG).max(size::LINE);
    let list = cards.iter().enumerate().map(|(index, card)| {
        let id = card.id.clone();
        let glyph = icons::by_name(&card.icon).unwrap_or(&icons::LOADER);
        let pace = if card.pace.is_empty() {
            "Measuring the speed\u{2026}".to_owned()
        } else {
            card.pace.clone()
        };
        let mut graph = el()
            .key(format!("{TRANSFERS}/{id}/graph"))
            .w(graph_width)
            .h(size::SPEED_GRAPH)
            .role("img")
            .label(
                format!("Speed over the last minute. {}", card.graph.peak)
                    .trim_end()
                    .to_owned(),
            )
            .child(
                el().absolute(0.0, size::SPEED_GRAPH - size::HAIRLINE)
                    .w(graph_width)
                    .h(size::HAIRLINE)
                    .fill(t.track),
            );
        if card.graph.points.len() > 1
            && let Some(icons) = s.icons.as_ref()
        {
            let image = icons.graph(
                &id,
                &crate::types::Graph {
                    points: &card.graph.points,
                    span: card.graph.span,
                    width: graph_width,
                    height: size::SPEED_GRAPH,
                    scale: s.scale.get(),
                    ink: t.srgb.activity,
                },
                &shown,
            );
            graph = graph.pixels(image.pixels());
        }
        let stop_id = id.clone();
        col()
            .key(format!("{TRANSFERS}/{id}"))
            // Cards stagger in; a finished one folds away (W-174g).
            .transition(crate::motion::grow())
            .enter_delay(crate::motion::stagger(index))
            .w_full()
            .px(space::MD)
            .py(space::MD)
            .gap(space::SM)
            .radius(size::RADIUS)
            .border(1.0, t.border_strong)
            .role("group")
            .label(card.label.clone())
            .child(
                row()
                    .w_full()
                    .gap(space::SM)
                    .center_y()
                    .child(icon(glyph, size::ICON).color(t.text_muted))
                    .child(
                        text(card.label.clone())
                            .font(t.body())
                            .color(t.text)
                            .truncate()
                            .grow(1.0)
                            .shrink(),
                    )
                    .child(widgets::icon_button(
                        t,
                        format!("{TRANSFERS}/{id}/stop"),
                        &icons::CIRCLE_STOP,
                        &format!("Stop: {}", card.label),
                        "Stop this operation",
                        move |_: &mut Ui, _| {
                            if let Ok(number) = stop_id.parse() {
                                hub::cancel(Some(rustphin_core::ops::OpId::from_u64(number)));
                            }
                        },
                    )),
            )
            .child(
                progress_track(t, (card.fraction >= 0.0).then_some(card.fraction))
                    .w_full()
                    .role("progressbar")
                    .label(card.label.clone()),
            )
            .child(
                text(card.done.clone())
                    .font(t.small_data())
                    .color(t.text_muted)
                    .truncate(),
            )
            .child(
                text(card.current.clone())
                    .font(t.small_data())
                    .color(t.text_muted)
                    .truncate_middle(),
            )
            .child(
                row()
                    .w_full()
                    .pt(space::XS)
                    .gap(space::MD)
                    .child(
                        text(pace)
                            .font(t.small_data())
                            .color(t.text)
                            .truncate()
                            .grow(1.0)
                            .shrink(),
                    )
                    .child(
                        text(card.graph.peak.clone())
                            .font(t.small_data())
                            .color(t.text_muted),
                    ),
            )
            .child(graph)
    });
    col()
        .key(format!("{TRANSFERS}/cards"))
        .w_full()
        .gap(space::SM)
        .max_h(room)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .children(list)
}

/// The problems dialog's title and list: each entry left out, with why.
fn problems(s: &Ui) -> Option<(String, El)> {
    let t = &s.theme;
    let (title, entries) = hub::with(|hub| {
        hub.board
            .problems()
            .map(|problems| (problems.title.clone(), problems.entries.clone()))
    })?;
    let lines = entries.into_iter().enumerate().map(|(at, entry)| {
        col()
            .key(format!("{PROBLEMS}/{at}"))
            .w_full()
            .gap(2.0)
            .pb(space::SM)
            .child(
                text(entry.path.to_string_lossy().into_owned())
                    .font(t.data())
                    .color(t.text)
                    .truncate_middle(),
            )
            .child(
                text(entry.reason)
                    .font(t.small())
                    .color(t.text_muted)
                    .wrap(),
            )
    });
    Some((
        format!("{title}: what was left out"),
        col()
            .key(format!("{PROBLEMS}/list"))
            .w_full()
            .max_h(size::MENU_VISIBLE)
            .scroll(rune::ScrollSpec {
                stick_bottom: false,
            })
            .children(lines),
    ))
}

/// The password field's key.
const PASSWORD: &str = "question/password";

/// The question shown: an operation's first, else the run question.
/// Whether a question is on screen.
pub fn asking(s: &Ui) -> bool {
    asked(s).is_some()
}

fn asked(s: &Ui) -> Option<Shown> {
    hub::with(|hub| hub.board.question(&TimeZone::system()))
        .or_else(|| s.launching.as_ref().map(|(_, _, shown)| shown.clone()))
        .or_else(|| s.close_asked.clone())
}

/// Answers the question shown with `value`, with the password and the
/// "for all" box as they are.
pub fn answer(s: &mut Ui, value: Answer) {
    if hub::with(|hub| hub.board.question(&TimeZone::system()).is_none())
        && let Some((path, program, _)) = s.launching.take()
    {
        return crate::pane_ops::carry_out(s, path, program, value);
    }
    if hub::with(|hub| hub.board.question(&TimeZone::system()).is_none())
        && s.close_asked.take().is_some()
    {
        s.close_now = value == Answer::Accept;
        return;
    }
    let asking = std::mem::take(&mut s.asking);
    let password = Some(asking.password.text.clone()).filter(|text| !text.is_empty());
    hub::answer(value, asking.apply_to_all, password);
}

/// A key while the question is shown: a button's key, or A for the box.
fn question_key(s: &mut Ui, ev: &KeyEvent) -> bool {
    let Some(shown) = asked(s) else {
        return false;
    };
    let key = match &ev.key {
        Key::Escape => "escape".to_owned(),
        Key::Enter => "enter".to_owned(),
        Key::Text(typed) => typed.to_lowercase(),
        _ => return false,
    };
    if key == "a" && shown.apply_to_all {
        s.asking.apply_to_all = !s.asking.apply_to_all;
        return true;
    }
    match answer_for(&shown, &key) {
        Some(value) => {
            answer(s, value);
            true
        }
        None => false,
    }
}

/// The answer the key `key` gives, as the Qt dialog reads it: K is Enter
/// when the box is offered.
fn answer_for(shown: &Shown, key: &str) -> Option<Answer> {
    let key = if key == "k" && shown.apply_to_all {
        "enter"
    } else {
        key
    };
    shown
        .buttons
        .iter()
        .find(|button| button.enabled && button.keys.contains(&key))
        .map(|button| button.answer)
}
