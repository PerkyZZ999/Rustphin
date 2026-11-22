//! The bundled Lucide icons (`crates/rustphin/icons`), made into RUNE icons
//! by `build.rs`, one `static` per file.
#![allow(dead_code)] // Every bundled icon is generated; the views use some.

include!(concat!(env!("OUT_DIR"), "/icons.rs"));
