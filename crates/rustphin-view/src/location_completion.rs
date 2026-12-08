//! The local folder and filename prefix a typed location asks to complete.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use rustphin_platform::uri::{file_uri, path_from_uri, percent_decode, percent_encode};

use crate::pane::{Typed, interpret_typed};

/// A folder suggestion and the exact location it puts in the field.
pub struct Suggestion {
    /// The folder name to display in the suggestion list.
    pub label: String,
    /// The completed text to put back in the field.
    pub input: String,
    /// The exact path to open when this suggestion is chosen.
    pub path: PathBuf,
}

/// The part of the field before the last slash and the prefix being completed.
pub struct Query {
    /// Directory to read off the UI thread.
    pub parent: PathBuf,
    /// Beginning of a child folder's name, as filesystem bytes.
    pub prefix: Vec<u8>,
    written_parent: String,
    uri: bool,
}

impl Query {
    /// Resolves the typed directory against the pane or home. Addresses for
    /// other providers are left to the normal submit action.
    pub fn new(typed: &str, base: &Path, home: Option<&Path>) -> Option<Self> {
        let typed = typed.trim_start();
        if typed.is_empty() || typed == "~" {
            return None;
        }
        let (written_parent, prefix) = typed
            .rfind('/')
            .map_or(("", typed), |slash| typed.split_at(slash + 1));
        let uri = typed.starts_with("file:") || typed.starts_with("FILE:");
        let parent = if uri {
            path_from_uri(written_parent.as_bytes())?
        } else {
            if !matches!(interpret_typed(typed, base, home), Typed::Folder(_)) {
                return None;
            }
            match interpret_typed(written_parent, base, home) {
                Typed::Nothing => base.to_owned(),
                Typed::Folder(parent) => parent,
                _ => return None,
            }
        };
        parent.is_absolute().then(|| Self {
            parent,
            prefix: if uri {
                percent_decode(prefix.as_bytes())
            } else {
                prefix.as_bytes().to_vec()
            },
            written_parent: written_parent.to_owned(),
            uri,
        })
    }

    /// Keeps the spelling of the typed parent when possible. A local URI
    /// lets the text field represent bytes or syntax it cannot enter literally.
    pub fn suggestion(&self, name: OsString) -> Suggestion {
        let path = self.parent.join(&name);
        let literal = name
            .to_str()
            .filter(|name| !name.chars().any(char::is_control));
        let label = literal.map_or_else(|| percent_encode(name.as_encoded_bytes()), str::to_owned);
        let input = match literal {
            Some(name)
                if !self.uri
                    && !(self.written_parent.is_empty()
                        && name.starts_with(char::is_whitespace))
                    && !name.contains(':') =>
            {
                format!("{}{name}/", self.written_parent)
            }
            _ => format!("{}/", file_uri(&path)),
        };
        Suggestion { label, input, path }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn home_completion_keeps_the_tilde_and_opens_the_home_child() {
        let base = Path::new("/elsewhere");
        let home = Path::new("/user");
        let query = Query::new("~/Documents/Rep", base, Some(home)).unwrap();
        assert_eq!(query.parent, home.join("Documents"));
        assert_eq!(query.prefix, b"Rep");
        let suggestion = query.suggestion("Reports".into());
        assert_eq!(suggestion.input, "~/Documents/Reports/");
        assert_eq!(
            interpret_typed(&suggestion.input, base, Some(home)),
            Typed::Folder(home.join("Documents/Reports"))
        );
    }
}
