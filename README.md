# rfiles

> [!NOTE]
> rfiles is a file manager for Linux, written in Rust. It began as the Linux port of
> [rustyfiles](https://github.com/gelenmedya/rustyfiles) by Özer Güzel and got its own name
> when it stopped following upstream. The last rustyfiles release merged was 0.6.0. For
> Windows, use [rustyfiles' releases](https://github.com/gelenmedya/rustyfiles/releases).
> The history of the port is in [docs/LINUX_PORT.md](docs/LINUX_PORT.md).

rfiles has tabs, dual panes, archives you open like folders, and **DirectLook**, a
Quick Look-style previewer on <kbd>Space</kbd>. The window never waits on the disk: listing,
icons, thumbnails and every file operation run off the UI thread, so a slow network share or
a folder with 100,000 files can't freeze it. It runs on Wayland and X11.

- [Install](#install)
- [What works](#what-works)
- [Setting up](#setting-up)
- [Skipped: Windows-only](#skipped-windows-only)
- [Pending](#pending)
- [Keyboard](#keyboard)
- [Building and development](#building-and-development)
- [Release notes](#release-notes)

## Install

Download the package for your system from the
[latest release](https://github.com/benjaminfenech/rfiles/releases/latest):

| System | File | Install with |
| --- | --- | --- |
| Debian 12+, Ubuntu 22.04+ | `rfiles_…_amd64.deb` / `_arm64.deb` | `sudo apt install ./rfiles_*.deb` |
| Fedora | `rfiles-….x86_64.rpm` / `.aarch64.rpm` | `sudo dnf install ./rfiles-*.rpm` |
| openSUSE | the same `.rpm` | `sudo zypper install ./rfiles-*.rpm` |
| Arch, CachyOS, Manjaro | `rfiles-git-…-x86_64.pkg.tar.zst` | `sudo pacman -U ./rfiles-git-*.pkg.tar.zst` |
| Any distribution | `rfiles-….x86_64.flatpak` / `.aarch64.flatpak` | `flatpak install --user ./rfiles-*.flatpak` |

**Updates:** rfiles checks for a newer release shortly after it starts and then once a day.
When there is one, the status bar and Settings → About say so; you can turn the automatic check
off there. Clicking Install downloads the same kind of package you installed, checks its SHA-256
against the release's `SHA256SUMS`, and installs it. That list is signed with rfiles' release key
(`packaging/linux/release-key.pub.pem`, also built into rfiles), and a release whose signature
doesn't match is refused. The .deb, .rpm and Arch packages go through `pkexec`,
so your desktop asks for your password; the Flatpak goes through `flatpak install`. Restart then
opens the new version. A copy built from source only gets a link to the release.

**Arch from source:** `packaging/arch/PKGBUILD` builds `rfiles-git` from the latest
commit. Run `makepkg -si` there again to update.

```bash
git clone https://github.com/benjaminfenech/rfiles
cd rfiles/packaging/arch
makepkg -si
```

**Flatpak:** installing the bundle fetches the runtime from Flathub. A file manager doesn't
work in a tight sandbox, so the Flatpak can see your whole filesystem and runs your apps,
terminals and tools on the host. Otherwise it behaves like the native packages and shares
their settings.

**Between releases:** CI builds the same packages for every commit to `main`. You can
download them from the latest [Linux packages](https://github.com/benjaminfenech/rfiles/actions/workflows/linux-packages.yml)
run if you're logged in to GitHub.

### Optional extras

Some features rely on tools you may already have installed. The .deb and .rpm recommend or
suggest them, and `pacman -Qi rfiles-git` lists them as optional dependencies.

| For | Arch | Debian / Ubuntu | Fedora |
| --- | --- | --- | --- |
| PDF previews | `poppler` | `poppler-utils` | `poppler-utils` |
| AVIF images | `libavif` | `libavif-bin` | `libavif-tools` |
| HEIC images | `libheif` | `libheif-examples` | `libheif-tools` |
| Camera RAW photos at full quality (otherwise their small built-in preview) | `libraw` | `libraw-bin` | `dcraw` |
| Older video formats (DivX/Xvid, WMV, FLV, Theora) | `ffmpeg` | `ffmpeg` | `ffmpeg-free` |
| Mounting and ejecting drives | `udisks2` | `udisks2` | `udisks2` |
| Network locations (smb://, sftp://, ftp://) | `kio-fuse` or `gvfs-smb` | `kio-fuse` or `gvfs-backends` | `kio-fuse` or `gvfs-smb` |
| Desktop file dialogs, "Open with" | `xdg-desktop-portal` | `xdg-desktop-portal` | `xdg-desktop-portal` |
| Git status | `git` | `git` | `git` |

## What works

- **Browsing:**
  - Tabs, dual pane, and details, grid and column views, with live updates as files change.
  - Grouping, the preview pane, search, colour tags (search them with `tag:red`, or `tag:red AND work`, `tag:red OR blue NOT done`) and the Shelf.
  - Breadcrumbs, and `~` in the address bar.
  - Quick search: names, apps and browser bookmarks from Chrome, Chromium, Edge, Brave and Vivaldi.
- **Sidebar:**
  - Your XDG folders.
  - Drives, named by label or mount point. Drives that aren't mounted yet are listed and mount when you open them.
  - Network shares, under Network: every share in `/etc/fstab`, mounted or not, including `x-systemd.automount` ones.
  - Phones, tablets and cameras plugged in over USB (MTP, PTP, iPhone/iPad), under Drives. Opening one needs gvfs-mtp (phones), gvfs-gphoto2 (cameras) or gvfs-afc (iPhone, iPad); without gvfs, `jmtpfs`, `gphotofs` or `ifuse` work too. KDE alone isn't enough: kio-fuse can't mount phones.
  - Network locations from Dolphin and GTK bookmarks.
  - File servers on your local network that announce themselves over mDNS (Samba with Avahi, most NAS boxes, Macs): SMB, SFTP, WebDAV, FTP and NFS. Needs `avahi-browse` (avahi). Windows PCs that only use WS-Discovery don't show up; type `\\pc` or `smb://pc` in the address bar instead.
  - A folder tree, if you want one (Settings → Sidebar sections → Folder tree): pinned folders and drives get an arrow that opens them into their subfolders.
- **Files:**
  - Copy, move, rename and delete, with conflict answers, pause, a speed limit and undo/redo.
  - Progress on rfiles' taskbar or dock icon while files copy, on desktops that show it (KDE Plasma, Ubuntu Dock / Dash to Dock, Plank).
  - Bulk rename.
  - Share a folder on the network from its Properties (Sharing tab), through Samba's user shares like Dolphin and Nautilus: a share name, read-only or writable, guests or not. Needs Samba with user shares turned on (`usershare path` in `/etc/samba/smb.conf`).
  - The trash, shared with other file managers.
  - Copy and paste with other apps, and dragging files out to them on Wayland.
- **Looks:**
  - Icons from your icon theme.
  - Thumbnails, shared with other file managers. Videos, PDFs and documents go through your installed thumbnailers.
- **Tools:**
  - Folder sizes, remembered across restarts.
  - "Show disk usage", a treemap of what takes the space.
  - Git status, and hashes.
  - "Open with", listing the apps for the type with your default first.
  - A terminal pane under the file list (F4, "Run command here", or `>` and a command in the address bar), "Open in terminal" for your own terminal app, and "Open in editor".
- **Archives:** ZIP, 7z, RAR, the tar family and ISO open like folders, password-protected ones included. Add, delete and rename inside ZIP, 7z and tar, and create ZIP, 7z and tar.zst. [rarchive](https://github.com/gelenmedya/rarchive), rustyfiles' pure-Rust engine, does the reading.
- **DirectLook:** previews of images (JPEG XL built in, AVIF and HEIC through the tools above), SVG, PDF, video and audio with sound, text and code, archives, and a details card for everything else.
- **Properties window:** General, Details, Hashes, and a drive's page with its space and file system.
- **Desktop integration:**
  - Default file manager, including "Show in folder" from browsers and other apps.
  - Start at login.
  - A tray icon when running in the background.
  - Desktop notifications when long copies finish.
  - The desktop's own file chooser for rfiles' file pickers.
- **Network locations:** `smb://`, `sftp://`, `ftp://`, WebDAV, and `\\server\share` in the address bar, through kio-fuse (KDE) or GVfs (GNOME), with a login prompt when the server asks for one.
- **Languages:** English and 47 others. rfiles follows your `LANG`, or you can pick one in Settings → General.

## Setting up

**DirectLook and the Open/Save dialog on tiling window managers.** DirectLook and the
Open/Save dialog each open in their own window. A Wayland app can't float or position its
windows itself, so a tiling compositor tiles them unless you add a rule. Their app ids are
`directlook` and `rfiles-dialog`. The main window is `rfiles`, or
`io.github.benjaminfenech.rfiles` in the Flatpak.

```lua
-- Hyprland, Lua config (hyprland.lua)
hl.window_rule({ match = { class = "^(directlook|rfiles-dialog)$" }, float = true, center = true })
```

```bash
# Sway (~/.config/sway/config)
for_window [app_id="^(directlook|rfiles-dialog)$"] floating enable
# i3 (X11)
for_window [class="^(directlook|rfiles-dialog)$"] floating enable
```

With Hyprland's classic `hyprland.conf`, add a rule that floats and centers the classes
`directlook` and `rfiles-dialog`. The syntax depends on your Hyprland version (see
[window rules](https://wiki.hypr.land/Configuring/Basics/Window-Rules/)). Some setups already
float the Open/Save dialog, since it opens as a modal dialog.

**Quick search shortcut.** Turn on Settings → Quick search → "Global shortcut" and rfiles
asks your desktop for a shortcut through the desktop portal. KDE Plasma and GNOME 48+ ask you
to confirm the key, with Alt+Space suggested. On Hyprland you bind it in your config, using
the name that `hyprctl globalshortcuts` shows:

```bash
bind = ALT, SPACE, global, rfiles:quick-search
```

The shortcut works while rfiles is running. To keep it running with no window open, turn on
Settings → Advanced → "Keep running in the background". Without the portal, bind a key to
`rfiles --quick-search` instead (in the Flatpak,
`flatpak run io.github.benjaminfenech.rfiles --quick-search`). On Wayland quick search opens
as an overlay, so tiling compositors leave it alone.

**Searching inside files.** Start a search with `content:` (`content:quarterly budget`), or
press "Search inside files" when a name search finds nothing. If your desktop's file index is
running and covers the folder, rfiles asks it: Baloo on KDE Plasma, Tracker (LocalSearch) on
GNOME. Both also search PDFs and office documents. Otherwise rfiles reads the files itself,
which covers text files up to 64 MB and is slower in big folders.

**Search filters.** Add filters to a search, alone or with a name: `size:>10M` (also `<`,
`10M..1G`, `empty`, `large`), `modified:7d` or `created:2024` (also `today`, `yesterday`,
`2024-05`, `>2024-05-01`, `2023..2024-06`), and `type:image` (also `video`, `audio`,
`document`, `pdf`, `code`, `archive`, `folder`, `file`, or an extension like `type:rs`;
`type:image,video` for either). `holiday type:image modified:1y` finds this year's holiday
photos.

**Terminal.** <kbd>F4</kbd> opens a terminal pane under the file list, with your shell in the
current folder. "Run command here…" (right-click menu or command palette) opens it too, and `>`
and a command in the address bar (`> make`) runs the command there. The pane follows the
folders you browse to while nothing is running in it, and a `cd` typed in it takes the file
list along. Ctrl+Shift+C and Ctrl+Shift+V copy and paste, a middle click pastes, and
Shift+PageUp/PageDown scroll back. Each tab has its own pane; F4 hides it and keeps the shell.
The shell gets `TERM_PROGRAM=rfiles`, so your shell's startup file can skip things there, for
example `[[ $TERM_PROGRAM != rfiles ]] && fastfetch`.

"Open in terminal" (<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>&#96;</kbd>) still opens your own
terminal app in the current folder. Settings → Advanced → Terminal picks which one. Automatic
tries `$TERMINAL`, `xdg-terminals.list`, then KDE's or GNOME's setting, then the first common
terminal it finds.

**Open/Save dialog.** With Settings → Advanced → "Use rfiles for Open and Save dialogs" on,
apps that use the desktop portal (Firefox, Chromium, GTK, Qt and Electron apps) show rfiles
when they open or save a file. The switch sets rfiles as the FileChooser in
`~/.config/xdg-desktop-portal/portals.conf`, or in your desktop's `<desktop>-portals.conf`,
and restarts the portal. Turning it off brings the previous dialog back. This needs the deb,
rpm or Arch package, which installs `rfiles.portal` for the portal; a Flatpak can't add a
portal backend. Apps that draw their own dialog without the portal, such as some Qt and Java
apps, keep it.

**Default file manager.** Settings → Advanced → "Set as default file manager" makes folders,
and "Show in folder" in browsers, open in rfiles, for your user only. Turning it off
brings your previous file manager back.

**Drives.** The eject button next to a USB stick, SD card or disc in the sidebar removes it
safely. Right-click a drive to unmount it, or to open it in GNOME Disks, KDE Partition Manager
or GParted (whichever is installed) to format or partition it; rfiles doesn't format drives
itself. Encrypted (LUKS) drives have a lock icon and ask for
their passphrase when you open them. Network shares from fstab whose server can't be reached
are marked offline. Mounting an internal disk may ask for an administrator password, which
needs a polkit agent. KDE and GNOME start one for you; on Hyprland or Sway, start one yourself,
such as `hyprpolkitagent` or `polkit-kde-agent`. Settings → Files and folders → "Show drives
as" sets how drives are named.

**Network folders.** The address bar shows network folders by their address
(`smb://server/share/…`). Turn off Settings → Files and folders → "Show network folders by
their address" to see where they are mounted instead (`/run/user/…`). Pinning a network folder
pins its address.

**Tray.** With Settings → Advanced → "Keep running in the background" on, rfiles stays in the
tray after the last window closes. KDE, Waybar, Noctalia and most bars show the icon; GNOME
needs the AppIndicator extension.

**Copy and paste with other apps** works on X11 and on Wayland compositors with data-control
(KDE, Hyprland, Sway). On GNOME's Wayland session it works inside rfiles only.

## Skipped: Windows-only

These features of rustyfiles' Windows app have no Linux counterpart, so rfiles leaves them
out:

- **Explorer integration:** DirectLook over Explorer and the desktop, the Explorer context menu and its shell extensions, `shell:` paths, Win+E.
- **Windows shell features:** jump lists, the taskbar preview, Libraries, Windows Search, OneDrive status, devices under This PC, preview handlers, `.lnk` shortcuts, the global hotkey, and the speed test against File Explorer.
- **Properties tabs:** Shortcut, Compatibility, Security (Windows ACLs), Digital signatures (Authenticode), Sharing, Customize (desktop.ini folder icons), Disk Cleanup, "Unblock", and the archive, indexing, compression and encryption attributes. Hidden is a dot name on Linux, and read-only is the write permission.
- **Prompts:** rfiles never asks for a GitHub star or a donation the way upstream does. The links are still in Settings → About.
- **Platform plumbing:** Velopack install and auto-update (rfiles has its own updater for the Linux packages), Mica, the hybrid GPU/CPU renderer and its popup-window menus, protected system files, and upstream's Direct3D video engine (rustdecoder). Video plays through rf-player and FFmpeg.

## Pending

Not done yet, roughly in order of how much they'd help:

- **DirectLook outside rfiles.** Pressing Space over other apps needs a global hotkey, which Wayland doesn't give apps directly. rfiles can register one through the portal (quick search does), but other apps don't report which file is selected, so DirectLook would have nothing to show.
- **Distribution:** an AUR package (waiting for AUR account registration to reopen), an apt/dnf repository (COPR, OBS), and Flathub. Until then, install from [Releases](https://github.com/benjaminfenech/rfiles/releases); the built-in updater handles later versions.
- **Translation review:** the texts added since the fork were machine-translated into all 47 languages. Corrections from native speakers are welcome.
- **Hand checks:** a few features have unit tests but haven't been tried by hand on every desktop. [docs/LINUX_PORT.md](docs/LINUX_PORT.md#hand-checks) lists them.

## Keyboard

| Keys | Action |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>T</kbd> / <kbd>Ctrl</kbd>+<kbd>W</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>T</kbd> | New tab, close tab, reopen closed tab |
| <kbd>Ctrl</kbd>+<kbd>L</kbd> or <kbd>Alt</kbd>+<kbd>D</kbd> | Address bar |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> | Search (<kbd>Enter</kbd> searches subfolders too) |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>P</kbd> or <kbd>F1</kbd> | Command palette |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>1</kbd> / <kbd>2</kbd> / <kbd>3</kbd> | Details, grid, columns |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>D</kbd>, <kbd>F6</kbd> | Dual pane, switch pane |
| <kbd>Alt</kbd>+<kbd>P</kbd>, <kbd>Ctrl</kbd>+<kbd>B</kbd> | Preview pane, sidebar |
| <kbd>Space</kbd> | DirectLook |
| <kbd>F2</kbd> | Rename (bulk rename with several items selected) |
| <kbd>Ctrl</kbd>+<kbd>Z</kbd> / <kbd>Ctrl</kbd>+<kbd>Y</kbd> | Undo, redo |
| <kbd>Ctrl</kbd>+<kbd>H</kbd> | Show hidden items |

To change a shortcut, open Settings → Keyboard shortcuts, click a command and press the new
keys.

## Building and development

You need [Rust](https://rustup.rs) 1.95 or newer, a C compiler, and these libraries:

```bash
# Arch / CachyOS / Manjaro
sudo pacman -S --needed base-devel libxkbcommon-x11 wayland fontconfig freetype2 alsa-lib

# Debian / Ubuntu (what CI uses)
sudo apt install build-essential pkg-config libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev libwayland-dev libfontconfig1-dev libfreetype-dev libasound2-dev
```

```bash
git clone https://github.com/benjaminfenech/rfiles
cd rfiles
cargo run --release -p rf-app --bin rfiles
```

**Packages:** `packaging/linux/build-packages.sh` makes the .deb and .rpm from a release
build (needs [nfpm](https://nfpm.goreleaser.com)). The Flatpak builds with:

```bash
flatpak-builder --user --install --force-clean build-flatpak packaging/flatpak/io.github.benjaminfenech.rfiles.yml
```

**Releases:** in a PR, set the version in `Cargo.toml`, put its tag in
`packaging/linux/RELEASE` (`v<version>`, like `v0.7.0`) and write the notes in
`packaging/linux/release-notes.md`. Once it merges into `main`, CI tags it, builds every package,
signs their `SHA256SUMS` with the `RFILES_SIGNING_KEY` secret (an Ed25519 key in PEM form) and
publishes the release. Without the secret, or with a key that doesn't match
`packaging/linux/release-key.pub.pem`, nothing is published.

**rustyfiles:** rfiles no longer merges upstream, but a cross-platform fix can still be
cherry-picked (`git remote add upstream https://github.com/gelenmedya/rustyfiles`).
[docs/LINUX_PORT.md](docs/LINUX_PORT.md) logs the merges up to 0.6.0.

**Settings** are stored in `~/.config/rfiles/settings.toml`, and DirectLook's in
`directlook.toml` next to it.

| Variable | Effect |
|---|---|
| `RFILES_CONFIG_DIR` = folder | Keep settings in another folder (portable use, tests) |
| `RFILES_MULTI_INSTANCE=1` | Allow several copies at once (tests) |
| `RFILES_LOOK_INSTANCE` = name | A separate DirectLook instance (tests) |
| `RFILES_FRAME_LOG=1` | Log frame times |
| `RFILES_LOOK_TRACE=1` | Log DirectLook's timings to stderr |
| `RFILES_MUTE=1` | DirectLook plays without sound (tests) |

| Crate | What it holds |
|---|---|
| `crates/rf-app` | The interface, and the two programs: `rfiles` and `directlook` (`src/look/`) |
| `crates/rf-linux` | The Linux platform layer: files, drives, trash, icons, thumbnails, the desktop |
| `crates/rf-core` | The model: locations, history, entries, formatting |
| `crates/rf-archive` | Archive operations: browse, extract, create, edit |
| `crates/rf-player` | DirectLook's video and audio player |

The interface is built with [GPUI](https://gpui.rs), the framework behind the Zed editor.

Bug reports and pull requests are welcome.

## Release notes

What this fork adds over upstream. The living copy lives in
[docs/fork-release-notes.md](docs/fork-release-notes.md); this section mirrors it.

Updates on top of upstream **v0.14.3** (merge base `18b54b3`, 2026-12-07),
branch `tomans-updates`. Compiled 2026-12-21.

Upstream has since shipped **v0.14.4**, **v0.15.0**, **v0.16.0** and
**v0.17.0**; all four are merged into this branch — the v0.15.0, v0.16.0 and
v0.17.0 merges are recorded below. Everything below describes the state of
`tomans-updates`.

### Drag and drop

- **Drag-and-drop rules with their own settings page** — what a drag does with
  each modifier: copy, move, link, ask, or off.
- **Fixed a crash while dragging over the sidebar**: the drag ghost's picture
  is rebuilt when the action badge toggles, and that can happen mid-paint,
  where the window answers with the sidebar's own font — the rebuilt picture
  then had another size and the app tripped its own consistency check. The
  picture now uses the font snapshotted when the drag starts, so it always
  composes to the same size.
- **Action badges on the drag ghost**: a `+` for copy, a link mark for link,
  no badge for move or ask. The badge sits below the pointer; the ghost canvas
  carries 20 px of slack so it is never clipped.
- **The badge answers the folder under the pointer, too**: dropping a file on
  a folder pane's background drops it into the folder being shown — and now
  the ghost's `+`/link badge follows that rule as well, not just the modifier
  keys. Held over another drive's folder (the list itself or one of its
  rows), the badge says copy when the drive rule says copy, with no key held.
- **The ghost shows the dragged item's own icon and name**, in the folder
  view's look — held steady (it no longer slides left when its icon swaps).
- **A selection's ghost is an icon grid**: dragging more than one file drops
  the name and shows the items' own icons in a square grid (2×2, 3×3, 4×4 …).
  Each icon is drawn at the size the file list shows icons at, clamped to
  16–64 px — never bigger than the original, readable even at the smallest
  sizes. Thumbnails keep their rounded corners; the action badge still sits
  below the pointer.
- **Drag cursor fixes**: the desktop's cursor follows the drag-and-drop
  settings and answers the modifier keys while the drag runs; on KWin the
  platform's default cursor is kept. Keys held when a drag leaves the window
  survive the trip outside and back; synthetic drag moves no longer hand the
  drag to the platform twice.
- A Ctrl drag holds the list still; right-button drag behaves like the left.
- **Same-folder drops**: dragging a copy into the folder it already lives in
  is allowed in copy mode, and copies are numbered `(1)`, `(2)`, … Moving into
  the same folder is still refused.
- **Extract items in the drop menu**: when at least one supported archive is
  among the dragged files, the drop menu (right-button drag, and the "Ask"
  action) adds **Extract here** and **Extract smartly**. Both act on the
  archives alone — other selected files are ignored. *Extract here* dumps
  every archive's contents as they are into the folder dropped on (no folder
  per archive); *Extract smartly* places each one smartly (as-is under one
  root or a single file, otherwise in a folder named after it). Password
  prompts, the Status Center's progress and cancel work as with the
  right-click menu.
- A second launch of rfiles can open its own window instead of focusing the
  first (setting).

### Toolbar, layout and Settings → Toolbars

- **The Status Center button animates while jobs run**: its icon becomes a
  loader circle spinning one turn per 0.9 s (the progress bar underneath is
  gone — progress is one click away in the panel). The loader stands still
  when every job is paused, the checklist returns when they are done, and a
  failure still turns the button red. The OS "reduce motion" setting is
  honoured: the loader is drawn still, with no frames.
- **Status Center**: a failed job's error now wraps onto as many lines as it
  needs instead of being cut off at the panel's edge — the full message, with
  the file path, is readable. And clicking the button while the panel is open
  closes it for good: the click-away layer and the button saw the same press,
  so the panel used to close and pop straight back open.
- **One card per file when copying or moving several**: each item gets its own
  card with its own progress, its current file's name, and its own pause and
  cancel buttons; cards complete as their files do. Items whose turn has not
  come yet wait at 0 % as "Copy Pending" / "Move Pending" (a clock, an empty
  track) and start on their own when the engine reaches them. A single file
  keeps its one card, and extraction already had one card per archive.
- **Settings → Toolbars**: a drag-and-drop editor for the command bar, the
  status bar and a shared button palette. A button lives in exactly one of the
  three and can be dragged between them, keeping its action; separators and a
  spacer can be placed anywhere on the bars; each bar has an on/off switch;
  each has a "Reset to default".
- The command bar and the status bar **render the configured items with their
  real actions**; overflow wraps to a second row instead of scrolling
  horizontally.
- **Internal terminal pane** toggled by a toolbar button that stays pressed
  while the pane is open; pressing it again closes the pane.
- **Settings → Layout → Preview sidebar and terminal**: whether the preview
  sidebar runs down to the bottom of the window (the default, terminal beside
  it under the file list) or the terminal spans the full width to the right
  edge, with the preview sidebar ending where the terminal begins.
- The **Layout button** got an icon and a tooltip; the Layout flyout stays
  right-aligned when the window is resized; its **Size slider** is draggable
  in all layouts. Toolbar dropdowns and the Appearance flyout stay pressed
  while their menu is open.
- The expandable-folders toggle lives in the command bar.
- The breadcrumb collapses only when the bar really runs out of room.

### Status bar

- With nothing selected, the **hovered file's or folder's name and size** show
  in the status bar; with a selection, the selection's summary.
- The single selected file's name and size; `Calculating…` while a copy or
  move scans the batch; an `Opening …` chip while an app launch is in flight,
  with the theme's busy cursor, like Dolphin.

### Settings

- **Settings opens as a tab of its own**: the side panel's gear, Ctrl+, and
  the "update available" button open a Settings tab in the window you are
  using instead of replacing the current view — your file tabs, split panes
  included, stay exactly where they are, and the Settings tab comes back on
  its own. Opening Settings again (or from the tray) brings the open Settings
  tab to the front instead of stacking another; with no window open (the tray,
  background mode) it still opens a window.
- **Toolbars** page (above).
- **General → Date format**: the pattern help is a standard collapsible card
  with the preset chips inside it; Settings search finds it while the card is
  closed, like every other expander.
- **Appearance → Desktop icons** is now a collapsible card with two
  sub-options — the side panel and **Overview**. With "Desktop icons in
  Overview" on, the Overview's Home card, pinned folders, drives, network
  shares and recent files carry the desktop's own pictures (the same pipeline
  the file list uses, with its caching); rfiles' glyphs stand in while an icon
  loads or when the setting is off.
- **Appearance → Terminal background**: the integrated terminal's screen can
  follow the app's theme (System) or be fixed to Dark, Light, Green (retro CRT)
  or Orange (retro CRT). The retro screens draw every colour in shades of
  their phosphor (green or amber) on a dark tinted screen, like a monochrome
  CRT; the cursor, selection and dim text follow each screen's colours.
- **Ellipsis position** (middle/end) for long names.
- **Settings search no longer overflows long descriptions**: the text between
  the highlighted words is one flex item each, and a flex item refuses to
  shrink below its content's unbreakable width — gpui measures a whole line of
  text as that width, so a long description ran past the row's edge (over the
  page label) instead of wrapping. The runs can shrink now and wrap inside
  their own width, like the description on the setting's own page.
- **Scrollbars**: the sidebar and the Overview page get scrollbars when their
  contents outgrow the window; Settings pages scroll horizontally below 500 px
  content width with the vertical scrollbar always reachable, DPI-aware.

### File list, columns and Trash

- **Columns** resize from their right edge, like a table; the Name column's
  width is saved; grid sizes got four stops (the smallest dropped); stray 1 px
  lines around grid icons removed.
- **Trash**: the page gets column headers, a scrollbar and the desktop's
  icons; the desktop's Trash link (`trash:/`) opens it here; symlinks are
  followed to the file system the item really lives on; `Format…` appears only
  for drives that really are external.
- One column header for the folder and the Trash.
- **Folders inside archives show a folder icon**: a member folder of a zip
  has no path on disk, so the icon loader used to fall back to a generic
  *file* icon — the item looked like an extensionless file instead of a
  folder. Archive folders now get the plain theme folder icon, in the details
  list and the grid alike.
- The **Details (preview) pane** scrolls with a vertical scrollbar when its
  content is taller than the pane — shown while scrolling and fading out like
  the file list's, following the "Show scrollbar" setting. It starts at the
  top for each newly focused item.
- **Pane-edge dragging no longer touches the file list**: while the preview
  sidebar, the terminal pane, the sidebar, a split or a column edge is being
  dragged, the file list ignores mouse events — no row gets selected, no
  marquee runs and no hover lands under the pointer. The handles also swallow
  their own press, so grabbing one no longer selects the row beneath it.
- **The preview sidebar stops growing instead of vanishing**: dragging its edge
  used to make it disappear once it grew past the width where the file list
  would lose its minimum room; it now stops right there (the list keeps its
  room, the preview keeps its place).
- **Properties window**: the title bar no longer repeats the title text
  (`name — Properties`); the window title still names the window in the
  taskbar. The item's icon and the editable name field now sit directly in
  the title bar row (the tabs start right below), so the empty band above the
  content is gone and everything moved up. Renaming from Properties still
  works.
- **Properties tabs** now look like a classic property sheet: flat,
  equal-width tabs across the full window width — the selected one is tinted
  with the accent and has a blue line along its top, the others are plain
  with thin vertical dividers between them (works in light and dark themes).
- **Properties header**: the item's icon is larger (44 px) and sits in its own
  roomy box with a wider gap before the name field, inside a taller header row
  (64 px); the name field is slightly taller with more padding.

### Apps, startup and stability

- **Dual-pane tabs survive a restart**: the session now saves each tab's right
  pane as well — a tab you left split comes back split, with both folders where
  you left them. (Before, only the left pane's folder was saved, so a dual pane
  was forgotten between launches.) Settings files from before this change load
  fine; their sessions come back single-pane, as before.
- **Copies to network and FUSE mounts no longer die on the fast path**: copying a file whose
  `copy_file_range` the kernel path can't do (an SMB mount through kio-fuse answers *Inappropriate
  ioctl for device*, for one) now falls back to plain reads and writes instead of failing — the
  fallback used to cover only four specific error codes. And a mount that won't `fdatasync` no
  longer sinks a big copy: the checkpoint is skipped (a resume starts from the last one that did
  sync) while the bytes keep flowing.
- **Copies and moves to network mounts no longer vanish at the finish line**: the bytes arrived,
  but the fast engine counted a refused `chmod`/`utimensat` (kio-fuse answers *Inappropriate ioctl
  for device*) as a failed copy and deleted the file it had just copied — and the fallback engine
  died the same way, because `std::fs::copy` insists on setting the destination's mode. Both now
  keep the file and treat the times and mode as best effort, like their folder paths always did.
  Moves also verify the copy before removing the source, and the quick check compared the
  modification time — which a network mount will not keep — so a good copy failed verification and
  the move was refused. The quick check now accepts a copy the mount stamped with its arrival time
  (newer than the source's) on the size alone — the write engine reports every write error itself,
  and reading the bytes back would add minutes after the progress bar reached 100%. Only the full
  check, asked for in Settings, reads the bytes back; a source that changed since its copy is
  still refused either way.
- **Deleting from network mounts works**: the Trash spec puts a mount's trash at the top of
  that mount — and a FUSE mount's synthetic root (kio-fuse, gvfs) takes nothing at all, no
  folder creatable there — so every "Move to the Trash" on an SMB share failed with "no trash
  on this drive". The trash now goes to the highest folder under the mount that will hold one
  (a Synology home, say), and is remembered so the Trash view finds it again and restores
  from it. Permanent delete (Shift+Delete) worked already and is unchanged; nothing is copied
  across file systems, as the spec requires.
- **Extraction no longer refuses network folders**: the free-space check before
  unpacking read the mount's free bytes, and SMB shares mounted through kio-fuse
  or gvfs report no capacity at all (zero blocks, zero free) — every extraction
  there failed with "Not enough space" although the server had room. A mount
  that reports no capacity now counts as unknown and the check is skipped; a
  drive that really is full still reports its blocks and is still refused.
- Apps launch through **KIO's `kioclient`** when the system has one; a stale
  X11 cookie is refreshed from the live session; an **error box** shows when
  an opened app fails to start or dies at once; fixed the crash on every
  finished app launch (no cursor nudge outside paint).
- **Window resize**: the window freezes during a drag-resize, the folder panes
  blank while it runs, refresh is capped at 10 steps per second, and the GPU
  targets are no longer reallocated per resize step.
- **Startup**: the two known-harmless stderr warnings are silenced.

### Internationalisation and tests

- The Turkish locale is updated with every new string; all new user-facing
  strings are registered for translation.
- Upstream **v0.15.0 is merged into this branch** (merge commit
  `64993ed`): pinned and named tabs, dual-pane path bars, foldable sidebar
  sections with recent folders, the `re:` filter, folders-from-a-list,
  "Move to a folder", nested archives with the Extract button on the command
  bar, CSV preview, the grid's size-under-name, and more.
- Upstream **v0.16.0 is merged into this branch** (merge commit
  `43d323c`): document and picture converters with their choice prompts, a
  disk-duplicate finder, sidebar folder groups, Total Commander's marking
  keys (a setting; Insert marks the item under the cursor), the Photos
  layout, Compare panes (Shift+F2) with per-file marks, multi-column sort —
  Shift+click on a column header, wired into the fork's own header component
  with numbered marks — spring-load, which opens a folder when a drag hovers
  it, and per-column widths in the Columns view: drag a column's right edge,
  double-click to fit, the width defaulting to the Size slider's.
- Upstream **v0.17.0 is merged into this branch** (merge commit
  `359cac4`): `rfiles convert <files…> --to <format>` from a terminal,
  convert dialogs that remember their settings ("Remember these settings"),
  the ICO dialog offering only icon sizes, a switch to open the rename box of
  a new item (on by default), F5 keeping selection and scroll place, a
  draggable preview-picture height (wrapping the fork's shell-icon fallback),
  Back and Forward inside Disk usage, the locale's date format offered first
  as a preset, close tabs to the right/left in the command palette, the
  Xwayland fallback, and converter, 7z, date, tag, sort and dropdown fixes.
- 265 rf-app + 3 ui_strings, 227 rf-linux and 109 rf-core (+ 4 property)
  tests pass.

## Thanks

To Özer Güzel and everyone behind [rustyfiles](https://github.com/gelenmedya/rustyfiles),
which rfiles grew out of. rustyfiles credits [Files](https://github.com/files-community/Files),
[GPUI](https://gpui.rs) and [Zed](https://github.com/zed-industries/zed),
[gpui-kit](https://github.com/longbridge/gpui-kit), [QuickLook](https://github.com/QL-Win/QuickLook),
UnRAR's source, and many crates. On Linux, rfiles also uses
[ksni](https://github.com/iovxw/ksni), [ashpd](https://github.com/bilelmoussaoui/ashpd),
[zbus](https://github.com/dbus2/zbus), [notify](https://github.com/notify-rs/notify),
[jxl-oxide](https://github.com/tirr-c/jxl-oxide), poppler, libavif, libheif, FFmpeg, UDisks2,
kio-fuse and GVfs.

## License

MIT, see [LICENSE](LICENSE). The file keeps rustyfiles' copyright notice next to rfiles' own.
