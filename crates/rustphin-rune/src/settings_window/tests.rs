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
