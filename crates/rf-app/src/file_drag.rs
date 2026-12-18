//! Dragging files, with GPUI's own drag.
//!
//! Every drop target takes `ExternalPaths` (what other apps drop), so our drags carry that
//! type too: then dropping on a folder, a tab, the sidebar or another window works with the
//! same handlers. A row's drag value is only its own path (built every frame, so it must be
//! cheap); when the drag starts, the whole selection it belongs to is recorded here, and
//! drops expand that one path back to it ([`take`]). Leaving the window hands the files to
//! the desktop as a native drag (GPUI does that on Wayland; X11 isn't supported by GPUI).

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use parking_lot::Mutex;

use crate::folder_view::GridStyle;
use crate::icons::Category;

/// The drag in progress: (the row's path, everything dragged).
static DRAG: Mutex<Option<(PathBuf, Vec<PathBuf>)>> = Mutex::new(None);

/// The drag of `anchor` started; `items` are all the files it carries.
pub fn begin(anchor: PathBuf, items: Vec<PathBuf>) {
    *DRAG.lock() = Some((anchor, items));
}

/// The files of a drop (ours expanded to the whole selection) — once: the record is cleared.
pub fn take(p: &ExternalPaths) -> Vec<PathBuf> {
    let mut d = DRAG.lock();
    match d.take() {
        Some((anchor, items)) if p.paths() == std::slice::from_ref(&anchor) => items,
        _ => p.paths().to_vec(),
    }
}

/// Like [`take`], for hovering (the record stays).
pub fn peek(p: &ExternalPaths) -> Vec<PathBuf> {
    match &*DRAG.lock() {
        Some((anchor, items)) if p.paths() == std::slice::from_ref(anchor) => items.clone(),
        _ => p.paths().to_vec(),
    }
}

/// What the desktop gets when the drag leaves the window.
pub fn payload(p: &ExternalPaths) -> Option<ExternalDragPayload> {
    let items = peek(p);
    (!items.is_empty()).then(|| ExternalDragPayload::Files(FileDragPaths::new(items.into_iter().map(|p| {
        let dir = p.is_dir();
        (p, dir)
    }))))
}

/// How the ghost should be shaped: like a grid tile of the folder's current view, or like a
/// details/column row.
#[derive(Debug, Clone)]
pub enum Look {
    /// A grid tile: the folder's current style, tile width and picture size.
    Tile { style: GridStyle, tile_w: Pixels, visual_px: Pixels, thumb_px: u32 },
    /// A details or column row: a small picture and the name.
    Row { icon_px: Pixels },
}

/// The drag ghost: the dragged item's own picture and name, in the folder view's shape and
/// look - not a card of its own. The folder view snapshots the item's visuals at drag start
/// (the preview is a standalone entity), then renders them here.
pub struct Ghost {
    pub name: SharedString,
    /// The file's picture or thumbnail, when the folder view has one.
    pub thumb: Option<Arc<RenderImage>>,
    /// The file's category: picks the fallback icon and its color.
    pub cat: Category,
    /// A real thumbnail (image/video/pdf): rounded corners, like the cell's.
    pub is_thumb: bool,
    pub symlink: bool,
    /// Hidden, cloud placeholder or cut: dimmed, like the cell's.
    pub dim: bool,
    /// How many items the drag carries; more than one shows a count badge.
    pub count: usize,
    pub look: Look,
}

impl Ghost {
    /// The fallback when the item can't be read: just the count.
    pub fn plain(count: usize, look: Look) -> Self {
        Self {
            name: SharedString::from(crate::i18n::items(count)),
            thumb: None,
            cat: Category::Other,
            is_thumb: false,
            symlink: false,
            dim: false,
            count,
            look,
        }
    }
}

impl Render for Ghost {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = crate::theme::Palette::for_window(window);
        let look = self.look.clone();
        let (visual_px, is_row) = match &look {
            Look::Tile { visual_px, .. } => (*visual_px, false),
            Look::Row { icon_px } => (*icon_px, true),
        };
        // the picture or the file-type icon, exactly as the folder view draws it
        let mut visual: AnyElement = match &self.thumb {
            Some(im) => img(im.clone())
                .size(visual_px)
                .object_fit(ObjectFit::Contain)
                .when(self.is_thumb, |i| i.rounded(px(4.)))
                .into_any_element(),
            None => Icon::new(crate::icons::icon_for(self.cat))
                .size(if is_row { visual_px } else { visual_px * 0.6 })
                .text_color(crate::theme::kind_color(self.cat, p.dark))
                .into_any_element(),
        };
        // a symbolic link: a badge on the icon's corner
        if self.symlink {
            visual = div()
                .relative()
                .child(visual)
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .bottom_0()
                        .p(px(2.))
                        .rounded(px(4.))
                        .bg(p.card_bg)
                        .border_1()
                        .border_color(p.border)
                        .child(Icon::new(L::Link).size(px(12.)).text_color(p.text_secondary)),
                )
                .into_any_element();
        }
        // several items: the count on the other corner
        if self.count > 1 {
            visual = div()
                .relative()
                .child(visual)
                .child(
                    div()
                        .absolute()
                        .right_0()
                        .bottom_0()
                        .px(px(3.))
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(p.card_bg)
                        .border_1()
                        .border_color(p.border)
                        .text_xs()
                        .child(crate::i18n::items(self.count)),
                )
                .into_any_element();
        }
        // the name, in the tile's or the row's typography
        let label = match &look {
            Look::Tile { style: GridStyle::Tiles, .. } => div()
                .w_full()
                .text_xs()
                .text_center()
                .line_clamp(2)
                .text_ellipsis()
                .when(self.dim, |d| d.opacity(0.6))
                .child(self.name.clone())
                .into_any_element(),
            Look::Tile { style: GridStyle::Cards, .. } => div()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .when(self.dim, |d| d.opacity(0.6))
                .child(self.name.clone())
                .into_any_element(),
            _ => div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .when(self.dim, |d| d.opacity(0.6))
                .child(self.name.clone())
                .into_any_element(),
        };
        match look {
            Look::Tile { style: GridStyle::Tiles, tile_w, visual_px, .. } => v_flex()
                .p_1()
                .gap_1()
                .items_center()
                .w(tile_w)
                .child(div().size(visual_px + px(4.)).flex().items_center().justify_center().child(visual))
                .child(label)
                .into_any_element(),
            Look::Tile { style: GridStyle::Cards, visual_px, .. } => h_flex()                .px_2()
                .gap_3()
                .items_center()
                .child(div().size(visual_px + px(4.)).flex_shrink_0().flex().items_center().justify_center().child(visual))
                .child(label)
                .into_any_element(),
            Look::Tile { style: GridStyle::List, visual_px, .. } => h_flex()
                .px_2()
                .gap_2()
                .items_center()
                .child(div().size(visual_px).flex_shrink_0().flex().items_center().justify_center().child(visual))
                .child(label)
                .into_any_element(),
            Look::Row { icon_px, .. } => h_flex()
                .px_2()
                .gap_2()
                .items_center()
                .child(div().size(icon_px).flex_shrink_0().flex().items_center().justify_center().child(visual))
                .child(label)
                .into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{begin, peek, take};
    use gpui_kit::ExternalPaths;
    use std::path::PathBuf;

    #[test]
    fn a_row_stands_for_its_selection() {
        let (a, b) = (PathBuf::from("/d/a"), PathBuf::from("/d/b"));
        begin(a.clone(), vec![a.clone(), b.clone()]);
        let row = ExternalPaths(vec![a.clone()].into());
        assert_eq!(peek(&row), [a.clone(), b.clone()]);
        // another app's drop of other files is left alone
        assert_eq!(peek(&ExternalPaths(vec![b.clone()].into())), [b.clone()]);
        assert_eq!(take(&row), [a.clone(), b]);
        // used up
        assert_eq!(take(&row), [a]);
    }
}