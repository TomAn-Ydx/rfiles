//! Dragging files, with GPUI's own drag.
//!
//! Every drop target takes `ExternalPaths` (what other apps drop), so our drags carry that
//! type too: then dropping on a folder, a tab, the sidebar or another window works with the
//! same handlers. A row's drag value is only its own path (built every frame, so it must be
//! cheap); when the drag starts, the whole selection it belongs to is recorded here, and
//! drops expand that one path back to it ([`take`]). Leaving the window hands the files to
//! the desktop as a native drag (GPUI does that on Wayland; X11 isn't supported by GPUI).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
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

thread_local! {
    /// The ghost of the drag in progress (right-button drags have their own), so the badge can
    /// be redrawn while the pointer moves.
    static GHOST: RefCell<Option<Entity<Ghost>>> = const { RefCell::new(None) };
    /// The right-button drag (see [`right_begin`]).
    static RIGHT: RefCell<Option<RightDrag>> = const { RefCell::new(None) };
}

/// The drag of `anchor` started; `items` are all the files it carries.
pub fn begin(anchor: PathBuf, items: Vec<PathBuf>, ghost: Option<Entity<Ghost>>) {
    *DRAG.lock() = Some((anchor, items));
    GHOST.with(|g| *g.borrow_mut() = ghost);
    *ACTION.lock() = None;
    *HOVER.lock() = None;
}

/// The files of a drop (ours expanded to the whole selection) — once: the record is cleared.
pub fn take(p: &ExternalPaths) -> Vec<PathBuf> {
    *ACTION.lock() = None;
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

/// The files the drag in progress carries (for the ghost's badge; `[]` when another app drags).
pub fn sources() -> Vec<PathBuf> {
    DRAG.lock().as_ref().map(|(_, items)| items.clone()).unwrap_or_default()
}

/// What the desktop gets when the drag leaves the window.
pub fn payload(p: &ExternalPaths) -> Option<ExternalDragPayload> {
    let items = peek(p);
    (!items.is_empty()).then(|| ExternalDragPayload::Files(FileDragPaths::new(items.into_iter().map(|p| {
        let dir = p.is_dir();
        (p, dir)
    }))))
}

// ---------------------------------------------------------------------------------------------
// The drop rules (Settings → Drag and drop)
// ---------------------------------------------------------------------------------------------

/// What a drop does, after the rules and the modifier keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Copy,
    Move,
    /// A symbolic link.
    Link,
    /// Ask: the drop menu (Copy here / Move here / Create link / Cancel).
    Ask,
}

/// The modifier keys a drop carried (Linux: the last ones the window saw, see `crate::sys`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Mods {
    pub fn held() -> Self {
        Self { ctrl: crate::sys::ctrl_down(), shift: crate::sys::shift_down(), alt: crate::sys::alt_down() }
    }
}

/// What dropping `sources` on `dest` does: Ctrl+Shift is a link (as it has always been), then
/// Alt, Ctrl and Shift, and the drive rules when no key is held. `None` = nothing happens.
pub fn action(sources: &[PathBuf], dest: &Path, mods: Mods, s: &crate::settings::Settings) -> Option<Action> {
    fn pick(a: crate::settings::DndAction) -> Option<Action> {
        match a {
            crate::settings::DndAction::Copy => Some(Action::Copy),
            crate::settings::DndAction::Move => Some(Action::Move),
            crate::settings::DndAction::Link => Some(Action::Link),
            crate::settings::DndAction::Ask => Some(Action::Ask),
            crate::settings::DndAction::Off => None,
        }
    }
    if mods.ctrl && mods.shift {
        return Some(Action::Link);
    }
    for (held, a) in [(mods.alt, s.dnd_alt), (mods.ctrl, s.dnd_ctrl), (mods.shift, s.dnd_shift)] {
        if held
            && let Some(a) = pick(a)
        {
            return Some(a);
        }
    }
    let same = rf_linux::dnd::same_device(sources.first()?, dest);
    pick(if same { s.dnd_same_drive } else { s.dnd_other_drive })
}

/// Runs the drop: copy, move or link into `dest`; `Ask` opens the drop menu at the pointer.
pub fn perform(cx: &mut App, sources: Vec<PathBuf>, dest: PathBuf, act: Option<Action>, window: &mut Window) {
    match act {
        Some(Action::Copy) => crate::status_center::transfer(cx, rf_linux::fileops::Transfer::Copy, sources, dest),
        Some(Action::Move) => crate::status_center::transfer(cx, rf_linux::fileops::Transfer::Move, sources, dest),
        Some(Action::Link) => crate::ops::links_op(cx, vec![(dest, sources)], |_, _| {}),
        Some(Action::Ask) => drop_menu(sources, dest, window, cx),
        None => {}
    }
}

/// The drop menu (Settings → Drag and drop: "Ask", and the right-button drag): what to do with
/// the files over a folder.
pub fn drop_menu(sources: Vec<PathBuf>, dest: PathBuf, window: &mut Window, cx: &mut App) {
    use crate::fluent_menu::{Item, Menu, MenuIcon};
    let menu = Menu {
        quick: Vec::new(),
        items: vec![
            Item::action(crate::t!("Copy here"), MenuIcon::Lucide(L::Copy), {
                let (s, d) = (sources.clone(), dest.clone());
                move |_, cx| crate::status_center::transfer(cx, rf_linux::fileops::Transfer::Copy, s.clone(), d.clone())
            }),
            Item::action(crate::t!("Move here"), MenuIcon::Lucide(L::FolderInput), {
                let (s, d) = (sources.clone(), dest.clone());
                move |_, cx| crate::status_center::transfer(cx, rf_linux::fileops::Transfer::Move, s.clone(), d.clone())
            }),
            Item::action(crate::t!("Create link"), MenuIcon::Lucide(L::Link), {
                let (s, d) = (sources, dest);
                move |_, cx| crate::ops::links_op(cx, vec![(d.clone(), s.clone())], |_, _| {})
            }),
            Item::Separator,
            Item::action(crate::t!("Cancel"), MenuIcon::Lucide(L::X), |_, _| {}),
        ],
    };
    crate::fluent_menu::show(menu, window.mouse_position(), window, cx);
}

// ---------------------------------------------------------------------------------------------
// The ghost's badge: what a drop here would do
// ---------------------------------------------------------------------------------------------

static ACTION: Mutex<Option<Action>> = Mutex::new(None);
/// The folder under the pointer during a drag (the badge's answer follows it).
static HOVER: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn action_now() -> Option<Action> {
    ACTION.lock().clone()
}

/// The pointer is over `dest` during a drag (or over nothing that takes a drop): the badge
/// follows what a drop there would do. Called from the drop targets' `drag_over`; the ghost
/// itself is redrawn by [`refresh`].
pub fn hover(dest: Option<PathBuf>) {
    *HOVER.lock() = dest;
}

/// Recomputes the badge from the folder under the pointer and the keys held, and redraws the
/// ghost when it changed.
pub fn refresh(cx: &mut App) {
    let act = {
        let (dest, src) = (HOVER.lock().clone(), sources());
        match (dest, src.first()) {
            (Some(dest), Some(src)) => {
                let s = cx.global::<crate::settings::Settings>();
                action(std::slice::from_ref(src), &dest, Mods::held(), s)
            }
            _ => None,
        }
    };
    if *ACTION.lock() == act {
        return;
    }
    *ACTION.lock() = act;
    if let Some(g) = GHOST.with(|g| g.borrow().clone()) {
        g.update(cx, |_, cx| cx.notify());
    }
}

// ---------------------------------------------------------------------------------------------
// The right-button drag (Settings → Drag and drop)
// ---------------------------------------------------------------------------------------------

/// How far the right button has to move for the press to become a drag.
const RIGHT_THRESHOLD: f64 = 6.;

/// The files under the right button, and its ghost.
pub struct RightDrag {
    pub sources: Vec<PathBuf>,
    pub ghost: Entity<Ghost>,
    /// Where the button went down (window coordinates).
    pub start: Point<Pixels>,
    /// Past the threshold: a drag, not a right-click.
    pub active: bool,
}

/// The right button went down on files: the drag starts when the button moves far enough.
pub fn right_begin(sources: Vec<PathBuf>, ghost: Entity<Ghost>, start: Point<Pixels>) {
    RIGHT.with(|r| *r.borrow_mut() = Some(RightDrag { sources, ghost, start, active: false }));
}

/// A mouse move while the right button is down: past the threshold it becomes a drag. Returns
/// whether the ghost has to appear or go away now.
pub fn right_move(pos: Point<Pixels>) -> bool {
    let mut changed = false;
    RIGHT.with(|r| {
        if let Some(d) = r.borrow_mut().as_mut() {
            let moved = (pos - d.start).magnitude() > RIGHT_THRESHOLD;
            if d.active != moved {
                d.active = moved;
                changed = true;
            }
        }
    });
    changed
}

/// Whether the right button is dragging files right now (the window draws the ghost then).
pub fn right_active() -> bool {
    RIGHT.with(|r| r.borrow().as_ref().is_some_and(|d| d.active))
}

/// Whether a right press is being tracked (a drag may still start from it).
pub fn right_present() -> bool {
    RIGHT.with(|r| r.borrow().is_some())
}

/// The right drag's ghost, when it is being dragged.
pub fn right_ghost() -> Option<Entity<Ghost>> {
    if !right_active() {
        return None;
    }
    RIGHT.with(|r| r.borrow().as_ref().map(|d| d.ghost.clone()))
}

/// Clears the right-button drag (released somewhere else, or let go outside the window).
pub fn right_end() {
    RIGHT.with(|r| *r.borrow_mut() = None);
}

/// The right button was released over `dest` (a folder, or `None` for nowhere it could go): a
/// drag asks what to do with the files, a plain right-click leaves the caller's own menu to it.
/// `true` = handled, the caller must not open its menu.
pub fn right_release(dest: Option<&Path>, window: &mut Window, cx: &mut App) -> bool {
    let Some(d) = RIGHT.with(|r| r.borrow_mut().take()) else { return false };
    if !d.active {
        return false;
    }
    if let Some(dest) = dest
        && !d.sources.is_empty()
        && !rf_linux::dnd::is_invalid_drop(&d.sources, dest)
    {
        drop_menu(d.sources, dest.to_path_buf(), window, cx);
    }
    true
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

/// A small badge on the picture's corner: bottom right, or top right when `top`.
fn with_badge(visual: AnyElement, p: &crate::theme::Palette, top: bool, inner: impl IntoElement) -> AnyElement {
    let mut badge = div()
        .absolute()
        .right_0()
        .px(px(3.))
        .py(px(1.))
        .rounded(px(4.))
        .bg(p.card_bg)
        .border_1()
        .border_color(p.border)
        .text_xs();
    badge = if top { badge.top_0() } else { badge.bottom_0() };
    div().relative().child(visual).child(badge.child(inner)).into_any_element()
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
        // what a drop here would do (Settings → Drag and drop): a "+" for a copy, a link symbol
        // for a link, nothing for a move
        match action_now() {
            Some(Action::Copy) => visual = with_badge(visual, &p, false, div().child(Icon::new(L::Plus).size(px(11.)).text_color(p.text_secondary))),
            Some(Action::Link) => visual = with_badge(visual, &p, false, div().child(Icon::new(L::Link).size(px(11.)).text_color(p.text_secondary))),
            _ => {}
        }
        // several items: the count on the other corner
        if self.count > 1 {
            visual = with_badge(visual, &p, true, div().child(SharedString::from(crate::i18n::items(self.count))));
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
    use super::{Mods, action, begin, peek, take, Action};
    use gpui_kit::ExternalPaths;
    use std::path::PathBuf;

    #[test]
    fn a_row_stands_for_its_selection() {
        let (a, b) = (PathBuf::from("/d/a"), PathBuf::from("/d/b"));
        begin(a.clone(), vec![a.clone(), b.clone()], None);
        let row = ExternalPaths(vec![a.clone()].into());
        assert_eq!(peek(&row), [a.clone(), b.clone()]);
        // another app's drop of other files is left alone
        assert_eq!(peek(&ExternalPaths(vec![b.clone()].into())), [b.clone()]);
        assert_eq!(take(&row), [a.clone(), b]);
        // used up
        assert_eq!(take(&row), [a]);
    }

    #[test]
    fn the_rules_follow_the_settings() {
        use crate::settings::{DndAction, Settings};
        let s = Settings::default();
        let dest = PathBuf::from("/nowhere/b");
        // no key and no known device (the paths don't exist): the other-drive rule, a copy
        assert_eq!(action(&[PathBuf::from("/nowhere/a")], &dest, Mods::default(), &s), Some(Action::Copy));
        // the keys force their action
        assert_eq!(action(&[PathBuf::from("/nowhere/a")], &dest, Mods { ctrl: true, ..Mods::default() }, &s), Some(Action::Copy));
        assert_eq!(action(&[PathBuf::from("/nowhere/a")], &dest, Mods { shift: true, ..Mods::default() }, &s), Some(Action::Move));
        assert_eq!(action(&[PathBuf::from("/nowhere/a")], &dest, Mods { alt: true, ..Mods::default() }, &s), Some(Action::Link));
        // Ctrl+Shift: a link (as it has been)
        assert_eq!(action(&[PathBuf::from("/nowhere/a")], &dest, Mods { ctrl: true, shift: true, ..Mods::default() }, &s), Some(Action::Link));
        // a key set to Off falls back to the drive rule
        let mut off = Settings::default();
        off.dnd_alt = DndAction::Off;
        assert_eq!(action(&[PathBuf::from("/nowhere/a")], &dest, Mods { alt: true, ..Mods::default() }, &off), Some(Action::Copy));
        // "Ask" asks, and the same drive moves
        let mut ask = Settings::default();
        ask.dnd_same_drive = DndAction::Ask;
        let tmp = std::env::temp_dir().join(format!("rf-dnd-rules-{}", std::process::id()));
        std::fs::create_dir_all(tmp.join("b")).unwrap();
        std::fs::write(tmp.join("a.txt"), b"x").unwrap();
        assert_eq!(action(&[tmp.join("a.txt")], &tmp.join("b"), Mods::default(), &s), Some(Action::Move));
        assert_eq!(action(&[tmp.join("a.txt")], &tmp.join("b"), Mods::default(), &ask), Some(Action::Ask));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}