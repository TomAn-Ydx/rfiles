Convert pictures from a terminal, have the convert dialogs remember their settings, and rename new items right away, plus a round of fixes from upstream.

## What's new since 0.16.0

- **`rfiles convert`.** `rfiles convert <files…> --to <format> [--quality 1-100] [--max <px>]` converts pictures from a terminal, the same way as the right-click Convert. New files go beside the originals. Note that `rfiles convert` no longer opens a folder called `convert`; use `rfiles ./convert` for that.
- **Convert dialogs remember.** Shift+click a picture, audio or table format and the dialog's last row, "Remember these settings", keeps your choices for that format, also for a plain click. ICO offers only icon sizes (256 down to 16 px).
- **Rename a new item right away.** A new folder, text file or template opens its name for editing (Settings → Files, on by default).
- **F5 keeps your place.** Reloading a folder keeps the selection and the scroll position.
- **Preview pane.** Drag the line under the picture to change its height.
- **Disk usage.** Back and Forward (toolbar, Alt+Left/Right, mouse side buttons) step up and down through its folders before leaving the view.
- **Dates.** The system locale's date format is offered first among the date presets, marked "(system)".
- **Tabs.** Close tabs to the right or left are in the command palette, so they can have keyboard shortcuts.
- **Wayland.** When the compositor won't open a window, rfiles opens it through X11 (Xwayland) instead of quitting.

## Fixes

- Converting: FLAC files with a short last block, landscape Word and OpenDocument pages to PDF, Windows-1254 CSV files, and files with very long names.
- Cancel stops a 7z at once, even while its last chunks are being compressed.
- Files from before 1970 show their real date, and an unknown date in a rename pattern stays empty.
- Tags follow the files inside a folder that is renamed or moved.
- "60 min ago" now reads "1 h ago", and sizes round cleanly ("100 KB", not "100.0 KB").
- Sorting by name is faster in large folders.
- A dropdown closes when the page scrolls under it.

**Updating:** from 0.8.0 or newer, Settings → About → Install (or the dot on Settings, or the status bar's "rfiles 0.17.0 available"). From 0.7.0 or older, install by hand once as below.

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
