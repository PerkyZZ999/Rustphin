//! The toolbar on RUNE (W-096, W-173e): the items Settings arranges
//! (`rustphin_view::toolbar_items`), and the location bar — the folder's
//! crumbs, each opening its folder, or a field for a typed location (Ctrl+L,
//! W-076s), read as `rustphin_view::pane::interpret_typed` reads it.

mod completion;

use crate::widgets::Squircle;
use rune::{AutoComplete, Color, El, TextEdit, Tx, el, icon, row, text, text_input};
use rustphin_view::{
    commands::{Action, PaneCommand, WindowCommand},
    metrics::{size, space},
    pane::{Typed, crumb_trail, crumbs_for_width, interpret_typed, not_an_address},
    toolbar_items::Item,
};

use crate::{app::Ui, commands::run, icons, theme::Theme};

/// The location field's key, to focus it.
pub const FIELD: &str = "toolbar/location-field";
pub const LOCATION: &str = "toolbar/location";
pub use completion::suggestions;

/// The location bar's state: crumbs, or a field being typed in.
#[derive(Default)]
pub struct Location {
    /// The field's text while it is shown; `None` shows the crumbs.
    pub editing: Option<TextEdit>,
    /// The pane and the folder the field was opened on.
    of: Option<(String, Option<std::path::PathBuf>)>,
    completion: completion::Completion,
    /// What the field edits in the frame it closes in (RUNE asks for the
    /// edit after the field has gone).
    spare: TextEdit,
}

impl Location {
    /// What a field edits in the frame it closes in: RUNE asks a field
    /// that has just gone for its text once more.
    pub fn spare(&mut self) -> &mut TextEdit {
        &mut self.spare
    }

    /// The current edit has matching folders to show.
    pub fn suggesting(&self) -> bool {
        !self.completion.rows.is_empty()
    }

    fn close(&mut self) {
        self.editing = None;
        self.completion.clear();
    }
}

/// Shows the location as a field with all of it selected, so typing replaces
/// it; Ctrl+L again with everything selected goes back to the crumbs, as
/// Dolphin's replaceLocation does (W-076s).
pub fn edit_location(s: &mut Ui) {
    if let Some(edit) = &s.location.editing
        && edit.selected() == edit.text
    {
        s.location.close();
        return;
    }
    s.location.completion.clear();
    let text = s
        .pane()
        .location()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut edit = TextEdit::new(text);
    let end = edit.text.len();
    edit.set_selection(0, end);
    edit.focused = true;
    s.location.of = Some(edited(s));
    s.location.editing = Some(edit);
}

/// What a field opened now would be of.
fn edited(s: &Ui) -> (String, Option<std::path::PathBuf>) {
    (s.pane().list_key().to_owned(), s.pane().location())
}

fn editing_here(s: &Ui) -> bool {
    s.location.of.as_ref().is_some_and(|(pane, folder)| {
        pane == s.pane().list_key() && folder.as_deref() == s.pane().location_path()
    })
}

/// The crumbs come back once the field is left: the keyboard went elsewhere
/// in the window, or another tab, pane or folder is shown (W-207). True when
/// they just did.
pub fn follow_editing(s: &mut Ui, tx: &mut Tx) -> bool {
    let Some(focused) = s.location.editing.as_ref().map(|edit| edit.focused) else {
        return false;
    };
    if focused && editing_here(s) {
        return false;
    }
    s.location.close();
    if focused {
        // Else the next button takes the keyboard (W-202).
        tx.blur();
    }
    true
}

/// Opens what the field holds, or says why it cannot.
fn submit(s: &mut Ui) {
    let Some(edit) = s.location.editing.take() else {
        return;
    };
    s.location.completion.clear();
    let base = s.pane().location().unwrap_or_default();
    let home = rustphin_platform::xdg::home();
    match interpret_typed(&edit.text, &base, home.as_deref()) {
        Typed::Nothing => {}
        Typed::Folder(path) => s.pane_mut().open(path),
        Typed::Trash => crate::pane_ops::open_trash(s),
        Typed::Remote(address) => crate::launch::launch(
            s,
            crate::launch::Launch::Remote {
                address,
                new_tab: false,
            },
        ),
        Typed::NotAnAddress => {
            s.say(not_an_address(&edit.text), true);
            s.location.editing = Some(edit);
        }
    }
}

/// The toolbar across the window: the saved items that fit `width`
/// (`Toolbar::fit`), with their words where chosen and room allows.
pub fn view(s: &Ui, width: f32) -> El {
    let t = &s.theme;
    let toolbar = crate::prefs::with(|store| store.settings().toolbar());
    let drawer = width < size::PLACES_DOCK_MIN;
    let font = t.body();
    let measure = |label: &str| rune::text::measure(label, &[], font, None).0;
    let fitted = toolbar.fit(width, drawer, &measure);
    let bar = row()
        .key("toolbar")
        .w_full()
        .h(size::TOOLBAR)
        .px(space::SM)
        .gap(space::XS)
        .center_y()
        .fill(t.chrome)
        .role("toolbar")
        .label("Toolbar");
    let mut parts: Vec<El> = Vec::new();
    // A narrow window keeps its places in a drawer, behind this button.
    if drawer {
        parts.push(
            el().key("toolbar/places-drawer")
                .size(size::TOOL_BUTTON, size::TOOL_BUTTON)
                .center()
                .squircle(size::RADIUS)
                .role("button")
                .label("Places")
                .help("Places (F9)")
                .focusable(true)
                .hover(t.hover)
                .fill(if s.places_drawer.is_some() {
                    t.selection
                } else {
                    Color::TRANSPARENT
                })
                .on_press(|s: &mut Ui| s.toggle_drawer())
                .child(icon(&icons::PANEL_LEFT, size::ICON).color(t.text_muted)),
        );
    }
    for (index, (item, _)) in toolbar.items.iter().enumerate() {
        if !fitted.shown[index] {
            continue;
        }
        let part = match item {
            Item::Separator => Some(crate::widgets::tool_separator(t, size::TOOL_BUTTON)),
            Item::Location => Some(location(s, width)),
            Item::Admin => Some(admin_button(s)),
            other => button(s, other, fitted.words[index]),
        };
        parts.extend(part);
    }
    bar.children(parts)
}

/// Whether `item` is a choice that is on now: split view, hidden files
/// shown, or the filter bar open.
fn toggled(s: &Ui, item: &Item) -> Option<bool> {
    match item {
        Item::Split => Some(s.tabs.workspace().active().is_split()),
        Item::Hidden => Some(s.pane().shows_hidden()),
        Item::Filter => Some(s.pane().filter_open()),
        _ => None,
    }
}

/// A tool button for `item`, when this build carries it out.
fn button(s: &Ui, item: &Item, words: bool) -> Option<El> {
    let t = &s.theme;
    let look = Look {
        words,
        on: toggled(s, item),
        turn: 0.0,
    };
    // A button the user added for any command of the table.
    if let Item::Command(id) = item {
        let action = rustphin_view::commands::parse(id)?;
        return Some(tool(t, item, look, move |s: &mut Ui, tx: &mut Tx| {
            run(s, action, tx);
        }));
    }
    let act: fn(&mut Ui, &mut Tx) = match item {
        Item::Back => |s, _| {
            s.pane_mut().back();
        },
        Item::Forward => |s, _| {
            s.pane_mut().forward();
        },
        Item::Up => |s, _| {
            s.pane_mut().up();
        },
        Item::Reload => |s, _| {
            s.pane_mut().reload();
        },
        Item::Hidden => |s, _| s.pane_mut().toggle_hidden(),
        Item::View => |s, _| s.pane_mut().next_mode(),
        Item::Split => |s, _| s.tabs.toggle_split(),
        // The filter bar, open or closed.
        Item::Filter => |s, tx| {
            if s.pane().filter_open() {
                s.pane_mut().close_filter();
            } else {
                s.pane_mut().show_filter(tx);
            }
        },
        Item::Terminal => |s, tx| {
            run(s, Action::Pane(PaneCommand::OpenTerminal), tx);
        },
        Item::Settings => |s, tx| {
            run(s, Action::Window(WindowCommand::OpenSettings), tx);
        },
        Item::Admin => return None,
        // The New menu, under its button.
        Item::New => |s, _| {
            if let Some([x, y, _, h]) = s.new_anchor.get() {
                crate::menu::open_new(s, x, y + h);
            }
        },
        Item::Palette => |s, _| crate::palette::open(s),
        Item::Location | Item::Separator | Item::Command(_) => return None,
    };
    // Reload's icon turns once round for each reload (W-168).
    let turn = if *item == Item::Reload {
        (s.pane().reload_turns % 1024) as f32 * std::f32::consts::TAU
    } else {
        0.0
    };
    Some(tool(t, item, Look { turn, ..look }, act))
}

/// Act as administrator, or stop: red while the window acts as one;
/// unavailable while asking or without KDE's kio-admin.
fn admin_button(s: &Ui) -> El {
    let t = &s.theme;
    let (admin, pending) = (s.admin(), crate::admin::pending());
    let installed = crate::admin::installed();
    let label = if admin {
        "Stop acting as administrator"
    } else if pending {
        "Waiting for the password\u{2026}"
    } else if installed {
        "Act as administrator"
    } else {
        "Act as administrator (needs KDE's kio-admin package)"
    };
    let enabled = admin || (installed && !pending);
    let glyph = if admin {
        &icons::SHIELD_ALERT
    } else {
        &icons::SHIELD
    };
    let ink = if admin {
        t.danger
    } else if enabled {
        t.text_muted
    } else {
        t.text_disabled
    };
    let button = el()
        .key("toolbar/admin")
        .size(size::TOOL_BUTTON, size::TOOL_BUTTON)
        .center()
        .squircle(size::RADIUS)
        .role("button")
        .label(label)
        .help(label)
        .disabled(!enabled)
        .child(icon(glyph, size::ICON).color(ink));
    if enabled {
        button
            .focusable(true)
            .hover(t.hover)
            .on_press(|s: &mut Ui| crate::admin::toggle(s))
    } else {
        button
    }
}

/// Acting as administrator: said across the window, with the way back.
pub fn admin_bar(s: &Ui) -> Option<El> {
    if !s.admin() {
        return None;
    }
    let t = &s.theme;
    let words =
        "Acting as administrator. Changes you make here can affect the whole system; be careful.";
    Some(
        row()
            .key("admin-bar")
            .w_full()
            .h(size::ADMIN_BAR)
            .pl(space::MD)
            .pr(space::SM)
            .gap(space::MD)
            .center_y()
            .fill(t.danger_surface)
            .border(1.0, t.danger_border)
            .role("alert")
            .label(words)
            .child(icon(&icons::SHIELD_ALERT, size::ICON).color(t.danger))
            .child(
                text(words)
                    .font(t.body())
                    .color(t.danger)
                    .truncate()
                    .grow(1.0)
                    .shrink(),
            )
            .child(crate::widgets::button(
                t,
                "admin-bar/stop",
                "Stop acting as administrator",
                Some(&icons::SHIELD_OFF),
                rustphin_view::questions::Style::Plain,
                true,
                |s: &mut Ui, _| crate::admin::toggle(s),
            )),
    )
}

/// How a tool button is drawn.
#[derive(Clone, Copy)]
struct Look {
    /// Its words beside its icon.
    words: bool,
    /// For a choice: whether it is on.
    on: Option<bool>,
    /// How far its icon has turned.
    turn: f32,
}

/// A tool button for `item` that runs `act`: its icon, its words when
/// chosen, New's chevron, and a choice's fill and marker while it is on.
fn tool(t: &Theme, item: &Item, look: Look, act: impl Fn(&mut Ui, &mut Tx) + 'static) -> El {
    let glyph = icons::by_name(&item.icon().lucide_name()).unwrap_or(&icons::FOLDER);
    let label = item.name();
    let tip = match item.keys() {
        Some(keys) => format!("{label} ({keys})"),
        None => label.clone(),
    };
    let menu = *item == Item::New;
    let on = look.on == Some(true);
    let ink = if on { t.text } else { t.text_muted };
    let mut button = row()
        .key(format!("toolbar/{}", item.id()))
        .h(size::TOOL_BUTTON)
        .center()
        .gap(space::XS)
        .squircle(size::RADIUS)
        .role("button")
        .label(label.clone())
        .help(tip)
        .focusable(true)
        .hover(if on { t.selection_hover } else { t.hover })
        .on_press(move |s: &mut Ui, tx: &mut Tx| act(s, tx))
        .child(
            el().rotate(look.turn)
                .motion(crate::motion::reflow())
                .child(icon(glyph, size::ICON).color(ink)),
        );
    button = match (look.words, menu) {
        (true, _) => button.px(space::SM).child(
            text(label)
                .font(t.body())
                .color(if on { t.text } else { t.text_muted })
                .pl(space::XS),
        ),
        (false, true) => button.w(size::TOOL_MENU_BUTTON),
        (false, false) => button.w(size::TOOL_BUTTON),
    };
    if menu {
        button = button.child(icon(&icons::CHEVRON_DOWN, size::ICON_SMALL).color(t.text_disabled));
    }
    if let Some(state) = look.on {
        button = button.checked(state);
    }
    if on {
        button = button.fill(t.selection).child(
            el().pin(Some(space::SM), None, Some(space::SM), Some(0.0))
                .h(size::SELECTION_BAR)
                .fill(t.accent),
        );
    }
    button
}

/// The box of a folder in the location bar, outlined (`on`) while files are
/// dragged over it (I-09).
fn crumb_el(t: &Theme, key: String, on: bool) -> El {
    el().key(key)
        // Crumbs that stay slide to their places; new ones come
        // in at the end (W-174c), dropped ones are gone at once.
        .transition(crate::motion::replaced())
        .px(space::XS)
        .h(size::TOOL_BUTTON - 2.0 * space::XS)
        .center()
        .squircle(size::RADIUS)
        .min_w(size::TARGET_MIN)
        .hover(t.hover)
        .border(
            1.0,
            if on {
                t.border_accent
            } else {
                Color::TRANSPARENT
            },
        )
}

/// The folders of the active pane's location, from the top: each one's path
/// and name. None while the pane has no folder.
fn trail(s: &Ui) -> Vec<(std::path::PathBuf, String)> {
    let Some(folder) = s.pane().location() else {
        return Vec::new();
    };
    // Inside a remote folder the trail starts at its address (W-080).
    let remote = crate::remote::root_of(&folder);
    crumb_trail(
        &folder,
        remote
            .as_ref()
            .map(|(root, address)| (root.as_path(), address.as_str())),
    )
}

/// The folder numbered `at` in the location bar, as a place for a drop: not
/// while the pane shows a trash.
pub fn crumb_folder(s: &Ui, at: usize) -> Option<std::path::PathBuf> {
    if s.pane().trash_dir().is_some() {
        return None;
    }
    trail(s).into_iter().nth(at).map(|(path, _)| path)
}

/// The location bar: the crumbs, or the field.
fn location(s: &Ui, width: f32) -> El {
    let t = &s.theme;
    let shell = row()
        .key(LOCATION)
        .grow(1.0)
        .shrink()
        .min_w(size::TOOLBAR_LOCATION_MIN)
        .h(size::TOOL_BUTTON)
        .px(space::SM)
        .center_y()
        .squircle(size::RADIUS)
        .fill(t.content);
    if let Some(edit) = &s.location.editing {
        let mut field = text_input(edit, t.body())
            .key(FIELD)
            // The crumbs' box stays; its words cross-fade (W-174c).
            .transition(crate::motion::grow())
            .single_line()
            .grow(1.0)
            .color(t.text)
            .role("combobox")
            .label("Location")
            .auto_complete(AutoComplete::List)
            .expanded(s.location.suggesting())
            .on_edit(|s: &mut Ui| match s.location.editing.as_mut() {
                Some(edit) => edit,
                None => &mut s.location.spare,
            })
            .on_submit(|s: &mut Ui, tx| {
                submit(s);
                // Else the next button takes the keyboard (W-202).
                if s.location.editing.is_none() {
                    tx.blur();
                }
            })
            .on_input_change(|s: &mut Ui, _| completion::changed(s))
            .on_input_key(completion::key);
        if s.location.suggesting() {
            field = field.controls(completion::LIST);
        }
        if let Some(selected) = s.location.completion.selected {
            field = field.active_descendant(completion::row_key(selected));
        }
        return shell.border(2.0, t.accent).child(field);
    }
    let shell = shell.border(1.0, t.border_strong).gap(space::XS);
    let trail = trail(s);
    if trail.is_empty() {
        return shell;
    }
    let glyph = if s.pane().trash_dir().is_some() {
        &icons::TRASH
    } else {
        &icons::FOLDER
    };
    let dropping = s.desktop.drop_on;
    let shown = crumbs_for_width(width).min(trail.len()).max(1);
    let mut crumbs = row()
        .grow(1.0)
        .shrink()
        .gap(2.0)
        .center_y()
        .role("navigation")
        .label("Location");
    if shown < trail.len() {
        // The nearest folder that has no room: a press or a drag that rests
        // here opens it, and its own trail then shows more. It takes no drop,
        // as its name does not show.
        let at = trail.len() - 1 - shown;
        let (path, name) = trail[at].clone();
        crumbs = crumbs.child(
            crumb_el(t, crate::target::hidden(at), false)
                .role("link")
                .label(name.clone())
                .help(name)
                .on_press(move |s: &mut Ui| s.pane_mut().open(path.clone()))
                .child(text("…").font(t.body()).color(t.text_muted)),
        );
    }
    let last = trail.len() - 1;
    for (at, (path, label)) in trail.into_iter().enumerate().skip(last + 1 - shown) {
        let current = at == last;
        crumbs = crumbs.child(
            crumb_el(
                t,
                crate::target::crumb(at),
                dropping == Some(crate::target::Target::Crumb(at)),
            )
            .role("link")
            .label(label.clone())
            .on_press(move |s: &mut Ui| s.pane_mut().open(path.clone()))
            .child(
                text(label)
                    .font(t.data())
                    .color(if current { t.text } else { t.text_muted }),
            ),
        );
        if !current {
            crumbs = crumbs.child(
                el().key(format!("toolbar/chevron-{at}"))
                    .transition(crate::motion::replaced())
                    .child(icon(&icons::CHEVRON_RIGHT, size::ICON_SMALL).color(t.text_muted)),
            );
        }
    }
    shell
        .child(icon(glyph, size::ICON).color(t.text_muted))
        .child(crumbs)
        .role("group")
        .label("Location bar")
        // A press on the bar beside the crumbs types a location.
        .on_press(|s: &mut Ui| edit_location(s))
        .child(el().w(space::SM).fill(Color::TRANSPARENT))
}
