//! The status of a recursive filename search, independent of the toolkit.

use rustphin_platform::filename_search::End;

/// Describes the query's progress or why it ended.
pub fn status(query: &str, count: usize, end: Option<End>) -> String {
    if query.trim().is_empty() {
        return "Type part of a name to search this folder and its subfolders.".to_owned();
    }
    match end {
        None if count == 0 => "Searching…".to_owned(),
        None => format!("Searching… {count} found"),
        Some(End::Complete) if count == 0 => {
            "No matching filenames. Try a different name.".to_owned()
        }
        Some(End::Complete) if count == 1 => "1 match".to_owned(),
        Some(End::Complete) => format!("{count} matches"),
        Some(End::Limited) => format!(
            "Showing the first {count} matches. Narrow the search for more specific results."
        ),
        Some(End::Partial) => format!("{count} found. Some folders could not be searched."),
        Some(End::Unsupported) => {
            "Choose an ordinary local folder to search its filenames.".to_owned()
        }
        Some(End::Unavailable) => {
            "This folder could not be searched. Reopen it or choose another folder.".to_owned()
        }
        Some(End::Cancelled) => "Search stopped.".to_owned(),
    }
}
