//! DESIGN.md's tokens as RUNE draws them (D-017): the colours of
//! `rustphin_view::colors`, decoded from sRGB to RUNE's linear colours, the
//! type of `rustphin_view::metrics::text`, and the bundled fonts.

use rune::{Color, TextStyle};
use rustphin_view::{
    colors::{self, Colors},
    metrics::text,
    settings::{TextSize, Theme as Look},
};

/// The bundled faces (`crates/rustphin/fonts`, D-025), given to RUNE at start.
pub const FONTS: &[&[u8]] = &[
    include_bytes!("../fonts/Inter-Regular.ttf"),
    include_bytes!("../fonts/Inter-SemiBold.ttf"),
    include_bytes!("../fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../fonts/SpaceGrotesk-SemiBold.ttf"),
];

/// RUNE's two font slots: interface text and aligned data.
pub const FAMILIES: (&str, &str) = (text::FAMILY_BODY, text::FAMILY_DATA);

/// A DESIGN.md colour, sRGB with straight alpha, as RUNE's linear colour.
pub fn color(c: colors::Color) -> Color {
    Color {
        r: rune::color::srgb_decode(c.r),
        g: rune::color::srgb_decode(c.g),
        b: rune::color::srgb_decode(c.b),
        a: c.a,
    }
}

/// The colours a window draws with, by role, and how its text is sized.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    /// Window background.
    pub window: Color,
    /// Title bar, toolbar, places, status line.
    pub chrome: Color,
    /// Raised chrome: the tab strip's line, the location of the split pane
    /// with the keyboard.
    pub chrome_raised: Color,
    /// The file list's surface.
    pub content: Color,
    /// Floating surfaces: menus, the palette, dialogs (solid, D-017).
    pub raised: Color,
    /// A section's panel on a page (Properties, Settings).
    pub panel: Color,
    /// Dims the window under a modal surface.
    pub scrim: Color,
    /// A floating surface's royal-blue outline.
    pub border_accent: Color,
    /// The soft halo just outside a floating surface (D-038).
    pub glow: Color,
    /// Primary text.
    pub text: Color,
    /// Secondary text and inactive icons.
    pub text_muted: Color,
    /// What cannot be chosen now: a disabled menu row.
    pub text_disabled: Color,
    /// Focus rings and selection edges.
    pub accent: Color,
    /// Selected entries' fill.
    pub selection: Color,
    /// The selection under the pointer.
    pub selection_hover: Color,
    /// The shine crossing a row as it gets selected, at its brightest.
    pub selection_shine: Color,
    /// Text on the selection.
    pub on_selection: Color,
    /// Dividers between regions.
    pub border: Color,
    /// Outlines of controls: the location field, outlined buttons.
    pub border_strong: Color,
    /// The empty part of a progress or usage bar.
    pub track: Color,
    /// Error text and icons, and a nearly full drive's bar.
    pub danger: Color,
    /// Behind an error line or banner.
    pub danger_surface: Color,
    /// An error banner's outline.
    pub danger_border: Color,
    /// The focused entry when it is not selected.
    pub current: Color,
    /// Fill under the pointer.
    pub hover: Color,
    /// What is in use: a drive's used space, progress.
    pub activity: Color,
    /// Something done well: a finished operation's icon.
    pub success: Color,
    /// The primary button's fill, and under the pointer.
    pub button_primary: Color,
    /// The primary button under the pointer.
    pub button_primary_hover: Color,
    /// A destructive action's button.
    pub button_destructive: Color,
    /// A destructive action's button under the pointer.
    pub button_destructive_hover: Color,
    /// Words on a filled button.
    pub on_button: Color,
    /// The tokens as authored, in sRGB, for what is drawn into pictures
    /// (a drive's ring).
    pub srgb: Colors,
    /// Glass was wanted but the desktop offers no blur (R-109).
    pub blur_missing: bool,
    /// What every text size is multiplied by (Settings, Text size).
    pub text_scale: f32,
}

impl Theme {
    /// The theme for `look` with text at `size`.
    pub fn new(look: Look, size: TextSize) -> Self {
        let c = Colors::obsidian(look.glass);
        Self {
            activity: color(c.activity),
            success: color(c.success),
            button_primary: color(c.button_primary),
            button_primary_hover: color(c.button_primary_hover),
            button_destructive: color(c.button_destructive),
            button_destructive_hover: color(c.button_destructive_hover),
            on_button: color(c.on_button),
            srgb: c,
            window: color(c.window),
            chrome: color(c.chrome),
            chrome_raised: color(c.chrome_raised),
            content: color(c.content),
            raised: color(c.raised),
            panel: color(c.panel),
            scrim: color(c.scrim),
            border_accent: color(c.border_accent),
            glow: color(c.glow),
            text: color(c.text),
            text_muted: color(c.text_muted),
            text_disabled: color(c.text_disabled),
            accent: color(c.accent),
            selection: color(c.selection),
            selection_hover: color(c.selection_hover),
            selection_shine: color(c.selection_shine),
            on_selection: color(c.on_selection),
            border: color(c.border),
            border_strong: color(c.border_strong),
            track: color(c.track),
            danger: color(c.danger),
            danger_surface: color(c.danger_surface),
            danger_border: color(c.danger_border),
            current: color(c.current),
            hover: color(c.hover),
            blur_missing: look.blur_missing,
            text_scale: size.scale(),
        }
    }

    /// Small capital labels: headings, column titles, a drive's figures.
    pub fn label(&self) -> TextStyle {
        TextStyle::new(text::LABEL * self.text_scale, 600.0)
    }

    /// Interface text (`body-md`).
    pub fn body(&self) -> TextStyle {
        TextStyle::new(text::BODY * self.text_scale, 400.0)
    }

    /// Interface text made heavier: a section's heading, the current tab.
    pub fn strong(&self) -> TextStyle {
        TextStyle::new(text::BODY * self.text_scale, 600.0)
    }

    /// Secondary words: notes under a list, captions (`body-sm`).
    pub fn small(&self) -> TextStyle {
        TextStyle::new(text::SMALL * self.text_scale, 400.0)
    }

    /// A dialog's title (`title`), in the heading face.
    pub fn title(&self) -> TextStyle {
        TextStyle::new(text::TITLE * self.text_scale, 600.0)
            .family(rune::Family::Named(text::FAMILY_HEADING))
            .lh(text::TITLE_LINE * self.text_scale)
    }

    /// Headings of states and dialogs (`heading`), in the heading face.
    pub fn heading(&self) -> TextStyle {
        TextStyle::new(text::HEADING * self.text_scale, 600.0)
            .family(rune::Family::Named(text::FAMILY_HEADING))
            .lh(text::HEADING_LINE * self.text_scale)
    }

    /// Sizes, dates, paths and counts (`data-md`), in the data face.
    pub fn data(&self) -> TextStyle {
        TextStyle::new(text::DATA * self.text_scale, 400.0).mono()
    }

    /// The status line's figures (`data-sm`), in the data face.
    pub fn small_data(&self) -> TextStyle {
        TextStyle::new(text::SMALL * self.text_scale, 400.0).mono()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_decodes_to_the_linear_colour_that_draws_as_its_hex() {
        let accent = color(colors::Color::rgb(0x305cde));
        assert_eq!(accent.hex().to_lowercase(), "#305cdeff");
        assert!(
            accent.r < 0.06,
            "decoded to linear light, not left in sRGB: {accent:?}"
        );
    }

    #[test]
    fn alpha_is_kept_as_authored() {
        let hover = color(colors::Color::rgba(0xffffff0f));
        assert!((hover.a - 15.0 / 255.0).abs() < 1e-6);
        assert!((hover.r - 1.0).abs() < 1e-6);
    }

    #[test]
    fn glass_and_opaque_windows_differ_only_in_their_surfaces() {
        let glass = Theme::new(
            Look {
                glass: true,
                blur_missing: false,
            },
            TextSize::Normal,
        );
        let solid = Theme::new(
            Look {
                glass: false,
                blur_missing: true,
            },
            TextSize::Normal,
        );
        assert!(glass.window.a < 1.0 && solid.window.a == 1.0);
        assert_eq!(glass.text, solid.text);
        assert!(solid.blur_missing);
    }

    #[test]
    fn text_follows_the_text_size_setting() {
        let look = Look {
            glass: false,
            blur_missing: false,
        };
        let larger = Theme::new(look, TextSize::Larger).body();
        let normal = Theme::new(look, TextSize::Normal).body();
        assert!(larger.size > normal.size);
    }
}
