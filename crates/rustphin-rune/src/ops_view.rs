//! What the file operations show in a window (W-114f, W-173f), as the Qt
//! build's `NoticeBar.qml` and `QuestionDialog.qml` show them: over the
//! bottom of the window the progress of what runs (Stop) and the latest
//! notice (Undo, Dismiss); over everything, the question an operation asks
//! (a conflict, a confirmation, a password), answered by its buttons or
//! their keys. The words and choices are `rustphin_view::operation_board`'s.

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
    let mut bar = col().key("ops").w_full();
    if let Some(line) = progress {
        let label = if running > 1 {
            format!("{} (and {} more)", line.label, running - 1)
        } else {
            line.label.clone()
        };
        let glyph = icons::by_name(&line.icon).unwrap_or(&icons::LOADER);
        let mut track = el()
            .w(size::PROGRESS_MIN * 2.0)
            .h(size::USAGE)
            .radius(size::RADIUS)
            .fill(t.track);
        if let Some(fraction) = line.fraction {
            track = track.child(
                el().h_full()
                    .w_frac(fraction.clamp(0.0, 1.0))
                    .radius(size::RADIUS)
                    .fill(t.activity),
            );
        }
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
                .child(widgets::icon_button(
                    t,
                    "ops/stop",
                    &icons::CIRCLE_STOP,
                    "Stop",
                    "Stop this operation",
                    |_, _| hub::cancel(None),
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
            .child(icon(glyph, size::ICON).color(ink))
            .child(
                text(notice.text.clone())
                    .font(t.body())
                    .color(t.text)
                    .truncate()
                    .grow(1.0)
                    .shrink(),
            );
        if notice.offers_undo {
            line = line.child(widgets::button(
                t,
                "ops/undo",
                "Undo (Ctrl+Z)",
                Some(&icons::UNDO_2),
                Style::Plain,
                true,
                |_, _| hub::undo(),
            ));
        }
        bar = bar.child(line.child(widgets::icon_button(
            t,
            "ops/dismiss",
            &icons::X,
            "Dismiss",
            "Dismiss this message",
            |_, _| hub::dismiss_notice(),
        )));
    }
    Some(bar)
}

/// The question an operation asks, over the window, when there is one.
pub fn question(s: &Ui) -> Option<El> {
    let shown = hub::with(|hub| hub.board.question(&TimeZone::system()))?;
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
        .modal(false, |_: &mut Ui| {})
        .focusable(true)
        .autofocus()
        .on_key(move |s: &mut Ui, ev: &KeyEvent, _: &mut Tx| question_key(s, ev));
    Some(
        col()
            .key("question/scrim")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .fill(t.scrim)
            .items_center()
            .justify_center()
            .child(card),
    )
}

/// The password field's key.
const PASSWORD: &str = "question/password";

/// Answers the question shown with `value`, with the password and the
/// "for all" box as they are.
pub fn answer(s: &mut Ui, value: Answer) {
    let asking = std::mem::take(&mut s.asking);
    let password = Some(asking.password.text.clone()).filter(|text| !text.is_empty());
    hub::answer(value, asking.apply_to_all, password);
}

/// A key while the question is shown: a button's key, or A for the box.
fn question_key(s: &mut Ui, ev: &KeyEvent) -> bool {
    let Some(shown) = hub::with(|hub| hub.board.question(&TimeZone::system())) else {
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
