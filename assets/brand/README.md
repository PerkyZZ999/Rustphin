# Rustphin — brand kit

## Assets
This folder keeps the kit's SVGs only. The app icon is installed from `assets/rustphin.svg` and `assets/icons/`; the PNG exports and the generated originals stay out of the repository.

- `svg/`: editable, hand-built vector artwork; no embedded raster images. All color variants use one mirrored master silhouette.
- `png/`: raster exports from those SVGs, including application icons at 16–512 px.
- `generated-originals/`: the six unmodified AI-generated PNG explorations from the conversation. They may contain transparency artifacts; they are not the production masters.

## Palette
- Primary Royal Blue `#305CDE` (recoloured from the kit's `#4169E1` to match the interface, D-054)
- Highlight `#6485F3`
- Shadow `#2C4BAA`
- Obsidian `#101216`
- White `#FFFFFF`

## Typography
The outlined wordmark uses Inter Display SemiBold, a substitute for the originally proposed Space Grotesk. No installed font is required to render the supplied logos.

## Usage
Use `logo.svg` as the standalone primary mark. Use `lockup-dark.svg` on dark backgrounds and `lockup-light.svg` on light backgrounds. Use the monochrome, black or white mark where color reproduction is limited. Keep clear space around the mark (at least 10% of its width), preserve aspect ratio, and avoid adding effects. `favicon.svg` is a one-color variant for small sizes. `app-icon-symbolic.svg` uses the KDE ColorScheme-Text convention; actual theme recoloring depends on the host and was not tested in KDE. Prefer the mono icon if the full-color version loses clarity at small sizes.

The vector master is a polished reinterpretation of the earlier hand-drawn SVG preview, not an exact trace of the generated PNGs.
