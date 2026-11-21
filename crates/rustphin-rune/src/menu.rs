//! Menus on RUNE (W-173e), drawn in the window as the Qt build's
//! `JsonMenu.qml` draws them, since RUNE has no native menus on Linux: a
//! floating surface at the pointer, rows with their icon, words and key,
//! disabled rows dimmed and passed over by the keyboard, a submenu beside
//! its row. What the menu offers and how the keyboard moves through it are
//! `rustphin_view::menu`'s (`context_menu`, `MenuState`, `on_key`), as in
//! the Qt pane.

use rune::{El, Key, KeyEvent, Tx, col, el, icon, row, text};
use rustphin_view::{
    commands::Action,
    menu::{
        MenuCommand, MenuEffect, MenuEntry, MenuFacts, MenuKey, MenuState, column_height,
        context_menu, initial, on_key, opens_upward,
    },
    metrics::{size, space},
};

use crate::{app::Ui, icons, tabs::At};

/// The halo just outside a floating surface (FloatingSurface.qml, D-038).
const HALO: f32 = 2.0;
/// The menu's padding, outline and halo, around its rows.
const CHROME: f32 = 2.0 * space::XS + 2.0 + 2.0 * HALO;
/// A separator's height.
const SEPARATOR: f32 = space::SM + 1.0;

/// An open context menu: its rows, where the keyboard is, where it opened
/// and the pane it acts on.
pub struct ContextMenu {
    entries: Vec<MenuEntry>,
    state: Option<MenuState>,
    at: (f32, f32),
    pane: At,
}

impl ContextMenu {
    /// The words of the row the keyboard is on.
    #[cfg(test)]
    pub fn highlighted(&self) -> Option<&str> {
        let state = self.state?;
        rustphin_view::menu::labels(&self.entries)
            .get(state.cursor)
            .copied()
    }

    /// The rows' words, separators as empty words.
    #[cfg(test)]
    pub fn labels(&self) -> Vec<&str> {
        rustphin_view::menu::labels(&self.entries)
    }
}

/// Opens the menu for the pane `pane` at the window point (`x`, `y`): for
/// its selection when `on_selection`, else for the folder (empty space).
/// Nothing opens when nothing in it could be chosen.
pub fn open(s: &mut Ui, pane: At, x: f32, y: f32, on_selection: bool) {
    let facts = facts(s, pane, on_selection);
    let entries = context_menu(&facts);
    if entries.is_empty() {
        return;
    }
    s.menu = Some(ContextMenu {
        state: initial(&entries),
        entries,
        at: (x, y),
        pane,
    });
}

/// What the RUNE build knows for the menu now. The clipboard, the
/// applications for a file, archives, the trash and administrator mode
/// come with W-173f and W-173g; until then their rows are left out or
/// shown as the facts make them.
fn facts(s: &Ui, pane: At, on_selection: bool) -> MenuFacts {
    let pane = s.tabs.at(pane);
    let rows = if on_selection {
        pane.selected_rows()
    } else {
        Vec::new()
    };
    let single_container = rows.len() == 1 && pane.is_container(rows[0]);
    MenuFacts {
        on_selection,
        count: rows.len(),
        single_container,
        in_trash: false,
        as_administrator: false,
        read_only: false,
        can_paste: false,
        applications: Vec::new(),
        types_ready: crate::types::get().is_some(),
        all_archives: false,
        extract_folder: None,
        compress_names: Default::default(),
    }
}

/// Closes the menu.
fn close(s: &mut Ui) {
    s.menu = None;
}

/// Closes the menu and runs `command` on its pane; a command this build
/// does not carry out yet says so.
fn run(s: &mut Ui, command: MenuCommand, tx: &mut Tx) {
    let Some(menu) = s.menu.take() else {
        return;
    };
    s.tabs.focus(menu.pane);
    let done = command
        .action()
        .is_some_and(|action| crate::commands::run(s, Action::Pane(action), tx));
    if !done {
        s.say(
            format!(
                "\u{201c}{}\u{201d} comes to this build with the operations (W-173f).",
                label_of(&menu.entries, &command).unwrap_or("This")
            ),
            false,
        );
    }
}

/// The words of the row that runs `command`.
fn label_of<'a>(entries: &'a [MenuEntry], command: &MenuCommand) -> Option<&'a str> {
    entries.iter().find_map(|entry| match entry {
        MenuEntry::Item {
            label, command: c, ..
        } if c == command => Some(label.as_str()),
        MenuEntry::Submenu { items, .. } => label_of(items, command),
        _ => None,
    })
}

/// A key while the menu is open.
fn key(s: &mut Ui, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let key = match ev.key {
        Key::Up => MenuKey::Up,
        Key::Down => MenuKey::Down,
        Key::Left => MenuKey::Left,
        Key::Right => MenuKey::Right,
        Key::Enter => MenuKey::Accept,
        // Escape is the modal's: it dismisses the menu.
        _ => return false,
    };
    let Some(menu) = s.menu.as_mut() else {
        return false;
    };
    let Some(state) = menu.state.as_mut() else {
        return false;
    };
    match on_key(&menu.entries, state, key) {
        MenuEffect::Stay => {}
        MenuEffect::Close => close(s),
        MenuEffect::Run(command) => run(s, command, tx),
    }
    true
}

/// The menu over the window, when one is open.
pub fn view(s: &Ui, window: [f32; 2]) -> Option<El> {
    let menu = s.menu.as_ref()?;
    let height =
        column_height(&menu.entries, size::MENU_ROW, SEPARATOR, CHROME).min(size::MENU_VISIBLE);
    let (x, y) = menu.at;
    let top = if opens_upward(height, window[1] - y, y) {
        (y - height).max(0.0)
    } else {
        y
    };
    let left = x.min(window[0] - size::MENU).max(0.0);
    let state = menu.state;
    let rows = menu.entries.iter().enumerate().map(|(index, entry)| {
        let cursor = state.is_some_and(|state| state.cursor == index);
        entry_row(s, entry, cursor, Path::Top(index))
    });
    let card = surface(s, "menu", rows)
        .modal(true, close)
        .focusable(true)
        .autofocus()
        .on_key(|s: &mut Ui, ev: &KeyEvent, tx: &mut Tx| key(s, ev, tx))
        .role("menu")
        .label("Context menu");
    let mut layer = el()
        .key("menu/layer")
        .absolute(left, top)
        .w(size::MENU + 2.0 * HALO)
        .child(card);
    // The open submenu, beside its row.
    if let Some(state) = state.filter(|state| state.submenu)
        && let Some(MenuEntry::Submenu { items, .. }) = menu.entries.get(state.cursor)
    {
        let row_top = menu.entries[..state.cursor]
            .iter()
            .map(|entry| match entry {
                MenuEntry::Separator => SEPARATOR,
                _ => size::MENU_ROW,
            })
            .sum::<f32>();
        let beside = if left + 2.0 * size::MENU <= window[0] {
            size::MENU
        } else {
            -size::MENU
        };
        let sub_rows = items
            .iter()
            .enumerate()
            .map(|(index, entry)| entry_row(s, entry, state.sub_cursor == index, Path::Sub(index)));
        layer = layer.child(
            el().absolute(beside, row_top)
                .w(size::MENU + 2.0 * HALO)
                .child(surface(s, "menu/sub", sub_rows).role("menu")),
        );
    }
    Some(layer)
}

/// A floating surface: solid, outlined in royal blue (D-017, D-038).
/// It scrolls past twelve rows, as the Qt menu does.
fn surface(s: &Ui, key: &str, rows: impl IntoIterator<Item = El>) -> El {
    let t = &s.theme;
    let card = col()
        .key(format!("{key}/rows"))
        .w_full()
        .max_h(size::MENU_VISIBLE)
        .px(space::XS)
        .py(space::XS)
        .radius(size::RADIUS)
        .fill(t.raised)
        .border(1.0, t.border_accent)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .children(rows);
    el().key(key.to_owned())
        .w_full()
        .px(HALO)
        .py(HALO)
        .radius(size::RADIUS + HALO)
        .border(HALO, t.glow)
        .child(card)
}

/// Which row: of the menu, or of its open submenu.
#[derive(Clone, Copy)]
enum Path {
    Top(usize),
    Sub(usize),
}

/// One row: icon, words, key; a chevron for a submenu; a hairline for a
/// separator.
fn entry_row(s: &Ui, entry: &MenuEntry, cursor: bool, path: Path) -> El {
    let t = &s.theme;
    let (label, glyph, shortcut, enabled, submenu) = match entry {
        MenuEntry::Separator => {
            return el()
                .w_full()
                .h(SEPARATOR)
                .center()
                .child(el().w_full().h(size::HAIRLINE).fill(t.border));
        }
        MenuEntry::Item {
            label,
            command,
            enabled,
        } => (label, command.icon(), command.shortcut(), *enabled, false),
        MenuEntry::Submenu { label, icon, items } => (
            label,
            *icon,
            None,
            items
                .iter()
                .any(|item| matches!(item, MenuEntry::Item { enabled: true, .. })),
            true,
        ),
    };
    let ink = if enabled { t.text } else { t.text_disabled };
    let quiet = if enabled {
        t.text_muted
    } else {
        t.text_disabled
    };
    let glyph = icons::by_name(&glyph.lucide_name()).unwrap_or(&icons::FILE);
    let mut line = row()
        .w_full()
        .h(size::MENU_ROW)
        .px(space::SM)
        .gap(space::SM)
        .center_y()
        .radius(size::RADIUS)
        .fill(if cursor && enabled {
            t.hover
        } else {
            rune::Color::TRANSPARENT
        })
        .role("menuitem")
        .label(match &shortcut {
            Some(keys) => format!("{label} ({keys})"),
            None => label.clone(),
        })
        .disabled(!enabled)
        .child(icon(glyph, size::ICON).color(quiet))
        .child(
            text(label.clone())
                .font(t.body())
                .color(ink)
                .truncate()
                .grow(1.0)
                .shrink(),
        );
    if let Some(keys) = shortcut {
        line = line.child(text(keys).font(t.small_data()).color(quiet));
    }
    if submenu {
        line = line.child(icon(&icons::CHEVRON_RIGHT, size::ICON_SMALL).color(quiet));
    }
    if !enabled {
        return line;
    }
    let command = match entry {
        MenuEntry::Item { command, .. } => Some(command.clone()),
        _ => None,
    };
    line.hover(t.hover)
        .on_hover(move |s: &mut Ui| point_at(s, path, submenu))
        .on_press_tx(move |s: &mut Ui, tx: &mut Tx| match &command {
            Some(command) => run(s, command.clone(), tx),
            None => point_at(s, path, true),
        })
}

/// The pointer is on a row: the keyboard follows it, and a submenu's row
/// opens its submenu.
fn point_at(s: &mut Ui, path: Path, submenu: bool) {
    let Some(state) = s.menu.as_mut().and_then(|menu| menu.state.as_mut()) else {
        return;
    };
    match path {
        Path::Top(index) => {
            state.cursor = index;
            state.submenu = submenu;
            state.sub_cursor = 0;
        }
        Path::Sub(index) => {
            state.submenu = true;
            state.sub_cursor = index;
        }
    }
}
