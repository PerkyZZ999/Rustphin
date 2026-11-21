//! Rustphin's interface on RUNE (W-173, D-042), built beside the Qt one
//! until the switch (W-173i). `rustphin-rune [folder]` opens a window on the
//! folder, or the home folder. Arguments after `--rune` go to RUNE itself
//! (in debug builds its headless tools: `--snap out.png`, `--tree`, …).

mod app;
mod chrome;
mod desktop;
mod icons;
mod pane;
mod theme;

use std::{path::PathBuf, process::ExitCode};

use rune::{App, AppSpec, WindowOptions};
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

fn main() -> ExitCode {
    let (ours, rune_args) = split_args(std::env::args_os().collect());
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    let launch = parse_launch(ours, &cwd);
    if launch.command != Command::Open {
        eprintln!("rustphin-rune: --quit and --background come with W-173c's next step");
        return ExitCode::FAILURE;
    }
    let start = launch
        .targets
        .into_iter()
        .next()
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("/"));
    let own_title_bar = app::Ui::new(start.clone()).own_title_bar();
    let spec = AppSpec::<app::Ui> {
        fonts: theme::FONTS,
        families: theme::FAMILIES,
        setup: Some(app::setup),
        poll: Some(app::poll),
        on_key: Some(app::on_key),
        min_size: Some((480.0, 360.0)),
        ..AppSpec::new(
            "Rustphin",
            (1100.0, 720.0),
            || app::Ui::new(PathBuf::from("/")),
            app::view,
        )
    };
    let app = App::new(spec);
    let handle = app.handle();
    app.init(move || app::Ui::new(start.clone()))
        .args(rune_args)
        .window_options(WindowOptions {
            transparent: true,
            borderless: own_title_bar,
            ..Default::default()
        })
        .on_window(move |window| desktop::on_window(&handle, window))
        .run();
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_after_rune_go_to_rune() {
        let args = ["rustphin-rune", "/tmp", "--rune", "--snap", "x.png"]
            .map(Into::into)
            .to_vec();
        let (ours, rune) = split_args(args);
        assert_eq!(
            ours,
            ["rustphin-rune", "/tmp"]
                .map(std::ffi::OsString::from)
                .to_vec()
        );
        assert_eq!(rune, ["--snap", "x.png"]);
    }

    #[test]
    fn without_rune_every_argument_is_ours() {
        let args = ["rustphin-rune", "/tmp"].map(Into::into).to_vec();
        let (ours, rune) = split_args(args.clone());
        assert_eq!(ours, args);
        assert!(rune.is_empty());
    }
}
