//! Dragging files, with GPUI's own drag.
//!
//! Every drop target takes `ExternalPaths` (what other apps drop), so our drags carry that
//! type too: then dropping on a folder, a tab, the sidebar or another window works with the
//! same handlers. A row's drag value is only its own path (built every frame, so it must be
//! cheap); when the drag starts, the whole selection it belongs to is recorded here, and
//! drops expand that one path back to it ([`take`]). Leaving the window hands the files to
//! the desktop as a native drag (GPUI does that on Wayland; X11 isn't supported by GPUI).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::assets::IconName as L;
use gpui_kit::*;
use parking_lot::Mutex;

use crate::folder_view::GridStyle;
use crate::icons::Category;

/// The drag in progress: the row's path, everything dragged, and the picture the desktop
/// shows under the pointer once the drag leaves the window.
struct Current {
    anchor: PathBuf,
    items: Vec<PathBuf>,
    /// The ghost's snapshot, so the picture can be rebuilt when the action badge toggles.
    ghost: Ghost,
    /// The ghost's picture, premultiplied BGRA, handed to the desktop as the native drag
    /// icon when the pointer leaves the window. Kept current as the badge toggles, so the
    /// hand-over always carries the picture that matches the keys held.
    icon: Option<DragIcon>,
    /// The badge `icon` was composed for. Set when the picture is stored — also when no
    /// session ran to push it to, since the hand-over carries the picture — and left at the
    /// old value when the push to a running session fails, so the next event retries (see
    /// `sync_ghost_badge`).
    icon_badge: Badge,
}

static DRAG: Mutex<Option<Current>> = Mutex::new(None);
/// The in-window drag preview entity, so the ghost can be swapped live when the badge
/// toggles while the drag is still GPUI's own (before the hand-over to the desktop).
static PREVIEW: Mutex<Option<WeakEntity<Ghost>>> = Mutex::new(None);

/// The mark on the ghost's picture saying what the drop would do: `+` for a copy, the
/// interlocked link for a link, nothing for move / ask / off. It replaces the cursor, which
/// the desktop owns during a native drag (and which the protocol has no link shape for).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Badge {
    #[default]
    None,
    Copy,
    Link,
}

impl Badge {
    fn from_action(act: Option<Action>) -> Self {
        match act {
            Some(Action::Copy) => Badge::Copy,
            Some(Action::Link) => Badge::Link,
            _ => Badge::None,
        }
    }
}

/// The drag of `anchor` started; `items` are all the files it carries, `ghost` is its snapshot
/// (for rebuilding the picture), `icon` the ghost's picture (handed to the desktop as the
/// native drag icon when the pointer leaves the window).
pub fn begin(anchor: PathBuf, items: Vec<PathBuf>, ghost: Ghost, icon: Option<DragIcon>) {
    // TEMP (drag-debug)
    crate::dbg_log(&format!("drag begin: {} item(s)", items.len()));
    let badge = ghost.badge;
    *DRAG.lock() = Some(Current { anchor, items, ghost, icon, icon_badge: badge });
    *PREVIEW.lock() = None;
    *HOVER.lock() = None;
}

/// Registers the drag preview entity GPUI paints inside the window, so the picture can be
/// replaced in place when the action badge changes before the drag leaves the window.
pub fn attach_preview(preview: WeakEntity<Ghost>) {
    *PREVIEW.lock() = Some(preview);
}

/// The files of a drop (ours expanded to the whole selection) — once: the record is cleared.
pub fn take(p: &ExternalPaths) -> Vec<PathBuf> {
    let mut d = DRAG.lock();
    match d.take() {
        Some(cur) if p.paths() == std::slice::from_ref(&cur.anchor) => cur.items,
        _ => p.paths().to_vec(),
    }
}

/// Like [`take`], for hovering (the record stays).
pub fn peek(p: &ExternalPaths) -> Vec<PathBuf> {
    match &*DRAG.lock() {
        Some(cur) if p.paths() == std::slice::from_ref(&cur.anchor) => cur.items.clone(),
        _ => p.paths().to_vec(),
    }
}

/// The files the drag in progress carries (for the rules; `[]` when another app drags).
pub fn sources() -> Vec<PathBuf> {
    DRAG.lock().as_ref().map(|cur| cur.items.clone()).unwrap_or_default()
}

/// One of our drags is in progress (a row was grabbed and not dropped yet).
pub fn dragging() -> bool {
    DRAG.lock().is_some()
}

/// Drops the record of a drag that ended outside our window (where no drop handler runs).
/// While the platform owns a drag the record must live, though: the drag may come back into
/// a window (the take-back) or land in another one, and the cursor rules read the record —
/// `has_active_drag` alone is false the whole time the platform owns it, which would wipe
/// the record mid-drag on the next (possibly synthetic) mouse move.
pub fn forget_stale(cx: &App) {
    if !cx.has_active_drag() && !cx.platform_drag_active() && DRAG.lock().is_some() {
        *DRAG.lock() = None;
        *PREVIEW.lock() = None;
        *HOVER.lock() = None;
    }
}

/// What the desktop gets when the drag leaves the window: the files, the ghost's picture
/// as the drag icon the compositor moves under the pointer, and the drag actions to offer.
/// The hand-over is the last chance to carry the right picture, so the link badge is
/// reconciled here once more: a flip that raced the promotion — the pointer's last move
/// inside changed the folder under it and left the window at once — would otherwise reach
/// the desktop stale.
pub fn payload(
    p: &ExternalPaths,
    window: &mut Window,
    cx: &mut App,
) -> Option<ExternalDragPayload> {
    let items = peek(p);
    if items.is_empty() {
        return None;
    }
    sync_ghost_badge(window, cx);
    let paths = FileDragPaths::new(items.into_iter().map(|p| {
        let dir = p.is_dir();
        (p, dir)
    }));
    let icon = DRAG.lock().as_ref().and_then(|cur| cur.icon.clone());
    // The actions the desktop is offered when the drag starts: copy and move, the two the
    // protocol can express, kept unchanged for the whole gesture. Which action a drop into
    // another app performs stays the target's call; drops into rfiles follow the settings
    // and keys (see `action`), and the ghost's badge says which one a drop would be.
    let actions = DragActions::new(DragActions::COPY | DragActions::MOVE);
    Some(ExternalDragPayload::Files {
        paths,
        icon,
        actions,
    })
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

fn pick(a: crate::settings::DndAction) -> Option<Action> {
    match a {
        crate::settings::DndAction::Copy => Some(Action::Copy),
        crate::settings::DndAction::Move => Some(Action::Move),
        crate::settings::DndAction::Link => Some(Action::Link),
        crate::settings::DndAction::Ask => Some(Action::Ask),
        crate::settings::DndAction::Off => None,
    }
}

/// What the keys held say a drop would do, on their own: Ctrl+Shift is a link (as it has
/// always been), then Alt, Ctrl and Shift. The answer needs nothing but the keys and the
/// settings — no sources, no destination — so it also answers for a drag this process does
/// not carry (another instance's, or another app's), where the drive rules cannot run.
/// `None` = no key narrows the drop (the drive rules decide).
pub fn mods_action(mods: Mods, s: &crate::settings::Settings) -> Option<Action> {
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
    None
}

/// What dropping `sources` on `dest` does: the keys first (see [`mods_action`]), and the
/// drive rules when no key narrows the drop. `None` = nothing happens.
pub fn action(sources: &[PathBuf], dest: &Path, mods: Mods, s: &crate::settings::Settings) -> Option<Action> {
    if let Some(a) = mods_action(mods, s) {
        return Some(a);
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
/// the files over a folder. Archives among them add the two extract items — they act on the
/// archives alone, whatever else was dragged stays out of them.
pub fn drop_menu(sources: Vec<PathBuf>, dest: PathBuf, window: &mut Window, cx: &mut App) {
    use crate::fluent_menu::{Item, Menu, MenuIcon};
    let archives = archives_among(&sources);
    let mut items = vec![
        Item::action(crate::t!("Copy here"), MenuIcon::Lucide(L::Copy), {
            let (s, d) = (sources.clone(), dest.clone());
            move |_, cx| crate::status_center::transfer(cx, rf_linux::fileops::Transfer::Copy, s.clone(), d.clone())
        }),
        Item::action(crate::t!("Move here"), MenuIcon::Lucide(L::FolderInput), {
            let (s, d) = (sources.clone(), dest.clone());
            move |_, cx| crate::status_center::transfer(cx, rf_linux::fileops::Transfer::Move, s.clone(), d.clone())
        }),
        Item::action(crate::t!("Create link"), MenuIcon::Lucide(L::Link), {
            let (s, d) = (sources.clone(), dest.clone());
            move |_, cx| crate::ops::links_op(cx, vec![(d.clone(), s.clone())], |_, _| {})
        }),
    ];
    if !archives.is_empty() {
        // here: everything as it is, straight into the folder — no folder per archive
        let (a, d) = (archives.clone(), dest.clone());
        items.push(Item::action(crate::t!("Extract here"), MenuIcon::Lucide(L::FolderDown), move |_, cx| {
            crate::status_center::extract_to(cx, a.clone(), crate::status_center::ExtractTo::Into(d.clone()))
        }));
        // smartly: each archive its own smart way inside the folder
        items.push(Item::action(crate::t!("Extract smartly"), MenuIcon::Lucide(L::Zap), move |_, cx| {
            crate::status_center::extract_to(cx, archives.clone(), crate::status_center::ExtractTo::SmartInto(dest.clone()))
        }));
    }
    items.push(Item::Separator);
    items.push(Item::action(crate::t!("Cancel"), MenuIcon::Lucide(L::X), |_, _| {}));
    crate::fluent_menu::show(Menu { quick: Vec::new(), items }, window.mouse_position(), window, cx);
}

/// The archive files among `sources`: supported by name, and real — a member inside another
/// archive has no file of its own to extract. One is enough for the extract items to show.
fn archives_among(sources: &[PathBuf]) -> Vec<PathBuf> {
    sources
        .iter()
        .filter(|p| rf_archive::is_supported(p) && crate::archive_view::split_inside(p).is_none())
        .cloned()
        .collect()
}

// ---------------------------------------------------------------------------------------------
// What a drop would do: drawn as a badge on the ghost
// ---------------------------------------------------------------------------------------------

/// The folder under the pointer during a drag (the answer follows it).
static HOVER: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The pointer is over `dest` during a drag (or over nothing that takes a drop). Called from
/// the drop targets' `drag_over`; [`refresh`] turns the answer into the ghost's badge.
pub fn hover(dest: Option<PathBuf>) {
    *HOVER.lock() = dest;
}

/// The last answer and what produced it: the drive rule inside [`action`] stats the file
/// system (slow on network mounts), and the pointer moves fast — the same folder, drag,
/// keys and settings answer the same way, so the stats run only when something relevant
/// changes.
static RESOLVED: Mutex<
    Option<(
        Option<PathBuf>,
        Option<PathBuf>,
        Mods,
        [crate::settings::DndAction; 5],
        Option<Action>,
    )>,
> = Mutex::new(None);

/// What a drop would do right now: the folder under the pointer (when one that takes drops
/// is there) and the keys held, after the drag-and-drop settings.
fn resolved_action(cx: &mut App) -> Option<Action> {
    let (dest, src) = (HOVER.lock().clone(), sources());
    let s = cx.global::<crate::settings::Settings>();
    let mods = Mods::held();
    // everything `action` reads: the folder, the drag's first file, the keys, the settings
    let key = (
        dest.clone(),
        src.first().cloned(),
        mods,
        [
            s.dnd_same_drive,
            s.dnd_other_drive,
            s.dnd_ctrl,
            s.dnd_shift,
            s.dnd_alt,
        ],
    );
    if let Some(hit) = RESOLVED.lock().as_ref()
        && hit.0 == key.0
        && hit.1 == key.1
        && hit.2 == key.2
        && hit.3 == key.3
    {
        return hit.4;
    }
    let act = match mods_action(mods, s) {
        // the keys answer on their own: a drag from another instance (no record here) or
        // another app still gets its badge right, and the drop follows the same keys
        Some(a) => Some(a),
        None => match (dest, src.first()) {
            (Some(dest), Some(src)) => action(std::slice::from_ref(src), &dest, mods, s),
            // nothing under the pointer — the drag's own icon, or a spot that takes no drop:
            // the keys held still say what a drop would do, so the badge keeps answering
            (None, Some(src)) => action(std::slice::from_ref(src), src, mods, s),
            _ => None,
        },
    };
    *RESOLVED.lock() = Some((key.0, key.1, key.2, key.3, act));
    act
}

/// Recomputes what a drop would do from the folder under the pointer and the keys held, and
/// keeps the ghost's badge in step (Copy `+`, Link link mark, nothing otherwise). The cursor
/// is not changed per action: inside the window a drag shows a fixed hand while it runs, and
/// once the drag leaves the window the desktop owns the cursor.
pub fn refresh(window: &mut Window, cx: &mut App) {
    // only our own file drag has a ghost to badge (a tab or sidebar resize drag is not ours)
    if !dragging() && !cx.platform_drag_active() {
        return;
    }
    if dragging() && !cx.platform_drag_active() && cx.active_drag_cursor_style() != Some(CursorStyle::ClosedHand) {
        cx.set_active_drag_cursor_style(CursorStyle::ClosedHand, window);
    }
    sync_ghost_badge(window, cx);
}

/// Tells the other instances which keys are held (see [`rf_linux::dnd_mods`]). The compositor
/// gives the keys to the window under the pointer: while the platform owns our own drag we see
/// them ourselves, but when another instance owns it, ours are the only truth it can get — its
/// ghost has to say "link" while the pointer is over our window. Called wherever the keys are
/// noted; the relay itself drops repeats.
pub fn relay_modifiers(cx: &App) {
    if cx.platform_drag_active() {
        return;
    }
    rf_linux::dnd_mods::send(crate::sys::modifier_bits());
}

/// Applies the keys another instance relayed: the ghost's link badge follows them, so the
/// picture under the pointer says "link" over another window too. Inside our own window our
/// own keys answer (they arrive here), so a relayed set only speaks for the outside.
pub fn note_remote_modifiers(bits: u8, cx: &mut App) {
    if !cx.platform_drag_active() {
        return;
    }
    crate::sys::note_remote_modifiers(bits);
    for w in cx.windows() {
        let _ = w.update(cx, |_, window, cx| {
            if cx.platform_drag_restored(window.window_handle().window_id()) {
                return;
            }
            sync_ghost_badge(window, cx);
        });
    }
}

/// Brings the ghost's picture in line with the badge the resolved action wants: `+` for a
/// copy, the interlocked link for a link, nothing otherwise. Called from [`refresh`] on every
/// key/mouse event and once more from [`payload`] at hand-over, so it is idempotent and cheap
/// when nothing changed — and a push that failed, or a flip that raced the promotion, repairs
/// itself on the next call. Inside the window the preview entity gets the new picture; once
/// the desktop owns the drag the native icon surface gets it (both are the same pixels).
fn sync_ghost_badge(window: &mut Window, cx: &mut App) {
    let badge = Badge::from_action(resolved_action(cx));
    // The snapshot leaves the lock before composing: the picture build is heavy, and nothing
    // may nest a lock on this mutex while it is held.
    let mut ghost = match DRAG.lock().as_mut() {
        Some(cur) if cur.icon_badge != badge => cur.ghost.clone(),
        _ => return,
    };
    ghost.badge = badge;
    let built = crate::drag_image::build(&ghost, window);
    // The in-window preview draws its own picture until the drag is handed to the desktop;
    // swap it in place and let GPUI repaint.
    let preview = PREVIEW.lock().clone();
    if let Some(preview) = preview {
        let image = built.image.clone();
        let (width, height) = (built.size.width, built.size.height);
        let _ = preview.update(cx, |ghost, cx| {
            ghost.badge = badge;
            ghost.image = Some(image);
            ghost.size = Size { width, height };
            cx.notify();
        });
    }
    // Only a running platform session can show the new picture now: before promotion the
    // hand-over carries it, so there is nothing to push (and skipping is not a failure).
    let pushed = !cx.platform_drag_active() || window.update_platform_drag_icon(&built.icon);
    if let Some(cur) = DRAG.lock().as_mut() {
        // TEMP (drag-debug)
        crate::dbg_log(&format!("ghost badge={badge:?} pushed={pushed}"));
        // The surface offset is set once at start_drag from the first picture's size: a
        // rebuild at another size would misplace the ghost. The badge is an overlay on the
        // same snapshot, so the size cannot change — say so if it ever does.
        if let Some(prev) = &cur.icon {
            debug_assert_eq!(
                (prev.width, prev.height),
                (built.icon.width, built.icon.height),
                "the rebuilt ghost picture changed size; the drag icon offset would go stale"
            );
        }
        // The stored picture is the hand-over's source of truth: keep it current even when
        // the push failed. The flag says "the stored picture matches the badge state" — set
        // even when no session ran (the hand-over carries the picture), and left unset when
        // the push to a running session fails, so the next event retries.
        cur.icon = Some(built.icon);
        cur.ghost.badge = badge;
        if pushed {
            cur.icon_badge = badge;
        }
    }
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

/// The size the file list draws this look's icons at (logical px) — the ceiling for the
/// multi-item drag ghost's icon grid: tiles show the type icon at 0.6 of the picture box
/// (as the folder view's cells do), rows at their own icon size.
pub fn look_icon_cap(look: &Look) -> f32 {
    match look {
        Look::Row { icon_px } => f32::from(*icon_px),
        Look::Tile { visual_px, .. } => f32::from(*visual_px) * 0.6,
    }
}

/// One item of a multi-item drag's icon grid: its picture when the folder view has one,
/// else its category picks the fallback icon.
#[derive(Clone)]
pub struct GhostItem {
    pub thumb: Option<Arc<RenderImage>>,
    /// A real thumbnail (image/video/pdf): rounded corners, like the cell's.
    pub is_thumb: bool,
    pub cat: Category,
}

/// The drag ghost: the dragged item's own picture and name, in the folder view's shape and
/// look - not a card of its own. The folder view snapshots the item's visuals at drag start
/// (the preview is a standalone entity) and composes them into one picture with
/// [`crate::drag_image::build`], shown inside the window and handed to the desktop outside.
#[derive(Clone)]
pub struct Ghost {
    pub name: SharedString,
    /// The file's picture or thumbnail, when the folder view has one.
    pub thumb: Option<Arc<RenderImage>>,
    /// The file's category: picks the fallback icon and its color.
    pub cat: Category,
    /// A real thumbnail (image/video/pdf): rounded corners, like the cell's.
    pub is_thumb: bool,
    pub symlink: bool,
    /// What the drop would do — drawn just below the pointer (`+` for a copy, the
    /// interlocked link for a link, nothing otherwise), since the desktop's cursor cannot
    /// carry these (the protocol has no link bit and KWin maps only copy/move).
    pub badge: Badge,
    /// Hidden, cloud placeholder or cut: dimmed, like the cell's.
    pub dim: bool,
    /// How many items the drag carries.
    pub count: usize,
    /// More than one item dragged: the N×N grid of their own icons drawn instead of a
    /// single picture and name (a selection's name is meaningless, and one picture would
    /// dwarf the rest). Empty for a single-item drag.
    pub items: Vec<GhostItem>,
    /// The size the file list shows this look's icons at (logical px, see
    /// [`look_icon_cap`]); the grid never draws an icon bigger than that.
    pub icon_cap: f32,
    /// The window's base font, snapshotted when the drag starts. The picture is rebuilt
    /// when the action badge toggles — which can happen mid-paint, where `window.text_style()`
    /// answers with the element being painted's style, not the window's. Rasterizing the name
    /// with that other font would give the rebuilt picture another size and stale the drag
    /// icon's offset, so the snapshot — taken outside any paint — is what the picture uses.
    pub font: Option<Font>,
    pub look: Look,
    /// The ghost's picture, built once at drag start; see [`crate::drag_image`].
    pub image: Option<Arc<RenderImage>>,
    /// The logical size to draw `image` at.
    pub size: Size<Pixels>,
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
            badge: Badge::None,
            dim: false,
            // the name already says "N items", so no count pill on top
            count: 1,
            items: Vec::new(),
            icon_cap: 0.,
            font: None,
            look,
            image: None,
            size: Size::default(),
        }
    }
}

impl Render for Ghost {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // While the desktop owns the drag (the pointer left the window and came back), the
        // compositor draws this same picture under the cursor: drawing ours too would show
        // two ghosts.
        if cx.platform_drag_active() {
            return Empty.into_any_element();
        }
        match &self.image {
            Some(image) => img(image.clone()).w(self.size.width).h(self.size.height).into_any_element(),
            None => Empty.into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, Badge, Ghost, Look, Mods, action, archives_among, begin, mods_action, peek, take};
    use gpui_kit::ExternalPaths;
    use std::path::PathBuf;

    #[test]
    fn the_badge_shows_copy_and_link_only() {
        assert_eq!(Badge::from_action(Some(Action::Copy)), Badge::Copy);
        assert_eq!(Badge::from_action(Some(Action::Link)), Badge::Link);
        // move, ask and off carry no mark
        assert_eq!(Badge::from_action(Some(Action::Move)), Badge::None);
        assert_eq!(Badge::from_action(Some(Action::Ask)), Badge::None);
        assert_eq!(Badge::from_action(None), Badge::None);
    }

    #[test]
    fn a_row_stands_for_its_selection() {
        let (a, b) = (PathBuf::from("/d/a"), PathBuf::from("/d/b"));
        begin(
            a.clone(),
            vec![a.clone(), b.clone()],
            Ghost::plain(2, Look::Row { icon_px: gpui_kit::px(16.0) }),
            None,
        );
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

    #[test]
    fn the_keys_answer_without_sources() {
        // a drag from another instance (or another app) carries no record here: the keys
        // still say what a drop would do, so the cursor must follow them
        use crate::settings::{DndAction, Settings};
        let s = Settings::default();
        assert_eq!(mods_action(Mods { alt: true, ..Mods::default() }, &s), Some(Action::Link));
        assert_eq!(mods_action(Mods { ctrl: true, shift: true, ..Mods::default() }, &s), Some(Action::Link));
        assert_eq!(mods_action(Mods { ctrl: true, ..Mods::default() }, &s), Some(Action::Copy));
        assert_eq!(mods_action(Mods { shift: true, ..Mods::default() }, &s), Some(Action::Move));
        // no key: nothing narrows the drop — the drive rules decide, and they need a source
        assert_eq!(mods_action(Mods::default(), &s), None);
        // a key set to Off narrows nothing
        let mut off = Settings::default();
        off.dnd_alt = DndAction::Off;
        assert_eq!(mods_action(Mods { alt: true, ..Mods::default() }, &off), None);
        // Ctrl+Shift is a link whatever the single-key settings say
        let mut cs = Settings::default();
        cs.dnd_ctrl = DndAction::Move;
        assert_eq!(mods_action(Mods { ctrl: true, shift: true, ..Mods::default() }, &cs), Some(Action::Link));
        // the keys and the full rule agree when sources are known (the drop path)
        let dest = PathBuf::from("/nowhere/b");
        let src = PathBuf::from("/nowhere/a");
        for mods in [
            Mods { alt: true, ..Mods::default() },
            Mods { ctrl: true, shift: true, ..Mods::default() },
            Mods { ctrl: true, ..Mods::default() },
            Mods { shift: true, ..Mods::default() },
        ] {
            assert_eq!(action(&[src.clone()], &dest, mods, &s), mods_action(mods, &s));
        }
    }

    #[test]
    fn the_extract_items_pick_the_archives_only() {
        let tmp = std::env::temp_dir().join(format!("rf-dnd-extract-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("notes.txt"), b"x").unwrap();
        std::fs::write(tmp.join("a.zip"), b"x").unwrap();
        std::fs::write(tmp.join("c.7z"), b"x").unwrap();
        // a real file named like an archive: a member inside it has no file of its own
        std::fs::write(tmp.join("outer.zip"), b"x").unwrap();
        let (txt, zip, zip2, inner) = (tmp.join("notes.txt"), tmp.join("a.zip"), tmp.join("c.7z"), tmp.join("outer.zip").join("b.zip"));
        // one archive among plain files is enough; the member of another archive is not one
        assert_eq!(archives_among(&[txt.clone(), zip.clone(), inner]), vec![zip.clone()]);
        // several: all of them, in drag order
        assert_eq!(archives_among(&[txt.clone(), zip.clone(), zip2.clone()]), vec![zip, zip2]);
        // none: no extract items
        assert!(archives_among(&[txt]).is_empty());
        assert!(archives_among(&[]).is_empty());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}