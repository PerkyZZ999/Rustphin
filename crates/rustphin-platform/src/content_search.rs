//! Text looked for inside one file, read in pieces so that a file of any size
//! costs little memory and a search can stop within it.

use std::io::{self, Read};

/// Bytes read at once.
const PIECE: usize = 64 * 1024;
/// Bytes of a line shown before and after its match.
const AROUND: usize = 80;

/// The text looked for, in any case.
pub struct Contents {
    text: regex::bytes::Regex,
    /// Kept from one piece for the next: a match can lie across both.
    keep: usize,
}

/// Where a file first holds the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// The line, counted from 1.
    pub number: u64,
    /// The line around the match, for display only.
    pub words: String,
}

impl Contents {
    /// Looks for `text`; `None` when there is none.
    pub fn new(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        Some(Self {
            // A letter in the other case takes at most 4 bytes.
            keep: (text.chars().count() * 4).max(AROUND),
            text: regex::bytes::RegexBuilder::new(&regex::escape(text))
                .case_insensitive(true)
                .build()
                .ok()?,
        })
    }

    /// The first line of `file` that holds the text. A file with a zero byte
    /// at its start is no text and is not searched; nor is the rest of one
    /// once `cancelled` says so.
    pub fn find(
        &self,
        mut file: impl Read,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<Option<Line>> {
        let mut held = Vec::with_capacity(PIECE + self.keep);
        let mut passed = 0;
        let mut first = true;
        loop {
            if cancelled() {
                return Ok(None);
            }
            let read = file.by_ref().take(PIECE as u64).read_to_end(&mut held)?;
            if std::mem::take(&mut first) && held.iter().take(8192).any(|&byte| byte == 0) {
                return Ok(None);
            }
            if let Some(found) = self.text.find(&held) {
                return Ok(Some(Line {
                    number: passed + lines(&held[..found.start()]) + 1,
                    words: around(&held, found.range()),
                }));
            }
            if read < PIECE {
                return Ok(None);
            }
            let gone = held.len() - self.keep.min(held.len());
            passed += lines(&held[..gone]);
            held.drain(..gone);
        }
    }
}

fn lines(bytes: &[u8]) -> u64 {
    bytes.iter().filter(|&&byte| byte == b'\n').count() as u64
}

/// The line of `held` around `found`, cut to a length that can be shown.
fn around(held: &[u8], found: std::ops::Range<usize>) -> String {
    let end_of_line = |byte: &u8| matches!(byte, b'\n' | b'\r');
    let before = &held[found.start.saturating_sub(AROUND)..found.start];
    let start = before.iter().rposition(end_of_line).map_or(0, |at| at + 1);
    let after = &held[found.end..held.len().min(found.end + AROUND)];
    let end = after.iter().position(end_of_line).unwrap_or(after.len());
    let line = &held[found.start - (before.len() - start)..found.end + end];
    String::from_utf8_lossy(line)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .trim_matches('\u{fffd}')
        .to_owned()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn find(text: &str, file: &[u8]) -> Option<Line> {
        Contents::new(text).unwrap().find(file, || false).unwrap()
    }

    #[test]
    fn the_first_line_with_the_text_is_told_whatever_its_case() {
        let file = "one\r\ntwo\n\tthe \u{c9}T\u{c9} budget 2026\nthe budget\n";
        assert_eq!(
            find("\u{e9}t\u{e9} BUDGET", file.as_bytes()),
            Some(Line {
                number: 3,
                words: "the \u{c9}T\u{c9} budget 2026".to_owned(),
            })
        );
        assert_eq!(find("budgets", file.as_bytes()), None);
        assert_eq!(find("b.dget", file.as_bytes()), None, "not a pattern");
        assert!(Contents::new("  ").is_none());
    }

    #[test]
    fn a_match_across_two_pieces_is_found_on_its_line() {
        for before in PIECE - 8..PIECE + 2 {
            let mut file = b"line\n".repeat(before / 5);
            file.resize(before, b'.');
            let number = lines(&file) + 1;
            file.extend_from_slice(b"needle\n");
            file.extend(b"tail\n".repeat(20_000));
            assert_eq!(find("Needle", &file).unwrap().number, number, "{before}");
        }
    }

    #[test]
    fn a_binary_file_is_not_searched_and_a_stopped_search_finds_nothing() {
        assert_eq!(find("needle", b"\x7fELF\0needle"), None);
        let contents = Contents::new("needle").unwrap();
        assert_eq!(contents.find(&b"needle"[..], || true).unwrap(), None);
    }
}
