#![no_main]

use libfuzzer_sys::fuzz_target;
use rustphin_platform::ebook::cover_name;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    if let Some(name) = cover_name("OEBPS/content.opf", text) {
        // A name in the archive, never a way out of it.
        assert!(!name.starts_with(b"/"));
        assert!(name.split(|&byte| byte == b'/').all(|part| part != b".."));
    }
});
