//! The optional preview alongside the active tab.

use std::time::Instant;

use rune::{El, Key, Phase, Tx, col, el, row, text};
use rustphin_view::metrics::{size, space};

use crate::{
    app::Ui,
    icons,
    preview::{self, Preview, Surface},
    widgets,
};

const PANEL: &str = "preview-panel";
const GRIP: &str = "preview-panel/resize";
pub const BODY: &str = "preview-panel/body";

#[derive(PartialEq, Eq)]
struct Selection {
    pane: u32,
    listing: u64,
    revision: u64,
    limit: u64,
}

pub struct Panel {
    shown: bool,
    preferred_width: f32,
    drag_width: Option<f32>,
    selected: Option<Selection>,
    preview: Option<Preview>,
    number: u64,
}

impl Panel {
    pub fn new() -> Self {
        let (shown, width) = crate::prefs::with(|store| store.settings().preview_panel());
        Self {
            shown,
            preferred_width: width as f32,
            drag_width: None,
            selected: None,
            preview: None,
            number: 0,
        }
    }

    pub fn current(&self) -> Option<&Preview> {
        self.preview.as_ref()
    }

    fn set_shown(&mut self, shown: bool) {
        self.shown = shown;
        if !shown {
            self.drag_width = None;
            self.selected = None;
            self.preview = None;
        }
    }

    fn preferred_width(&self) -> f32 {
        self.drag_width.unwrap_or(self.preferred_width)
    }
}

pub fn adopt_settings(s: &mut Ui) {
    let (shown, width) = crate::prefs::with(|store| store.settings().preview_panel());
    s.preview_panel.set_shown(shown);
    s.preview_panel.preferred_width = width as f32;
}

pub fn toggle(s: &mut Ui, tx: &mut Tx) {
    let shown = !s.preview_panel.shown;
    s.preview_panel.set_shown(shown);
    if !shown {
        if tx.focused().is_some_and(|key| key.starts_with(PANEL)) {
            tx.blur();
        }
    } else if s
        .size_seen
        .get()
        .is_some_and(|[width, _]| width_for(s, width).is_none())
    {
        s.say(
            "Widen the window to show the Preview panel.".to_owned(),
            false,
        );
    }
    let changed =
        crate::prefs::with(|store| store.update(|settings| settings.set_preview_panel(shown)));
    if changed.any {
        crate::prefs::changed();
    }
}

fn available(s: &Ui, window: f32) -> f32 {
    let places = if s.places_shown || s.folders.is_some() {
        s.places.width
    } else {
        0.0
    };
    let files = if s.tabs.workspace().active().is_split() {
        size::PREVIEW_SPLIT_VIEW
    } else {
        size::PREVIEW_FILE_VIEW
    };
    (window - places - files - size::PREVIEW_PANEL_GRIP).min(size::PREVIEW_PANEL_MAX)
}

fn width_for(s: &Ui, window: f32) -> Option<f32> {
    let max = available(s, window);
    (s.preview_panel.shown && max >= size::PREVIEW_PANEL_MIN).then(|| {
        s.preview_panel
            .preferred_width()
            .clamp(size::PREVIEW_PANEL_MIN, max)
    })
}

fn save_width(s: &mut Ui, width: f32) {
    let Some([window, _]) = s.size_seen.get() else {
        return;
    };
    let max = available(s, window);
    if max < size::PREVIEW_PANEL_MIN {
        return;
    }
    let width = width.clamp(size::PREVIEW_PANEL_MIN, max).round() as u32;
    s.preview_panel.preferred_width = width as f32;
    let changed = crate::prefs::with(|store| {
        store.update(|settings| settings.set_preview_panel_width(width))
    });
    if changed.any {
        crate::prefs::changed();
    }
}

pub fn due(s: &Ui) -> Option<Instant> {
    s.preview_panel.current().and_then(Preview::due)
}

pub fn poll(s: &mut Ui, now: Instant) -> bool {
    if !s.preview_panel.shown {
        return false;
    }
    let selected = (s
        .size_seen
        .get()
        .and_then(|[w, _]| width_for(s, w))
        .is_some()
        && !crate::search::active(s))
    .then(|| {
        let pane = s.pane();
        let state = pane.state().selection();
        let snapshot = pane.snapshot()?;
        (state.len() == 1 && pane.location_path() == Some(snapshot.path())).then(|| Selection {
            pane: pane.serial(),
            listing: snapshot.listing(),
            revision: state.revision(),
            limit: preview::limit(),
        })
    })
    .flatten();
    if selected != s.preview_panel.selected {
        s.preview_panel.preview = None;
        s.preview_panel.preview = selected.as_ref().and_then(|_| {
            let pane = s.pane();
            let snapshot = pane.snapshot()?;
            let selection = pane.state().selection();
            let entry = (0..snapshot.len()).find(|&row| selection.contains(snapshot, row))?;
            let number = s.preview_panel.number.wrapping_add(1);
            let mut preview = Preview::new(s, entry, number, Surface::Side)?;
            preview.subscribe(s.image_wake.as_ref());
            s.preview_panel.number = number;
            Some(preview)
        });
        s.preview_panel.selected = selected;
        return true;
    }
    s.preview_panel
        .preview
        .as_mut()
        .is_some_and(|preview| preview.advance(now, s.image_wake.as_ref()))
}

pub fn view(s: &Ui, window: [f32; 2], body_height: Option<f32>) -> Option<El> {
    let width = width_for(s, window[0])?;
    let t = &s.theme;
    let room = (
        width - 2.0 * space::MD,
        (body_height.unwrap_or(window[1] - size::DIALOG_TITLE - size::TOOLBAR) - space::MD)
            .max(1.0),
    );
    let header = row()
        .w_full()
        .h(size::CONTROL)
        .px(space::MD)
        .center_y()
        .child(text("Preview").font(t.strong()).color(t.text).grow(1.0))
        .child(widgets::icon_button(
            t,
            "preview-panel/close",
            &icons::X,
            "Close Preview panel",
            "Close Preview panel (F11)",
            toggle,
        ));
    let body = if let Some(preview) = s.preview_panel.current() {
        let detail = preview.detail();
        col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(
                col()
                    .w_full()
                    .px(space::MD)
                    .py(space::MD)
                    .gap(space::XS)
                    .child(
                        text(preview.name.clone())
                            .font(t.heading())
                            .color(t.text)
                            .truncate_middle(),
                    )
                    .children((!detail.is_empty()).then(|| {
                        text(detail)
                            .font(t.small_data())
                            .color(t.text_muted)
                            .truncate()
                    })),
            )
            .child(
                col()
                    .key(BODY)
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .px(space::MD)
                    .pb(space::MD)
                    .items_center()
                    .clip_rounded(0.0)
                    .child(preview::body_view(s, preview, room)),
            )
    } else {
        let hint = if crate::search::active(s) {
            "Show a result in its folder to preview it."
        } else {
            "Select one item to preview it."
        };
        el().w_full()
            .grow(1.0)
            .center()
            .px(space::MD)
            .py(space::MD)
            .child(
                text(hint)
                    .font(t.body())
                    .color(t.text_muted)
                    .wrap()
                    .role("status"),
            )
    };
    Some(
        row()
            .key(PANEL)
            .motion(crate::motion::snap())
            .h_full()
            .w(width + size::PREVIEW_PANEL_GRIP)
            .role("group")
            .label("Preview panel")
            .child(grip(s, width))
            .child(
                col()
                    .w(width)
                    .h_full()
                    .fill(t.content)
                    .clip_rounded(0.0)
                    .child(header.fill(t.chrome))
                    .child(widgets::divider(t))
                    .child(body),
            ),
    )
}

fn grip(s: &Ui, width: f32) -> El {
    let t = &s.theme;
    el().key(GRIP)
        .w(size::PREVIEW_PANEL_GRIP)
        .h_full()
        .center()
        .role("separator")
        .label("Resize Preview panel")
        .help("Drag or press Left or Right to resize")
        .cursor(rune::Cursor::ResizeEw)
        .focusable(true)
        .hover(t.hover)
        .child(el().w(size::HAIRLINE).h_full().fill(t.border))
        .on_key(move |s: &mut Ui, event, tx| {
            if event.mods.ctrl
                || event.mods.alt
                || event.mods.shift
                || event.mods.logo
                || event.mods.cmd
            {
                return false;
            }
            match event.key {
                Key::Left => save_width(s, width + size::PREVIEW_PANEL_STEP),
                Key::Right => save_width(s, width - size::PREVIEW_PANEL_STEP),
                Key::Escape => tx.blur(),
                _ => return false,
            }
            true
        })
        .on_drag(move |s: &mut Ui, drag, _| match drag.phase {
            Phase::Down => drag.data = width,
            Phase::Move => s.preview_panel.drag_width = Some(drag.data - drag.dx),
            Phase::Up => {
                if let Some(width) = s.preview_panel.drag_width.take()
                    && !drag.cancelled()
                {
                    save_width(s, width);
                }
            }
        })
}
