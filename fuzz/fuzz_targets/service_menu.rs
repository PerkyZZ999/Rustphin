#![no_main]

use std::{os::unix::ffi::OsStrExt, path::Path};

use libfuzzer_sys::fuzz_target;
use rustphin_platform::service_menus::{Item, MAX_PROGRAMS, parse};

fuzz_target!(|data: &[u8]| {
    let Some(menu) = parse(Path::new("/menus/input.desktop"), data) else {
        return;
    };
    assert!(menu.items.len() <= 100);
    if let Some(submenu) = &menu.submenu {
        assert!(!submenu.chars().any(char::is_control));
    }
    let files = ["/data/a b".into(), "/data/$(touch x);".into()];
    for item in &menu.items {
        let Item::Action(action) = item else { continue };
        assert!(!action.name.is_empty() && !action.name.chars().any(char::is_control));
        // The commands are only built, never started.
        let Ok(lines) = action.commands(&files) else {
            continue;
        };
        assert!(lines.len() <= MAX_PROGRAMS);
        for line in lines {
            let program = line[0].as_bytes();
            assert!(program.starts_with(b"/") || (!program.is_empty() && !program.contains(&b'/')));
            assert!(line.iter().all(|arg| !arg.as_bytes().contains(&0)));
        }
    }
});
