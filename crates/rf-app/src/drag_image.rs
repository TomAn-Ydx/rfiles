//! The drag ghost as one picture.
//!
//! Built once when a drag starts, the picture is shown inside the window as the drag preview
//! and handed to the desktop as the native drag icon when the pointer leaves the window.
//! Both are the same pixels, so the ghost keeps its size, icon, name and badges wherever
//! the pointer goes. The layout follows the folder view's own cells: the item's picture at
//! the folder's picture size, the name in the cell's typography, the link mark and the
//! "N items" count on the picture's corners, and the copy/link action mark just below the
//! pointer (the picture is held at its top-middle under the pointer).

use std::sync::Arc;

use gpui_kit::assets::IconName as L;
use gpui_kit::*;

use crate::file_drag::{Badge, Ghost, Look};
use crate::folder_view::GridStyle;
use crate::theme::Palette;

/// The picture shown inside the window: straight-alpha BGRA (GPUI's image layout).
pub struct Built {
    /// The ghost's picture, for the drag preview entity.
    pub image: Arc<RenderImage>,
    /// The logical size to draw the picture at.
    pub size: Size<Pixels>,
    /// The same picture for the platform's native drag icon (premultiplied BGRA, which is
    /// `wl_shm`'s `ARGB8888` byte order).
    pub icon: DragIcon,
}

/// Composes the ghost's picture from the dragged item's snapshot: its picture (or fallback
/// icon), its name, and the link and count badges. `window` supplies the app font and the
/// palette, so the picture matches what the folder view draws.
///
/// The in-window picture is rendered at the window's own scale; the platform drag icon is
/// rendered at a whole buffer scale, because Wayland's drag icon surface can only carry an
/// integer buffer scale, and the compositor then draws it at the same logical size.
pub fn build(ghost: &Ghost, window: &Window) -> Built {
    let scale = window.scale_factor();
    let inner = compose(ghost, window, scale);
    let icon_scale = scale.round().max(1.0);
    let icon_canvas = if (icon_scale - scale).abs() < 0.001 {
        Canvas { width: inner.width, height: inner.height, pixels: inner.pixels.clone() }
    } else {
        compose(ghost, window, icon_scale)
    };
    let (width, height) = (inner.width, inner.height);
    // Straight-alpha BGRA for the window, premultiplied for the compositor.
    let straight = unpremultiply(&inner.pixels);
    let image = image::RgbaImage::from_raw(width, height, straight)
        .map(|buf| Arc::new(RenderImage::new(vec![image::Frame::new(buf)])))
        .unwrap_or_else(|| Arc::new(RenderImage::new(Vec::<image::Frame>::new())));
    let icon = DragIcon {
        pixels: icon_canvas.pixels,
        width: icon_canvas.width,
        height: icon_canvas.height,
        scale: icon_scale as u32,
    };
    Built {
        image,
        size: size(px(width as f32 / scale), px(height as f32 / scale)),
        icon,
    }
}

/// Composes the ghost's picture at `scale` device pixels per logical pixel.
fn compose(ghost: &Ghost, window: &Window, scale: f32) -> Canvas {
    // Several items: an N×N grid of their icons, no name (see `compose_grid`).
    if ghost.count > 1 && !ghost.items.is_empty() {
        return compose_grid(ghost, window, scale);
    }
    let p = Palette::for_window(window);
    let rem = f32::from(window.rem_size());
    // The drag's own snapshot of the window's base font, not the live text style: the
    // picture is rebuilt while a badge toggles, which can happen mid-paint, where the text
    // style stack holds the element being painted's refinements. See `Ghost::font`.
    let base_font = ghost.font.clone().unwrap_or_else(|| window.text_style().font());
    let ts: &WindowTextSystem = window.text_system();
    let text_color = p.text;

    // The label's typography, as in the folder view's cells: tiles are small and centred
    // (up to two lines), cards are medium weight, and list/column rows are regular.
    let (font_size_css, font, max_lines) = match &ghost.look {
        Look::Tile { style: GridStyle::Tiles, .. } => (rem * 0.75, base_font.clone(), 2),
        Look::Tile { style: GridStyle::Cards, .. } => (
            rem * 0.875,
            Font { weight: FontWeight::MEDIUM, ..base_font.clone() },
            1,
        ),
        _ => (rem * 0.875, base_font.clone(), 1),
    };
    let font_size = px(font_size_css);
    // GPUI's default line height is the golden ratio of the font size
    let line_h = font_size_css * 1.618;

    // Geometry of the picture box and the label, in logical pixels.
    // `box` is the square the picture sits in: the picture size plus a little breathing room
    // in tiles/cards, the picture size alone in list/column rows.
    enum Flow {
        Vertical,
        Horizontal,
    }
    let (flow, pad_x, pad_y, gap, box_side, label_max_w) = match &ghost.look {
        Look::Tile { style: GridStyle::Tiles | GridStyle::Photos, tile_w, visual_px, .. } => (
            Flow::Vertical,
            4.0,
            4.0,
            4.0,
            f32::from(*visual_px) + 4.0,
            (f32::from(*tile_w) - 8.0).max(24.0),
        ),
        Look::Tile { style: GridStyle::Cards, tile_w, visual_px, .. } => (
            Flow::Horizontal,
            8.0,
            0.0,
            12.0,
            f32::from(*visual_px) + 4.0,
            (f32::from(*tile_w) - 16.0 - (f32::from(*visual_px) + 4.0) - 12.0).clamp(40.0, 420.0),
        ),
        Look::Tile { style: GridStyle::List, tile_w, visual_px, .. } => (
            Flow::Horizontal,
            8.0,
            0.0,
            8.0,
            f32::from(*visual_px),
            (f32::from(*tile_w) - 16.0 - f32::from(*visual_px) - 8.0).clamp(40.0, 420.0),
        ),
        Look::Row { icon_px } => (Flow::Horizontal, 8.0, 0.0, 8.0, f32::from(*icon_px), 420.0),
    };
    let visual_px = match &ghost.look {
        Look::Tile { visual_px, .. } => f32::from(*visual_px),
        Look::Row { icon_px } => f32::from(*icon_px),
    };
    let is_row = matches!(ghost.look, Look::Row { .. });

    // The name, fitted to the cell's width like the folder view's label.
    let lines = fit_label(ts, &ghost.name, &font, font_size, text_color, px(label_max_w), max_lines);
    let rasterized: Vec<RasterizedText> = lines
        .iter()
        .map(|line| ts.rasterize_line(line, &font, font_size, text_color, scale).unwrap_or_default())
        .collect();

    // Overall size, in logical pixels.
    let (width_css, height_css, box_x, box_y) = match flow {
        Flow::Vertical => {
            let label_h = rasterized.len() as f32 * line_h;
            // tiles keep their grid width (label_max_w is the tile width minus the padding)
            let w = label_max_w + 8.0;
            let h = pad_y * 2.0 + box_side + gap + label_h;
            (w, h, (w - box_side) / 2.0, pad_y)
        }
        Flow::Horizontal => {
            let label_w = rasterized.iter().map(|r| r.advance).fold(0.0_f32, f32::max) / scale;
            let w = pad_x * 2.0 + box_side + gap + label_w;
            let h = box_side.max(line_h);
            (w, h, pad_x, (h - box_side) / 2.0)
        }
    };
    // The picture itself is centred in its box.
    let vx = box_x + (box_side - visual_px) / 2.0;
    let vy = box_y + (box_side - visual_px) / 2.0;

    // The action badge sits just below the pointer: the ghost (and the desktop's drag icon)
    // is held at its top-middle under the pointer, so the top-centre of this picture is the
    // pointer. The cursor arrow reaches about 20 px down from the hotspot; keeping the badge
    // below that keeps it visible under the compositor's cursor. The canvas is 20 px taller
    // than the content — the content stays at the top (the ghost does not move down), and
    // the size is the same badge or not (the drag icon surface cannot be resized live).
    const ACTION_BADGE: f32 = 18.0;
    const ACTION_BADGE_TOP: f32 = 20.0;
    let content_height = height_css;
    let height_css = (content_height + 20.0).max(ACTION_BADGE_TOP + ACTION_BADGE + 2.0);

    let width = (width_css * scale).ceil().max(1.0) as u32;
    let height = (height_css * scale).ceil().max(1.0) as u32;
    let mut canvas = Canvas::new(width, height);

    // The picture, or the file-type icon when there is no picture.
    match &ghost.thumb {
        Some(image) => {
            let source = image.size(0);
            let (sw, sh) = (source.width.0.max(0) as u32, source.height.0.max(0) as u32);
            if sw > 0
                && sh > 0
                && let Some(bytes) = image.as_bytes(0)
                && bytes.len() == sw as usize * sh as usize * 4
            {
                // contain: keep the aspect ratio, fit inside the picture box
                let k = (visual_px * scale / sw as f32).min(visual_px * scale / sh as f32);
                let dw = ((sw as f32 * k).round() as u32).max(1);
                let dh = ((sh as f32 * k).round() as u32).max(1);
                let scaled = scaled_premultiplied_bgra(bytes, sw, sh, dw, dh);
                let dx = vx * scale + (visual_px * scale - dw as f32) / 2.0;
                let dy = vy * scale + (visual_px * scale - dh as f32) / 2.0;
                let radius = if ghost.is_thumb { 4.0 * scale } else { 0.0 };
                canvas.blend_image(dx, dy, dw, dh, &scaled, 1.0, radius);
            }
        }
        None => {
            // the fallback icon is smaller than the picture box, like in the cells
            let icon_size = if is_row { visual_px } else { visual_px * 0.6 };
            let colour = crate::theme::kind_color(ghost.cat, p.dark);
            let icon_dev = ((icon_size * scale).round() as u32).max(1);
            let pixels = bgra_from_rgba(&crate::window_icon::glyph_pixels(
                crate::icons::icon_for(ghost.cat),
                crate::window_icon::tint(colour),
                icon_dev,
            ));
            let dx = (vx + (visual_px - icon_size) / 2.0) * scale;
            let dy = (vy + (visual_px - icon_size) / 2.0) * scale;
            canvas.blend_image(dx, dy, icon_dev, icon_dev, &pixels, 1.0, 0.0);
        }
    }

    // The name: centered under tiles, to the right of the picture otherwise.
    let label_alpha = if ghost.dim { 0.6 } else { 1.0 };
    for (i, r) in rasterized.iter().enumerate() {
        if r.width == 0 || r.height == 0 {
            continue;
        }
        let (line_top, left) = match flow {
            Flow::Vertical => (pad_y + box_side + gap + i as f32 * line_h, (width_css - r.advance / scale) / 2.0),
            Flow::Horizontal => ((content_height - line_h) / 2.0, pad_x + box_side + gap),
        };
        // centre the font's ascent+descent in the line box, then put the baseline below it
        let baseline = line_top + (line_h - (r.ascent + r.descent) / scale) / 2.0 + r.ascent / scale;
        canvas.blend_image(
            left * scale - r.margin,
            baseline * scale - r.baseline,
            r.width,
            r.height,
            &r.pixels,
            label_alpha,
            0.0,
        );
    }

    // The badges sit on the visual element's own box, like in the folder view: the picture
    // when there is one, the smaller fallback icon otherwise.
    let (anchor_x, anchor_y, anchor_size) = if ghost.thumb.is_some() {
        (vx, vy, visual_px)
    } else {
        let icon_size = if is_row { visual_px } else { visual_px * 0.6 };
        (vx + (visual_px - icon_size) / 2.0, vy + (visual_px - icon_size) / 2.0, icon_size)
    };

    // A real symlink: the link mark on the picture's bottom-left corner, like the folder
    // view shows it.
    if ghost.symlink {
        // 12px glyph + 2px padding + 1px border on each side
        let b = 18.0 * scale;
        let bx = anchor_x * scale;
        let by = (anchor_y + anchor_size) * scale - b;
        canvas.fill_rounded_rect(bx, by, b, b, 4.0 * scale, p.card_bg, 1.0);
        canvas.stroke_rounded_rect(bx, by, b, b, 4.0 * scale, scale, p.border, 1.0);
        let glyph = ((12.0 * scale).round() as u32).max(1);
        let pixels = bgra_from_rgba(&crate::window_icon::glyph_pixels(
            L::Link,
            crate::window_icon::tint(p.text_secondary),
            glyph,
        ));
        canvas.blend_image(bx + 3.0 * scale, by + 3.0 * scale, glyph, glyph, &pixels, 1.0, 0.0);
    }

    // The action mark just below the pointer: Copy gets the Lucide plus, Link the
    // interlocked link, and nothing is drawn for Move / Ask / Off. The desktop's cursor
    // cannot carry these (the protocol has no link bit; KWin maps only copy and move), so
    // the picture says it.
    let mark = match ghost.badge {
        Badge::Copy => Some(L::Plus),
        Badge::Link => Some(L::Link2),
        Badge::None => None,
    };
    if let Some(mark) = mark {
        let b = ACTION_BADGE * scale;
        let bx = (width as f32 - b) / 2.0;
        let by = ACTION_BADGE_TOP * scale;
        canvas.fill_rounded_rect(bx, by, b, b, 4.0 * scale, p.card_bg, 1.0);
        canvas.stroke_rounded_rect(bx, by, b, b, 4.0 * scale, scale, p.border, 1.0);
        let glyph = ((12.0 * scale).round() as u32).max(1);
        let pixels = bgra_from_rgba(&crate::window_icon::glyph_pixels(
            mark,
            crate::window_icon::tint(p.text_secondary),
            glyph,
        ));
        canvas.blend_image(bx + 3.0 * scale, by + 3.0 * scale, glyph, glyph, &pixels, 1.0, 0.0);
    }

    // Several items: the count pill on the picture's top-right corner.
    if ghost.count > 1 {
        let count = crate::i18n::items(ghost.count);
        let count_font = rem * 0.75;
        let r = ts
            .rasterize_line(&count, &base_font, px(count_font), text_color, scale)
            .unwrap_or_default();
        let count_line_h = count_font * 1.618;
        // .px(3px) .py(1px) .border_1() .rounded(4px) .text_xs()
        let (pad_x, pad_y, border) = (3.0_f32, 1.0_f32, 1.0_f32);
        let bw = (r.advance / scale + (pad_x + border) * 2.0) * scale;
        let bh = (count_line_h + (pad_y + border) * 2.0) * scale;
        let bx = (anchor_x + anchor_size) * scale - bw;
        let by = anchor_y * scale;
        canvas.fill_rounded_rect(bx, by, bw, bh, 4.0 * scale, p.card_bg, 1.0);
        canvas.stroke_rounded_rect(bx, by, bw, bh, 4.0 * scale, scale, p.border, 1.0);
        let baseline_css = by / scale
            + border
            + pad_y
            + (count_line_h - (r.ascent + r.descent) / scale) / 2.0
            + r.ascent / scale;
        canvas.blend_image(
            bx + (border + pad_x) * scale - r.margin,
            baseline_css * scale - r.baseline,
            r.width,
            r.height,
            &r.pixels,
            1.0,
            0.0,
        );
    }

    canvas
}

/// The side of the square icon grid for `n` items: 2×2 up to four, 3×3 up to nine, and so on.
fn grid_side(n: usize) -> usize {
    (n as f32).sqrt().ceil() as usize
}

/// The ghost of a multi-item drag: the items' own icons in an N×N square grid (2×2, 3×3,
/// 4×4 …), no name. Each icon is drawn at the size the file list shows icons at, clamped
/// to 16–64 px: never bigger than the original, and readable even at the smallest sizes.
fn compose_grid(ghost: &Ghost, window: &Window, scale: f32) -> Canvas {
    const PAD: f32 = 8.0;
    const GAP: f32 = 4.0;
    const MIN_ICON: f32 = 16.0;
    const MAX_ICON: f32 = 64.0;

    let p = Palette::for_window(window);
    let n = ghost.items.len().max(1);
    let side = grid_side(n);
    let icon = ghost.icon_cap.clamp(MIN_ICON, MAX_ICON);
    let grid_w = side as f32 * icon + (side as f32 - 1.0) * GAP;
    let width_css = grid_w + PAD * 2.0;
    // Same slack as the single ghost: the action badge sits below the pointer, and the
    // picture is held at its top-middle under it.
    const ACTION_BADGE: f32 = 18.0;
    const ACTION_BADGE_TOP: f32 = 20.0;
    let height_css = (width_css + 20.0).max(ACTION_BADGE_TOP + ACTION_BADGE + 2.0);

    let width = (width_css * scale).ceil().max(1.0) as u32;
    let height = (height_css * scale).ceil().max(1.0) as u32;
    let mut canvas = Canvas::new(width, height);

    let icon_dev = ((icon * scale).round() as u32).max(1);
    for (i, item) in ghost.items.iter().enumerate() {
        let col = (i % side) as f32;
        let row = (i / side) as f32;
        let cell_x = PAD + col * (icon + GAP);
        let cell_y = PAD + row * (icon + GAP);
        match &item.thumb {
            Some(image) => {
                let source = image.size(0);
                let (sw, sh) = (source.width.0.max(0) as u32, source.height.0.max(0) as u32);
                if sw > 0
                    && sh > 0
                    && let Some(bytes) = image.as_bytes(0)
                    && bytes.len() == sw as usize * sh as usize * 4
                {
                    // contain: keep the aspect ratio, fit inside the cell
                    let k = (icon * scale / sw as f32).min(icon * scale / sh as f32);
                    let dw = ((sw as f32 * k).round() as u32).max(1);
                    let dh = ((sh as f32 * k).round() as u32).max(1);
                    let scaled = scaled_premultiplied_bgra(bytes, sw, sh, dw, dh);
                    let dx = cell_x * scale + (icon * scale - dw as f32) / 2.0;
                    let dy = cell_y * scale + (icon * scale - dh as f32) / 2.0;
                    let radius = if item.is_thumb { 4.0 * scale } else { 0.0 };
                    canvas.blend_image(dx, dy, dw, dh, &scaled, 1.0, radius);
                }
            }
            None => {
                // the category's icon, tinted as in the cells
                let colour = crate::theme::kind_color(item.cat, p.dark);
                let pixels = bgra_from_rgba(&crate::window_icon::glyph_pixels(
                    crate::icons::icon_for(item.cat),
                    crate::window_icon::tint(colour),
                    icon_dev,
                ));
                canvas.blend_image(cell_x * scale, cell_y * scale, icon_dev, icon_dev, &pixels, 1.0, 0.0);
            }
        }
    }

    // The action mark just below the pointer, as in the single ghost.
    let mark = match ghost.badge {
        Badge::Copy => Some(L::Plus),
        Badge::Link => Some(L::Link2),
        Badge::None => None,
    };
    if let Some(mark) = mark {
        let b = ACTION_BADGE * scale;
        let bx = (width as f32 - b) / 2.0;
        let by = ACTION_BADGE_TOP * scale;
        canvas.fill_rounded_rect(bx, by, b, b, 4.0 * scale, p.card_bg, 1.0);
        canvas.stroke_rounded_rect(bx, by, b, b, 4.0 * scale, scale, p.border, 1.0);
        let glyph = ((12.0 * scale).round() as u32).max(1);
        let pixels = bgra_from_rgba(&crate::window_icon::glyph_pixels(
            mark,
            crate::window_icon::tint(p.text_secondary),
            glyph,
        ));
        canvas.blend_image(bx + 3.0 * scale, by + 3.0 * scale, glyph, glyph, &pixels, 1.0, 0.0);
    }

    canvas
}

/// A canvas being composed: premultiplied BGRA, row-major.
struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Canvas {
    fn new(width: u32, height: u32) -> Self {
        Self { width, height, pixels: vec![0; width as usize * height as usize * 4] }
    }

    /// Blends a premultiplied BGRA image onto the canvas with its top-left at `(x, y)` (in
    /// device pixels). `alpha` fades the whole image; a `radius` above zero cuts its corners
    /// round (used for real thumbnails, like the cell's).
    fn blend_image(&mut self, x: f32, y: f32, w: u32, h: u32, pixels: &[u8], alpha: f32, radius: f32) {
        if w == 0 || h == 0 || pixels.len() != w as usize * h as usize * 4 {
            return;
        }
        let (ox, oy) = (x.round() as i32, y.round() as i32);
        for row in 0..h as i32 {
            let dy = oy + row;
            if dy < 0 || dy >= self.height as i32 {
                continue;
            }
            for col in 0..w as i32 {
                let dx = ox + col;
                if dx < 0 || dx >= self.width as i32 {
                    continue;
                }
                let mask = if radius > 0.0 {
                    rounded_coverage(col as f32 + 0.5, row as f32 + 0.5, w as f32, h as f32, radius)
                } else {
                    1.0
                };
                let fade = mask * alpha;
                if fade <= 0.0 {
                    continue;
                }
                let s = ((row as u32 * w + col as u32) * 4) as usize;
                let d = ((dy as u32 * self.width + dx as u32) * 4) as usize;
                // premultiplied source over premultiplied destination
                let inv = 1.0 - (pixels[s + 3] as f32 / 255.0) * fade;
                for c in 0..4 {
                    let src = pixels[s + c] as f32 * fade;
                    let dst = self.pixels[d + c] as f32 * inv;
                    self.pixels[d + c] = (src + dst).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

    /// Fills a rounded rectangle in `color` (straight alpha), faded by `alpha`.
    fn fill_rounded_rect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: Hsla, alpha: f32) {
        let c = color.to_rgb();
        let x0 = x.floor() as i32;
        let y0 = y.floor() as i32;
        let x1 = (x + w).ceil() as i32;
        let y1 = (y + h).ceil() as i32;
        for dy in y0.max(0)..y1.min(self.height as i32) {
            for dx in x0.max(0)..x1.min(self.width as i32) {
                let cov = rounded_coverage(dx as f32 + 0.5 - x, dy as f32 + 0.5 - y, w, h, radius);
                let sa = cov * alpha * c.a;
                if sa <= 0.0 {
                    continue;
                }
                let d = ((dy as u32 * self.width + dx as u32) * 4) as usize;
                let inv = 1.0 - sa;
                let src = [c.b * sa, c.g * sa, c.r * sa, sa];
                for ch in 0..4 {
                    let dst = self.pixels[d + ch] as f32 * inv;
                    self.pixels[d + ch] = (src[ch] * 255.0 + dst).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

    /// Draws a border `border` device pixels wide just inside a rounded rectangle.
    #[allow(clippy::too_many_arguments)]
    fn stroke_rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        border: f32,
        color: Hsla,
        alpha: f32,
    ) {
        let c = color.to_rgb();
        let x0 = x.floor() as i32;
        let y0 = y.floor() as i32;
        let x1 = (x + w).ceil() as i32;
        let y1 = (y + h).ceil() as i32;
        for dy in y0.max(0)..y1.min(self.height as i32) {
            for dx in x0.max(0)..x1.min(self.width as i32) {
                let px_ = dx as f32 + 0.5 - x;
                let py_ = dy as f32 + 0.5 - y;
                let outer = rounded_coverage(px_, py_, w, h, radius);
                let inner = rounded_coverage(
                    px_ - border,
                    py_ - border,
                    w - 2.0 * border,
                    h - 2.0 * border,
                    (radius - border).max(0.0),
                );
                let cov = (outer - inner).max(0.0);
                let sa = cov * alpha * c.a;
                if sa <= 0.0 {
                    continue;
                }
                let d = ((dy as u32 * self.width + dx as u32) * 4) as usize;
                let inv = 1.0 - sa;
                let src = [c.b * sa, c.g * sa, c.r * sa, sa];
                for ch in 0..4 {
                    let dst = self.pixels[d + ch] as f32 * inv;
                    self.pixels[d + ch] = (src[ch] * 255.0 + dst).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

/// Coverage (0..1) of the pixel at `(px, py)` by a rounded rectangle of size `w × h` and
/// corner `radius`; `(px, py)` is relative to the rectangle's top-left. The edge is
/// anti-aliased over one pixel.
fn rounded_coverage(px: f32, py: f32, w: f32, h: f32, radius: f32) -> f32 {
    if w <= 0.0 || h <= 0.0 {
        return 0.0;
    }
    let r = radius.min(w / 2.0).min(h / 2.0).max(0.0);
    // signed distance to the rounded rectangle: negative inside, positive outside
    let qx = (px - w / 2.0).abs() - (w / 2.0 - r);
    let qy = (py - h / 2.0).abs() - (h / 2.0 - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    let dist = outside + inside - r;
    (0.5 - dist).clamp(0.0, 1.0)
}

/// tiny-skia (and so the Lucide glyphs) returns premultiplied RGBA; the canvas is BGRA.
fn bgra_from_rgba(rgba: &[u8]) -> Vec<u8> {
    let mut out = rgba.to_vec();
    for pixel in out.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    out
}

/// Straight-alpha BGRA → premultiplied BGRA.
fn premultiply(bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    for pixel in out.chunks_exact_mut(4) {
        let a = pixel[3] as u32;
        pixel[0] = (pixel[0] as u32 * a / 255) as u8;
        pixel[1] = (pixel[1] as u32 * a / 255) as u8;
        pixel[2] = (pixel[2] as u32 * a / 255) as u8;
    }
    out
}

/// Premultiplied BGRA → straight-alpha BGRA (what GPUI's image element expects).
fn unpremultiply(bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    for pixel in out.chunks_exact_mut(4) {
        let a = pixel[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut pixel[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    out
}

/// Scale a straight-alpha BGRA picture to `dw × dh`, premultiplying first so transparent
/// edges stay clean.
fn scaled_premultiplied_bgra(bytes: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let premul = premultiply(bytes);
    let Some(buffer) = image::RgbaImage::from_raw(sw, sh, premul) else {
        return Vec::new();
    };
    image::imageops::resize(&buffer, dw, dh, image::imageops::FilterType::Triangle).into_raw()
}

/// The width of `text` laid out on one line, in logical pixels.
fn measure(ts: &WindowTextSystem, text: &str, font: &Font, font_size: Pixels, color: Hsla) -> Pixels {
    let run = TextRun {
        len: text.len(),
        font: font.clone(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    ts.layout_line(text, font_size, &[run], None).width
}

/// Fit a name into `max_w` on at most `max_lines` lines, breaking at a space when it can and
/// ending the last line in "…" when it doesn't fit — like the folder view's cell label.
fn fit_label(
    ts: &WindowTextSystem,
    text: &str,
    font: &Font,
    font_size: Pixels,
    color: Hsla,
    max_w: Pixels,
    max_lines: usize,
) -> Vec<String> {
    let fits = |s: &str| measure(ts, s, font, font_size, color) <= max_w;
    if fits(text) || max_lines <= 1 {
        return vec![ellipsize(ts, text, font, font_size, color, max_w)];
    }
    // the longest prefix that fits on the first line
    let mut cut = text.len();
    while cut > 0 && !fits(text[..cut].trim_end()) {
        match text[..cut].char_indices().next_back() {
            Some((prev, _)) => cut = prev,
            None => {
                cut = 0;
                break;
            }
        }
    }
    // prefer to break at a space
    let break_at = text[..cut].rfind(' ').filter(|&i| i > 0).map(|i| i + 1).unwrap_or(cut);
    let first = text[..break_at].trim_end().to_string();
    let rest = text[break_at..].trim_start();
    if rest.is_empty() {
        vec![first]
    } else {
        vec![first, ellipsize(ts, rest, font, font_size, color, max_w)]
    }
}

/// `text` cut short with "…" when it is wider than `max_w`.
fn ellipsize(
    ts: &WindowTextSystem,
    text: &str,
    font: &Font,
    font_size: Pixels,
    color: Hsla,
    max_w: Pixels,
) -> String {
    if measure(ts, text, font, font_size, color) <= max_w {
        return text.to_string();
    }
    let mut cut = text.len();
    loop {
        match text[..cut].char_indices().next_back() {
            Some((prev, _)) => cut = prev,
            None => return "…".to_string(),
        }
        let candidate = format!("{}…", text[..cut].trim_end());
        if measure(ts, &candidate, font, font_size, color) <= max_w {
            return candidate;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Canvas, grid_side, rounded_coverage, unpremultiply};

    /// The icon grid is a square: 2×2 up to four items, 3×3 up to nine, and so on.
    #[test]
    fn grid_is_square() {
        assert_eq!(grid_side(1), 1);
        assert_eq!(grid_side(2), 2);
        assert_eq!(grid_side(4), 2);
        assert_eq!(grid_side(5), 3);
        assert_eq!(grid_side(9), 3);
        assert_eq!(grid_side(10), 4);
        assert_eq!(grid_side(16), 4);
        assert_eq!(grid_side(17), 5);
    }

    /// A rounded rectangle covers its middle and leaves its corners empty.
    #[test]
    fn rounded_rect_covers_middle_only() {
        assert!(rounded_coverage(10.0, 10.0, 20.0, 20.0, 4.0) > 0.99);
        assert_eq!(rounded_coverage(0.1, 0.1, 20.0, 20.0, 4.0), 0.0);
        // beyond the rectangle
        assert_eq!(rounded_coverage(25.0, 10.0, 20.0, 20.0, 4.0), 0.0);
    }

    /// Straight-alpha and premultiplied bytes round-trip through the two helpers.
    #[test]
    fn alpha_round_trip() {
        let straight = [10u8, 20, 30, 128];
        let premul = super::premultiply(&straight);
        assert_eq!(premul[3], 128);
        assert!(premul[0] < 10 && premul[1] < 20 && premul[2] < 30);
        let back = unpremultiply(&premul);
        assert_eq!(back, straight);
    }

    /// Filling blends over what is already on the canvas.
    #[test]
    fn fill_blends_over() {
        let mut canvas = Canvas::new(4, 4);
        // a half-transparent white pixel lands as grey on the empty (transparent) canvas
        canvas.fill_rounded_rect(0.0, 0.0, 4.0, 4.0, 0.0, gpui_kit::hsla(0.0, 0.0, 1.0, 0.5), 1.0);
        let pixel = &canvas.pixels[0..4];
        assert!(pixel[3] > 120 && pixel[3] < 136, "alpha {pixel:?}");
        assert!(pixel[0] > 120 && pixel[0] < 136, "colour {pixel:?}");
    }
}
