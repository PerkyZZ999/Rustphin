//! The bundled Lucide icons (`crates/rustphin/icons`), made into RUNE icons
//! by `build.rs`, one `static` per file.
#![allow(dead_code)] // Every bundled icon is generated; the views use some.

include!(concat!(env!("OUT_DIR"), "/icons.rs"));

#[cfg(test)]
mod tests {
    /// Views name icons through `rustphin_view::icons::Icon` and look them
    /// up here by name, falling back quietly when one is missing: every
    /// icon the view layer can name must be bundled.
    #[test]
    fn every_icon_the_views_name_is_bundled() {
        let missing: Vec<String> = rustphin_view::icons::Icon::ALL
            .iter()
            .map(|icon| icon.lucide_name())
            .filter(|name| super::by_name(name).is_none())
            .collect();
        assert!(missing.is_empty(), "not bundled: {missing:?}");
    }
}
