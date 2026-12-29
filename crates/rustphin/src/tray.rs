//! The tray at the foot of a window (I-20): entries collected from any
//! folder, copied or moved together into the folder shown. It holds paths
//! only, in memory, and every window shows the same one.

use rune::{El, icon, row, text};
use rustphin_view::{
    metrics::{size, space},
    questions::Style,
};

use crate::{
    app::Ui,
    hub, icons, pane_ops,
    widgets::{self, Squircle as _},
};

/// The most entries drawn by name; the count says how many there are.
const NAMED: usize = 40;

/// The tray, while it holds something.
pub fn view(s: &Ui) -> Option<El> {
    let t = &s.theme;
    let (count, named) = hub::with(|hub| {
        let tray = hub.board.tray();
        let named: Vec<_> = tray.iter().take(NAMED).cloned().collect();
        (tray.len(), named)
    });
    if count == 0 {
        return None;
    }
    let here = s.pane().location().is_some() && s.pane().trash_dir().is_none();
    let dropping = s.desktop.drop_on == Some(crate::target::Target::Tray);
    let chips = named.into_iter().enumerate().map(|(n, path)| {
        let name = rustphin_view::questions::label(&path);
        let place = path.display().to_string();
        row()
            .key(format!("tray/{n}"))
            .h(size::TARGET_MIN)
            .pl(space::SM)
            .gap(space::XS)
            .center_y()
            .squircle(size::RADIUS)
            .fill(t.content)
            .help(place)
            .child(text(name.clone()).font(t.body()).color(t.text).nowrap())
            .child(
                rune::el()
                    .key(format!("tray/{n}/out"))
                    .size(size::TARGET_MIN, size::TARGET_MIN)
                    .center()
                    .squircle(size::RADIUS)
                    .role("button")
                    .label(format!("Take {name} out of the tray"))
                    .help("Take out of the tray")
                    .focusable(true)
                    .hover(t.hover)
                    .on_press(move |_: &mut Ui| hub::put_back(Some(&path)))
                    .child(icon(&icons::X, size::ICON_SMALL).color(t.text_muted)),
            )
    });
    let words = format!("Tray: {}", rustphin_view::format::count(count));
    let act = |key: &'static str, label: &str, moving: bool| {
        widgets::button(
            t,
            key,
            label,
            None,
            Style::Plain,
            here,
            move |s: &mut Ui, _| {
                pane_ops::empty_tray(s, moving);
            },
        )
    };
    Some(
        row()
            .key("tray")
            .transition(crate::motion::rise())
            .w_full()
            .h(size::LINE)
            .pl(space::MD)
            .pr(space::XS)
            .gap(space::SM)
            .center_y()
            .fill(t.chrome_raised)
            .border(
                1.0,
                if dropping {
                    t.border_accent
                } else {
                    rune::Color::TRANSPARENT
                },
            )
            .role("group")
            .label(words.clone())
            .child(icon(&icons::LIST_PLUS, size::ICON).color(t.text_muted))
            .child(text(words).font(t.body()).color(t.text).nowrap())
            .child(
                row()
                    .key("tray/names")
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .h_full()
                    .gap(space::XS)
                    .center_y()
                    .scroll_x()
                    .children(chips),
            )
            .child(act("tray/copy", "Copy here", false))
            .child(act("tray/move", "Move here", true))
            .child(widgets::icon_button(
                t,
                "tray/clear",
                &icons::X,
                "Empty the tray",
                "Empty the tray. The files stay where they are",
                |_: &mut Ui, _| hub::put_back(None),
            )),
    )
}
