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
    /// The ghost's snapshot, so the picture can be rebuilt when the link badge toggles.
    ghost: Ghost,
    /// The ghost's picture, premultiplied BGRA, handed to the desktop as the native drag
    /// icon when the pointer leaves the window. Kept current as the badge toggles, so the
    /// hand-over always carries the picture that matches the keys held.
    icon: Option<DragIcon>,
    /// Whether `icon` was composed for the current badge state (a link when a key turns the
    /// drop into one). Set when the picture is stored — also when no session ran to push it
    /// to, since the hand-over carries the picture — and left unset when the push to a
    /// running session fails, so the next event retries (see `sync_ghost_badge`).
    icon_link: bool,
}

static DRAG: Mutex<Option<Current>> = Mutex::new(None);

/// The drag of `anchor` started; `items` are all the files it carries, `ghost` is its snapshot
/// (for rebuilding the picture), `icon` the ghost's picture (handed to the desktop as the
/// native drag icon when the pointer leaves the window).
pub fn begin(anchor: PathBuf, items: Vec<PathBuf>, ghost: Ghost, icon: Option<DragIcon>) {
    // TEMP (drag-debug)
    crate::dbg_log(&format!("drag begin: {} item(s)", items.len()));
    *DRAG.lock() = Some(Current { anchor, items, ghost, icon, icon_link: false });
    *ACTION.lock() = None;
    *HOVER.lock() = None;
}

/// The files of a drop (ours expanded to the whole selection) — once: the record is cleared.
pub fn take(p: &ExternalPaths) -> Vec<PathBuf> {
    *ACTION.lock() = None;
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
        *ACTION.lock() = None;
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
    // protocol can express. While the drag runs, the drag-and-drop settings narrow this to
    // the single action a drop would perform (see `sync_platform_actions`), and the
    // desktop's cursor follows the mask. Which action a drop into another app performs
    // stays the target's call; drops into rfiles follow the settings (see `action`).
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
// What a drop would do: shown as the mouse cursor
// ---------------------------------------------------------------------------------------------

static ACTION: Mutex<Option<Action>> = Mutex::new(None);
/// The folder under the pointer during a drag (the answer follows it).
static HOVER: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The pointer is over `dest` during a drag (or over nothing that takes a drop). Called from
/// the drop targets' `drag_over`; [`refresh`] turns the answer into the mouse cursor.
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
/// is there) and the keys held, after the drag-and-drop settings. Also reports whether a
/// folder is under the pointer and how many files the drag carries (the log uses both).
fn resolved_action(cx: &mut App) -> (Option<Action>, bool, usize) {
    let (dest, src) = (HOVER.lock().clone(), sources());
    let s = cx.global::<crate::settings::Settings>();
    let (dbg_dest, dbg_src) = (dest.is_some(), src.len());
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
        return (hit.4, dbg_dest, dbg_src);
    }
    let act = match mods_action(mods, s) {
        // the keys answer on their own: a drag from another instance (no record here) or
        // another app still gets its cursor right, and the drop follows the same keys
        Some(a) => Some(a),
        None => match (dest, src.first()) {
            (Some(dest), Some(src)) => action(std::slice::from_ref(src), &dest, mods, s),
            // nothing under the pointer — the drag's own icon, or a spot that takes no drop:
            // the keys held still say what a drop would do, so the cursor keeps answering
            (None, Some(src)) => action(std::slice::from_ref(src), src, mods, s),
            _ => None,
        },
    };
    *RESOLVED.lock() = Some((key.0, key.1, key.2, key.3, act));
    (act, dbg_dest, dbg_src)
}

/// Recomputes what a drop would do from the folder under the pointer and the keys held, and
/// shows it as the mouse cursor — the system's copy cursor for a copy, its alias cursor for a
/// link, the plain arrow for a move.
pub fn refresh(window: &mut Window, cx: &mut App) {
    // TEMP (drag-debug)
    {
        let m = Mods::held();
        crate::dbg_log(&format!("refresh mods ctrl={} shift={} alt={}", m.ctrl, m.shift, m.alt));
    }
    let (act, dbg_dest, dbg_src) = resolved_action(cx);
    // TEMP (drag-debug)
    crate::dbg_log(&format!(
        "refresh act={:?} prev={:?} dest={} src={}",
        act, *ACTION.lock(), dbg_dest, dbg_src
    ));
    let _ = (dbg_dest, dbg_src);
    // The ghost's badge reconciles before the early return below: it is idempotent, and a
    // push that failed repairs itself on the next event even when the answer did not change.
    sync_ghost_badge(window, cx);
    if *ACTION.lock() == act {
        return;
    }
    *ACTION.lock() = act;
    let style = match act {
        Some(Action::Copy) => CursorStyle::DragCopy,
        Some(Action::Link) => CursorStyle::DragLink,
        _ => CursorStyle::Arrow,
    };
    let ok = cx.set_active_drag_cursor_style(style, window);
    // TEMP (drag-debug)
    crate::dbg_log(&format!("refresh set_cursor {style:?} ok={ok}"));
}

/// Brings the ghost's picture in line with the link badge the resolved action wants: the
/// picture must say "link" exactly when a key turns the drop into one, because the desktop's
/// cursor cannot (the protocol has no link bit — the compositor draws copy or move). Called
/// from [`refresh`] on every key/mouse event and once more from [`payload`] at hand-over, so
/// it is idempotent and cheap when nothing changed — and a push that failed, or a flip that
/// raced the promotion, repairs itself on the next call.
fn sync_ghost_badge(window: &mut Window, cx: &mut App) {
    let create_link = resolved_action(cx).0 == Some(Action::Link);
    // The snapshot leaves the lock before composing: the picture build is heavy, and nothing
    // may nest a lock on this mutex while it is held.
    let mut ghost = match DRAG.lock().as_mut() {
        Some(cur) if cur.icon_link != create_link => cur.ghost.clone(),
        _ => return,
    };
    ghost.create_link = create_link;
    let built = crate::drag_image::build(&ghost, window);
    // Only a running platform session can show the new picture now: before promotion the
    // hand-over carries it, so there is nothing to push (and skipping is not a failure).
    let pushed = !cx.platform_drag_active() || window.update_platform_drag_icon(&built.icon);
    if let Some(cur) = DRAG.lock().as_mut() {
        // TEMP (drag-debug)
        crate::dbg_log(&format!("ghost badge={create_link} pushed={pushed}"));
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
        // Keep the stored snapshot honest about the badge state its picture was composed
        // for (the rebuild worked on a clone; nothing else reads this field yet).
        cur.ghost.create_link = create_link;
        if pushed {
            cur.icon_link = create_link;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The desktop's drag cursor while the platform owns the drag
// ---------------------------------------------------------------------------------------------

/// The action mask the native drag offers the desktop for a resolved drop action: the
/// single action a drop would perform, so the desktop's cursor — picked from the source's
/// mask — has nothing else to choose and follows the drag-and-drop settings. Link has no
/// protocol bit (it goes as copy; the drop itself still links), and Ask and Off have no
/// safe wire form (an ask mask starts a post-drop negotiation, an empty mask hits a KWin
/// bug on drop) — both fall back to the neutral pair, and the real action still happens on
/// the drop itself (see [`perform`]).
fn wire_actions(act: Option<Action>) -> DragActions {
    match act {
        Some(Action::Copy) | Some(Action::Link) => DragActions::new(DragActions::COPY),
        Some(Action::Move) => DragActions::new(DragActions::MOVE),
        Some(Action::Ask) | None => DragActions::neutral(),
    }
}

/// Keeps the desktop's drag cursor in step with the drag-and-drop settings while the
/// platform owns the drag: while the drag is inside our window the source offers exactly
/// the action a drop would perform (the desktop picks its cursor from the mask and
/// re-matches when it changes); outside, the neutral pair again, because the target
/// outside decides. Called on key changes and pointer moves; the platform skips a mask
/// it already offered, and compositors that do not tolerate a mid-drag mask change keep
/// the static mask from the payload.
pub fn sync_platform_actions(window: &mut Window, cx: &mut App) {
    if !cx.platform_drag_active() {
        return;
    }
    // Inside means the drag was restored into the window: a data-device enter followed the
    // hand-over, and no leave has followed since.
    let inside = cx.platform_drag_restored(window.window_handle().window_id());
    let mask = if inside {
        wire_actions(resolved_action(cx).0)
    } else {
        DragActions::neutral()
    };
    // Always send: the client dedups against the mask actually on the wire, which is the
    // truth — the exit path also pushes (the neutral pair), and a local "nothing changed"
    // guess here would strand the desktop on the old mask after re-entry. The log only
    // fires when the wanted mask changes, so pointer-rate moves don't flood it.
    // TEMP (drag-debug)
    static LAST: Mutex<Option<DragActions>> = Mutex::new(None);
    let changed = {
        let mut last = LAST.lock();
        if *last == Some(mask) {
            false
        } else {
            *last = Some(mask);
            true
        }
    };
    if changed {
        crate::dbg_log(&format!("sync: inside={inside} mask={mask:?}"));
    }
    let ok = window.update_platform_drag_actions(mask);
    // TEMP (drag-debug)
    if changed {
        crate::dbg_log(&format!("sync: push ok={ok}"));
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
    /// The drag would create a link (a key turned the drop into one): the picture carries the
    /// link mark, because the desktop's cursor cannot show it (the protocol has no link bit).
    pub create_link: bool,
    /// Hidden, cloud placeholder or cut: dimmed, like the cell's.
    pub dim: bool,
    /// How many items the drag carries; more than one shows a count badge.
    pub count: usize,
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
            create_link: false,
            dim: false,
            // the name already says "N items", so no count pill on top
            count: 1,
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
    use super::{Ghost, Look, Mods, action, begin, mods_action, peek, take, wire_actions, Action};
    use gpui_kit::{DragActions, ExternalPaths};
    use std::path::PathBuf;

    #[test]
    fn the_wire_mask_narrows_to_the_resolved_action() {
        // the action a drop would perform becomes the single action offered, so the
        // desktop's cursor — picked from the mask — follows the settings
        assert_eq!(wire_actions(Some(Action::Copy)), DragActions::new(DragActions::COPY));
        assert_eq!(wire_actions(Some(Action::Move)), DragActions::new(DragActions::MOVE));
        // link has no protocol bit: it goes as copy (the drop itself still links)
        assert_eq!(wire_actions(Some(Action::Link)), DragActions::new(DragActions::COPY));
        // ask and off have no safe wire form: the neutral pair stands, and the drop itself
        // still asks (the menu) / does nothing
        assert_eq!(wire_actions(Some(Action::Ask)), DragActions::neutral());
        assert_eq!(wire_actions(None), DragActions::neutral());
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
}