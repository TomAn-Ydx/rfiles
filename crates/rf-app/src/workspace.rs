//! Window chrome: title bar with tabs, toolbar (nav + breadcrumb/address + search),
//! sidebar, active tab content, status bar.

use crate::t;
use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName as L;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{Icon, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_core::{Location, format};

use crate::actions::*;
use crate::folder_view::{FolderEvent, FolderView, GridStyle, ViewMode};
use crate::image_cache::ImageCache;
use crate::preview::Preview;
use crate::places::{self, Places};
use crate::theme::{self, Palette};

// the sidebar's folder groups under the pins (setting `sidebar_groups_on`): their headings, rows and New group button
#[path = "sidebar_groups_view.rs"]
mod sidebar_groups_view;
// KDE Connect devices under Network (`Settings::kde_connect`): rows, menus and actions
#[path = "kde_connect_view.rs"]
mod kde_connect_view;

/// Payload while a pinned sidebar entry is dragged (reordering).
#[derive(Clone)]
struct PinDrag {
    ix: usize,
    /// Identity of the dragged pin (indices of the drawn list can be stale).
    path: PathBuf,
    title: SharedString,
}

impl Render for PinDrag {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_window(window);
        div()
            .px_3()
            .py_1p5()
            .rounded(theme::RADIUS)
            .bg(p.card_bg)
            .border_1()
            .border_color(p.accent)
            .text_sm()
            .text_color(p.text)
            .shadow_md()
            .child(self.title.clone())
    }
}

/// Payload while a tab is dragged (reordering).
#[derive(Clone)]
struct TabDrag {
    ix: usize,
    title: SharedString,
}

impl Render for TabDrag {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_window(window);
        div()
            .px_3()
            .py_1p5()
            .rounded(theme::RADIUS)
            .bg(p.tab_active)
            .border_1()
            .border_color(p.accent)
            .text_sm()
            .text_color(p.text)
            .shadow_md()
            .child(self.title.clone())
    }
}
#[derive(Clone)]
/// Window placement to go back to when leaving the compact overlay.
struct CompactRestore {
    rect: [i32; 4],
    maximized: bool,
    topmost: bool,
}

/// Compact overlay size and minimum (logical px).
const COMPACT_W: f32 = 420.;
const COMPACT_H: f32 = 560.;
const COMPACT_MIN: (u16, u16) = (340, 300);

/// A tab holds one folder view, or two side by side (dual pane).
#[derive(Clone)]
struct Tab {
    left: Entity<FolderView>,
    right: Option<Entity<FolderView>>,
    right_active: bool,
    /// The tab's terminal pane (F4, "Run command here"): kept, shell and all, while hidden.
    terminal: Option<Entity<crate::terminal_pane::TerminalPane>>,
    term_open: bool,
    /// Pinned: at the left end, narrow (icon only), no close button, and no close command closes
    /// it until it is unpinned.
    pinned: bool,
    /// A name the user gave the tab. It shows instead of the folder's name and stays when the tab
    /// goes to another folder (as browsers keep a tab's name).
    name: Option<String>,
    /// The tab (its left pane) this one was opened from in the background, until it is looked
    /// at: see `open_tab_beside`.
    opener: Option<EntityId>,
}

impl Tab {
    fn new(left: Entity<FolderView>) -> Self {
        Self { left, right: None, right_active: false, terminal: None, term_open: false, pinned: false, name: None, opener: None }
    }

    /// The pane that has focus (toolbar, sidebar and status bar act on it).
    fn view(&self) -> &Entity<FolderView> {
        match (&self.right, self.right_active) {
            (Some(r), true) => r,
            _ => &self.left,
        }
    }
}

pub struct Workspace {
    tabs: Vec<Tab>,
    /// Compact overlay (small, always-on-top window): the placement to restore on exit.
    compact: Option<CompactRestore>,
    active: usize,
    closed: Vec<Location>,
    places: Entity<Places>,
    images: Entity<ImageCache>,
    ops: Entity<crate::status_center::Ops>,
    preview: Entity<Preview>,
    preview_open: bool,
    /// Space: big preview of the focused item over the file list.
    quick_look: Option<Entity<Preview>>,
    shelf: Entity<crate::shelf_view::ShelfView>,
    shelf_open: bool,
    /// The toolbar dropdown ("New", "Sort and group", "Layout") whose menu is open: while
    /// that menu is up, its button stays painted as pressed.
    bar_menu_open: Option<&'static str>,
    address: Entity<InputState>,
    editing_address: bool,
    /// The Omnibar is in search mode (Ctrl+F / its search button) instead of showing the path.
    search_mode: bool,
    /// (dark, system appearance) last pushed to the window frame (see render).
    frame_dark: Option<(bool, WindowAppearance)>,
    /// Background material last applied to the window.
    applied_backdrop: Option<crate::settings::BackdropPref>,
    /// Address-bar folder completions for the typed text, and the highlighted one.
    addr_suggest: Vec<PathBuf>,
    addr_scroll: ScrollHandle,
    addr_sel: Option<usize>,
    _addr_task: Option<Task<()>>,
    search: Entity<InputState>,
    /// Files' "Filter by" strip under the command bar (name filter for this folder).
    filter_bar: bool,
    filter_input: Entity<InputState>,
    sidebar_open: bool,
    sidebar_w: f32,
    /// Icons only (RAIL_W wide); file dialogs start this way.
    sidebar_rail: bool,
    /// The full sidebar shown over the content while the pointer is on the rail (or on it).
    rail_peek: [bool; 2],
    /// The colour the window shows behind the rail (Mica's wallpaper tint), read off the screen
    /// when the full sidebar opens over the content: painted with it, the sidebar looks like the
    /// docked one instead of a neutral grey slab over a tinted window.
    rail_peek_bg: Option<Hsla>,
    preview_w: f32,
    /// Debounced settings write after a pane resize.
    _width_save: Option<Task<()>>,
    /// The terminal pane's height.
    term_h: f32,
    /// The first pane's share of a split tab.
    split: f32,
    palette: Option<Entity<crate::command_palette::CommandPalette>>,
    bulk: Option<Entity<crate::bulk_rename::BulkRename>>,
    /// Last window title / session snapshot we pushed (avoid redundant work every frame).
    last_title: String,
    /// (location icon, tint) last pushed to the window/taskbar icon.
    /// Theme icon names + tint the window icon was last asked for
    last_icon: Option<String>,
    /// Tab strip scrolling (many tabs): keeps the active tab in view.
    tab_scroll: ScrollHandle,
    tab_scrolled_to: Option<usize>,
    /// The sidebar's scroll position; its scrollbar overlay reads it.
    sidebar_scroll: ScrollHandle,
    /// Whether the last frame drew the tabs in the column at the left: a change of it starts the other strip at the top of its
    /// own list.
    tabs_vertical: bool,
    /// Settings → "tab_focus_cycle": the tab bar's own keyboard focus (tracked by no element: a click on the strip must not take
    /// the keyboard from the list), the tab its Left and Right have come to, and the tab the ring is drawn on in this drawing.
    tabbar_focus: FocusHandle,
    tabbar_cursor: usize,
    tabbar_ring: Option<usize>,
    /// The same for the sidebar's rows (the places, the pins, the folder tree's rows): its keyboard focus, the row Up and Down
    /// have come to, the places in the order the last drawing of the sidebar made their rows, and the row the ring is on.
    sidebar_focus: FocusHandle,
    sidebar_kb: usize,
    sidebar_kb_rows: std::cell::RefCell<Vec<Location>>,
    sidebar_kb_ring: Option<usize>,
    /// Tab being opened with an animation: (its view, a serial so each opening animates anew).
    tab_anim: Option<(Entity<FolderView>, u64)>,
    tab_anim_serial: u64,
    /// Files dragged over an inactive tab: (tab, serial). Held still there, the tab opens.
    drag_hover_tab: Option<(usize, u64)>,
    /// Files are being dragged over the window: the sidebar shows its "drop here to pin" row.
    sidebar_ext_drag: bool,
    /// The sidebar's folder tree (Settings → Sidebar sections → Folder tree).
    tree: crate::sidebar_tree::Tree,
    /// Theme names for the tree's folders, resolved the first time one is seen: drawing the
    /// sidebar must not read the disk.
    tree_icons: std::collections::HashMap<PathBuf, Vec<String>>,
    /// Window width from the last frame (breadcrumb collapsing).
    viewport_w: f32,
    last_session: Vec<String>,
    _bulk_sub: Option<Subscription>,
    _palette_sub: Option<Subscription>,
    quick_jump: Option<Entity<crate::quick_jump::QuickJump>>,
    _quick_jump_sub: Option<Subscription>,
    _subs: Vec<Subscription>,
}

/// Every open main window's workspace, so app-level events (a second launch) can reach one.
#[derive(Default)]
pub struct OpenWorkspaces(Vec<(AnyWindowHandle, WeakEntity<Workspace>)>);
impl Global for OpenWorkspaces {}

/// Writes the open tabs of every main window, the active one last (one session is kept: the
/// window in front is the one that comes back). For a quit that closes no window, such as the
/// restart into an update.
pub fn save_all_sessions(cx: &mut App) {
    let mut list = cx.try_global::<OpenWorkspaces>().map(|g| g.0.clone()).unwrap_or_default();
    let front = cx.active_window().map(|w| w.window_id());
    list.sort_by_key(|(h, _)| Some(h.window_id()) == front);
    for (handle, ws) in list {
        let Some(ws) = ws.upgrade() else { continue };
        let _ = handle.update(cx, |_, window, cx| {
            let wb = window.window_bounds();
            ws.update(cx, |w, cx| w.save_session(Some(wb), cx));
        });
    }
}

/// Every window lets go of the drive mounted at `root` before it is unmounted.
pub fn release_mount(root: &std::path::Path, cx: &mut App) {
    let list = cx.try_global::<OpenWorkspaces>().map(|g| g.0.clone()).unwrap_or_default();
    for (handle, ws) in list {
        let Some(ws) = ws.upgrade() else { continue };
        let root = root.to_path_buf();
        let _ = handle.update(cx, |_, _, cx| ws.update(cx, |w, cx| w.release_where(&root.display().to_string(), |p| p.starts_with(&root), cx)));
    }
}

/// The folders open in the other main windows, each window's active tab first (the window opened last first), without repeats.
/// `exclude`: the asking window's own workspace (it lists its tabs itself, and is being updated).
pub(crate) fn open_folders_active_first(exclude: EntityId, cx: &App) -> Vec<PathBuf> {
    let open = cx.windows();
    let mut out: Vec<PathBuf> = Vec::new();
    let Some(all) = cx.try_global::<OpenWorkspaces>() else { return out };
    let live: Vec<_> = all
        .0
        .iter()
        .rev()
        .filter_map(|(h, ws)| {
            let ws = ws.upgrade()?;
            (ws.entity_id() != exclude && open.iter().any(|w| w.window_id() == h.window_id())).then_some(ws)
        })
        .collect();
    let mut push = |p: &Path| {
        if !out.iter().any(|o| o == p) {
            out.push(p.to_path_buf());
        }
    };
    for ws in &live {
        if let Some(p) = ws.read(cx).active_tab().read(cx).location().path() {
            push(p);
        }
    }
    for ws in &live {
        for t in &ws.read(cx).tabs {
            for v in std::iter::once(&t.left).chain(t.right.as_ref()) {
                if let Some(p) = v.read(cx).location().path() {
                    push(p);
                }
            }
        }
    }
    out
}

/// Whether any main window (not Settings, DirectLook or a menu / flyout popup) is still open.
pub fn any_main_window(cx: &App) -> bool {
    let open = cx.windows();
    cx.try_global::<OpenWorkspaces>()
        .is_some_and(|g| g.0.iter().any(|(h, ws)| ws.upgrade().is_some() && open.iter().any(|w| w.window_id() == h.window_id())))
}

/// A second launch's message that asks for a file to be shown selected in its folder
/// (`rfiles /select,<file>`, like Explorer).
pub const SELECT_PREFIX: &str = "\u{1}select:";

/// The launcher's "New window" action (the desktop entry's `--new-window`).
pub const NEW_WINDOW_ARG: &str = "--new-window";

/// A file to select in a window that shows its folder (the quick search's "Show in folder"):
/// selected in place, or its folder opened when no window shows it.
pub const SELECT_HERE_PREFIX: &str = "\u{1}select-here:";

/// How a tab is kept in the saved session: a folder's path, a search's folder, the Recycle Bin;
/// other places come back as Home ("").
/// The tabs that are pinned or named, as the session keeps them. `tabs` is each tab's (pinned, name).
fn tab_marks(tabs: &[(bool, Option<String>)]) -> Vec<crate::settings::SessionTabMark> {
    tabs.iter()
        .enumerate()
        .filter(|(_, (pinned, name))| *pinned || name.is_some())
        .map(|(tab, (pinned, name))| crate::settings::SessionTabMark { tab, pinned: *pinned, name: name.clone().unwrap_or_default() })
        .collect()
}

/// What the marks of a session give back for `tabs` tabs: each tab's (pinned, name). A mark of a
/// tab that is not there is dropped, a blank name is no name, and only the tabs from the left end
/// on that are all marked pinned stay pinned: pinned tabs are a group at the left end.
fn marks_to_restore(marks: &[crate::settings::SessionTabMark], tabs: usize) -> Vec<(bool, Option<String>)> {
    let mut out: Vec<(bool, Option<String>)> = vec![(false, None); tabs];
    for m in marks.iter().filter(|m| m.tab < tabs) {
        let name = m.name.trim();
        out[m.tab] = (m.pinned, (!name.is_empty()).then(|| name.to_string()));
    }
    let mut run = true;
    for t in out.iter_mut() {
        run &= t.0;
        t.0 = run;
    }
    out
}

/// Where tab `ix` ends up when it is pinned or unpinned: the end of the pinned group when pinned,
/// the start of the unpinned tabs when unpinned. Both are the number of OTHER pinned tabs.
fn pin_destination(pinned: &[bool], ix: usize) -> usize {
    pinned.iter().enumerate().filter(|(i, p)| **p && *i != ix).count()
}

/// Where a dragged tab may be dropped: pinned tabs stay among the pinned ones, the others behind
/// them (a drop on the wrong side goes to the nearest place on the right one).
fn drag_destination(pinned: &[bool], from: usize, to: usize) -> usize {
    let group = pinned.iter().filter(|p| **p).count();
    let last = pinned.len().saturating_sub(1);
    if pinned.get(from).copied().unwrap_or(false) { to.min(group.saturating_sub(1)) } else { to.clamp(group.min(last), last) }
}

/// Where a tab opened from tab `from` (`me`) goes: right after it, and after the tabs opened from
/// it that nobody has looked at yet, so several opened in a row keep their order. Never among the
/// pinned ones.
fn beside_slot<K: PartialEq>(pinned: &[bool], openers: &[Option<K>], from: usize, me: &K) -> usize {
    let start = (from + 1).max(pinned.iter().filter(|p| **p).count());
    start + openers.iter().skip(start).take_while(|o| o.as_ref() == Some(me)).count()
}

/// The tabs "Close other tabs" closes with `keep` in front: all but `keep`, and pinned tabs stay.
fn others_to_close(pinned: &[bool], keep: usize) -> Vec<usize> {
    (0..pinned.len()).filter(|i| *i != keep && !pinned[*i]).collect()
}

/// The tabs "Close tabs to the right / left" of `ix` closes; pinned tabs stay.
fn side_to_close(pinned: &[bool], ix: usize, right: bool) -> Vec<usize> {
    let range = if right { ix + 1..pinned.len() } else { 0..ix.min(pinned.len()) };
    range.filter(|i| !pinned[*i]).collect()
}

fn session_text(loc: &Location) -> String {
    match loc {
        Location::Path(p) => {
            // KDE Connect SFTP folders come back as their virtual URL (mounting again on restore)
            let text = if rf_linux::remote::mount_url(p).is_some_and(|(u, _)| u.starts_with("kdeconnect://")) {
                rf_linux::remote::remote_url(p).unwrap_or_else(|| p.to_string_lossy().into_owned())
            } else {
                p.to_string_lossy().into_owned()
            };
            rf_core::history::redact_credentials(&text)
        }
        Location::Search { root, .. } => root.to_string_lossy().into_owned(),
        Location::RecycleBin => "shell:RecycleBinFolder".into(),
        _ => String::new(),
    }
}

/// What a launch message opens: a folder (or Home), and maybe a name to select there.
pub fn parse_launch(msg: &str) -> (Location, Option<String>) {
    let m = msg.trim();
    if let Some(loc) = Location::from_shell_name(m) {
        return (loc, None);
    }
    if let Some(file) = m.strip_prefix(SELECT_PREFIX) {
        let p = PathBuf::from(file);
        if let (Some(dir), Some(name)) = (p.parent(), p.file_name()) {
            return (Location::Path(dir.to_path_buf()), Some(name.to_string_lossy().into_owned()));
        }
    }
    if m.is_empty() { (Location::Home, None) } else { (Location::Path(PathBuf::from(m)), None) }
}

/// Selects `file` in the newest window whose current tab shows its folder (and brings that window
/// forward); false when none does.
fn select_in_open_folder(file: &std::path::Path, cx: &mut App) -> bool {
    let (Some(dir), Some(name)) = (file.parent(), file.file_name()) else { return false };
    let key = |p: &std::path::Path| p.to_string_lossy().trim_end_matches('/').to_string();
    let want = key(dir);
    let name = name.to_string_lossy().into_owned();
    let list = cx.try_global::<OpenWorkspaces>().map(|g| g.0.clone()).unwrap_or_default();
    for (handle, ws) in list.into_iter().rev() {
        let Some(ws) = ws.upgrade() else { continue };
        let view = ws.read(cx).active_view();
        let here = matches!(view.read(cx).location(), Location::Path(p) if key(p) == want);
        if !here {
            continue;
        }
        let name = name.clone();
        if handle
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| v.select_now(name, cx));
                window.activate_window();
            })
            .is_ok()
        {
            return true;
        }
    }
    false
}

/// The `/select,` file of the first launch, picked up by the first window.
pub static START_SELECT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// DirectLook'a en son gönderilen dosya (seçim değişince yalnız yenisi gider).
static LOOK_FOLLOWED: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// Two files selected in one pane, for the preview pane to offer their diff: the pair Space gives DirectLook (`look_pair`), the
/// upper one first. A selection of more or fewer, a folder, or an item inside an archive gives none.
fn two_selected_files(tab: &FolderView) -> Option<(PathBuf, PathBuf)> {
    let mut sel = tab.selected.iter().copied();
    let (Some(a), Some(b), None) = (sel.next(), sel.next(), sel.next()) else { return None };
    // (the pane asks at every frame: the list is walked with plain compares and left at the second one)
    let shown: Vec<(PathBuf, bool)> =
        tab.visible.iter().copied().filter(|&ei| ei == a || ei == b).take(2).filter_map(|ei| Some((tab.path_of(ei)?, tab.entries.get(ei as usize)?.is_dir()))).collect();
    look_pair(&shown, |p| crate::archive_view::split_inside(p).is_some())
}

/// The one file selected in a pane (folders and other selections give none).
fn one_selected_file(tab: &FolderView) -> Option<PathBuf> {
    let mut sel = tab.selected.iter().copied();
    let (Some(ei), None) = (sel.next(), sel.next()) else { return None };
    if tab.entries.get(ei as usize)?.is_dir() {
        return None;
    }
    tab.path_of(ei)
}

/// The two files Space compares: exactly two selected, both files. A folder is not compared, nor
/// an item inside an archive (`inside_archive`: it has no path of its own to open).
fn look_pair(selection: &[(PathBuf, bool)], inside_archive: impl Fn(&Path) -> bool) -> Option<(PathBuf, PathBuf)> {
    match selection {
        [(a, false), (b, false)] if !inside_archive(a) && !inside_archive(b) => Some((a.clone(), b.clone())),
        _ => None,
    }
}

/// Settings as a tab in the newest live window (the tray, DirectLook's menu); false when no
/// window is open and the caller should open one.
pub fn open_settings_in_window(cx: &mut App) -> bool {
    let list = cx.try_global::<OpenWorkspaces>().map(|g| g.0.clone()).unwrap_or_default();
    for (handle, ws) in list.into_iter().rev() {
        let Some(ws) = ws.upgrade() else { continue };
        let ok = handle
            .update(cx, |_, window, cx| {
                ws.update(cx, |w, cx| w.open_settings_tab(window, cx));
                window.activate_window();
            })
            .is_ok();
        if ok {
            return true;
        }
    }
    false
}

pub fn route_ipc(msg: String, cx: &mut App) {
    match crate::look::ipc::ToApp::decode(&msg) {
        Some(crate::look::ipc::ToApp::LookClosed) => {
            crate::folder_view::QUICK_LOOK_OPEN.store(false, std::sync::atomic::Ordering::Relaxed);
            *LOOK_FOLLOWED.lock().unwrap() = None;
            return;
        }
        Some(crate::look::ipc::ToApp::OpenSettings) => {
            crate::settings_view::open_page(crate::settings_view::Page::Look, cx);
            // a tab in the window being used; a new window only when none is open
            if !open_settings_in_window(cx) {
                crate::open_main_window(Some(Location::Settings), None, None, cx);
            }
            return;
        }
        None => {}
    }
    if let Some(file) = msg.strip_prefix(SELECT_HERE_PREFIX) {
        if !select_in_open_folder(std::path::Path::new(file), cx) {
            route_ipc(format!("{SELECT_PREFIX}{file}"), cx);
        }
        return;
    }
    if msg.trim() == NEW_WINDOW_ARG {
        crate::open_main_window(Some(Location::Home), None, None, cx);
        return;
    }
    if msg.trim() == crate::quick_search::LAUNCH_ARG {
        crate::quick_search::toggle(cx);
        return;
    }
    let (loc, select) = parse_launch(&msg);
    let list = cx.try_global::<OpenWorkspaces>().map(|g| g.0.clone()).unwrap_or_default();
    for (handle, ws) in list.into_iter().rev() {
        let Some(ws) = ws.upgrade() else { continue };
        let (target, sel) = (loc.clone(), select.clone());
        let ok = handle
            .update(cx, |_, window, cx| {
                ws.update(cx, |w, cx| w.open_tab_selecting(target, sel, window, cx));
                window.activate_window();
            })
            .is_ok();
        if ok {
            return;
        }
    }
    *START_SELECT.lock().unwrap() = select;
    crate::open_main_window(Some(loc), None, None, cx);
}

/// The live state one command-bar button renders from, read once per bar.
struct BarFlags {
    in_folder: bool,
    /// inside an archive opened like a folder: the bar grows an Extract button there
    in_archive: bool,
    has_sel: bool,
    writable_sel: bool,
    paste_ok: bool,
    preview_open: bool,
    dual_open: bool,
    filter_on: bool,
    term_open: bool,
    details: bool,
    layout_icon: L,
    popups_open: bool,
    menu_tag: Option<&'static str>,
    /// the address bar's navigation buttons grey out where there is nothing to go to
    can_back: bool,
    can_forward: bool,
    can_up: bool,
}

impl Workspace {
    pub fn new(
        start: Option<Location>,
        ipc: Option<futures::channel::mpsc::UnboundedReceiver<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        if let Some(mut rx) = ipc {
            cx.spawn_in(window, async move |this, cx| {
                use futures::StreamExt;
                while let Some(msg) = rx.next().await {
                    let (loc, select) = parse_launch(&msg);
                    let ok = this
                        .update_in(cx, |ws, window, cx| {
                            ws.open_tab_selecting(loc, select, window, cx);
                            window.activate_window();
                        })
                        .is_ok();
                    if !ok {
                        break;
                    }
                }
            })
            .detach();
        }
        let places = cx.new(Places::new);
        let kde_connect = cx.global::<crate::settings::Settings>().kde_connect;
        places.update(cx, |p, cx| p.set_kde_enabled(kde_connect, cx));
        let images = cx.new(ImageCache::new);
        let ops = cx.global::<crate::status_center::OpsGlobal>().0.clone();
        cx.observe(&ops, |_, _, cx| cx.notify()).detach();
        let preview = {
            let images = images.clone();
            cx.new(|cx| Preview::new(images, cx))
        };
        cx.observe(&places, |_, _, cx| {
            cx.notify()
        })
        .detach();
        let address = cx.new(|cx| InputState::new(window, cx).placeholder(t!("Enter a path")));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t!("Search")));
        let filter_input = cx.new(|cx| InputState::new(window, cx).placeholder(t!("File name")));

        let mut subs = Vec::new();
        // Settings → "tab_focus_cycle": Tab and Shift+Tab go round the tab bar, the sidebar and the panes, and the tab bar's and the
        // sidebar's own keys. Their focus handles are tracked by no element, so their keys reach no element's listener and are
        // taken here, before the bindings.
        let window_id = window.window_handle().window_id();
        let ws = cx.entity().downgrade();
        subs.push(cx.intercept_keystrokes(move |ev, window, cx| {
            if window.window_handle().window_id() != window_id || !cx.global::<crate::settings::Settings>().tab_focus_cycle {
                return;
            }
            let Some(ws) = ws.upgrade() else { return };
            let ks = &ev.keystroke;
            ws.update(cx, |this, cx| {
                if this.tabbar_focus.is_focused(window) {
                    this.tabbar_key(ks, window, cx);
                } else if this.sidebar_focus.is_focused(window) {
                    this.sidebar_key(ks, window, cx);
                } else if ks.key == "tab" && !ks.modifiers.control && !ks.modifiers.alt && !ks.modifiers.platform {
                    // from the file list only (not a rename box, the address bar or a dialog's text box)
                    let ctx = &ev.context_stack;
                    let in_list = ctx.last().is_some_and(|c| c.contains(crate::actions::FOLDER_CTX));
                    if in_list && !ctx.iter().any(|c| c.contains("RenameBox")) {
                        this.cycle_ring(!ks.modifiers.shift, window, cx);
                        cx.stop_propagation();
                    }
                }
            });
        }));
        subs.push(cx.subscribe_in(&address, window, |this, input, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } => {
                // a picked completion is a real path from the list, never a pattern
                let from_completion = this.addr_sel.is_some();
                let text = match this.addr_sel.and_then(|i| this.addr_suggest.get(i)) {
                    Some(p) => p.to_string_lossy().into_owned(),
                    None => input.read(cx).value().to_string(),
                };
                this.clear_suggestions();
                this.editing_address = false;
                // ">make": run it in a terminal, in this folder
                if let Some(cmd) = crate::terminal::address_command(&text) {
                    // in the terminal pane, in this folder
                    let cmd = Some(cmd.to_string()).filter(|c| !c.is_empty());
                    this.show_terminal(cmd, window, cx);
                    return;
                }
                if text.trim().to_lowercase().starts_with("shell:") {
                    // resolve in the background (shell namespace), then navigate
                    let t = text.trim().to_string();
                    let work = cx.background_spawn(async move { rf_linux::shell::resolve_shell_path(&t) });
                    cx.spawn_in(window, async move |this, cx| {
                        if let Some(p) = work.await {
                            let _ = this.update_in(cx, |ws, window, cx| ws.navigate(Location::Path(p), window, cx));
                        }
                    })
                    .detach();
                    this.focus_active(window, cx);
                    cx.notify();
                    return;
                }
                // "*jpg": no folder the user means can carry those characters, so this is a search of the
                // open folder, exactly as typed into the search box — not a path that quietly lands on the
                // nearest folder above it (upstream rustyfiles issue 5247)
                if !from_completion && is_name_pattern(&text) {
                    let q = text.trim().to_string();
                    let root = this.active_tab().read(cx).location().path().map(Path::to_path_buf);
                    if let Some(root) = root {
                        this.active_tab().clone().update(cx, |v, cx| v.navigate(Location::Search { root, query: q }, cx));
                    }
                    this.focus_active(window, cx);
                    cx.notify();
                    return;
                }
                if let Some(loc) = parse_location(&tidy_slashes(&text)) {
                    let path = match &loc { Location::Path(p) => Some(p.clone()), _ => None };
                    match path {
                        // a pasted file path: open it exactly like a double-click (the
                        // "Opening …" chip, the busy cursor, the failure alert) and show
                        // the folder that contains it
                        Some(p) if p.is_file() => {
                            let dir = p.parent().map(Path::to_path_buf);
                            crate::folder_view::open_in_background(p, cx);
                            if let Some(dir) = dir {
                                this.navigate(Location::Path(dir), window, cx);
                            }
                        }
                        // an existing folder: show it as usual
                        Some(p) if p.exists() => this.navigate(Location::Path(p), window, cx),
                        // a path that does not exist: quietly fall back to the nearest
                        // folder above it and show that
                        Some(p) => match nearest_existing_folder(&p) {
                            Some(dir) => this.navigate(Location::Path(dir), window, cx),
                            None => this.navigate(loc, window, cx),
                        },
                        None => this.navigate(loc, window, cx),
                    }
                }
                this.focus_active(window, cx);
                cx.notify();
            }
            InputEvent::Blur => {
                this.editing_address = false;
                this.clear_suggestions();
                cx.notify();
            }
            InputEvent::Change => {
                // the highlight belongs to the previous text
                this.addr_sel = None;
                if this.editing_address {
                    let text = input.read(cx).value().to_string();
                    // a run of slashes cannot be typed outside the two exceptions (a leading
                    // "//" and a leading "scheme://"): the box is kept in tidy form and the
                    // suggestions follow it; a ">command" is left alone, slashes and all
                    let tidy = if text.trim_start().starts_with('>') {
                        text.clone()
                    } else {
                        tidy_slashes(&text)
                    };
                    if tidy != text {
                        input.update(cx, |i, cx| i.set_value(tidy.clone(), window, cx));
                    }
                    this.update_suggestions(tidy, cx);
                }
            }
            _ => {}
        }));
        subs.push(cx.subscribe_in(&filter_input, window, |this, input, ev: &InputEvent, window, cx| match ev {
            InputEvent::Change => {
                let q = input.read(cx).value().to_string();
                if let Some(tab) = this.tabs.get(this.active).map(|t| t.view().clone()) {
                    tab.update(cx, |v, cx| v.set_query(q, cx));
                }
            }
            InputEvent::PressEnter { .. } => this.focus_active(window, cx),
            _ => {}
        }));
        subs.push(cx.subscribe_in(&search, window, |this, input, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                // Enter: search this folder and all subfolders.
                let q = input.read(cx).value().trim().to_string();
                let root = this.active_tab().read(cx).location().path().map(Path::to_path_buf);
                if let (false, Some(root)) = (q.is_empty(), root) {
                    this.active_tab().clone().update(cx, |v, cx| v.navigate(Location::Search { root, query: q }, cx));
                    this.focus_active(window, cx);
                }
                return;
            }
            if let InputEvent::Change = ev {
                let q = input.read(cx).value().to_string();
                if let Some(tab) = this.tabs.get(this.active).map(|t| t.view().clone()) {
                    tab.update(cx, |v, cx| v.set_query(q, cx));
                }
            }
            // clicking elsewhere: the Omnibar shows the path again (the query stays as a chip)
            if let InputEvent::Blur = ev {
                if this.search_mode {
                    this.search_mode = false;
                    cx.notify();
                }
            }
        }));

        cx.observe_global::<crate::settings::Settings>(|this, cx| {
            let s = cx.global::<crate::settings::Settings>();
            // a file dialog keeps its own preview state (shown by default)
            this.preview_open = s.preview_open;
            this.sidebar_rail = s.sidebar_rail;

            this.sidebar_open = s.sidebar_open;
            let kde_connect = s.kde_connect;
            this.places.update(cx, |p, cx| p.set_kde_enabled(kde_connect, cx));
            cx.notify();
        })
        .detach();
        cx.observe_window_bounds(window, |_: &mut Self, _, cx| {
            cx.notify();
        })
        .detach();
        let ws = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            let wb = window.window_bounds();
            if let Some(ws) = ws.upgrade() {
                ws.update(cx, |w, cx| w.save_session(Some(wb), cx));
            }
            true
        });
        let prefs = cx.global::<crate::settings::Settings>().clone();
        {
            let entry = (window.window_handle(), cx.entity().downgrade());
            let list = &mut cx.default_global::<OpenWorkspaces>().0;
            list.retain(|(_, w)| w.upgrade().is_some());
            list.push(entry);
        }
        let shelf = cx.new(crate::shelf_view::ShelfView::new);
        let shelf_sub = cx.subscribe_in(&shelf, window, |this, _, ev, window, cx| this.on_shelf_event(ev, window, cx));

        let mut this = Self {
            tabs: Vec::new(),
            active: 0,
            closed: Vec::new(),
            places,
            images,
            ops,
            preview,
            quick_look: None,
            preview_open: prefs.preview_open,
            shelf,
            shelf_open: false,
            bar_menu_open: None,
            address,
            editing_address: false,
            search_mode: false,
            frame_dark: None,
            applied_backdrop: None,
            addr_suggest: Vec::new(),
            addr_scroll: ScrollHandle::new(),
            addr_sel: None,
            _addr_task: None,
            search,
            filter_bar: false,
            filter_input,
            sidebar_open: prefs.sidebar_open,
            compact: None,
            sidebar_w: prefs.sidebar_width.clamp(SIDEBAR_MIN, SIDEBAR_MAX),
            sidebar_rail: prefs.sidebar_rail,
            rail_peek: [false; 2],
            tree: Default::default(),
            tree_icons: Default::default(),
            rail_peek_bg: None,
            preview_w: prefs.preview_width.clamp(PREVIEW_MIN, PREVIEW_MAX),
            _width_save: None,
            term_h: prefs.terminal_height.clamp(TERM_MIN, 2000.),
            split: prefs.dual_pane_split.clamp(SPLIT_MIN, 1. - SPLIT_MIN),
            palette: None,
            bulk: None,
            last_title: String::new(),
            last_icon: None,
            tab_scroll: ScrollHandle::new(),
            tab_scrolled_to: None,
            sidebar_scroll: ScrollHandle::new(),
            tabs_vertical: false,
            tabbar_focus: cx.focus_handle(),
            tabbar_cursor: 0,
            tabbar_ring: None,
            sidebar_focus: cx.focus_handle(),
            sidebar_kb: 0,
            sidebar_kb_rows: std::cell::RefCell::new(Vec::new()),
            sidebar_kb_ring: None,
            tab_anim: None,
            tab_anim_serial: 0,
            drag_hover_tab: None,
            sidebar_ext_drag: false,
            viewport_w: 1300.,
            last_session: Vec::new(),
            _bulk_sub: None,
            _palette_sub: None,
            quick_jump: None,
            _quick_jump_sub: None,
            _subs: { let mut s = subs; s.push(shelf_sub); s },
        };
        match start {
            Some(loc) => {
                let select = START_SELECT.lock().unwrap().take();
                this.open_tab_selecting(loc, select, window, cx)
            }
            None if prefs.startup == crate::settings::StartupPref::Continue && !prefs.session_tabs.is_empty() => {
                for (i, t) in prefs.session_tabs.iter().enumerate() {
                    let loc = if t.is_empty() { Location::Home } else { parse_launch(t).0 };
                    this.open_tab(loc, window, cx);
                    // a tab that was split comes back split, its right pane at its folder
                    if let Some(r) = prefs.session_tabs_right.get(i).filter(|s| !s.is_empty()) {
                        this.open_right_pane(i, parse_launch(r).0, window, cx);
                    }
                }
                this.apply_marks(&prefs.session_tab_marks);
                let a = prefs.session_active.min(this.tabs.len() - 1);
                this.activate(a, window, cx);
            }
            None if prefs.startup == crate::settings::StartupPref::Pages && !prefs.startup_pages.is_empty() => {
                for t in &prefs.startup_pages {
                    let loc = parse_location(t).unwrap_or(Location::Home);
                    this.open_tab(loc, window, cx);
                }
                this.activate(0, window, cx);
            }
            None => this.open_tab(Location::Home, window, cx),
        }
        this
    }

    /// The preview pane on/off: the saved setting, or only this window when it is a file dialog.
    fn toggle_preview(&mut self, cx: &mut Context<Self>) {
        let v = !self.preview_open;
        crate::settings::update(cx, |s| s.preview_open = v);
    }

    pub(crate) fn active_view(&self) -> Entity<FolderView> {
        self.active_tab().clone()
    }

    pub fn save_session(&mut self, bounds: Option<WindowBounds>, cx: &mut Context<Self>) {
        let placement = bounds.map(|wb| {
            let (b, max) = match wb {
                WindowBounds::Windowed(b) => (b, 0.),
                WindowBounds::Maximized(b) | WindowBounds::Fullscreen(b) => (b, 1.),
            };
            [f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height), max]
        });
        let tabs: Vec<String> = self
            .tabs
            .iter()
            .map(|t| session_text(t.left.read(cx).location()))
            .collect();
        // the right pane of a split tab, so a dual pane comes back the way it was left
        let tabs_right: Vec<String> = self
            .tabs
            .iter()
            .map(|t| t.right.as_ref().map(|r| session_text(r.read(cx).location())).unwrap_or_default())
            .collect();
        let active = self.active;
        let marks = self.marks_now();
        cx.update_global::<crate::settings::Settings, _>(|s, _| {
            s.session_tabs = tabs;
            s.session_tabs_right = tabs_right;
            s.session_active = active;
            s.session_tab_marks = marks;
            if placement.is_some() {
                s.window = placement;
            }
        });
        // synchronous: the process is about to exit
        cx.global::<crate::settings::Settings>().save();
    }

    fn active_tab(&self) -> &Entity<FolderView> {
        self.tabs[self.active].view()
    }

    /// The two files the preview pane offers to compare: two selected in the active pane, or, in a split tab, one selected in
    /// each pane, the left (or top) pane's first, as the panes are laid out.
    pub(crate) fn preview_pair(&self, cx: &App) -> Option<(PathBuf, PathBuf)> {
        let here = self.active_tab().read(cx);
        if here.selected.len() != 1 {
            return two_selected_files(here);
        }
        let tab = &self.tabs[self.active];
        let (left, right) = (one_selected_file(tab.left.read(cx))?, one_selected_file(tab.right.as_ref()?.read(cx))?);
        look_pair(&[(left, false), (right, false)], |p| crate::archive_view::split_inside(p).is_some())
    }

    fn focus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        let fh = self.active_tab().read(cx).focus.clone();
        window.focus(&fh, cx);
    }

    fn new_view(&mut self, loc: Location, window: &mut Window, cx: &mut Context<Self>) -> Entity<FolderView> {
        let places = self.places.clone();
        let images = self.images.clone();
        let tab = cx.new(|cx| FolderView::new(loc, places, images, cx));
        let sub = cx.subscribe_in(&tab, window, |this, emitter, ev: &FolderEvent, window, cx| match ev {
            FolderEvent::ToOtherPane(kind, paths) => {
                if let Some(other) = this.other_pane(emitter) {
                    let dest = match other.read(cx).location() {
                        Location::Path(p) if rf_linux::network::server_root(p).is_none() => Some(p.clone()),
                        _ => None,
                    };
                    if let Some(dest) = dest {
                        crate::status_center::transfer(cx, *kind, paths.clone(), dest);
                    }
                }
            }
            FolderEvent::OpenInOtherPane(loc) => {
                if let Some(other) = this.other_pane(emitter) {
                    other.update(cx, |v, cx| v.navigate(loc.clone(), cx));
                }
            }
            FolderEvent::OpenInNewTab(loc) => {
                // a view asked for by name (disk usage) is what the user wants to see now
                let wanted = matches!(loc, Location::DiskUsage(_));
                let front = wanted || cx.global::<crate::settings::Settings>().focus_new_tab;
                this.open_tab_beside(loc.clone(), None, front, true, window, cx);
            }
            FolderEvent::OpenInNewWindow(loc) => {
                let loc = loc.clone();
                let mut b = window.bounds();
                b.origin.x += px(36.);
                b.origin.y += px(36.);
                cx.defer(move |cx| crate::open_main_window(Some(loc), None, Some(WindowBounds::Windowed(b)), cx));
            }
            FolderEvent::QuickLook => this.toggle_quick_look(cx),
            FolderEvent::NeedPassword(archive, wrong) => {
                let view = emitter.downgrade();
                crate::archive_view::ask_password(archive.clone(), *wrong, window, cx, move |cx| {
                    let _ = view.update(cx, |v, cx| v.refresh(cx));
                });
            }
            // only the Open/Save dialog's list picks
            FolderEvent::Picked(_) => {}
            FolderEvent::BulkRename(paths) => this.open_bulk_rename(paths.clone(), window, cx),
            FolderEvent::AddToShelf(paths) => {
                let paths = paths.clone();
                this.shelf.update(cx, |s, cx| {
                    s.add(paths, cx);
                });
                this.shelf_open = true;
                cx.notify();
            }
        });
        self._subs.push(sub);
        cx.observe(&tab, |_, _, cx| cx.notify()).detach();
        tab
    }

    /// The tab that already shows `loc` in one of its panes (the focused pane first).
    fn tab_showing(&self, loc: &Location, cx: &App) -> Option<usize> {
        self.tabs.iter().position(|t| t.view().read(cx).location() == loc)
            .or_else(|| self.tabs.iter().position(|t| t.left.read(cx).location() == loc || t.right.as_ref().is_some_and(|r| r.read(cx).location() == loc)))
    }

    /// A place of the sidebar in a tab of its own (the middle button or Ctrl+click, as the folder
    /// tree and the bookmarks bar do). Home and the Recycle Bin already shown: that tab comes
    /// forward instead of a second one of the same (upstream rustyfiles issue 300).
    fn open_place_tab(&mut self, loc: Location, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(loc, Location::Home | Location::RecycleBin)
            && let Some(ix) = self.tab_showing(&loc, cx)
        {
            self.activate(ix, window, cx);
            return;
        }
        self.open_tab_beside(loc, None, false, true, window, cx);
    }

    /// A tab the user opens in this window, shown at once (`front`) or left behind, with `select`
    /// selected in it. "Open new tabs next to the current tab" puts it right after the tab in
    /// front; with `reuse` and "Switch to the tab that already shows a folder" a folder a tab
    /// already shows brings that tab to the front instead.
    fn open_tab_beside(&mut self, loc: Location, select: Option<String>, front: bool, reuse: bool, window: &mut Window, cx: &mut Context<Self>) {
        let prefs = cx.global::<crate::settings::Settings>();
        let (beside_on, reuse_on) = (prefs.new_tabs_beside, prefs.reuse_existing_tab);
        if reuse && reuse_on && matches!(loc, Location::Path(_))
            && let Some(ix) = self.tab_showing(&loc, cx)
        {
            self.activate(ix, window, cx);
            if let Some(name) = select {
                self.active_tab().update(cx, |v, _| v.set_reselect(name));
            }
            return;
        }
        let (from, count) = (self.active, self.tabs.len());
        let me = self.tabs.get(from).map(|t| t.left.entity_id());
        let openers: Vec<Option<EntityId>> = self.tabs.iter().map(|t| t.opener).collect();
        self.open_tab_selecting(loc, select, window, cx);
        let added = self.tabs.len() > count;
        let beside = me.filter(|_| added && beside_on);
        if let Some(me) = beside {
            self.move_tab(count, beside_slot(&self.pinned_flags(), &openers, from, &me), window, cx);
        }
        let opened = self.active;
        if added && !front {
            self.activate(from, window, cx);
            if let Some(t) = self.tabs.get_mut(opened).filter(|_| opened != from) {
                t.opener = beside;
            }
        }
    }

    /// `open_tab`, then selects `select` (a name in that folder) once it is listed.
    pub fn open_tab_selecting(&mut self, loc: Location, select: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_tab(loc, window, cx);
        if let Some(name) = select {
            self.active_tab().update(cx, |v, _| v.set_reselect(name));
        }
    }

    pub fn open_tab(&mut self, loc: Location, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.new_view(loc, window, cx);
        self.tabs.push(Tab::new(view.clone()));
        let ix = self.tabs.len() - 1;
        // Settings → Appearance → Animations: the "+" grows into the new tab, then a new "+"
        // slides out from behind it. Purely visual: the tab is already open and usable.
        let animate = crate::settings::animations();
        cx.set_reduce_motion(!animate);
        if animate {
            self.tab_anim_serial += 1;
            let serial = self.tab_anim_serial;
            self.tab_anim = Some((view, serial));
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(TAB_ANIM_MS + PLUS_ANIM_MS + 100)).await;
                let _ = this.update(cx, |ws, cx| {
                    if ws.tab_anim.as_ref().is_some_and(|(_, s)| *s == serial) {
                        ws.tab_anim = None;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        self.activate(ix, window, cx);
        // Settings → "Open new tabs in dual pane"
        if cx.global::<crate::settings::Settings>().dual_pane_new_tabs && self.tabs[ix].left.read(cx).location().path().is_some() {
            self.toggle_dual_pane(window, cx);
        }
    }

    /// Files are being dragged; `over` tells whether the pointer is on tab `i`. Held on an
    /// inactive tab for a moment, that tab comes forward so the files can be dropped into it.
    fn drag_over_tab(&mut self, i: usize, over: bool, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.drag_hover_tab.map(|(t, _)| t);
        if !over {
            if current == Some(i) {
                self.drag_hover_tab = None;
            }
            return;
        }
        if i == self.active || current == Some(i) {
            return;
        }
        self.tab_anim_serial += 1;
        let serial = self.tab_anim_serial;
        self.drag_hover_tab = Some((i, serial));
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(DRAG_HOVER_MS)).await;
            let _ = this.update_in(cx, |ws, window, cx| {
                // still on the same tab and still dragging
                if ws.drag_hover_tab == Some((i, serial)) && cx.has_active_drag() && i < ws.tabs.len() {
                    ws.drag_hover_tab = None;
                    ws.activate(i, window, cx);
                }
            });
        })
        .detach();
    }

    /// Opens/closes the second pane of the current tab (it starts at the same folder).
    /// Shift+F2: the two panes' folders are compared, or no longer. Each pane marks what the other folder lacks, what is newer or
    /// older there and what differs (as Total Commander's "Compare directories"). The marks follow the folders as they change. A
    /// tab with one pane gets its second pane first. Nothing is selected, on and off: the user's selection stays theirs ("Select
    /// what's different" selects what is worth copying when asked).
    fn toggle_compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ix = self.active;
        if self.tabs[ix].right.is_none() {
            self.toggle_dual_pane(window, cx);
        }
        let (left, right) = (self.tabs[ix].left.clone(), self.tabs[ix].right.clone());
        let Some(right) = right else { return };
        if left.read(cx).is_compared() {
            for v in [&left, &right] {
                v.update(cx, |v, cx| {
                    v.compare = None;
                    cx.notify();
                });
            }
        } else {
            let (first, second) = crate::folder_view::compare::CompareLink::pair(&left, &right);
            for (v, link) in [(&left, first), (&right, second)] {
                v.update(cx, |v, cx| {
                    v.compare = Some(link);
                    cx.notify();
                });
            }
        }
        cx.notify();
    }

    /// "Select what's different": the active pane selects what is worth copying to the other one, the tab's comparison started
    /// first if it is not on. The other pane's selection is left as it is.
    fn select_compare_differences(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.tabs[self.active].left.read(cx).is_compared() {
            self.toggle_compare(window, cx);
        }
        let pane = self.active_tab().clone();
        pane.update(cx, |v, cx| v.select_compare_differences(cx));
    }

    /// The files that only their contents can tell apart (same name, size and time in both panes) read and compared, the tab's
    /// comparison started first if it is not on.
    fn compare_contents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.tabs[self.active].left.read(cx).is_compared() {
            self.toggle_compare(window, cx);
        }
        let (left, right) = (self.tabs[self.active].left.clone(), self.tabs[self.active].right.clone());
        if let Some(right) = right {
            crate::folder_view::compare::check_contents(&left, &right, window, cx);
        }
    }

    /// "Compare subfolders too": the subfolders of the two panes compared too, or no longer; the tab's comparison started first
    /// if it is not on (and then the subfolders are switched on).
    fn compare_subfolders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.tabs[self.active].left.read(cx).is_compared() {
            self.toggle_compare(window, cx);
        }
        let (left, right) = (self.tabs[self.active].left.clone(), self.tabs[self.active].right.clone());
        let Some(right) = right else { return };
        let on = !left.read(cx).compare_subfolders();
        left.update(cx, |v, cx| {
            v.set_compare_subfolders(on);
            cx.notify();
        });
        right.update(cx, |_, cx| cx.notify());
    }

    fn toggle_dual_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ix = self.active;
        if self.tabs[ix].right.is_some() {
            // the pane that stays: the left one, unless Settings says the left one goes, or the one not in use
            if closes_left(cx.global::<crate::settings::Settings>().dual_pane_close, self.tabs[ix].right_active) {
                if let Some(right) = self.tabs[ix].right.take() {
                    self.tabs[ix].left = right;
                }
            }
            self.tabs[ix].right = None;
            self.tabs[ix].right_active = false;
            self.tabs[ix].left.update(cx, |v, _| v.leave_split());
        } else {
            let loc = self.tabs[ix].left.read(cx).location().clone();
            let view = self.new_view(loc, window, cx);
            view.update(cx, |v, _| v.dual = true);
            self.tabs[ix].left.update(cx, |v, _| v.dual = true);
            self.tabs[ix].right = Some(view);
            self.tabs[ix].right_active = true;
        }
        self.wire_siblings(ix, cx);
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Restores a session's split tab: the right pane at its saved folder. The left one keeps
    /// focus (`activate` focuses it afterwards), unlike the toggle, which moves focus to the
    /// new pane.
    fn open_right_pane(&mut self, ix: usize, loc: Location, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.tabs.len() || self.tabs[ix].right.is_some() {
            return;
        }
        let view = self.new_view(loc, window, cx);
        view.update(cx, |v, _| v.dual = true);
        self.tabs[ix].left.update(cx, |v, _| v.dual = true);
        self.tabs[ix].right = Some(view);
        self.tabs[ix].right_active = false;
        self.wire_siblings(ix, cx);
        cx.notify();
    }

    /// Points each pane of a split tab at the other one, so "same layout in both panes" can
    /// mirror a layout change across them; a single pane carries no sibling.
    fn wire_siblings(&mut self, ix: usize, cx: &mut Context<Self>) {
        let left = self.tabs[ix].left.clone();
        let right = self.tabs[ix].right.clone();
        let right_w = right.as_ref().map(|r| r.downgrade());
        let left_w = left.downgrade();
        left.update(cx, |v, _| v.sibling = right_w);
        if let Some(r) = right {
            r.update(cx, |v, _| v.sibling = Some(left_w));
        }
    }

    /// The pane next to `view` when its tab is split.
    fn other_pane(&self, view: &Entity<FolderView>) -> Option<Entity<FolderView>> {
        self.tabs.iter().find_map(|t| match &t.right {
            Some(r) if r == view => Some(t.left.clone()),
            Some(r) if &t.left == view => Some(r.clone()),
            _ => None,
        })
    }

    fn set_active_pane(&mut self, right: bool, cx: &mut Context<Self>) {
        let t = &mut self.tabs[self.active];
        if t.right.is_some() && t.right_active != right {
            t.right_active = right;
            cx.notify();
        }
    }

    fn activate(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.tabs.len() {
            return;
        }
        self.active = ix;
        self.tabs[ix].opener = None;
        let q = self.active_tab().read(cx).filter.query.clone();
        self.search.update(cx, |s, cx| s.set_value(q, window, cx));
        self.editing_address = false;
        self.focus_active(window, cx);
        cx.notify();
    }

    fn close_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        // a pinned tab is closed only after it is unpinned (Ctrl+W, a middle click and the menu
        // all come through here)
        if self.tabs.get(ix).is_some_and(|t| t.pinned) {
            return;
        }
        // the active index may stay the same while the tab under it changes: re-scroll
        self.tab_scrolled_to = None;
        if self.tabs.len() <= 1 {
            window.remove_window();
            return;
        }
        let tab = self.tabs.remove(ix);
        self.closed.push(tab.view().read(cx).location().clone());
        let next = if self.active > ix || self.active >= self.tabs.len() {
            self.active.saturating_sub(1)
        } else {
            self.active
        };
        self.activate(next.min(self.tabs.len() - 1), window, cx);
    }

    fn close_other_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keep = self.active;
        let keep_left = self.tabs[keep].left.clone();
        for i in others_to_close(&self.pinned_flags(), keep).into_iter().rev() {
            let tab = self.tabs.remove(i);
            self.closed.push(tab.view().read(cx).location().clone());
        }
        self.tab_scrolled_to = None;
        // (the pinned tabs that stay are in front of it)
        let ix = self.tabs.iter().position(|t| t.left == keep_left).unwrap_or(0);
        self.activate(ix, window, cx);
    }

    /// Each tab's pinned flag, in order.
    fn pinned_flags(&self) -> Vec<bool> {
        self.tabs.iter().map(|t| t.pinned).collect()
    }

    /// The pinned and named tabs as the session keeps them.
    fn marks_now(&self) -> Vec<crate::settings::SessionTabMark> {
        tab_marks(&self.tabs.iter().map(|t| (t.pinned, t.name.clone())).collect::<Vec<_>>())
    }

    /// Pins and names the tabs as the session recorded (see [`marks_to_restore`]).
    fn apply_marks(&mut self, marks: &[crate::settings::SessionTabMark]) {
        let n = self.tabs.len();
        for (t, (pinned, name)) in self.tabs.iter_mut().zip(marks_to_restore(marks, n)) {
            t.pinned = pinned;
            t.name = name;
        }
    }

    /// Closes every tab and leaves one at Home (the closed ones can be reopened, Ctrl+Shift+T).
    fn close_all_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let old = self.tabs.len();
        self.open_tab(Location::Home, window, cx);
        let home = self.tabs.last().map(|t| t.left.clone());
        // (the new tab is the last one; pinned tabs stay)
        for i in (0..old.min(self.tabs.len().saturating_sub(1))).rev() {
            if self.tabs[i].pinned {
                continue;
            }
            let tab = self.tabs.remove(i);
            self.closed.push(tab.view().read(cx).location().clone());
        }
        self.tab_scrolled_to = None;
        let ix = self.tabs.iter().position(|t| Some(&t.left) == home.as_ref()).unwrap_or(0);
        self.activate(ix, window, cx);
    }

    /// Closes the tabs that show what another tab shows (see [`duplicate_tabs`]). They can be
    /// reopened as any closed tab.
    fn close_duplicate_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let gone = self.duplicates_to_close(cx);
        if gone.is_empty() {
            return;
        }
        let active_left = self.tabs[self.active].left.clone();
        for i in gone.into_iter().rev() {
            let tab = self.tabs.remove(i);
            self.closed.push(tab.view().read(cx).location().clone());
        }
        self.tab_scrolled_to = None;
        let ix = self.tabs.iter().position(|t| t.left == active_left).unwrap_or(0);
        self.activate(ix, window, cx);
    }

    /// The duplicate tabs that "Close duplicate tabs" closes (a pinned one stays).
    fn duplicates_to_close(&self, cx: &App) -> Vec<usize> {
        duplicate_tabs(&self.tab_keys(cx), self.active).into_iter().filter(|i| !self.tabs[*i].pinned).collect()
    }

    /// What each tab shows: its left pane's place and its right pane's, if it has one.
    fn tab_keys(&self, cx: &App) -> Vec<(Location, Option<Location>)> {
        self.tabs.iter().map(|t| (t.left.read(cx).location().clone(), t.right.as_ref().map(|r| r.read(cx).location().clone()))).collect()
    }

    fn close_tabs_to_side(&mut self, ix: usize, right: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(keep_left) = self.tabs.get(ix).map(|t| t.left.clone()) else { return };
        for i in side_to_close(&self.pinned_flags(), ix, right).into_iter().rev() {
            let tab = self.tabs.remove(i);
            self.closed.push(tab.view().read(cx).location().clone());
        }
        self.tab_scrolled_to = None;
        let ix = self.tabs.iter().position(|t| t.left == keep_left).unwrap_or(0);
        self.activate(ix, window, cx);
    }

    fn move_tab(&mut self, from: usize, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        if from >= self.tabs.len() || to >= self.tabs.len() {
            return;
        }
        // pinned tabs stay at the left end: a tab dropped across that line goes to its own side
        let to = drag_destination(&self.pinned_flags(), from, to);
        if from == to {
            return;
        }
        let active_left = self.tabs[self.active].left.clone();
        let t = self.tabs.remove(from);
        self.tabs.insert(to, t);
        self.active = self.tabs.iter().position(|t| t.left == active_left).unwrap_or(0);
        let _ = window;
        cx.notify();
    }

    /// Pins tab `ix` (it moves behind the other pinned tabs) or unpins it (it moves in front of the
    /// unpinned ones).
    fn set_tab_pinned(&mut self, ix: usize, pin: bool, cx: &mut Context<Self>) {
        if ix >= self.tabs.len() || self.tabs[ix].pinned == pin {
            return;
        }
        let to = pin_destination(&self.pinned_flags(), ix);
        let active_left = self.tabs[self.active].left.clone();
        let mut tab = self.tabs.remove(ix);
        tab.pinned = pin;
        self.tabs.insert(to, tab);
        self.active = self.tabs.iter().position(|t| t.left == active_left).unwrap_or(0);
        self.tab_scrolled_to = None;
        cx.notify();
    }

    /// Asks for a name for tab `ix`. The name shows in the tab instead of the folder's name (an
    /// empty one gives the folder's name back).
    fn rename_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(ix) else { return };
        let folder = tab.view().read(cx).title(cx).to_string();
        let left = tab.left.clone();
        let current = tab.name.clone().unwrap_or_default();
        let me = cx.entity().downgrade();
        crate::prompt::show(
            t!("Rename"),
            None,
            Some((current, folder)),
            vec![
                crate::prompt::Button::new(t!("Save"), crate::prompt::Kind::Primary, move |text, _, cx| {
                    let name = text.unwrap_or_default().trim().to_string();
                    // (looked up again: the tabs may have moved while the box was open)
                    let _ = me.update(cx, |ws, cx| {
                        if let Some(t) = ws.tabs.iter_mut().find(|t| t.left == left) {
                            t.name = (!name.is_empty()).then_some(name);
                        }
                        cx.notify();
                    });
                    Ok(())
                }),
                crate::prompt::Button::cancel(),
            ],
            window,
            cx,
        );
    }

    fn tab_menu(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        use crate::fluent_menu::{Item, Menu, MenuIcon};
        let me = cx.entity().downgrade();
        let act = |f: fn(&mut Workspace, usize, &mut Window, &mut Context<Workspace>)| {
            let me = me.clone();
            move |w: &mut Window, cx: &mut App| {
                let _ = me.update(cx, |ws, cx| f(ws, ix, w, cx));
            }
        };
        let n = self.tabs.len();
        let flags = self.pinned_flags();
        let is_pinned = flags.get(ix).copied().unwrap_or(false);
        let items = vec![
            Item::action(t!("New tab"), MenuIcon::Lucide(L::Plus), act(|ws, _, w, cx| ws.open_tab_beside(Location::Home, None, true, false, w, cx))).hint("Ctrl+T"),
            Item::action(t!("Duplicate tab"), MenuIcon::Lucide(L::Copy), act(|ws, ix, w, cx| {
                if let Some(loc) = ws.tabs.get(ix).map(|t| t.view().read(cx).location().clone()) {
                    ws.open_tab_beside(loc, None, true, false, w, cx);
                }
            }))
            .hint("Ctrl+Shift+K"),
            Item::action(t!("Move to new window"), MenuIcon::Lucide(L::AppWindow), act(|ws, ix, w, cx| ws.detach_tab(ix, w, cx))).enabled(n > 1),
            if is_pinned {
                Item::action(t!("Unpin"), MenuIcon::Lucide(L::PinOff), act(|ws, ix, _, cx| ws.set_tab_pinned(ix, false, cx)))
            } else {
                Item::action(t!("Pin"), MenuIcon::Lucide(L::Pin), act(|ws, ix, _, cx| ws.set_tab_pinned(ix, true, cx)))
            },
            Item::action(t!("Rename"), MenuIcon::Lucide(L::Pencil), act(|ws, ix, w, cx| ws.rename_tab(ix, w, cx))),
            Item::Separator,
            Item::action(t!("Close other tabs"), MenuIcon::None, act(|ws, ix, w, cx| {
                ws.active = ix;
                ws.close_other_tabs(w, cx)
            }))
            .enabled(!others_to_close(&flags, ix).is_empty()),
            Item::action(t!("Close tabs to the left"), MenuIcon::None, act(|ws, ix, w, cx| ws.close_tabs_to_side(ix, false, w, cx)))
                .enabled(!side_to_close(&flags, ix, false).is_empty()),
            Item::action(t!("Close tabs to the right"), MenuIcon::None, act(|ws, ix, w, cx| ws.close_tabs_to_side(ix, true, w, cx)))
                .enabled(!side_to_close(&flags, ix, true).is_empty()),
            Item::action(t!("Close duplicate tabs"), MenuIcon::None, act(|ws, _, w, cx| ws.close_duplicate_tabs(w, cx)))
                .enabled(!self.duplicates_to_close(cx).is_empty()),
            Item::action(t!("Close all tabs"), MenuIcon::None, act(|ws, _, w, cx| ws.close_all_tabs(w, cx))),
            Item::action(t!("Close tab"), MenuIcon::Lucide(L::X), act(|ws, ix, w, cx| ws.close_tab(ix, w, cx))).hint("Ctrl+W").enabled(!is_pinned),
            Item::Separator,
            Item::action(t!("Reopen closed tab"), MenuIcon::Lucide(L::RotateCcw), act(|ws, _, w, cx| {
                if let Some(loc) = ws.closed.pop() {
                    ws.open_tab(loc, w, cx);
                }
            }))
            .hint("Ctrl+Shift+T")
            .enabled(!self.closed.is_empty()),
        ];
        crate::fluent_menu::show(Menu { quick: Vec::new(), items }, window.mouse_position(), window, cx);
    }

    /// Breadcrumb chevron: pick a subfolder of `dir` (or a drive when `dir` is None).
    fn crumb_menu(&mut self, dir: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let is_drives = dir.is_none();
        // Settings → Appearance → "Desktop icons": the subfolders carry their own desktop picture
        // in the list — the same pictures the file list draws; off: rfiles' folder symbol.
        let themed = cx.global::<crate::settings::Settings>().desktop_icons;
        // List on a worker (can stall on network/optical drives); the shell thread only shows the menu.
        let listing = cx.background_spawn(async move {
            let mut entries: Vec<(String, PathBuf)> = match &dir {
                None => rf_linux::list_drives().into_iter().map(|d| (crate::places::drive_name(&d), d.root)).collect(),
                Some(d) => {
                    let mut v = Vec::new();
                    let _ = rf_linux::list_dir(d, 4096, &|| false, &mut |b| {
                        for e in b {
                            if e.is_dir() && !e.is_hidden() {
                                v.push((e.name.to_string(), d.join(&*e.name)));
                            }
                        }
                    });
                    v.sort_by(|a, b| rf_core::sort::natural_cmp(&a.0, &b.0));
                    v
                }
            };
            entries.truncate(80);
            // each subfolder's desktop picture, drawn here on the worker — the icon files are read
            // and scaled off the shell thread; empty when the setting is off or this is the drive list
            let icons = if themed && dir.is_some() {
                entries
                    .iter()
                    .map(|(_, path)| {
                        let names = rf_linux::xdg_icons::directory_icon_names(path);
                        rf_linux::xdg_icons::render_first(&names, crate::image_cache::ICON_PX)
                    })
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            (entries, icons)
        });
        let pos = window.mouse_position() + point(px(-12.), px(14.));
        cx.spawn_in(window, async move |this, cx| {
            use crate::fluent_menu::{Item, Menu, MenuIcon};
            let (entries, icons) = listing.await;
            let _ = this.update_in(cx, |_, window, cx| {
                let me = cx.entity().downgrade();
                let folder = MenuIcon::Tinted(L::Folder, crate::theme::kind_color(crate::icons::Category::Folder, true));
                let items: Vec<Item> = if entries.is_empty() {
                    vec![Item::action(t!("(no subfolders)"), MenuIcon::None, |_, _| {}).enabled(false)]
                } else {
                    entries
                        .into_iter()
                        .enumerate()
                        .map(|(i, (n, path))| {
                            let me = me.clone();
                            let icon = if is_drives {
                                MenuIcon::Lucide(L::HardDrive)
                            } else {
                                icons
                                    .get(i)
                                    .and_then(|b| b.as_ref())
                                    .and_then(crate::image_cache::to_render_image)
                                    .map(MenuIcon::Image)
                                    .unwrap_or_else(|| folder.clone())
                            };
                            Item::action(n, icon, move |w, cx| {
                                let p = path.clone();
                                let _ = me.update(cx, |ws, cx| ws.navigate(Location::Path(p), w, cx));
                            })
                        })
                        .collect()
                };
                crate::fluent_menu::show(Menu { quick: Vec::new(), items }, pos, window, cx);
            });
        })
        .detach();
    }

    fn toggle_quick_look(&mut self, cx: &mut Context<Self>) {
        use std::sync::atomic::Ordering;
        if !cx.global::<crate::settings::Settings>().directlook_enabled {
            return;
        }
        let open = crate::folder_view::QUICK_LOOK_OPEN.load(Ordering::Relaxed);
        if !open {
            let tab = self.active_tab().read(cx);
            // two files selected: DirectLook shows them side by side (the upper one on the left; a selection of thousands is
            // not walked for this)
            let two = if tab.selected.len() == 2 { tab.selection_shown_with_kind() } else { Vec::new() };
            let pair = look_pair(&two, |p| crate::archive_view::split_inside(p).is_some()).or_else(|| {
                // panes compared (Shift+F2) and the item under the cursor marked as not the same: it is shown beside the other
                // pane's file of the same name. Only when nothing else is selected: a selection of the user's own goes first.
                let alone = tab.selected.len() <= 1 && tab.selected.iter().all(|ei| tab.cursor_entry() == Some(*ei));
                alone.then(|| tab.compare_pair_at_cursor(cx)).flatten()
            });
            if let Some((left, right)) = pair {
                // the item under the cursor is one of the two: moving off it shows that next item alone, as before
                *LOOK_FOLLOWED.lock().unwrap() = tab.preview_target().map(|(p, _)| p);
                crate::look::ipc::send(crate::look::ipc::Msg::Compare(left, right), true);
                crate::folder_view::QUICK_LOOK_OPEN.store(true, Ordering::Relaxed);
                cx.notify();
                return;
            }
        }
        let target = self.active_tab().read(cx).preview_target().map(|(p, e)| (p, e.size));
        match (open, target) {
            (true, _) => {
                crate::look::ipc::send(crate::look::ipc::Msg::Close, false);
                crate::folder_view::QUICK_LOOK_OPEN.store(false, Ordering::Relaxed);
                *LOOK_FOLLOWED.lock().unwrap() = None;
            }
            (false, Some((path, size))) => {
                *LOOK_FOLLOWED.lock().unwrap() = Some(path.clone());
                // an item inside an archive is extracted first
                crate::archive_view::look_send(path, size, false);
                crate::folder_view::QUICK_LOOK_OPEN.store(true, Ordering::Relaxed);
            }
            (false, None) => {}
        }
        cx.notify();
    }

    /// Panes showing a folder `on_it` go Home (their watchers, size walks and listings stop),
    /// previews of it close, queued thumbnails are dropped. `name` is for the log.
    fn release_where(&mut self, name: &str, on_it: impl Fn(&Path) -> bool, cx: &mut Context<Self>) {
        let views: Vec<Entity<FolderView>> =
            self.tabs.iter().flat_map(|t| std::iter::once(t.left.clone()).chain(t.right.clone())).collect();
        let mut moved = false;
        for v in views {
            let here = v.read(cx).location().path().is_some_and(&on_it);
            if here {
                v.update(cx, |v, cx| v.navigate(Location::Home, cx));
                moved = true;
            }
        }
        self.close_quick_look(cx);
        self.preview.update(cx, |pv, cx| pv.release_where(&on_it, cx));
        self.images.update(cx, |c, _| c.cancel_pending());
        if moved {
            log::info!("{name} is being removed; its panes went Home");
        }
        cx.notify();
    }

    /// Linux: unmounts (or, with `eject`, safely removes) the drive mounted at `root` after
    /// every window let go of it; says why when it can't.
    fn unmount_drive(&mut self, root: PathBuf, eject: bool, window: &mut Window, cx: &mut Context<Self>) {
        release_mount(&root, cx);
        let win = window.window_handle();
        let work = cx.background_spawn({
            let root = root.clone();
            async move { if eject { rf_linux::udisks::eject(&root) } else { rf_linux::udisks::unmount(&root) } }
        });
        cx.spawn(async move |this, cx| {
            let r = work.await;
            let _ = this.update(cx, |ws, cx| {
                ws.places.update(cx, |p, cx| p.refresh(cx));
                if let Err(e) = r {
                    log::warn!("unmount {}: {e:#}", root.display());
                    let title = if eject { t!("Couldn't eject the drive") } else { t!("Couldn't unmount the drive") };
                    crate::ops::alert_box(title.to_string(), format!("{e}"), win, cx);
                }
            });
        })
        .detach();
    }

    fn close_quick_look(&mut self, cx: &mut Context<Self>) {
        self.quick_look = None;
        crate::folder_view::QUICK_LOOK_OPEN.store(false, std::sync::atomic::Ordering::Relaxed);
        cx.notify();
    }

    fn open_bulk_rename(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        use crate::bulk_rename::{BulkRename, BulkRenameEvent};
        if paths.len() < 2 {
            return;
        }
        let br = cx.new(|cx| BulkRename::new(paths, window, cx));
        self._bulk_sub = Some(cx.subscribe_in(&br, window, |this, _, ev: &BulkRenameEvent, window, cx| match ev {
            BulkRenameEvent::Close => {
                this.bulk = None;
                this._bulk_sub = None;
                this.with_tab(cx, |v, cx| v.soft_reload(cx));
                this.focus_active(window, cx);
                cx.notify();
            }
        }));
        self.bulk = Some(br);
        cx.notify();
    }

    fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::command_palette::{CommandPalette, PaletteEvent};
        self.quick_jump = None;
        self._quick_jump_sub = None;
        if self.palette.take().is_some() {
            self._palette_sub = None;
            self.focus_active(window, cx);
            cx.notify();
            return;
        }
        let pal = cx.new(|cx| CommandPalette::new(window, cx));
        self._palette_sub = Some(cx.subscribe_in(&pal, window, |this, _, ev: &PaletteEvent, window, cx| {
            this.palette = None;
            this._palette_sub = None;
            this.focus_active(window, cx);
            match ev {
                PaletteEvent::Dismiss => {}
                PaletteEvent::Run(action) => window.dispatch_action(action.boxed_clone(), cx),
                PaletteEvent::Navigate(p) => {
                    if let Some(loc) = parse_location(&p.to_string_lossy()) {
                        this.navigate(loc, window, cx);
                    }
                }
            }
            cx.notify();
        }));
        self.palette = Some(pal);
        cx.notify();
    }

    /// Opens or closes Quick jump (Ctrl+G): the folders open in rfiles' windows, the pinned and recent folders, and the file
    /// index's folders and files.
    pub(crate) fn toggle_quick_jump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::quick_jump::{Entry, Origin, QuickJump, QuickJumpEvent};
        self.palette = None;
        self._palette_sub = None;
        if self.quick_jump.take().is_some() {
            self._quick_jump_sub = None;
            self.focus_active(window, cx);
            cx.notify();
            return;
        }
        if self.active_view().read(cx).renaming.is_some() {
            self.active_view().update(cx, |v, cx| v.cancel_rename(window, cx));
        }
        let current_dir = self.active_tab().read(cx).current_dir();
        let mut locals: Vec<Entry> = open_folders_active_first(cx.entity_id(), cx).into_iter().map(|p| Entry::folder(p, Origin::Open)).collect();
        for t in &self.tabs {
            for v in std::iter::once(&t.left).chain(t.right.as_ref()) {
                if let Some(p) = v.read(cx).location().path() {
                    locals.push(Entry::folder(p.to_path_buf(), Origin::Open));
                }
            }
        }
        locals.extend(self.places.read(cx).pinned.iter().map(|p| Entry::named(p.path.clone(), p.title.clone(), Origin::Pinned)));
        locals.extend(crate::folder_history::recent(30).into_iter().map(|p| Entry::folder(p, Origin::Recent)));
        let (index_on, include_hidden) = {
            let st = cx.global::<crate::settings::Settings>();
            (st.name_index, st.show_hidden)
        };
        let qj = cx.new(|cx| QuickJump::new(current_dir, locals, index_on, include_hidden, window, cx));
        self._quick_jump_sub = Some(cx.subscribe_in(&qj, window, |this, _, ev: &QuickJumpEvent, window, cx| {
            this.quick_jump = None;
            this._quick_jump_sub = None;
            match ev {
                QuickJumpEvent::Dismiss => {}
                QuickJumpEvent::NavigateFolder(dir) => this.navigate(Location::Path(dir.clone()), window, cx),
                QuickJumpEvent::RevealFile(path) => this.reveal_file(path.clone(), window, cx),
                QuickJumpEvent::TypedPath(raw) => {
                    if let Some(Location::Path(p)) = parse_location(raw) {
                        // (a file typed in full is shown in its folder; told off the UI thread, a slow mount must not stall it)
                        let probe = p.clone();
                        let work = cx.background_spawn(async move { probe.is_file() });
                        cx.spawn_in(window, async move |this, cx| {
                            let is_file = work.await;
                            let _ = this.update_in(cx, |ws, window, cx| {
                                if is_file {
                                    ws.reveal_file(p, window, cx);
                                } else {
                                    ws.navigate(Location::Path(p), window, cx);
                                }
                                ws.focus_active(window, cx);
                            });
                        })
                        .detach();
                    }
                }
            }
            this.focus_active(window, cx);
            cx.notify();
        }));
        self.quick_jump = Some(qj);
        cx.notify();
    }

    /// Opens `path`'s folder in the active tab with `path` selected (already there: it is selected).
    fn reveal_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = path.parent().map(Path::to_path_buf) else { return };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let tab = self.active_tab().clone();
        if tab.read(cx).current_dir().as_deref() == Some(parent.as_path()) {
            if !name.is_empty() {
                tab.update(cx, |v, cx| v.select_now(name, cx));
            }
        } else {
            if !name.is_empty() {
                tab.update(cx, |v, _| v.set_reselect(name));
            }
            self.navigate(Location::Path(parent), window, cx);
        }
    }

    /// The "Filter by" strip: typing filters this folder by name; closing clears the filter.
    fn toggle_filter_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filter_bar = !self.filter_bar;
        if self.filter_bar {
            self.filter_input.update(cx, |s, cx| s.focus(window, cx));
        } else {
            self.filter_input.update(cx, |s, cx| s.set_value("", window, cx));
            self.with_tab(cx, |v, cx| v.set_query(String::new(), cx));
            self.focus_active(window, cx);
        }
        cx.notify();
    }

    fn render_filter_bar(&mut self, p: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.filter_bar {
            return None;
        }
        // follow the folder: entering another folder clears its filter
        let q = self.active_tab().read(cx).filter.query.clone();
        if self.filter_input.read(cx).value().as_ref() != q.as_str() {
            self.filter_input.update(cx, |s, cx| s.set_value(q, window, cx));
        }
        Some(
            h_flex()
                .px_4()
                .py_2()
                .gap_3()
                .items_center()
                .border_b_1()
                .border_color(p.divider)
                .child(Icon::new(L::Folder).size(px(16.)).text_color(crate::theme::kind_color(crate::icons::Category::Folder, true)))
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(t!("Filter by")))
                .child(
                    div()
                        .w(px(200.))
                        .h(px(30.))
                        .px_2()
                        .flex()
                        .items_center()
                        .rounded(theme::RADIUS_SM)
                        .bg(p.hover)
                        .border_1()
                        .border_color(p.border)
                        .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                            if ev.keystroke.key == "escape" {
                                this.toggle_filter_bar(window, cx);
                                cx.stop_propagation();
                            }
                        }))
                        .child(Input::new(&self.filter_input).appearance(false).cleanable(true)),
                )
                .into_any_element(),
        )
    }

    fn navigate(&mut self, loc: Location, window: &mut Window, cx: &mut Context<Self>) {
        let settings = loc == Location::Settings;
        self.active_tab().clone().update(cx, |v, cx| v.navigate(loc, cx));
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        if settings {
            // typing right after opening Settings goes to its search box
            crate::settings_view::opened(cx);
        }
        self.focus_active(window, cx);
    }

    /// Settings opens as a tab of its own (the side panel's gear, Ctrl+,, the tray): the file
    /// tabs — split ones included — stay as they are. A Settings tab already open comes to the
    /// front instead of stacking another one behind it.
    fn open_settings_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.tabs.iter().position(|t| matches!(t.left.read(cx).location(), Location::Settings)) {
            self.activate(ix, window, cx);
        } else {
            self.open_tab_beside(Location::Settings, None, true, false, window, cx);
        }
        // typing right after opening Settings goes to its search box (as `navigate` does)
        crate::settings_view::opened(cx);
    }

    fn toggle_shelf(&mut self, cx: &mut Context<Self>) {
        self.shelf_open = !self.shelf_open;
        if self.shelf_open {
            self.shelf.update(cx, |s, cx| s.prune(cx));
        }
        cx.notify();
    }

    fn on_shelf_event(&mut self, ev: &crate::shelf_view::ShelfEvent, window: &mut Window, cx: &mut Context<Self>) {
        use crate::shelf_view::ShelfEvent;
        match ev {
            ShelfEvent::Transfer(kind, items) => {
                let dest = match self.active_tab().read(cx).location() {
                    Location::Path(p)
                        if rf_linux::network::server_root(p).is_none() =>
                    {
                        Some(p.clone())
                    }
                    _ => None,
                };
                if let Some(dest) = dest {
                    crate::status_center::transfer(cx, *kind, items.clone(), dest);
                    if *kind == rf_linux::fileops::Transfer::Move {
                        // moved items leave their old place; the shelf is done with them
                        self.shelf.update(cx, |s, cx| s.clear(cx));
                    }
                }
            }
            ShelfEvent::Reveal(p) => {
                if let Some(parent) = p.parent() {
                    self.navigate(Location::Path(parent.to_path_buf()), window, cx);
                }
            }
            ShelfEvent::Close => {
                self.shelf_open = false;
                cx.notify();
            }
        }
    }

    /// The corner button's menu, like Files' "Tab actions": new window, compact overlay,
    /// split / arrange / close panes — plus the sidebar toggle that used to live there.
    fn tab_actions_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::fluent_menu::{Item, Menu, MenuIcon};
        let me = cx.entity().downgrade();
        let with = |f: fn(&mut Workspace, &mut Window, &mut Context<Workspace>)| {
            let me = me.clone();
            move |w: &mut Window, cx: &mut App| {
                let _ = me.update(cx, |ws, cx| f(ws, w, cx));
            }
        };
        let split = self.tabs[self.active].right.is_some();
        let vertical = cx.global::<crate::settings::Settings>().dual_pane_vertical;
        let mut items = vec![
            Item::action(t!("New window"), MenuIcon::Lucide(L::AppWindow), |w, cx| w.dispatch_action(Box::new(NewWindow), cx)).hint("Ctrl+N"),
            if self.compact.is_some() {
                Item::action(t!("Exit compact overlay"), MenuIcon::Lucide(L::Maximize2), with(|ws, w, cx| ws.toggle_compact(w, cx)))
            } else {
                Item::action(t!("Enter compact overlay"), MenuIcon::Lucide(L::PictureInPicture2), with(|ws, w, cx| ws.toggle_compact(w, cx)))
            },
        ];
        if split {
            items.push(Item::sub(
                t!("Arrange panes"),
                MenuIcon::Lucide(L::LayoutPanelLeft),
                vec![
                    Item::action(t!("Side by side"), MenuIcon::Lucide(L::Columns2), with(|ws, w, cx| ws.arrange_panes(true, w, cx))).checked(vertical),
                    Item::action(t!("Stacked"), MenuIcon::Lucide(L::Rows2), with(|ws, w, cx| ws.arrange_panes(false, w, cx))).checked(!vertical),
                ],
            ));
            items.push(Item::action(t!("Close active pane"), MenuIcon::Lucide(L::X), with(|ws, w, cx| ws.close_active_pane(w, cx))));
        } else {
            items.push(Item::sub(
                t!("Split pane"),
                MenuIcon::Lucide(L::LayoutPanelLeft),
                vec![
                    Item::action(t!("Side by side"), MenuIcon::Lucide(L::Columns2), with(|ws, w, cx| ws.split_pane(true, w, cx))).hint("Ctrl+Shift+D"),
                    Item::action(t!("Stacked"), MenuIcon::Lucide(L::Rows2), with(|ws, w, cx| ws.split_pane(false, w, cx))),
                ],
            ));
        }
        items.push(Item::Separator);
        items.push(
            Item::action(t!("Sidebar"), MenuIcon::Lucide(L::PanelLeft), |w, cx| w.dispatch_action(Box::new(ToggleSidebar), cx))
                .checked(self.sidebar_open)
                .hint("Ctrl+B"),
        );
        let pos = point(px(6.), theme::TITLEBAR_H);
        crate::fluent_menu::show(Menu { quick: Vec::new(), items }, pos, window, cx);
    }

    fn split_pane(&mut self, side_by_side: bool, window: &mut Window, cx: &mut Context<Self>) {
        crate::settings::update(cx, |s| s.dual_pane_vertical = side_by_side);
        if self.tabs[self.active].right.is_none() {
            self.toggle_dual_pane(window, cx);
        }
    }

    fn arrange_panes(&mut self, side_by_side: bool, _: &mut Window, cx: &mut Context<Self>) {
        crate::settings::update(cx, |s| s.dual_pane_vertical = side_by_side);
        cx.notify();
    }

    /// Swaps the two panes of a split tab (left/right or top/bottom); focus stays on the same
    /// folder, so it moves with it.
    fn swap_panes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = &mut self.tabs[self.active];
        let Some(right) = t.right.take() else { return };
        let left = std::mem::replace(&mut t.left, right);
        t.right = Some(left);
        t.right_active = !t.right_active;
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Closes the focused pane of a split tab; the other one stays.
    fn close_active_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ix = self.active;
        {
            let t = &mut self.tabs[ix];
            let Some(right) = t.right.take() else { return };
            if !t.right_active {
                t.left = right;
            }
            t.right_active = false;
            t.left.update(cx, |v, _| v.leave_split());
        }
        self.wire_siblings(ix, cx);
        self.focus_active(window, cx);
        cx.notify();
    }

    fn hwnd(window: &Window) -> Option<isize> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
            _ => None,
        }
    }

    /// Files' "compact overlay": a small always-on-top window with just the file list (sidebar
    /// and preview hidden); leaving restores the previous size, position and z-order.
    fn toggle_compact(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hwnd) = Self::hwnd(window) else { return };
        if let Some(r) = self.compact.take() {
            rf_linux::window::set_min_size(hwnd, None);
            rf_linux::window::place(hwnd, r.rect);
            if r.maximized {
                rf_linux::window::maximize(hwnd);
            }
            if !r.topmost {
                let _ = rf_linux::window::set_topmost(hwnd, false);
            }
        } else {
            let Some((rect, maximized)) = rf_linux::window::rect(hwnd) else { return };
            // restore to the normal (not maximized) rectangle later
            let normal = if maximized { None } else { Some(rect) };
            let topmost = rf_linux::window::is_topmost(hwnd);
            let scale = window.scale_factor();
            let (w, h) = ((COMPACT_W * scale) as i32, (COMPACT_H * scale) as i32);
            rf_linux::window::set_min_size(hwnd, Some((COMPACT_MIN.0, COMPACT_MIN.1)));
            // keep the top-right corner where it was: the overlay hugs the side it came from
            let (right, top) = (rect[2], rect[1].max(0));
            let restore = normal.unwrap_or_else(|| {
                let b = window.bounds();
                let o = |v: Pixels| (f32::from(v) * scale) as i32;
                [o(b.origin.x), o(b.origin.y), o(b.origin.x + b.size.width), o(b.origin.y + b.size.height)]
            });
            rf_linux::window::place(hwnd, [right - w, top, right, top + h]);
            let _ = rf_linux::window::set_topmost(hwnd, true);
            self.compact = Some(CompactRestore { rect: restore, maximized, topmost });
        }
        cx.notify();
    }

    fn toggle_always_on_top(&mut self, window: &mut Window) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(h) = window.window_handle() {
            if let RawWindowHandle::Win32(w) = h.as_raw() {
                let hwnd = w.hwnd.get();
                let on = !rf_linux::window::is_topmost(hwnd);
                if let Err(e) = rf_linux::window::set_topmost(hwnd, on) {
                    log::warn!("always on top: {e}");
                }
            }
        }
    }

    fn with_tab(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut FolderView, &mut Context<FolderView>)) {
        self.active_tab().clone().update(cx, f);
    }

    fn clear_suggestions(&mut self) {
        self.addr_suggest.clear();
        self.addr_sel = None;
        self._addr_task = None;
    }

    /// Folder completions for the address text, computed off the UI thread (network paths can
    /// be slow); stale answers are dropped with the task.
    fn update_suggestions(&mut self, text: String, cx: &mut Context<Self>) {
        // "@pro": the matching folder aliases
        if text.trim_start().starts_with(crate::aliases::PREFIX) && !text.contains(['\\', '/']) {
            self._addr_task = None;
            self.addr_suggest = crate::aliases::matches(&text).into_iter().map(|(_, p)| p).collect();
            self.addr_sel = None;
            self.addr_scroll.scroll_to_item(0);
            cx.notify();
            return;
        }
        let expanded = expand_env(text.trim());
        if !rf_linux::complete::completable(&expanded) {
            self.clear_suggestions();
            cx.notify();
            return;
        }
        // a typed dot asks for the dot names: with the address-bar option on they join the list
        // even while "Show hidden items" is off; a plain prefix never mixes them in
        let s = cx.global::<crate::settings::Settings>();
        let typed_dot = expanded.rsplit(['/', '\\']).next().is_some_and(|t| t.starts_with('.'));
        let hidden = s.show_hidden || (s.addr_show_dot_files && typed_dot);
        let work = cx.background_spawn(async move {
            // no cap on the list: every matching folder, however many; the dropdown scrolls
            rf_linux::complete::complete_dirs(&expanded, usize::MAX / 4, hidden)
        });
        self._addr_task = Some(cx.spawn(async move |this, cx| {
            let list = work.await;
            let _ = this.update(cx, |ws, cx| {
                if ws.editing_address {
                    ws.addr_suggest = list;
                    ws.addr_sel = None;
                    ws.addr_scroll.scroll_to_item(0);
                    cx.notify();
                }
            });
        }));
    }

    /// Tab (arrives as the input's unhandled `IndentInline`): takes the highlighted (or first)
    /// completion into the text and lists its children. With no completions listed, Tab
    /// moves on to the file list, as in Explorer.
    fn accept_suggestion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing_address && self.addr_suggest.is_empty() {
            self.focus_active(window, cx);
            return;
        }
        if !self.editing_address || self.addr_suggest.is_empty() {
            cx.propagate();
            return;
        }
        let pick = self.addr_sel.unwrap_or(0);
        if let Some(p) = self.addr_suggest.get(pick).cloned() {
            let sep = std::path::MAIN_SEPARATOR;
            let text = format!("{}{sep}", p.to_string_lossy().trim_end_matches(sep));
            self.address.update(cx, |s, cx| s.set_value(text.clone(), window, cx));
            self.update_suggestions(text, cx);
        }
    }

    /// Up/Down move the highlight; Escape closes the list; a "/" that would land inside a run
    /// of slashes never reaches the box at all.
    fn address_key(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        // the address bar allows runs of slashes in two places only — a leading "//" (UNC) and
        // a leading "scheme://" — and a typed run would only be corrected away afterwards;
        // dropping the key here keeps the caret and the undo history out of it. A ">command"
        // or a "shell:" link is exempt, slashes and all.
        if self.editing_address && ev.keystroke.key == "/" && !ev.keystroke.modifiers.modified() {
            let value = self.address.read(cx).value().to_string();
            let exempt = value.trim_start().starts_with('>')
                || value.trim_start().to_lowercase().starts_with("shell:");
            if !exempt {
                let range = self.address.read(cx).selected_range();
                let mut typed = String::with_capacity(value.len() + 1);
                typed.push_str(&value[..range.start.min(value.len())]);
                typed.push('/');
                typed.push_str(&value[range.end.min(value.len())..]);
                if tidy_slashes(&typed) != typed {
                    cx.stop_propagation();
                }
            }
            return;
        }
        if !self.editing_address || self.addr_suggest.is_empty() {
            return;
        }
        let n = self.addr_suggest.len();
        match ev.keystroke.key.as_str() {
            "down" => {
                let ix = self.addr_sel.map_or(0, |i| (i + 1) % n);
                self.addr_sel = Some(ix);
                // keep the highlight in sight once the list outgrows the dropdown
                self.addr_scroll.scroll_to_item(ix);
                cx.stop_propagation();
                cx.notify();
            }
            "up" => {
                let ix = self.addr_sel.map_or(n - 1, |i| (i + n - 1) % n);
                self.addr_sel = Some(ix);
                self.addr_scroll.scroll_to_item(ix);
                cx.stop_propagation();
                cx.notify();
            }
            "escape" => {
                self.clear_suggestions();
                cx.notify();
            }
            _ => {}
        }
    }

    fn render_suggestions(&self, p: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.editing_address || self.addr_suggest.is_empty() {
            return None;
        }
        let alias_mode = self.address.read(cx).value().trim_start().starts_with(crate::aliases::PREFIX);
        let mut rows: Vec<Stateful<Div>> = Vec::new();
        for (i, path) in self.addr_suggest.iter().enumerate() {
            let sel = self.addr_sel == Some(i);
            let target = path.clone();
            rows.push(
                h_flex()
                    .id(("addr-sug", i))
                    .mx_1()
                    .px_2()
                    .h(px(28.))
                    .gap_2()
                    .items_center()
                    .rounded(theme::RADIUS_SM)
                    .text_sm()
                    .when(sel, |d| d.bg(p.selection))
                    .hover(|s| s.bg(p.hover))
                    .cursor_pointer()
                    .child(Icon::new(L::Folder).size(px(14.)).text_color(p.accent))
                    .children(alias_mode.then(|| crate::aliases::name_of(path)).flatten().map(|n| {
                        div().flex_shrink_0().font_weight(FontWeight::SEMIBOLD).child(format!("@{n}"))
                    }))
                    .child(div().overflow_hidden().text_overflow(crate::theme::ellipsis()).whitespace_nowrap().when(alias_mode, |d| d.text_color(p.text_secondary)).child(path.to_string_lossy().into_owned()))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.clear_suggestions();
                            this.editing_address = false;
                            this.navigate(Location::Path(target.clone()), window, cx);
                            this.focus_active(window, cx);
                            cx.notify();
                        }),
                    ),
            );
        }
        // the dropdown grows to half the window and no further; a list that outgrows it scrolls,
        // and the scrollbar stays in sight for as long as there is something left to see
        let max_px = (f32::from(window.viewport_size().height) * 0.5).min(344.0);
        let mut card = v_flex()
            .absolute()
            .top(px(38.))
            .left_0()
            .right_0()
            // hover and clicks stay on the list: the rows behind it must not light up, get
            // tooltips or be selected while the suggestions are up
            .occlude()
            .rounded(theme::RADIUS)
            .bg(p.card_bg)
            .border_1()
            .border_color(p.border)
            .shadow_lg()
            .child(
                v_flex()
                    .id("addr-sug-scroll")
                    .py_1()
                    .max_h(px(max_px))
                    .overflow_y_scroll()
                    .track_scroll(&self.addr_scroll)
                    .children(rows),
            );
        if self.addr_suggest.len() as f32 * 28.0 + 8.0 > max_px {
            card = card.child(
                Scrollbar::vertical(&self.addr_scroll)
                    .id("addr-sug-scrollbar")
                    .mode(cx.global::<crate::settings::Settings>().scrollbar_mode()),
            );
        }
        Some(deferred(card).with_priority(2).into_any_element())
    }

    /// F4: shows the active tab's terminal pane (starting a shell the first time) or hides it.
    fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Settings has no folder to run a shell in, and the pane would overlap it
        if matches!(self.active_tab().read(cx).location(), Location::Settings) {
            return;
        }
        if self.tabs[self.active].term_open {
            self.tabs[self.active].term_open = false;
            self.focus_active(window, cx);
            cx.notify();
        } else {
            self.show_terminal(None, window, cx);
        }
    }

    /// Shows the active tab's terminal pane in its folder and focuses it; runs `command` there
    /// when given ("Run command here", `>command` in the address bar).
    fn show_terminal(&mut self, command: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        // Settings has no folder to run a shell in, and the pane would overlap it
        if matches!(self.active_tab().read(cx).location(), Location::Settings) {
            return;
        }
        let ix = self.active;
        if self.tabs[ix].terminal.is_none() {
            let here = self.active_tab().read(cx).location().path().filter(|p| p.is_dir()).map(Path::to_path_buf);
            let Some(dir) = here.or_else(dirs::home_dir) else { return };
            // the pane's size before it's drawn: the window less the sidebar, the preview and
            // the margins, and the pane's height less its header
            let cell = crate::terminal_pane::cell_size(window);
            let side = if !self.sidebar_open { 0. } else if self.sidebar_rail { RAIL_W } else { self.sidebar_w };
            // with the Terminal layout the pane spans under the preview sidebar
            let full = cx.global::<crate::settings::Settings>().terminal_layout == crate::settings::TerminalLayout::Terminal;
            let preview = if self.preview_open && !full { self.preview_w } else { 0. };
            let width = f32::from(window.viewport_size().width) - side - preview - 48.;
            let cols = (width / f32::from(cell.width)).floor().max(20.) as usize;
            let rows = ((self.term_h - 40.) / f32::from(cell.height)).floor().max(2.) as usize;
            let started = match crate::terminal_pane::TerminalPane::start(&dir, cols, rows) {
                Ok(s) => s,
                Err(e) => {
                    log::warn!("terminal pane: {e:#}");
                    crate::ops::alert_box(t!("Couldn't open a terminal").to_string(), format!("{e:#}"), window.window_handle(), cx);
                    return;
                }
            };
            let pane = cx.new(|cx| crate::terminal_pane::TerminalPane::new(started, cx));
            cx.subscribe_in(&pane, window, |this, pane, ev, window, cx| {
                use crate::terminal_pane::TerminalEvent;
                let Some(tab) = this.tabs.iter_mut().find(|t| t.terminal.as_ref() == Some(pane)) else { return };
                match ev {
                    // a cd typed in the shell: the file list goes there too
                    TerminalEvent::CwdChanged(dir) => {
                        let view = tab.view().clone();
                        if view.read(cx).location().path() != Some(dir.as_path()) {
                            let dir = dir.clone();
                            view.update(cx, |v, cx| v.navigate(Location::Path(dir), cx));
                        }
                    }
                    // `exit`: the pane goes away
                    TerminalEvent::Exited => {
                        tab.terminal = None;
                        tab.term_open = false;
                        this.focus_active(window, cx);
                        cx.notify();
                    }
                }
            })
            .detach();
            self.tabs[ix].terminal = Some(pane);
        }
        self.tabs[ix].term_open = true;
        if let Some(pane) = self.tabs[ix].terminal.clone() {
            // in this folder before the command runs (when the shell is free)
            if let Some(dir) = self.active_tab().read(cx).location().path().map(Path::to_path_buf) {
                pane.update(cx, |t, _| t.follow(&dir));
            }
            if let Some(cmd) = command {
                pane.update(cx, |t, _| t.run(&cmd));
            }
            let focus = pane.focus_handle(cx);
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    /// Live terminal resize (drag its top edge); kept in settings like the pane widths.
    /// The divider between split panes moved: the first pane gets `share` of the room. Kept in
    /// settings like the pane widths.
    fn set_split(&mut self, share: f32, cx: &mut Context<Self>) {
        let share = share.clamp(SPLIT_MIN, 1. - SPLIT_MIN);
        if (self.split - share).abs() < 0.002 {
            return;
        }
        self.split = share;
        cx.update_global::<crate::settings::Settings, _>(|s, _| s.dual_pane_split = share);
        self._width_save = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
            let _ = cx.update(|cx| {
                let snapshot = cx.global::<crate::settings::Settings>().clone();
                std::thread::spawn(move || snapshot.save());
            });
        }));
        cx.notify();
    }

    fn set_terminal_height(&mut self, h: f32, max: f32, cx: &mut Context<Self>) {
        let h = h.clamp(TERM_MIN, max.max(TERM_MIN));
        if (self.term_h - h).abs() < 0.5 {
            return;
        }
        self.term_h = h;
        cx.update_global::<crate::settings::Settings, _>(|s, _| s.terminal_height = h);
        self._width_save = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
            let _ = cx.update(|cx| {
                let snapshot = cx.global::<crate::settings::Settings>().clone();
                std::thread::spawn(move || snapshot.save());
            });
        }));
        cx.notify();
    }

    fn begin_address_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = address_text(self.active_tab().read(cx).location());
        self.editing_address = true;
        self.address.update(cx, |s, cx| {
            s.set_value(text, window, cx);
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        cx.notify();
    }

    // ---------- rendering ----------

    /// A menu, flyout or the Status Center is open: buttons under it show no tooltips (one
    /// would be painted over the popup).
    fn popups_open(&self, cx: &App) -> bool {
        crate::fluent_menu::is_open(cx) || crate::flyout::is_open(cx) || self.ops.read(cx).open
    }

    fn render_titlebar(&mut self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let popups_open = self.popups_open(cx);
        // The tabs at the top are not built while they stand in the column at the left: that column is drawn beside the
        // toolbar and the file list.
        let vtab_w = self.vertical_tabs_shown(cx).then(|| {
            let s = cx.global::<crate::settings::Settings>();
            vertical_tabs_width(s.vertical_tabs_width, s.vertical_tabs_collapsed)
        });
        let (tabs, new_tab) = match vtab_w {
            Some(_) => (None, None),
            None => {
                let (tabs, plus) = self.render_top_tab_strip(p, cx);
                (Some(tabs), Some(plus))
            }
        };
        let vtab_w = vtab_w.unwrap_or(0.);
        TitleBar::new()
            .h(theme::TITLEBAR_H)
            .bg(p.titlebar_bg)
            .border_color(gpui_kit::transparent_black())
            .child(
                h_flex()
                    .h_full()
                    // explicit width: the component's title bar never shrinks its content, so
                    // many tabs would push the window buttons off-screen (min/max/close ~140 px)
                    .w(px((self.viewport_w - vtab_w - 150.).max(200.)))
                    .min_w_0()
                    .overflow_hidden()
                    .items_end()
                    .child(
                        // sidebar toggle in the corner (Files has the pane button here, no app name)
                        // same size and baseline as the "+" button; centered over the Back
                        // button below (title bar pads 12 px, the nav row 8 px)
                        h_flex().flex_shrink_0().w(px(TITLEBAR_LEAD)).h_full().items_end().child(
                            div()
                                .id("tab-actions")
                                .ml(px(-2.))
                                .mb(px(2.))
                                .size(px(28.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(theme::RADIUS_SM)
                                .text_color(p.text_secondary)
                                .hover(|s| s.bg(p.hover))
                                .when(!popups_open, |d| d.tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new(t!("Tab actions")).build(w, cx)))
                                .child(Icon::new(if self.compact.is_some() { L::PictureInPicture2 } else { L::PanelLeft }).size(px(16.)))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(|this, _, window, cx| this.tab_actions_menu(window, cx))),
                        ),
                    )
                    .children(tabs)
                    .children(new_tab),
            )
    }

    /// Settings → "tab_focus_cycle": Tab (`forward`) or Shift+Tab from where the keyboard is to the next part of the round: the tab
    /// bar, the sidebar, the left pane, the right pane of a split tab ([`next_ring`]). The part it comes to shows where it is: the
    /// tab bar and the sidebar a ring on a row, the lists their cursor.
    fn cycle_ring(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let dual = self.tabs[self.active].right.is_some();
        let here = if self.tabbar_focus.is_focused(window) {
            Ring::Tabs
        } else if self.sidebar_focus.is_focused(window) {
            Ring::Places
        } else if dual && self.tabs[self.active].right_active {
            Ring::Right
        } else {
            Ring::Left
        };
        // (the sidebar is a stop while it is shown with rows in it)
        let places = self.sidebar_open && self.compact.is_none() && !self.sidebar_kb_rows.borrow().is_empty();
        match next_ring(here, forward, places, dual) {
            Ring::Tabs => {
                self.tabbar_cursor = self.active;
                window.focus(&self.tabbar_focus, cx);
            }
            Ring::Places => {
                // (on the open place's row when it has one, as Explorer's navigation pane starts on the open folder)
                let cur = self.active_tab().read(cx).location().clone();
                self.sidebar_kb = self.sidebar_kb_rows.borrow().iter().position(|l| *l == cur).unwrap_or(0);
                window.focus(&self.sidebar_focus, cx);
            }
            to => {
                self.set_active_pane(to == Ring::Right, cx);
                self.focus_active(window, cx);
            }
        }
        cx.notify();
    }

    /// A key while the tab bar has the keyboard (Settings → "tab_focus_cycle"): Left and Right (Up and Down in the column at the
    /// left; Home, End) move its ring over the tabs, Enter or Space brings the ringed tab forward and the keyboard stays here, Tab
    /// and Shift+Tab go on round, Esc goes back to the list.
    fn tabbar_key(&mut self, keystroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let m = &keystroke.modifiers;
        if m.control || m.alt || m.platform || self.tabs.is_empty() {
            return;
        }
        let key = match (keystroke.key.as_str(), self.tabs_vertical) {
            ("up", true) => "left",
            ("down", true) => "right",
            (k, _) => k,
        };
        match key {
            "tab" => self.cycle_ring(!m.shift, window, cx),
            "enter" | "space" if !m.shift => {
                let ix = self.tabbar_cursor.min(self.tabs.len() - 1);
                self.activate(ix, window, cx);
                window.focus(&self.tabbar_focus, cx);
                cx.notify();
            }
            "escape" => {
                self.focus_active(window, cx);
                cx.notify();
            }
            _ => match tabbar_step(self.tabbar_cursor, self.tabs.len(), key).filter(|_| !m.shift) {
                Some(to) => {
                    self.tabbar_cursor = to;
                    cx.notify();
                }
                None => return,
            },
        }
        cx.stop_propagation();
    }

    /// A key while the sidebar has the keyboard (Settings → "tab_focus_cycle"): Up and Down (Home, End) move the ring over its rows,
    /// Enter or Space opens the ringed one in the pane and the keyboard stays here, as in Explorer's navigation pane; Tab and
    /// Shift+Tab go on round, Esc goes back to the list.
    fn sidebar_key(&mut self, keystroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let m = &keystroke.modifiers;
        if m.control || m.alt || m.platform {
            return;
        }
        let n = self.sidebar_kb_rows.borrow().len();
        match keystroke.key.as_str() {
            "tab" => self.cycle_ring(!m.shift, window, cx),
            "escape" => {
                self.focus_active(window, cx);
                cx.notify();
            }
            "enter" | "space" if !m.shift => {
                let Some(target) = self.sidebar_kb_rows.borrow().get(self.sidebar_kb.min(n.saturating_sub(1))).cloned() else { return };
                if target.path().and_then(kde_connect_view::kde_device_id).is_some() {
                    // offline or SFTP-less devices don't open (their menu still has Ring/Refresh)
                    self.kde_open_location(target, false, window, cx);
                } else {
                    self.navigate(target, window, cx);
                }
                window.focus(&self.sidebar_focus, cx);
                cx.notify();
            }
            key => match sidebar_step(self.sidebar_kb, n, key).filter(|_| !m.shift) {
                Some(to) => {
                    self.sidebar_kb = to;
                    cx.notify();
                }
                None => return,
            },
        }
        cx.stop_propagation();
    }

    /// The pane in front shows a folder or search results (not Home, the Trash or Settings, whose items are no files to copy, move
    /// or make a folder in).
    fn tc_folder_shown(&self, cx: &App) -> bool {
        matches!(self.active_tab().read(cx).location(), Location::Path(_) | Location::Search { .. })
    }

    /// F5 / F6 of Total Commander's keys: the selection (or the item under the cursor) copied or moved into the other pane of a
    /// split tab; in a tab with one pane they ask for a folder, as Total Commander asks.
    fn tc_transfer(&mut self, kind: rf_linux::fileops::Transfer, window: &mut Window, cx: &mut Context<Self>) {
        if !self.tc_folder_shown(cx) {
            return;
        }
        let view = self.active_tab().clone();
        let paths = view.read(cx).selection_paths();
        if paths.is_empty() {
            return;
        }
        if self.tabs[self.active].right.is_some() {
            // Settings → `tc_confirm_ops`: the question first, with the other pane's folder in its box
            if cx.global::<crate::settings::Settings>().tc_confirm_ops {
                let target = self.other_pane(&view).and_then(|o| match o.read(cx).location() {
                    Location::Path(p) if rf_linux::network::server_root(p).is_none() => Some(p.to_string_lossy().into_owned()),
                    _ => None,
                });
                if let Some(target) = target {
                    crate::tc_confirm::show_transfer(kind, paths, target, window, cx);
                }
                return;
            }
            view.update(cx, |_, cx| cx.emit(FolderEvent::ToOtherPane(kind, paths)));
            return;
        }
        // (one pane: a plain folder only, not an archive's inside or a server's list of shares)
        let dir = match view.read(cx).location() {
            Location::Path(p) => p.clone(),
            _ => return,
        };
        if crate::archive_view::is_browsable_path(&dir) || rf_linux::network::server_root(&dir).is_some() {
            return;
        }
        if kind == rf_linux::fileops::Transfer::Copy {
            crate::status_center::copy_pick(cx, paths);
        } else {
            crate::status_center::move_pick(cx, paths);
        }
    }

    /// The tabs stand in the column at the left (`vertical_tabs`): not in the small compact window.
    fn vertical_tabs_shown(&self, cx: &App) -> bool {
        cx.global::<crate::settings::Settings>().vertical_tabs && self.compact.is_none()
    }

    /// The strip of tabs across the title bar and its "+" (not built while the tabs stand in the column at the left).
    fn render_top_tab_strip(&mut self, p: &Palette, cx: &mut Context<Self>) -> (AnyElement, AnyElement) {
        let mut tabs = h_flex()
            .id("tabs")
            // (a screen reader reads the strip as a tab list, its tabs as tabs, the active one selected)
            .role(Role::TabList)
            .aria_label(t!("Tabs"))
            // content-sized, shrinks (and scrolls) only when there is not enough room, so the
            // "+" stays right after the last tab
            .flex_shrink(1.)
            .min_w_0()
            .h_full()
            .items_end()
            .gap_1()
            .pl_1()
            .overflow_x_scroll()
            .track_scroll(&self.tab_scroll);
        if self.tab_scrolled_to != Some(self.active) {
            // only when the active tab changes, so manual scrolling is not fought every frame
            self.tab_scrolled_to = Some(self.active);
            self.tab_scroll.scroll_to_item(self.active);
        }
        // Equal-width tabs that share the strip (like Files / WinUI TabView "Equal"): wide
        // while there are few, shrinking as more open, scrolling only below the minimum.
        // (pinned tabs are narrow and take their own width off the strip first)
        let pinned_n = self.tabs.iter().filter(|t| t.pinned).count();
        let strip = (self.viewport_w - 150. - TITLEBAR_LEAD - 40. - pinned_n as f32 * (TAB_PINNED_W + 4.)).max(120.);
        let n = (self.tabs.len() - pinned_n).max(1) as f32;
        let unpinned_w = ((strip - 4.) / n - 4.).clamp(TAB_MIN_W, TAB_MAX_W);
        let roomy = unpinned_w >= 110.;
        // Settings → Appearance → "Desktop icons": the theme's pictures instead of our glyphs
        let themed_icons = cx.global::<crate::settings::Settings>().desktop_icons;
        for (i, tab) in self.tabs.iter().enumerate() {
            let v = tab.view().read(cx);
            let pinned = tab.pinned;
            // the user's own name replaces the folder's name in the tab
            let custom = tab.name.clone();
            let title: SharedString = custom.clone().map(SharedString::from).unwrap_or_else(|| v.title(cx).into());
            let icon = v.tab_icon();
            let themed = v.theme_icon_names();
            let tab_dir = v.location().path().map(Path::to_path_buf);
            let tab_w = if pinned { TAB_PINNED_W } else { unpinned_w };
            // a pinned tab shows no name, so its tooltip is the name (and the folder beside a name of its own)
            let tab_tip: Option<String> = pinned.then(|| match (&tab_dir, &custom) {
                (Some(d), Some(name)) => format!("{name} - {}", d.display()),
                (Some(d), None) => d.display().to_string(),
                _ => title.to_string(),
            });
            let active = i == self.active;
            let drag = TabDrag { ix: i, title: title.clone().into() };
            let accent = p.accent;
            let drop_bg = p.selection;
            let anim = self.tab_anim.as_ref().filter(|(v, _)| *v == tab.left).map(|(_, s)| *s);
            // the desktop's icon while it loads, and whenever the setting is off
            let mut glyph = Icon::new(icon).size(px(14.)).flex_shrink_0().text_color(if active { p.accent } else { p.text_secondary }).into_any_element();
            if themed_icons {
                if let Some(im) = self.images.update(cx, |c, cx| c.theme_icon_named(&themed, TAB_ICON_PX, cx)) {
                    glyph = img(im).size(px(16.)).flex_shrink_0().into_any_element();
                }
            }
            let el = h_flex()
                    .id(("tab", i))
                    .role(Role::Tab)
                    .aria_label(title.clone())
                    .aria_selected(active)
                    .group("tab")
                    .flex_shrink_0()
                    .h(px(32.))
                    .w(px(tab_w))
                    .pl_3()
                    .pr_1()
                    .gap_2()
                    .items_center()
                    .when(pinned, |d| d.px(px(0.)).justify_center())
                    .when_some(tab_tip, |d, tip| d.tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)))
                    .rounded_t(theme::RADIUS)
                    .text_sm()
                    .when(active, |d| d.bg(p.tab_active))
                    .when(!active, |d| d.text_color(p.text_secondary).hover(|s| s.bg(p.hover)))
                    // the ring of Tab's round on the tab bar: laid over the tab, not a border of it, so nothing in it moves
                    .when(self.tabbar_ring == Some(i), |d| d.relative().child(div().absolute().inset_0().rounded(theme::RADIUS_SM).border_2().border_color(p.accent)))
                    .child(glyph)
                    .when(!pinned, |d| d.child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_overflow(crate::theme::ellipsis()).child(title.clone())))
                    .when(!pinned, |d| d.child(
                        div()
                            .id(("tab-close", i))
                            .size(px(22.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(theme::RADIUS_SM)
                            // like Files: every tab shows its close button while there is room
                            .when(!roomy && !active, |d| d.invisible())
                            .group_hover("tab", |s| s.visible())
                            .hover(|s| s.bg(p.pressed))
                            .child(Icon::new(L::X).size(px(12.)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_tab(i, window, cx);
                            })),
                    ))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            // Keep the title bar from turning a tab drag into a window move.
                            cx.stop_propagation();
                            this.activate(i, window, cx)
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| this.close_tab(i, window, cx)),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| this.tab_menu(i, window, cx)),
                    )
                    // files dragged over a tab and held there switch to it (Explorer / Files)
                    .on_drag_move::<ExternalPaths>(cx.listener(move |this, ev: &DragMoveEvent<ExternalPaths>, window, cx| {
                        let over = ev.bounds.contains(&ev.event.position);
                        this.drag_over_tab(i, over, window, cx);
                    }))
                    .on_drag(drag, |d: &TabDrag, _, _, cx| cx.new(|_| d.clone()))
                    .drag_over::<TabDrag>(move |s, _, _, _| s.border_l_2().border_color(accent))
                    .on_drop(cx.listener(move |this, d: &TabDrag, window, cx| this.move_tab(d.ix, i, window, cx)))
                    .when_some(tab_dir, |d, dir| {
                        let (a, b) = (dir.clone(), dir.clone());
                        d.drag_over::<ExternalPaths>(move |s, _, window, cx| {
                            crate::file_drag::hover(Some(a.clone()));
                            crate::file_drag::refresh(window, cx);
                            s.bg(drop_bg)
                        })
                            .on_drop(move |paths: &ExternalPaths, window, cx| drop_files(paths, b.clone(), window, cx))
                    });
            tabs = match anim {
                // grows from the "+" box (28 px) to its width and height, contents fading in
                Some(serial) => tabs.child(el.overflow_hidden().with_animation(
                    ("tab-open", serial),
                    Animation::new(std::time::Duration::from_millis(TAB_ANIM_MS)).with_easing(ease_out_quint()),
                    move |el, d| el.w(px(28. + (tab_w - 28.) * d)).h(px(28. + 4. * d)).opacity(0.25 + 0.75 * d),
                )),
                None => tabs.child(el),
            };
        }
        // outside the scrolling strip: always reachable
        let new_tab = div()
                .id("new-tab")
                .role(Role::Button)
                .aria_label(t!("New tab"))
                .flex_shrink_0()
                .ml_1()
                .tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new(t!("New tab  (Ctrl+T)")).build(w, cx))
                .size(px(28.))
                .mb(px(2.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme::RADIUS_SM)
                .hover(|s| s.bg(p.hover))
                .child(Icon::new(L::Plus).size(px(14.)))
                // the title bar arms a window move on mouse down: the slightest jitter then
                // swallows the mouse up and the click never happens
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, window, cx| this.open_tab_beside(Location::Home, None, true, false, window, cx)));
        // after the new tab has grown, the next "+" slides out from behind it
        let new_tab: AnyElement = match self.tab_anim.as_ref().map(|(_, s)| *s) {
            Some(serial) => {
                let total = (TAB_ANIM_MS + PLUS_ANIM_MS) as f32;
                let start = TAB_ANIM_MS as f32 / total;
                new_tab
                    .relative()
                    .with_animation(("plus-in", serial), Animation::new(std::time::Duration::from_millis(TAB_ANIM_MS + PLUS_ANIM_MS)), move |el, d| {
                        let t = ((d - start) / (1. - start)).clamp(0., 1.);
                        let e = ease_out_quint()(t);
                        el.left(px(-26. * (1. - e))).opacity(e)
                    })
                    .into_any_element()
            }
            None => new_tab.into_any_element(),
        };
        (tabs.into_any_element(), new_tab)
    }

    /// The tabs in a column down the left of the window, as browsers' vertical tabs: a header with the collapse button, the
    /// "+" that opens a tab, then the tabs, each a row of the column's width. Its edge is dragged to widen it; collapsed, it is
    /// a narrow strip of icons.
    fn render_vertical_tabs(&mut self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let popups_open = self.popups_open(cx);
        let (setting_w, collapsed) = {
            let s = cx.global::<crate::settings::Settings>();
            (s.vertical_tabs_width, s.vertical_tabs_collapsed)
        };
        let width = vertical_tabs_width(setting_w, collapsed);
        if self.tab_scrolled_to != Some(self.active) {
            // only when the active tab changes, so manual scrolling is not fought every frame
            self.tab_scrolled_to = Some(self.active);
            self.tab_scroll.scroll_to_item(self.active);
        }
        // pinned tabs stand first, and a line keeps them apart from the others
        let pinned_n = self.tabs.iter().filter(|t| t.pinned).count();
        let mut list = v_flex()
            .id("vtab-list")
            .role(Role::TabList)
            .aria_label(t!("Tabs"))
            .flex_1()
            .min_h_0()
            .px_1()
            .pb_1()
            .gap_1()
            .overflow_y_scroll()
            .track_scroll(&self.tab_scroll);
        for i in 0..self.tabs.len() {
            if i == pinned_n && pinned_n > 0 && pinned_n < self.tabs.len() {
                list = list.child(div().flex_shrink_0().h(px(1.)).mx_1().my_1().bg(p.divider));
            }
            list = list.child(self.vertical_tab(i, width - 8., collapsed, popups_open, p, cx));
        }
        let collapse_tip = if collapsed { t!("Open the tabs column") } else { t!("Collapse the tabs column") };
        let collapse = div()
            .id("vtab-collapse")
            .flex_shrink_0()
            .size(px(22.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::RADIUS_SM)
            .text_color(p.text_secondary)
            .hover(|s| s.bg(p.hover))
            .when(!popups_open, |d| d.tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(collapse_tip).build(w, cx)))
            .child(Icon::new(if collapsed { L::PanelLeftOpen } else { L::PanelLeftClose }).size(px(14.)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |_, _, _, cx| {
                crate::settings::update(cx, |s| s.vertical_tabs_collapsed = !collapsed);
            }));
        let header = h_flex()
            .flex_shrink_0()
            .h(theme::TITLEBAR_H)
            .px_1()
            .gap_1()
            .items_center()
            .when(collapsed, |d| d.justify_center())
            .when(!collapsed, |d| d.justify_end())
            .child(collapse);
        let new_tab = h_flex()
            .id("vtab-new")
            .flex_shrink_0()
            .h(px(VTAB_ROW_H))
            .w(px(width - 8.))
            .mx_1()
            .mb_1()
            .items_center()
            .rounded(theme::RADIUS_SM)
            .text_sm()
            .text_color(p.text_secondary)
            .hover(|s| s.bg(p.hover))
            .when(!popups_open, |d| d.tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new(t!("New tab  (Ctrl+T)")).build(w, cx)))
            .when(collapsed, |d| d.justify_center())
            .when(!collapsed, |d| d.px_2().gap_2())
            .child(Icon::new(L::Plus).size(px(14.)))
            .when(!collapsed, |d| d.child(t!("New tab")))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, window, cx| this.open_tab_beside(Location::Home, None, true, false, window, cx)));
        v_flex()
            .id("vtab-rail")
            .relative()
            .flex_shrink_0()
            .w(px(width))
            .h_full()
            .bg(p.titlebar_bg)
            .border_r_1()
            .border_color(p.divider)
            .child(header)
            .child(new_tab)
            .child(list)
            .child(resize_handle("vtab-resize", ResizeVtabs, false))
            .into_any_element()
    }

    /// One row of the column of tabs: the tab the strip at the top draws (its name, buttons, menus and drops), laid out in the
    /// column's width; collapsed, only its icon stands (its name is in the tooltip).
    fn vertical_tab(&mut self, i: usize, width: f32, collapsed: bool, popups_open: bool, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let Some(tab) = self.tabs.get(i) else { return div().into_any_element() };
        let v = tab.view().read(cx);
        let pinned = tab.pinned;
        let custom = tab.name.clone();
        let title: SharedString = custom.clone().map(SharedString::from).unwrap_or_else(|| v.title(cx).into());
        let icon = v.tab_icon();
        let tab_dir = v.location().path().map(Path::to_path_buf);
        // the folder's whole path on hover (and the name, when only the icon shows)
        let tab_tip: Option<String> = match (&tab_dir, &custom) {
            (Some(d), Some(name)) => Some(format!("{name} - {}", d.display())),
            (Some(d), None) if collapsed => Some(format!("{title} - {}", d.display())),
            (Some(d), None) => Some(d.display().to_string()),
            (None, _) if collapsed => Some(title.to_string()),
            (None, _) => None,
        };
        let active = i == self.active;
        let drag = TabDrag { ix: i, title: title.clone() };
        let accent = p.accent;
        let drop_bg = p.selection;
        h_flex()
            .id(("vtab", i))
            .role(Role::Tab)
            .aria_label(title.clone())
            .aria_selected(active)
            .group("vtab")
            .flex_shrink_0()
            .h(px(VTAB_ROW_H))
            .w(px(width))
            .items_center()
            .rounded(theme::RADIUS_SM)
            .text_sm()
            .when(collapsed, |d| d.justify_center())
            .when(!collapsed, |d| d.pl_2().pr_1().gap_2())
            .when(active, |d| d.bg(p.tab_active))
            .when(!active, |d| d.text_color(p.text_secondary).hover(|s| s.bg(p.hover)))
            // the ring of Tab's round on the tab bar: laid over the tab, not a border of it, so nothing in it moves
            .when(self.tabbar_ring == Some(i), |d| d.relative().child(div().absolute().inset_0().rounded(theme::RADIUS_SM).border_2().border_color(p.accent)))
            .child(Icon::new(icon).size(px(14.)).flex_shrink_0().text_color(if active { p.accent } else { p.text_secondary }))
            .when(!collapsed, |d| d.child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(title.clone())))
            .when_some(tab_tip.filter(|_| !popups_open), |d, tip| {
                d.tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
            })
            .when(!pinned && !collapsed, |d| {
                d.child(
                    div()
                        .id(("vtab-close", i))
                        .size(px(22.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(theme::RADIUS_SM)
                        .when(!active, |d| d.invisible())
                        .group_hover("vtab", |s| s.visible())
                        .hover(|s| s.bg(p.pressed))
                        .child(Icon::new(L::X).size(px(12.)))
                        // the press stays with the x: the tab's own press would bring the tab forward first
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_tab(i, window, cx);
                        })),
                )
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.activate(i, window, cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| this.close_tab(i, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| this.tab_menu(i, window, cx)),
            )
            // files dragged over a tab and held there switch to it
            .on_drag_move::<ExternalPaths>(cx.listener(move |this, ev: &DragMoveEvent<ExternalPaths>, window, cx| {
                let over = ev.bounds.contains(&ev.event.position);
                this.drag_over_tab(i, over, window, cx);
            }))
            .on_drag(drag, |d: &TabDrag, _, _, cx| cx.new(|_| d.clone()))
            // a tab dragged onto another takes its place; in a column the line goes above the tab
            .drag_over::<TabDrag>(move |s, _, _, _| s.border_t_2().border_color(accent))
            .on_drop(cx.listener(move |this, d: &TabDrag, window, cx| this.move_tab(d.ix, i, window, cx)))
            .when_some(tab_dir, |d, dir| {
                d.drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(drop_bg))
                    .on_drop(move |paths: &ExternalPaths, window, cx| drop_files(paths, dir.clone(), window, cx))
            })
            .into_any_element()
    }

    /// Live drag of the tabs column's edge; the width is kept in settings, written once the drag settles.
    fn set_vertical_tabs_width(&mut self, w: f32, cx: &mut Context<Self>) {
        let w = w.clamp(VTAB_MIN_W, VTAB_MAX_W);
        let (width, collapsed) = {
            let s = cx.global::<crate::settings::Settings>();
            (s.vertical_tabs_width, s.vertical_tabs_collapsed)
        };
        if !collapsed && (width - w).abs() < 0.5 {
            return;
        }
        cx.update_global::<crate::settings::Settings, _>(|s, _| {
            s.vertical_tabs_collapsed = false;
            s.vertical_tabs_width = w;
        });
        self._width_save = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
            let _ = cx.update(|cx| {
                let snapshot = cx.global::<crate::settings::Settings>().clone();
                std::thread::spawn(move || snapshot.save());
            });
        }));
        cx.notify();
    }

    /// The widest the preview may be before the file list would lose its minimum room — the same
    /// budget the adaptive layout spends (`LIST_MIN` for the list, plus the sidebar and the tab
    /// column when they are shown). Dragging the preview stops here instead of growing until the
    /// layout hides it.
    fn preview_room(&self, cx: &App) -> f32 {
        let side_w = if self.sidebar_rail { RAIL_W } else { self.sidebar_w };
        let vtab_w = if self.vertical_tabs_shown(cx) {
            let s = cx.global::<crate::settings::Settings>();
            vertical_tabs_width(s.vertical_tabs_width, s.vertical_tabs_collapsed)
        } else {
            0.
        };
        let show_sidebar = self.sidebar_open && self.compact.is_none() && self.viewport_w >= side_w + vtab_w + LIST_MIN;
        self.viewport_w - LIST_MIN - vtab_w - if show_sidebar { side_w } else { 0. }
    }

    /// Live pane resize; the width is kept in settings (written with the next session save).
    fn set_pane_width(&mut self, sidebar: bool, w: f32, cx: &mut Context<Self>) {
        if sidebar {
            let rail = if self.sidebar_rail { w < RAIL_SNAP + 30. } else { w < RAIL_SNAP };
            if rail != self.sidebar_rail {
                self.sidebar_rail = rail;
                cx.update_global::<crate::settings::Settings, _>(|s, _| s.sidebar_rail = rail);

                cx.notify();
            }
            if rail {
                return;
            }
        }
        let w = if sidebar {
            w.clamp(SIDEBAR_MIN, SIDEBAR_MAX)
        } else {
            // stop at the width where the file list would lose its room, rather than growing
            // until the layout hides the preview altogether
            let max = PREVIEW_MAX.min(self.preview_room(cx)).max(PREVIEW_MIN);
            w.clamp(PREVIEW_MIN, max)
        };
        let cur = if sidebar { &mut self.sidebar_w } else { &mut self.preview_w };
        if (*cur - w).abs() < 0.5 {
            return;
        }
        *cur = w;
        cx.update_global::<crate::settings::Settings, _>(|s, _| {
            if sidebar {
                s.sidebar_width = w;
            } else {
                s.preview_width = w;
            }
        });
        // write once the drag has settled
        self._width_save = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
            let _ = cx.update(|cx| {
                let snapshot = cx.global::<crate::settings::Settings>().clone();
                std::thread::spawn(move || snapshot.save());
            });
        }));
        cx.notify();
    }

    /// The pin list as it is right now: the user's list from settings (updated synchronously),
    /// else the defaults shown by `Places`. `Places` itself refreshes asynchronously, so reading it
    /// right after a change would undo that change.
    fn current_pins(&self, cx: &App) -> Vec<PathBuf> {
        cx.global::<crate::settings::Settings>()
            .pinned
            .clone()
            .unwrap_or_else(|| self.places.read(cx).pinned.iter().map(|f| f.path.clone()).collect())
    }

    /// Reorders pinned entries (drag & drop in the sidebar); persisted as the user's pin list.
    /// By path, not index: the drawn list may still show the order from before a previous drag.
    fn move_pin(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        let mut list = self.current_pins(cx);
        let (Some(from), Some(to)) = (list.iter().position(|p| p == from), list.iter().position(|p| p == to)) else {
            return;
        };
        if from == to {
            return;
        }
        let item = list.remove(from);
        list.insert(to, item);
        crate::settings::update(cx, |s| s.pinned = Some(list));
        self.places.update(cx, |p, cx| p.refresh(cx));
    }

    /// Right-click on a sidebar folder/drive: the Explorer menu (eject, properties, format…)
    /// plus open in new tab/window and pin/unpin.
    fn sidebar_menu(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        use crate::fluent_menu::{Item, Menu, MenuIcon};
        let me = cx.entity().downgrade();
        let is_pinned = self.current_pins(cx).contains(&path);
        let with = |f: fn(&mut Workspace, PathBuf, &mut Window, &mut Context<Workspace>)| {
            let (me, path) = (me.clone(), path.clone());
            move |w: &mut Window, cx: &mut App| {
                let p = path.clone();
                let _ = me.update(cx, |ws, cx| f(ws, p, w, cx));
            }
        };
        let items = vec![
            Item::action(t!("Open"), MenuIcon::Lucide(L::SquareArrowOutUpRight), with(|ws, p, w, cx| ws.navigate(Location::Path(p), w, cx))),
            Item::action(t!("Open in new tab"), MenuIcon::Lucide(L::SquarePlus), with(|ws, p, w, cx| {
                let front = cx.global::<crate::settings::Settings>().focus_new_tab;
                ws.open_tab_beside(Location::Path(p), None, front, true, w, cx);
            })),
            Item::action(t!("Open in new window"), MenuIcon::Lucide(L::AppWindow), with(|_, p, w, cx| {
                let mut b = w.bounds();
                b.origin.x += px(36.);
                b.origin.y += px(36.);
                cx.defer(move |cx| crate::open_main_window(Some(Location::Path(p)), None, Some(WindowBounds::Windowed(b)), cx));
            })),
            Item::Separator,
            if is_pinned {
                Item::action(t!("Unpin from sidebar"), MenuIcon::Lucide(L::PinOff), with(|ws, p, _, cx| ws.set_pinned(p, false, cx)))
            } else {
                Item::action(t!("Pin to sidebar"), MenuIcon::Lucide(L::Pin), with(|ws, p, _, cx| ws.set_pinned(p, true, cx)))
            },
            Item::action(t!("Copy path"), MenuIcon::Lucide(L::ClipboardCopy), with(|_, p, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(p.display().to_string()))
            })),
            Item::action(t!("Open in terminal"), MenuIcon::Lucide(L::SquareTerminal), with(|_, p, window, cx| {
                crate::terminal::open(p, None, Some(window.window_handle()), cx)
            })),
            // our Properties window (a drive gets its own page there)
            Item::action(t!("Properties"), MenuIcon::Lucide(L::Wrench), with(|ws, p, _, cx| {
                crate::properties_view::open(vec![p], ws.images.clone(), cx);
            }))
            .hint("Alt+Enter"),
        ];
        let mut items = items;
        // the sidebar's folder groups, while they are on: Add to group, Remove from group (after Pin to sidebar)
        if path.parent().is_some() {
            items.splice(5..5, crate::sidebar_groups::menu_items(&path, cx));
        }
        if cx.global::<crate::settings::Settings>().sidebar_recent > 0 && crate::folder_history::is_listed(&path) {
            items.insert(
                5,
                Item::action(t!("Remove from recent folders"), MenuIcon::Lucide(L::ListX), with(|_, p, _, cx| {
                    crate::folder_history::forget(Some(&p));
                    cx.notify();
                })),
            );
        }
        let mp = cx.global::<crate::settings::Settings>().menu.clone();
        // a mounted drive can be unmounted, a stick or disc ejected
        if let Some(d) = self.places.read(cx).drives.iter().find(|d| d.root == path && !places::unmounted(d)) {
            use rf_linux::DriveKind;
            let system = ["/", "/home", "/boot", "/efi", "/usr", "/var"].iter().any(|s| d.root == Path::new(s));
            let removable = matches!(d.kind, DriveKind::Removable | DriveKind::Optical);
            if d.source.starts_with("/dev/") && !system {
                let at = items.len().min(4);
                let mut extra = Vec::new();
                if removable && mp.eject {
                    extra.push(Item::action(t!("Eject"), MenuIcon::Lucide(L::Eject), with(|ws, p, w, cx| ws.unmount_drive(p, true, w, cx))));
                }
                if mp.unmount {
                    extra.push(Item::action(t!("Unmount"), MenuIcon::Lucide(L::Unplug), with(|ws, p, w, cx| ws.unmount_drive(p, false, w, cx))));
                }
                if !extra.is_empty() {
                    extra.push(Item::Separator);
                    items.splice(at..at, extra);
                }
            }
        }
        // a drive (mounted or not): formatting and partitioning are left to the desktop's disk
        // tool, which shows what's on the disk and asks first
        let device = self.places.read(cx).drives.iter().find(|d| d.root == path).map(|d| d.source.clone()).filter(|s| s.starts_with("/dev/"));
        if let (Some(device), Some(tool)) = (device.filter(|_| mp.disk_tools), rf_linux::drives::disk_tool()) {
            use rf_linux::drives::DiskTool;
            let label = match tool {
                DiskTool::Disks => t!("Open in Disks"),
                DiskTool::PartitionManager => t!("Open in Partition Manager"),
                DiskTool::GParted => t!("Open in GParted"),
            };
            // just above Properties
            let at = items.len().saturating_sub(1);
            items.insert(
                at,
                Item::action(label, MenuIcon::Lucide(L::HardDrive), move |_, _| {
                    if let Err(e) = rf_linux::drives::open_disk_tool(tool, &device) {
                        log::warn!("{e:#}");
                    }
                }),
            );
        }
        // external sticks can be formatted in-app (Settings → Files and folders → Disk format)
        let disk_format = cx.global::<crate::settings::Settings>().disk_format;
        if disk_format == crate::settings::DiskFormat::UsbOnly {
            use rf_linux::DriveKind;
            if let Some(d) = self.places.read(cx).drives.iter().find(|d| d.root == path) {
                let system = ["/", "/home", "/boot", "/efi", "/usr", "/var"].iter().any(|s| d.root == Path::new(s));
                if d.kind == DriveKind::Removable && d.source.starts_with("/dev/") && !system {
                    let (device, name, total) = (d.source.clone(), d.display_name(), d.total);
                    let at = items.len().saturating_sub(1);
                    items.insert(
                        at,
                        Item::action(t!("Format…"), MenuIcon::Lucide(L::Eraser), move |window, cx| {
                            crate::format_dialog::open(PathBuf::from(device.clone()), name.clone(), total, window, cx);
                        }),
                    );
                }
            }
        }
        crate::fluent_menu::show(Menu { quick: Vec::new(), items }, window.mouse_position(), window, cx);
    }

    /// Folders dropped on the sidebar's pin area get pinned (files are ignored, as in Explorer).
    fn pin_dropped(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        self.sidebar_ext_drag = false;
        let dirs: Vec<PathBuf> = crate::file_drag::take(paths).into_iter().filter(|p| p.is_dir()).collect();
        if dirs.is_empty() {
            return;
        }
        let mut list = self.current_pins(cx);
        for d in dirs {
            if !list.contains(&d) {
                list.push(d);
            }
        }
        crate::settings::update(cx, |s| s.pinned = Some(list));
        self.places.update(cx, |p, cx| p.refresh(cx));
    }

    fn set_pinned(&mut self, path: PathBuf, pin: bool, cx: &mut Context<Self>) {
        // Linux: a folder on a network mount is pinned by its URL (the mount's local path
        // changes between sessions; opening the URL mounts it again)
        let path = rf_linux::remote::remote_url(&path).map_or(path, PathBuf::from);
        let mut list = self.current_pins(cx);
        if !pin {
            list.retain(|p| *p != path);
        } else if !list.contains(&path) {
            list.push(path);
        }
        crate::settings::update(cx, |s| s.pinned = Some(list));
        self.places.update(cx, |p, cx| p.refresh(cx));
    }

    /// Moves tab `ix` into a new window (tab dragged onto the content area).
    fn detach_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() < 2 || ix >= self.tabs.len() {
            return;
        }
        let loc = self.tabs[ix].left.read(cx).location().clone();
        // (a pinned tab comes unpinned: the pin is this window's)
        self.tabs[ix].pinned = false;
        self.close_tab(ix, window, cx);
        let mut b = window.bounds();
        b.origin.x += px(48.);
        b.origin.y += px(48.);
        cx.defer(move |cx| crate::open_main_window(Some(loc), None, Some(WindowBounds::Windowed(b)), cx));
    }

    /// Right-click on Back/Forward: the history as a menu.
    fn show_history_menu(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.active_tab().clone();
        let titles: Vec<String> = {
            let v = tab.read(cx);
            let it: Box<dyn Iterator<Item = &Location>> =
                if back { Box::new(v.history.back_entries()) } else { Box::new(v.history.forward_entries()) };
            it.take(16)
                .map(|l| match l {
                    Location::Path(p) => p.to_string_lossy().into_owned(),
                    Location::DiskUsage(p) => crate::disk_usage::title(p),
                    other => crate::i18n::td(&other.title()),
                })
                .collect()
        };
        if titles.is_empty() {
            return;
        }
        use crate::fluent_menu::{Item, Menu, MenuIcon};
        let weak = tab.downgrade();
        let items: Vec<Item> = titles
            .into_iter()
            .enumerate()
            .map(|(i, t)| {
                let weak = weak.clone();
                Item::action(t, MenuIcon::Lucide(L::Folder), move |_, cx| {
                    let _ = weak.update(cx, |v, cx| v.jump(back, i + 1, cx));
                })
            })
            .collect();
        crate::fluent_menu::show(Menu { quick: Vec::new(), items }, window.mouse_position(), window, cx);
    }

    fn nav_button(
        &self,
        id: &'static str,
        icon: L,
        enabled: bool,
        p: &Palette,
        cx: &mut Context<Self>,
        f: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(accessible_name(tooltip_text(id)))
            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tooltip_text(id)).build(w, cx))
            .size(px(32.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::RADIUS_SM)
            .text_color(if enabled { p.text } else { p.text_tertiary })
            .when(enabled, |d| {
                d.hover(|s| s.bg(p.hover))
                    .active(|s| s.bg(p.pressed))
                    .on_click(cx.listener(move |this, _, window, cx| f(this, window, cx)))
            })
            .child(Icon::new(icon).size(px(16.)))
            .into_any_element()
    }

    /// A toggle in the navigation row (hidden items, split view, swap panes): lit while `on`,
    /// greyed and inert while not `enabled`.
    fn render_toolbar(&mut self, p: &Palette, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let popups_open = self.popups_open(cx);
        let tab = self.active_tab().read(cx);
        let loc = tab.location().clone();
        // The Omnibar shows the search box only while it is being typed in; afterwards the path
        // comes back and a small chip keeps the active query visible (and clearable).
        let searching = self.search_mode;
        let live_query = self.search.read(cx).value().to_string();
        let active_query: Option<String> = match &loc {
            Location::Search { query, .. } => Some(query.clone()),
            _ => (!live_query.is_empty()).then_some(live_query),
        };

        let suggestions = self.render_suggestions(p, window, cx);
        let field: AnyElement = if searching {
            Input::new(&self.search).appearance(false).cleanable(true).into_any_element()
        } else if self.editing_address {
            Input::new(&self.address).appearance(false).into_any_element()
        } else {
            self.render_breadcrumb(&loc, p, cx).into_any_element()
        };
        let focused = self.editing_address || searching;
        let chip = active_query.filter(|_| !searching).map(|q| {
            h_flex()
                .id("search-chip")
                .flex_shrink_0()
                .max_w(px(220.))
                .h(px(24.))
                .pl_2()
                .gap_1()
                .items_center()
                .rounded(theme::RADIUS_SM)
                .bg(p.selection)
                .text_xs()
                .tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new(t!("Edit search")).build(w, cx))
                .child(Icon::new(L::Search).size(px(12.)).text_color(p.accent))
                .child(div().min_w_0().overflow_hidden().text_overflow(crate::theme::ellipsis()).whitespace_nowrap().child(q))
                .child(
                    div()
                        .id("search-chip-x")
                        .size(px(22.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(theme::RADIUS_SM)
                        .hover(|s| s.bg(p.hover))
                        .child(Icon::new(L::X).size(px(11.)))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, window, cx| this.exit_search(window, cx))),
                )
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, window, cx| this.enter_search(window, cx)))
        });
        let mode_btn = |id: &'static str, icon: L, on: bool, tip: &'static str, cx: &mut Context<Self>, f: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(accessible_name(crate::i18n::t(tip)))
                .aria_toggled(if on { Toggled::True } else { Toggled::False })
                .size(px(28.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme::RADIUS_SM)
                .text_color(if on { p.accent } else { p.text_secondary })
                .when(on, |d| d.bg(p.selection))
                .hover(|s| s.bg(p.hover))
                .when(!popups_open, |d| d.tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(crate::i18n::t(tip)).build(w, cx)))
                .child(Icon::new(icon).size(px(15.)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| f(this, window, cx)))
        };
        let btns = cx.global::<crate::settings::Settings>().address_bar_buttons;
        let omnibar = h_flex()
            .id("omnibar")
            // (one group for a screen reader, named for what it holds: the address and its search box)
            .role(Role::Group)
            .aria_label(t!("Address"))
            .flex_1()
            .min_w(px(160.))
            .h(px(36.))
            .mx_1()
            .pl_2()
            .pr_1()
            .gap_1()
            .items_center()
            // a capsule, like Files' Omnibar
            .rounded_full()
            .bg(p.content_bg)
            .border_1()
            .border_color(if focused { p.accent } else { p.border })
            .relative()
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if this.search_mode && ev.keystroke.key == "escape" {
                    this.exit_search(window, cx);
                    cx.stop_propagation();
                    return;
                }
                if !this.search_mode {
                    this.address_key(ev, window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &gpui_kit::component::input::IndentInline, window, cx| this.accept_suggestion(window, cx)))
            // Shift+Tab: back to the file list too
            .on_action(cx.listener(|this, _: &gpui_kit::component::input::OutdentInline, window, cx| {
                if this.editing_address {
                    this.focus_active(window, cx);
                } else {
                    cx.propagate();
                }
            }))
            .when(searching, |d| d.child(Icon::new(L::Search).size(px(14.)).text_color(p.text_secondary)))
            .child(div().flex_1().min_w_0().overflow_hidden().child(field))
            .children(suggestions.filter(|_| !searching))
            .children(chip)
            // clicking the field starts editing it, like a browser's address bar: the capsule
            // shows the path at rest, a click (or Ctrl+L) turns it into the typing field
            .on_click(cx.listener(|this, _, window, cx| {
                if !this.editing_address && !this.search_mode {
                    this.begin_address_edit(window, cx);
                }
            }));

        // The bar's buttons, in their configured order (Settings → Toolbars → Address Bar):
        // any command the palette knows, drawn with the command bar's own buttons; the spacer
        // stands for the address field itself, so the list says what stands left and right of it
        let addr_items = cx.global::<crate::settings::Settings>().addr_items();
        let addr_flags = self.bar_flags(cx);
        let mut field = Some(omnibar);
        let mut row = h_flex().h(px(48.)).px_2().gap_1().items_center();
        for id in &addr_items {
            if crate::commandbar::is_spacer(id) {
                // the list holds at most one spacer: the field stands there, once
                if let Some(f) = field.take() {
                    row = row.child(f);
                }
                // the search magnifier stands next to the field, before the right buttons;
                // Settings has its own search box, so the file list's has nothing to do there
                if btns.search && loc != Location::Settings {
                    row = row.child(mode_btn("omni-search", L::Search, searching, "Search  (Ctrl+F)", cx, |this, window, cx| this.enter_search(window, cx)));
                }
            } else if let Some(el) = self.bar_item(id, &addr_flags, p, false, "ab-", true, cx) {
                row = row.child(el);
            }
        }
        row
            .child(crate::status_center::render_button(&self.ops, p, cx))
    }

    fn enter_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Settings has its own search box; the file list's has nothing to filter there
        if *self.active_tab().read(cx).location() == Location::Settings {
            return;
        }
        self.search_mode = true;
        self.editing_address = false;
        self.clear_suggestions();
        self.search.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn exit_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_mode = false;
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        if let Some(tab) = self.tabs.get(self.active).map(|t| t.view().clone()) {
            tab.update(cx, |v, cx| {
                v.set_query(String::new(), cx);
                // leave a recursive search result back to its folder
                if let Location::Search { root, .. } = v.location().clone() {
                    v.navigate(Location::Path(root), cx);
                }
            });
        }
        self.focus_active(window, cx);
        cx.notify();
    }

    /// The live state one bar button renders from, read once per bar: what is selected, what
    /// is open, and which icon the Layout button shows.
    fn bar_flags(&mut self, cx: &mut Context<Self>) -> BarFlags {
        let tab = self.active_tab().read(cx);
        let in_folder = tab.location().path().is_some();
        let in_archive = tab.location().path().is_some_and(|p| crate::archive_view::open_archive_by_name(p).is_some());
        let (sel, _, _) = tab.selection_summary();
        let has_sel = sel > 0;
        // a phone's folder is read-only here: changing commands are greyed out, not refused later
        let writable_sel = has_sel;
        let preview_open = self.preview_open;
        let dual_open = self.tabs[self.active].right.is_some();
        let filter_on = self.filter_bar;
        let details = tab.view_mode == ViewMode::Details;
        let can_back = tab.can_back(cx);
        let can_forward = tab.can_forward(cx);
        let can_up = tab.location().parent().is_some();
        // the Layout button shows the icon of the layout currently on screen
        let layout_icon = match (tab.view_mode, tab.grid_style) {
            (ViewMode::Details, _) => L::List,
            (ViewMode::Columns, _) => L::Columns3,
            (ViewMode::Grid, GridStyle::List) => L::TextAlignJustify,
            (ViewMode::Grid, GridStyle::Cards) => L::LayoutList,
            (ViewMode::Grid, GridStyle::Tiles) => L::LayoutGrid,
            (ViewMode::Grid, GridStyle::Photos) => L::Images,
        };
        let paste_ok = in_folder && rf_linux::clipboard::has_files();
        let popups_open = self.popups_open(cx);
        // the dropdown whose menu is up stays pressed until it goes away — the
        // Layout button opens a flyout, the other two a fluent menu
        if !crate::fluent_menu::is_open(cx) && !crate::flyout::is_open(cx) {
            self.bar_menu_open = None;
        }
        BarFlags { in_folder, in_archive, has_sel, writable_sel, paste_ok, preview_open, dual_open, filter_on, term_open: self.tabs[self.active].term_open, details, layout_icon, popups_open, menu_tag: self.bar_menu_open, can_back, can_forward, can_up }
    }

    /// Command bar above the file list (Files' toolbar): create, clipboard and item commands on
    /// the left; sort, view and the preview pane on the right. The buttons and their order come
    /// from Settings → Toolbars: `commandbar` holds the item ids, and the single "#spacer" splits
    /// the list into the left- and the right-aligned group.
    fn render_commandbar(&mut self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let flags = self.bar_flags(cx);
        let (left, right) = {
            let s = cx.global::<crate::settings::Settings>();
            (s.bar_left(), s.bar_right())
        };
        let mut bar = h_flex()
            .flex_wrap()
            .min_h(px(44.))
            .px_2()
            .gap_0p5()
            .items_center()
            .border_b_1()
            .border_color(p.divider);
        for item in &left {
            if let Some(el) = self.bar_item(item, &flags, p, false, "cb-", false, cx) {
                bar = bar.child(el);
            }
        }
        // upstream's Extract: appended to the left group whenever the tab is inside an archive
        // opened like a folder, whatever the configured items are
        if flags.in_archive {
            if let Some(el) = self.bar_item("extract", &flags, p, false, "cb-", false, cx) {
                bar = bar.child(crate::commandbar::sep(p)).child(el);
            }
        }
        bar = bar.child(div().flex_1());
        for item in &right {
            if let Some(el) = self.bar_item(item, &flags, p, false, "cb-", false, cx) {
                bar = bar.child(el);
            }
        }
        bar
    }

    /// One configured bar item as its live button; `None` for an id this build does
    /// not know, and for "expand" outside the Details view (its button only shows there).
    /// `compact` draws the small chrome the status bar uses (22 px tall, 12 px icon); `prefix`
    /// keeps the element ids of two bars apart; `follow` drops a dropdown under the clicked
    /// button instead of under the command bar's fixed place.
    fn bar_item(&mut self, item: &str, f: &BarFlags, p: &Palette, compact: bool, prefix: &'static str, follow: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        if crate::commandbar::is_sep(item) {
            return Some(crate::commandbar::sep(p).into_any_element());
        }
        let (bh, isz) = if compact { (px(22.), px(12.)) } else {(px(32.), px(16.))};
        let pid = |s: &'static str| format!("{prefix}{s}");
        // the dropdown menu's tag: the item's registry id, so two bars' buttons with the same
        // item stay distinguishable and the tag stays 'static
        let menu_id: &'static str = crate::commandbar::any_spec(item).map(|s| s.id).unwrap_or("");
        let cmd = |id: String, icon: L, tip: &'static str, enabled: bool, cx: &mut Context<Self>, run: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            let d = div()
                .id(id)
                .role(Role::Button)
                .aria_label(accessible_name(crate::i18n::t(tip)))
                .h(bh)
                .when(!compact, |d| d.w(px(36.)).flex_shrink_0())
                .when(compact, |d| d.px_1())
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme::RADIUS_SM)
                .text_color(if enabled { p.text } else { p.text_tertiary })
                .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(crate::i18n::t(tip)).build(w, cx));
            d.when(enabled, |d| {
                d.hover(|s| s.bg(p.hover))
                    .active(|s| s.bg(p.pressed))
                    .on_click(cx.listener(move |this, _, window, cx| run(this, window, cx)))
            })
            .child(Icon::new(icon).size(isz))
        };
        let menu_tag = f.menu_tag;
        let popups_open = f.popups_open;
        let drop = |id: String, icon: L, label: Option<&'static str>, tip: &'static str, enabled: bool, cx: &mut Context<Self>, which: fn(&Self, &App) -> crate::ctx_menu::BarMenu| {
            h_flex()
                .id(id.clone())
                .role(Role::Button)
                .aria_label(accessible_name(crate::i18n::t(tip)))
                .h(bh)
                .px_2()
                .gap_1()
                .flex_shrink_0()
                .items_center()
                .rounded(theme::RADIUS_SM)
                .text_sm()
                .text_color(if enabled { p.text } else { p.text_tertiary })
                // same "on" look as the filter/preview/dual buttons while its menu is open
                .when(menu_tag == Some(menu_id), |d| d.bg(p.selection).text_color(p.accent))
                .when(!popups_open, |d| d.tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(crate::i18n::t(tip)).build(w, cx)))
                .child(Icon::new(icon).size(isz))
                .children(label.map(|l| div().child(crate::i18n::t(l))))
                .child(Icon::new(L::ChevronDown).size(px(12.)).text_color(p.text_secondary))
                .when(enabled, |d| {
                    d.hover(|s| s.bg(p.hover)).active(|s| s.bg(p.pressed)).on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        this.bar_menu_open = Some(menu_id);
                        let menu = which(this, cx);
                        // drop down from under the button (the bar's bottom edge)
                        let pos = if compact || follow {
                            point(ev.position().x - px(14.), ev.position().y + px(30.))
                        } else {
                            point(ev.position().x - px(14.), theme::TITLEBAR_H + px(48. + 46.))
                        };
                        match menu {
                            // the Layout flyout, opened right here: going through the view's
                            // update would defer it a frame, and in between the button would
                            // lose its pressed look
                            crate::ctx_menu::BarMenu::View { dual, shelf } => {
                                let tab = this.active_tab().clone();
                                crate::layout_panel::open(tab.downgrade(), dual, shelf, pos, window, cx);
                            }
                            menu => this.active_tab().clone().update(cx, |v, cx| v.show_bar_menu(menu, pos, window, cx)),
                        }
                    }))
                })
        };
        let el: AnyElement = match item {
            "new" => drop(pid("new"), L::CirclePlus, Some("New"), "New item", f.in_folder, cx, |_, _| crate::ctx_menu::BarMenu::New).into_any_element(),
            "cut" => cmd(pid("cut"), L::Scissors, "Cut  (Ctrl+X)", f.writable_sel, cx, |this, w, cx| {
                this.with_tab(cx, |v, cx| v.copy_to_clipboard(rf_linux::fileops::Transfer::Move, w, cx))
            })
            .into_any_element(),
            "copy" => cmd(pid("copy"), L::Copy, "Copy  (Ctrl+C)", f.has_sel, cx, |this, w, cx| {
                this.with_tab(cx, |v, cx| v.copy_to_clipboard(rf_linux::fileops::Transfer::Copy, w, cx))
            })
            .into_any_element(),
            "paste" => cmd(pid("paste"), L::ClipboardPaste, "Paste  (Ctrl+V)", f.paste_ok, cx, |this, w, cx| {
                this.with_tab(cx, |v, cx| v.paste(w, cx))
            })
            .into_any_element(),
            "rename" => cmd(pid("rename"), L::TextCursorInput, "Rename  (F2)", f.writable_sel, cx, |this, w, cx| {
                this.with_tab(cx, |v, cx| v.rename_selection(w, cx))
            })
            .into_any_element(),
            "delete" => cmd(pid("delete"), L::Trash, "Delete  (Del)", f.writable_sel, cx, |this, w, cx| {
                this.with_tab(cx, |v, cx| v.delete_selected(false, w, cx))
            })
            .into_any_element(),
            // Share is Windows' share sheet
            "props" => cmd(pid("props"), L::Wrench, "Properties  (Alt+Enter)", f.in_folder, cx, |this, _, cx| {
                this.with_tab(cx, |v, cx| if v.selection_paths().is_empty() { v.folder_properties(cx) } else { v.properties(cx) })
            })
            .into_any_element(),
            // upstream's Extract: inside an archive opened like a folder, whatever is selected in
            // it (its members are no files to extract one by one). `render_commandbar` appends
            // this button after a separator whenever the tab is in an archive; the id is not in
            // the Toolbars palette — the bar adds it by itself.
            "extract" => drop(pid("extract"), L::FolderOutput, Some("Extract"), "Extract", true, cx, |this, cx| {
                let place = this.active_tab().read(cx).location().path().map(Path::to_path_buf).unwrap_or_default();
                crate::ctx_menu::BarMenu::Extract(crate::archive_view::open_archive_by_name(&place).unwrap_or(place))
            })
            .into_any_element(),
            // the pane inside the window, not an external terminal: it follows the current
            // folder and takes the keys like the rest of the app. While the pane is up the
            // button stays pressed, and pressing it again closes the pane.
            "terminal" => div()
                .id(pid("terminal"))
                .h(bh)
                .when(!compact, |d| d.w(px(36.)).flex_shrink_0())
                .when(compact, |d| d.px_1())
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme::RADIUS_SM)
                .tooltip(|w, cx| {
                    // the key hint follows the binding set in Settings → Keyboard shortcuts
                    let tip = match crate::keymap_editor::active_keys("ToggleTerminal", cx) {
                        Some(k) => format!("{}  ({k})", t!("Open terminal")),
                        None => t!("Open terminal").to_string(),
                    };
                    gpui_kit::component::tooltip::Tooltip::new(tip).build(w, cx)
                })
                .when(f.term_open, |d| d.bg(p.selection).text_color(p.accent))
                .when(!f.term_open, |d| d.hover(|s| s.bg(p.hover)))
                .child(Icon::new(L::SquareTerminal).size(isz))
                .on_click(cx.listener(|this, _, window, cx| {
                    if this.tabs[this.active].term_open {
                        this.tabs[this.active].term_open = false;
                        this.focus_active(window, cx);
                    } else {
                        this.show_terminal(None, window, cx);
                    }
                }))
                .into_any_element(),
            // expandable folders (Dolphin's), Details view only: the same toggle as the
            // Layout flyout's, one click away, with the same "on" look as the filter's
            "expand" if !f.details => return None,
            "expand" => {
                let on = cx.global::<crate::settings::Settings>().expand_folders;
                div()
                    .id(pid("expand"))
                    .h(bh)
                    .when(!compact, |d| d.w(px(36.)).flex_shrink_0())
                    .when(compact, |d| d.px_1())
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme::RADIUS_SM)
                    .tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new(t!("Expandable folders")).build(w, cx))
                    .when(on, |d| d.bg(p.selection).text_color(p.accent))
                    .when(!on, |d| d.hover(|s| s.bg(p.hover)))
                    .on_click(cx.listener(|_, _, window, cx| {
                        crate::settings::update(cx, |s| s.expand_folders = !s.expand_folders);
                        window.refresh();
                    }))
                    .child(Icon::new(L::FolderTree).size(isz))
                    .into_any_element()
            }
            "filter" => div()
                .id(pid("filter"))
                .h(bh)
                .when(!compact, |d| d.w(px(36.)).flex_shrink_0())
                .when(compact, |d| d.px_1())
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme::RADIUS_SM)
                .tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new(t!("Filter")).build(w, cx))
                .when(f.filter_on, |d| d.bg(p.selection).text_color(p.accent))
                .when(!f.filter_on, |d| d.hover(|s| s.bg(p.hover)))
                .when(f.in_folder, |d| d.on_click(cx.listener(|this, _, window, cx| this.toggle_filter_bar(window, cx))))
                .when(!f.in_folder, |d| d.text_color(p.text_tertiary))
                .child(Icon::new(L::ListFilter).size(isz))
                .into_any_element(),
            "sort" => drop(pid("sort"), L::ArrowUpDown, None, "Sort and group", f.in_folder, cx, |_, _| crate::ctx_menu::BarMenu::Sort).into_any_element(),
            "layout" => drop(pid("layout"), f.layout_icon, None, "Layout", true, cx, |this, _| crate::ctx_menu::BarMenu::View {
                dual: this.tabs[this.active].right.is_some(),
                shelf: this.shelf_open,
            })
            .into_any_element(),
            "preview" => div()
                .id(pid("preview"))
                .h(bh)
                .when(!compact, |d| d.w(px(36.)).flex_shrink_0())
                .when(compact, |d| d.px_1())
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme::RADIUS_SM)
                .tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new(t!("Preview pane  (Alt+P)")).build(w, cx))
                .when(f.preview_open, |d| d.bg(p.selection).text_color(p.accent))
                .when(!f.preview_open, |d| d.hover(|s| s.bg(p.hover)))
                .child(Icon::new(L::PanelRight).size(isz))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_preview(cx);
                }))
                .into_any_element(),
            "dual" => h_flex()
                .id(pid("dual"))
                .h(bh)
                .px_2()
                .gap_1()
                .flex_shrink_0()
                .items_center()
                .rounded(theme::RADIUS_SM)
                .text_sm()
                .text_color(if f.dual_open { p.accent } else { p.text })
                .tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new(t!("Dual pane  (Ctrl+Shift+D)")).build(w, cx))
                .when(f.dual_open, |d| d.bg(p.selection))
                .when(!f.dual_open, |d| d.hover(|s| s.bg(p.hover)))
                .child(Icon::new(L::Columns2).size(isz))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_dual_pane(window, cx);
                }))
                .into_any_element(),
            // the common commands (Settings → Toolbars): the command palette toggle and the
            // two dual-pane toggles, draggable onto any bar
            "palette" => {
                let on = self.palette.is_some();
                div()
                    .id(pid("palette"))
                    .h(bh)
                    .when(!compact, |d| d.w(px(36.)).flex_shrink_0())
                    .when(compact, |d| d.px_1())
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme::RADIUS_SM)
                    .tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new(crate::i18n::t("Command palette  (Ctrl+Shift+P)")).build(w, cx))
                    .when(on, |d| d.bg(p.selection).text_color(p.accent))
                    .when(!on, |d| d.hover(|s| s.bg(p.hover)))
                    .child(Icon::new(L::SquareChevronRight).size(isz))
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_palette(window, cx)))
                    .into_any_element()
            }
            "hidden" => {
                let on = cx.global::<crate::settings::Settings>().show_hidden;
                div()
                    .id(pid("hidden"))
                    .h(bh)
                    .when(!compact, |d| d.w(px(36.)).flex_shrink_0())
                    .when(compact, |d| d.px_1())
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme::RADIUS_SM)
                    .tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new(crate::i18n::t(tooltip_text("hidden"))).build(w, cx))
                    .when(on, |d| d.bg(p.selection).text_color(p.accent))
                    .when(!on, |d| d.hover(|s| s.bg(p.hover)))
                    .child(Icon::new(if on { L::Eye } else { L::EyeOff }).size(isz))
                    .on_click(cx.listener(|this, _, _, cx| this.with_tab(cx, |v, cx| v.toggle_hidden(cx))))
                    .into_any_element()
            }
            "swap" => cmd(pid("swap"), L::ArrowLeftRight, "Swap panes", f.dual_open, cx, |this, window, cx| this.swap_panes(window, cx)).into_any_element(),
            // the address bar's navigation buttons, with the tab's history behind them
            "back" => cmd(pid("back"), L::ArrowLeft, "Back  (Alt+←)", f.can_back, cx, |this, _, cx| this.with_tab(cx, |v, cx| v.back(cx))).into_any_element(),
            "forward" => cmd(pid("forward"), L::ArrowRight, "Forward  (Alt+→)", f.can_forward, cx, |this, _, cx| this.with_tab(cx, |v, cx| v.forward(cx))).into_any_element(),
            "up" => cmd(pid("up"), L::ArrowUp, "Up one level  (Alt+↑)", f.can_up, cx, |this, _, cx| this.with_tab(cx, |v, cx| v.up(cx))).into_any_element(),
            "refresh" => cmd(pid("refresh"), L::RotateCw, "Refresh  (F5)", true, cx, |this, _, cx| this.with_tab(cx, |v, cx| v.refresh(cx))).into_any_element(),
            _ => return None,
        };
        Some(el)
    }
    fn render_breadcrumb(&mut self, loc: &Location, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let drop_bg = p.selection;
        let mut row = h_flex().gap_0p5().items_center().text_sm().overflow_hidden();
        let crumbs: Vec<(String, Location)> = match loc {
            Location::Path(path) | Location::Search { root: path, .. } => breadcrumbs(path),
            // the shell's own name for the folder (the location may carry none)
            Location::DiskUsage(path) => vec![(crate::disk_usage::title(path), loc.clone())],
            other => vec![(crate::i18n::td(&other.title()), other.clone())],
        };
        // Too long for the address box: hide leading segments after the drive behind "…"
        // (the current folder must stay visible). Widths are estimated from text length.
        // The reservation is what the toolbar really keeps around the field: 4 nav
        // buttons (128) + the Status Center button (32) + row gaps and padding (36),
        // and the omnibar's own fixed ends — its margins/padding, the divider and the
        // two mode buttons (~100). The search chip (up to ~240) sits beside the field
        // while a query is active. The old figure (818) belonged to a toolbar layout
        // that no longer exists and hid the path far too early, leaving a mostly
        // empty bar with a lone "…".
        let chip_w: f32 = if matches!(loc, Location::Search { .. }) || !self.search.read(cx).value().is_empty() {
            240.
        } else {
            0.
        };
        let budget = self.viewport_w - 297. - chip_w;
        let est = |l: &str| l.chars().count() as f32 * 7.4 + 30.;
        let mut crumbs = crumbs;
        let mut hidden: Option<Location> = None;
        while crumbs.len() > 2 && crumbs.iter().map(|(l, _)| est(l)).sum::<f32>() + 60. > budget {
            let (_, loc) = crumbs.remove(1);
            hidden = Some(loc);
        }
        let n = crumbs.len();
        let home_icon = div()
            .id("crumb-home")
            .role(Role::Button)
            .aria_label(t!("Home"))
            .px_1()
            .py_0p5()
            .rounded(theme::RADIUS_SM)
            .hover(|s| s.bg(p.hover))
            .child(Icon::new(L::LayoutDashboard).size(px(14.)).text_color(p.text_secondary))
            .on_click(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.navigate(Location::Home, window, cx);
            }));
        row = row.child(home_icon);
        let chevron = |id: (&'static str, usize), dir: Option<PathBuf>, p: &Palette, cx: &mut Context<Self>| {
            div()
                .id(id)
                .px_0p5()
                .py_1()
                .rounded(theme::RADIUS_SM)
                .hover(|s| s.bg(p.hover))
                .child(Icon::new(L::ChevronRight).size(px(12.)).text_color(p.text_tertiary))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.crumb_menu(dir.clone(), window, cx);
                }))
        };
        let mut prev_dir: Option<PathBuf> = None;
        let last_dir = crumbs.last().and_then(|(_, t)| t.path().map(Path::to_path_buf));
        for (i, (label, target)) in crumbs.into_iter().enumerate() {
            if i == 1 {
                if let Some(h) = hidden.clone() {
                    // "…" stands for the hidden segments and opens the deepest of them
                    row = row.child(chevron(("crumb-chev-h", 0), prev_dir.clone(), p, cx));
                    prev_dir = h.path().map(Path::to_path_buf);
                    row = row.child(
                        div()
                            .id("crumb-ellipsis")
                            .px_1()
                            .py_0p5()
                            .rounded(theme::RADIUS_SM)
                            .text_color(p.text_secondary)
                            .hover(|s| s.bg(p.hover).text_color(p.text))
                            .child("…")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.navigate(h.clone(), window, cx);
                            })),
                    );
                }
            }
            row = row.child(chevron(("crumb-chev", i), prev_dir.clone(), p, cx));
            prev_dir = target.path().map(Path::to_path_buf);
            let last = i + 1 == n;
            row = row.child(
                div()
                    .id(("crumb", i))
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .px_1()
                    .py_0p5()
                    .rounded(theme::RADIUS_SM)
                    .whitespace_nowrap()
                    .when(last, |d| d.font_weight(FontWeight::MEDIUM))
                    .when(!last, |d| d.text_color(p.text_secondary))
                    .hover(|s| s.bg(p.hover).text_color(p.text))
                    .child(label)
                    .when_some(target.path().map(Path::to_path_buf), |d, dir| {
                        let (a, b) = (dir.clone(), dir.clone());
                        let (cue_dir, accent) = (dir.clone(), p.accent);
                        d.drag_over::<ExternalPaths>(move |s, _, window, cx| {
                            crate::file_drag::hover(Some(a.clone()));
                            crate::file_drag::refresh(window, cx);
                            s.bg(crate::spring_load::cue(&cue_dir, drop_bg, accent, cx))
                        })
                            // files held over a folder of the path open it, as a click does; the one shown is open already
                            .when(!last, |d| {
                                let (ws, to, spring_dir) = (cx.entity().downgrade(), target.clone(), dir.clone());
                                d.on_drag_move::<ExternalPaths>(move |ev, window, cx| {
                                    let (ws, to) = (ws.clone(), to.clone());
                                    let open = move |window: &mut Window, cx: &mut App| {
                                        let _ = ws.update(cx, |ws, cx| ws.navigate(to.clone(), window, cx));
                                    };
                                    crate::spring_load::hover(&spring_dir, ev, ev.bounds.contains(&ev.event.position), window, cx, &open);
                                })
                            })
                            .on_drop(move |paths: &ExternalPaths, window, cx| drop_files(paths, b.clone(), window, cx))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.navigate(target.clone(), window, cx);
                    })),
            );
        }
        if let Some(d) = last_dir {
            row = row.child(chevron(("crumb-chev", 999), Some(d), p, cx));
        }
        row
    }

    fn toggle_tree(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.tree.open.remove(&path) {
            cx.notify();
            return;
        }
        self.tree.open.insert(path.clone());
        self.load_tree(vec![path], cx);
    }

    /// Reads the subfolders of opened tree folders (a slow network folder must not hold up
    /// the sidebar).
    fn load_tree(&mut self, dirs: Vec<PathBuf>, cx: &mut Context<Self>) {
        if dirs.is_empty() {
            return;
        }
        let hidden = cx.global::<crate::settings::Settings>().show_hidden;
        let work = cx.background_spawn(async move { dirs.into_iter().map(|d| (crate::sidebar_tree::subfolders(&d, hidden), d)).collect::<Vec<_>>() });
        cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |ws, cx| {
                for (kids, dir) in found {
                    if ws.tree.open.contains(&dir) && ws.tree.kids.get(&dir) != Some(&kids) {
                        ws.tree.kids.insert(dir, kids);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// The arrow that opens or closes `path` in the folder tree, laid over a sidebar row's
    /// end (`right` from it).
    fn tree_toggle(&self, path: &Path, right: f32, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let open = self.tree.is_open(path);
        let path = path.to_path_buf();
        div()
            .absolute()
            .right(px(right))
            .top_0()
            .bottom_0()
            .flex()
            .items_center()
            .child(
                div()
                    .id(ElementId::Name(format!("sbt-arrow:{}", path.display()).into()))
                    .size(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme::RADIUS_SM)
                    .text_color(p.text_tertiary)
                    .hover(|s| s.bg(p.pressed).text_color(p.text))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_tree(path.clone(), cx);
                    }))
                    .child(Icon::new(if open { L::ChevronDown } else { L::ChevronRight }).size(px(14.))),
            )
            .into_any_element()
    }

    /// The rows under an opened tree folder, and under its opened subfolders in turn.
    fn tree_rows(&mut self, dir: &Path, depth: usize, cur: &Location, out: &mut Vec<AnyElement>, p: &Palette, cx: &mut Context<Self>) {
        if depth > 32 || !self.tree.is_open(dir) {
            return;
        }
        let Some(kids) = self.tree.kids.get(dir).cloned() else { return };
        for k in kids {
            let loc = Location::Path(k.clone());
            let active = *cur == loc;
            let name = k.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let themed = self.tree_icons.get(&k).cloned().unwrap_or_else(|| {
                let names = rf_linux::xdg_icons::directory_icon_names(&k);
                self.tree_icons.insert(k.clone(), names.clone());
                names
            });
            let item =
                self.sidebar_item(ElementId::Name(format!("sbt:{}", k.display()).into()), L::Folder, Some(SideThemed::Folder(&themed)), p.accent, name, loc, active, None, p, cx);
            out.push(div().relative().pl(px(14. * depth as f32)).child(item).child(self.tree_toggle(&k, 4., p, cx)).into_any_element());
            self.tree_rows(&k, depth + 1, cur, out, p, cx);
        }
    }

    fn sidebar_item(
        &self,
        id: ElementId,
        icon: L,
        themed: Option<SideThemed>,
        icon_color: Hsla,
        label: String,
        target: Location,
        active: bool,
        extra: Option<AnyElement>,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let target2 = target.clone();
        let target3 = target.clone();
        let spring_to = target.clone();
        let drop_dir = target.path().map(Path::to_path_buf);
        let kde_id = target.path().and_then(kde_connect_view::kde_device_id).map(str::to_owned);
        let is_kde = kde_id.is_some();
        let kde_root_id = target.path().and_then(kde_connect_view::kde_device_root_id).map(str::to_owned);
        let kde_dim = kde_id.as_deref().is_some_and(|id| {
            !self.places.read(cx).kde_devices.iter().any(|d| d.id == id && d.reachable && d.sftp)
        });
        let me_drop = cx.entity().downgrade();
        let drop_bg = p.selection;
        let drop_border = p.accent;
        // on the rail only the icon; hovering the rail opens the full sidebar over the content
        let rail = self.sidebar_rail;
        // drives look alike as bare icons: on the rail their letter sits in the icon's corner
        let letter = target3.path().filter(|_| rail).and_then(|p| {
            let s = p.to_str()?;
            let b = s.as_bytes();
            (b.len() <= 3 && b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic()).then(|| (b[0] as char).to_ascii_uppercase())
        });
        // Settings gets a small dot while a newer release waits (or one installed waits for a
        // restart): noticeable, without a popup
        let update_dot = target3 == Location::Settings
            && crate::about::update_waiting();
        let dot_ring = p.sidebar_bg;
        // Settings → Appearance → "Desktop icons in the side panel": the desktop's own picture
        // for the place; rfiles' glyph stands in while it loads, and whenever the setting is off
        let size = if rail { 18. } else { 16. };
        let side_icons = cx.global::<crate::settings::Settings>().sidebar_desktop_icons;
        let mut icon_el: AnyElement = Icon::new(icon).size(px(size)).text_color(icon_color).into_any_element();
        if side_icons {
            let got = match themed {
                Some(SideThemed::Named(n)) => self.images.update(cx, |c, cx| c.theme_icon(n, SIDEBAR_ICON_PX, cx)),
                Some(SideThemed::Folder(n)) => self.images.update(cx, |c, cx| c.theme_icon_named(n, SIDEBAR_ICON_PX, cx)),
                None => None,
            };
            if let Some(im) = got {
                icon_el = img(im).size(px(size)).flex_shrink_0().into_any_element();
            }
        }
        // the row's place among the sidebar's rows for the keyboard (Settings → "tab_focus_cycle"), and its ring when the keyboard is
        // on it
        let kb_ix = {
            let mut rows = self.sidebar_kb_rows.borrow_mut();
            rows.push(target.clone());
            rows.len() - 1
        };
        let kb_ringed = self.sidebar_kb_ring == Some(kb_ix);
        let a11y_label = label.clone();
        // the real path behind the label — what the tooltip says, where "Home", a pin or a
        // drive's name stands in for it (the rail shows no label at all)
        let tip = target.path().map(|p| p.display().to_string());
        h_flex()
            .id(id)
            // (a place the screen reader reads by its name, the open one selected)
            .role(Role::ListItem)
            .aria_label(a11y_label)
            .aria_selected(active)
            .relative()
            .when(kb_ringed, |d| d.child(div().absolute().inset_0().rounded(theme::RADIUS_SM).border_2().border_color(p.accent)))
            .min_h(px(if rail { 36. } else { 32. }))
            .px_2()
            .py_1()
            .gap_2()
            .items_center()
            .when(rail, |d| d.justify_center())
            .rounded(theme::RADIUS_SM)
            .text_sm()
            .when(kde_dim, |d| d.text_color(p.text_tertiary))
            .relative()
            .when(active, |d| d.bg(p.selection).child(theme::selection_pill(p)))
            .when(!active, |d| d.hover(|s| s.bg(p.hover)))
            .child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .child(icon_el)
                    .when_some(letter, |d, l| {
                        d.child(
                            div()
                                .absolute()
                                .right(px(-9.))
                                .bottom(px(-7.))
                                .min_w(px(15.))
                                .h(px(15.))
                                .px(px(2.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(4.))
                                .bg(p.sidebar_bg)
                                .border_1()
                                .border_color(p.border)
                                .text_size(px(11.))
                                .line_height(px(13.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(p.text)
                                .child(l.to_string()),
                        )
                    })
                    .when(update_dot, |d| {
                        d.child(div().absolute().right(px(-3.)).top(px(-3.)).size(px(9.)).rounded_full().bg(p.accent).border_1().border_color(dot_ring))
                    }),
            )
            .when(update_dot, |d| d.tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new(t!("Update available")).build(w, cx)))
            .when_some(tip, |d, tip| {
                d.tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
            })
            .when(!rail, |d| {
                d.child(
                    v_flex()
                        .flex_1()
                        .overflow_hidden()
                        .child(div().whitespace_nowrap().overflow_hidden().text_overflow(crate::theme::ellipsis()).child(label))
                        .children(extra),
                )
            })

            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                // Ctrl+click: the place in a tab of its own, like Explorer, the folder tree and
                // the bookmarks bar (upstream rustyfiles issue 5400). The second click of a
                // double click adds no second tab.
                if ev.modifiers().control && ev.click_count() < 2 {
                    if is_kde {
                        this.kde_open_location(target.clone(), true, window, cx);
                        return;
                    }
                    if target != Location::Settings {
                        this.open_place_tab(target.clone(), window, cx);
                        return;
                    }
                }
                if is_kde {
                    this.kde_open_location(target.clone(), false, window, cx);
                    return;
                }
                // Settings is a tab of its own: the file tabs — split ones included — stay put
                if target == Location::Settings {
                    this.open_settings_tab(window, cx);
                    return;
                }
                this.navigate(target.clone(), window, cx);
                // Columns: a folder opened from the sidebar has its first row selected, so the
                // arrow keys start from it
                if let Some(dir) = target.path().map(Path::to_path_buf) {
                    this.active_tab().clone().update(cx, |v, _| v.mark_first_on_arrival(dir));
                }
            }))
            .when_some(target3.path().map(Path::to_path_buf), |d, path| {
                let kde_right = kde_root_id.clone();
                d.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        if let Some(id) = kde_right.as_deref() {
                            this.kde_device_menu(id, window, cx);
                        } else {
                            this.sidebar_menu(path.clone(), window, cx);
                        }
                    }),
                )
            })
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    if is_kde {
                        this.kde_open_location(target2.clone(), true, window, cx);
                    } else {
                        this.open_place_tab(target2.clone(), window, cx);
                    }
                }),
            )
            .when_some(drop_dir, |d, dir| {
                let (a, b) = (dir.clone(), dir.clone());
                let (cue_dir, spring_dir) = (dir.clone(), dir.clone());
                let (kde_spring, kde_drop, me_drop) = (is_kde, kde_id.clone(), me_drop.clone());
                d.drag_over::<ExternalPaths>(move |s, _, window, cx| {
                    crate::file_drag::hover(Some(a.clone()));
                    crate::file_drag::refresh(window, cx);
                    s.bg(crate::spring_load::cue(&cue_dir, drop_bg, drop_border, cx)).border_1().border_color(drop_border)
                })
                    // files held over a place (a pinned folder, a drive, a folder of the tree) open it in the tab in front; the
                    // one shown is open already
                    .when(!active, |d| {
                        let ws = cx.entity().downgrade();
                        d.on_drag_move::<ExternalPaths>(move |ev, window, cx| {
                            let open = {
                                let (ws, to, kde) = (ws.clone(), spring_to.clone(), kde_spring);
                                move |window: &mut Window, cx: &mut App| {
                                    let _ = ws.update(cx, |ws, cx| {
                                        if kde {
                                            ws.kde_open_location(to.clone(), false, window, cx);
                                        } else {
                                            ws.navigate(to.clone(), window, cx);
                                        }
                                    });
                                }
                            };
                            let inside = ev.bounds.contains(&ev.event.position);
                            crate::spring_load::hover(&spring_dir, ev, inside, window, cx, &open);
                        })
                    })
                    .on_drop(move |paths: &ExternalPaths, window, cx| {
                        if let Some(id) = kde_drop.as_deref() {
                            let sources = crate::file_drag::take(paths);
                            if !sources.is_empty() {
                                let _ = me_drop.update(cx, |this, cx| this.kde_share_files(id, sources, window, cx));
                            }
                        } else {
                            drop_files(paths, b.clone(), window, cx);
                        }
                    })
            })
    }

    /// A section's heading in the sidebar that folds the section shut with a click and opens it again with the next. The
    /// chevron on its right says which it is; the choice is kept in the settings file (`sidebar_folded`). On the rail the
    /// heading is a bare divider: nothing to click there. `name` is the heading as a screen reader says it: the heading folds and
    /// opens the section, so it is a button that is expanded or not.
    fn sidebar_fold(&self, heading: Div, name: &'static str, key: &'static str, folded: bool, rail: bool, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        if rail {
            return heading.into_any_element();
        }
        let group: SharedString = format!("sb-fold-{key}").into();
        let hover_text = p.text_secondary;
        div()
            .id(ElementId::Name(group.clone()))
            .role(Role::Button)
            .aria_label(name)
            .aria_expanded(!folded)
            .group(group.clone())
            .cursor_pointer()
            .child(
                heading
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .group_hover(group, move |s| s.text_color(hover_text))
                    .child(Icon::new(if folded { L::ChevronRight } else { L::ChevronDown }).size(px(12.)).flex_shrink_0().text_color(p.text_tertiary)),
            )
            .on_click(cx.listener(move |_, _, _, cx| crate::settings::update(cx, |s| s.toggle_sidebar_section(key))))
            .into_any_element()
    }

    fn render_sidebar(&mut self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        // (the rows are recorded again as they are made, for the keyboard of Tab's round: see `sidebar_key`)
        self.sidebar_kb_rows.borrow_mut().clear();
        let cur = self.active_tab().read(cx).location().clone();
        let places = self.places.read(cx);
        let pinned = places.pinned.clone();
        let drives = places.drives.clone();
        let rail = self.sidebar_rail;
        let tree = cx.global::<crate::settings::Settings>().sidebar_tree && !rail;
        // the current folder moved: the opened tree folders holding it are read again
        if tree && cur.path() != self.tree.seen.as_deref() {
            self.tree.seen = cur.path().map(Path::to_path_buf);
            let dirs = self.tree.seen.as_deref().map(|c| self.tree.holding(c)).unwrap_or_default();
            self.load_tree(dirs, cx);
        }
        let header = |t: &'static str| {
            if rail {
                return div().mx_2().my_2().h(px(1.)).bg(p.divider);
            }
            div()
                .px_2()
                .pt_3()
                .pb_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text_tertiary)
                .child(t)
        };
        // a section folded with a click on its heading shows the heading alone; not on the rail, whose headings are bare
        // dividers with nothing to click on: there every section stays open
        let folded_keys = cx.global::<crate::settings::Settings>().sidebar_folded.clone();
        let folded = |k: &str| !rail && folded_keys.iter().any(|f| f == k);
        // the "drop here to pin" row lives as long as a file drag does
        if !cx.has_active_drag() {
            self.sidebar_ext_drag = false;
        }
        let ext_drag = self.sidebar_ext_drag;
        let (drop_bg, drop_border) = (p.selection, p.accent);
        // a local clone: the tree helpers below take &mut self, and the column holds
        // the handle for as long as it is built
        let sb_scroll = self.sidebar_scroll.clone();
        let mut col = v_flex()
            .id("sidebar")
            .role(Role::List)
            .aria_label(t!("Sidebar"))
            .w_full()
            .flex_1()
            .min_h_0()
            .px_2()
            .py_1()
            .gap_0p5()
            .overflow_y_scroll()
            .track_scroll(&sb_scroll)
            .on_drag_move::<ExternalPaths>(cx.listener(|this, _: &DragMoveEvent<ExternalPaths>, _, cx| {
                if !this.sidebar_ext_drag {
                    this.sidebar_ext_drag = true;
                    cx.notify();
                }
            }));
        // the overview page (drives, pins, recent files; called Home on Windows) and, apart
        // from it, the home folder
        col = col.child(self.sidebar_item(
            "sb-home".into(),
            L::LayoutDashboard,
            Some(SideThemed::Named(&["view-grid", "user-home"])),
            p.accent,
            t!("Overview").into(),
            Location::Home,
            cur == Location::Home,
            None,
            p,
            cx,
        ));
        if let Some(home) = dirs::home_dir() {
            let loc = Location::Path(home.clone());
            let active = cur == loc;
            let item = self.sidebar_item("sb-homedir".into(), L::House, Some(SideThemed::Named(&["user-home", "folder-home"])), p.accent, t!("Home").into(), loc, active, None, p, cx);
            // the folder tree opens it like a pin
            let toggle = tree.then(|| self.tree_toggle(&home, 4., p, cx));
            col = col.child(div().relative().child(item).children(toggle));
            if tree {
                let mut rows = Vec::new();
                self.tree_rows(&home, 1, &cur, &mut rows, p, cx);
                col = col.children(rows);
            }
        }
        // dropping folders on the header pins them
        col = col.child(
            div()
                .id("sb-pin-header")
                .rounded(theme::RADIUS_SM)
                .child(self.sidebar_fold(header(t!("Pinned")), t!("Pinned"), "pinned", folded("pinned"), rail, p, cx))
                .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(drop_bg))
                .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.pin_dropped(paths, cx))),
        );
        let accent = p.accent;
        // (folded, no pins are drawn: a folder dropped on the heading is still pinned, at the end)
        let pinned = if folded("pinned") { Vec::new() } else { pinned };
        for (i, f) in pinned.into_iter().enumerate() {
            let loc = Location::Path(f.path.clone());
            let active = cur == loc;
            let title = crate::i18n::td(&f.title);
            let drag = PinDrag { ix: i, path: f.path.clone(), title: title.clone().into() };
            let target_path = f.path.clone();
            let item = self.sidebar_item(("sb-pin", i).into(), f.icon, Some(SideThemed::Folder(&f.theme)), p.accent, title, loc, active, None, p, cx);
            // a pin on a network location is a URL until it's opened: no tree for it
            let toggle = (tree && !rf_linux::remote::is_remote(&f.path)).then(|| self.tree_toggle(&f.path, 4., p, cx));
            let mut rows = Vec::new();
            if tree {
                self.tree_rows(&f.path, 1, &cur, &mut rows, p, cx);
            }
            // drag a pin onto another to reorder
            col = col.child(
                div()
                    .id(("sb-pin-wrap", i))
                    .on_drag(drag, |d: &PinDrag, _, _, cx| cx.new(|_| d.clone()))
                    .drag_over::<PinDrag>(move |s, d: &PinDrag, _, _| {
                        // moving down inserts after the target, moving up before it
                        if d.ix < i { s.border_b_2().border_color(accent) } else { s.border_t_2().border_color(accent) }
                    })
                    .on_drop(cx.listener(move |this, d: &PinDrag, _, cx| this.move_pin(&d.path, &target_path, cx)))
                    .relative()
                    .child(item)
                    .children(toggle),
            );
            col = col.children(rows);
        }
        if ext_drag {
            col = col.child(
                h_flex()
                    .id("sb-pin-drop")
                    .min_h(px(32.))
                    .px_2()
                    .gap_2()
                    .items_center()
                    .rounded(theme::RADIUS_SM)
                    .border_1()
                    .border_dashed()
                    .border_color(p.divider)
                    .text_sm()
                    .text_color(p.text_tertiary)
                    .child(Icon::new(L::Pin).size(px(16.)).flex_shrink_0())
                    .when(!rail, |d| d.child(t!("Drop here to pin")))
                    .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(drop_bg).border_color(drop_border))
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.pin_dropped(paths, cx))),
            );
        }
        // the user's folder groups, under the pins (`sidebar_groups_on`, off by default)
        let (with_groups, _) = self.append_sidebar_groups(col, &cur, rail, p, cx);
        col = with_groups;
        // The folders visited last (`sidebar_recent`, off by default), in view with the pins. Not on the rail, where
        // they all look alike.
        let recent = cx.global::<crate::settings::Settings>().sidebar_recent;
        if recent > 0 && !rail {
            let list = crate::folder_history::listed(recent, &self.current_pins(cx));
            if list.is_none() {
                cx.spawn(async move |this, cx| {
                    cx.background_spawn(async { crate::folder_history::load() }).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
                .detach();
            }
            let list = list.unwrap_or_default();
            if !list.is_empty() {
                col = col.child(self.sidebar_fold(header(t!("Recent folders")), t!("Recent folders"), "recent", folded("recent"), rail, p, cx));
            }
            let list = if folded("recent") { Vec::new() } else { list };
            for (i, dir) in list.into_iter().enumerate() {
                let loc = Location::Path(dir.clone());
                let active = cur == loc;
                // (nobody pinned these, so the name alone may not say which folder it is)
                let tip: SharedString = dir.to_string_lossy().into_owned().into();
                // no desktop theme names here the way a pin carries them (resolved at load, and
                // reading .directory files per frame is what the pins avoid), so recents keep
                // rfiles' folder glyph while the sidebar icons setting is on
                let item = self.sidebar_item(("sb-recent", i).into(), L::Folder, None, p.accent, rf_core::history::display_name(&dir), loc, active, None, p, cx);
                col = col.child(
                    div()
                        .id(("sb-recent-tip", i))
                        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
                        .child(item),
                );
            }
        }
        let hidden = cx.global::<crate::settings::Settings>().sidebar_hidden.clone();
        let shown = |k: &str| !hidden.iter().any(|h| h == k);
        // Linux: network shares go under Network, with the network locations (Windows keeps
        // mapped drives with the others, as Explorer does)
        let (shares, drives): (Vec<_>, Vec<_>) = drives.into_iter().partition(|d| d.kind == rf_linux::DriveKind::Network);
        let drives = if shown("drives") { drives } else { Vec::new() };
        let devices = if shown("drives") { self.places.read(cx).devices.clone() } else { Vec::new() };
        if !drives.is_empty() || !devices.is_empty() {
            col = col.child(self.sidebar_fold(header(t!("Drives")), t!("Drives"), "drives", folded("drives"), rail, p, cx));
        }
        let (drives, devices) = if folded("drives") { (Vec::new(), Vec::new()) } else { (drives, devices) };
        for (i, d) in drives.into_iter().enumerate() {
            let loc = Location::Path(d.root.clone());
            let active = cur == loc;
            let frac = d.used_fraction();
            let bar = (d.total > 0 && !places::unmounted(&d)).then(|| {
                div()
                    .mt(px(5.))
                    .h(px(2.))
                    .w_full()
                    .rounded_full()
                    .bg(p.pressed)
                    .child(div().h_full().rounded_full().bg(if frac > 0.9 { p.danger } else { p.accent }).w(relative(frac)))
                    .into_any_element()
            });
            let item = self.sidebar_item(("sb-drive", i).into(), places::drive_icon(&d), Some(SideThemed::Named(places::drive_theme(&d))), p.text_secondary, crate::places::drive_name(&d), loc, active, bar, p, cx);
            // a mounted stick, card or disc: an eject button at the row's end ("safely remove")
            let ejectable = !rail && !places::unmounted(&d) && matches!(d.kind, rf_linux::DriveKind::Removable | rf_linux::DriveKind::Optical);
            let root = d.root.clone();
            let toggle = (tree && !places::unmounted(&d)).then(|| self.tree_toggle(&d.root, if ejectable { 28. } else { 4. }, p, cx));
            let mut rows = Vec::new();
            if tree {
                self.tree_rows(&d.root, 1, &cur, &mut rows, p, cx);
            }
            col = col.child(div().relative().child(item).children(toggle).when(ejectable, |row| {
                row.child(
                    div().absolute().right(px(4.)).top_0().bottom_0().flex().items_center().child(
                        div()
                            .id(("sb-eject", i))
                            .size(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(theme::RADIUS_SM)
                            .text_color(p.text_secondary)
                            .hover(|s| s.bg(p.pressed).text_color(p.text))
                            .tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new(t!("Eject")).build(w, cx))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.unmount_drive(root.clone(), true, window, cx);
                            }))
                            .child(Icon::new(L::Eject).size(px(14.))),
                    ),
                )
            }));
            col = col.children(rows);
        }
        // phones and cameras: opening one mounts it through kio-fuse or gvfs, like a network place
        for (i, d) in devices.into_iter().enumerate() {
            let loc = Location::Path(PathBuf::from(&d.url));
            let active = cur == loc;
            col = col.child(self.sidebar_item(("sb-device", i).into(), places::device_icon(&d), Some(SideThemed::Named(places::device_theme(&d))), p.text_secondary, d.name.clone(), loc, active, None, p, cx));
        }
        let cloud = self.places.read(cx).cloud.clone();
        if !cloud.is_empty() && shown("cloud") {
            col = col.child(self.sidebar_fold(header(t!("Cloud and Linux")), t!("Cloud and Linux"), "cloud", folded("cloud"), rail, p, cx));
        }
        if !cloud.is_empty() && shown("cloud") && !folded("cloud") {
            for (i, c) in cloud.into_iter().enumerate() {
                let loc = Location::Path(c.path.clone());
                let active = cur == loc;
                col = col.child(self.sidebar_item(("sb-cloud", i).into(), c.icon, Some(SideThemed::Folder(&c.theme)), p.accent, crate::i18n::td(&c.title), loc, active, None, p, cx));
            }
        }
        let network = self.places.read(cx).network.clone();
        // servers found on the network that aren't a saved location already
        let servers: Vec<_> = self
            .places
            .read(cx)
            .servers
            .iter()
            .filter(|s| !network.iter().any(|(_, t)| t.to_str().is_some_and(|t| t.trim_end_matches('/') == s.url.trim_end_matches('/'))))
            .cloned()
            .collect();
        if (!network.is_empty() || !shares.is_empty() || !servers.is_empty()) && shown("network") {
            col = col.child(self.sidebar_fold(header(t!("Network")), t!("Network"), "network", folded("network"), rail, p, cx));
        }
        if (!network.is_empty() || !shares.is_empty() || !servers.is_empty()) && shown("network") && !folded("network") {
            let offline = self.places.read(cx).offline.clone();
            for (i, d) in shares.into_iter().enumerate() {
                let loc = Location::Path(d.root.clone());
                let active = cur == loc;
                // its server doesn't answer (away from home): dimmed, with a note under the name
                let off = offline.contains_key(&d.root);
                let note = off.then(|| div().text_xs().text_color(p.text_tertiary).child(t!("Offline")).into_any_element());
                let icon_color = if off { p.text_tertiary } else { p.text_secondary };
                col = col.child(self.sidebar_item(("sb-share", i).into(), places::drive_icon(&d), Some(SideThemed::Named(places::drive_theme(&d))), icon_color, crate::places::drive_name(&d), loc, active, note, p, cx));
            }
            for (i, (name, target)) in network.into_iter().enumerate() {
                let loc = Location::Path(target);
                let active = cur == loc;
                col = col.child(self.sidebar_item(("sb-net", i).into(), L::Network, Some(SideThemed::Named(&["folder-remote", "network-workgroup"])), p.text_secondary, name, loc, active, None, p, cx));
            }
            for (i, sv) in servers.into_iter().enumerate() {
                let loc = Location::Path(PathBuf::from(&sv.url));
                let active = cur == loc;
                // the protocol as a small tag at the row's end, on the name's line
                let scheme = sv.url.split_once("://").map_or("", |(s, _)| s).to_ascii_uppercase();
                let item = self.sidebar_item(("sb-server", i).into(), L::Server, Some(SideThemed::Named(&["network-server", "folder-remote"])), p.text_secondary, sv.name, loc, active, None, p, cx);
                col = col.child(div().relative().child(item).when(!rail, |row| {
                    row.child(
                        div()
                            .absolute()
                            .right(px(8.))
                            .top_0()
                            .bottom_0()
                            .flex()
                            .items_center()
                            .child(div().px(px(5.)).rounded(px(4.)).bg(p.sidebar_bg).text_size(px(10.)).text_color(p.text_tertiary).child(scheme)),
                    )
                }));
            }
        }
        // KDE Connect devices, under Network (independent of whether Network is shown)
        col = self.append_kde_connect(col, &cur, rail, p, cx);
        let tag_defs = if shown("tags") { cx.global::<crate::tags::Tags>().0.defs.clone() } else { Vec::new() };
        if !tag_defs.is_empty() {
            col = col.child(self.sidebar_fold(header(t!("Tags")), t!("Tags"), "tags", folded("tags"), rail, p, cx));
        }
        let tag_defs = if folded("tags") { Vec::new() } else { tag_defs };
        for d in tag_defs {
            let loc = Location::Tag(d.id);
            let active = cur == loc;
            col = col.child(self.sidebar_item(
                ("sb-tag", d.id as usize).into(),
                L::Tag,
                // no theme icon here: a tag's colour is the point of it
                None,
                crate::tags::color(d.color),
                crate::i18n::td(&d.name),
                loc,
                active,
                None,
                p,
                cx,
            ));
        }
        col = col.child(div().h_2());
        let trash = self.sidebar_item(
            "sb-recycle".into(),
            L::Trash,
            Some(SideThemed::Named(&["user-trash", "user-trash-full"])),
            p.text_secondary,
            t!("Trash").into(),
            Location::RecycleBin,
            cur == Location::RecycleBin,
            None,
            p,
            cx,
        );
        // files dropped on the Trash go there, as Delete does
        col = col.child(
            div()
                .id("sb-trash-drop")
                .rounded(theme::RADIUS_SM)
                .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(drop_bg).border_1().border_color(drop_border))
                .on_drop(|paths: &ExternalPaths, _, cx| trash_dropped(paths, cx))
                .child(trash),
        );
        let settings = self.sidebar_item(
            "sb-settings".into(),
            L::Settings,
            Some(SideThemed::Named(&["preferences-system", "applications-system"])),
            p.text_secondary,
            t!("Settings").into(),
            Location::Settings,
            cur == Location::Settings,
            None,
            p,
            cx,
        );
        // Files: Settings stays at the bottom of the sidebar, under a divider
        let bars = !self.sidebar_rail && cx.global::<crate::settings::Settings>().show_scrollbar;
        let sb_mode = cx.global::<crate::settings::Settings>().scrollbar_mode();
        v_flex()
            .w(px(if self.sidebar_rail { RAIL_W } else { self.sidebar_w }))
            .h_full()
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(col)
                    // the bar's mode is the Scrollbar behavior setting's (Settings → Layout);
                    // the rail has no list to scroll
                    .when(bars, |d| d.child(Scrollbar::vertical(&sb_scroll).id("sidebar-scrollbar").mode(sb_mode))),
            )
            .child(div().mx_2().h(px(1.)).bg(p.divider))
            .child(div().px_2().py_1().child(settings))
    }

    fn render_statusbar(&mut self, p: &Palette, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let in_folder = {
            let loc = self.active_tab().read(cx).location();
            loc.path().is_some() || matches!(loc, Location::Tag(_))
        };
        let dur_enabled = cx.global::<crate::settings::Settings>().statusbar_media_duration;
        self.active_tab().update(cx, |tab, cx| tab.sync_selection_duration(in_folder && dur_enabled, cx));
        let tab = self.active_tab().read(cx);
        let count = tab.item_count();
        let (sel, sel_size, has_dir) = tab.selection_summary();
        let sel_dur = if dur_enabled { tab.selection_duration() } else { None };
        let loading = tab.loading;
        let ms = tab.load_ms;
        let git = tab.git.clone();
        // Settings → Developer tools → "Open in editor" button
        let ide_button = {
            let prefs = cx.global::<crate::settings::Settings>();
            let show = match prefs.ide_button {
                crate::settings::IdePref::Always => true,
                crate::settings::IdePref::GitRepos => git.is_some(),
                crate::settings::IdePref::Never => false,
            };
            let dir = tab.location().path().map(Path::to_path_buf);
            let ide = prefs.ide_path.clone();
            (show && dir.is_some()).then(|| {
                let dir = dir.unwrap();
                h_flex()
                    .id("open-ide")
                    .h(px(22.))
                    .px_2()
                    .gap_1()
                    .items_center()
                    .rounded(theme::RADIUS_SM)
                    .hover(|s| s.bg(p.hover).text_color(p.text))
                    .tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new(t!("Open folder in editor")).build(w, cx))
                    .child(Icon::new(L::Code).size(px(12.)))
                    .child(t!("Open"))
                    .on_click(move |_, _, _| open_in_ide(dir.clone(), ide.clone()))
            })
        };
        let mut left = h_flex().gap_3();
        if in_folder {
            left = left.child(crate::i18n::items(count));
            if sel == 1 {
                // the lone selection's whole name and size, instead of a count; a long name
                // cuts off with "…" rather than pushing the bar's other parts away
                let name = tab.single_selection_name().unwrap_or_else(|| crate::i18n::items_selected(1));
                let mut s = if has_dir { name } else { format!("{name} · {}", format::size(sel_size)) };
                if let Some(d) = selection_duration_text(sel_dur) {
                    s.push_str(" · ");
                    s.push_str(&d);
                }
                left = left.child(div().text_color(p.text).max_w(px(420.)).overflow_hidden().whitespace_nowrap().text_overflow(crate::theme::ellipsis()).child(s));
            } else if sel > 0 {
                left = left.child(div().text_color(p.text).child(format_selection_status(sel, sel_size, has_dir, sel_dur)));
            } else if let Some((name, size, is_dir)) = tab.hover_summary() {
                // nothing selected: the file under the mouse stands in for it, same treatment
                let s = if is_dir { name } else { format!("{name} · {}", format::size(size)) };
                left = left.child(div().text_color(p.text).max_w(px(420.)).overflow_hidden().whitespace_nowrap().text_overflow(crate::theme::ellipsis()).child(s));
            }
            if loading {
                left = left.child(t!("Loading…"));
            }
            // a compared split tab (Shift+F2): what this pane's marks count, and the way to end the comparison
            if let Some(marks) = tab.compare_marks(cx) {
                left = left.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(Icon::new(L::GitCompareArrows).size(px(12.)))
                        .children(crate::folder_view::compare::summary_chips(&marks.summary, tab.compare_tree_busy(), p))
                        .children(tab.compare_tree_chips(p))
                        .child(
                            div()
                                .id("cmp-end")
                                .p_0p5()
                                .rounded(theme::RADIUS_SM)
                                .cursor_pointer()
                                .hover(|s| s.bg(p.hover).text_color(p.text))
                                .tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new(t!("End the comparison")).build(w, cx))
                                .child(Icon::new(L::X).size(px(12.)))
                                .on_click(|_, window, cx| window.dispatch_action(Box::new(ComparePanes), cx)),
                        ),
                );
            }
            // app launches in flight: "Opening …" until the launcher confirms
            let opening = crate::folder_view::opening_names();
            if !opening.is_empty() {
                // keep frames coming while the chip is up: its content is not entity
                // state, so without this a single dropped refresh would hide it
                window.on_next_frame(|_window, cx| crate::folder_view::refresh_windows(cx));
            }
            if let Some(first) = opening.first() {
                let name = first
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| first.to_string_lossy().to_string());
                let more = opening.len() - 1;
                let text = if more > 0 {
                    format!("{} +{}", t!("Opening {name}…", name = name), more)
                } else {
                    t!("Opening {name}…", name = name)
                };
                left = left.child(div().text_color(p.text_secondary).child(text));
            }
        }
        let perf = cx.global::<crate::settings::Settings>().show_perf_info;
        // the configured status bar buttons (Settings → Toolbars → Status Bar): right-aligned,
        // like everything else on this side
        let status_buttons: Vec<AnyElement> = {
            let items = cx.global::<crate::settings::Settings>().statusbar_items();
            let flags = self.bar_flags(cx);
            let mut v = Vec::new();
            for item in &items {
                if let Some(el) = self.bar_item(item, &flags, p, true, "sb-", false, cx) {
                    v.push(el);
                }
            }
            v
        };
        h_flex()
            .h(px(32.))
            .flex_shrink_0()
            .px_3()
            .items_center()
            .justify_between()
            .border_t_1()
            .border_color(p.divider)
            .text_xs()
            .text_color(p.text_secondary)
            .child(left)
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .children(git.map(|g| {
                        // Files-style git controls: ↑↓ (sync menu) and the branch (branch menu)
                        let view = self.active_tab().downgrade();
                        let (root, ahead, behind) = (g.root.clone(), g.ahead, g.behind);
                        let pill = |id: &'static str| {
                            h_flex()
                                .id(id)
                                .h(px(22.))
                                .px_2()
                                .gap_1()
                                .items_center()
                                .rounded(theme::RADIUS_SM)
                                .hover(|s| s.bg(p.hover).text_color(p.text))
                                .active(|s| s.bg(p.pressed))
                        };
                        let (v1, r1) = (view.clone(), root.clone());
                        let changes = (!g.is_clean()).then(|| {
                            div().text_color(p.text_tertiary).child(format!("{} {}", g.files.len(), t!("changes")))
                        });
                        h_flex()
                            .gap_1()
                            .items_center()
                            .children(changes)
                            .child(
                                pill("git-sync")
                                    .tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new(t!("Pull / Push / Sync")).build(w, cx))
                                    .child(Icon::new(L::ArrowDownUp).size(px(12.)))
                                    .child(format!("{behind} / {ahead}"))
                                    .on_click(move |ev: &ClickEvent, window, cx| {
                                        crate::git_ui::sync_menu(v1.clone(), r1.clone(), ahead, behind, ev.position(), window, cx)
                                    }),
                            )
                            .child(
                                pill("git-branch")
                                    .tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new(t!("Branches")).build(w, cx))
                                    .child(Icon::new(L::GitBranch).size(px(12.)))
                                    .child(g.branch.clone())
                                    .on_click(move |ev: &ClickEvent, window, cx| {
                                        crate::git_ui::branch_menu(view.clone(), root.clone(), ev.position(), window, cx)
                                    }),
                            )
                    }))
                    .children(ide_button)
                    // a newer release (or one installed, waiting for a restart): to Settings → About
                    .children(match crate::about::update_state() {
                        crate::about::UpdateState::Available(r) => Some(format!("rfiles {} available", r.version)),
                        crate::about::UpdateState::Installed(_) => Some("Restart to update".to_string()),
                        _ => None,
                    }
                    .map(|label| {
                        h_flex()
                            .id("update-available")
                            .h(px(22.))
                            .px_2()
                            .gap_1()
                            .items_center()
                            .rounded(theme::RADIUS_SM)
                            .text_color(p.accent)
                            .hover(|s| s.bg(p.hover))
                            .child(Icon::new(L::Download).size(px(12.)))
                            .child(label)
                            .on_click(cx.listener(|this, _, window, cx| {
                                crate::settings_view::open_page(crate::settings_view::Page::About, cx);
                                this.open_settings_tab(window, cx);
                            }))
                    }))
                    .children(status_buttons)
                    .children(ms.filter(|_| in_folder && perf).map(|ms| format!("{ms} ms"))),
            )
    }
}

/// Title bar: width of the leading corner button, tab width range.
const TITLEBAR_LEAD: f32 = 32.;
/// New tab: the "+" box grows to a tab, then the next "+" slides out from behind it.
const TAB_ANIM_MS: u64 = 200;
const PLUS_ANIM_MS: u64 = 160;
/// Dragged files held over a tab this long open it (Explorer uses about the same).
const DRAG_HOVER_MS: u64 = 500;
const TAB_MIN_W: f32 = 72.;
/// A pinned tab: its icon and little else.
const TAB_PINNED_W: f32 = 36.;
const TAB_MAX_W: f32 = 220.;
/// The tab strip's icon: the row icons ask the shell for 32 px and draw them at 16, so the
/// desktop icons come in at the same size. The side panel draws them the same way.
const TAB_ICON_PX: u32 = 32;
/// The side panel: the same 32 px, drawn at 16 (18 on the rail).
const SIDEBAR_ICON_PX: u32 = 32;

/// What a sidebar row is drawn with when Settings → Appearance → "Desktop icons in the side
/// panel" is on: the desktop's own picture for that place.
enum SideThemed<'a> {
    /// A fixed place — the trash, a drive, Settings: its theme names, most specific first.
    Named(&'a [&'static str]),
    /// A pinned or cloud folder: its names, resolved once when the pin was loaded, so drawing
    /// the sidebar reads no files.
    Folder(&'a [String]),
}
const SIDEBAR_MIN: f32 = 160.;
/// The icons-only sidebar, and the width below which a drag collapses to it.
const RAIL_W: f32 = 56.;
const RAIL_SNAP: f32 = 120.;
const SIDEBAR_MAX: f32 = 420.;
const PREVIEW_MIN: f32 = 220.;
const PREVIEW_MAX: f32 = 720.;
/// The narrowest the file list may get before the layout gives the list its room first by
/// hiding the preview, then the sidebar (the adaptive budget; see `preview_room`).
const LIST_MIN: f32 = 380.;

/// The terminal pane's smallest height.
const TERM_MIN: f32 = 90.;

/// A stop of Tab's round (Settings → "tab_focus_cycle").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ring {
    Tabs,
    /// The sidebar's rows (the places, the pins, the folder tree).
    Places,
    Left,
    Right,
}

/// The stop after `here` (`forward`) or before it, round: the tab bar, the sidebar, the left pane, the right pane. The sidebar is
/// skipped when it is not shown (`places`), the right pane in a tab that is not split.
fn next_ring(here: Ring, forward: bool, places: bool, dual: bool) -> Ring {
    let order: Vec<Ring> = [Ring::Tabs, Ring::Places, Ring::Left, Ring::Right]
        .into_iter()
        .filter(|r| match r {
            Ring::Places => places,
            Ring::Right => dual,
            _ => true,
        })
        .collect();
    let n = order.len();
    // (a stop no longer there, a pane closed meanwhile, counts as the list)
    let i = order.iter().position(|r| *r == here).or_else(|| order.iter().position(|r| *r == Ring::Left)).unwrap_or(0);
    order[if forward { (i + 1) % n } else { (i + n - 1) % n }]
}

/// Where the sidebar's ring goes from `cursor` over `n` rows for `key`: Up and Down stop at the ends (as Explorer's navigation pane
/// does), Home and End go there; `None`: not a key that moves it.
fn sidebar_step(cursor: usize, n: usize, key: &str) -> Option<usize> {
    let last = n.checked_sub(1)?;
    let cursor = cursor.min(last);
    Some(match key {
        "up" => cursor.saturating_sub(1),
        "down" => (cursor + 1).min(last),
        "home" => 0,
        "end" => last,
        _ => return None,
    })
}

/// Where the tab bar's ring goes from `cursor` over `n` tabs for `key`, round at the ends; `None`: not a key that moves it.
fn tabbar_step(cursor: usize, n: usize, key: &str) -> Option<usize> {
    let last = n.checked_sub(1)?;
    let cursor = cursor.min(last);
    Some(match key {
        "left" => if cursor == 0 { last } else { cursor - 1 },
        "right" => if cursor == last { 0 } else { cursor + 1 },
        "home" => 0,
        "end" => last,
        _ => return None,
    })
}

/// The status bar's selection summary (`"50 items selected · 4.20 GB · Total duration 1:24:15"`). The media
/// duration shows even with folders in the selection, which leave the byte size out.
fn format_selection_status(sel: usize, sel_size: u64, has_dir: bool, sel_dur: Option<crate::folder_view::SelectionDuration>) -> String {
    let mut s = crate::i18n::items_selected(sel);
    if !has_dir && sel_size > 0 {
        s.push_str(" · ");
        s.push_str(&format::size(sel_size));
    }
    if let Some(d) = selection_duration_text(sel_dur) {
        s.push_str(" · ");
        s.push_str(&d);
    }
    s
}

/// The duration part of the selection status (`Duration 3:45`, or `Total duration 12:03 (4/9)`
/// while the files are still being read), or nothing when the selection holds no media. The
/// status bar shows it after the count — and after the lone selection's name and size too.
fn selection_duration_text(sel_dur: Option<crate::folder_view::SelectionDuration>) -> Option<String> {
    let d = sel_dur?;
    let secs = format::duration_secs_from_100ns(d.total_100ns)?;
    let label = if d.counted == 1 && d.total_media == 1 { t!("Duration") } else { t!("Total duration") };
    let mut out = format!("{label} {}", format::duration(secs));
    if d.loading {
        out.push('…');
        if d.total_media > 1 {
            out.push_str(&format!(" ({}/{})", d.counted.min(d.total_media), d.total_media));
        }
    } else if d.counted < d.total_media {
        out.push_str(&format!(" ({}/{})", d.counted, d.total_media));
    }
    Some(out)
}

#[cfg(test)]
mod selection_status_tests {
    use super::format_selection_status;
    use crate::folder_view::SelectionDuration;
    use crate::t;

    fn dur(secs: u64, counted: usize, total_media: usize, loading: bool) -> Option<SelectionDuration> {
        Some(SelectionDuration { total_100ns: secs * 10_000_000, counted, total_media, loading })
    }

    fn parts(s: &str) -> Vec<&str> {
        s.split(" · ").collect()
    }

    #[test]
    fn size_and_media_duration() {
        // (another test walks through every language)
        let _lock = crate::i18n::test_lock();
        // one clip: count, size, "Duration 3:25"
        let one = format_selection_status(1, 44_354_764, false, dur(205, 1, 1, false));
        let p = parts(&one);
        assert_eq!(p.len(), 3, "{one}");
        assert_eq!(p[2], format!("{} 3:25", t!("Duration")));
        // fifty clips: "Total duration 1:24:15"
        let many = format_selection_status(50, 4_509_715_660, false, dur(5055, 50, 50, false));
        let p = parts(&many);
        assert_eq!(p.len(), 3, "{many}");
        assert!(p[0].contains("50"), "{many}");
        assert_eq!(p[2], format!("{} 1:24:15", t!("Total duration")));
        // two whose length couldn't be told
        let partial = format_selection_status(50, 4_509_715_660, false, dur(5055, 48, 50, false));
        assert_eq!(parts(&partial)[2], format!("{} 1:24:15 (48/50)", t!("Total duration")));
        // a folder in the selection: no size, the duration still
        let mixed = format_selection_status(50, 4_509_715_660, true, dur(5055, 49, 49, false));
        let p = parts(&mixed);
        assert_eq!(p.len(), 2, "{mixed}");
        assert_eq!(p[1], format!("{} 1:24:15", t!("Total duration")));
    }

    #[test]
    fn loading_and_nothing_to_show() {
        // (another test walks through every language)
        let _lock = crate::i18n::test_lock();
        let loading = format_selection_status(3, 10 << 20, false, dur(45, 1, 3, true));
        assert_eq!(parts(&loading)[2], format!("{} 0:45… (1/3)", t!("Total duration")));
        // a single clip loading: no "(1/1)"
        let one = format_selection_status(1, 10 << 20, false, dur(45, 1, 1, true));
        assert_eq!(parts(&one)[2], format!("{} 0:45…", t!("Duration")));
        // no media, or the setting off
        assert_eq!(parts(&format_selection_status(4, 2048, false, None)).len(), 2);
        // nothing known yet
        let zero = format_selection_status(2, 0, true, dur(0, 0, 1, true));
        assert!(!zero.contains(" · "), "{zero}");
    }
}

#[cfg(test)]
mod ring_tests {
    use super::{Ring, next_ring, sidebar_step, tabbar_step};

    #[test]
    fn tab_goes_round_the_tab_bar_the_sidebar_and_both_panes() {
        let fwd = |r| next_ring(r, true, true, true);
        assert_eq!(fwd(Ring::Tabs), Ring::Places);
        assert_eq!(fwd(Ring::Places), Ring::Left);
        assert_eq!(fwd(Ring::Left), Ring::Right);
        assert_eq!(fwd(Ring::Right), Ring::Tabs);
        assert_eq!(next_ring(Ring::Tabs, false, true, true), Ring::Right, "Shift+Tab goes the other way");
        assert_eq!(next_ring(Ring::Left, false, true, true), Ring::Places, "Shift+Tab from the list");
        // what is not there is skipped: no sidebar, no second pane
        assert_eq!(next_ring(Ring::Tabs, true, false, false), Ring::Left);
        assert_eq!(next_ring(Ring::Left, true, false, false), Ring::Tabs);
        assert_eq!(next_ring(Ring::Right, true, true, false), Ring::Tabs, "a pane closed meanwhile: on from where it was");
    }

    #[test]
    fn the_sidebars_ring_stops_at_the_ends() {
        assert_eq!(sidebar_step(0, 5, "up"), Some(0));
        assert_eq!(sidebar_step(0, 5, "down"), Some(1));
        assert_eq!(sidebar_step(4, 5, "down"), Some(4));
        assert_eq!(sidebar_step(2, 5, "home"), Some(0));
        assert_eq!(sidebar_step(2, 5, "end"), Some(4));
        assert_eq!(sidebar_step(9, 5, "up"), Some(3), "a row past the last one (the sidebar got shorter) starts from the last");
        assert_eq!(sidebar_step(0, 0, "down"), None);
        assert_eq!(sidebar_step(0, 5, "left"), None);
    }

    #[test]
    fn the_tab_bars_ring_moves_round_the_tabs() {
        assert_eq!(tabbar_step(1, 4, "left"), Some(0));
        assert_eq!(tabbar_step(0, 4, "left"), Some(3));
        assert_eq!(tabbar_step(3, 4, "right"), Some(0));
        assert_eq!(tabbar_step(2, 4, "home"), Some(0));
        assert_eq!(tabbar_step(0, 4, "end"), Some(3));
        assert_eq!(tabbar_step(9, 4, "left"), Some(2), "a ring past the last tab (one closed) starts from the last");
        assert_eq!(tabbar_step(0, 4, "up"), None);
        assert_eq!(tabbar_step(0, 0, "right"), None);
    }
}

/// The column of tabs at the left: its width when collapsed, and the limits of the width its edge is dragged to.
const VTAB_COLLAPSED_W: f32 = 48.;
const VTAB_MIN_W: f32 = 160.;
const VTAB_MAX_W: f32 = 360.;
/// The height of one row of that column (its tabs and its "+").
const VTAB_ROW_H: f32 = 32.;

/// How wide the column of tabs at the left stands: the narrow strip of icons when collapsed, else the dragged width.
fn vertical_tabs_width(setting: f32, collapsed: bool) -> f32 {
    if collapsed { VTAB_COLLAPSED_W } else { setting.clamp(VTAB_MIN_W, VTAB_MAX_W) }
}

#[cfg(test)]
mod vertical_tabs_tests {
    use super::{vertical_tabs_width, VTAB_COLLAPSED_W, VTAB_MAX_W, VTAB_MIN_W};

    #[test]
    fn the_tabs_column_keeps_the_width_it_was_dragged_to_within_its_limits() {
        assert_eq!(vertical_tabs_width(200.0, false), 200.0);
        assert_eq!(vertical_tabs_width(20.0, false), VTAB_MIN_W);
        assert_eq!(vertical_tabs_width(9999.0, false), VTAB_MAX_W);
        // a collapsed column is the narrow strip whatever width it had
        assert_eq!(vertical_tabs_width(200.0, true), VTAB_COLLAPSED_W);
    }
}

/// Drag payloads for the pane edges.
#[derive(Clone)]
struct ResizeTerminal;
/// The divider between the two panes of a split tab.
#[derive(Clone)]
struct ResizeSplit;
/// The smallest share either pane of a split tab keeps.
const SPLIT_MIN: f32 = 0.15;
#[derive(Clone)]
struct ResizeSidebar;
/// The right edge of the column of tabs at the left.
#[derive(Clone)]
struct ResizeVtabs;
#[derive(Clone)]
struct ResizePreview;

struct ResizeGhost;
impl Render for ResizeGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// A thin invisible strip on a pane edge (`left` = on the pane's left edge) that starts a resize.
/// The tabs (their places in `keys`, ascending) that show what an earlier one shows: the same
/// place in each pane. Of each such group the tab in front (`active`) stays, else the first.
fn duplicate_tabs<K: PartialEq>(keys: &[K], active: usize) -> Vec<usize> {
    let mut gone = Vec::new();
    for (i, k) in keys.iter().enumerate() {
        let keeper = if keys.get(active) == Some(k) { active } else { keys.iter().position(|o| o == k).unwrap_or(i) };
        if i != keeper {
            gone.push(i);
        }
    }
    gone
}

#[cfg(test)]
mod duplicate_tab_tests {
    use super::duplicate_tabs;

    #[test]
    fn of_tabs_that_show_the_same_the_one_in_front_or_the_first_stays() {
        assert_eq!(duplicate_tabs(&["a", "b", "a", "c", "a"], 3), vec![2, 4]);
        assert_eq!(duplicate_tabs(&["a", "b", "a", "c", "a"], 2), vec![0, 4], "the tab in front stays");
        assert!(duplicate_tabs(&["a", "b", "c"], 0).is_empty());
        assert_eq!(duplicate_tabs(&[("a", None), ("a", Some("b")), ("a", None)], 1), vec![2], "a dual tab differs from a single one");
    }
}

fn resize_handle<T: Clone + 'static>(id: &'static str, payload: T, left: bool) -> impl IntoElement {
    div()
        .id(id)
        .absolute()
        .top_0()
        .h_full()
        .w(px(6.))
        .when(left, |d| d.left(px(-3.)))
        // the sidebar's right edge: stay inside it, the content card is painted on top
        .when(!left, |d| d.right_0())
        .cursor_col_resize()
        // the press belongs to the handle alone: it must not also reach the list beneath its
        // overhang and select a row or start a marquee
        .occlude()
        .on_drag(payload, |_, _, _, cx| cx.new(|_| ResizeGhost))
}

/// What a screen reader says for an icon-only button: its tooltip without the key ("Back  (Alt+←)" is "Back"), the same words a
/// sighted user gets on hover.
fn accessible_name(tooltip: &str) -> SharedString {
    tooltip.split("  (").next().unwrap_or_default().trim().to_string().into()
}

/// Toolbar tooltips (with shortcuts).
/// What the address field shows: the folder as its address (Linux: a network folder as its
/// URL, credentials redacted), the search's root, or nothing where there is no path — the
/// toolbar then shows the page's own name.
fn address_text(loc: &Location) -> String {
    // Linux: a network folder as its address (typing it back mounts the same folder)
    match loc {
        Location::Path(p) if crate::settings::address_shows_url() && rf_linux::remote::display_url(p).is_some() => {
            rf_core::history::redact_credentials(&rf_linux::remote::display_url(p).unwrap_or_default())
        }
        Location::Path(p) => p.to_string_lossy().into_owned(),
        Location::Search { root, .. } => root.to_string_lossy().into_owned(),
        _ => String::new(),
    }
}

fn tooltip_text(id: &str) -> &'static str {
    match id {
        "back" => t!("Back  (Alt+←)"),
        "fwd" => t!("Forward  (Alt+→)"),
        "up" => t!("Up one level  (Alt+↑)"),
        "refresh" => t!("Refresh  (F5)"),
        "hidden" => t!("Show/hide hidden items  (Ctrl+H)"),
        "terminal" => t!("Open in terminal"),
        "sort" => t!("Sort and group"),
        "v-details" => t!("Details  (Ctrl+Shift+1)"),
        "v-grid" => t!("Grid  (Ctrl+Shift+2)"),
        "v-cols" => t!("Columns  (Ctrl+Shift+3)"),
        "v-dual" => t!("Dual pane  (Ctrl+Shift+D)"),
        "v-preview" => t!("Preview pane  (Alt+P)"),
        "v-shelf" => t!("Shelf"),
        _ => "",
    }
}

/// Drop onto a sidebar entry / breadcrumb segment: Explorer rules (same volume = move).
/// Opens `dir` in the user's editor (`ide` path, else VS Code's `code` launcher).
pub fn open_in_ide(dir: PathBuf, ide: String) {
    std::thread::spawn(move || {
        let r = if ide.is_empty() {
            rf_linux::sandbox::launch("code").arg(".").current_dir(&dir).spawn()
        } else {
            let mut c = rf_linux::sandbox::launch(&ide);
            c.arg(&dir).spawn()
        };
        if let Err(e) = r {
            log::warn!("open in editor: {e}");
        }
    });
}

/// Files dropped on the Trash in the sidebar: moved to the Trash (they can be restored from
/// there). Items already in the Trash, and things that aren't files on disk, are left alone.
fn trash_dropped(paths: &ExternalPaths, cx: &mut App) {
    let trash = dirs::data_dir().map(|d| d.join("Trash"));
    let items: Vec<PathBuf> = crate::file_drag::take(paths)
        .into_iter()
        .filter(|p| std::fs::symlink_metadata(p).is_ok() && !trash.as_ref().is_some_and(|t| p.starts_with(t)))
        .collect();
    if !items.is_empty() {
        crate::status_center::delete(cx, items, false);
    }
}

pub(crate) fn drop_files(paths: &ExternalPaths, dest: PathBuf, window: &mut Window, cx: &mut App) {
    let sources: Vec<PathBuf> = crate::file_drag::take(paths);
    if sources.is_empty() || rf_linux::dnd::is_invalid_drop(&sources, &dest) {
        return;
    }
    // a right-button drag asks what to do with the files (see FolderView::drop_into)
    if cx.drag_button == Some(MouseButton::Right) {
        crate::file_drag::drop_menu(sources, dest, window, cx);
        return;
    }
    let act = {
        let s = cx.global::<crate::settings::Settings>();
        let m = crate::file_drag::Mods::held();
        // TEMP (drag-debug)
        crate::dbg_log(&format!("drop_files mods ctrl={} shift={} alt={}", m.ctrl, m.shift, m.alt));
        crate::file_drag::action(&sources, &dest, m, s)
    };
    // dropping next to itself: a copy (or a link, or the ask menu) makes something, a move
    // would do nothing — so only that one is refused
    if rf_linux::dnd::same_folder(&sources, &dest) && act == Some(crate::file_drag::Action::Move) {
        return;
    }
    crate::file_drag::perform(cx, sources, dest, act, window);
}



/// "C:\Users\x" → [("C:", C:\), ("Users", C:\Users), ("x", C:\Users\x)]
fn breadcrumbs(path: &Path) -> Vec<(String, Location)> {
    let mut out = Vec::new();
    let mut acc = PathBuf::new();
    #[allow(unused_mut)] // reassigned on Linux only
    let mut comps: Box<dyn Iterator<Item = std::path::Component>> = Box::new(path.components());
    // Linux: a network folder starts at its address ("smb://nas") rather than /run/user/…
    if crate::settings::address_shows_url()
        && let Some((url, root)) = rf_linux::remote::mount_url(path)
        && let Ok(rest) = path.strip_prefix(&root)
    {
        out.push((rf_core::history::redact_credentials(&url), Location::Path(root.clone())));
        acc = root;
        comps = Box::new(rest.components());
    }
    for comp in comps {
        acc.push(comp.as_os_str());
        if matches!(comp, std::path::Component::RootDir) {
            // Unix: no drive before the root, so "/" is a crumb of its own
            if out.is_empty() {
                out.push(("/".to_string(), Location::Path(acc.clone())));
                continue;
            }
            // merge the root separator into the drive crumb
            if let Some(last) = out.last_mut() {
                let (_, loc): &mut (String, Location) = last;
                *loc = Location::Path(acc.clone());
            }
            continue;
        }
        let label = match rf_linux::localized::folder_label(&acc, None) {
            Some(l) => l.to_string(),
            None => rf_core::history::redact_credentials(comp.as_os_str().to_string_lossy().trim_end_matches('\\')),
        };
        out.push((label, Location::Path(acc.clone())));
    }
    out
}

/// The nearest folder that exists at or above a path: for a pasted path that does
/// not exist, the first existing ancestor. `None` when nothing above exists.
pub(crate) fn nearest_existing_folder(p: &Path) -> Option<PathBuf> {
    let mut cur = p.parent()?;
    loop {
        if cur.exists() {
            return Some(cur.to_path_buf());
        }
        cur = cur.parent()?;
    }
}

/// `%20` and friends back to the characters they stand for (file links escape them).
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Text typed into the address field that can only be a search: a name pattern with `*` or `?`
/// ("*jpg", "report?.docx") with no folder and no space in it ("notepad *.txt" stays a command to
/// run, "/home/*.jpg" stays a path, a URL carries its ":"). Enter on such text searches the open
/// folder, as if it had been typed into the search box (upstream rustyfiles issue 5247).
fn is_name_pattern(text: &str) -> bool {
    let t = text.trim();
    !t.is_empty() && t.contains(['*', '?']) && !t.contains(['\\', '/', ':']) && !t.contains(char::is_whitespace)
}

fn parse_location(text: &str) -> Option<Location> {
    let t = text.trim().trim_matches('"');
    if t.is_empty() {
        return None;
    }
    let lower = t.to_lowercase();
    if lower == "home" || lower == "ana sayfa" { // i18n-ok: the Turkish name typed in the address bar
        return Some(Location::Home);
    }
    // a copied file link ("file:///home/tim/a%20b.txt"): the path behind the scheme
    if let Some(rest) = t.strip_prefix("file://") {
        let rest = rest.find('/').map_or("", |i| &rest[i..]);
        return Some(Location::Path(PathBuf::from(percent_decode(rest))));
    }
    // Environment variables like %USERPROFILE%
    let expanded = expand_env(t);
    // Unix: "~" and "~/sub" are the home folder
    let expanded = match expanded.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            dirs::home_dir().map_or(expanded.clone(), |h| format!("{}{rest}", h.display()))
        }
        _ => expanded,
    };
    let mut p = PathBuf::from(&expanded);
    if expanded.starts_with(crate::aliases::PREFIX) {
        // "@name\sub": a folder alias; unknown names fall through as a plain path
        if let Some(r) = crate::aliases::resolve(&expanded) {
            p = PathBuf::from(r);
        }
    }
    if expanded.len() == 2 && expanded.ends_with(':') {
        p = PathBuf::from(format!("{expanded}\\"));
    }
    Some(Location::Path(p))
}

/// Collapse runs of "/" to a single one: the kernel reads `/home//tim///x` as `/home/tim/x`,
/// and the doubles only confuse the suggestions and the display. Two forms keep their slashes
/// as they are: a leading "//" — the UNC way of writing `\\server\share` (see
/// `rf_linux::remote::to_url`) — and a leading "scheme://" (`file://`, `smb://`, …).
/// Backslashes are never touched.
pub(crate) fn tidy_slashes(text: &str) -> String {
    let t = text.trim_start();
    if t.starts_with("//") {
        return text.to_string();
    }
    // a scheme at the very beginning: letters, digits, "+" "-" "." then "://"
    let head = t.split_once(':').map_or("", |(s, _)| s);
    let scheme = !head.is_empty()
        && head
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'-' || b == b'.')
        && t[head.len()..].starts_with("://");
    if scheme {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut slash = false;
    for c in text.chars() {
        if c == '/' {
            if !slash {
                out.push(c);
            }
            slash = true;
        } else {
            slash = false;
            out.push(c);
        }
    }
    out
}

pub(crate) fn expand_env(s: &str) -> String {
    if let Some(r) = crate::aliases::resolve(s) {
        return r;
    }
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('%') {
            let name = &after[..end];
            match std::env::var(name) {
                Ok(v) => out.push_str(&v),
                Err(_) => {
                    out.push('%');
                    out.push_str(name);
                    out.push('%');
                }
            }
            rest = &after[end + 1..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
        }
    }
    out.push_str(rest);
    out
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        {
            static FIRST: std::sync::Once = std::sync::Once::new();
            FIRST.call_once(|| crate::start_mark("first render"));
        }
        // Shortcuts (Ctrl+T, Ctrl+W, …) only reach elements on the focus path: with nothing
        // focused (a window opened from a desktop icon, a closed popup took focus with it) they
        // would do nothing. The current folder takes focus back.
        if window.focused(cx).is_none() && !self.tabs.is_empty() {
            self.focus_active(window, cx);
        }
        let p = Palette::for_window(window);
        // Mica / frame follow the app's theme, not only the system one (re-applied when either
        // changes: GPUI resets it on a system theme switch)
        let prefs = cx.global::<crate::settings::Settings>();
        let right_drag = prefs.dnd_right_drag;
        let (backdrop, tint, bg_image, bg_opacity, show_toolbar, show_statusbar) = (
            prefs.backdrop,
            prefs.tint,
            prefs.background_image.clone(),
            prefs.background_opacity,
            prefs.show_toolbar,
            prefs.show_statusbar,
        );
        // GPUI starts the same drag on the right button when the setting allows it
        cx.right_drag_enabled = right_drag;
        // Home and Settings have nothing to count: no empty strip at the bottom
        let show_statusbar = show_statusbar && !matches!(self.active_tab().read(cx).location(), Location::Home | Location::Settings);
        if self.applied_backdrop != Some(backdrop) {
            self.applied_backdrop = Some(backdrop);
            window.set_background_appearance(backdrop.appearance());
        }
        // background color tint and picture (under everything)
        let mut backdrop_layers: Vec<AnyElement> = Vec::new();
        if let Some(c) = tint {
            let mut h: Hsla = rgb(c).into();
            h.a = if p.dark { 0.22 } else { 0.16 };
            backdrop_layers.push(div().absolute().inset_0().bg(h).into_any_element());
        }
        if let Some(path) = bg_image {
            backdrop_layers.push(
                img(path)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .opacity(bg_opacity.clamp(0.05, 0.6))
                    .into_any_element(),
            );
        }
        let frame_key = (p.dark, window.appearance());
        if self.frame_dark != Some(frame_key) {
            self.frame_dark = Some(frame_key);
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(h) = window.window_handle() {
                if let RawWindowHandle::Win32(w) = h.as_raw() {
                    rf_linux::window::set_dark_mode(w.hwnd.get(), p.dark);
                }
            }
        }
        self.viewport_w = f32::from(window.viewport_size().width);
        // The tabs stand in the column at the left (`vertical_tabs`); the other strip starts at the top of its list when the
        // place changes.
        let vertical_tabs = self.vertical_tabs_shown(cx);
        if self.tabs_vertical != vertical_tabs {
            self.tabs_vertical = vertical_tabs;
            self.tab_scrolled_to = None;
            self.tab_scroll = ScrollHandle::new();
        }
        let vtab_w = if vertical_tabs {
            let s = cx.global::<crate::settings::Settings>();
            vertical_tabs_width(s.vertical_tabs_width, s.vertical_tabs_collapsed)
        } else {
            0.
        };
        // (Settings → "tab_focus_cycle": the tab bar or the sidebar has the keyboard, and the row its keys came to wears a ring)
        let cycle = cx.global::<crate::settings::Settings>().tab_focus_cycle;
        self.tabbar_ring = (cycle && self.tabbar_focus.is_focused(window)).then(|| self.tabbar_cursor.min(self.tabs.len().saturating_sub(1)));
        self.sidebar_kb_ring = (cycle && self.sidebar_focus.is_focused(window)).then_some(self.sidebar_kb);
        let vertical_rail = vertical_tabs.then(|| self.render_vertical_tabs(&p, cx));
        let titlebar = self.render_titlebar(&p, cx);
        let toolbar = self.render_toolbar(&p, window, cx);
        let commandbar = self.render_commandbar(&p, cx);
        let filter_strip = self.render_filter_bar(&p, window, cx);
        // the command bar acts on folder contents: not on Home, Settings, the Recycle Bin…
        let show_commandbar = matches!(self.active_tab().read(cx).location(), Location::Path(_) | Location::Search { .. } | Location::Tag(_));
        // Adaptive layout (as Files does): a narrow window gives the list its room first by
        // hiding the preview, then the sidebar. The settings themselves are not changed.
        let side_w = if self.sidebar_rail { RAIL_W } else { self.sidebar_w };
        let show_sidebar = self.sidebar_open && self.compact.is_none() && self.viewport_w >= side_w + vtab_w + LIST_MIN;
        let room_for_preview = self.viewport_w >= self.preview_w + LIST_MIN + vtab_w + if show_sidebar { side_w } else { 0. };
        let sidebar = show_sidebar.then(|| self.render_sidebar(&p, cx));
        let peek = (show_sidebar && self.sidebar_rail && (self.rail_peek[0] || self.rail_peek[1])).then(|| {
            self.sidebar_rail = false;
            let full = self.render_sidebar(&p, cx);
            self.sidebar_rail = true;
            div()
                .id("rail-peek")
                .absolute()
                .top_0()
                .left_0()
                .h_full()
                .flex()
                .flex_col()
                .w(px(self.sidebar_w))
                .bg(self.rail_peek_bg.unwrap_or(Hsla { a: 1., ..p.content_bg }))
                .border_r_1()
                .border_color(p.border)
                .rounded_r(theme::RADIUS)
                .shadow_lg()
                .on_hover(cx.listener(|this, h: &bool, _, cx| {
                    this.rail_peek[1] = *h;
                    cx.notify();
                }))
                .child(full)
        });
        let status = self.render_statusbar(&p, window, cx);
        // Taskbar title is the active folder's own name: the window manager already labels the
        // app (its .desktop entry / app id), so spelling "rfiles" out again only eats title room.
        let title = self.active_tab().read(cx).title(cx);
        if title != self.last_title {
            window.set_window_title(&title);
            self.last_title = title;
        }
        // Window and taskbar icon follow the active location (the folder icon of the folder, the
        // gear of Settings, …). With Settings → Appearance → "Desktop icons" off the location's
        // own symbol stands in for the theme's names. Remembered whatever the platform answered:
        // a window manager without runtime icon support says no every time, and asking again on
        // every frame would never settle.
        let glyph = self.active_tab().read(cx).tab_icon();
        let themed: Vec<String> = cx
            .global::<crate::settings::Settings>()
            .desktop_icons
            .then(|| self.active_tab().read(cx).theme_icon_names())
            .unwrap_or_default();
        let tint = crate::window_icon::tint(p.accent);
        let key = format!("{}|{tint:06x}", themed.join(","));
        if self.last_icon.as_deref() != Some(key.as_str()) {
            // TEMP (icon-debug)
            crate::dbg_log(&format!(
                "workspace icon: key {} -> {} themed={themed:?}",
                self.last_icon.as_deref().unwrap_or("none"),
                key
            ));
            crate::window_icon::apply(window, &themed, glyph, p.accent);
            self.last_icon = Some(key);
        }
        // Keep the saved session current (so it survives a crash or forced shutdown).
        let session: Vec<String> = self
            .tabs
            .iter()
            .map(|t| session_text(t.left.read(cx).location()))
            .collect();
        let marks = self.marks_now();
        // (a pin or a name given is worth a write too)
        let key: Vec<String> = session.iter().cloned().chain(marks.iter().map(|m| format!("\u{2}{}\u{2}{}\u{2}{}", m.tab, m.pinned, m.name))).collect();
        if key != self.last_session {
            self.last_session = key;
            let active = self.active;
            cx.defer(move |cx| {
                cx.update_global::<crate::settings::Settings, _>(|s, _| {
                    s.session_tabs = session;
                    s.session_active = active;
                    s.session_tab_marks = marks;
                });
                let snapshot = cx.global::<crate::settings::Settings>().clone();
                std::thread::spawn(move || snapshot.save());
            });
        }
        let tab_state = self.tabs[self.active].clone();
        let content: AnyElement = match &tab_state.right {
            None => div().size_full().child(tab_state.left.clone()).into_any_element(),
            Some(right) => {
                let side_by_side = cx.global::<crate::settings::Settings>().dual_pane_vertical;
                let share = self.split;
                let (show_paths, pane_buttons) = {
                    let s = cx.global::<crate::settings::Settings>();
                    (s.dual_pane_paths, s.pane_nav_buttons)
                };
                let pane = |view: Entity<FolderView>, is_right: bool, active: bool, cx: &mut Context<Self>| {
                    // The pane's own folder above it: the address bar shows only the active pane's. Each folder of the path
                    // is a step to click, as in the address bar; a place without a path is its name alone. With
                    // `pane_nav_buttons` the strip also has this pane's own Back and Up (drawn then even with the paths off).
                    let path_strip = (show_paths || pane_buttons).then(|| {
                        let v = view.read(cx);
                        let (can_back, can_up) = (v.can_back(cx), v.location().parent().is_some());
                        let steps = pane_path_steps(v.location().path().filter(|_| show_paths));
                        let title = (show_paths && steps.is_empty()).then(|| v.title(cx));
                        let last = steps.len().saturating_sub(1);
                        let color = if active { p.text } else { p.text_secondary };
                        let nav_button = |id: &'static str, icon: L, enabled: bool, tip: &'static str, go: fn(&mut FolderView, &mut Context<FolderView>), cx: &mut Context<Self>| {
                            let view = view.clone();
                            div()
                                .id((id, usize::from(is_right)))
                                .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(w, cx))
                                .size(px(20.))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(3.))
                                .text_color(if enabled { p.text } else { p.text_tertiary })
                                .when(enabled, |d| {
                                    d.cursor_pointer().hover(|s| s.bg(p.hover)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        cx.stop_propagation();
                                        // the pane the button is on is the one in front from now on
                                        this.set_active_pane(is_right, cx);
                                        view.update(cx, |v, cx| go(v, cx));
                                    }))
                                })
                                .child(Icon::new(icon).size(px(14.)))
                        };
                        let buttons = pane_buttons.then(|| {
                            h_flex()
                                .flex_none()
                                .gap_0p5()
                                .mr_1()
                                .child(nav_button("pane-back", L::ArrowLeft, can_back, t!("Back"), |v, cx| v.back(cx), cx))
                                .child(nav_button("pane-up", L::ArrowUp, can_up, t!("Up"), |v, cx| v.up(cx), cx))
                        });
                        div()
                            .flex_none()
                            .h(px(24.))
                            .px_2()
                            .flex()
                            .items_center()
                            .border_b_1()
                            .border_color(p.divider)
                            .text_xs()
                            .text_color(color)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .children(buttons)
                            .when_some(title, |d, t| d.px_3().text_ellipsis().child(t))
                            .children(steps.into_iter().enumerate().map(|(i, (name, dir))| {
                                let view = view.clone();
                                h_flex()
                                    .flex_none()
                                    .items_center()
                                    .when(i > 0, |d| d.child(div().px_0p5().text_color(p.text_tertiary).child("›")))
                                    .child(
                                        div()
                                            .id(("pane-step", usize::from(is_right) * 4096 + i))
                                            .px_1()
                                            .rounded(px(3.))
                                            .when(i == last, |d| d.font_weight(FontWeight::MEDIUM))
                                            .when(i < last, |d| d.cursor_pointer().hover(|s| s.bg(p.hover)))
                                            .child(name)
                                            .when(i < last, |d| {
                                                d.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                                    this.set_active_pane(is_right, cx);
                                                    view.update(cx, |v, cx| v.go_up_to(Location::Path(dir.clone()), cx));
                                                }))
                                            }),
                                    )
                            }))
                    });
                    let has_strip = path_strip.is_some();
                    div()
                        // the first pane takes its share, the second the rest
                        .when(is_right, |d| d.flex_1())
                        .when(!is_right && side_by_side, |d| d.flex_none().w(relative(share)))
                        .when(!is_right && !side_by_side, |d| d.flex_none().h(relative(share)))
                        .min_w_0()
                        .min_h_0()
                        .when(side_by_side, |d| d.h_full())
                        .when(!side_by_side, |d| d.w_full())
                        .relative()
                        .capture_any_mouse_down(cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                            this.set_active_pane(is_right, cx)
                        }))
                        .when_some(path_strip, |d, strip| d.flex().flex_col().child(strip).child(div().flex_1().min_h_0().child(view.clone())))
                        .when(!has_strip, |d| d.child(view.clone()))
                        .when(active, |d| {
                            d.child(div().absolute().top_0().left_0().right_0().h(px(2.)).bg(p.accent))
                        })
                };
                let left = pane(tab_state.left.clone(), false, !tab_state.right_active, cx);
                let right = pane(right.clone(), true, tab_state.right_active, cx);
                // the divider: a line with a wider strip to drag (a double click halves the room)
                let grab = div()
                    .id("split-divider")
                    .absolute()
                    .when(side_by_side, |d| d.top_0().bottom_0().left(px(-3.)).w(px(7.)).cursor_col_resize())
                    .when(!side_by_side, |d| d.left_0().right_0().top(px(-3.)).h(px(7.)).cursor_row_resize())
                    // the press belongs to the divider alone, not the panes beneath its overhang
                    .occlude()
                    .on_drag(ResizeSplit, |_, _, _, cx| cx.new(|_| ResizeGhost))
                    .on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                        if ev.click_count() == 2 {
                            this.set_split(0.5, cx);
                        }
                    }));
                let line = div().relative().flex_shrink_0().bg(p.divider).when(side_by_side, |d| d.w(px(1.)).h_full()).when(!side_by_side, |d| d.h(px(1.)).w_full()).child(grab);
                let row = if side_by_side { h_flex() } else { v_flex() };
                row.size_full()
                    .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<ResizeSplit>, _, cx| {
                        let b = e.bounds;
                        let share = if side_by_side {
                            f32::from(e.event.position.x - b.left()) / f32::from(b.size.width).max(1.)
                        } else {
                            f32::from(e.event.position.y - b.top()) / f32::from(b.size.height).max(1.)
                        };
                        this.set_split(share, cx);
                    }))
                    .child(left)
                    .child(line)
                    .child(right)
                    .into_any_element()
            }
        };
        // the tab's terminal under the file list (stacked), following its folder while idle
        // (not shown on Settings, which has no folder for it and would overlap the page)
        let on_settings = matches!(tab_state.view().read(cx).location(), Location::Settings);
        let terminal = tab_state.terminal.clone().filter(|_| tab_state.term_open && !on_settings);
        let terminal_full = cx.global::<crate::settings::Settings>().terminal_layout == crate::settings::TerminalLayout::Terminal;
        // the terminal pane itself (header, grid, resize edge); where it sits depends on the layout
        let terminal_pane: Option<AnyElement> = match terminal {
            None => None,
            Some(term) => {
                if let Some(dir) = tab_state.view().read(cx).location().path().map(Path::to_path_buf) {
                    term.update(cx, |t, _| t.follow(&dir));
                }
                let title = Some(term.read(cx).title().to_string()).filter(|t| !t.is_empty()).unwrap_or_else(|| t!("Terminal").to_string());
                let header = h_flex()
                    .h(px(28.))
                    .flex_shrink_0()
                    .px_3()
                    .gap_2()
                    .items_center()
                    .text_xs()
                    .text_color(p.text_secondary)
                    .child(Icon::new(L::SquareTerminal).size(px(13.)))
                    .child(div().flex_1().min_w_0().overflow_hidden().text_overflow(crate::theme::ellipsis()).whitespace_nowrap().child(title))
                    .child(
                        div()
                            .id("terminal-hide")
                            .size(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(theme::RADIUS_SM)
                            .hover(|s| s.bg(p.hover).text_color(p.text))
                            .tooltip(|w, cx| {
                                // the key hint follows the binding set in Settings → Keyboard shortcuts
                                let tip = match crate::keymap_editor::active_keys("ToggleTerminal", cx) {
                                    Some(k) => format!("{}  ({k})", t!("Hide terminal")),
                                    None => t!("Hide terminal").to_string(),
                                };
                                gpui_kit::component::tooltip::Tooltip::new(tip).build(w, cx)
                            })
                            .on_click(cx.listener(|this, _, window, cx| this.toggle_terminal(window, cx)))
                            .child(Icon::new(L::X).size(px(14.))),
                    );
                let tc = crate::terminal_pane::colors(&p, cx.global::<crate::settings::Settings>().terminal_bg);
                Some(
                    v_flex()
                        .id("terminal-pane")
                        .relative()
                        .h(px(self.term_h))
                        .flex_shrink_0()
                        .w_full()
                        .border_t_1()
                        .border_color(p.divider)
                        .child(header)
                        .child(div().flex_1().min_h_0().px_3().pb_2().when_some(tc.paint, |d, c| d.bg(c)).child(term))
                        .child(
                            div()
                                .id("terminal-resize")
                                .absolute()
                                .top(px(-3.))
                                .left_0()
                                .w_full()
                                .h(px(6.))
                                .cursor_row_resize()
                                // the press belongs to the edge alone, not the list beneath it
                                .occlude()
                                .on_drag(ResizeTerminal, |_, _, _, cx| cx.new(|_| ResizeGhost)),
                        )
                        .into_any_element(),
                )
            }
        };
        // In the default layout the terminal stands under the file list, beside the preview sidebar;
        // with the Terminal layout it is held aside for the whole content card, under the sidebar.
        let mut tab_content = content;
        let mut full_terminal: Option<AnyElement> = None;
        if let Some(term) = terminal_pane {
            if terminal_full {
                full_terminal = Some(term);
            } else {
                tab_content = v_flex()
                    .size_full()
                    .on_drag_move(cx.listener(|this, e: &DragMoveEvent<ResizeTerminal>, _, cx| {
                        let h = f32::from(e.bounds.bottom() - e.event.position.y);
                        // the file list keeps some room
                        this.set_terminal_height(h, f32::from(e.bounds.size.height) - 120., cx);
                    }))
                    .child(div().flex_1().min_h_0().w_full().child(tab_content))
                    .child(term)
                    .into_any_element();
            }
        }
        let shelf = self.shelf_open.then(|| {
            div()
                .w(px(260.))
                .flex_shrink_0()
                .h_full()
                .border_l_1()
                .border_color(p.divider)
                .child(self.shelf.clone())
        });
        let pane_shown = self.preview_open && self.compact.is_none() && room_for_preview && self.active_tab().read(cx).location().path().is_some();
        // Hızlı Bakış penceresi uygulamadan açıldıysa odaktaki öğeyi izler (oklar burada çalışır)
        let look_open = crate::folder_view::QUICK_LOOK_OPEN.load(std::sync::atomic::Ordering::Relaxed);
        if look_open && window.is_window_active() {
            if let Some((path, e)) = self.active_tab().read(cx).preview_target() {
                let mut last = LOOK_FOLLOWED.lock().unwrap();
                if last.as_ref() != Some(&path) {
                    *last = Some(path.clone());
                    crate::archive_view::look_send(path, e.size, true);
                }
            }
        }
        // Quick Look follows the focused item (arrow keys keep working underneath)
        let ql_target = self.quick_look.as_ref().and_then(|_| self.active_tab().read(cx).preview_target());
        if self.quick_look.is_some() && ql_target.is_none() {
            self.close_quick_look(cx);
        }
        let quick_look_layer = self.quick_look.clone().map(|ql| {
            ql.update(cx, |pv, cx| pv.set_target(ql_target, cx));
            div()
                .id("quick-look")
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(hsla(0., 0., 0., 0.45))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.close_quick_look(cx)))
                .child(
                    div()
                        .id("quick-look-card")
                        .w(relative(0.8))
                        .h(relative(0.82))
                        .p_4()
                        .rounded(theme::RADIUS)
                        .bg(p.card_bg)
                        .border_1()
                        .border_color(p.border)
                        .shadow_lg()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(ql)
                        .with_animation("ql-in", Animation::new(std::time::Duration::from_millis(140)).with_easing(ease_out_quint()), |el, t| {
                            el.opacity(t)
                        }),
                )
        });
        let preview = if pane_shown {
            let target = self.active_tab().read(cx).preview_target();
            self.preview.update(cx, |pv, cx| pv.set_target(target, cx));
            let pair = self.preview_pair(cx);
            self.preview.update(cx, |pv, cx| pv.set_pair(pair, cx));
            Some(
                div()
                    .w(px(self.preview_w))
                    .flex_shrink_0()
                    .h_full()
                    .relative()
                    .border_l_1()
                    .border_color(p.divider)
                    .child(self.preview.clone())
                    .child(resize_handle("preview-resize", ResizePreview, true)),
            )
        } else {
            None
        };
        // The content card's main row: the file list with the shelf and the preview sidebar.
        let main_row = h_flex()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .relative()
                    // Drop a tab here: it moves into a new window.
                    .drag_over::<TabDrag>(move |s, _, _, _| s.bg(p.selection))
                    .on_drop(cx.listener(|this, d: &TabDrag, window, cx| this.detach_tab(d.ix, window, cx)))
                    .child(tab_content),
            )
            .children(shelf)
            .children(preview);
        // With Settings → Layout → "Preview sidebar and terminal" set to Terminal, the terminal
        // spans the whole width of the card and the preview sidebar ends where it begins.
        let card_body: AnyElement = match full_terminal {
            Some(term) => v_flex()
                .flex_1()
                .min_h_0()
                .on_drag_move(cx.listener(|this, e: &DragMoveEvent<ResizeTerminal>, _, cx| {
                    let h = f32::from(e.bounds.bottom() - e.event.position.y);
                    // the file list keeps some room
                    this.set_terminal_height(h, f32::from(e.bounds.size.height) - 120., cx);
                }))
                .child(main_row)
                .child(term)
                .into_any_element(),
            None => main_row.into_any_element(),
        };

        v_flex()
            .id("workspace")
            .size_full()
            .bg(p.window_bg)
            .text_color(p.text)
            .on_action(cx.listener(|this, _: &GoBack, _, cx| this.with_tab(cx, |v, cx| v.back(cx))))
            // Windows' own dialogs (credentials, reconnect at sign-in); the drive list notices
            // the new / removed drive by itself
            .on_action(cx.listener(|_, _: &MapNetworkDrive, window, _| {
                rf_linux::network::map_drive_dialog(Self::hwnd(window).unwrap_or(0))
            }))
            .on_action(cx.listener(|_, _: &DisconnectNetworkDrive, window, _| {
                rf_linux::network::disconnect_drive_dialog(Self::hwnd(window).unwrap_or(0))
            }))
            .on_action(cx.listener(|this, _: &GoForward, _, cx| this.with_tab(cx, |v, cx| v.forward(cx))))
            .on_action(cx.listener(|this, _: &GoUp, _, cx| this.with_tab(cx, |v, cx| v.up(cx))))
            // Alt+Home: the home folder, as in other Linux file managers
            .on_action(cx.listener(|this, _: &GoHome, window, cx| {
                if let Some(h) = dirs::home_dir() {
                    this.navigate(Location::Path(h), window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &GoOverview, window, cx| this.navigate(Location::Home, window, cx)))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.with_tab(cx, |v, cx| v.refresh(cx))))
            .on_action(cx.listener(|this, _: &ToggleHidden, _, cx| this.with_tab(cx, |v, cx| v.toggle_hidden(cx))))
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.open_tab_beside(Location::Home, None, true, false, window, cx)))
            .on_action(cx.listener(|this, _: &NewWindow, window, cx| {
                // New window at the current folder, offset from this one.
                let loc = this.active_tab().read(cx).location().clone();
                let mut b = window.bounds();
                b.origin.x += px(36.);
                b.origin.y += px(36.);
                cx.defer(move |cx| crate::open_main_window(Some(loc), None, Some(WindowBounds::Windowed(b)), cx));
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                let i = this.active;
                this.close_tab(i, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| {
                let n = this.tabs.len();
                this.activate((this.active + 1) % n, window, cx)
            }))
            .on_action(cx.listener(|this, _: &PrevTab, window, cx| {
                let n = this.tabs.len();
                this.activate((this.active + n - 1) % n, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ReopenClosedTab, window, cx| {
                if let Some(loc) = this.closed.pop() {
                    this.open_tab(loc, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &FocusAddress, window, cx| this.begin_address_edit(window, cx)))
            .on_action(cx.listener(|this, _: &TogglePreview, _, cx| {
                this.toggle_preview(cx);
            }))
            .on_action(cx.listener(|this, _: &DuplicateTab, window, cx| {
                let loc = this.active_tab().read(cx).location().clone();
                this.open_tab_beside(loc, None, true, false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseOtherTabs, window, cx| this.close_other_tabs(window, cx)))
            .on_action(cx.listener(|this, _: &CloseAllTabs, window, cx| this.close_all_tabs(window, cx)))
            .on_action(cx.listener(|this, _: &CloseTabsToRight, window, cx| this.close_tabs_to_side(this.active, true, window, cx)))
            .on_action(cx.listener(|this, _: &CloseTabsToLeft, window, cx| this.close_tabs_to_side(this.active, false, window, cx)))
            .on_action(cx.listener(|this, _: &SplitPaneSideBySide, window, cx| this.split_pane(true, window, cx)))
            .on_action(cx.listener(|this, _: &SplitPaneStacked, window, cx| this.split_pane(false, window, cx)))
            .on_action(cx.listener(|this, _: &CloseActivePane, window, cx| this.close_active_pane(window, cx)))
            .on_action(cx.listener(|_, _: &ToggleTheme, window, cx| {
                use crate::settings::ThemePref;
                let dark = crate::theme::Palette::for_window(window).dark;
                crate::settings::update(cx, |s| s.theme = if dark { ThemePref::Light } else { ThemePref::Dark });
            }))
            .on_action(cx.listener(|this, _: &OpenInIde, _, cx| {
                if let Some(dir) = this.active_tab().read(cx).location().path().map(Path::to_path_buf) {
                    let ide = cx.global::<crate::settings::Settings>().ide_path.clone();
                    open_in_ide(dir, ide);
                }
            }))
            .on_action(cx.listener(|_, _: &ToggleToolbar, _, cx| {
                let v = !cx.global::<crate::settings::Settings>().show_toolbar;
                crate::settings::update(cx, |s| s.show_toolbar = v);
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                let v = !this.sidebar_open;
                crate::settings::update(cx, |s| s.sidebar_open = v);
            }))
            .on_action(cx.listener(|this, _: &ToggleDualPane, window, cx| this.toggle_dual_pane(window, cx)))
            .on_action(cx.listener(|this, _: &ComparePanes, window, cx| this.toggle_compare(window, cx)))
            .on_action(cx.listener(|this, _: &CompareContents, window, cx| this.compare_contents(window, cx)))
            .on_action(cx.listener(|this, _: &SelectCompareDifferences, window, cx| this.select_compare_differences(window, cx)))
            .on_action(cx.listener(|this, _: &CompareSubfolders, window, cx| this.compare_subfolders(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleShelf, _, cx| this.toggle_shelf(cx)))
            .on_action(cx.listener(|_, _: &ToggleFullscreen, window, _| window.toggle_fullscreen()))
            .on_action(cx.listener(|this, _: &ToggleAlwaysOnTop, window, _| this.toggle_always_on_top(window)))
            .on_action(cx.listener(|this, _: &ToggleCompactOverlay, window, cx| this.toggle_compact(window, cx)))
            .on_action(cx.listener(|_, _: &ToggleSingleClick, _, cx| {
                crate::settings::update(cx, |s| s.single_click = next_click_pref(s.single_click));
            }))
            .on_action(cx.listener(|this, _: &GoToFolderAlias, window, cx| {
                // Files: the address box opens with "@" and lists the aliases
                this.begin_address_edit(window, cx);
                this.address.update(cx, |s, cx| s.set_value("@", window, cx));
                this.update_suggestions("@".into(), cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleCommandPalette, window, cx| this.toggle_palette(window, cx)))
            .on_action(cx.listener(|this, _: &QuickJump, window, cx| this.toggle_quick_jump(window, cx)))
            .on_action(cx.listener(|this, _: &GoSettings, window, cx| this.open_settings_tab(window, cx)))
            .on_action(cx.listener(|this, _: &GoRecycleBin, window, cx| this.navigate(Location::RecycleBin, window, cx)))
            // Settings → "tc_keys": F5, F6, F7 and Insert of Total Commander (`ops::tc_keys` sends them only while the list has the
            // keyboard)
            .on_action(cx.listener(|this, _: &TcCopy, window, cx| this.tc_transfer(rf_linux::fileops::Transfer::Copy, window, cx)))
            .on_action(cx.listener(|this, _: &TcMove, window, cx| this.tc_transfer(rf_linux::fileops::Transfer::Move, window, cx)))
            .on_action(cx.listener(|this, _: &TcNewFolder, _, cx| {
                if this.tc_folder_shown(cx) {
                    this.active_tab().clone().update(cx, |v, cx| v.create_new(true, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &TcMark, _, cx| this.active_tab().clone().update(cx, |v, cx| v.mark_and_step(cx))))
            .on_action(cx.listener(|this, _: &TcDelete, window, cx| {
                if this.tc_folder_shown(cx) {
                    this.active_tab().clone().update(cx, |v, cx| v.delete_selected(false, window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &SwitchPane, window, cx| {
                let r = !this.tabs[this.active].right_active;
                this.set_active_pane(r, cx);
                this.focus_active(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ViewDetails, _, cx| this.with_tab(cx, |v, cx| v.set_view_mode(ViewMode::Details, cx))))
            .on_action(cx.listener(|this, _: &ViewGrid, _, cx| this.with_tab(cx, |v, cx| v.set_view_mode(ViewMode::Grid, cx))))
            .on_action(cx.listener(|this, _: &ViewColumns, _, cx| this.with_tab(cx, |v, cx| v.set_view_mode(ViewMode::Columns, cx))))
            .on_action(cx.listener(|this, _: &ViewCards, _, cx| {
                this.with_tab(cx, |v, cx| v.set_layout(ViewMode::Grid, crate::folder_view::GridStyle::Cards, cx))
            }))
            .on_action(cx.listener(|this, _: &ViewList, _, cx| {
                this.with_tab(cx, |v, cx| v.set_layout(ViewMode::Grid, crate::folder_view::GridStyle::List, cx))
            }))
            .on_action(cx.listener(|this, _: &ViewPhotos, _, cx| {
                this.with_tab(cx, |v, cx| v.set_layout(ViewMode::Grid, crate::folder_view::GridStyle::Photos, cx))
            }))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                this.enter_search(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenTerminal, window, cx| {
                if let Some(dir) = this.active_tab().read(cx).location().path().map(Path::to_path_buf) {
                    crate::terminal::open(dir, None, Some(window.window_handle()), cx);
                }
            }))
            // "Run command here": the terminal pane, in this folder
            .on_action(cx.listener(|this, _: &RunCommand, window, cx| this.show_terminal(None, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleTerminal, window, cx| this.toggle_terminal(window, cx)))
            // Shift / Ctrl as GPUI sees them, for drops and menus (Linux; see sys::shift_down);
            // mouse moves carry them too, so a key released outside the window can't stick
            .on_modifiers_changed(|e: &ModifiersChangedEvent, window, cx| {
                crate::sys::note_modifiers(e.modifiers);
                // the ghost's badge follows the keys even when the pointer stands still
                crate::file_drag::refresh(window, cx);
                // the keys are the truth for a drag we do not own, too (see file_drag::relay)
                crate::file_drag::relay_modifiers(cx);
            })
            .on_mouse_move(|e: &MouseMoveEvent, window, cx| {
                crate::sys::note_modifiers(e.modifiers);
                crate::file_drag::forget_stale(cx);
                // the folder under the pointer and the keys answer the ghost's badge; this
                // also puts the fixed drag hand on the first move after a drag starts
                crate::file_drag::refresh(window, cx);
                // a drag over our window reports its motion here: the keys still have to
                // reach the instance that owns it (only a change goes out)
                crate::file_drag::relay_modifiers(cx);
            })
            .relative()
            .children(backdrop_layers)
            .child({
                // The column of tabs stands beside the toolbar and the file list, from the top of the window, as a browser's
                // vertical tabs. With the strip at the top it is the window it always was.
                let content_area = h_flex()
                    .flex_1()
                    .min_h_0()
                    .on_drag_move(cx.listener(|this, e: &DragMoveEvent<ResizePreview>, _, cx| {
                        // the content card ends 8 px (mr_2) before the row's right edge
                        // mr_2 (8 px) + the card's 1 px border
                        let w = f32::from(e.bounds.right() - e.event.position.x) - 9.;
                        this.set_pane_width(false, w, cx);
                    }))
                    .on_drag_move(cx.listener(|this, e: &DragMoveEvent<ResizeSidebar>, _, cx| {
                        let w = f32::from(e.event.position.x - e.bounds.left());
                        this.set_pane_width(true, w, cx);
                    }))
                    .children(sidebar.map(|s| {
                        // a flex column, not a plain block: the sidebar's own height has to be
                        // definite for its overflow_y_scroll to engage — as a block parent the
                        // column grew to its content and long lists were clipped silently
                        div()
                            .id("sidebar-slot")
                            .h_full()
                            .flex()
                            .flex_col()
                            .relative()
                            .flex_shrink_0()
                            .child(s)
                            .child(resize_handle("sidebar-resize", ResizeSidebar, false))
                            // on the rail, hovering opens the full sidebar over the content
                            .on_hover(cx.listener(|this, h: &bool, window, cx| {
                                if this.sidebar_rail && this.rail_peek[0] != *h {
                                    if *h && !this.rail_peek[1] {
                                        // before the sidebar covers it: a column near the rail's
                                        // left edge, clear of the icons
                                        let s = window.scale_factor();
                                        let height = f32::from(window.viewport_size().height);
                                        let at = |v: f32| (v * s) as i32;
                                        this.rail_peek_bg = rf_linux::window::screen_color(crate::look::window::hwnd_of(window), at(3.), at(110.), at(height - 60.))
                                            .map(|[r, g, b]| Hsla::from(gpui_kit::rgb(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b))));
                                    }
                                    this.rail_peek[0] = *h;
                                    cx.notify();
                                }
                            }))
                            // drawn after the list and the preview, so it lies over them
                            .children(peek.map(|d| deferred(d).with_priority(1)))
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .mr_2()
                            .rounded(theme::RADIUS)
                            .bg(p.content_bg)
                            .border_1()
                            .border_color(p.border)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .when(show_commandbar && show_toolbar, |d| d.child(commandbar))
                            .children(filter_strip)
                            .child(card_body)
                            .when(show_statusbar, |d| d.child(status))
                    );
                let right = v_flex().flex_1().min_w_0().min_h_0().child(titlebar).child(toolbar).child(content_area).child(div().h(px(8.)));
                match vertical_rail {
                    Some(rail) => h_flex()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        // (h_flex centers its children; the bars and the file list must take the row's height)
                        .items_stretch()
                        .on_drag_move(cx.listener(|this, e: &DragMoveEvent<ResizeVtabs>, _, cx| {
                            let w = f32::from(e.event.position.x - e.bounds.left());
                            this.set_vertical_tabs_width(w, cx);
                        }))
                        .child(rail)
                        .child(right)
                        .into_any_element(),
                    None => right.into_any_element(),
                }
            })
            // Last children = painted on top.
            .children(crate::status_center::render_flyout(&self.ops, &p, theme::TITLEBAR_H + px(44.), cx))
            .children(quick_look_layer)
            .children(self.palette.clone())
            .children(self.quick_jump.clone())
            .children(crate::fluent_menu::current(window, cx))
            .children(crate::prompt::current(window, cx))
            .children(crate::conflict_dialog::current(window, cx))
            // flyouts and dropdowns, over dialogs
            .children(crate::flyout::current(window, cx))
            .children(crate::select_box::current(window, cx))
            .children(self.bulk.clone().map(|br| {
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(hsla(0., 0., 0., 0.3))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(br)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::{breadcrumbs, is_name_pattern, look_pair, nearest_existing_folder, parse_location, tidy_slashes};
    use rf_core::Location;
    use std::path::{Path, PathBuf};

    #[test]
    fn a_name_pattern_in_the_address_field_is_a_search() {
        // upstream rustyfiles issue 5247
        assert!(is_name_pattern("*jpg"));
        assert!(is_name_pattern(" report?.docx "));
        assert!(!is_name_pattern("notepad *.txt"), "a command with a pattern argument stays a command");
        assert!(!is_name_pattern("Documents"), "a plain name is a place");
        assert!(!is_name_pattern("/home/*.jpg"), "with a folder in it, it stays the path way");
        assert!(!is_name_pattern("https://example.com/?q=1"), "a url is no pattern");
        assert!(!is_name_pattern(""));
    }

    #[test]
    fn pasted_file_links_become_paths() {
        // "Copy link" in file managers and browsers: the scheme and the escapes go away
        assert!(matches!(
            parse_location("file:///home/tim/My%20Docs/notes.txt"),
            Some(Location::Path(p)) if p == Path::new("/home/tim/My Docs/notes.txt")
        ));
        // a host part ("file://localhost/…") is dropped like the empty one
        assert!(matches!(
            parse_location("file://localhost/home/tim/x.txt"),
            Some(Location::Path(p)) if p == Path::new("/home/tim/x.txt")
        ));
        // percent signs that are not escapes survive
        assert!(matches!(
            parse_location("file:///home/tim/100%.txt"),
            Some(Location::Path(p)) if p == Path::new("/home/tim/100%.txt")
        ));
    }

    #[test]
    fn tidy_slashes_collapses_runs_but_keeps_unc_and_urls() {
        // the kernel reads the doubles as single slashes; the address bar agrees
        assert_eq!(tidy_slashes("/home//tim///code"), "/home/tim/code");
        assert_eq!(tidy_slashes("/home/tim/"), "/home/tim/");
        // a leading "//" is the UNC way of writing \\server\share — it keeps its form
        assert_eq!(tidy_slashes("//server//share"), "//server//share");
        assert_eq!(tidy_slashes(r"\\server\share"), r"\\server\share");
        // so does a leading "scheme://"
        assert_eq!(tidy_slashes("file:///home//x"), "file:///home//x");
        assert_eq!(tidy_slashes("smb://nas/media//x"), "smb://nas/media//x");
        // a scheme without "://" is no exception
        assert_eq!(tidy_slashes("file:/home//x"), "file:/home/x");
    }

    #[test]
    fn pasted_paths_correct_to_nearest_folder() {
        let root = std::env::temp_dir().join(format!("rf-addrbar-{}", std::process::id()));
        let sub = root.join("docs");
        std::fs::create_dir_all(&sub).unwrap();
        // a missing path inside a folder corrects to that folder
        let missing = sub.join("nope").join("file.txt");
        assert_eq!(nearest_existing_folder(&missing), Some(sub.clone()));
        // a bare relative name has no existing ancestor to correct to
        assert_eq!(nearest_existing_folder(Path::new("nowhere.txt")), None);
        // an absolute path under a missing root corrects to /
        assert_eq!(nearest_existing_folder(Path::new("/definitely/not/here")), Some(PathBuf::from("/")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn space_compares_two_selected_files_only() {
        let (a, b, c) = (PathBuf::from("/x/a.txt"), PathBuf::from("/x/b.txt"), PathBuf::from("/x/c"));
        let none = |_: &Path| false;
        assert_eq!(look_pair(&[(a.clone(), false), (b.clone(), false)], none), Some((a.clone(), b.clone())));
        // one file, three, or a folder among them: Space previews as before
        assert_eq!(look_pair(&[(a.clone(), false)], none), None);
        assert_eq!(look_pair(&[(a.clone(), false), (b.clone(), false), (c.clone(), false)], none), None);
        assert_eq!(look_pair(&[(a.clone(), false), (c.clone(), true)], none), None);
        // an item inside an archive has no path to open
        assert_eq!(look_pair(&[(a.clone(), false), (b.clone(), false)], |p: &Path| p == b.as_path()), None);
    }

    #[test]
    fn unix_crumbs() {
        let c = breadcrumbs(Path::new("/home/demo"));
        let labels: Vec<_> = c.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(labels, vec!["/", "home", "demo"]);
        assert_eq!(c[0].1, Location::Path(PathBuf::from("/")));
        assert_eq!(c[2].1, Location::Path(PathBuf::from("/home/demo")));
        let home = dirs::home_dir().unwrap();
        assert_eq!(parse_location("~"), Some(Location::Path(home.clone())));
        assert_eq!(parse_location("~/x"), Some(Location::Path(home.join("x"))));
        assert_eq!(parse_location("~user"), Some(Location::Path(PathBuf::from("~user"))));
    }
}

#[cfg(test)]
mod launch_tests {
    use super::{SELECT_PREFIX, parse_launch};
    use rf_core::Location;
    use std::path::PathBuf;

    #[test]
    fn unix_select_messages() {
        let (loc, sel) = parse_launch(&format!("{SELECT_PREFIX}/home/me/Klasör/rapor ü.txt"));
        assert_eq!(loc, Location::Path(PathBuf::from("/home/me/Klasör")));
        assert_eq!(sel.as_deref(), Some("rapor ü.txt"));
        assert_eq!(parse_launch("/usr/share"), (Location::Path(PathBuf::from("/usr/share")), None));
        assert_eq!(parse_launch("  "), (Location::Home, None));
        // the desktop's Trash link (KIO's `trash:` URL) lands on the Trash page
        assert_eq!(parse_launch("trash:/"), (Location::RecycleBin, None));
    }

    #[test]
    fn session_tabs_come_back_as_they_were() {
        for loc in [Location::Path(PathBuf::from("/home/özer/Belgeler")), Location::RecycleBin] {
            assert_eq!(parse_launch(&super::session_text(&loc)).0, loc);
        }
        // places a session can't keep come back as Home
        assert_eq!(super::session_text(&Location::Settings), "");
    }
}

#[cfg(test)]
mod pinned_tab_tests {
    use super::{beside_slot, drag_destination, marks_to_restore, others_to_close, pin_destination, side_to_close, tab_marks};
    use crate::settings::{SessionTabMark, Settings};

    /// Applies what `set_tab_pinned` does to a list of flags.
    fn flip(flags: &[bool], ix: usize) -> Vec<bool> {
        let to = pin_destination(flags, ix);
        let mut v = flags.to_vec();
        let was = v.remove(ix);
        v.insert(to, !was);
        v
    }

    #[test]
    fn pinning_a_tab_puts_it_behind_the_other_pinned_ones() {
        assert_eq!(pin_destination(&[true, true, false, false, false], 3), 2);
        assert_eq!(flip(&[true, true, false, false, false], 3), vec![true, true, true, false, false]);
        assert_eq!(pin_destination(&[false, false, false], 2), 0, "the first pinned tab goes to the left end");
    }

    #[test]
    fn unpinning_a_tab_puts_it_in_front_of_the_unpinned_ones() {
        assert_eq!(pin_destination(&[true, true, true, false], 0), 2);
        assert_eq!(flip(&[true, true, true, false], 0), vec![true, true, false, false]);
        assert_eq!(pin_destination(&[true, false, false], 0), 0);
    }

    #[test]
    fn a_dragged_tab_cannot_cross_the_pinned_line() {
        let f = [true, true, false, false, false];
        assert_eq!(drag_destination(&f, 3, 0), 2, "an unpinned tab dropped among pinned ones lands in front of the unpinned");
        assert_eq!(drag_destination(&f, 3, 4), 4);
        assert_eq!(drag_destination(&f, 0, 4), 1, "a pinned tab stays among the pinned");
        assert_eq!(drag_destination(&f, 1, 0), 0);
        assert_eq!(drag_destination(&[false, false, false], 0, 2), 2, "no pinned tab, no limit");
        assert_eq!(drag_destination(&[true, true], 1, 0), 0, "only pinned tabs");
    }

    #[test]
    fn a_tab_opened_beside_the_current_one_keeps_the_order_it_was_opened_in() {
        let none = [None::<u32>; 4];
        assert_eq!(beside_slot(&[false; 4], &none, 1, &7), 2);
        assert_eq!(beside_slot(&[false; 4], &none, 3, &7), 4, "the last tab: at the end");
        // two opened from tab 7 (at 1) and not looked at yet: the third goes after them
        assert_eq!(beside_slot(&[false; 5], &[None, None, Some(7), Some(7), None], 1, &7), 4);
        assert_eq!(beside_slot(&[false; 5], &[None, None, None, Some(7), None], 1, &7), 2, "the first one was looked at");
        assert_eq!(beside_slot(&[false; 4], &[None, None, Some(8), None], 1, &7), 2, "opened from another tab");
        assert_eq!(beside_slot(&[true, true, true, false], &none, 0, &7), 3, "after the pinned tabs");
    }

    #[test]
    fn close_others_and_close_to_the_side_leave_pinned_tabs() {
        let f = [true, false, false, true, false];
        assert_eq!(others_to_close(&f, 2), vec![1, 4]);
        assert_eq!(others_to_close(&f, 0), vec![1, 2, 4]);
        assert_eq!(side_to_close(&f, 1, true), vec![2, 4]);
        assert_eq!(side_to_close(&f, 4, false), vec![1, 2]);
        assert!(side_to_close(&[true, true, false], 2, false).is_empty());
        assert!(others_to_close(&[true, false], 1).is_empty());
    }

    #[test]
    fn marks_round_trip_and_a_pin_behind_an_unpinned_tab_is_dropped() {
        let tabs = vec![(true, Some("Work".to_string())), (true, None), (false, Some("Misc".to_string())), (false, None)];
        let marks = tab_marks(&tabs);
        assert_eq!(marks.len(), 3, "a tab with neither mark is not written");
        assert_eq!(marks_to_restore(&marks, 4), tabs);
        let odd = [
            SessionTabMark { tab: 0, pinned: false, name: String::new() },
            SessionTabMark { tab: 1, pinned: true, name: "  ".into() },
            SessionTabMark { tab: 9, pinned: true, name: "gone".into() },
        ];
        assert_eq!(marks_to_restore(&odd, 3), vec![(false, None); 3]);
    }

    #[test]
    fn a_settings_file_from_before_pinned_tabs_still_loads() {
        let old: Settings = toml::from_str("session_tabs = [\"/home\"]\nsession_active = 0\n").unwrap();
        assert!(old.session_tab_marks.is_empty());
        let part: Settings = toml::from_str("[[session_tab_marks]]\ntab = 1\npinned = true\n").unwrap();
        assert_eq!(part.session_tab_marks, [SessionTabMark { tab: 1, pinned: true, name: String::new() }]);
        let marks = vec![SessionTabMark { tab: 0, pinned: true, name: "Work".into() }, SessionTabMark { tab: 3, pinned: false, name: "Misc".into() }];
        let s = Settings { session_tab_marks: marks.clone(), ..Default::default() };
        let back: Settings = toml::from_str(&toml::to_string_pretty(&s).unwrap()).unwrap();
        assert_eq!(back.session_tab_marks, marks);
    }
}

/// The steps of a pane's path strip, root first: each folder with where a click on it goes. A deep path keeps its
/// root and its last three folders; the ones between fold into "…", which goes to the last of them (the strip is a
/// pane wide, and its end, the folder shown, must not be the part cut off).
fn pane_path_steps(path: Option<&Path>) -> Vec<(String, PathBuf)> {
    let Some(path) = path else { return Vec::new() };
    let mut steps: Vec<(String, PathBuf)> = path.ancestors().map(|a| (rf_core::history::display_name(a), a.to_path_buf())).collect();
    steps.reverse();
    if steps.len() > 5 {
        let n = steps.len();
        let mut kept = vec![steps[0].clone(), ("…".to_string(), steps[n - 4].1.clone())];
        kept.extend(steps[n - 3..].iter().cloned());
        kept
    } else {
        steps
    }
}

#[cfg(test)]
mod pane_path_tests {
    use super::pane_path_steps;
    use std::path::{Path, PathBuf};

    #[test]
    fn a_short_path_has_every_folder_as_a_step() {
        let steps = pane_path_steps(Some(Path::new("/home/me/docs")));
        let dirs: Vec<PathBuf> = steps.iter().map(|s| s.1.clone()).collect();
        assert_eq!(dirs, ["/", "/home", "/home/me", "/home/me/docs"].map(PathBuf::from));
    }

    #[test]
    fn a_deep_path_folds_its_middle_into_one_step() {
        let steps = pane_path_steps(Some(Path::new("/a/b/c/d/e/f")));
        assert_eq!(steps.len(), 5);
        assert_eq!(steps[0].1, PathBuf::from("/"));
        assert_eq!(steps[1], ("…".to_string(), PathBuf::from("/a/b/c")));
        assert_eq!(steps[4].1, PathBuf::from("/a/b/c/d/e/f"));
    }

    #[test]
    fn a_place_without_a_path_has_no_steps() {
        assert!(pane_path_steps(None).is_empty());
    }
}

/// Whether switching dual pane off closes the left pane (the right one stays in its place) rather than the right one.
fn closes_left(pref: crate::settings::DualPaneClose, right_active: bool) -> bool {
    use crate::settings::DualPaneClose as C;
    match pref {
        C::Right => false,
        C::Left => true,
        C::Inactive => right_active,
    }
}

#[cfg(test)]
mod dual_close_tests {
    use super::closes_left;
    use crate::settings::DualPaneClose as C;

    #[test]
    fn the_pane_that_closes_follows_the_setting() {
        assert!(!closes_left(C::Right, true));
        assert!(closes_left(C::Left, false));
        // the one not in use goes: with the right pane in front, the left one closes
        assert!(closes_left(C::Inactive, true));
        assert!(!closes_left(C::Inactive, false));
    }

    #[test]
    fn older_settings_keep_closing_the_right_pane() {
        assert_eq!(crate::settings::Settings::default().dual_pane_close, C::Right);
    }
}

/// Switches between double-click (`Never`) and single-click (`Always`) opening, for the command and its shortcut.
fn next_click_pref(now: crate::settings::ClickPref) -> crate::settings::ClickPref {
    use crate::settings::ClickPref as C;
    match now {
        C::Never => C::Always,
        C::Folders | C::Always => C::Never,
    }
}

#[cfg(test)]
mod single_click_tests {
    #[test]
    fn toggle_single_click_switches_between_never_and_always() {
        use crate::settings::ClickPref;
        assert_eq!(super::next_click_pref(ClickPref::Never), ClickPref::Always);
        assert_eq!(super::next_click_pref(ClickPref::Always), ClickPref::Never);
        assert_eq!(super::next_click_pref(ClickPref::Folders), ClickPref::Never);
    }
}

#[cfg(test)]
mod accessible_name_tests {
    use super::accessible_name;

    #[test]
    fn drops_the_key_from_a_tooltip() {
        assert_eq!(accessible_name("Back  (Alt+←)").as_ref(), "Back");
        assert_eq!(accessible_name("New folder").as_ref(), "New folder");
        assert_eq!(accessible_name("").as_ref(), "");
    }
}
