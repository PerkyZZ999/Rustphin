//! The name filter of the filter bar, matching as Dolphin's does.

/// Precomputed ASCII literal needle for fast case-insensitive byte search.
#[derive(Debug, Clone, PartialEq, Eq)]
struct AsciiNeedle {
    lower: Box<[u8]>,
    first: u8,
    first_or: u8,
    last: u8,
    last_or: u8,
    first_splat: u64,
    first_or_mask: u64,
}

impl AsciiNeedle {
    fn new(lower: Vec<u8>) -> Self {
        let first = lower.first().copied().unwrap_or(0);
        let last = lower.last().copied().unwrap_or(0);
        let first_or = if first.is_ascii_lowercase() { 0x20 } else { 0 };
        let last_or = if last.is_ascii_lowercase() { 0x20 } else { 0 };
        Self {
            first,
            first_or,
            last,
            last_or,
            first_splat: u64::from_ne_bytes([first; 8]),
            first_or_mask: u64::from_ne_bytes([first_or; 8]),
            lower: lower.into_boxed_slice(),
        }
    }

    #[inline]
    fn contains_i_or_k(&self) -> bool {
        self.lower.iter().any(|&b| b == b'i' || b == b'k')
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum FastAscii {
    /// Matches every filename (e.g. `*` or `**`).
    MatchAll,
    /// Pure-ASCII literal needle (lowercased), matched as a case-insensitive
    /// substring with zero heap allocations.
    Plain {
        needle: AsciiNeedle,
        needs_ascii_guard: bool,
    },
    /// Pure-ASCII glob containing `*` but no `?`, compiled into non-empty
    /// literal segments scanned forward without backtracking.
    LiteralChain {
        segments: Box<[AsciiNeedle]>,
        needs_ascii_guard: bool,
    },
    /// Pure-ASCII glob pattern containing `?` (lowercased, wrapped in `*`),
    /// matched directly on ASCII `&[u8]` with zero heap allocations.
    Glob(Box<[u8]>),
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
            let has_q = lower.contains(&b'?');
            let has_star = lower.contains(&b'*');
            if has_q {
                let mut g = Vec::with_capacity(lower.len() + 2);
                g.push(b'*');
                g.extend_from_slice(&lower);
                g.push(b'*');
                FastAscii::Glob(g.into_boxed_slice())
            } else if has_star {
                let segments: Vec<AsciiNeedle> = lower
                    .split(|&b| b == b'*')
                    .filter(|s| !s.is_empty())
                    .map(|s| AsciiNeedle::new(s.to_vec()))
                    .collect();
                if segments.is_empty() {
                    FastAscii::MatchAll
                } else {
                    // Only U+0130 ('İ' -> "i\u{307}") and U+212A ('K' -> 'k')
                    // lowercase from non-ASCII to an ASCII byte.
                    let needs_ascii_guard = segments.iter().any(AsciiNeedle::contains_i_or_k);
                    if segments.len() == 1 {
                        let mut iter = segments.into_iter();
                        if let Some(needle) = iter.next() {
                            FastAscii::Plain {
                                needle,
                                needs_ascii_guard,
                            }
                        } else {
                            FastAscii::MatchAll
                        }
                    } else {
                        FastAscii::LiteralChain {
                            segments: segments.into_boxed_slice(),
                            needs_ascii_guard,
                        }
                    }
                }
            } else {
                let needle = AsciiNeedle::new(lower);
                let needs_ascii_guard = needle.contains_i_or_k();
                FastAscii::Plain {
                    needle,
                    needs_ascii_guard,
                }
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

    /// The entries that Select by Pattern takes: with `*` or `?` in `text`
    /// the whole name must match ("*.jpg" leaves out "a.jpg.part"), else the
    /// name holds `text`, as for the filter.
    pub fn whole_name(text: &str) -> Option<Self> {
        if !text.contains(['*', '?']) {
            return Self::new(text);
        }
        Some(Self {
            text: text.to_owned(),
            pattern: text.to_lowercase().chars().collect(),
            fast: if text.is_ascii() {
                FastAscii::Glob(text.to_ascii_lowercase().into_bytes().into_boxed_slice())
            } else {
                FastAscii::Unicode
            },
        })
    }

    /// The text as typed.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether `name` is shown. Bytes that are not UTF-8 are compared as
    /// replacement characters, so they never match a typed character.
    #[inline]
    pub fn matches(&self, name: &[u8]) -> bool {
        match &self.fast {
            FastAscii::MatchAll => return true,
            FastAscii::Plain {
                needle,
                needs_ascii_guard,
            } => {
                // An ASCII match on raw bytes is always a valid match after
                // UTF-8 lossy decoding and lowercasing; only misses need the
                // U+0130/U+212A guard.
                if find_ascii_ignore_case(name, needle).is_some() {
                    return true;
                }
                if !needs_ascii_guard || !may_contain_ascii_folding_utf8(name) {
                    return false;
                }
            }
            FastAscii::LiteralChain {
                segments,
                needs_ascii_guard,
            } => {
                let mut pos = 0usize;
                let mut matched = true;
                for seg in segments {
                    if let Some(found) = find_ascii_ignore_case(&name[pos..], seg) {
                        pos += found + seg.lower.len();
                    } else {
                        matched = false;
                        break;
                    }
                }
                if matched {
                    return true;
                }
                if !needs_ascii_guard || !may_contain_ascii_folding_utf8(name) {
                    return false;
                }
            }
            FastAscii::Glob(pattern) => {
                if name.is_ascii() {
                    return glob_ascii(pattern, name);
                }
            }
            FastAscii::Unicode => {}
        }
        let name: Vec<char> = String::from_utf8_lossy(name)
            .to_lowercase()
            .chars()
            .collect();
        glob(&self.pattern, &name)
    }
}

/// True if `bytes` contains the exact UTF-8 encoding of U+0130 (`0xC4 0xB0`,
/// `'İ'`) or U+212A (`0xE2 0x84 0xAA`, `'K'`), the only non-ASCII Unicode
/// characters whose `to_lowercase()` yields an ASCII byte.
#[inline]
fn may_contain_ascii_folding_utf8(bytes: &[u8]) -> bool {
    const HI_BYTES: u64 = 0x8080_8080_8080_8080;
    let len = bytes.len();
    if len >= 8 {
        if len <= 16 {
            let w0 = u64::from_ne_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ]);
            let o = len - 8;
            let w1 = u64::from_ne_bytes([
                bytes[o],
                bytes[o + 1],
                bytes[o + 2],
                bytes[o + 3],
                bytes[o + 4],
                bytes[o + 5],
                bytes[o + 6],
                bytes[o + 7],
            ]);
            if ((w0 | w1) & HI_BYTES) == 0 {
                return false;
            }
        } else {
            let mut has_hi = false;
            let (chunks, remainder) = bytes.as_chunks::<8>();
            for &chunk in chunks {
                let word = u64::from_ne_bytes(chunk);
                if (word & HI_BYTES) != 0 {
                    has_hi = true;
                    break;
                }
            }
            if !has_hi && remainder.iter().all(|&b| b < 0x80) {
                return false;
            }
        }
    } else if bytes.iter().all(|&b| b < 0x80) {
        return false;
    }
    let mut i = 0;
    while i + 1 < len {
        match bytes[i] {
            0xC4 if bytes[i + 1] == 0xB0 => return true,
            0xE2 if i + 2 < len && bytes[i + 1] == 0x84 && bytes[i + 2] == 0xAA => return true,
            _ => i += 1,
        }
    }
    false
}

/// Mycroft zero-byte SWAR mask for ASCII case-insensitive byte matching.
/// Exact for `mask == 0` and for the lowest set bit (`trailing_zeros() >> 3`);
/// subsequent set bits are verified by the caller against the full needle.
#[inline(always)]
fn swar_eq_mask(word: u64, or_mask: u64, splat: u64) -> u64 {
    const LO: u64 = 0x0101_0101_0101_0101;
    const HI: u64 = 0x8080_8080_8080_8080;
    let v = (word | or_mask) ^ splat;
    v.wrapping_sub(LO) & !v & HI
}

#[inline(always)]
fn verify_needle(haystack: &[u8], i: usize, needle: &AsciiNeedle) -> bool {
    let lower = &needle.lower;
    let n = lower.len();
    let last_idx = n - 1;
    (haystack[i] | needle.first_or) == needle.first
        && (haystack[i + last_idx] | needle.last_or) == needle.last
        && (n == 2 || haystack[i + 1..i + last_idx].eq_ignore_ascii_case(&lower[1..last_idx]))
}

#[inline(always)]
fn load_u64_le(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
        bytes[offset + 4],
        bytes[offset + 5],
        bytes[offset + 6],
        bytes[offset + 7],
    ])
}

#[inline]
fn find_ascii_ignore_case(haystack: &[u8], needle: &AsciiNeedle) -> Option<usize> {
    let lower = &needle.lower;
    let n = lower.len();
    if n == 0 {
        return Some(0);
    }
    if haystack.len() < n {
        return None;
    }
    let search_len = haystack.len() - n + 1;
    let last_off = n - 1;
    if (8..=16).contains(&search_len) {
        // Overlapping 2-word 1-byte SWAR covers typical 8..=16 byte search
        // spans with half the loads and ALU ops of 2-byte SWAR; measured
        // ~35% faster than 2-byte SWAR on Zen 3 for both plain and glob filters.
        let o = search_len - 8;
        let w0 = load_u64_le(haystack, 0);
        let w1 = load_u64_le(haystack, o);
        let mut m0 = swar_eq_mask(w0, needle.first_or_mask, needle.first_splat);
        let mut m1 = swar_eq_mask(w1, needle.first_or_mask, needle.first_splat);
        if (m0 | m1) == 0 {
            return None;
        }
        if n == 1 {
            if m0 != 0 {
                return Some((m0.trailing_zeros() >> 3) as usize);
            }
            return Some(o + (m1.trailing_zeros() >> 3) as usize);
        }
        while m0 != 0 {
            let idx = (m0.trailing_zeros() >> 3) as usize;
            if verify_needle(haystack, idx, needle) {
                return Some(idx);
            }
            m0 &= m0 - 1;
        }
        while m1 != 0 {
            let idx = o + (m1.trailing_zeros() >> 3) as usize;
            if verify_needle(haystack, idx, needle) {
                return Some(idx);
            }
            m1 &= m1 - 1;
        }
        return None;
    }
    let first = needle.first;
    let first_or = needle.first_or;
    if search_len < 8 {
        if n == 1 {
            return haystack.iter().position(|&b| (b | first_or) == first);
        }
        let last = needle.last;
        let last_or = needle.last_or;
        for i in 0..search_len {
            if (haystack[i] | first_or) == first
                && (haystack[i + last_off] | last_or) == last
                && (n == 2
                    || haystack[i + 1..i + last_off].eq_ignore_ascii_case(&lower[1..last_off]))
            {
                return Some(i);
            }
        }
        return None;
    }
    // Long filenames (`search_len > 16`): 8-byte 1-byte SWAR scan.
    let prefix = &haystack[..search_len];
    let first_alpha = first_or != 0;
    if n == 1 {
        return crate::search::find_ascii_byte_ci(prefix, 0, first, first_alpha);
    }
    let mut i = 0usize;
    while i < search_len {
        let next = crate::search::find_ascii_byte_ci(prefix, i, first, first_alpha)?;
        if verify_needle(haystack, next, needle) {
            return Some(next);
        }
        i = next + 1;
    }
    None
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
    fn a_pattern_with_wildcards_takes_whole_names_and_plain_text_any_part() {
        let takes = |pattern: &str, name: &str| {
            NameFilter::whole_name(pattern).is_some_and(|f| f.matches(name.as_bytes()))
        };
        assert!(takes("*.jpg", "Beach.JPG"));
        assert!(!takes("*.jpg", "beach.jpg.part"));
        assert!(takes("img_??.png", "IMG_07.png"));
        assert!(!takes("img_??.png", "img_123.png"));
        assert!(!takes("a*", "banana"));
        assert!(takes("nan", "banana"));
        // Beyond ASCII, in the pattern and in the name.
        assert!(takes("été*", "ÉTÉ 2026.txt"));
        assert!(!takes("été*", "un été"));
        assert!(takes("?.txt", "é.txt"));
        assert!(NameFilter::whole_name("").is_none());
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

    #[test]
    fn unicode_ascii_folding_guard_is_exhaustive() {
        // Exhaustively verify over all Unicode scalar values that only
        // characters guarded by `may_contain_ascii_folding_utf8` and
        // `contains_i_or_k` can lowercase from non-ASCII into ASCII.
        for ch in '\u{80}'..=char::MAX {
            for low in ch.to_lowercase() {
                if low.is_ascii() {
                    let mut buf = [0u8; 4];
                    let encoded = ch.encode_utf8(&mut buf).as_bytes();
                    assert!(
                        may_contain_ascii_folding_utf8(encoded),
                        "unguarded non-ASCII char U+{:04X} lowercases to ASCII {low:?}",
                        ch as u32
                    );
                    assert!(
                        matches!(low, 'i' | 'k'),
                        "unexpected ASCII fold target {low:?} from U+{:04X}",
                        ch as u32
                    );
                }
            }
        }
        assert!(matches("i*b", "İSTANBUL"));
        assert!(matches("10k", "10K"));
    }

    #[test]
    fn swar_adjacent_borrow_byte_never_false_matches() {
        // 'a' (0x61) followed by '`' (0x60) creates a 0x00 -> 0x01 lane pair
        // in Mycroft zero-byte SWAR; verify no false positive or missed match
        // across short (<8), medium (8..=16) and long (>16) search spans.
        assert!(!matches("ab", "a`xxxxxxx"));
        assert!(!matches("ab", "xxxxa`xxxxxxxxxxxx"));
        assert!(matches("ab", "a`xxxxxxabxx"));
        assert!(matches("ab", "xxxxa`xxxxxxxxxxABxx"));
        assert!(!matches("a", "`````````"));
        assert!(matches("a", "````````A"));
    }

    #[test]
    fn swar_handles_double_borrow_pairs_across_all_spans() {
        // First byte 'b' (0x62) next to 'a' (0x61) produces a 0x00 -> 0x01 borrow
        // pair in the first-byte mask, while last byte 'd' (0x64) next to 'c'
        // (0x63) produces a simultaneous borrow pair in the last-byte mask.
        for (needle, hay, want) in [
            // n = 1
            ("b", "a", false),
            ("b", "ab", true),
            ("b", "aaaaaaa", false),
            ("b", "aaaaaab", true),
            ("b", "aaaaaaaaaaaaaaaaB", true),
            // n = 2 across <8, 8..=16, >16 (aligned & unaligned tail)
            ("bd", "ac", false),
            ("bd", "ab_cd", false),
            ("bd", "abcd", false),
            ("bd", "bD", true),
            ("bd", "aB__cD", false),
            ("bd", "ab____cd__Bd", true),
            ("bd", "ab_____cd", false),
            ("bd", "____________ab_cd____________", false),
            ("bd", "____________ab_cd__________bd", true),
            ("bd", "_____________ab_cd___________", false),
            ("bd", "_____________ab_cd__________Bd", true),
            // n = 3 across all spans
            ("bxd", "a_c", false),
            ("bxd", "ab_cd", false),
            ("bxd", "bYd", false),
            ("bxd", "a_c_bXd", true),
            ("bxd", "______ab__cd_____", false),
            ("bxd", "______ab__cd___bxd", true),
            ("bxd", "___________ab_y_cd___________", false),
            ("bxd", "___________ab_y_cd_________Bxd", true),
            // n = 6 across <8, 8..=16, >16
            ("b1234d", "ab123cd", false),
            ("b1234d", "xxab1234cdxx", false),
            ("b1234d", "xxab1234cdB1234D", true),
            ("b1234d", "____________ab1234cd____________", false),
            ("b1234d", "____________ab1234cd________b1234d", true),
            // n = 10 across <8, 8..=16, >16
            ("b12345678d", "ab12345678cd", false),
            ("b12345678d", "b12345678D", true),
            ("b12345678d", "______ab12345678cd______", false),
            ("b12345678d", "______ab12345678cd_b12345678d", true),
            ("b12345678d", "____________ab12345678cd____________", false),
            (
                "b12345678d",
                "____________ab12345678cd_______B12345678D",
                true,
            ),
        ] {
            assert_eq!(
                matches(needle, hay),
                want,
                "needle={needle:?} hay={hay:?} (len={})",
                hay.len()
            );
        }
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
