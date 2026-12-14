//! Fuzzy ranking for the command palette, independent of its views and actions.

use std::collections::BinaryHeap;

const LO_BYTES: u64 = 0x0101_0101_0101_0101;
const HI_BYTES: u64 = 0x8080_8080_8080_8080;
const CASE_MASK: u64 = 0x2020_2020_2020_2020;

/// Whether every byte in valid UTF-8 `bytes` belongs to ASCII (`U+0000..=U+007F`)
/// or Latin-1 Supplement (`U+0080..=U+00FF`).
///
/// In valid UTF-8, continuation bytes are `0x80..=0xBF`, `0xC0..=0xC1` never
/// appear, Latin-1 lead bytes are `0xC2..=0xC3`, and every code point above
/// `U+00FF` begins with a lead byte `>= 0xC4`. Uses 8-byte SWAR fast path for
/// pure-ASCII words.
#[inline]
fn is_ascii_or_latin1(bytes: &[u8]) -> bool {
    let (chunks, remainder) = bytes.as_chunks::<8>();
    for &chunk in chunks {
        let word = u64::from_ne_bytes(chunk);
        if (word & HI_BYTES) != 0 && chunk.iter().any(|&b| b > 0xC3) {
            return false;
        }
    }
    remainder.iter().all(|&b| b <= 0xC3)
}

/// Counts UTF-8 continuation bytes (`0x80..=0xBF`) in `bytes` using 8-byte SWAR.
/// For any byte `b`, bit 7 of `(b & !(b << 1)) & 0x80` is set iff `(b & 0xC0) == 0x80`.
#[inline]
fn count_continuations(bytes: &[u8]) -> usize {
    let mut count = 0usize;
    let (chunks, remainder) = bytes.as_chunks::<8>();
    for &chunk in chunks {
        let word = u64::from_ne_bytes(chunk);
        if (word & HI_BYTES) != 0 {
            let cont = (word & !(word << 1)) & HI_BYTES;
            count += cont.count_ones() as usize;
        }
    }
    for &b in remainder {
        count += usize::from((b & 0xC0) == 0x80);
    }
    count
}

/// Finds the first index `>= from` in `bytes` matching exact byte `needle` using 8-byte SWAR.
#[inline]
fn find_byte_swar(bytes: &[u8], from: usize, needle: u8) -> Option<usize> {
    let slice = &bytes[from..];
    let splat = u64::from(needle) * LO_BYTES;
    let mut offset = 0usize;
    let (chunks, remainder) = slice.as_chunks::<8>();
    for &chunk in chunks {
        let word = u64::from_le_bytes(chunk);
        let v = word ^ splat;
        let zero = v.wrapping_sub(LO_BYTES) & !v & HI_BYTES;
        if zero != 0 {
            return Some(from + offset + (zero.trailing_zeros() >> 3) as usize);
        }
        offset += 8;
    }
    remainder
        .iter()
        .position(|&b| b == needle)
        .map(|p| from + offset + p)
}

/// Finds the first index `>= from` in `bytes` matching ASCII lowercase letter
/// `needle_lo` (`b'a'..=b'z'`) ignoring ASCII case, using 8-byte SWAR.
#[inline]
fn find_alpha_ci_swar(bytes: &[u8], from: usize, needle_lo: u8) -> Option<usize> {
    let slice = &bytes[from..];
    let splat = u64::from(needle_lo) * LO_BYTES;
    let mut offset = 0usize;
    let (chunks, remainder) = slice.as_chunks::<8>();
    for &chunk in chunks {
        let word = u64::from_le_bytes(chunk);
        let v = (word | CASE_MASK) ^ splat;
        let zero = v.wrapping_sub(LO_BYTES) & !v & HI_BYTES;
        if zero != 0 {
            return Some(from + offset + (zero.trailing_zeros() >> 3) as usize);
        }
        offset += 8;
    }
    remainder
        .iter()
        .position(|&b| (b | 0x20) == needle_lo)
        .map(|p| from + offset + p)
}

/// Lowercases the byte at `bytes[i]` assuming `bytes` is valid ASCII+Latin-1 UTF-8.
/// For Latin-1 continuation bytes preceded by `0xC3`, maps `0x80..=0x96` and
/// `0x98..=0x9E` to lowercase (`b + 0x20`).
#[inline]
fn latin1_lower_byte(bytes: &[u8], i: usize) -> u8 {
    let b = bytes[i];
    if b < 0x80 {
        b.to_ascii_lowercase()
    } else if i > 0 && bytes[i - 1] == 0xC3 && (matches!(b, 0x80..=0x96 | 0x98..=0x9E)) {
        b | 0x20
    } else {
        b
    }
}

/// Checks if `haystack[start..start + needle.len()]` matches lowercased ASCII+Latin-1
/// `needle`, assuming `haystack` is valid ASCII+Latin-1 UTF-8 and `start` is a char boundary.
#[inline]
fn eq_latin1_ignore_case(haystack: &[u8], start: usize, needle: &[u8]) -> bool {
    let slice = &haystack[start..start + needle.len()];
    for (idx, (&h, &n)) in slice.iter().zip(needle.iter()).enumerate() {
        if h == n {
            continue;
        }
        if h < 0x80 {
            if h.to_ascii_lowercase() != n {
                return false;
            }
        } else if idx > 0 && slice[idx - 1] == 0xC3 && matches!(h, 0x80..=0x96 | 0x98..=0x9E) {
            if (h | 0x20) != n {
                return false;
            }
        } else {
            return false;
        }
    }
    true
}

/// Finds the first index `>= from` in `bytes` matching lowercased ASCII byte `needle_lo`.
#[inline]
pub(crate) fn find_ascii_byte_ci(
    bytes: &[u8],
    from: usize,
    needle_lo: u8,
    is_alpha: bool,
) -> Option<usize> {
    if is_alpha {
        find_alpha_ci_swar(bytes, from, needle_lo)
    } else {
        find_byte_swar(bytes, from, needle_lo)
    }
}

/// A query normalised once and reused across all candidates.
#[derive(Debug, Clone)]
pub struct SearchQuery {
    text: String,
    ascii: bool,
    latin1: bool,
    has_i_or_k: bool,
    first_alpha: bool,
    last_alpha: bool,
}

/// A match's rank. Smaller values are better; equal values keep input order.
/// Exact names precede prefixes, word substrings, other substrings and subsequences.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct MatchScore {
    kind: u8,
    gaps: usize,
    start: usize,
    length: usize,
}

impl SearchQuery {
    /// Trims surrounding whitespace and matches without regard to case.
    /// Unicode lowercasing is supported; accents are not stripped.
    pub fn new(text: &str) -> Self {
        let text = text.trim().to_lowercase();
        let bytes = text.as_bytes();
        let ascii = text.is_ascii();
        let latin1 = ascii || is_ascii_or_latin1(bytes);
        let has_i_or_k = ascii && bytes.iter().any(|&b| b == b'i' || b == b'k');
        let first_alpha = bytes.first().is_some_and(u8::is_ascii_lowercase);
        let last_alpha = bytes.last().is_some_and(u8::is_ascii_lowercase);
        Self {
            text,
            ascii,
            latin1,
            has_i_or_k,
            first_alpha,
            last_alpha,
        }
    }

    /// Scores one display label. An empty query matches every label equally.
    /// Matching is linear in the candidate for subsequences and uses no matrix.
    pub fn score(&self, candidate: &str) -> Option<MatchScore> {
        let mut scratch = String::new();
        self.score_with_scratch(candidate, &mut scratch, 4)
    }

    /// Scores one label, skipping subsequence matching when `max_kind < 4` and
    /// reusing `scratch` if full Unicode lowercasing is needed.
    fn score_with_scratch(
        &self,
        candidate: &str,
        scratch: &mut String,
        max_kind: u8,
    ) -> Option<MatchScore> {
        if self.text.is_empty() {
            return Some(MatchScore {
                kind: 0,
                gaps: 0,
                start: 0,
                length: 0,
            });
        }
        let bytes = candidate.as_bytes();
        if self.ascii {
            // When the ASCII query contains neither 'i' nor 'k', no non-ASCII
            // character can ever lowercase to any query byte, so we can skip
            // the Latin-1 check completely on non-matching candidates.
            if !self.has_i_or_k {
                let first_pos =
                    find_ascii_byte_ci(bytes, 0, self.text.as_bytes()[0], self.first_alpha)?;
                if is_ascii_or_latin1(bytes) {
                    return self.score_ascii_query_from(candidate, first_pos, max_kind);
                }
                return self.score_unicode(candidate, scratch, max_kind);
            }
            if is_ascii_or_latin1(bytes) {
                let first_pos =
                    find_ascii_byte_ci(bytes, 0, self.text.as_bytes()[0], self.first_alpha)?;
                return self.score_ascii_query_from(candidate, first_pos, max_kind);
            }
            return self.score_unicode(candidate, scratch, max_kind);
        }
        if self.latin1 && is_ascii_or_latin1(bytes) {
            return self.score_latin1(candidate, max_kind);
        }
        self.score_unicode(candidate, scratch, max_kind)
    }

    /// Zero-allocation fast path when query is ASCII and candidate is ASCII or Latin-1,
    /// given the first occurrence `first_pos` of `needle[0]`.
    fn score_ascii_query_from(
        &self,
        candidate: &str,
        first_pos: usize,
        max_kind: u8,
    ) -> Option<MatchScore> {
        let bytes = candidate.as_bytes();
        let needle = self.text.as_bytes();
        let length = bytes.len();
        let n = needle.len();
        let first_lo = needle[0];

        if length >= n && first_pos <= length - n {
            let last_idx = n - 1;
            let last_lo = needle[last_idx];
            let mut i = first_pos;
            let limit = length - n;
            let mut found = None;
            if n == 1 {
                found = Some(first_pos);
            } else {
                loop {
                    let tail = bytes[i + last_idx];
                    let tail_ok = if self.last_alpha {
                        (tail | 0x20) == last_lo
                    } else {
                        tail == last_lo
                    };
                    if tail_ok && bytes[i..i + n].eq_ignore_ascii_case(needle) {
                        found = Some(i);
                        break;
                    }
                    if i >= limit {
                        break;
                    }
                    let Some(next) = find_ascii_byte_ci(bytes, i + 1, first_lo, self.first_alpha)
                    else {
                        break;
                    };
                    if next > limit {
                        break;
                    }
                    i = next;
                }
            }
            if let Some(start) = found {
                let kind = substring_kind(candidate, bytes, start, n, length);
                return Some(MatchScore {
                    kind,
                    gaps: 0,
                    start,
                    length,
                });
            }
        }

        if max_kind < 4 {
            return None;
        }

        // Subsequence match starting from `first_pos` (already matched `needle[0]`).
        // Jump directly to each subsequent query byte; only count UTF-8
        // continuation bytes if the entire subsequence matches.
        let mut pos = first_pos;
        for &want in &needle[1..] {
            pos = find_ascii_byte_ci(bytes, pos + 1, want, want.is_ascii_lowercase())?;
        }
        let start = first_pos - count_continuations(&bytes[..first_pos]);
        let end_char = start + (pos - first_pos) - count_continuations(&bytes[first_pos..pos]);
        Some(MatchScore {
            kind: 4,
            gaps: end_char - start + 1 - n,
            start,
            length,
        })
    }

    /// Zero-allocation fast path when both query and candidate are ASCII+Latin-1
    /// (with at least one Latin-1 character in the query).
    fn score_latin1(&self, candidate: &str, max_kind: u8) -> Option<MatchScore> {
        let bytes = candidate.as_bytes();
        let needle = self.text.as_bytes();
        let length = bytes.len();
        let n = needle.len();
        let first_b = needle[0];

        // Substring search directly on UTF-8 bytes.
        if length >= n {
            let limit = length - n;
            let mut i = 0;
            while i <= limit {
                if first_b < 0x80 {
                    let Some(next) = find_ascii_byte_ci(bytes, i, first_b, self.first_alpha) else {
                        break;
                    };
                    if next > limit {
                        break;
                    }
                    i = next;
                } else {
                    // Lead byte of Latin-1 char is always exact (0xC2 or 0xC3).
                    let Some(next) = find_byte_swar(bytes, i, first_b) else {
                        break;
                    };
                    if next > limit {
                        break;
                    }
                    i = next;
                }
                if eq_latin1_ignore_case(bytes, i, needle) {
                    let kind = substring_kind(candidate, bytes, i, n, length);
                    return Some(MatchScore {
                        kind,
                        gaps: 0,
                        start: i,
                        length,
                    });
                }
                i += 1;
            }
        }

        if max_kind < 4 {
            return None;
        }

        // Subsequence match on ASCII+Latin-1 bytes without heap allocation.
        let mut qi = 0usize;
        let mut char_idx = 0usize;
        let mut first = None;
        let mut matched_chars = 0usize;
        let mut i = 0usize;
        while i < length {
            let b = bytes[i];
            let step = if b < 0x80 { 1 } else { 2 };
            let q = needle[qi];
            let is_match = if step == 1 {
                q < 0x80 && b.to_ascii_lowercase() == q
            } else {
                q == b && needle[qi + 1] == latin1_lower_byte(bytes, i + 1)
            };
            if is_match {
                let start = *first.get_or_insert(char_idx);
                matched_chars += 1;
                qi += step;
                if qi == n {
                    return Some(MatchScore {
                        kind: 4,
                        gaps: char_idx - start + 1 - matched_chars,
                        start,
                        length,
                    });
                }
            }
            i += step;
            char_idx += 1;
        }
        None
    }

    /// General Unicode scoring path reusing `scratch` to avoid per-candidate heap churn.
    fn score_unicode(
        &self,
        candidate: &str,
        scratch: &mut String,
        max_kind: u8,
    ) -> Option<MatchScore> {
        scratch.clear();
        for ch in candidate.chars() {
            if ch.is_ascii() {
                scratch.push(ch.to_ascii_lowercase());
            } else {
                for lower in ch.to_lowercase() {
                    scratch.push(lower);
                }
            }
        }
        let length = scratch.len();
        if let Some(start) = scratch.find(&self.text) {
            let kind = if length == self.text.len() {
                0
            } else if start == 0 {
                1
            } else if scratch[..start]
                .chars()
                .next_back()
                .is_some_and(|ch| !ch.is_alphanumeric())
            {
                2
            } else {
                3
            };
            return Some(MatchScore {
                kind,
                gaps: 0,
                start,
                length,
            });
        }

        if max_kind < 4 {
            return None;
        }

        let mut query = self.text.chars().peekable();
        let mut first = None;
        let mut matched = 0;
        for (index, ch) in scratch.chars().enumerate() {
            if query.peek() == Some(&ch) {
                query.next();
                let start = *first.get_or_insert(index);
                matched += 1;
                if query.peek().is_none() {
                    return Some(MatchScore {
                        kind: 4,
                        gaps: index - start + 1 - matched,
                        start,
                        length,
                    });
                }
            }
        }
        None
    }

    /// Returns indices of the best matching labels, up to `limit`.
    /// Equal scores preserve candidate order, so callers can supply recency
    /// or category order without embedding UI concerns in the matcher.
    pub fn rank<'a>(
        &self,
        candidates: impl IntoIterator<Item = &'a str>,
        limit: usize,
    ) -> Vec<usize> {
        if limit == 0 {
            return Vec::new();
        }
        if self.text.is_empty() {
            return (0..candidates.into_iter().take(limit).count()).collect();
        }
        let mut scratch = String::new();
        // Use a bounded max-heap when `limit` is small so we never collect or
        // sort all 10,000 candidates, and can skip subsequence fallback once
        // `limit` substring matches are already found.
        if limit <= 4096 {
            let mut heap: BinaryHeap<(MatchScore, usize)> = BinaryHeap::with_capacity(limit + 1);
            let mut cutoff: Option<MatchScore> = None;
            for (index, text) in candidates.into_iter().enumerate() {
                let max_kind = cutoff.map_or(4, |c| c.kind);
                let Some(score) = self.score_with_scratch(text, &mut scratch, max_kind) else {
                    continue;
                };
                if let Some(best_worst) = cutoff {
                    // Since `index` is strictly increasing, equal scores always lose
                    // to entries already in the heap.
                    if score >= best_worst {
                        continue;
                    }
                    heap.pop();
                    heap.push((score, index));
                    cutoff = heap.peek().map(|&(s, _)| s);
                } else {
                    heap.push((score, index));
                    if heap.len() == limit {
                        cutoff = heap.peek().map(|&(s, _)| s);
                    }
                }
            }
            return heap
                .into_sorted_vec()
                .into_iter()
                .map(|(_, index)| index)
                .collect();
        }
        let mut matches: Vec<_> = candidates
            .into_iter()
            .enumerate()
            .filter_map(|(index, text)| {
                self.score_with_scratch(text, &mut scratch, 4)
                    .map(|score| (score, index))
            })
            .collect();
        if matches.len() > limit {
            matches.select_nth_unstable(limit);
            matches.truncate(limit);
        }
        matches.sort_unstable();
        matches.into_iter().map(|(_, index)| index).collect()
    }
}

#[inline]
fn substring_kind(candidate: &str, bytes: &[u8], start: usize, n: usize, length: usize) -> u8 {
    if length == n {
        0
    } else if start == 0 {
        1
    } else {
        let prev = bytes[start - 1];
        let is_boundary = if prev < 0x80 {
            !prev.is_ascii_alphanumeric()
        } else {
            candidate[..start]
                .chars()
                .next_back()
                .is_some_and(|ch| !ch.is_alphanumeric())
        };
        if is_boundary { 2 } else { 3 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_exact_prefix_word_substring_and_subsequence_in_that_order() {
        let labels = [
            "r-e-n-a-m-e",
            "prerename",
            "Batch rename",
            "Rename file",
            "Rename",
        ];
        assert_eq!(SearchQuery::new("rename").rank(labels, 10), [4, 3, 2, 1, 0]);
    }

    #[test]
    fn matches_unicode_case_and_ignores_surrounding_query_whitespace() {
        assert_eq!(
            SearchQuery::new("  ÉTÉ  ").rank(["notes", "Été", "été photos"], 10),
            [1, 2]
        );
    }

    #[test]
    fn requires_every_character_in_order_including_repeated_characters() {
        assert_eq!(
            SearchQuery::new("bkk").rank(["bk", "kkb", "bookkeeper"], 10),
            [2]
        );
    }

    #[test]
    fn prefers_a_compact_subsequence_to_a_scattered_one() {
        assert_eq!(
            SearchQuery::new("abc").rank(["a--b--c", "a-bc very long label"], 10),
            [1, 0]
        );
    }

    #[test]
    fn preserves_input_order_for_ties_and_empty_queries() {
        assert_eq!(SearchQuery::new(" ").rank(["Z", "A", "B"], 2), [0, 1]);
        assert_eq!(SearchQuery::new("a").rank(["Alpha", "Apple"], 2), [0, 1]);
    }

    #[test]
    fn excludes_nonmatches_and_honours_the_result_limit() {
        assert_eq!(
            SearchQuery::new("file").rank(["File", "Folder", "Files"], 1),
            [0]
        );
        assert!(SearchQuery::new("absent").rank([""], 5).is_empty());
        assert!(SearchQuery::new("").rank(["anything"], 0).is_empty());
    }

    #[test]
    fn latin1_fast_path_invariants_hold_exhaustively() {
        for cp in 0u32..=0xFF {
            let ch = char::from_u32(cp).unwrap_or('\0');
            let mut orig_buf = [0u8; 4];
            let orig = ch.encode_utf8(&mut orig_buf);
            assert!(is_ascii_or_latin1(orig.as_bytes()));
            let lower: String = ch.to_lowercase().collect();
            assert_eq!(
                lower.len(),
                orig.len(),
                "byte length changed for U+{cp:04X}"
            );
            assert_eq!(
                lower.chars().count(),
                1,
                "char count changed for U+{cp:04X}"
            );
            let low_ch = lower.chars().next().unwrap_or('\0');
            assert_eq!(
                ch.is_alphanumeric(),
                low_ch.is_alphanumeric(),
                "alphanumeric changed for U+{cp:04X}"
            );
            let orig_bytes = orig.as_bytes();
            let low_bytes = lower.as_bytes();
            for (i, &expected) in low_bytes.iter().enumerate() {
                assert_eq!(
                    latin1_lower_byte(orig_bytes, i),
                    expected,
                    "byte {i} mismatch for U+{cp:04X}"
                );
            }
        }
        // Special Unicode cases (Turkish İ, Kelvin K, sharp S ẞ) must bypass Latin-1 fast path
        // and still match the reference scorer identically.
        for (q, c) in [
            ("i", "İSTANBUL"),
            ("k", "10K"),
            ("ss", "GROẞ"),
            ("été", "É×É"),
            ("×", "A×B"),
            ("ø", "Øresund"),
        ] {
            assert_eq!(
                SearchQuery::new(q).score(c),
                reference_score(q, c),
                "{q:?} vs {c:?}"
            );
        }
    }

    fn reference_score(query: &str, candidate: &str) -> Option<MatchScore> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return Some(MatchScore {
                kind: 0,
                gaps: 0,
                start: 0,
                length: 0,
            });
        }
        let candidate = candidate.to_lowercase();
        let length = candidate.len();
        if let Some(start) = candidate.find(&query) {
            let kind = if candidate == query {
                0
            } else if start == 0 {
                1
            } else if candidate[..start]
                .chars()
                .next_back()
                .is_some_and(|ch| !ch.is_alphanumeric())
            {
                2
            } else {
                3
            };
            return Some(MatchScore {
                kind,
                gaps: 0,
                start,
                length,
            });
        }
        let mut q = query.chars().peekable();
        let mut first = None;
        let mut matched = 0;
        for (index, ch) in candidate.chars().enumerate() {
            if q.peek() == Some(&ch) {
                q.next();
                let start = *first.get_or_insert(index);
                matched += 1;
                if q.peek().is_none() {
                    return Some(MatchScore {
                        kind: 4,
                        gaps: index - start + 1 - matched,
                        start,
                        length,
                    });
                }
            }
        }
        None
    }

    proptest::proptest! {
        #[test]
        fn fast_ascii_score_and_partial_select_rank_match_reference(
            query in "[a-zA-Z0-9 /._-]{0,8}|[a-zA-ZéÉ ]{1,6}",
            candidates in proptest::collection::vec("[a-zA-Z0-9 /._-]{0,20}|[a-zA-ZéÉ0-9 /._-]{0,16}", 0..40),
            limit in 0usize..15,
        ) {
            let compiled = SearchQuery::new(&query);
            for c in &candidates {
                proptest::prop_assert_eq!(compiled.score(c), reference_score(&query, c));
            }
            let actual = compiled.rank(candidates.iter().map(String::as_str), limit);
            let mut expected: Vec<_> = candidates
                .iter()
                .enumerate()
                .filter_map(|(i, c)| reference_score(&query, c).map(|s| (s, i)))
                .collect();
            expected.sort();
            expected.truncate(limit);
            let expected: Vec<usize> = expected.into_iter().map(|(_, i)| i).collect();
            proptest::prop_assert_eq!(actual, expected);
        }
    }
}
