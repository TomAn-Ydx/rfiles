Tabs can be pinned and named, dual pane shows each pane's path, the sidebar can fold its sections and list recent folders, and archives nested in archives now open.

## What's new since 0.14.4

- **Tabs.** Right-click a tab to **Pin** it (it keeps a small slot at the left and can't be closed by accident) or **Rename** it. Open tabs, pins and names survive the restart after an update. Two new settings, both off by default: new tabs can open beside the current one, and opening a folder that is already open in a tab switches to that tab.
- **Dual pane.** Each pane shows its own path above it, and a click on any folder in the path goes there. Optional Back and Up buttons on each pane. You can choose which pane closes when dual pane is switched off: the right one, the left one, or the one not in use.
- **Sidebar.** Click a section heading to fold it. **Recent folders** (Settings → Sidebar sections; off, 5 or 10) lists the folders you visited last, under the pins.
- **Files and folders.** The filter takes a regular expression after `re:`. **New → Folders from a list…** makes a folder for each line you type. The right-click menu can show **Move to a folder** (Settings → Context menu options). Tags follow files and folders when they are moved. An optional `..` row at the top of the list goes up a folder. Clicking a group heading selects its files.
- **Archives.** A ZIP inside a ZIP (or any archive inside another) opens like one on disk. Inside an open archive the command bar has an **Extract** button. Extracting stops before it starts when the destination doesn't have the space.
- **Preview pane.** CSV and TSV files show as a table.
- **Columns view.** Folders inside archives list their files in every column, the columns get a horizontal scrollbar, and dropping files on a side column moves them into that column's folder.
- **Grid view** can show each item's size under its name (a switch in Settings).
- **Command palette:** Toggle single-click to open.

**Updating:** from 0.8.0 or newer, Settings → About → Install (or the dot on Settings, or the status bar's "rfiles 0.15.0 available"). From 0.7.0 or older, install by hand once as below.

## Install

| System | File | Command |
| --- | --- | --- |
| Debian 12+, Ubuntu 22.04+ | `rfiles_…_amd64.deb` / `_arm64.deb` | `sudo apt install ./rfiles_*.deb` |
| Fedora | `rfiles-….x86_64.rpm` / `.aarch64.rpm` | `sudo dnf install ./rfiles-*.rpm` |
| openSUSE | the same `.rpm` | `sudo zypper install ./rfiles-*.rpm` |
| Arch, CachyOS, Manjaro | `rfiles-git-…-x86_64.pkg.tar.zst` | `sudo pacman -U ./rfiles-git-*.pkg.tar.zst` |
| Any distribution | `rfiles-….x86_64.flatpak` / `.aarch64.flatpak` | `flatpak install --user ./rfiles-*.flatpak` |

Optional extras for previews and drives: poppler (PDFs), libavif / libheif tools (AVIF, HEIC), LibRaw (camera RAW), FFmpeg (older video formats), udisks2 (mounting drives), kio-fuse or gvfs (network locations), git (git status). The [README](https://github.com/benjaminfenech/rfiles#optional-extras) lists the package names for each distribution.

There is no Windows build. For Windows, use [upstream rustyfiles](https://github.com/gelenmedya/rustyfiles/releases).
