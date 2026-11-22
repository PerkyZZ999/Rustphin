//! Choosing an application on RUNE (W-169, W-173g), as the Qt build's
//! `AppChooserDialog.qml`: Open with › Other application… (open the file
//! with it, and keep it as the type's default if asked) and Properties'
//! Change… (only choose the default). The rows, words and choice are
//! `rustphin_view::app_chooser`'s.

use std::path::{Path, PathBuf};

use rune::{El, Key, KeyEvent, TextEdit, Tx, col, el, icon, row, text, text_input};
use rustphin_core::display_name;
use rustphin_view::{
    app_chooser::AppChooser,
    menu::AppChoice,
    metrics::{size, space},
    questions::Style,
};

use crate::{app::Ui, icons, widgets};

/// The chooser open: the file, its type, the state and the search field.
pub struct Chooser {
    path: PathBuf,
    mime: String,
    state: AppChooser,
    /// What is typed in the search.
    pub search: TextEdit,
}

/// The search field's key.
pub const SEARCH: &str = "chooser/search";

/// Opens the chooser for `path`; `choose_only` only chooses the type's
/// default (Properties' Change…).
pub fn open(s: &mut Ui, path: PathBuf, choose_only: bool) {
    let Some(types) = crate::types::get() else {
        return crate::hub::say(
            "The applications are still being read. Try again in a moment.".to_owned(),
            false,
        );
    };
    let name = path
        .file_name()
        .map(|name| display_name(name.as_encoded_bytes()).into_owned())
        .unwrap_or_default();
    let mime = path
        .file_name()
        .map_or("application/octet-stream", |name| {
            types.mime(name.as_encoded_bytes(), false)
        })
        .to_owned();
    let choice = |app: rustphin_platform::apps::Application| AppChoice {
        icon: types.app_icon(&app.id).map(std::sync::Arc::from),
        id: app.id,
        name: app.name,
    };
    let mut state = AppChooser::new(
        name,
        types.description(&mime).to_string(),
        types.applications(&mime).into_iter().map(choice).collect(),
        types.all_applications().into_iter().map(choice).collect(),
        choose_only,
    );
    if choose_only {
        state = state.choosing_default();
    }
    s.chooser = Some(Chooser {
        path,
        mime,
        state,
        search: TextEdit::default(),
    });
}

/// Open (or Use): the application chosen opens the file, and becomes the
/// type's default when asked.
pub fn accept(s: &mut Ui) {
    let Some(chooser) = s.chooser.as_ref() else {
        return;
    };
    let Some((id, remember)) = chooser.state.accept() else {
        return;
    };
    let (path, mime, opens) = (
        chooser.path.clone(),
        chooser.mime.clone(),
        chooser.state.opens_file(),
    );
    s.chooser = None;
    if remember {
        if let Some(types) = crate::types::get() {
            types.chose_default(&mime, &id);
        }
        crate::launch::launch(
            s,
            crate::launch::Launch::Default {
                mime,
                app: id.clone(),
            },
        );
    }
    if opens {
        crate::launch::launch(
            s,
            crate::launch::Launch::Open {
                path,
                app: Some(id),
            },
        );
    }
}

/// The chooser, over a window `window` points across and high.
pub fn view(s: &Ui, window: [f32; 2]) -> Option<El> {
    let chooser = s.chooser.as_ref()?;
    let t = &s.theme;
    let shown = chooser.state.view();
    let rows = shown.rows.iter().map(|app| {
        let id = app.id.clone();
        let mut line = col().w_full();
        if !app.heading.is_empty() {
            line = line.child(
                el().w_full()
                    .h(size::ROW)
                    .pl(space::MD)
                    .pb(space::XS)
                    .justify_end()
                    .child(
                        text(app.heading.clone())
                            .font(t.small())
                            .color(t.text_muted)
                            .role("heading"),
                    ),
            );
        }
        let glyph = match rustphin_platform::uri::path_from_uri(app.icon.as_bytes())
            .zip(s.icons.as_ref())
        {
            Some((path, icons)) => el().size(size::ICON, size::ICON).pixels(
                icons
                    .picture(Path::new(&path), size::ICON, s.scale.get())
                    .pixels(),
            ),
            None => icon(&icons::APP_WINDOW, size::ICON).color(t.text_muted),
        };
        let mut item = row()
            .key(format!("chooser/app/{id}"))
            .w_full()
            .h(size::SETTING_ROW)
            .pr(space::MD)
            .gap(space::SM)
            .center_y()
            .role("listitem")
            .label(app.name.clone())
            .checked(app.chosen)
            .on_drag(move |s: &mut Ui, drag, _| {
                if drag.phase == rune::Phase::Up && !drag.cancelled() {
                    if let Some(chooser) = s.chooser.as_mut() {
                        chooser.state.choose(&id);
                    }
                    // A double click opens with it at once.
                    if drag.clicks == 2 {
                        accept(s);
                    }
                }
            })
            .child(el().w(size::SELECTION_BAR).h_full().fill(if app.chosen {
                t.accent
            } else {
                rune::Color::TRANSPARENT
            }))
            .child(el().w(space::MD - size::SELECTION_BAR))
            .child(glyph)
            .child(
                text(app.name.clone())
                    .font(t.body())
                    .color(if app.chosen { t.on_selection } else { t.text })
                    .truncate()
                    .grow(1.0),
            );
        item = if app.chosen {
            item.fill(t.selection)
        } else {
            item.hover(t.hover)
        };
        line.child(item)
    });
    let mut list = col()
        .key("chooser/list")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .radius(size::RADIUS)
        .fill(t.content)
        .border(1.0, t.border)
        .role("list")
        .label("Applications")
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .children(rows);
    if shown.rows.is_empty() {
        list = list.child(
            el().px(space::LG).py(space::LG).child(
                text(shown.empty.clone())
                    .font(t.body())
                    .color(t.text_muted)
                    .wrap(),
            ),
        );
    }
    let mut body = col()
        .w_full()
        .h(560f32.min(window[1] - 2.0 * space::LG) - size::DIALOG_TITLE - size::LINE)
        .px(space::LG)
        .gap(space::MD)
        .child(
            row()
                .w_full()
                .h(size::BUTTON)
                .px(space::SM)
                .gap(space::SM)
                .center_y()
                .radius(size::RADIUS)
                .fill(t.content)
                .border(1.0, t.border_strong)
                .child(icon(&icons::SEARCH, size::ICON_SMALL).color(t.text_muted))
                .child(
                    text_input(&chooser.search, t.body())
                        .key(SEARCH)
                        .single_line()
                        .grow(1.0)
                        .color(t.text)
                        .placeholder("Search applications", t.text_muted)
                        .label("Search applications")
                        .on_edit(|s: &mut Ui| match s.chooser.as_mut() {
                            Some(chooser) => &mut chooser.search,
                            None => s.location.spare(),
                        })
                        .on_input_change(|s: &mut Ui, _| {
                            if let Some(chooser) = s.chooser.as_mut() {
                                let typed = chooser.search.text.clone();
                                chooser.state.set_search(&typed);
                            }
                        })
                        .on_input_key(|s: &mut Ui, ev: &KeyEvent, _| match ev.key {
                            Key::Enter => {
                                accept(s);
                                true
                            }
                            Key::Up | Key::Down => {
                                step(s, if ev.key == Key::Up { -1 } else { 1 });
                                true
                            }
                            _ => false,
                        }),
                ),
        )
        .child(list);
    if !shown.choose_only {
        let on = chooser.state.remember;
        body = body.child(
            row()
                .key("chooser/remember")
                .gap(space::SM)
                .center_y()
                .role("checkbox")
                .label(shown.remember_label.clone())
                .checked(on)
                .focusable(true)
                .on_press(|s: &mut Ui| {
                    if let Some(chooser) = s.chooser.as_mut() {
                        chooser.state.remember = !chooser.state.remember;
                    }
                })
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
                    text(shown.remember_label.clone())
                        .font(t.body())
                        .color(t.text)
                        .wrap()
                        .shrink(),
                ),
        );
    }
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
                .child(icon(&icons::APP_WINDOW, size::ICON).color(t.text))
                .child(
                    text(shown.title.clone())
                        .font(t.title())
                        .color(t.text)
                        .truncate_middle()
                        .grow(1.0)
                        .shrink()
                        .role("heading"),
                )
                .child(widgets::icon_button(
                    t,
                    "chooser/cancel-x",
                    &icons::X,
                    "Cancel",
                    "Cancel (Esc)",
                    |s: &mut Ui, _| s.chooser = None,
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
                .radius(size::RADIUS)
                .child(widgets::button(
                    t,
                    "chooser/cancel",
                    "Cancel (Esc)",
                    None,
                    Style::Plain,
                    true,
                    |s: &mut Ui, _| s.chooser = None,
                ))
                .child(widgets::button(
                    t,
                    "chooser/accept",
                    if shown.choose_only {
                        "Use (Enter)"
                    } else {
                        "Open (Enter)"
                    },
                    None,
                    Style::Primary,
                    shown.ready,
                    |s: &mut Ui, _| accept(s),
                )),
        );
    let card = widgets::surface(t, "chooser", content)
        .w(size::DIALOG.min(window[0] - 2.0 * space::LG) + 2.0 * widgets::HALO)
        .role("dialog")
        .label(shown.title)
        .description("Type to search, choose an application, then Open; Escape cancels.")
        .transition(crate::motion::dialog())
        .modal(false, |s: &mut Ui| s.chooser = None)
        .on_key(|s: &mut Ui, ev: &KeyEvent, _: &mut Tx| match ev.key {
            Key::Enter => {
                accept(s);
                true
            }
            _ => false,
        });
    Some(
        col()
            .key("chooser/scrim")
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

/// Up or Down from the search: the application before or after the one
/// chosen.
fn step(s: &mut Ui, delta: isize) {
    let Some(chooser) = s.chooser.as_mut() else {
        return;
    };
    let rows = chooser.state.view().rows;
    let at = rows.iter().position(|row| row.chosen);
    let next = match at {
        Some(at) => (at as isize + delta).clamp(0, rows.len() as isize - 1) as usize,
        None => 0,
    };
    if let Some(row) = rows.get(next) {
        let id = row.id.clone();
        chooser.state.choose(&id);
    }
}

#[cfg(test)]
impl Chooser {
    /// A chooser for `path` of type `mime` over `state`, without the
    /// desktop's applications.
    pub fn over(path: PathBuf, mime: &str, state: AppChooser) -> Self {
        Self {
            path,
            mime: mime.to_owned(),
            state,
            search: TextEdit::default(),
        }
    }
}
