//! The keyboard on RUNE (W-173e): a press becomes the sequence text the
//! command table is written in ("Ctrl+Shift+T"), and
//! `rustphin_view::commands::pressed` says which command it runs, so the
//! keys are those of docs/keyboard.md in both interfaces.

use rune::{Key, KeyEvent};

/// The press as the command table writes keys: modifiers then the key, in
/// Qt's names. `None` for keys no command uses (a modifier alone, text of
/// several characters).
pub fn sequence(ev: &KeyEvent) -> Option<String> {
    let key = match &ev.key {
        Key::Command(c) => character(*c),
        Key::Text(text) => {
            let mut chars = text.chars();
            let only = chars.next()?;
            if chars.next().is_some() {
                return None;
            }
            character(only)
        }
        Key::Enter => "Return".to_owned(),
        Key::Backspace => "Backspace".to_owned(),
        Key::Delete => "Delete".to_owned(),
        Key::Left => "Left".to_owned(),
        Key::Right => "Right".to_owned(),
        Key::Up => "Up".to_owned(),
        Key::Down => "Down".to_owned(),
        Key::Home => "Home".to_owned(),
        Key::End => "End".to_owned(),
        Key::PageUp => "PgUp".to_owned(),
        Key::PageDown => "PgDown".to_owned(),
        Key::Insert => "Insert".to_owned(),
        Key::Escape => "Escape".to_owned(),
        Key::Tab => "Tab".to_owned(),
        Key::Function(number) => format!("F{number}"),
        Key::ContextMenu => "Menu".to_owned(),
        _ => return None,
    };
    let mods = ev.mods;
    let mut parts: Vec<&str> = Vec::new();
    // Off macOS RUNE's `cmd` is the Ctrl key ("the primary shortcut
    // modifier"), set with `ctrl`; either means the table's Ctrl.
    for (held, name) in [
        (mods.ctrl || mods.cmd, "Ctrl"),
        (mods.alt, "Alt"),
        (mods.shift, "Shift"),
        (mods.logo, "Meta"),
    ] {
        if held {
            parts.push(name);
        }
    }
    parts.push(&key);
    Some(parts.join("+"))
}

/// A character key as the table names it: letters in capitals.
fn character(c: char) -> String {
    if c == ' ' {
        return "Space".to_owned();
    }
    c.to_ascii_uppercase().to_string()
}

#[cfg(test)]
mod tests {
    use rune::Mods;
    use rustphin_view::commands::{Action, Focus, PaneCommand, WindowCommand, pressed};

    use super::*;

    fn press(key: Key, mods: Mods) -> Option<Action> {
        pressed(&sequence(&KeyEvent { key, mods })?, Focus::List)
    }

    const CTRL: Mods = Mods {
        ctrl: true,
        cmd: true,
        shift: false,
        alt: false,
        logo: false,
    };

    #[test]
    fn presses_find_their_commands_in_the_table() {
        assert_eq!(
            press(Key::Command('t'), CTRL),
            Some(Action::Window(WindowCommand::NewTab))
        );
        let shift = Mods {
            shift: true,
            ..CTRL
        };
        assert_eq!(
            press(Key::Command('t'), shift),
            Some(Action::Window(WindowCommand::ReopenClosedTab))
        );
        assert_eq!(
            press(Key::Tab, shift),
            Some(Action::Window(WindowCommand::PreviousTab))
        );
        let alt = Mods {
            alt: true,
            ..Mods::default()
        };
        assert_eq!(
            press(Key::Text("2".into()), alt),
            Some(Action::Window(WindowCommand::ActivateTab(2)))
        );
        assert_eq!(press(Key::Up, alt), Some(Action::Pane(PaneCommand::Up)));
        assert_eq!(
            press(Key::Function(3), Mods::default()),
            Some(Action::Window(WindowCommand::ToggleSplit))
        );
        assert_eq!(
            press(Key::Enter, Mods::default()),
            Some(Action::Pane(PaneCommand::Activate))
        );
        assert_eq!(
            press(Key::PageDown, CTRL),
            Some(Action::Window(WindowCommand::NextTab))
        );
        // Ctrl with "+", however the layout reports it.
        let zoom = Some(Action::Pane(PaneCommand::ZoomIn));
        assert_eq!(press(Key::Command('+'), CTRL), zoom);
        assert_eq!(press(Key::Command('='), shift), zoom);
        assert_eq!(press(Key::Command('='), CTRL), zoom);
    }

    #[test]
    fn cmd_alone_is_ctrl() {
        let cmd = Mods {
            cmd: true,
            ..Mods::default()
        };
        assert_eq!(
            press(Key::Command('t'), cmd),
            Some(Action::Window(WindowCommand::NewTab))
        );
    }

    #[test]
    fn plain_letters_are_left_to_type_ahead() {
        assert_eq!(press(Key::Text("g".into()), Mods::default()), None);
        assert_eq!(
            sequence(&KeyEvent {
                key: Key::Text("ab".into()),
                mods: Mods::default()
            }),
            None
        );
    }
}
