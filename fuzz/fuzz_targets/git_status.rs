#![no_main]

use libfuzzer_sys::fuzz_target;
use rustphin_platform::git::parse;

// The first line is the folder inside the repository, the rest is what
// `git status` said. No name with a slash is an entry of a folder.
fuzz_target!(|data: &[u8]| {
    let at = data.iter().position(|byte| *byte == b'\n');
    let (inside, said) = data.split_at(at.unwrap_or(0));
    let said = said.strip_prefix(b"\n").unwrap_or(said);
    let marks = parse(said, inside);
    let all = marks.of(b"no such entry in it");
    for name in said
        .split(|byte| *byte == 0)
        .filter_map(|record| record.get(3..))
    {
        if name.contains(&b'/') {
            assert_eq!(marks.of(name), all);
        }
    }
});
