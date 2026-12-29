//! What the dialog for tags, rating and comment does (I-05), for one entry
//! or for several together. Only what the user changed is written.

use std::path::PathBuf;

use rustphin_core::ops::Request;
use rustphin_platform::marks::{COMMENT, Marks, RATING, TAGS, tags};

use crate::{
    format::{count, plural},
    operations::folder_name,
};

/// The choices of the rating, from none to 5 stars.
pub const STARS: [&str; 6] = ["None", "1", "2", "3", "4", "5"];

/// The dialog's state.
#[derive(Debug, Clone)]
pub struct EditMarks {
    entries: Vec<(PathBuf, Marks)>,
    /// The tags as typed.
    pub tags: String,
    /// The comment as typed.
    pub comment: String,
    /// The stars chosen here.
    stars: Option<u8>,
}

impl EditMarks {
    /// The dialog for `entries`, with what is noted on each.
    pub fn new(entries: Vec<(PathBuf, Marks)>) -> Self {
        let mut state = Self {
            entries,
            tags: String::new(),
            comment: String::new(),
            stars: None,
        };
        state.tags = state.shared(Marks::tags_text).unwrap_or_default();
        state.comment = state
            .shared(|marks| marks.comment.clone())
            .unwrap_or_default();
        state
    }

    /// What `of` gives for every entry, unless they differ.
    fn shared<T: PartialEq>(&self, of: impl Fn(&Marks) -> T) -> Option<T> {
        let first = self.entries.first().map(|(_, marks)| of(marks))?;
        let same = self.entries.iter().all(|(_, marks)| of(marks) == first);
        same.then_some(first)
    }

    /// Whether the entries have different tags, and different comments.
    pub fn differ(&self) -> (bool, bool) {
        (
            self.shared(Marks::tags_text).is_none(),
            self.shared(|marks| marks.comment.clone()).is_none(),
        )
    }

    /// The number of the rating's choice; `None` while the entries differ.
    /// Half a star, which KDE knows, counts as a whole one.
    pub fn stars(&self) -> Option<usize> {
        self.stars
            .or_else(|| self.shared(|marks| marks.rating.div_ceil(2)))
            .map(usize::from)
    }

    /// Chooses the rating numbered `at`.
    pub fn choose_stars(&mut self, at: usize) {
        self.stars = u8::try_from(at).ok().filter(|stars| *stars <= 5);
    }

    /// "Tags of “a.txt”".
    pub fn title(&self) -> String {
        match self.entries.as_slice() {
            [(path, _)] => format!("Tags of {}", folder_name(path)),
            many => format!(
                "Tags of {} {}",
                count(many.len()),
                plural(many.len(), "item", "items")
            ),
        }
    }

    /// The change, when there is one.
    pub fn request(&self) -> Option<Request> {
        let mut values: Vec<(&'static str, Option<Vec<u8>>)> = Vec::new();
        let text = |text: String| (!text.is_empty()).then(|| text.into_bytes());
        let tags = tags(&self.tags).join(",");
        if tags != self.shared(Marks::tags_text).unwrap_or_default() {
            values.push((TAGS, text(tags)));
        }
        let before = self.shared(|marks| marks.rating.div_ceil(2));
        if let Some(stars) = self.stars.filter(|stars| Some(*stars) != before) {
            let rating = (stars > 0).then(|| (stars * 2).to_string().into_bytes());
            values.push((RATING, rating));
        }
        let comment = self.comment.trim().to_owned();
        if comment
            != self
                .shared(|marks| marks.comment.trim().to_owned())
                .unwrap_or_default()
        {
            values.push((COMMENT, text(comment)));
        }
        (!values.is_empty()).then(|| Request::SetAttributes {
            paths: self.entries.iter().map(|(path, _)| path.clone()).collect(),
            values,
        })
    }
}

/// What the Tags column says of an entry: its stars, as a number, and tags.
pub fn cell(marks: &Marks) -> (Option<u8>, String) {
    (
        (marks.rating > 0).then(|| marks.rating.div_ceil(2)),
        marks.tags.join(", "),
    )
}

trait TagsText {
    fn tags_text(&self) -> String;
}

impl TagsText for Marks {
    fn tags_text(&self) -> String {
        self.tags.join(",")
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn marks(tags: &[&str], rating: u8, comment: &str) -> Marks {
        Marks {
            tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
            rating,
            comment: comment.to_owned(),
        }
    }

    fn values(state: &EditMarks) -> Vec<(&'static str, Option<Vec<u8>>)> {
        match state.request() {
            Some(Request::SetAttributes { values, .. }) => values,
            None => Vec::new(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn only_what_changed_is_written() {
        let mut state = EditMarks::new(vec![("/a".into(), marks(&["sea"], 7, "Boat"))]);
        assert_eq!((state.tags.as_str(), state.stars()), ("sea", Some(4)));
        assert!(state.request().is_none());
        state.choose_stars(4);
        assert!(state.request().is_none(), "3.5 stars stay as KDE has them");
        state.tags = "sea, holiday,, sea ".to_owned();
        assert_eq!(values(&state), [(TAGS, Some(b"sea,holiday".to_vec()))]);
        state.tags.clear();
        state.choose_stars(0);
        state.comment = "  ".to_owned();
        assert_eq!(
            values(&state),
            [(TAGS, None), (RATING, None), (COMMENT, None)]
        );
    }

    #[test]
    fn several_entries_keep_what_differs_until_it_is_replaced() {
        let entries = vec![
            ("/a".into(), marks(&["sea"], 2, "same")),
            ("/b".into(), marks(&[], 4, "same")),
        ];
        let mut state = EditMarks::new(entries);
        assert_eq!(state.title(), "Tags of 2 items");
        assert_eq!(state.differ(), (true, false));
        assert_eq!((state.stars(), state.comment.as_str()), (None, "same"));
        assert!(state.request().is_none());
        state.choose_stars(5);
        assert_eq!(values(&state), [(RATING, Some(b"10".to_vec()))]);
    }
}
