//! Rustphin, on RUNE (W-173, D-042). `rustphin [folder…]` opens a window on
//! each folder, or the home folder; `--background` starts without a window
//! and `--quit` ends the running one. One runs per session: later launches
//! hand their folders to it (`service`). Arguments after `--rune` go to RUNE
//! itself (in debug builds its headless tools: `--snap out.png`, `--tree`, …).

mod admin;
mod app;
mod archive_browser;
mod chooser;
mod chrome;
mod commands;
mod desktop;
mod disk_usage;
mod drag_picture;
mod drive_view;
mod duplicates;
mod folders;
mod git_marks;
mod graph;
mod history;
mod hub;
mod icons;
mod image_work;
mod keys;
mod launch;
mod marks_shown;
mod measure;
mod menu;
mod miller;
mod motion;
mod op_dialogs;
mod ops_view;
mod palette;
mod pane;
mod pane_ops;
mod pane_thumbs;
mod phones;
mod place_icon_view;
mod places;
mod post;
mod prefs;
mod preview;
mod preview_panel;
mod properties;
mod remote;
mod ring;
mod search;
mod service;
mod services;
mod session;
mod settings;
mod settings_window;
mod tabs;
mod tabs_view;
mod target;
mod theme;
mod toolbar;
mod tray;
mod types;
mod widgets;

use std::{path::PathBuf, process::ExitCode};

use rustphin_platform::instance::{self, ANSWER_TIME, ClaimError, HandOver, Instance, Request};
use rustphin_view::launch::{Command, parse_launch};

/// Rustphin's arguments, and RUNE's (those after `--rune`).
fn split_args(args: Vec<std::ffi::OsString>) -> (Vec<std::ffi::OsString>, Vec<String>) {
    match args.iter().position(|a| a == "--rune") {
        Some(at) => {
            let rune = args[at + 1..]
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            (args[..at].to_vec(), rune)
        }
        None => (args, Vec::new()),
    }
}

/// A directory stays as it is; an existing file becomes the folder around it.
fn folder_of(path: PathBuf) -> PathBuf {
    if std::fs::metadata(&path).is_ok_and(|meta| meta.is_file()) {
        path.parent()
            .map(std::path::Path::to_path_buf)
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(path)
    } else {
        path
    }
}

fn main() -> ExitCode {
    // Before any thread starts: freed listings otherwise stay spread over
    // many arenas (W-115).
    let arenas_limited = rustphin_platform::memory::limit_arenas();
    // And stay held after their tab closes (W-188, R-102).
    let blocks_returned = rustphin_platform::memory::return_large_blocks();
    // Logs go to stderr; RUSTPHIN_LOG sets the level (AGENTS.md). By default
    // the icon themes' harmless SVG quirks (usvg) stay quiet.
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("RUSTPHIN_LOG")
                .unwrap_or_else(|_| "info,usvg=error".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    if !arenas_limited {
        tracing::warn!("the allocator kept its default arenas");
    }
    if !blocks_returned {
        tracing::warn!("the allocator keeps freed large blocks");
    }
    let (ours, rune_args) = split_args(std::env::args_os().collect());
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    let launch = parse_launch(ours, &cwd);
    let folders: Vec<PathBuf> = launch.targets.into_iter().map(folder_of).collect();
    if !rune_args.is_empty() {
        let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
        service::run_tools(folders.into_iter().next().unwrap_or(home), rune_args);
        return ExitCode::SUCCESS;
    }
    let activation = std::env::var("XDG_ACTIVATION_TOKEN")
        .ok()
        .filter(|t| !t.is_empty());
    let request = match launch.command {
        Command::Quit => Request::Quit,
        Command::Open => Request::Open {
            folders: folders.clone(),
            activation: activation.clone(),
        },
        Command::Background => Request::Open {
            folders: Vec::new(),
            activation: None,
        },
    };
    if launch.command != Command::Background {
        match instance::hand_over_to(service::BUS_NAME, &request, ANSWER_TIME) {
            HandOver::Taken => return ExitCode::SUCCESS,
            HandOver::NoneRunning if launch.command == Command::Quit => {
                eprintln!("Rustphin is not running.");
                return ExitCode::SUCCESS;
            }
            HandOver::NoneRunning => {}
            HandOver::NoAnswer(reason) if launch.command == Command::Quit => {
                eprintln!("Rustphin did not answer: {reason}");
                return ExitCode::FAILURE;
            }
            HandOver::NoAnswer(reason) => {
                eprintln!("The running Rustphin did not answer ({reason}); starting another.");
            }
        }
    }
    let instance = match Instance::claim_as(service::BUS_NAME) {
        Ok(instance) => Some(instance),
        Err(ClaimError::Taken) if launch.command == Command::Background => {
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("Rustphin will not serve later launches: {error}.");
            None
        }
    };
    // This process shows the windows: fontconfig's list of system fonts is
    // built on a thread of RUNE's now, not on the UI thread when a name first
    // holds a character the bundled fonts lack (W-185, anomalyco/rune#2657).
    rune::text::prewarm_system_fonts();
    // The desktop matches windows to rustphin.desktop (its icon, its taskbar
    // entry) by this id.
    rune::set_app_id("rustphin");
    let first = (launch.command == Command::Open).then_some(folders);
    service::run(instance, first, activation, rune_args);
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn arguments_after_rune_go_to_rune() {
        let args = ["rustphin", "/tmp", "--rune", "--snap", "x.png"]
            .map(Into::into)
            .to_vec();
        let (ours, rune) = split_args(args);
        assert_eq!(
            ours,
            ["rustphin", "/tmp"].map(std::ffi::OsString::from).to_vec()
        );
        assert_eq!(rune, ["--snap", "x.png"]);
    }

    #[test]
    fn without_rune_every_argument_is_ours() {
        let args = ["rustphin", "/tmp"].map(Into::into).to_vec();
        let (ours, rune) = split_args(args.clone());
        assert_eq!(ours, args);
        assert!(rune.is_empty());
    }

    #[test]
    fn a_file_opens_the_folder_that_contains_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("note.txt");
        std::fs::write(&file, b"note").unwrap();
        assert_eq!(folder_of(file), dir.path());
        assert_eq!(folder_of(dir.path().to_owned()), dir.path());
        let missing = dir.path().join("gone");
        assert_eq!(folder_of(missing.clone()), missing);
    }
}
