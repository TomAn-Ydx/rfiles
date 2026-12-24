//! Window and taskbar icon follows the active location (gear for Settings, folder for folders,
//! …), like the tab strip.
//!
//! The picture is the desktop's own: the icon-theme names are resolved exactly the way the file
//! list resolves them ([`rf_linux::xdg_icons`]), so the window icon *is* the folder icon the
//! rows show — same theme, same file, same drawing. The bundled Lucide glyph is only the
//! fallback for a theme with none of the names.
//!
//! Both are handed to the window manager as pixels, plus the theme name so a compositor that
//! resolves icons itself (KWin and friends) can draw it at its own size and scale.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use gpui_kit::assets::{AllAssets, IconName as L};
use gpui_kit::*;

/// `(edge_px, scale, premultiplied RGBA8 pixels)`.
type Bitmaps = Vec<(u32, i32, Vec<u8>)>;

/// Pixel sizes rasterised; scale-2 copies serve HiDPI panels/taskbars.
const LAYOUT: [(u32, i32); 6] = [(32, 1), (64, 1), (128, 1), (64, 2), (128, 2), (256, 2)];

static CACHE: LazyLock<Mutex<HashMap<String, Arc<Bitmaps>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// RGB (0xRRGGBB) of a palette colour, used as the icon tint and cache key.
pub fn tint(accent: Hsla) -> u32 {
    let c = accent.to_rgb();
    let ch = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    (ch(c.r) << 16) | (ch(c.g) << 8) | ch(c.b)
}

/// Make the window/taskbar icon `names` from the desktop's icon theme (first one the theme has,
/// as the Icon Theme Specification orders them), falling back to the Lucide `glyph` in `accent`.
///
/// `name` — the first of `names` — is also passed on to the compositor, which may resolve it in
/// its own theme instead of using these pixels. Whether anything is accepted at all is up to the
/// window manager (one without `xdg_toplevel_icon_v1` on Wayland, or without a window handle,
/// says no), so the caller carries on either way.
pub fn apply(window: &Window, names: &[String], glyph: L, accent: Hsla) {
    let color = tint(accent);
    let key = format!("{}|{}|{color:06x}", names.join(","), glyph.path());
    let images = {
        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        cache
            .entry(key)
            .or_insert_with(|| Arc::new(rasterize(names, glyph, color)))
            .clone()
    };
    if images.is_empty() {
        // TEMP (icon-debug)
        crate::dbg_log(&format!("window_icon: apply EMPTY images names={names:?} glyph={}", glyph.path()));
        return;
    }
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    {
        // TEMP (icon-debug)
        let ok = gpui_linux::set_window_icon(window, names.first().map(String::as_str), &images);
        crate::dbg_log(&format!(
            "window_icon: apply names={names:?} glyph={} images={} -> {ok}",
            glyph.path(),
            images.len()
        ));
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    let _ = window;
}

fn rasterize(names: &[String], glyph: L, color: u32) -> Bitmaps {
    let wanted: Vec<String> = names.to_vec();
    let mut drawn: HashMap<u32, Arc<[u8]>> = HashMap::new();
    let mut images = Vec::with_capacity(LAYOUT.len());
    for (size, scale) in LAYOUT {
        let pixels = drawn.entry(size).or_insert_with(|| {
            // the theme's picture, square and premultiplied; else our own glyph
            rf_linux::xdg_icons::render_first(&wanted, size)
                .as_ref()
                .map(square_premultiplied)
                .filter(|p| !p.is_empty())
                .map(Arc::from)
                .unwrap_or_else(|| glyph_pixels(glyph, color, size))
        });
        if !pixels.is_empty() {
            images.push((size, scale, pixels.to_vec()));
        }
    }
    images
}

/// Straight-alpha BGRA → premultiplied RGBA on a transparent square canvas: a window-manager icon
/// has to be square, while a theme's SVG keeps its own aspect ratio.
fn square_premultiplied(b: &rf_linux::thumbs::Bgra) -> Vec<u8> {
    let edge = b.width.max(b.height) as usize;
    let ox = (edge - b.width as usize) / 2;
    let oy = (edge - b.height as usize) / 2;
    let mut out = vec![0u8; edge * edge * 4];
    for y in 0..b.height as usize {
        for x in 0..b.width as usize {
            let s = (y * b.width as usize + x) * 4;
            let a = b.data[s + 3] as u32;
            let d = ((y + oy) * edge + (x + ox)) * 4;
            out[d] = (b.data[s + 2] as u32 * a / 255) as u8;
            out[d + 1] = (b.data[s + 1] as u32 * a / 255) as u8;
            out[d + 2] = (b.data[s] as u32 * a / 255) as u8;
            out[d + 3] = a as u8;
        }
    }
    out
}

/// A Lucide glyph from the bundled asset set, drawn in `color` at `size`, as premultiplied
/// RGBA (the drag ghost's picture swaps it to BGRA).
pub(crate) fn glyph_pixels(glyph: L, color: u32, size: u32) -> Arc<[u8]> {
    let empty: Arc<[u8]> = Arc::from([]);
    let Ok(Some(svg)) = AllAssets.load(&glyph.path()) else {
        return empty;
    };
    let svg = String::from_utf8_lossy(&svg);
    // Lucide line icons draw with the CSS colour (`currentColor`): paint them in the accent.
    let svg = svg.replace("currentColor", &format!("#{color:06x}"));
    let options = resvg::usvg::Options::default();
    let Ok(tree) = resvg::usvg::Tree::from_str(&svg, &options) else {
        return empty;
    };
    let source = tree.size();
    let mut pixmap = match resvg::tiny_skia::Pixmap::new(size, size) {
        Some(p) => p,
        None => return empty,
    };
    let sx = size as f32 / source.width().max(1.0);
    let sy = size as f32 / source.height().max(1.0);
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(sx, sy), &mut pixmap.as_mut());
    // tiny-skia hands back premultiplied RGBA, which is what a window icon wants
    Arc::from(pixmap.take())
}

#[cfg(test)]
mod tests {
    use gpui_kit::assets::IconName as L;

    use super::{rasterize, square_premultiplied, tint};

    /// Whatever the desktop theme turns out to be, the pictures handed to the window manager are
    /// square premultiplied RGBA — a compositor rejects anything else.
    #[test]
    fn rasterized_icons_are_square_rgba() {
        let icons = rasterize(&["folder".to_string()], L::Folder, 0xf2b33d);
        assert!(!icons.is_empty(), "no icon at all: theme lookup and Lucide fallback both empty");
        for (size, _scale, pixels) in &icons {
            assert_eq!(pixels.len(), (*size as usize).pow(2) * 4, "{size}px image is not square RGBA");
        }
    }

    /// A theme SVG keeps its aspect ratio; the canvas it lands on does not.
    #[test]
    fn straight_bgra_becomes_premultiplied_rgba_on_a_square() {
        // a 1×3 sliver on a 3×3 canvas: red at half alpha (BGRA, straight alpha)
        let b = rf_linux::thumbs::Bgra {
            width: 1,
            height: 3,
            data: [0, 0, 255, 128].repeat(3),
        };
        let out = square_premultiplied(&b);
        // centred across the canvas, each channel multiplied by its own alpha
        let row = [0, 0, 0, 0, 128, 0, 0, 128, 0, 0, 0, 0];
        assert_eq!(out, row.repeat(3));
    }

    /// The accent's RGB is the Lucide fallback's ink (and part of the cache key).
    #[test]
    fn tint_is_the_accent_as_rgb() {
        // hue is a turn: 0 red, 1/3 green, 2/3 blue
        assert_eq!(tint(gpui_kit::hsla(0., 1., 0.5, 1.0)), 0xff0000);
        assert_eq!(tint(gpui_kit::hsla(1. / 3., 1., 0.5, 1.0)), 0x00ff00);
        assert_eq!(tint(gpui_kit::hsla(2. / 3., 1., 0.5, 1.0)), 0x0000ff);
    }
}
