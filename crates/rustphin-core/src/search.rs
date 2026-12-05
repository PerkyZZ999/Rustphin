//! Fuzzy ranking for the command palette, independent of its views and actions.

/// A query normalised once and reused across all candidates.
#[derive(Debug, Clone)]
pub struct SearchQuery {
    text: String,
    ascii: bool,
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
        let ascii = text.is_ascii();
        Self { text, ascii }
    }

    /// Scores one display label. An empty query matches every label equally.
    /// Matching is linear in the candidate for subsequences and uses no matrix.
    pub fn score(&self, candidate: &str) -> Option<MatchScore> {
        if self.text.is_empty() {
            return Some(MatchScore {
                kind: 0,
                gaps: 0,
                start: 0,
                length: 0,
            });
        }
        if self.ascii && candidate.is_ascii() {
            return self.score_ascii(candidate.as_bytes());
        }
        let candidate = candidate.to_lowercase();
        let length = candidate.len();
        if let Some(start) = candidate.find(&self.text) {
            let kind = if candidate == self.text {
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

        let mut query = self.text.chars().peekable();
        let mut first = None;
        let mut matched = 0;
        for (index, ch) in candidate.chars().enumerate() {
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

    /// Zero-allocation scoring fast path when both query and candidate are ASCII.
    fn score_ascii(&self, candidate: &[u8]) -> Option<MatchScore> {
        let needle = self.text.as_bytes();
        let length = candidate.len();
        let n = needle.len();
        if length >= n {
            let first = needle[0];
            let first_upper = first.to_ascii_uppercase();
            let mut found = None;
            for i in 0..=length - n {
                let b = candidate[i];
                if (b == first || b == first_upper)
                    && candidate[i..i + n].eq_ignore_ascii_case(needle)
                {
                    found = Some(i);
                    break;
                }
            }
            if let Some(start) = found {
                let kind = if length == n {
                    0
                } else if start == 0 {
                    1
                } else if !candidate[start - 1].is_ascii_alphanumeric() {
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
        }

        let mut qi = 0;
        let mut first = None;
        for (index, &b) in candidate.iter().enumerate() {
            if b.to_ascii_lowercase() == needle[qi] {
                let start = *first.get_or_insert(index);
                qi += 1;
                if qi == n {
                    return Some(MatchScore {
                        kind: 4,
                        gaps: index - start + 1 - qi,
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
        let mut matches: Vec<_> = candidates
            .into_iter()
            .enumerate()
            .filter_map(|(index, text)| self.score(text).map(|score| (score, index)))
            .collect();
        if matches.len() > limit {
            matches.select_nth_unstable(limit);
            matches.truncate(limit);
        }
        matches.sort_unstable();
        matches.into_iter().map(|(_, index)| index).collect()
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
