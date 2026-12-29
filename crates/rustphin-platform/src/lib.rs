//! Desktop integration for Rustphin.
//!
//! Each capability is a trait with a real implementation and a fallback, chosen
//! at runtime by what the session offers. This crate never depends on the UI
//! toolkit; it is the only crate in the workspace allowed to use `unsafe`.

pub mod admin;
pub mod apps;
pub mod archive_browser;
pub mod archive_tool;
pub mod autostart;
mod bus;
pub mod checksum;
pub mod clipboard;
pub mod config;
pub mod content_search;
pub mod devices;
pub mod directory_completion;
pub mod disk_usage;
pub mod duplicates;
pub mod ebook;
pub mod file_manager;
mod file_read;
pub mod filename_search;
pub mod git;
pub mod icons;
pub mod instance;
pub mod kdeglobals;
pub mod libarchive;
pub mod marks;
pub mod memory;
pub mod mime;
pub mod notify;
pub mod phones;
pub mod places;
pub mod preview;
mod preview_process;
pub mod process;
pub mod properties;
pub mod remote;
pub mod service_menus;
pub mod templates;
pub mod terminal;
pub mod thumbnails;
pub mod trash;
pub mod tree_size;
pub mod uri;
pub mod wayland;
pub mod window_menu;
pub mod xdg;
