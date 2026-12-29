//! The cover picture of an EPUB book (I-23): a ZIP archive whose package
//! document names it. Read within limits, as anyone can make the file.

use std::{
    io::{self, Read as _},
    ops::ControlFlow,
    path::Path,
};

use rustphin_core::archive::{Format, Header, NoForeignReader, read_entries};

use crate::{file_read::open_regular, uri::percent_decode};

/// The most of a text in the book that is read.
const TEXT_BYTES: u64 = 1024 * 1024;
/// The largest cover, still compressed as a JPEG or a PNG.
const COVER_BYTES: u64 = 32 * 1024 * 1024;
/// The most package documents looked at; a book has 1.
const PACKAGES: usize = 4;

/// The cover of the book `file`, as the picture file that is in it. `None`
/// when it names none, or is no such book.
pub fn cover(file: &Path) -> Option<Vec<u8>> {
    let mut packages: Vec<(String, String)> = Vec::new();
    each(file, &mut |header, content| {
        if header.name.ends_with(b".opf") {
            let mut text = String::new();
            let name = String::from_utf8(header.name.clone());
            if let (Ok(name), Ok(_)) = (name, content.take(TEXT_BYTES).read_to_string(&mut text)) {
                packages.push((name, text));
            }
        }
        packages.len() < PACKAGES
    })?;
    let wanted = packages
        .iter()
        .find_map(|(name, text)| cover_name(name, text))?;
    let mut cover = None;
    each(file, &mut |header, content| {
        if header.name != wanted {
            return true;
        }
        let mut bytes = Vec::new();
        let read = content.take(COVER_BYTES + 1).read_to_end(&mut bytes);
        cover = (read.is_ok() && bytes.len() as u64 <= COVER_BYTES).then_some(bytes);
        false
    })?;
    cover
}

/// Calls `visit` for each entry of the ZIP archive until it gives false.
fn each(file: &Path, visit: &mut dyn FnMut(&Header, &mut dyn io::Read) -> bool) -> Option<()> {
    let source = Box::new(open_regular(file).ok()?);
    read_entries(
        Format::Zip,
        file,
        source,
        None,
        &NoForeignReader,
        &mut |_, _| ControlFlow::Continue(()),
        &mut |header, content| {
            Ok(if visit(header, content) {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            })
        },
    )
    .ok()
}

/// The name in the archive of the cover that the package document `text`,
/// called `package`, gives: EPUB 3's `cover-image`, else EPUB 2's `cover`.
pub fn cover_name(package: &str, text: &str) -> Option<Vec<u8>> {
    // Older books have a DOCTYPE. The parser itself bounds what entities make.
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let document = roxmltree::Document::parse_with_options(text, options).ok()?;
    let items = || {
        let named = |node: &roxmltree::Node<'_, '_>| node.tag_name().name() == "item";
        document.descendants().filter(named)
    };
    let by_property = items().find(|item| {
        let properties = item.attribute("properties").unwrap_or_default();
        properties
            .split_whitespace()
            .any(|word| word == "cover-image")
    });
    let item = by_property.or_else(|| {
        let meta = document.descendants().find(|node| {
            node.tag_name().name() == "meta" && node.attribute("name") == Some("cover")
        })?;
        let id = meta.attribute("content")?;
        let named = |by: &'static str| items().find(|item| item.attribute(by) == Some(id));
        // Some books give the file itself.
        named("id").or_else(|| named("href"))
    })?;
    // From the folder of the package document.
    let mut path: Vec<Vec<u8>> = package
        .split('/')
        .map(|part| part.as_bytes().to_vec())
        .collect();
    path.pop();
    for part in percent_decode(item.attribute("href")?.as_bytes()).split(|&byte| byte == b'/') {
        match part {
            b"" | b"." => {}
            b".." => {
                path.pop()?;
            }
            part => path.push(part.to_vec()),
        }
    }
    Some(path.join(&b'/'))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests {
    use rustphin_core::ops::{NoTrash, Request, run};

    use super::*;

    /// A controller for an operation that asks nothing.
    struct Quiet;

    impl rustphin_core::ops::Controller for Quiet {
        fn progress(&mut self, _: &rustphin_core::ops::Progress) {}
        fn cancelled(&self) -> bool {
            false
        }
        fn conflict(
            &mut self,
            conflict: &rustphin_core::ops::Conflict,
        ) -> rustphin_core::ops::Resolution {
            panic!("{conflict:?}")
        }
        fn failure(
            &mut self,
            failure: &rustphin_core::ops::Failure,
        ) -> rustphin_core::ops::Recovery {
            panic!("{failure:?}")
        }
    }

    /// A book in `dir` whose package document has `package` in it and whose
    /// cover is `cover`.
    pub(crate) fn book(dir: &Path, package: &str, cover: &[u8]) -> std::path::PathBuf {
        let inside = dir.join("inside/OEBPS");
        std::fs::create_dir_all(inside.join("my images")).unwrap();
        std::fs::write(
            inside.join("content.opf"),
            format!("<package>{package}</package>"),
        )
        .unwrap();
        std::fs::write(inside.join("my images/front.png"), cover).unwrap();
        let archive = dir.join("book.zip");
        let request = Request::Compress {
            sources: vec![inside],
            archive: archive.clone(),
            format: Format::Zip,
            level: rustphin_core::archive::Level::default(),
        };
        run(
            &rustphin_core::RealFs,
            &NoTrash,
            &NoForeignReader,
            &request,
            &mut Quiet,
        )
        .unwrap();
        archive
    }

    const EPUB_3: &str = "<manifest><item id='x' href='text.html'/>\
        <item id='c' properties='svg cover-image' href='my%20images/front.png'/></manifest>";

    #[test]
    fn both_ways_to_name_the_cover_are_understood() {
        let wanted = Some(b"OEBPS/my images/front.png".to_vec());
        let package = |inside: &str| format!("<package>{inside}</package>");
        assert_eq!(cover_name("OEBPS/content.opf", &package(EPUB_3)), wanted);
        let epub_2 = "<metadata><meta name='cover' content='c'/></metadata>\
            <manifest><item id='c' href='../OEBPS/./my images/front.png'/></manifest>";
        assert_eq!(cover_name("OEBPS/content.opf", &package(epub_2)), wanted);
        // Some books name the file instead of the item, some have a DOCTYPE.
        let by_file = "<meta name='cover' content='my images/front.png'/>\
            <item id='c' href='my images/front.png'/>";
        assert_eq!(cover_name("OEBPS/content.opf", &package(by_file)), wanted);
        let old = format!("<!DOCTYPE package PUBLIC 'a' 'b'>{}", package(epub_2));
        assert_eq!(cover_name("OEBPS/content.opf", &old), wanted);
        let outside = "<item properties='cover-image' href='../../etc/passwd'/>";
        assert_eq!(cover_name("OEBPS/content.opf", &package(outside)), None);
        assert_eq!(cover_name("content.opf", "<package/>"), None);
        assert_eq!(cover_name("content.opf", "no xml"), None);
    }

    #[test]
    fn the_cover_comes_out_of_the_book() {
        let dir = tempfile::tempdir().unwrap();
        let book = book(dir.path(), EPUB_3, b"the picture");
        assert_eq!(cover(&book).unwrap(), b"the picture");
        std::fs::write(dir.path().join("none.epub"), "no archive").unwrap();
        assert!(cover(&dir.path().join("none.epub")).is_none());
    }
}
