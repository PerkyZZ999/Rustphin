//! The Settings pages with parts of their own, as the Qt window's: the
//! toolbar editor, the places panel's groups, every shortcut, and About.

use crate::widgets::Squircle;
use rune::{El, Key, KeyEvent, TextEdit, Tx, col, el, icon, row, text, text_input};
use rustphin_view::{
    metrics::{size, space},
    questions::Style,
    settings_form,
    toolbar_items::{Item, available},
};

use super::{SettingsUi, key_cap};
use crate::{icons, theme::Theme, widgets};

/// Rustphin's licence, shown on the About page.
const LICENCE: &str = include_str!("../../../../LICENSE");

/// A group of the places panel, as the Places page lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupLine {
    /// Its name.
    pub name: String,
    /// How many places it holds.
    pub count: usize,
    /// A separator between groups, not a group.
    pub separator: bool,
}

/// A change to the groups, carried out by the window that opened Settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupEdit {
    /// Move the group at this place up (-1) or down (1).
    Shift(usize, isize),
    /// Rename it.
    Rename(usize, String),
    /// Delete it; its places stay.
    Delete(usize),
}

fn quiet(t: &Theme, words: String) -> El {
    text(words).font(t.small()).color(t.text_muted).wrap()
}

/// A search field of a page.
fn search(
    t: &Theme,
    key: &'static str,
    editing: &TextEdit,
    hint: &str,
    edit: fn(&mut SettingsUi) -> &mut TextEdit,
) -> El {
    crate::widgets::field_box::<SettingsUi>(row(), key)
        .w_full()
        .h(size::BUTTON)
        .px(space::SM)
        .gap(space::SM)
        .center_y()
        .squircle(size::RADIUS)
        .fill(t.content)
        .border(1.0, t.border_strong)
        .child(icon(&icons::SEARCH, size::ICON_SMALL).color(t.text_muted))
        .child(
            text_input(editing, t.body())
                .key(key)
                .single_line()
                .grow(1.0)
                .color(t.text)
                .placeholder(hint.to_owned(), t.text_muted)
                .label(hint.to_owned())
                .on_edit(edit),
        )
}

/// Toolbar: a preview, what can be added, what is on it and its order,
/// and a button's words.
pub fn toolbar(s: &SettingsUi) -> El {
    let t = &s.theme;
    let on_bar = crate::prefs::with(|store| store.settings().toolbar());
    let offered = available(&on_bar, &s.actions.text);
    let picked = s
        .toolbar_cursor
        .and_then(|at| on_bar.items.get(at).map(|item| (at, item)));
    let preview = on_bar.items.iter().enumerate().map(|(at, (item, words))| {
        let chosen = s.toolbar_cursor == Some(at);
        let out = match item {
            Item::Separator => return crate::widgets::tool_separator(t, size::SETTING_CONTROL),
            Item::Location => row()
                .grow(1.0)
                .min_w(size::SLIDER_VALUE + space::LG)
                .px(space::SM)
                .gap(space::XS)
                .center_y()
                .fill(t.content)
                .border(
                    if chosen { 2.0 } else { 1.0 },
                    if chosen { t.accent } else { t.border },
                )
                .child(icon(&icons::FOLDER, size::ICON_SMALL).color(t.text))
                .child(text("Location").font(t.small_data()).color(t.text_muted)),
            item => {
                let glyph = icons::by_name(&item.icon().lucide_name()).unwrap_or(&icons::FOLDER);
                let mut button = row()
                    .px(space::XS)
                    .gap(space::XS)
                    .center_y()
                    .child(icon(glyph, size::ICON).color(t.text));
                if *words {
                    button = button.child(text(item.name()).font(t.body()).color(t.text));
                }
                if *item == Item::New {
                    button = button
                        .child(icon(&icons::CHEVRON_DOWN, size::ICON_SMALL).color(t.text_disabled));
                }
                if chosen {
                    button.fill(t.selection)
                } else {
                    button.hover(t.hover)
                }
            }
        };
        out.key(format!("settings/toolbar/preview/{at}"))
            .h(size::SETTING_CONTROL)
            .squircle(size::RADIUS)
            .role("button")
            .label(item.name())
            .checked(chosen)
            .on_press(move |s: &mut SettingsUi| s.toolbar_cursor = Some(at))
    });
    let list = |key: &'static str,
                name: &str,
                items: Vec<(String, String, bool)>,
                cursor: Option<usize>,
                pick: fn(&mut SettingsUi, usize),
                choose: fn(&mut SettingsUi, usize)| {
        let rows = items
            .into_iter()
            .enumerate()
            .map(move |(at, (name, glyph, fixed))| {
                let current = cursor == Some(at);
                let ink = if current { t.on_selection } else { t.text };
                let mut line = row()
                    .key(format!("{key}/{at}"))
                    .w_full()
                    .h(size::SETTING_ROW)
                    .px(space::SM)
                    .gap(space::SM)
                    .center_y()
                    .squircle(size::RADIUS)
                    .role("listitem")
                    .label(name.clone())
                    .checked(current)
                    .on_drag(move |s: &mut SettingsUi, drag, _| {
                        // A press picks; a double click moves the item over.
                        if drag.phase == rune::Phase::Up && !drag.cancelled() {
                            if drag.clicks >= 2 {
                                choose(s, at)
                            } else {
                                pick(s, at)
                            }
                        }
                    })
                    .child(
                        icon(icons::by_name(&glyph).unwrap_or(&icons::FOLDER), size::ICON).color(
                            if current {
                                t.on_selection
                            } else {
                                t.text_muted
                            },
                        ),
                    )
                    .child(text(name).font(t.body()).color(ink).truncate().grow(1.0));
                if fixed {
                    line = line.child(text("Always there").font(t.small()).color(if current {
                        t.on_selection
                    } else {
                        t.text_muted
                    }));
                }
                if current {
                    line.fill(t.selection).border(1.0, t.accent)
                } else {
                    line.hover(t.hover)
                }
            });
        let body = col()
            .w_full()
            .px(space::XS)
            .py(space::XS)
            .children(rows.collect::<Vec<_>>());
        col()
            .key(key)
            .w_full()
            .h(size::SETTINGS_LIST)
            .role("list")
            .label(name.to_owned())
            .scroll(rune::ScrollSpec {
                stick_bottom: false,
            })
            .child(body)
    };
    let offered_rows: Vec<(String, String, bool)> = offered
        .iter()
        .map(|item| (item.name(), item.icon().lucide_name(), false))
        .collect();
    let offered_empty = offered_rows.is_empty();
    let bar_rows = on_bar
        .items
        .iter()
        .map(|(item, _)| (item.name(), item.icon().lucide_name(), item.is_fixed()))
        .collect();
    let mut available_box = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .squircle(size::RADIUS)
        .fill(t.panel)
        .border(1.0, t.border)
        .child(el().w_full().px(space::XS).py(space::XS).child(search(
            t,
            "settings/toolbar/search",
            &s.actions,
            "Search actions",
            |s| &mut s.actions,
        )))
        .child(list(
            "settings/toolbar/available",
            "Available actions",
            offered_rows,
            s.available_cursor,
            |s, at| s.available_cursor = Some(at),
            |s, at| {
                s.available_cursor = Some(at);
                s.add_item();
            },
        ));
    if offered_empty {
        available_box = available_box.child(el().px(space::LG).pb(space::LG).child(quiet(
            t,
            "Nothing matches; everything else is on the toolbar.".to_owned(),
        )));
    }
    let movable = picked.is_some_and(|(_, (item, _))| !item.is_fixed());
    let count = on_bar.items.len();
    let move_button = |key: &str,
                       glyph: &'static rune::Icon,
                       words: &str,
                       enabled: bool,
                       act: fn(&mut SettingsUi)| {
        let button = el()
            .key(format!("settings/toolbar/{key}"))
            .size(size::BUTTON, size::BUTTON)
            .center()
            .squircle(size::RADIUS)
            .border(1.0, if enabled { t.border_strong } else { t.border })
            .role("button")
            .label(words.to_owned())
            .help(words.to_owned())
            .disabled(!enabled)
            .child(icon(glyph, size::ICON).color(if enabled { t.text } else { t.text_disabled }));
        if enabled {
            button
                .focusable(true)
                .hover(t.hover)
                .on_press(move |s: &mut SettingsUi| act(s))
        } else {
            button
        }
    };
    let cursor = s.toolbar_cursor;
    let buttons = col()
        .gap(space::XS)
        .center_y()
        .child(move_button(
            "add",
            &icons::ARROW_RIGHT,
            "Add to the toolbar",
            s.available_cursor.is_some(),
            SettingsUi::add_item,
        ))
        .child(move_button(
            "remove",
            &icons::ARROW_LEFT,
            "Take off the toolbar",
            movable,
            |s| {
                if let Some(at) = s.toolbar_cursor.take() {
                    crate::settings::change_toolbar(
                        |bar| {
                            bar.remove(at);
                        },
                        s.service.as_ref(),
                    );
                }
            },
        ))
        .child(el().w(space::LG).h(size::HAIRLINE).fill(t.border))
        .child(move_button(
            "left",
            &icons::ARROW_UP,
            "Move left on the toolbar",
            cursor.is_some_and(|at| at > 0),
            |s| s.shift_item(-1),
        ))
        .child(move_button(
            "right",
            &icons::ARROW_DOWN,
            "Move right on the toolbar",
            cursor.is_some_and(|at| at + 1 < count),
            |s| s.shift_item(1),
        ));
    let lists = col()
        .w_full()
        .gap(space::SM)
        .child(
            row()
                .w_full()
                .gap(space::MD)
                .child(text("Available").font(t.strong()).color(t.text).grow(1.0))
                .child(el().w(size::BUTTON))
                .child(
                    text("On the toolbar")
                        .font(t.strong())
                        .color(t.text)
                        .grow(1.0),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(space::MD)
                .child(available_box)
                .child(buttons)
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .squircle(size::RADIUS)
                        .fill(t.panel)
                        .border(1.0, t.border)
                        .child(list(
                            "settings/toolbar/on-bar",
                            "On the toolbar",
                            bar_rows,
                            s.toolbar_cursor,
                            |s, at| s.toolbar_cursor = Some(at),
                            |s, at| {
                                let fixed = crate::prefs::with(|store| store.settings().toolbar())
                                    .items
                                    .get(at)
                                    .is_some_and(|(item, _)| item.is_fixed());
                                if !fixed {
                                    s.toolbar_cursor = None;
                                    crate::settings::change_toolbar(
                                        |bar| {
                                            bar.remove(at);
                                        },
                                        s.service.as_ref(),
                                    );
                                }
                            },
                        )),
                ),
        );
    let (title, hint, can_words, words_on) = match picked {
        Some((_, (item, words))) => (
            format!("Show the words of {}", item.name()),
            if item.can_show_words() {
                "A wider button, easier to tell apart."
            } else {
                "This item has no words to show."
            },
            item.can_show_words(),
            *words,
        ),
        None => (
            "Show a button's words".to_owned(),
            "Pick a button on the toolbar first.",
            false,
            false,
        ),
    };
    let words_line = row()
        .w_full()
        .px(space::LG)
        .py(space::MD)
        .gap(space::LG)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(2.0)
                .child(
                    text(title.clone())
                        .font(t.body())
                        .color(if can_words { t.text } else { t.text_muted })
                        .wrap(),
                )
                .child(quiet(t, hint.to_owned())),
        )
        .child(super::switch_with(
            t,
            "settings/toolbar/words",
            &title,
            hint,
            words_on,
            can_words,
            |s: &mut SettingsUi, on| {
                if let Some(at) = s.toolbar_cursor {
                    crate::settings::change_toolbar(
                        |bar| bar.set_words(at, on),
                        s.service.as_ref(),
                    );
                }
            },
        ));
    col()
        .w_full()
        .gap(space::LG + space::SM)
        .child(widgets::section(
            t,
            "Preview",
            "The toolbar as it will look. Pick a button to find it in the list.",
            true,
            vec![
                row()
                    .w_full()
                    .h(size::TOOLBAR)
                    .px(space::SM)
                    .center_y()
                    .children(preview),
            ],
        ))
        .child(lists)
        .child(widgets::section(t, "Buttons", "", true, vec![words_line]))
}

impl SettingsUi {
    /// Add to the toolbar: the action picked goes after the button picked.
    pub fn add_item(&mut self) {
        let Some(at) = self.available_cursor.take() else {
            return;
        };
        let bar = crate::prefs::with(|store| store.settings().toolbar());
        let Some(item) = available(&bar, &self.actions.text).into_iter().nth(at) else {
            return;
        };
        let mut placed = None;
        let after = self.toolbar_cursor;
        crate::settings::change_toolbar(|bar| placed = bar.add(item, after), self.service.as_ref());
        self.toolbar_cursor = placed;
    }

    /// Moves the button picked `delta` places along the toolbar.
    pub fn shift_item(&mut self, delta: isize) {
        let Some(at) = self.toolbar_cursor else {
            return;
        };
        let mut to = at;
        crate::settings::change_toolbar(|bar| to = bar.shift(at, delta), self.service.as_ref());
        self.toolbar_cursor = Some(to);
    }

    fn edit_group(&mut self, edit: GroupEdit) {
        if let Some(send) = &self.edit_groups {
            send(edit);
        }
    }
}

/// Places: the panel's groups, moved, renamed or deleted.
pub fn groups(s: &SettingsUi) -> El {
    let t = &s.theme;
    let count = s.groups.len();
    let lines: Vec<El> = s
        .groups
        .iter()
        .enumerate()
        .map(|(at, group)| {
            let name = if group.separator {
                "Separator".to_owned()
            } else {
                group.name.clone()
            };
            let mut line = row()
                .w_full()
                .h(size::SETTING_LINE - size::HAIRLINE)
                .px(space::SM)
                .gap(space::XS)
                .center_y();
            if group.separator {
                line = line
                    .child(
                        el().pl(space::SM)
                            .child(icon(&icons::SEPARATOR_HORIZONTAL, size::ICON).color(t.text)),
                    )
                    .child(
                        text("Separator")
                            .font(t.body())
                            .color(t.text_muted)
                            .grow(1.0),
                    );
            } else {
                let editing = s
                    .group_names
                    .get(&at)
                    .cloned()
                    .unwrap_or_else(|| TextEdit::new(&group.name));
                let first = group.name.clone();
                line = line
                    .child(
                        crate::widgets::field_box::<SettingsUi>(
                            row(),
                            format!("settings/group/{at}/name"),
                        )
                        .grow(1.0)
                        .shrink()
                        .h(size::SETTING_CONTROL)
                        .px(space::SM)
                        .center_y()
                        .squircle(size::RADIUS)
                        .border(1.0, t.border)
                        .child(
                            text_input(&editing, t.body())
                                .key(format!("settings/group/{at}/name"))
                                .single_line()
                                .grow(1.0)
                                .color(t.text)
                                .placeholder("Group name", t.text_muted)
                                .label("Group name")
                                .on_edit(move |s: &mut SettingsUi| {
                                    s.group_names
                                        .entry(at)
                                        .or_insert_with(|| TextEdit::new(&first))
                                })
                                .on_input_key(move |s: &mut SettingsUi, ev: &KeyEvent, _| {
                                    let enter = ev.key == Key::Enter;
                                    if enter && let Some(typed) = s.group_names.remove(&at) {
                                        s.edit_group(GroupEdit::Rename(at, typed.text.clone()));
                                    }
                                    enter
                                }),
                        ),
                    )
                    .child(el().w(size::SLIDER_VALUE).child(quiet(
                        t,
                        if group.count == 1 {
                            "1 place".to_owned()
                        } else {
                            format!("{} places", group.count)
                        },
                    )));
            }
            let arrow = |key: &str, glyph, words: String, enabled: bool, edit: GroupEdit| {
                let button = widgets::icon_button(
                    t,
                    format!("settings/group/{at}/{key}"),
                    glyph,
                    &words,
                    &words,
                    move |s: &mut SettingsUi, _| s.edit_group(edit.clone()),
                );
                if enabled {
                    button
                } else {
                    button.disabled(true).dim(0.5)
                }
            };
            line = line
                .child(arrow(
                    "up",
                    &icons::ARROW_UP,
                    format!("Move {name} up"),
                    at > 0,
                    GroupEdit::Shift(at, -1),
                ))
                .child(arrow(
                    "down",
                    &icons::ARROW_DOWN,
                    format!("Move {name} down"),
                    at + 1 < count,
                    GroupEdit::Shift(at, 1),
                ))
                .child(arrow(
                    "delete",
                    &icons::TRASH,
                    if group.separator {
                        "Delete separator".to_owned()
                    } else {
                        format!("Delete {name}; its places stay")
                    },
                    true,
                    GroupEdit::Delete(at),
                ));
            let mut out = col().w_full();
            if at > 0 {
                out = out.child(widgets::divider(t));
            }
            out.child(line)
        })
        .collect();
    let lines = if lines.is_empty() {
        vec![el().px(space::LG).py(space::LG).child(quiet(
            t,
            "No groups yet. Make one with New group in the places panel.".to_owned(),
        ))]
    } else {
        lines
    };
    widgets::section(
        t,
        "Groups",
        if count == 0 {
            ""
        } else {
            "Deleting a group keeps its places."
        },
        true,
        lines,
    )
}

/// Shortcuts: every key, by category, searchable.
pub fn shortcuts(s: &SettingsUi) -> El {
    let t = &s.theme;
    let found = settings_form::shortcut_groups(&s.keys.text);
    let mut page = col().w_full().gap(space::LG + space::SM).child(search(
        t,
        "settings/keys/search",
        &s.keys,
        "Search by action or key, such as Ctrl+L",
        |s| &mut s.keys,
    ));
    if found.is_empty() {
        page = page.child(quiet(
            t,
            format!(
                "No shortcut matches \u{201c}{}\u{201d}. Try another word.",
                s.keys.text.trim()
            ),
        ));
    }
    for (category, list) in found {
        let lines = list
            .into_iter()
            .enumerate()
            .map(|(at, shortcut)| {
                let mut out = col().w_full();
                if at > 0 {
                    out = out.child(widgets::divider(t));
                }
                let command = shortcut.command;
                out = out.child(shortcut_line(s, shortcut));
                match &s.refused {
                    Some((refused, why)) if refused.id == command.id => out.child(
                        row()
                            .w_full()
                            .px(space::LG)
                            .pb(space::SM)
                            .gap(space::SM)
                            .role("alert")
                            .label(why.clone())
                            .child(icon(&icons::TRIANGLE_ALERT, size::ICON).color(t.danger))
                            .child(
                                text(why.clone())
                                    .font(t.small())
                                    .color(t.text)
                                    .wrap()
                                    .grow(1.0)
                                    .shrink(),
                            ),
                    ),
                    _ => out,
                }
            })
            .collect();
        page = page.child(widgets::section(t, &category, "", true, lines));
    }
    page
}

/// One command: its name, its keys and how to change them.
fn shortcut_line(s: &SettingsUi, shortcut: settings_form::Shortcut) -> El {
    let t = &s.theme;
    let settings_form::Shortcut {
        command,
        name,
        keys,
    } = shortcut;
    let said = if keys.is_empty() {
        "no key".to_owned()
    } else {
        keys.join(" or ")
    };
    let mut line = row()
        .w_full()
        .min_h(size::LINE - space::XS - size::HAIRLINE)
        .px(space::LG)
        .gap(space::XS)
        .center_y()
        .role("group")
        .label(format!("{name}: {said}"))
        .child(text(name.clone()).font(t.body()).color(t.text).grow(1.0));
    if s.capturing.is_some_and(|waiting| waiting.id == command.id) {
        let words = "Press the new key. Backspace: no key. Escape: cancel";
        return line.child(
            row()
                .key(super::CAPTURE)
                .h(size::FILTER_FIELD)
                .px(space::SM)
                .center_y()
                .squircle(size::RADIUS)
                .fill(t.content)
                .border(size::HAIRLINE, t.border_strong)
                .role("textbox")
                .label(format!("New key for {name}. {words}"))
                .focusable(true)
                .on_key(|s: &mut SettingsUi, ev, tx: &mut rune::Tx| s.captured(ev, tx))
                .child(text(words).font(t.small()).color(t.text)),
        );
    }
    if keys.is_empty() {
        line = line.child(text("No key").font(t.small()).color(t.text_muted));
    }
    for (part, key) in keys.iter().enumerate() {
        if part > 0 {
            line = line.child(text("or").font(t.small()).color(t.text_muted));
        }
        line = line.child(key_cap(t, key));
    }
    if command.is_custom() {
        let words = format!("Put back the first keys of {name}");
        line = line.child(widgets::icon_button(
            t,
            format!("settings/keys/{}/restore", command.id),
            &icons::ROTATE_CCW,
            &words,
            &words,
            move |s: &mut SettingsUi, _| s.restore_shortcut(command),
        ));
    }
    let words = format!("Change the key of {name}");
    line.child(widgets::icon_button(
        t,
        super::change_key(command),
        &icons::PENCIL,
        &words,
        &words,
        move |s: &mut SettingsUi, tx| s.capture(command, tx),
    ))
}

/// About: Rustphin, its licence and credits, privacy, the settings file.
pub fn about(s: &SettingsUi) -> El {
    let t = &s.theme;
    if s.licence {
        return col()
            .w_full()
            .gap(space::LG)
            .child(widgets::button(
                t,
                "settings/about/back",
                "Back",
                Some(&icons::ARROW_LEFT),
                Style::Plain,
                true,
                |s: &mut SettingsUi, _| s.licence = false,
            ))
            .child(text(LICENCE).font(t.small()).color(t.text).wrap());
    }
    let version = env!("CARGO_PKG_VERSION");
    let credits = [
        ("Licence", "GPL-3.0-or-later"),
        ("Behaviour", "Follows Dolphin and KDE"),
        ("Built with", "RUNE"),
        ("Icons", "Lucide (ISC)"),
        (
            "Fonts",
            "Inter, Space Grotesk and JetBrains Mono (SIL Open Font License)",
        ),
    ];
    let credit_lines = credits
        .iter()
        .enumerate()
        .map(|(at, (label, value))| {
            let line = row()
                .w_full()
                .px(space::LG)
                .py(space::SM + size::HAIRLINE * 2.0)
                .gap(space::LG)
                .child(
                    el().w(size::FACT_LABEL)
                        .child(text(*label).font(t.body()).color(t.text_muted)),
                )
                .child(
                    text(*value)
                        .font(t.body())
                        .color(t.text)
                        .wrap()
                        .grow(1.0)
                        .shrink(),
                );
            if at > 0 {
                col().w_full().child(widgets::divider(t)).child(line)
            } else {
                line
            }
        })
        .collect();
    let settings_file = crate::prefs::with(|store| store.saving());
    col()
        .w_full()
        .gap(space::LG + space::SM)
        .child(
            row()
                .w_full()
                .gap(space::LG)
                .center_y()
                .child(match &s.icons {
                    Some(icons) => el()
                        .key("settings/about/logo")
                        .role("img")
                        .label("Rustphin's logo")
                        .size(size::ABOUT_LOGO, size::ABOUT_LOGO)
                        .pixels(icons.mark(size::ABOUT_LOGO, s.scale.get()).pixels()),
                    None => icon(&icons::FOLDER_OPEN, size::ABOUT_LOGO).color(t.accent),
                })
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .gap(space::XS)
                        .child(
                            row()
                                .gap(space::SM)
                                .center_y()
                                .child(text("Rustphin").font(t.heading()).color(t.text))
                                .child(
                                    key_cap(t, version)
                                        .role("group")
                                        .label(format!("Version {version}")),
                                ),
                        )
                        .child(quiet(
                            t,
                            "A file manager for KDE Plasma, written in Rust.".to_owned(),
                        )),
                )
                .child(widgets::button(
                    t,
                    "settings/about/licence",
                    "Show the licence",
                    Some(&icons::FILE_TEXT),
                    Style::Plain,
                    true,
                    |s: &mut SettingsUi, _| s.licence = true,
                )),
        )
        .child(
            row()
                .w_full()
                .px(space::LG)
                .py(space::MD)
                .gap(space::MD)
                .squircle(size::RADIUS_LG)
                .fill(t.panel)
                .border(1.0, t.border)
                .child(icon(&icons::SHIELD, size::ICON).color(t.success))
                .child(
                    col()
                        .grow(1.0)
                        .gap(2.0)
                        .child(text("No telemetry").font(t.strong()).color(t.text))
                        .child(quiet(t, "Rustphin never uses the network.".to_owned())),
                ),
        )
        .child(widgets::section(t, "Credits", "", true, credit_lines))
        .child(widgets::section(
            t,
            "Settings file",
            "",
            true,
            vec![
                row()
                    .w_full()
                    .px(space::LG)
                    .py(space::MD)
                    .gap(space::LG)
                    .center_y()
                    .child(
                        // Around the words: a text's own label is never
                        // heard (W-186).
                        col()
                            .grow(1.0)
                            .shrink()
                            .role("group")
                            .label(format!("Settings file: {settings_file}"))
                            .child(
                                text(settings_file.clone())
                                    .font(t.data())
                                    .color(t.text)
                                    .truncate_middle(),
                            ),
                    )
                    .child(widgets::button(
                        t,
                        "settings/about/folder",
                        "Open the settings folder",
                        Some(&icons::FOLDER_OPEN),
                        Style::Plain,
                        true,
                        |_: &mut SettingsUi, _: &mut Tx| open_settings_folder(),
                    )),
            ],
        ))
}

/// Opens the folder of the settings file in the desktop's file manager.
fn open_settings_folder() {
    let folder = crate::prefs::with(|store| {
        store
            .path()
            .and_then(|path| path.parent().map(ToOwned::to_owned))
    });
    if let Some(folder) = folder {
        std::thread::spawn(move || {
            let _ = std::fs::create_dir_all(&folder);
            if let Err(error) = rustphin_platform::apps::open_with_default(&folder) {
                eprintln!("rustphin: the settings folder was not opened: {error}");
            }
        });
    }
}

/// Settings › Context menu: a switch for every service menu's action
/// (S15, mockup 41c).
pub fn service_menus(s: &SettingsUi) -> El {
    let t = &s.theme;
    let found = crate::services::get();
    let hidden = crate::prefs::with(|store| store.settings().hidden_services().to_vec());
    let own = rustphin_platform::xdg::data_home();
    let listed = found.as_ref().map_or_else(Vec::new, |found| {
        rustphin_view::service_menus::switches(found.menus.menus(), &hidden, own.as_deref())
    });
    let mut lines: Vec<El> = Vec::new();
    for (at, switch) in listed.into_iter().enumerate() {
        if at > 0 {
            lines.push(widgets::divider(t));
        }
        let image = found
            .as_ref()
            .and_then(|found| found.icon(&switch.id))
            .zip(s.icons.as_ref())
            .map(|(path, loaded)| {
                el().size(size::ICON, size::ICON)
                    .pixels(loaded.picture(&path, size::ICON, s.scale.get()).pixels())
            });
        let id = switch.id.clone();
        lines.push(
            row()
                .key(format!("settings/service/{}", switch.id))
                .w_full()
                .min_h(size::SETTING_LINE - size::HAIRLINE)
                .px(space::LG)
                .py(space::SM)
                .gap(space::MD)
                .center_y()
                .child(
                    image.unwrap_or_else(|| {
                        icon(&icons::APP_WINDOW, size::ICON).color(t.text_muted)
                    }),
                )
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .child(
                            text(switch.name.clone())
                                .font(t.body())
                                .color(t.text)
                                .wrap(),
                        )
                        .child(
                            text(switch.detail.clone())
                                .font(t.small())
                                .color(t.text_muted)
                                .wrap(),
                        ),
                )
                .child(super::switch_with(
                    t,
                    &format!("settings/service-switch/{}", switch.id),
                    &switch.name,
                    &switch.detail,
                    switch.on,
                    true,
                    move |s: &mut SettingsUi, on| {
                        crate::settings::show_service(&id, on, s.service.as_ref());
                    },
                )),
        );
    }
    if lines.is_empty() {
        let words = if found.is_some() {
            "No service menus are installed. Applications add them; your own go in \
             ~/.local/share/kio/servicemenus and must be executable."
        } else {
            "Reading the service menus\u{2026}"
        };
        lines.push(
            el().w_full()
                .px(space::LG)
                .py(space::MD)
                .child(text(words).font(t.small()).color(t.text_muted).wrap()),
        );
    }
    col()
        .w_full()
        .gap(space::SM)
        .child(widgets::section(
            t,
            "Service menus",
            "Actions other applications add to the context menu. Turn off the ones you do not use.",
            true,
            lines,
        ))
        .child(
            text("A file of your own must be executable to be offered.")
                .font(t.small())
                .color(t.text_muted)
                .wrap(),
        )
}
