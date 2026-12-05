//! The name filter of the filter bar, matching as Dolphin's does.

#[derive(Debug, Clone, PartialEq, Eq)]
enum FastAscii {
    /// Pure-ASCII literal needle (lowercased), matched as a case-insensitive
    /// substring with zero heap allocations.
    Plain(Vec<u8>),
    /// Pure-ASCII glob pattern (lowercased, wrapped in `*`), matched directly
    /// on `&[u8]` with zero heap allocations.
    Glob(Vec<u8>),
    /// Pattern contains non-ASCII characters: use the full Unicode matcher.
    Unicode,
}

/// Shows only entries whose name matches a pattern, as Dolphin's filter bar
/// does by default (`KFileItemModelFilter` in glob mode): case-insensitive,
/// anywhere in the name, with `*` for any run of characters and `?` for one.
/// "txt" matches `notes.txt` and `TXT-files`; "a*z" matches `abz` and `xaz.1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameFilter {
    text: String,
    /// Lower-cased, wrapped in `*` so a match may start and end anywhere.
    pattern: Vec<char>,
    fast: FastAscii,
}

impl NameFilter {
    /// A filter for `text`, or `None` when it is empty and filters nothing.
    pub fn new(text: &str) -> Option<Self> {
        if text.is_empty() {
            return None;
        }
        let mut pattern = vec!['*'];
        pattern.extend(text.to_lowercase().chars());
        pattern.push('*');
        let fast = if text.is_ascii() {
            let lower: Vec<u8> = text.bytes().map(|b| b.to_ascii_lowercase()).collect();
            if lower.iter().any(|&b| b == b'*' || b == b'?') {
                let mut g = Vec::with_capacity(lower.len() + 2);
                g.push(b'*');
                g.extend_from_slice(&lower);
                g.push(b'*');
                FastAscii::Glob(g)
            } else {
                FastAscii::Plain(lower)
            }
        } else {
            FastAscii::Unicode
        };
        Some(Self {
            text: text.to_owned(),
            pattern,
            fast,
        })
    }

    /// The text as typed.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether `name` is shown. Bytes that are not UTF-8 are compared as
    /// replacement characters, so they never match a typed character.
    pub fn matches(&self, name: &[u8]) -> bool {
        if name.is_ascii() {
            match &self.fast {
                FastAscii::Plain(needle) => return contains_ascii_ignore_case(name, needle),
                FastAscii::Glob(pattern) => return glob_ascii(pattern, name),
                FastAscii::Unicode => {}
            }
        }
        let name: Vec<char> = String::from_utf8_lossy(name)
            .to_lowercase()
            .chars()
            .collect();
        glob(&self.pattern, &name)
    }
}

#[inline]
fn contains_ascii_ignore_case(haystack: &[u8], lower_needle: &[u8]) -> bool {
    let n = lower_needle.len();
    if n == 0 {
        return true;
    }
    if haystack.len() < n {
        return false;
    }
    let first = lower_needle[0];
    let first_upper = first.to_ascii_uppercase();
    let end = haystack.len() - n;
    for i in 0..=end {
        let b = haystack[i];
        if (b == first || b == first_upper) && haystack[i..i + n].eq_ignore_ascii_case(lower_needle)
        {
            return true;
        }
    }
    false
}

#[inline]
fn glob_ascii(pattern: &[u8], text: &[u8]) -> bool {
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        match pattern.get(p) {
            Some(b'*') => {
                star = Some((p, t));
                p += 1;
            }
            Some(b'?') => {
                p += 1;
                t += 1;
            }
            Some(&c) if c == text[t].to_ascii_lowercase() => {
                p += 1;
                t += 1;
            }
            _ => match star {
                Some((star_p, star_t)) => {
                    p = star_p + 1;
                    t = star_t + 1;
                    star = Some((star_p, star_t + 1));
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|&c| c == b'*')
}

/// Matches `text` against a pattern of `*`, `?` and literal characters,
/// backtracking only to the last `*` (linear in practice, never exponential).
fn glob(pattern: &[char], text: &[char]) -> bool {
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, t));
                p += 1;
            }
            Some('?') => {
                p += 1;
                t += 1;
            }
            Some(&c) if c == text[t] => {
                p += 1;
                t += 1;
            }
            _ => match star {
                Some((star_p, star_t)) => {
                    p = star_p + 1;
                    t = star_t + 1;
                    star = Some((star_p, star_t + 1));
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn matches(filter: &str, name: &str) -> bool {
        NameFilter::new(filter).unwrap().matches(name.as_bytes())
    }

    #[test]
    fn plain_text_matches_anywhere_ignoring_case() {
        assert!(matches("txt", "notes.txt"));
        assert!(matches("TXT", "notes.txt"));
        assert!(matches("note", "My NOTES"));
        assert!(matches("été", "Été 2026"));
        assert!(!matches("txt", "notes.md"));
    }

    #[test]
    fn wildcards_match_runs_and_single_characters_anywhere() {
        assert!(matches("*.txt", "a.txt"));
        assert!(matches("*.txt", "a.txt.bak"), "unanchored, as Dolphin");
        assert!(matches("a*z", "xx-abz-yy"));
        assert!(!matches("a*z", "za"));
        assert!(matches("file?.txt", "file2.txt"));
        assert!(!matches("file?.txt", "file10.txt"));
        assert!(matches("**", "anything"));
    }

    #[test]
    fn an_empty_filter_filters_nothing_and_raw_bytes_never_panic() {
        assert!(NameFilter::new("").is_none());
        assert!(!matches("a", "\u{fffd}"));
        assert!(NameFilter::new("x").unwrap().matches(b"\xffx\xfe"));
        assert!(!NameFilter::new("y").unwrap().matches(b"\xff\xfe"));
    }

    proptest::proptest! {
        #[test]
        fn fast_ascii_matcher_agrees_with_unicode_glob(
            pattern in "[a-zA-Z0-9*?._ -]{1,12}|[a-zA-ZéÉ*?]{1,8}",
            name in "[a-zA-Z0-9._ -]{0,24}|[a-zA-ZéÉ0-9._ -]{0,16}",
        ) {
            let filter = NameFilter::new(&pattern).unwrap();
            let expected = {
                let mut pat = vec!['*'];
                pat.extend(pattern.to_lowercase().chars());
                pat.push('*');
                let chars: Vec<char> = name.to_lowercase().chars().collect();
                glob(&pat, &chars)
            };
            proptest::prop_assert_eq!(filter.matches(name.as_bytes()), expected);
        }
    }
}
