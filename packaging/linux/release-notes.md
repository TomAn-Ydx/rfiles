The Columns view is steadier, the address bar can show more buttons, and there are new ways to work with tabs, selections and renames.

## What's new since 0.14.3

- **Columns view.** A click on a row in a side column no longer gets lost, and side columns use your icon theme like the current column. Opening an empty or slow-loading folder keeps the columns, and its column says "This folder is empty" or "Loading…". A side column now shows what the folder holds after you change it, such as a folder you just created.
- **Address bar buttons.** Settings has a new "Address bar buttons" section. You can add buttons for showing hidden items, split view and swapping the two panes, or hide the command palette and search buttons. Nothing changes unless you turn them on.
- **Tabs.** Ctrl+PageDown and Ctrl+PageUp switch to the next and previous tab. The tab menu has **Close duplicate tabs**.
- **Selection.** **Select the same type** (right-click menu and command palette) selects every shown item with the same extension as the selection. Ctrl+Shift+click adds a range to the selection instead of replacing it.
- **Details view.** Right-click a column header for **Size all columns to fit**. Holding a drag near the top or bottom of the list scrolls it.
- **Renames and copies.** A bulk rename that gives several items the same name numbers them: `Holiday (1).jpg`, `Holiday (2).jpg`. When a single file already exists, **Under another name…** keeps both files and lets you type the new name.
- **Grouping by date** adds In the future, Last week, Last month and Last year.
- **Properties window** follows the background setting (Mica, Mica Alt, Acrylic, Solid) like the main window.
- **German:** the home folder is called "Persönlicher Ordner".

**Updating:** from 0.8.0 or newer, Settings → About → Install (or the dot on Settings, or the status bar's "rfiles 0.14.4 available"). From 0.7.0 or older, install by hand once as below.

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
