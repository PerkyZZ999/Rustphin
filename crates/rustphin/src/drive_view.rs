//! A drive's Properties on RUNE (W-153, W-173f), as the Qt build's
//! `DriveDialog.qml` shows it over the window: its name and filesystem, a
//! ring of used and free space with its legend in words (nothing rests on
//! colour alone), then the facts the device service told. Everything shown
//! is `rustphin_view::drive_properties::DriveSheet`'s.

use rune::{Color, El, Key, KeyEvent, Tx, col, el, icon, row, text};
use rustphin_platform::devices::{self, Device};
use rustphin_view::{
    drive_properties::drive_sheet,
    metrics::{size, space},
    questions::Style,
};

use crate::{app::Ui, icons, widgets};

/// The key of the dialog.
pub const KEY: &str = "drive";

/// Opens the Properties of `device`: its usage is read off the UI thread.
pub fn open(s: &mut Ui, device: Device) {
    s.poster().spawn(
        "rustphin-drive",
        move || {
            let usage = device.mount_point.as_deref().and_then(devices::usage);
            drive_sheet(&device, usage)
        },
        |ui, sheet| ui.drive = Some(sheet),
    );
}

/// The dialog, while a drive's Properties are open, over a window `window`
/// points across.
pub fn view(s: &Ui, window: [f32; 2]) -> Option<El> {
    let sheet = s.drive.as_ref()?;
    let t = &s.theme;
    let width = size::DIALOG.min(window[0] - 2.0 * space::LG);
    let glyph = icons::by_name(sheet.icon).unwrap_or(&icons::HARD_DRIVE);
    let title = format!("{} \u{2014} Properties", sheet.title);
    let mut body =
        col()
            .w_full()
            .px(space::LG)
            .py(space::LG)
            .gap(space::MD)
            .child(
                row()
                    .gap(space::MD)
                    .center_y()
                    .child(icon(glyph, size::ICON_HEADER).color(t.text))
                    .child(
                        col()
                            .child(text(sheet.title.clone()).font(t.strong()).color(t.text))
                            .children((!sheet.kind.is_empty()).then(|| {
                                text(sheet.kind.clone()).font(t.body()).color(t.text_muted)
                            })),
                    ),
            );
    if let Some(usage) = &sheet.usage {
        let (used_ink, used_srgb) = if usage.nearly_full {
            (t.danger, t.srgb.danger)
        } else {
            (t.activity, t.srgb.activity)
        };
        let mut ring = el()
            .key("drive/ring")
            .size(size::DRIVE_RING, size::DRIVE_RING)
            .center()
            .role("img")
            .label(usage.description.clone())
            .child(
                col()
                    .items_center()
                    .child(text(usage.percent.clone()).font(t.title()).color(t.text))
                    .child(text("used").font(t.small()).color(t.text_muted)),
            );
        if let Some(icons) = s.icons.as_ref() {
            let image = icons.ring_of(
                Some(usage.fraction),
                t.srgb.track,
                used_srgb,
                size::DRIVE_RING,
                size::DRIVE_RING_STROKE,
                s.scale.get(),
            );
            ring = ring.pixels(image.pixels());
        }
        let legend = [
            ("Used", usage.used.clone(), used_ink),
            ("Free", usage.free.clone(), t.track),
            ("Total", usage.total.clone(), Color::TRANSPARENT),
        ]
        .into_iter()
        .map(|(label, value, swatch)| {
            row()
                .w_full()
                .gap(space::SM)
                .role("text")
                .label(format!("{label}: {value}"))
                .child(
                    el().mt(2.0)
                        .size(size::SWATCH, size::SWATCH)
                        .radius(size::RADIUS)
                        .fill(swatch),
                )
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .child(text(label).font(t.small()).color(t.text_muted))
                        .child(text(value).font(t.data()).color(t.text).wrap()),
                )
        });
        body = body.child(
            row()
                .w_full()
                .gap(space::LG)
                .center_y()
                .child(ring)
                .child(col().grow(1.0).shrink().gap(space::SM).children(legend)),
        );
    }
    if !sheet.note.is_empty() {
        body = body.child(
            text(sheet.note.clone())
                .font(t.body())
                .color(t.text_muted)
                .wrap(),
        );
    }
    body = body.child(el().w_full().h(size::HAIRLINE).fill(t.border));
    for (label, value) in &sheet.facts {
        body = body.child(
            row()
                .w_full()
                .gap(space::SM)
                .role("text")
                .label(format!("{label}: {value}"))
                .child(
                    el().w(size::PROPERTIES_LABEL)
                        .child(text(label.clone()).font(t.body()).color(t.text_muted)),
                )
                .child(
                    text(value.clone())
                        .font(t.data())
                        .color(t.text)
                        .wrap()
                        .grow(1.0)
                        .shrink(),
                ),
        );
    }
    let content = col()
        .w_full()
        .child(
            row()
                .w_full()
                .h(size::DIALOG_TITLE)
                .pl(space::LG)
                .pr(space::XS)
                .gap(space::SM)
                .center_y()
                .child(icon(glyph, size::ICON).color(t.text))
                .child(
                    text(title.clone())
                        .font(t.title())
                        .color(t.text)
                        .truncate_middle()
                        .grow(1.0)
                        .shrink()
                        .role("heading"),
                )
                .child(widgets::icon_button(
                    t,
                    "drive/close-x",
                    &icons::X,
                    "Close",
                    "Close (Esc)",
                    |s: &mut Ui, _| s.drive = None,
                )),
        )
        .child(
            col()
                .key("drive/facts")
                .w_full()
                .max_h(
                    (window[1] - 2.0 * space::LG - size::DIALOG_TITLE - size::LINE).max(size::LINE),
                )
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .child(body),
        )
        .child(
            row()
                .w_full()
                .h(size::LINE)
                .pr(space::MD)
                .justify_end()
                .center_y()
                .fill(t.chrome)
                .radius(size::RADIUS)
                .child(widgets::button(
                    t,
                    "drive/close",
                    "Close (Esc)",
                    None,
                    Style::Primary,
                    true,
                    |s: &mut Ui, _| s.drive = None,
                )),
        );
    let description = sheet
        .usage
        .as_ref()
        .map_or_else(|| sheet.note.clone(), |usage| usage.description.clone());
    let card = widgets::surface(t, KEY, content)
        .w(width + 2.0 * widgets::HALO)
        .role("dialog")
        .label(format!("Properties: {}", sheet.title))
        .description(description)
        .transition(crate::motion::dialog())
        .modal(true, |s: &mut Ui| s.drive = None)
        .focusable(true)
        .autofocus()
        .on_key(|s: &mut Ui, ev: &KeyEvent, _: &mut Tx| {
            // Enter closes too, as in the Qt dialog.
            if ev.key == Key::Enter {
                s.drive = None;
                return true;
            }
            false
        });
    Some(
        col()
            .key("drive/scrim")
            .transition(crate::motion::scrim())
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .fill(t.scrim)
            .items_center()
            .justify_center()
            .child(card),
    )
}
