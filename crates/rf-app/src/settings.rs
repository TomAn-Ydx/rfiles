//! Persistent user settings (%APPDATA%\rfiles\settings.toml) as a GPUI global.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};

use gpui_kit::component::scroll::ScrollbarMode;
use gpui_kit::*;
use serde::{Deserialize, Serialize};

use crate::i18n::Lang;

/// The ellipsis position, mirrored outside the global Settings so code that builds elements
/// without an App around — menu rows, list cells — can ask too. Kept in step by `load` and
/// `update`, the only paths that ever write the setting. 0 = End, 1 = Middle (the default).
static ELLIPSIS: AtomicU8 = AtomicU8::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemePref {
    #[default]
    System,
    Light,
    Dark,
}

/// The integrated terminal's screen colours (Settings → Appearance → "Terminal background"):
/// follow the app's theme, or a fixed dark, light, or retro CRT green / orange screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TerminalBg {
    /// Follows the app's theme (the content card's background and text), as the rest of the window does.
    #[default]
    System,
    Dark,
    Light,
    /// Retro CRT green: green phosphor text on a dark green-black screen.
    Green,
    /// Retro CRT orange (amber): amber phosphor text on a dark amber-black screen.
    Orange,
}

/// Which panel reaches the bottom-right corner when the preview sidebar and the terminal are both
/// shown (Settings → Layout → "Preview sidebar and terminal").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TerminalLayout {
    /// The preview sidebar runs down to the bottom of the window; the terminal sits under the file
    /// list, ending where the sidebar begins (the default).
    #[default]
    Preview,
    /// The terminal spans the full width to the right edge; the preview sidebar ends where the
    /// terminal begins vertically.
    Terminal,
}

/// Which pane goes when dual pane is switched off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DualPaneClose {
    /// The right (or lower) pane, as always.
    #[default]
    Right,
    Left,
    /// The pane that is not in use: the one with the focus stays.
    Inactive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DefaultView {
    Details,
    Grid,
    Columns,
    /// Picks per folder, like Explorer's folder types: mostly pictures/videos → grid, Pictures
    /// and Videos → grid, Downloads → newest first in date groups, otherwise details.
    #[default]
    Adaptive,
}

/// How the scrollbars behave (Settings → Layout → Scrollbar behavior).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ScrollbarBehavior {
    /// The bar is there whenever the surface overflows, and away when it fits.
    #[default]
    Always,
    /// The bar appears while scrolling the surface and fades out after idle.
    AutoHide,
}

/// How drives are named in the sidebar and on the home page (Linux: there are no drive letters).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DriveNames {
    /// The file system's label, else the share and server, else the mount point's folder.
    #[default]
    Auto,
    /// The whole mount point: "/mnt/media".
    MountPoint,
    /// The mount point's last folder: "media".
    Folder,
    /// The device or share: "nvme0n1p2", "//10.0.0.9/media".
    Device,
}

/// Checking copies after they are written (our engine).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CopyVerify {
    #[default]
    Off,
    /// Size and modification time.
    Quick,
    /// Every byte, read back from the disk.
    Full,
}

impl CopyVerify {
    pub fn engine(self) -> rf_linux::fastcopy::Verify {
        match self {
            CopyVerify::Off => rf_linux::fastcopy::Verify::Off,
            CopyVerify::Quick => rf_linux::fastcopy::Verify::Quick,
            CopyVerify::Full => rf_linux::fastcopy::Verify::Full,
        }
    }
}

/// The date choice of older versions (before the pattern field), read once by `migrate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DatePref {
    /// "5 dakika önce" for recent items.
    #[default]
    Application,
    System,
    Universal,
    /// "05/11/2026 13:45"
    DayMonthYear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum StartupPref {
    /// Reopen last session's tabs.
    #[default]
    Continue,
    /// One Home tab.
    NewTab,
    /// The folders in `startup_pages`.
    Pages,
}

/// Settings → Appearance → Animations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AnimPref {
    /// Follow Windows (Settings → Accessibility → Visual effects → Animation effects).
    #[default]
    System,
    On,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BackdropPref {
    /// Like Explorer: a quiet desktop tint.
    Mica,
    /// Files' default: a more colorful variant of Mica.
    MicaAlt,
    Acrylic,
    /// Plain window colour, nothing shows through. The default: a window is readable
    /// before anyone has made a choice; translucency is something the user asks for.
    #[default]
    Solid,
}

/// Settings → Files and folders → "Disk format": whose drives get a "Format…" entry in their
/// context menu. Formatting erases a device, so it stays off until the user asks for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DiskFormat {
    /// No "Format…" entry anywhere.
    #[default]
    Disabled,
    /// USB sticks, SD cards and other removable storage.
    UsbOnly,
}

/// Settings → Scrolling → "Scrolling speed": how far one turn of the wheel (or one swipe on a
/// touchpad) moves the lists. The adjuster has one stop per variant; `Normal` is what the system
/// does without us.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ScrollSpeed {
    /// A little less than usual.
    Slow,
    /// What the system does.
    #[default]
    Normal,
    /// Two and a half times as much.
    Fast,
    /// About four times as much.
    Faster,
}

impl ScrollSpeed {
    /// The stops of the adjuster, slowest first.
    pub const ALL: [ScrollSpeed; 4] = [ScrollSpeed::Slow, ScrollSpeed::Normal, ScrollSpeed::Fast, ScrollSpeed::Faster];

    /// The multiplier handed to the platform layer (`1.0` leaves the scroll untouched).
    pub fn multiplier(self) -> f32 {
        match self {
            ScrollSpeed::Slow => 0.7,
            ScrollSpeed::Normal => 1.0,
            ScrollSpeed::Fast => 2.6,
            ScrollSpeed::Faster => 3.9,
        }
    }
}

/// The picker's own toolbar state — the Open dialog's sort, group, layout and expandable
/// folders, kept apart from the browser's: a change in one never reaches the other.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PickerPrefs {
    pub view_mode: crate::folder_view::ViewMode,
    pub grid_style: crate::folder_view::GridStyle,
    pub sort: rf_core::SortSpec,
    pub group: crate::folder_view::GroupBy,
    pub expand_folders: bool,
}

impl Default for PickerPrefs {
    fn default() -> Self {
        Self {
            view_mode: crate::folder_view::ViewMode::Details,
            grid_style: crate::folder_view::GridStyle::default(),
            sort: rf_core::SortSpec::default(),
            group: crate::folder_view::GroupBy::None,
            expand_folders: true,
        }
    }
}

impl BackdropPref {
    /// The window material for this setting (shared by the main and the Properties window).
    pub fn appearance(self) -> gpui_kit::WindowBackgroundAppearance {
        use gpui_kit::WindowBackgroundAppearance as W;
        match self {
            BackdropPref::Mica => W::MicaBackdrop,
            BackdropPref::MicaAlt => W::MicaAltBackdrop,
            BackdropPref::Acrylic => W::Blurred,
            // opaque surface painted by the palette; keep Mica under it so a switch back is instant
            BackdropPref::Solid => W::MicaBackdrop,
        }
    }
}

/// Hızlı Bakış penceresinin arka planı.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LookBackdrop {
    #[default]
    Mica,
    Acrylic,
    Tabbed,
    /// Düz renk (tema rengi ya da `look_backdrop_color`).
    None,
}

/// Hızlı Bakış resim görüntüleyicisinin zemini.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LookImageTheme {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DeletePref {
    Always,
    /// Only for permanent deletes (the Recycle Bin can undo the rest) — Explorer's behaviour.
    #[default]
    PermanentOnly,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ClickPref {
    #[default]
    Never,
    Folders,
    Always,
}

/// What a drop does (Settings → Drag and drop): copy, move, a symbolic link, ask with the
/// drop menu, or (for the modifier keys only) leave the drop alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DndAction {
    #[default]
    Copy,
    Move,
    /// A symbolic link (as Dolphin's and Nautilus' Ctrl+Shift).
    Link,
    /// Ask: the drop menu (Copy here / Move here / Create link / Cancel).
    Ask,
    /// Only for the modifier keys: this modifier changes nothing.
    Off,
}

fn dnd_same_drive() -> DndAction {
    DndAction::Move
}
fn dnd_other_drive() -> DndAction {
    DndAction::Copy
}
fn dnd_copy() -> DndAction {
    DndAction::Copy
}
fn dnd_move() -> DndAction {
    DndAction::Move
}
fn dnd_link() -> DndAction {
    DndAction::Link
}
fn dnd_right() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum IdePref {
    #[default]
    GitRepos,
    Always,
    Never,
}

/// Where the "…" of a too-long text falls (Settings → Appearance → Ellipsis): every
/// truncated text in the app — file names, paths, menu entries — cuts this way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum EllipsisPos {
    /// "long fi…name.rs": the head and the tail both stay — good for file names, where the
    /// extension says as much as the start.
    #[default]
    Middle,
    /// "long file…": only the head stays, as text usually cuts.
    End,
}

/// Which of our own entries the context menu shows (Settings → General → Context menu).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MenuPrefs {
    pub open_in_new_tab: bool,
    pub open_in_new_window: bool,
    pub copy_path: bool,
    pub pin: bool,
    pub compress: bool,
    /// "Convert": pictures, documents, tables and audio into another format, next to the originals (the converter).
    pub convert: bool,
    pub tags: bool,
    pub shelf: bool,
    pub terminal: bool,
    /// "Move to a folder": the selection into one of this folder's own folders, a new one or any
    /// other. Off by default, as a new row of the item menu is.
    pub move_to: bool,
    /// Shell extensions under "Show more options" (off = listed at the bottom of the menu).
    pub shell_submenu: bool,
    // The rest of the menu, one switch each (Settings → General → Context menu). All on.
    /// "Open in other pane", "Copy/Move to other pane" (dual pane only)
    pub other_pane: bool,
    /// "Mount" for a disk image
    pub mount: bool,
    /// "Open file location" for a search result
    pub open_file_location: bool,
    /// "Show target" for a symbolic link: opens the target's folder with the target selected
    pub show_target: bool,
    /// "Create link" (and "Paste as link" on the background)
    pub create_link: bool,
    pub duplicate: bool,
    pub new_folder_with_selection: bool,
    /// "Show disk usage" (selection and background)
    pub disk_usage: bool,
    /// "Add / edit alias"
    pub alias: bool,
    /// "Leave out of the search index"
    pub index_excluded: bool,
    /// "Rotate left / right" for images
    pub rotate: bool,
    /// "Set as desktop background"
    pub wallpaper: bool,
    /// "Install font"
    pub font: bool,
    /// "Change case" submenu
    pub change_case: bool,
    /// "Select the same type"
    pub select_same_type: bool,
    /// "Bulk rename…"
    pub bulk_rename: bool,
    /// "Open with" submenu (shell)
    pub open_with: bool,
    /// "Actions" submenu (service menus)
    pub actions: bool,
    /// Background: "Layout", "Sort", "Group by" submenus
    pub layout_menu: bool,
    pub sort_menu: bool,
    pub group_menu: bool,
    /// Background: "Paste as link"
    pub paste_link: bool,
    /// Background: "Run command here…"
    pub run_command: bool,
    /// Background: "Git" submenu
    pub git: bool,
    /// Background: "Show hidden items"
    pub show_hidden: bool,
    /// Drive menu: "Eject"
    pub eject: bool,
    /// Drive menu: "Unmount"
    pub unmount: bool,
    /// Drive menu: "Open in Disks / Partition Manager / GParted"
    pub disk_tools: bool,
}

impl Default for MenuPrefs {
    fn default() -> Self {
        Self {
            open_in_new_tab: true,
            open_in_new_window: true,
            copy_path: true,
            pin: true,
            compress: true,
            convert: true,
            tags: true,
            shelf: true,
            terminal: true,
            move_to: false,
            shell_submenu: true,
            other_pane: true,
            mount: true,
            open_file_location: true,
            show_target: true,
            create_link: true,
            duplicate: true,
            new_folder_with_selection: true,
            disk_usage: true,
            alias: true,
            index_excluded: true,
            rotate: true,
            wallpaper: true,
            font: true,
            change_case: true,
            select_same_type: true,
            bulk_rename: true,
            open_with: true,
            actions: true,
            layout_menu: true,
            sort_menu: true,
            group_menu: true,
            paste_link: true,
            run_command: true,
            git: true,
            show_hidden: true,
            eject: true,
            unmount: true,
            disk_tools: true,
        }
    }
}

/// Details-view columns that can be hidden (name is always shown).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColumnPrefs {
    /// The order of the columns after Name, by name (`size`, `type`…), as their headers were
    /// dragged; columns it doesn't name keep their default place.
    pub order: Vec<String>,
    pub modified: bool,
    pub created: bool,
    pub kind: bool,
    pub size: bool,
    /// Width (px) of the Name column; dragged on its header's right edge.
    pub name_width: u16,
    /// Widths (px) of modified, created, type, size; dragged in the header.
    pub widths: [u16; 4],
    /// Files' "File tag", "Git status" and "Sync status" columns. Git shows only inside a
    /// repository, sync only in folders with cloud files.
    pub tags: bool,
    pub git: bool,
    pub sync: bool,
    /// Widths of tags, git, sync.
    pub extra_widths: [u16; 3],
    /// Files' commit columns (inside a repository): last commit message, author, date, hash.
    pub git_message: bool,
    pub git_author: bool,
    pub git_date: bool,
    pub git_hash: bool,
    pub git_widths: [u16; 4],
    /// Owner, group and permissions (`rwxr-xr-x`).
    pub owner: bool,
    pub group: bool,
    pub permissions: bool,
    pub unix_widths: [u16; 3],
}

impl Default for ColumnPrefs {
    fn default() -> Self {
        Self {
            order: Vec::new(),
            modified: true,
            created: false,
            kind: true,
            size: true,
            name_width: 180,
            widths: [150, 150, 150, 100],
            tags: true,
            git: true,
            sync: true,
            extra_widths: [130, 120, 150],
            git_message: false,
            git_author: false,
            git_date: false,
            git_hash: false,
            git_widths: [240, 130, 140, 90],
            owner: false,
            group: false,
            permissions: false,
            unix_widths: [110, 110, 100],
        }
    }
}

/// Where the quick search's "search the web" row sends the query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum WebSearch {
    #[default]
    Google,
    Bing,
    DuckDuckGo,
    Yandex,
}

/// Which buttons the navigation row shows. Shortcuts and commands work regardless. Only the
/// search box is still a toggle of its own; the four buttons moved to Settings → Toolbars →
/// Address Bar, where they are dragged around — the fields stay so older files migrate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddressBarButtons {
    /// Legacy: the command palette button, now one of `addrbar`'s.
    pub command_palette: bool,
    pub search: bool,
    /// Legacy: the hidden items button, now one of `addrbar`'s.
    pub hidden_items: bool,
    /// Legacy: the split view button, now one of `addrbar`'s.
    pub split_view: bool,
    /// Legacy: the swap panes button, now one of `addrbar`'s.
    pub swap_panes: bool,
}

impl Default for AddressBarButtons {
    fn default() -> Self {
        Self { command_palette: true, search: true, hidden_items: false, split_view: false, swap_panes: false }
    }
}

/// A tab of the saved session that is pinned or has a name of its own. Kept apart from
/// `session_tabs` (a list of places) so a settings file from before tabs could be pinned or named
/// still loads: it simply has none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionTabMark {
    /// The tab it belongs to: an index into `session_tabs`.
    pub tab: usize,
    pub pinned: bool,
    /// The name the user gave the tab ("" = none, the folder's name shows).
    pub name: String,
}

/// A group of folders in the sidebar (`Settings::sidebar_groups`): its name, its folders in the user's order, and whether it is folded
/// shut with a click on its heading. Groups are told apart by their names, which are kept unique (`sidebar_groups::checked_name`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SidebarGroup {
    pub name: String,
    pub folders: Vec<std::path::PathBuf>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub folded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemePref,
    /// UI language (`system` follows the Windows UI language).
    pub language: Lang,
    pub default_view: DefaultView,
    /// Which drives offer "Format…" (Settings → Files and folders → Disk format).
    pub disk_format: DiskFormat,
    /// Buttons shown in the navigation row.
    pub address_bar_buttons: AddressBarButtons,
    /// The address bar's buttons, in order (Settings → Toolbars → Address Bar): ids from
    /// [`crate::commandbar::any_spec`], plus the "#spacer" item that stands for the address
    /// field itself. None until the bar is edited or an older file is migrated; until then the
    /// bar is its default (see [`Settings::addr_items`]).
    pub addrbar: Option<Vec<String>>,
    /// Legacy: the address bar's own palette; its buttons joined the shared palette
    /// (`commandbar_basket`) — the field stays so older files migrate (`migrate`).
    pub addrbar_basket: Vec<String>,
    /// Whether the address bar's old list was carried into the new one, where the navigation
    /// buttons are list items and the spacer is the field (`migrate`).
    pub addr_nav_offered: bool,
    /// Columns view: the current folder stands in the leftmost column; its parents are still
    /// there, to the left, reached by scrolling.
    pub columns_from_folder: bool,
    pub show_hidden: bool,
    pub preview_open: bool,
    /// With two files selected (or one in each pane of a split tab) the preview pane offers to show their diff. Off: the bar would
    /// come up for any two files, most of which are not two versions of one file.
    pub preview_compare: bool,
    pub sidebar_open: bool,
    /// The sidebar as a narrow strip of icons (drag it narrow to get there).
    pub sidebar_rail: bool,
    /// Pane widths (drag the pane edge to resize).
    pub sidebar_width: f32,
    /// Sidebar sections the user turned off ("drives", "cloud", "network", "tags").
    pub sidebar_hidden: Vec<String>,
    /// Sidebar sections folded shut with a click on their heading ("pinned", "drives", "cloud", "network", "tags"): the
    /// heading stays, the rows under it go. Not a choice of Settings but where the user left the sidebar, kept across starts.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sidebar_folded: Vec<String>,
    /// Pinned folders and drives open into their subfolders in the sidebar.
    pub sidebar_tree: bool,
    /// Groups of folders in the sidebar under names of the user's own, under the pinned folders, as OneCommander has them
    /// (`crate::sidebar_groups`). Shown while `sidebar_groups_on` is; kept when it is switched off. The pins stay a list of their own.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sidebar_groups: Vec<SidebarGroup>,
    /// The sidebar's folder groups and their New group button (Settings › Appearance › Sidebar sections; off by default).
    pub sidebar_groups_on: bool,
    /// KDE Connect devices under the sidebar's Network section (off by default: no section and no daemon polling).
    pub kde_connect: bool,
    /// How many folders the sidebar's "Recent folders" section lists, the last visited ones, under the pins; 0, the
    /// default: no such section.
    pub sidebar_recent: usize,
    /// The List layout fills each column from top to bottom and scrolls sideways, as
    /// Explorer's List does.
    pub list_columns_first: bool,
    /// Details: an arrow before each folder opens it in place, under its row (Dolphin's
    /// expandable folders).
    pub expand_folders: bool,
    pub preview_width: f32,
    /// The picture's height in the preview pane (drag the line under it). `None`: the usual 232 px; written only
    /// once the user has moved it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_picture_height: Option<f32>,
    /// The terminal pane's height (drag its top edge).
    pub terminal_height: f32,
    /// Which reaches the bottom-right corner when both are shown: the preview sidebar (the default)
    /// or the terminal, which then spans the full width under it.
    pub terminal_layout: TerminalLayout,
    pub restore_session: bool,
    /// Last session's tab locations ("" = Home).
    pub session_tabs: Vec<String>,
    /// Each tab's right-pane location ("" = the tab was single-pane), parallel to
    /// `session_tabs`: a dual-pane tab comes back split, with both folders where they were.
    pub session_tabs_right: Vec<String>,
    pub session_active: usize,
    /// The tabs of the last session that were pinned or named (see [`SessionTabMark`]).
    pub session_tab_marks: Vec<SessionTabMark>,
    /// User pins. `None` = the default known folders.
    pub pinned: Option<Vec<PathBuf>>,
    /// Folder aliases: `@name` in the address box (Files' folder aliases).
    pub folder_aliases: std::collections::BTreeMap<String, PathBuf>,
    /// Closing the last window keeps rfiles in the notification area (Files' "leave app
    /// running in the background"): the next window opens instantly.
    pub run_in_background: bool,
    /// A second launch starts its own window instead of joining the running instance
    /// (Settings → General). Off: later launches open their folder as a tab in the
    /// running window — one rfiles at a time.
    pub multi_instance: bool,
    /// Status bar: how long the folder took to list (developer info).
    pub show_perf_info: bool,
    /// A notification when a long operation finishes while rfiles is not in front.
    pub notify_long_ops: bool,
    /// A sound when a copy, move or other long operation ends (off; "like in TeraCopy"): the desktop's own event sounds.
    pub sound_long_ops: bool,
    /// Disk usage's Duplicates tab leaves out files under this many MB (0: every file that is not empty). 1 MB by default: small
    /// files are many, take long to compare and free little.
    pub duplicates_min_mb: u32,
    /// Newer releases (GitHub Releases) are looked for in the background (never installed
    /// without asking).
    pub auto_update: bool,
    /// The one-time "star it on GitHub" strip: first start (Unix ms), starts so far, and
    /// whether it was answered (starred or dismissed).
    pub first_start_ms: i64,
    pub starts: u32,
    pub star_asked: bool,
    /// The one-time move from "details" to "adaptive" (0.3.3) has been made.
    pub adaptive_offered: bool,
    pub show_extensions: bool,
    /// A line with the size under each tile's name in the grid (off). A folder's size when it is known (Calculate folder
    /// sizes, or measured by hand).
    pub tile_size_line: bool,
    /// Custom shortcuts: keystroke → action, e.g. `"ctrl-k" = "NewFolder"` (names as in the
    /// command palette's actions; `rfiles::` prefix optional). Applied at startup.
    pub keybindings: std::collections::BTreeMap<String, String>,
    /// Last window placement: [x, y, width, height, maximized (0/1)].
    pub window: Option<[f32; 5]>,

    // ---- General
    /// Older versions' date choice: turned into `date_pattern` / `relative_dates` once, never
    /// written again.
    #[serde(skip_serializing)]
    pub date_format: DatePref,
    /// How dates are written, e.g. "dd/mm/yyyy hh:mm" (see `rf_core::format::parse_date_pattern`).
    /// Empty only in files from before the field (see `migrate`).
    pub date_pattern: String,
    /// The file list shows recent times as "5 min ago".
    pub relative_dates: bool,
    pub startup: StartupPref,
    pub startup_pages: Vec<String>,
    /// Switch to tabs opened with Ctrl+click / middle click / "Open in new tab".
    pub focus_new_tab: bool,
    /// The tabs stand in a column down the left of the window instead of a strip across the top, as browsers' vertical tabs.
    /// Off by default.
    pub vertical_tabs: bool,
    /// How wide that column is while it is out: its edge is dragged, and the width is kept here (200 px by default). A
    /// collapsed column is `VTAB_COLLAPSED_W` wide whatever this says.
    pub vertical_tabs_width: f32,
    /// The column at the left is collapsed to a narrow strip of icons, as a browser's vertical tabs. Off by default.
    pub vertical_tabs_collapsed: bool,
    /// A new tab stands right after the one in front instead of at the end of the row.
    pub new_tabs_beside: bool,
    /// A folder asked for in a new tab that a tab already shows switches to that tab instead.
    pub reuse_existing_tab: bool,
    /// New tabs start split in two panes.
    pub dual_pane_new_tabs: bool,
    /// Which pane closes when dual pane is switched off (the right one by default).
    pub dual_pane_close: DualPaneClose,
    /// Dual pane side by side (true) or stacked (false).
    pub dual_pane_vertical: bool,
    /// In dual pane, each pane shows its own folder's path above it, every folder of it a step to click: the address bar
    /// shows only the active pane's.
    pub dual_pane_paths: bool,
    /// In dual pane, the strip above each pane also has that pane's own Back and Up buttons (they act on that pane,
    /// whichever is in front). Off by default.
    pub pane_nav_buttons: bool,
    /// The first pane's share of a split tab (drag the divider; a double click halves it).
    pub dual_pane_split: f32,
    /// In dual pane, changing the layout in one pane changes it in the other at once. Off: every
    /// pane keeps its own.
    pub dual_pane_same_layout: bool,
    pub menu: MenuPrefs,
    pub smooth_scroll: bool,
    /// How far the wheel scrolls (Settings → Scrolling).
    pub scroll_speed: ScrollSpeed,

    // ---- Appearance
    /// A scrollbar over the Details and Grid lists.
    pub show_scrollbar: bool,
    /// How every scrollbar behaves: there whenever it overflows (Always), or only while
    /// scrolling and fading out after (Auto Hide).
    pub scrollbar_behavior: ScrollbarBehavior,
    /// Where a too-long text's "…" falls: in the middle or at the end.
    pub ellipsis: EllipsisPos,
    pub animations: AnimPref,
    pub backdrop: BackdropPref,
    /// The integrated terminal's screen: the app's theme, or a fixed dark, light, green or orange retro CRT.
    pub terminal_bg: TerminalBg,
    /// Background tint color (0xRRGGBB), `None` = the backdrop as is.
    pub tint: Option<u32>,
    pub background_image: Option<PathBuf>,
    /// 0.05 … 0.6
    pub background_opacity: f32,
    /// UI font family; `None` = Segoe UI Variable / system.
    pub font: Option<String>,
    pub show_toolbar: bool,
    pub show_statusbar: bool,
    /// Show the combined duration of selected video/audio files in the status bar. Off by default.
    pub statusbar_media_duration: bool,

    // ---- Toolbars (Settings → Toolbars)
    /// The command bar: button ids in order, with at most one "#spacer" — everything before
    /// it is left-aligned, everything after it right-aligned. `None` = the default order.
    #[serde(default)]
    pub commandbar: Option<Vec<String>>,
    /// Buttons dragged out of the bars, in the order they were put away (Settings → Toolbars).
    /// The common commands start here, hidden.
    #[serde(default)]
    pub commandbar_basket: Vec<String>,
    /// The status bar's buttons, in order — all of them right-aligned. `None` = the default.
    #[serde(default)]
    pub statusbar: Option<Vec<String>>,

    // ---- Layout
    /// One layout/sort for every folder (off = each folder remembers its own).
    pub sync_layout: bool,
    pub default_sort: rf_core::SortKey,
    pub default_sort_desc: bool,
    pub default_group: String,
    pub folders_first: bool,
    /// Files before folders (ignored while `folders_first` is on).
    pub files_first: bool,
    pub columns: ColumnPrefs,

    // ---- Files & folders
    pub show_system_files: bool,
    /// Names starting with "." count as hidden when off.
    pub show_dot_files: bool,
    /// The address bar's completion list includes names starting with a dot (".config", …) even
    /// while hidden items are off.
    pub addr_show_dot_files: bool,
    /// The picker's own toolbar state — sort, group, layout and expandable folders of the
    /// Open dialog, kept apart from the browser's: a change in one never reaches the other.
    #[serde(default)]
    pub picker: PickerPrefs,
    /// Linux: how drives are named.
    pub drive_names: DriveNames,
    /// Linux: the address bar shows a network folder as its address (`smb://nas/media`)
    /// rather than where it is mounted (`/run/user/1000/kio-fuse-…/smb/nas/media`).
    pub address_shows_url: bool,
    pub show_thumbnails: bool,
    /// Tabs, the window and the taskbar draw the desktop's own icons (the pictures the file list
    /// uses); off: rfiles' bundled symbols, tinted with the accent.
    pub desktop_icons: bool,
    /// The same for the left bar: a pin, a drive or the trash drawn with the desktop's picture.
    /// Tags keep rfiles' own symbol, since theirs is coloured by the tag.
    pub sidebar_desktop_icons: bool,
    /// The same for the Overview (Home) page: its pins and the recent files carry the
    /// desktop's pictures instead of rfiles' symbols.
    pub overview_desktop_icons: bool,
    pub show_checkboxes: bool,
    pub single_click: ClickPref,
    pub open_folders_in_new_tab: bool,
    pub confirm_delete: DeletePref,
    pub warn_extension_change: bool,
    pub select_on_hover: bool,
    /// Total Commander's keys in the file list: F5 copies and F6 moves the selection to the other pane, F7 makes a folder, Insert
    /// marks the item under the keyboard and steps on, Space marks, * marks all, F3 previews. Off: F5 refreshes and F6 switches
    /// panes, as before.
    pub tc_keys: bool,
    /// Tab and Shift+Tab go round the window's parts: the tab bar (Left and Right pick a tab, Enter brings it forward), the sidebar
    /// (Up and Down move, Enter opens), the left pane and the right one of a split tab. Off by default.
    pub tab_focus_cycle: bool,
    /// With `tc_keys`: F5, F6 and F8 (Delete) first show Total Commander's question: the items, and for a copy or a move the target
    /// folder in a box that can be edited. Off: they act at once, as before.
    pub tc_confirm_ops: bool,
    /// Files dragged over a folder and held there for a moment open that folder (a list row, a sidebar place, a folder of the
    /// address bar), as in Finder, so the drop can go deeper (`spring_load`).
    pub spring_folders: bool,
    /// The conversion dialogs' remembered rows, by family and format ("picture:JPEG"): see `convert_defaults`.
    pub convert_defaults: std::collections::BTreeMap<String, Vec<usize>>,
    /// A new file or folder opens its rename box as soon as it is listed, its name selected, so the name can be typed
    /// right away. Off: the new item is only selected.
    pub rename_new_item: bool,
    pub double_click_up: bool,
    /// A ".." row first in the file list, the folder above, as in Total Commander: a double click
    /// or Enter on it goes up. It is no item (nothing selects, counts, drags or deletes it). Off.
    pub parent_row: bool,
    pub select_previous_on_up: bool,
    pub decimal_sizes: bool,
    pub calculate_folder_sizes: bool,
    /// Folders show their size on disk (files rounded up to whole clusters) instead of the sum
    /// of their file sizes.
    pub folder_size_on_disk: bool,
    /// Our own parallel engine for copies, moves to other drives and permanent deletes
    /// (off: Windows' engine for everything, like Explorer).
    pub fast_file_ops: bool,
    /// Check copies after writing them.
    pub copy_verify: CopyVerify,
    /// Copy speed limit in MB/s (0 = none).
    pub copy_speed_limit: u32,
    /// Double-clicking a ZIP/7z/tar opens it like a folder (read-only).
    pub browse_archives: bool,
    /// After extracting an archive into a new folder, that folder opens in a tab.
    pub open_after_extract: bool,
    /// Our own name index of the local drives: searching in subfolders takes milliseconds.
    pub name_index: bool,
    /// Folders left out of the name index (searching inside them walks the disk).
    pub index_excluded: Vec<String>,

    // ---- Drag and drop (Settings → Drag and drop)
    /// A plain drop within the same drive.
    #[serde(default = "dnd_same_drive")]
    pub dnd_same_drive: DndAction,
    /// A plain drop to another drive.
    #[serde(default = "dnd_other_drive")]
    pub dnd_other_drive: DndAction,
    /// What Ctrl + drag does (and, with Shift, a link — see `file_drag::action`).
    #[serde(default = "dnd_copy")]
    pub dnd_ctrl: DndAction,
    #[serde(default = "dnd_move")]
    pub dnd_shift: DndAction,
    #[serde(default = "dnd_link")]
    pub dnd_alt: DndAction,
    /// Right-button drag: the drop menu on release (Settings → Drag and drop).
    #[serde(default = "dnd_right")]
    pub dnd_right_drag: bool,

    // ---- Developer tools
    pub ide_button: IdePref,
    /// Editor to open folders with ("code" when empty and VS Code is installed).
    pub ide_path: String,

    // ---- Advanced
    pub show_flatten: bool,
    /// The terminal "Open in terminal" and "Run command here" use (its program, maybe with
    /// options); empty = the desktop's.
    pub terminal: String,

    // ---- DirectLook (Hızlı Bakış, ayrı program): ayarları kendi dosyasında (`look::config`)
    /// DirectLook kullanılsın mı (kapalıyken rfiles onu başlatmaz, Boşluk bir şey yapmaz).
    pub directlook_enabled: bool,

    // ---- Quick search (quick_search.rs)
    /// The quick search: apps, files, bookmarks, the web (a desktop shortcut opens it).
    pub quick_search: bool,
    /// A global shortcut for it through the desktop portal (`global_keys`).
    pub global_shortcut: bool,
    pub web_search: WebSearch,
    /// Chrome's and Edge's bookmarks are searched too (read on this PC only).
    pub quick_search_bookmarks: bool,

    /// Keys this build does not know about — written by another build, or by hand. Kept and
    /// written back out, so a file survives being opened and saved by a build that has not
    /// heard of them yet (an older rfiles used to drop every setting it did not recognise).
    /// `pub(crate)`: tests and code inside the crate build `Settings { ..Default::default() }`
    /// literals, and those need every field visible.
    #[serde(flatten, default)]
    pub(crate) extra: toml::map::Map<String, toml::Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemePref::System,
            language: Lang::System,
            default_view: DefaultView::Adaptive,
            address_bar_buttons: AddressBarButtons::default(),
            addrbar: None,
            addrbar_basket: Vec::new(),
            addr_nav_offered: false,
            columns_from_folder: false,
            show_hidden: false,
            preview_open: true,
            preview_compare: false,
            sidebar_open: true,
            sidebar_rail: false,
            sidebar_width: 232.,
            sidebar_hidden: Vec::new(),
            sidebar_folded: Vec::new(),
            sidebar_tree: false,
            sidebar_groups: Vec::new(),
            sidebar_groups_on: false,
            kde_connect: false,
            sidebar_recent: 0,
            list_columns_first: false,
            expand_folders: true,
            preview_width: 300.,
            preview_picture_height: None,
            terminal_height: 260.,
            terminal_layout: TerminalLayout::Preview,
            restore_session: true,
            session_tabs: Vec::new(),
            session_tabs_right: Vec::new(),
            session_active: 0,
            session_tab_marks: Vec::new(),
            pinned: None,
            folder_aliases: Default::default(),
            run_in_background: false,
            multi_instance: false,
            show_perf_info: false,
            notify_long_ops: true,
            sound_long_ops: false,
            duplicates_min_mb: 1,
            auto_update: true,
            first_start_ms: 0,
            starts: 0,
            star_asked: false,
            adaptive_offered: false,
            show_extensions: true,
            tile_size_line: false,
            keybindings: Default::default(),
            window: None,
            date_format: DatePref::Application,
            date_pattern: String::new(),
            relative_dates: true,
            startup: StartupPref::Continue,
            startup_pages: Vec::new(),
            focus_new_tab: false,
            vertical_tabs: false,
            vertical_tabs_width: 200.0,
            vertical_tabs_collapsed: false,
            new_tabs_beside: false,
            reuse_existing_tab: false,
            dual_pane_new_tabs: false,
            dual_pane_close: DualPaneClose::Right,
            dual_pane_vertical: true,
            dual_pane_paths: true,
            pane_nav_buttons: false,
            dual_pane_split: 0.5,
            dual_pane_same_layout: true,
            menu: MenuPrefs::default(),
            smooth_scroll: true,
            scroll_speed: ScrollSpeed::Normal,
            disk_format: DiskFormat::default(),
            show_scrollbar: true,
            scrollbar_behavior: ScrollbarBehavior::Always,
            ellipsis: EllipsisPos::Middle,
            animations: AnimPref::System,
            backdrop: BackdropPref::Solid,
            terminal_bg: TerminalBg::System,
            tint: None,
            background_image: None,
            background_opacity: 0.2,
            font: None,
            show_toolbar: true,
            show_statusbar: true,
            commandbar: None,
            commandbar_basket: crate::commandbar::common_basket(),
            statusbar: None,
            statusbar_media_duration: false,
            sync_layout: false,
            default_sort: rf_core::SortKey::Name,
            default_sort_desc: false,
            default_group: "none".into(),
            folders_first: true,
            files_first: false,
            columns: ColumnPrefs::default(),
            show_system_files: false,
            show_dot_files: true,
            addr_show_dot_files: true,
            picker: PickerPrefs::default(),
            drive_names: DriveNames::Auto,
            address_shows_url: true,
            show_thumbnails: true,
            desktop_icons: true,
            sidebar_desktop_icons: true,
            overview_desktop_icons: true,
            show_checkboxes: false,
            single_click: ClickPref::Never,
            open_folders_in_new_tab: false,
            confirm_delete: DeletePref::PermanentOnly,
            warn_extension_change: true,
            select_on_hover: false,
            tc_keys: false,
            tab_focus_cycle: false,
            tc_confirm_ops: false,
            spring_folders: false,
            convert_defaults: Default::default(),
            rename_new_item: true,
            double_click_up: true,
            parent_row: false,
            select_previous_on_up: true,
            decimal_sizes: false,
            calculate_folder_sizes: false,
            folder_size_on_disk: false,
            fast_file_ops: true,
            copy_verify: CopyVerify::Off,
            copy_speed_limit: 0,
            browse_archives: true,
            open_after_extract: false,
            name_index: true,
            index_excluded: Vec::new(),
            dnd_same_drive: DndAction::Move,
            dnd_other_drive: DndAction::Copy,
            dnd_ctrl: DndAction::Copy,
            dnd_shift: DndAction::Move,
            dnd_alt: DndAction::Link,
            dnd_right_drag: true,
            ide_button: IdePref::GitRepos,
            ide_path: String::new(),
            show_flatten: false,
            terminal: String::new(),
            directlook_enabled: true,
            quick_search: true,
            global_shortcut: false,
            web_search: WebSearch::Google,
            quick_search_bookmarks: true,
            extra: Default::default(),
        }
    }
}

impl Global for Settings {}

impl Settings {
    /// The mode every scrollbar uses, per Settings → Layout → Scrollbar behavior.
    pub fn scrollbar_mode(&self) -> ScrollbarMode {
        match self.scrollbar_behavior {
            ScrollbarBehavior::AutoHide => ScrollbarMode::Scrolling,
            ScrollbarBehavior::Always => ScrollbarMode::Always,
        }
    }

    /// The command bar's left side as configured: the saved order, cleaned and completed with
    /// this build's buttons (see [`crate::commandbar::merge_saved`]).
    /// The whole configured command bar: cleaned and completed, against the status bar and the
    /// palette (see [`crate::commandbar::merge_saved`]).
    pub fn bar_items(&self) -> Vec<String> {
        let st = self.statusbar.as_deref().unwrap_or(&[]);
        let ad = self.addrbar.as_deref().unwrap_or(&[]);
        crate::commandbar::merge_saved(self.commandbar.as_deref(), &crate::commandbar::default_bar(), &self.commandbar_basket, &[st, ad])
    }

    /// The left-aligned group: everything before the spacer.
    pub fn bar_left(&self) -> Vec<String> {
        crate::commandbar::split(&self.bar_items()).0
    }

    /// The right-aligned group: everything after the spacer.
    pub fn bar_right(&self) -> Vec<String> {
        crate::commandbar::split(&self.bar_items()).1
    }

    /// The hidden buttons, in the order they were put away (shared by every bar).
    pub fn bar_basket(&self) -> Vec<String> {
        self.commandbar_basket.iter().filter(|x| crate::commandbar::any_spec(x).is_some()).cloned().collect()
    }

    /// The address bar's buttons: the saved order, cleaned — an id this build does not know
    /// (the split view button, once) drops out on its own. The spacer stands for the address
    /// field itself, so a list without one grows it back: the field cannot be lost.
    pub fn addr_items(&self) -> Vec<String> {
        let bar = self.commandbar.as_deref().unwrap_or(&[]);
        let st = self.statusbar.as_deref().unwrap_or(&[]);
        let mut out = crate::commandbar::merge_saved(self.addrbar.as_deref(), &crate::commandbar::default_addr(), &self.commandbar_basket, &[bar, st]);
        if !out.iter().any(|x| x == crate::commandbar::SPACER) {
            out.push(crate::commandbar::SPACER.to_string());
        }
        out
    }

    /// The address bar back to its default: the navigation buttons and the field.
    pub fn reset_addrbar(&mut self) {
        self.addrbar = None;
    }

    /// The whole arrangement back to its default: the command bar shows all its default
    /// buttons, the status bar its terminal, the address bar none, and the common commands
    /// hidden in the palette. A button that had been moved to another bar comes home, so it
    /// is never on two bars.
    pub fn reset_commandbar(&mut self) {
        self.commandbar = None;
        self.statusbar = None;
        self.commandbar_basket = crate::commandbar::common_basket();
    }

    /// The status bar's configured buttons, cleaned and completed.
    pub fn statusbar_items(&self) -> Vec<String> {
        let bar = self.commandbar.as_deref().unwrap_or(&[]);
        let ad = self.addrbar.as_deref().unwrap_or(&[]);
        crate::commandbar::merge_status(self.statusbar.as_deref(), &self.commandbar_basket, &[bar, ad])
    }

    /// The status bar back to its default button; a hidden terminal comes back too.
    pub fn reset_statusbar(&mut self) {
        self.statusbar = None;
        self.commandbar_basket.retain(|x| x != "terminal");
    }
}

static THEME: AtomicU8 = AtomicU8::new(0);
static SOLID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

static ANIM: AtomicU8 = AtomicU8::new(0);

static DRIVE_NAMES: AtomicU8 = AtomicU8::new(0);

static TILE_SIZE_LINE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A grid tile has a line with the item's size under its name (`Settings::tile_size_line`).
pub fn tile_size_line() -> bool {
    TILE_SIZE_LINE.load(Ordering::Relaxed)
}

static ADDRESS_URL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Linux: whether the address bar shows network folders as their address (Settings → Files
/// and folders), readable without an `App`.
// used by the Linux build only
pub fn address_shows_url() -> bool {
    ADDRESS_URL.load(Ordering::Relaxed)
}

/// How drives are named (Settings → Files and folders), readable without an `App`.
// used by the Linux build only
pub fn drive_names() -> DriveNames {
    match DRIVE_NAMES.load(Ordering::Relaxed) {
        1 => DriveNames::MountPoint,
        2 => DriveNames::Folder,
        3 => DriveNames::Device,
        _ => DriveNames::Auto,
    }
}

/// Whether UI animations play (Settings → Appearance → Animations; "System" follows Windows'
/// Animation effects, read each time: it's one cheap call and may change while we run).
pub fn animations() -> bool {
    match ANIM.load(Ordering::Relaxed) {
        x if x == AnimPref::On as u8 => true,
        x if x == AnimPref::Off as u8 => false,
        _ => rf_linux::sysparams::client_area_animation(),
    }
}

/// "Solid" background material: the palette paints an opaque window background.
pub fn solid_backdrop() -> bool {
    SOLID.load(Ordering::Relaxed)
}

/// Read by `Palette::for_window` without needing an `App`.
pub fn theme_override() -> ThemePref {
    match THEME.load(Ordering::Relaxed) {
        1 => ThemePref::Light,
        2 => ThemePref::Dark,
        _ => ThemePref::System,
    }
}

/// Tells the platform layer how far one wheel notch scrolls, so every list, preview and menu
/// moves together (Settings → Scrolling → "Scrolling speed").
fn set_scroll_speed(speed: ScrollSpeed) {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    gpui_linux::set_scroll_speed(speed.multiplier());
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    let _ = speed;
}

pub fn path() -> Option<PathBuf> {
    app_dir().map(|d| d.join("settings.toml"))
}

impl Settings {
    /// Whether a sidebar section is folded shut (`sidebar_folded`).
    pub(crate) fn sidebar_section_folded(&self, key: &str) -> bool {
        self.sidebar_folded.iter().any(|k| k == key)
    }

    /// Folds a sidebar section shut, or opens a folded one again (a click on its heading).
    pub(crate) fn toggle_sidebar_section(&mut self, key: &str) {
        if self.sidebar_section_folded(key) {
            self.sidebar_folded.retain(|k| k != key);
        } else {
            self.sidebar_folded.push(key.to_string());
        }
    }
}

#[cfg(test)]
mod sidebar_fold_tests {
    use super::Settings;

    /// A click on a sidebar section's heading folds it, a second click opens it; the other sections stay as they were,
    /// and the state survives the settings file. A file from before folding has every section open.
    #[test]
    fn a_sidebar_section_folds_and_opens_again_and_is_kept() {
        let mut s = Settings::default();
        assert!(!s.sidebar_section_folded("drives"), "every section starts open");
        assert!(!toml::to_string_pretty(&s).unwrap().contains("sidebar_folded"), "default settings must not gain keys");
        s.toggle_sidebar_section("drives");
        s.toggle_sidebar_section("tags");
        assert!(s.sidebar_section_folded("drives") && s.sidebar_section_folded("tags"));
        assert!(!s.sidebar_section_folded("pinned"), "folding one section leaves the others open");
        let back: Settings = toml::from_str(&toml::to_string_pretty(&s).unwrap()).unwrap();
        assert!(back.sidebar_section_folded("drives") && back.sidebar_section_folded("tags"), "kept across a restart");
        s.toggle_sidebar_section("drives");
        assert!(!s.sidebar_section_folded("drives"), "a second click opens it again");
        assert_eq!(s.sidebar_folded, ["tags"], "opened, it leaves nothing behind");
    }
}

impl Settings {
    pub fn load() -> Self {
        let s: Settings = path()
            .and_then(|p| {
                let text = match rf_core::read_config(&p) {
                    Ok(t) => t,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
                    Err(e) => {
                        // unreadable (not UTF-8, locked): keep it aside rather than overwrite it
                        log::warn!("settings: {e}");
                        rf_core::backup_corrupt(&p);
                        return None;
                    }
                };
                match Self::parse_lenient(text.trim_start_matches('\u{feff}')) {
                    Ok(s) => Some(s),
                    Err(e) => {
                        // a typo while hand-editing must not cost the user every setting:
                        // keep the file aside, start with defaults
                        log::warn!("settings: {e}");
                        rf_core::backup_corrupt(&p);
                        None
                    }
                }
            })
            .unwrap_or_default();
        let mut s = s;
        s.migrate();
        s.apply_side_effects();
        s.mirror_ellipsis();
        s
    }

    /// Copies `ellipsis` into the mirror for the readers without an App.
    fn mirror_ellipsis(&self) {
        ELLIPSIS.store(u8::from(self.ellipsis == EllipsisPos::Middle), Ordering::Relaxed);
    }

    /// The ellipsis position as loaded or last updated — `theme::ellipsis()`'s source.
    pub fn ellipsis_now() -> EllipsisPos {
        if ELLIPSIS.load(Ordering::Relaxed) == 0 {
            EllipsisPos::End
        } else {
            EllipsisPos::Middle
        }
    }

    /// Brings settings written by older versions up to date.
    fn migrate(&mut self) {
        // the date dropdown became a pattern and a switch: carry the old choice over
        if self.date_pattern.trim().is_empty() {
            self.date_pattern = match self.date_format {
                DatePref::Universal => "yyyy-mm-dd hh:mm",
                DatePref::DayMonthYear => "dd/mm/yyyy hh:mm",
                DatePref::Application | DatePref::System => rf_core::format::DEFAULT_DATE_PATTERN,
            }
            .to_string();
            self.relative_dates = self.date_format == DatePref::Application;
        }
        // older files: "restore_session = false" means "start with a new tab"
        if !self.restore_session && self.startup == StartupPref::Continue {
            self.startup = StartupPref::NewTab;
            self.restore_session = true;
        }
        // "details" was the default before 0.3.3, so it says nothing about a choice: move it
        // once to "adaptive" (plain folders still open as details). Grid and columns stay.
        if !self.adaptive_offered {
            if self.default_view == DefaultView::Details {
                self.default_view = DefaultView::Adaptive;
            }
            self.adaptive_offered = true;
        }
        // The address bar's buttons moved to the Toolbars page as a drag-and-drop list, and
        // later into the shared palette: carry the old Layout toggles over once — on goes onto
        // the bar, off into the shared palette; the split view button is gone for good (the
        // command bar's dual pane is the same action).
        if self.addrbar.is_none() {
            let b = &self.address_bar_buttons;
            let mut bar = Vec::new();
            for (on, id) in [(b.command_palette, "palette"), (b.hidden_items, "hidden"), (b.split_view, "split"), (b.swap_panes, "swap")] {
                if id == "split" {
                    continue;
                }
                if on {
                    bar.push(id.to_string());
                } else if !self.commandbar_basket.iter().any(|x| x == id) {
                    self.commandbar_basket.push(id.to_string());
                }
            }
            self.addrbar = Some(bar);
        }
        // The address bar's own palette joined the shared one: its buttons carry over, and
        // the split view button drops out as an id this build does not know.
        for x in std::mem::take(&mut self.addrbar_basket) {
            if crate::commandbar::any_spec(&x).is_some() && !self.commandbar_basket.contains(&x) {
                self.commandbar_basket.push(x);
            }
        }
        // The address bar's navigation buttons became list items and the "#spacer" item became
        // the address field itself: an old list stood right of the field (the nav was fixed
        // chrome), so it stands right of the spacer now, with the nav left of it — once.
        if !self.addr_nav_offered {
            if let Some(old) = self.addrbar.take() {
                let mut list: Vec<String> = crate::commandbar::NAV_BUTTONS.iter().map(|b| b.id.to_string()).collect();
                list.push(crate::commandbar::SPACER.to_string());
                for id in old {
                    if id != crate::commandbar::SPACER && crate::commandbar::any_spec(&id).is_some() {
                        list.push(id);
                    }
                }
                self.addrbar = Some(list);
            }
            self.addr_nav_offered = true;
        }
        // The common commands start hidden in the shared palette: a file from before they
        // existed never saw them stored, and one that never touched them must not lose them.
        for x in crate::commandbar::common_basket() {
            let somewhere = self
                .bar_items()
                .contains(&x)
                || self.statusbar_items().contains(&x)
                || self.addr_items().contains(&x)
                || self.commandbar_basket.contains(&x);
            if !somewhere {
                self.commandbar_basket.push(x);
            }
        }
    }

    /// Field by field: a value this version doesn't understand (a newer build's theme, a
    /// mistyped enum) falls back to its default instead of resetting every setting. Only a
    /// TOML syntax error fails.
    fn parse_lenient(text: &str) -> Result<Settings, toml::de::Error> {
        let table: toml::Table = toml::from_str(text)?;
        let mut base = toml::Table::try_from(Settings::default()).unwrap_or_default();
        for (k, v) in table {
            let mut trial = base.clone();
            trial.insert(k.clone(), v);
            if Settings::deserialize(toml::Value::Table(trial.clone())).is_ok() {
                base = trial;
            } else {
                log::warn!("settings: ignoring invalid value for '{k}'");
            }
        }
        Ok(Settings::deserialize(toml::Value::Table(base)).unwrap_or_default())
    }

    /// For "Import settings".
    pub fn parse_lenient_pub(text: &str) -> Result<Settings, toml::de::Error> {
        let mut s = Self::parse_lenient(text)?;
        s.migrate();
        Ok(s)
    }

    fn apply_side_effects(&self) {
        sync_name_index(self.name_index, &self.index_excluded);
        crate::i18n::set(self.language);
        crate::aliases::set(self.folder_aliases.clone());
        crate::background::sync_tray(self.run_in_background);
        rf_core::format::set_date_format(&self.date_pattern, self.relative_dates);
        rf_core::format::set_decimal_sizes(self.decimal_sizes);
        set_scroll_speed(self.scroll_speed);
        SOLID.store(self.backdrop == BackdropPref::Solid, Ordering::Relaxed);
        ANIM.store(self.animations as u8, Ordering::Relaxed);
        DRIVE_NAMES.store(self.drive_names as u8, Ordering::Relaxed);
        ADDRESS_URL.store(self.address_shows_url, Ordering::Relaxed);
        TILE_SIZE_LINE.store(self.tile_size_line, Ordering::Relaxed);
        THEME.store(
            match self.theme {
                ThemePref::System => 0,
                ThemePref::Light => 1,
                ThemePref::Dark => 2,
            },
            Ordering::Relaxed,
        );
    }

    pub fn save(&self) {
        // One writer at a time; a unique temp name per write (saves come from several threads).
        static LOCK: parking_lot::Mutex<u64> = parking_lot::Mutex::new(0);
        let mut n = LOCK.lock();
        *n += 1;
        let Some(p) = path() else { return };
        match toml::to_string_pretty(self) {
            Ok(text) => {
                if let Some(dir) = p.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                // write-then-rename so a crash never leaves a half-written file
                let tmp = p.with_extension(format!("toml.{}.{}.tmp", std::process::id(), *n));
                if std::fs::write(&tmp, text).is_ok() {
                    let _ = std::fs::rename(&tmp, &p);
                }
            }
            Err(e) => log::warn!("settings save: {e}"),
        }
    }
}

/// Whether a second launch may start its own window instead of being handed to the running
/// one (Settings → General → "Allow multiple instances"). Read straight from the file: the
/// launch path needs the answer before the app (and its settings global) exists. Missing,
/// unreadable or invalid = off, the same as every other setting falling back to its default.
pub fn multi_instance_enabled() -> bool {
    let Some(p) = path() else { return false };
    let Ok(text) = rf_core::read_config(&p) else { return false };
    // only this one key is wanted: a plain table read, no full (side-effecting) load
    text.parse::<toml::Table>()
        .ok()
        .and_then(|t| t.get("multi_instance").and_then(toml::Value::as_bool))
        .unwrap_or(false)
}

/// Keeps gpui-component widgets (inputs, menus) in the same light/dark mode as our palette.
pub fn apply_component_theme(cx: &mut App) {
    use gpui_kit::component::theme::{Theme, ThemeMode};
    match cx.global::<Settings>().theme {
        ThemePref::Light => Theme::change(ThemeMode::Light, None, cx),
        ThemePref::Dark => Theme::change(ThemeMode::Dark, None, cx),
        ThemePref::System => Theme::sync_system_appearance(None, cx),
    }
    // The component root paints the theme background under every window; keep it clear so
    // the Mica backdrop shows through (our own surfaces bring their own fills).
    Theme::update(cx, |t| t.background = gpui_kit::transparent_black());
    // the chosen font, else Windows 11's own typeface (optical sizes) when present
    if let Some(f) = cx.global::<Settings>().font.clone() {
        Theme::update(cx, |t| t.font_family = f.into());
    } else if std::path::Path::new(r"C:\Windows\Fonts\SegUIVar.ttf").exists() {
        Theme::update(cx, |t| t.font_family = "Segoe UI Variable Text".into());
    } else if let Some(f) = crate::sys::ui_font() {
        // Linux: the desktop's own UI font
        Theme::update(cx, |t| t.font_family = f.into());
    }
}

/// Mutates the global settings, applies side effects, saves in the background and refreshes windows.
pub fn update(cx: &mut App, f: impl FnOnce(&mut Settings)) {
    cx.update_global::<Settings, _>(|s, _| f(s));
    cx.global::<Settings>().mirror_ellipsis();
    let s = cx.global::<Settings>().clone();
    s.apply_side_effects();
    apply_component_theme(cx);
    std::thread::spawn(move || s.save());
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    /// The address bar's own palette joined the shared one: its buttons carry over, and the
    /// split view button — gone for good — drops out.
    #[test]
    fn the_old_address_palette_joins_the_shared_one_and_the_split_view_drops_out() {
        let s = super::Settings::parse_lenient_pub("addrbar = []\naddrbar_basket = [\"palette\", \"hidden\", \"split\", \"swap\"]\n").unwrap();
        assert_eq!(s.commandbar_basket, vec!["palette".to_string(), "hidden".to_string(), "swap".to_string()]);
        assert!(s.addrbar_basket.is_empty(), "taken, the shared palette holds them now");
        assert_eq!(s.addr_items(), crate::commandbar::default_addr(), "the migrated list keeps the nav and the field");
    }

    /// A key this build has never heard of must survive being read and written back: an older
    /// rfiles used to drop every setting it did not recognise, which is how a scroll speed chosen
    /// in one build went missing after another one saved the file.
    #[test]
    fn unknown_settings_survive_a_round_trip() {
        let s = super::Settings::parse_lenient("scroll_speed = \"faster\"\nfrom_the_future = 7\n").unwrap();
        assert_eq!(s.scroll_speed, super::ScrollSpeed::Faster);
        let once = toml::to_string(&s).unwrap();
        assert!(once.contains("from_the_future"), "{once}");
        // …and through a second build, and a third
        let twice = toml::to_string(&super::Settings::parse_lenient(&once).unwrap()).unwrap();
        assert!(twice.contains("from_the_future"), "{twice}");
        assert!(twice.contains("faster"), "{twice}");
    }

    /// An old columns table (without `name_width`) must load with the default width and be
    /// written back with it: the Name column's width is saved like the others now.
    #[test]
    fn name_width_defaults_and_round_trips() {
        let s = super::Settings::parse_lenient("[columns]\nwidths = [150, 150, 150, 100]\n").unwrap();
        assert_eq!(s.columns.name_width, 180);
        let text = toml::to_string(&s).unwrap();
        assert!(text.contains("name_width"), "{text}");
        let back = super::Settings::parse_lenient(&text).unwrap();
        assert_eq!(back.columns.name_width, 180);
    }

    #[test]
    fn a_new_item_opens_its_rename_box_unless_turned_off() {
        // a file from before the switch: on, as rfiles always did
        assert!(super::Settings::parse_lenient("").unwrap().rename_new_item);
        let off = super::Settings::parse_lenient("rename_new_item = false\n").unwrap();
        assert!(!off.rename_new_item);
        let text = toml::to_string(&off).unwrap();
        assert!(!super::Settings::parse_lenient(&text).unwrap().rename_new_item, "kept off through a save");
    }

    #[test]
    fn the_terminal_background_choice_survives_a_save() {
        // follows the app's theme until chosen
        assert_eq!(super::Settings::parse_lenient("").unwrap().terminal_bg, super::TerminalBg::System);
        for (text, want) in [
            ("dark", super::TerminalBg::Dark),
            ("light", super::TerminalBg::Light),
            ("green", super::TerminalBg::Green),
            ("orange", super::TerminalBg::Orange),
        ] {
            let s = super::Settings::parse_lenient(&format!("terminal_bg = \"{text}\"\n")).unwrap();
            assert_eq!(s.terminal_bg, want);
            let back = super::Settings::parse_lenient(&toml::to_string(&s).unwrap()).unwrap();
            assert_eq!(back.terminal_bg, want, "kept through a save");
        }
        // a value this build doesn't know falls back to the default, not a lost settings file
        assert_eq!(super::Settings::parse_lenient("terminal_bg = \"purple\"\n").unwrap().terminal_bg, super::TerminalBg::System);
    }

    #[test]
    fn the_terminal_layout_choice_survives_a_save() {
        // the preview sidebar reaches the bottom until chosen otherwise
        assert_eq!(super::Settings::parse_lenient("").unwrap().terminal_layout, super::TerminalLayout::Preview);
        for (text, want) in [
            ("preview", super::TerminalLayout::Preview),
            ("terminal", super::TerminalLayout::Terminal),
        ] {
            let s = super::Settings::parse_lenient(&format!("terminal_layout = \"{text}\"\n")).unwrap();
            assert_eq!(s.terminal_layout, want);
            let back = super::Settings::parse_lenient(&toml::to_string(&s).unwrap()).unwrap();
            assert_eq!(back.terminal_layout, want, "kept through a save");
        }
        assert_eq!(super::Settings::parse_lenient("terminal_layout = \"left\"\n").unwrap().terminal_layout, super::TerminalLayout::Preview);
    }

    #[test]
    fn old_date_choices_become_patterns() {
        let load = |text: &str| {
            let mut s = super::Settings::parse_lenient(text).unwrap();
            s.migrate();
            (s.date_pattern, s.relative_dates)
        };
        assert_eq!(load(""), ("dd.mm.yyyy hh:mm".to_string(), true));
        assert_eq!(load("date_format = \"application\"\n"), ("dd.mm.yyyy hh:mm".to_string(), true));
        assert_eq!(load("date_format = \"system\"\n"), ("dd.mm.yyyy hh:mm".to_string(), false));
        assert_eq!(load("date_format = \"universal\"\n"), ("yyyy-mm-dd hh:mm".to_string(), false));
        assert_eq!(load("date_format = \"daymonthyear\"\n"), ("dd/mm/yyyy hh:mm".to_string(), false));
        // once there is a pattern, the old field says nothing any more
        assert_eq!(load("date_format = \"universal\"\ndate_pattern = \"dd-mm-yyyy\"\nrelative_dates = true\n"), ("dd-mm-yyyy".to_string(), true));
        // and it isn't written back
        let text = toml::to_string(&super::Settings::default()).unwrap();
        assert!(!text.contains("date_format"), "{text}");
    }

    #[test]
    fn details_moves_to_adaptive_once() {
        // a file from before the move: details becomes adaptive
        let mut s = super::Settings::parse_lenient("default_view = \"details\"\n").unwrap();
        s.migrate();
        assert_eq!(s.default_view, super::DefaultView::Adaptive);
        assert!(s.adaptive_offered);
        // chosen afterwards: stays
        let mut s = super::Settings::parse_lenient("default_view = \"details\"\nadaptive_offered = true\n").unwrap();
        s.migrate();
        assert_eq!(s.default_view, super::DefaultView::Details);
        // grid was a real choice
        let mut s = super::Settings::parse_lenient("default_view = \"grid\"\n").unwrap();
        s.migrate();
        assert_eq!(s.default_view, super::DefaultView::Grid);
    }

    use super::{Settings, ThemePref};

    #[test]
    fn roundtrip_and_defaults() {
        let s = Settings {
            show_hidden: true,
            session_tabs: vec!["C:\\".into()],
            session_tabs_right: vec!["D:\\".into()],
            ..Default::default()
        };
        let t = toml::to_string_pretty(&s).unwrap();
        let back: Settings = toml::from_str(&t).unwrap();
        assert!(back.show_hidden);
        assert_eq!(back.session_tabs, vec!["C:\\".to_string()]);
        assert_eq!(back.session_tabs_right, vec!["D:\\".to_string()]);
        // unknown/missing keys fall back to defaults
        let partial: Settings = toml::from_str("theme = \"dark\"").unwrap();
        assert_eq!(partial.theme, ThemePref::Dark);
        assert!(partial.restore_session);
        // a settings file from before split sessions simply has no right panes
        assert!(partial.session_tabs_right.is_empty());
    }

    #[test]
    fn multi_instance_round_trips() {
        // off until chosen: a file without the key keeps the old one-instance behaviour
        let partial: Settings = toml::from_str("theme = \"dark\"").unwrap();
        assert!(!partial.multi_instance);
        // on: survives a round trip
        let s = Settings { multi_instance: true, ..Default::default() };
        let t = toml::to_string_pretty(&s).unwrap();
        let back: Settings = toml::from_str(&t).unwrap();
        assert!(back.multi_instance);
        // the app's own lenient parser accepts the key…
        assert!(Settings::parse_lenient("multi_instance = true\n").unwrap().multi_instance);
        // …and a value it cannot read falls back to the default, like every other setting
        assert!(!Settings::parse_lenient("multi_instance = \"yes\"\n").unwrap().multi_instance);
        // the pre-app reader (settings::multi_instance_enabled) sees what the file says
        let table: toml::Table = "multi_instance = true\n".parse().unwrap();
        assert_eq!(table.get("multi_instance").and_then(toml::Value::as_bool), Some(true));
        let table: toml::Table = "multi_instance = \"yes\"\n".parse().unwrap();
        assert_eq!(table.get("multi_instance").and_then(toml::Value::as_bool), None);
    }
}

/// Where data that can be rebuilt lives (remembered folder sizes): `%LOCALAPPDATA%\rfiles`,
/// or `RFILES_CONFIG_DIR` when set, so test copies keep their data apart.
pub fn local_data_dir() -> Option<std::path::PathBuf> {
    if let Some(d) = std::env::var_os("RFILES_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return Some(std::path::PathBuf::from(d));
    }
    dirs::data_local_dir().map(|d| d.join("rfiles"))
}

/// `%APPDATA%\rfiles`, or `RFILES_CONFIG_DIR` when set (portable use, tests).
pub fn app_dir() -> Option<std::path::PathBuf> {
    if let Some(d) = std::env::var_os("RFILES_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return Some(std::path::PathBuf::from(d));
    }
    dirs::config_dir().map(|d| d.join("rfiles"))
}

#[cfg(test)]
mod lenient_tests {
    use super::Settings;

    /// Reading the headers of selected clips costs disk reads: off until the user turns it on.
    #[test]
    fn statusbar_media_duration_defaults_off_and_round_trips() {
        assert!(!Settings::default().statusbar_media_duration);
        assert!(!Settings::parse_lenient("theme = \"dark\"\n").unwrap().statusbar_media_duration);
        let on = Settings { statusbar_media_duration: true, ..Default::default() };
        assert!(Settings::parse_lenient(&toml::to_string_pretty(&on).unwrap()).unwrap().statusbar_media_duration);
    }

    /// The round of Tab over the tab bar, the sidebar and the panes changes what Tab does: off until the user turns it on.
    #[test]
    fn tab_focus_cycle_defaults_off_and_round_trips() {
        assert!(!Settings::default().tab_focus_cycle);
        assert!(!Settings::parse_lenient("theme = \"dark\"\n").unwrap().tab_focus_cycle);
        let custom = Settings { tab_focus_cycle: true, ..Default::default() };
        assert!(Settings::parse_lenient(&toml::to_string_pretty(&custom).unwrap()).unwrap().tab_focus_cycle);
    }

    /// Total Commander's keys change what F5 and F6 do: off until the user turns them on, and kept once on.
    #[test]
    fn tc_keys_default_off_and_round_trip() {
        assert!(!Settings::default().tc_keys);
        assert!(!Settings::parse_lenient("theme = \"dark\"\n").unwrap().tc_keys);
        let custom = Settings { tc_keys: true, ..Default::default() };
        assert!(Settings::parse_lenient(&toml::to_string_pretty(&custom).unwrap()).unwrap().tc_keys);
        assert!(!Settings::default().tc_confirm_ops);
        let custom = Settings { tc_confirm_ops: true, ..Default::default() };
        assert!(Settings::parse_lenient(&toml::to_string_pretty(&custom).unwrap()).unwrap().tc_confirm_ops);
    }

    #[test]
    fn vertical_tabs_default_off_and_round_trip() {
        assert!(!Settings::default().vertical_tabs);
        assert_eq!(Settings::default().vertical_tabs_width, 200.0);
        assert!(!Settings::default().vertical_tabs_collapsed);
        assert!(!Settings::parse_lenient("theme = \"dark\"\n").unwrap().vertical_tabs);
        let custom = Settings { vertical_tabs: true, vertical_tabs_width: 240.0, vertical_tabs_collapsed: true, ..Default::default() };
        let parsed = Settings::parse_lenient(&toml::to_string_pretty(&custom).unwrap()).unwrap();
        assert!(parsed.vertical_tabs);
        assert_eq!(parsed.vertical_tabs_width, 240.0);
        assert!(parsed.vertical_tabs_collapsed);
    }

    #[test]
    fn folder_groups_default_off_and_round_trip_beside_the_pins() {
        let s = Settings::parse_lenient("pinned = ['/home/u/Work']\n").unwrap();
        assert!(!s.sidebar_groups_on && s.sidebar_groups.is_empty(), "older settings files have no groups");
        let groups = vec![
            super::SidebarGroup { name: "Projects".into(), folders: vec!["/home/u/Projects/website".into(), "/home/u/Projects/app".into()], folded: false },
            super::SidebarGroup { name: "Work".into(), folders: vec!["/home/u/Work/clients".into()], folded: true },
        ];
        let on = Settings { sidebar_groups_on: true, sidebar_groups: groups.clone(), pinned: s.pinned.clone(), ..Default::default() };
        let back = Settings::parse_lenient(&toml::to_string_pretty(&on).unwrap()).unwrap();
        assert!(back.sidebar_groups_on);
        assert_eq!(back.sidebar_groups, groups);
        assert_eq!(back.pinned, Some(vec![std::path::PathBuf::from("/home/u/Work")]), "the pins are a list of their own");
    }

    /// KDE Connect devices are only looked for (and the section only shown) once the user turns the sidebar section on.
    #[test]
    fn kde_connect_defaults_off_and_round_trips() {
        assert!(!Settings::default().kde_connect);
        assert!(!Settings::parse_lenient("theme = \"dark\"\n").unwrap().kde_connect);
        let custom = Settings { kde_connect: true, ..Default::default() };
        assert!(Settings::parse_lenient(&toml::to_string_pretty(&custom).unwrap()).unwrap().kde_connect);
    }

    #[test]
    fn unknown_values_fall_back_per_field() {
        let s = Settings::parse_lenient("theme = \"mor\"
show_hidden = true
sidebar_width = \"geniş\"
yeni_alan = 3").unwrap();
        assert!(s.show_hidden, "valid fields survive");
        assert_eq!(s.sidebar_width, Settings::default().sidebar_width);
        assert!(Settings::parse_lenient("[[[bozuk").is_err(), "syntax errors still fail");
    }
}

/// Starts or stops the name index when the setting changes. The first start waits a few seconds
/// so it never competes with opening the window.
fn sync_name_index(on: bool, excluded: &[String]) {
    use std::sync::atomic::{AtomicU8, Ordering};
    // DirectLook reads these settings too: the index is rfiles' (a second indexer would walk
    // every drive again and write the same index files)
    if crate::background::DIRECTLOOK_PROCESS.load(Ordering::Relaxed) {
        return;
    }
    // 0 = not decided yet, 1 = off, 2 = on
    static STATE: AtomicU8 = AtomicU8::new(0);
    static EXCLUDED: parking_lot::Mutex<Option<Vec<String>>> = parking_lot::Mutex::new(None);
    let list_changed = {
        let mut e = EXCLUDED.lock();
        let changed = e.as_deref() != Some(excluded);
        if changed {
            *e = Some(excluded.to_vec());
            rf_linux::nameindex::set_excluded(&excluded.iter().map(std::path::PathBuf::from).collect::<Vec<_>>());
        }
        changed
    };
    let want = if on { 2 } else { 1 };
    let was = STATE.swap(want, Ordering::Relaxed);
    // a changed exclusion list rebuilds a running index (the fresh walk leaves the folders out)
    if was == want && !(on && list_changed && was != 0) {
        return;
    }
    if !on {
        std::thread::spawn(rf_linux::indexer::stop);
        return;
    }
    let delay = if was == 0 { 5 } else { 0 };
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(delay));
        // extra instances (tests, the speed test's) leave it to the main one
        // (RFILES_INDEX=1 indexes there too, for testing)
        // (the Open/Save dialog service too: it lives a couple of minutes)
        let extra = (std::env::var_os("RFILES_MULTI_INSTANCE").is_some() || crate::PICKER_SERVICE.load(Ordering::Relaxed)) && std::env::var_os("RFILES_INDEX").is_none();
        if STATE.load(Ordering::Relaxed) != 2 || std::env::var_os("RFILES_NO_INDEX").is_some() || extra {
            return;
        }
        // a copy with its own settings folder (tests, portable) keeps its index there too
        let dir = match std::env::var_os("RFILES_CONFIG_DIR").filter(|d| !d.is_empty()) {
            Some(cfg) => std::path::PathBuf::from(cfg).join("index"),
            // Linux: the cache folder (`~/.cache/rfiles/index`, never indexed itself)
            None => dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("rfiles").join("index"),
        };
        // RFILES_INDEX_ROOTS="E:\;F:\" picks the roots (testing; Linux: "/data;/home/me")
        let roots = match std::env::var("RFILES_INDEX_ROOTS") {
            Ok(v) => v.split(';').filter(|s| !s.is_empty()).map(std::path::PathBuf::from).collect(),
            Err(_) => rf_linux::indexer::local_roots(),
        };
        rf_linux::indexer::start(roots, dir);
    });
}
