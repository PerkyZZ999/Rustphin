//! Tests of the Settings window: headless, over a store of their own.

#![allow(clippy::unwrap_used)]

use std::sync::{Arc, atomic::AtomicBool};

use rune::{Env, Key, KeyEvent, Mods, Runtime, Shell};
use rustphin_view::{
    preferences::{Loaded, Store},
    settings_form::{Control, Page},
};

use super::*;

fn window() -> (Runtime<SettingsUi>, Arc<AtomicBool>) {
    crate::prefs::install(Store::new(Loaded::default()));
    let closed = Arc::new(AtomicBool::new(false));
    let noted = Arc::clone(&closed);
    let settings = SettingsUi::new(
        Some(PathBuf::from("/home/u/Photos")),
        None,
        Arc::new(move || noted.store(true, std::sync::atomic::Ordering::Relaxed)),
    );
    let env = Env {
        system_dark: true,
        scale: 1.0,
    };
    // Tall enough that General's rows are all in view.
    let mut rt = Runtime::new(settings, view, (800.0, 1600.0), env);
    frame(&mut rt);
    (rt, closed)
}

fn frame(rt: &mut Runtime<SettingsUi>) {
    rt.update(|s, tx| {
        poll(s, 0.0, tx);
    });
    rt.settle_all();
    rt.frame(1.0 / 60.0);
}

fn click(rt: &mut Runtime<SettingsUi>, key: &str) {
    frame(rt);
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no {key}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    frame(rt);
}

fn key(rt: &mut Runtime<SettingsUi>, key: Key) {
    rt.update(|s, tx| {
        on_key(
            s,
            &KeyEvent {
                key,
                mods: Mods::default(),
            },
            tx,
        );
    });
    frame(rt);
}

fn texts(rt: &Runtime<SettingsUi>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.text)
        .collect()
}

/// The first row of `page` whose control `kind` accepts, with its key.
fn first_row(page: Page, kind: impl Fn(&Control) -> bool) -> (&'static str, Control) {
    let settings = crate::prefs::with(|store| store.settings().clone());
    rustphin_view::settings_form::page(page, &settings, &Facts::default())
        .into_iter()
        .flat_map(|group| group.rows)
        .find(|row| kind(&row.control))
        .map(|row| (row.key, row.control))
        .unwrap()
}

#[test]
fn the_pages_are_listed_and_a_switch_changes_its_setting_at_once() {
    let (mut rt, _) = window();
    let words = texts(&rt);
    for page in Page::ALL {
        assert!(words.contains(&page.title().to_owned()), "{page:?}");
    }
    assert!(words.contains(&"Changes apply at once.".to_owned()));
    click(&mut rt, "settings/page/Confirmations");
    assert_eq!(rt.state.page, Page::Confirmations);
    let before = crate::prefs::with(|store| store.settings().confirmations().trash);
    click(&mut rt, "settings/switch/ask-trash");
    assert_ne!(
        crate::prefs::with(|store| store.settings().confirmations().trash),
        before
    );
    // Reset puts it back.
    click(&mut rt, "settings/reset");
    assert_eq!(
        crate::prefs::with(|store| store.settings().confirmations().trash),
        before
    );
}

/// W-186: over AT-SPI a text's name is what it shows, so a label given to
/// one is never heard; a labelled group says its label.
#[test]
fn nothing_labelled_in_settings_is_a_text_which_would_lose_its_label() {
    let (mut rt, _) = window();
    let mut lost = Vec::new();
    for page in Page::ALL {
        rt.update(move |s, _| s.page = page);
        frame(&mut rt);
        lost.extend(
            rt.elements()
                .into_iter()
                // An element that is words stays a text whatever role it is
                // given (seen over AT-SPI), so the label goes around it.
                .filter(|e| {
                    !e.exiting && (e.role == "text" || (e.role == "group" && e.text.is_some()))
                })
                .filter_map(|e| Some((page, e.label?))),
        );
    }
    assert_eq!(lost, []);
}

#[test]
fn the_search_shows_the_pages_it_finds_and_says_when_none() {
    let (mut rt, _) = window();
    rt.update(|s, _| {
        s.search = TextEdit::new("thumbnail");
        s.searched();
    });
    frame(&mut rt);
    let found: Vec<Page> = rt.state.shown.iter().map(|&n| Page::ALL[n]).collect();
    assert!(
        !found.is_empty() && !found.contains(&Page::Shortcuts),
        "{found:?}"
    );
    assert_eq!(rt.state.page, found[0], "a hidden page gives way");
    rt.update(|s, _| {
        s.search = TextEdit::new("zzzz");
        s.searched();
    });
    frame(&mut rt);
    assert!(
        texts(&rt)
            .iter()
            .any(|w| w.starts_with("No settings match"))
    );
    // The arrows move among the pages found.
    rt.update(|s, _| {
        s.search = TextEdit::default();
        s.searched();
        s.choose(Page::General);
        s.step(1);
    });
    assert_eq!(rt.state.page, Page::Appearance);
}

#[test]
fn a_drop_down_and_segments_choose_and_escape_closes_the_list_then_the_window() {
    let (mut rt, _) = window();
    // The first page with a drop-down.
    let (page, (row, options)) = Page::ALL
        .into_iter()
        .find_map(|page| {
            let settings = crate::prefs::with(|store| store.settings().clone());
            rustphin_view::settings_form::page(page, &settings, &Facts::default())
                .into_iter()
                .flat_map(|group| group.rows)
                .find_map(|row| match row.control {
                    Control::Choice { value, options } => Some((
                        page,
                        (
                            row.key,
                            options.into_iter().find(|(id, _)| *id != value).unwrap().0,
                        ),
                    )),
                    _ => None,
                })
        })
        .unwrap();
    rt.update(|s, _| s.choose(page));
    click(&mut rt, &format!("settings/choice/{row}"));
    assert_eq!(rt.state.choosing, Some(row));
    click(&mut rt, &format!("settings/option/{row}/{options}"));
    assert_eq!(rt.state.choosing, None);
    let (_, now) = first_row(page, |control| matches!(control, Control::Choice { .. }));
    let Control::Choice { value, .. } = now else {
        unreachable!()
    };
    assert_eq!(value, options, "the option chosen is the setting");
    // Segments.
    rt.update(|s, _| s.choose(Page::Appearance));
    let (seg_key, control) = first_row(Page::Appearance, |control| {
        matches!(control, Control::Segmented { .. })
    });
    let Control::Segmented { value, options } = control else {
        unreachable!()
    };
    let other = options.iter().find(|o| o.id != value).unwrap().id;
    click(&mut rt, &format!("settings/segment/{seg_key}/{other}"));
    let (_, control) = first_row(Page::Appearance, |control| {
        matches!(control, Control::Segmented { .. })
    });
    assert!(matches!(control, Control::Segmented { value, .. } if value == other));
    // Escape: the open list, then the window.
    rt.update(|s, _| s.choose(page));
    click(&mut rt, &format!("settings/choice/{row}"));
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.choosing, None);
    assert_eq!(rt.shell_request, None);
    key(&mut rt, Key::Escape);
    assert_eq!(rt.shell_request, Some(Shell::Close));
}

#[test]
fn a_slider_takes_the_value_dragged_to_and_the_arrows_step_it() {
    let (mut rt, _) = window();
    let page = Page::ALL
        .into_iter()
        .find(|&page| {
            let settings = crate::prefs::with(|store| store.settings().clone());
            rustphin_view::settings_form::page(page, &settings, &Facts::default())
                .iter()
                .flat_map(|group| &group.rows)
                .any(|row| matches!(row.control, Control::Slider { .. }))
        })
        .unwrap();
    rt.update(|s, _| s.choose(page));
    frame(&mut rt);
    let (row, control) = first_row(page, |control| matches!(control, Control::Slider { .. }));
    let Control::Slider {
        value,
        min,
        max,
        step,
        ..
    } = control
    else {
        unreachable!()
    };
    let bar = format!("settings/slider/{row}");
    let rect = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(bar.as_str()))
        .unwrap()
        .rect;
    // To the far end, past the knob's half.
    let target = if value == max { min } else { max };
    let x = if target == max {
        rect[0] + rect[2] - 1.0
    } else {
        rect[0] + 1.0
    };
    let y = rect[1] + rect[3] / 2.0;
    rt.pointer_move(rect[0] + rect[2] / 2.0, y);
    rt.pointer_down(rect[0] + rect[2] / 2.0, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x, y);
    frame(&mut rt);
    let read = |page| {
        let (_, control) = first_row(page, |control| matches!(control, Control::Slider { .. }));
        match control {
            Control::Slider { value, .. } => value,
            _ => unreachable!(),
        }
    };
    assert_eq!(read(page), target);
    // An arrow moves it one step back.
    rt.update(|s, tx| {
        let _ = s;
        tx.focus(bar.clone(), true);
    });
    frame(&mut rt);
    let back = if target == max { Key::Left } else { Key::Right };
    rt.key(KeyEvent {
        key: back,
        mods: Mods::default(),
    });
    frame(&mut rt);
    let stepped = if target == max {
        max - step
    } else {
        min + step
    };
    assert_eq!(read(page), stepped);
}

#[test]
fn another_terminal_is_typed_and_taken_on_enter() {
    let (mut rt, _) = window();
    click(&mut rt, "settings/page/General");
    rt.update(|s, _| s.set("terminal-other", ""));
    frame(&mut rt);
    let field = "settings/text/terminal";
    click(&mut rt, field);
    for c in "foot".chars() {
        rt.key(KeyEvent {
            key: Key::Text(c.to_string()),
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(
        crate::prefs::with(|store| store.settings().terminal().map(str::to_owned)),
        None,
        "nothing is taken while typing"
    );
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    frame(&mut rt);
    assert_eq!(
        crate::prefs::with(|store| store.settings().terminal().map(str::to_owned)).as_deref(),
        Some("foot")
    );
}

#[test]
fn the_toolbar_editor_adds_moves_words_and_removes_a_button() {
    let (mut rt, _) = window();
    rt.update(|s, _| s.choose(Page::Toolbar));
    frame(&mut rt);
    let bar = || crate::prefs::with(|store| store.settings().toolbar());
    let before = bar().items.len();
    // Pick the first available action and add it after the first button.
    rt.update(|s, _| s.toolbar_cursor = Some(0));
    click(&mut rt, "settings/toolbar/available/0");
    assert_eq!(rt.state.available_cursor, Some(0));
    click(&mut rt, "settings/toolbar/add");
    assert_eq!(bar().items.len(), before + 1);
    let added = rt.state.toolbar_cursor.unwrap();
    let item = bar().items[added].0.clone();
    click(&mut rt, "settings/toolbar/left");
    assert_eq!(bar().items[added - 1].0, item, "moved left");
    // A button that can show its words.
    let worded = bar()
        .items
        .iter()
        .position(|(i, words)| i.can_show_words() && !words)
        .unwrap();
    rt.update(|s, _| s.toolbar_cursor = Some(worded));
    click(&mut rt, "settings/toolbar/words");
    assert!(bar().items[worded].1, "its words show");
    rt.update(|s, _| s.toolbar_cursor = Some(added - 1));
    click(&mut rt, "settings/toolbar/remove");
    assert_eq!(bar().items.len(), before);
}

#[test]
fn the_groups_are_listed_and_their_edits_go_to_the_window_that_opened_settings() {
    let (mut rt, _) = window();
    let edits: Arc<std::sync::Mutex<Vec<GroupEdit>>> = Arc::default();
    let noted = Arc::clone(&edits);
    rt.update(move |s, _| {
        s.edit_groups = Some(Arc::new(move |edit| noted.lock().unwrap().push(edit)));
        s.groups = vec![
            GroupLine {
                name: "Work".into(),
                count: 2,
                separator: false,
            },
            GroupLine {
                name: String::new(),
                count: 0,
                separator: true,
            },
        ];
        s.choose(Page::Places);
    });
    frame(&mut rt);
    let words = texts(&rt);
    assert!(words.contains(&"2 places".to_owned()) && words.contains(&"Separator".to_owned()));
    click(&mut rt, "settings/group/0/down");
    click(&mut rt, "settings/group/1/delete");
    click(&mut rt, "settings/group/0/name");
    for c in "!".chars() {
        rt.key(KeyEvent {
            key: Key::Text(c.to_string()),
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
    }
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    frame(&mut rt);
    let edits = edits.lock().unwrap().clone();
    assert_eq!(edits[0], GroupEdit::Shift(0, 1));
    assert_eq!(edits[1], GroupEdit::Delete(1));
    assert!(
        matches!(&edits[2], GroupEdit::Rename(0, name) if name.contains('!') && name.contains("Work"))
    );
}

/// W-285: a key is changed by pressing it, a taken one is refused with the
/// command that has it, and the first keys can be put back.
#[test]
fn a_shortcut_is_changed_by_pressing_it_and_put_back() {
    use rustphin_view::commands::{Focus, find, pressed};
    let (mut rt, _) = window();
    let split = find("toggle-split").unwrap();
    let press = |rt: &mut Runtime<SettingsUi>, key: Key, ctrl: bool| {
        rt.key(KeyEvent {
            key,
            mods: Mods {
                ctrl,
                cmd: ctrl,
                ..Mods::default()
            },
        });
        frame(rt);
    };
    rt.update(|s, _| {
        s.choose(Page::Shortcuts);
        s.keys = TextEdit::new("split");
    });
    frame(&mut rt);
    click(&mut rt, "settings/keys/toggle-split/change");
    frame(&mut rt);
    press(&mut rt, Key::Command('t'), true);
    assert!(
        texts(&rt)
            .iter()
            .any(|words| words.contains("Ctrl+T belongs to")),
        "{:?}",
        texts(&rt)
    );
    assert_eq!(split.shown_keys(), ["F3"], "refused");
    press(&mut rt, Key::Command('j'), true);
    assert_eq!(pressed("Ctrl+J", Focus::List), Some(split.action));
    assert!(texts(&rt).contains(&"Ctrl+J".to_owned()));
    assert!(!texts(&rt).iter().any(|words| words.contains("belongs to")));
    let focused = rt.elements().into_iter().find(|e| e.focused);
    assert_eq!(
        focused.and_then(|e| e.key).as_deref(),
        Some("settings/keys/toggle-split/change"),
        "the keyboard is back at the button"
    );
    // Backspace takes the key away, Escape leaves it.
    click(&mut rt, "settings/keys/toggle-split/change");
    press(&mut rt, Key::Escape, false);
    assert_eq!(split.shown_keys(), ["Ctrl+J"]);
    click(&mut rt, "settings/keys/toggle-split/change");
    press(&mut rt, Key::Backspace, false);
    assert!(split.shown_keys().is_empty());
    click(&mut rt, "settings/keys/toggle-split/restore");
    assert_eq!(split.shown_keys(), ["F3"]);
}

#[test]
fn shortcuts_are_searched_and_about_shows_the_licence() {
    let (mut rt, _) = window();
    rt.update(|s, _| {
        s.choose(Page::Shortcuts);
        s.keys = TextEdit::new("Ctrl+L");
    });
    frame(&mut rt);
    assert!(texts(&rt).contains(&"Ctrl+L".to_owned()));
    rt.update(|s, _| s.keys = TextEdit::new("zzzz"));
    frame(&mut rt);
    assert!(
        texts(&rt)
            .iter()
            .any(|w| w.starts_with("No shortcut matches"))
    );
    rt.update(|s, _| s.choose(Page::About));
    click(&mut rt, "settings/about/licence");
    assert!(
        texts(&rt)
            .iter()
            .any(|w| w.contains("GNU GENERAL PUBLIC LICENSE"))
    );
    click(&mut rt, "settings/about/back");
    assert!(texts(&rt).contains(&"No telemetry".to_owned()));
}

/// The chosen look's outline glides from one tile to the other (W-174g).
#[test]
fn the_chosen_look_s_outline_glides_to_the_other_tile() {
    let (mut rt, _) = window();
    rt.update(|s, _| s.choose(Page::Appearance));
    frame(&mut rt);
    let outline = |rt: &Runtime<SettingsUi>| {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("settings/look/outline"))
            .map(|e| e.rect[0])
    };
    let glass = outline(&rt).unwrap();
    let (x, y) = rt.find("settings/look/opaque").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.update(|s, tx| {
        poll(s, 0.0, tx);
    });
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    let between = outline(&rt).unwrap();
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    let opaque = outline(&rt).unwrap();
    assert!(
        glass < between && between < opaque,
        "{glass} {between} {opaque}"
    );
}

#[test]
fn the_context_menu_page_switches_an_action_off_and_resets() {
    use std::os::unix::fs::PermissionsExt as _;
    let data = tempfile::tempdir().unwrap();
    let folder = data.path().join("kio/servicemenus");
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("count.desktop");
    std::fs::write(
        &file,
        "[Desktop Entry]\nMimeType=all/all;\nActions=go\n[Desktop Action go]\nName=Count\nExec=count %F\n",
    )
    .unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    crate::services::install(rustphin_platform::service_menus::ServiceMenus::load(&[
        data.path().to_owned(),
    ]));
    let (mut rt, _closed) = window();
    rt.update(|s, _| s.choose(Page::ContextMenu));
    click(&mut rt, "settings/service-switch/count.desktop:go");
    let hidden = || crate::prefs::with(|store| store.settings().hidden_services().to_vec());
    assert_eq!(hidden(), ["count.desktop:go"]);
    click(&mut rt, "settings/reset");
    assert!(hidden().is_empty());
}

#[test]
fn the_views_page_adds_moves_and_takes_off_a_column() {
    let (mut rt, _closed) = window();
    rt.set_viewport((800.0, 2400.0), 1.0);
    rt.update(|s, _| s.choose(Page::Views));
    let shown = || crate::prefs::with(|store| store.settings().columns().to_ids());
    click(&mut rt, "settings/switch/column-owner");
    assert_eq!(shown(), ["type", "size", "modified", "owner"]);
    click(&mut rt, "settings/column-left/owner");
    click(&mut rt, "settings/column-right/type");
    assert_eq!(shown(), ["size", "type", "owner", "modified"]);
    click(&mut rt, "settings/switch/column-size");
    assert_eq!(shown(), ["type", "owner", "modified"]);
    click(&mut rt, "settings/reset");
    assert_eq!(shown(), ["type", "size", "modified"]);
}

#[test]
fn a_column_is_switched_and_moved_without_a_pointer() {
    let (mut rt, _closed) = window();
    rt.set_viewport((800.0, 2400.0), 1.0);
    rt.update(|s, _| s.choose(Page::Views));
    frame(&mut rt);
    let press = |rt: &mut Runtime<SettingsUi>, target: &str, key: Key| {
        let target = target.to_owned();
        rt.update(move |_, tx| tx.focus(&target, true));
        frame(rt);
        rt.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        frame(rt);
    };
    let shown = || crate::prefs::with(|store| store.settings().columns().to_ids());
    press(
        &mut rt,
        "settings/switch/column-owner",
        Key::Text(" ".into()),
    );
    assert_eq!(shown(), ["type", "size", "modified", "owner"]);
    press(&mut rt, "settings/column-left/owner", Key::Text(" ".into()));
    assert_eq!(shown(), ["type", "size", "owner", "modified"]);
    press(
        &mut rt,
        "settings/switch/column-owner",
        Key::Text(" ".into()),
    );
    assert_eq!(shown(), ["type", "size", "modified"]);
}

#[test]
fn a_segmented_control_is_one_contour_with_seams_between_its_options() {
    let (mut rt, _) = window();
    rt.update(|s, _| s.choose(Page::Appearance));
    frame(&mut rt);
    let (seg_key, control) = first_row(Page::Appearance, |control| {
        matches!(control, Control::Segmented { .. })
    });
    let Control::Segmented { options, .. } = control else {
        unreachable!()
    };
    let elements = rt.elements();
    let rect = |key: String| {
        elements
            .iter()
            .find(|e| e.key.as_deref() == Some(key.as_str()))
            .unwrap()
            .clone()
    };
    let parts: Vec<_> = options
        .iter()
        .map(|o| rect(format!("settings/segment/{seg_key}/{}", o.id)))
        .collect();
    // The options touch; none draws an outline of its own.
    for pair in parts.windows(2) {
        assert_eq!(pair[0].rect[0] + pair[0].rect[2], pair[1].rect[0]);
    }
    assert!(parts.iter().all(|p| p.border_color.is_none()));
    // One outline spans them all, on the 8 px radius.
    let (left, right) = (parts[0].rect[0], {
        let last = &parts[parts.len() - 1].rect;
        last[0] + last[2]
    });
    let outline = elements
        .iter()
        .find(|e| {
            e.border_color.is_some()
                && e.rect[0] == left
                && e.rect[0] + e.rect[2] == right
                && e.rect[1] == parts[0].rect[1]
        })
        // One contour around the options.
        .unwrap();
    assert_eq!(outline.radius, rustphin_view::metrics::size::RADIUS);
    // A seam before every option but the first.
    let seams = elements
        .iter()
        .filter(|e| {
            e.rect[2] == rustphin_view::metrics::size::HAIRLINE
                && parts
                    .iter()
                    .any(|p| e.path.starts_with(&p.path) && e.path != p.path)
        })
        .count();
    assert_eq!(seams, parts.len() - 1);
}

/// About shows Rustphin's own logo, not an interface glyph.
#[test]
fn about_shows_rustphin_s_logo() {
    let (mut rt, _) = window();
    rt.update(|s, _| {
        s.icons = Some(crate::types::Icons::new(Arc::new(|| {})));
        s.choose(Page::About);
    });
    frame(&mut rt);
    let logo = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("settings/about/logo"));
    let [_, _, w, h] = logo.map(|e| e.rect).unwrap_or_default();
    assert_eq!((w, h), (size::ABOUT_LOGO, size::ABOUT_LOGO));
}

/// Where the element `key` is on screen.
fn rect(rt: &Runtime<SettingsUi>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .map(|e| e.rect)
        .unwrap()
}

fn press_at(rt: &mut Runtime<SettingsUi>, x: f32, y: f32) {
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    frame(rt);
}

/// W-274: only the 15 points of its text line took a press.
#[test]
fn a_press_on_a_search_box_beside_its_text_puts_the_keyboard_in_it() {
    let (mut rt, _) = window();
    let [x, y, _, h] = rect(&rt, SEARCH);
    press_at(&mut rt, x - space::SM * 2.0, y + h / 2.0);
    let mut focused = None;
    rt.update(|_, tx| focused = tx.focused().map(str::to_owned));
    assert_eq!(focused.as_deref(), Some(SEARCH), "on its icon");
}

/// W-274: a switch turns by a press on its words, and once by one on itself.
#[test]
fn a_switch_turns_by_its_words_and_by_itself() {
    let (mut rt, _) = window();
    let keeps = || crate::prefs::with(|store| store.settings().keep_running());
    let before = keeps();
    let [x, y, _, h] = rect(&rt, "settings/row/keep-running");
    press_at(&mut rt, x + space::LG * 2.0, y + h / 2.0);
    assert_eq!(keeps(), !before, "by its words");
    let [x, y, w, h] = rect(&rt, "settings/switch/keep-running");
    press_at(&mut rt, x + w / 2.0, y + h / 2.0);
    assert_eq!(keeps(), before, "by the switch");
}

#[test]
fn every_control_and_picture_of_settings_has_a_name() {
    let (mut rt, _) = window();
    let mut unnamed = Vec::new();
    for page in [
        Page::General,
        Page::Appearance,
        Page::Views,
        Page::Toolbar,
        Page::Places,
        Page::ContextMenu,
        Page::Confirmations,
        Page::Shortcuts,
        Page::About,
    ] {
        rt.update(|s, _| s.choose(page));
        frame(&mut rt);
        unnamed.extend(
            rt.a11y_audit()
                .into_iter()
                .filter(|issue| {
                    matches!(
                        issue.rule,
                        rune::A11yAuditRule::UnnamedControl | rune::A11yAuditRule::UnnamedImage
                    )
                })
                .map(|issue| format!("{page:?}: {:?} {}", issue.key, issue.detail)),
        );
    }
    assert_eq!(unnamed, Vec::<String>::new());
}
