Files can be converted from the right-click menu, two panes or two files can be compared, and there are new Photos and Quick jump views, folder groups, vertical tabs and a Duplicates finder.

## What's new since 0.15.0

- **Convert.** Right-click pictures, documents, tables, audio or archives for **Convert**. Pictures go to JPEG, PNG, WebP, AVIF, JPEG XL, TIFF, GIF and more, or into a PDF. Text, Markdown, HTML, DOCX, EPUB and ODT convert to each other and to PDF. PDF pages become pictures. CSV, XLSX, ODS and JSON tables convert to each other. Audio goes to MP3, FLAC or WAV. Archives go to ZIP, 7z or tar.zst. Shift+click a format for its options. The original is never replaced. (Settings → Context menu options → Convert.)
- **Compare.** Shift+F2 marks what differs between the two panes, optionally including subfolders and file contents, and **Select what's different** selects what to copy across. Space with two files selected shows them side by side, with the changed lines marked; Settings can show the same comparison in the preview pane.
- **Photos view** (Ctrl+Shift+6) lays pictures and videos out in rows at their own shapes, grouped by month.
- **Quick jump** (Ctrl+G) opens open, pinned, recent or indexed folders and files as you type.
- **Disk usage** has a **Duplicates** tab that finds extra copies of files and moves them to the Trash, with Ctrl+Z to undo.
- **Sorting.** Shift+click a Details column header to sort by up to four columns.
- **Sidebar folder groups** under names of your own (Settings → Sidebar sections).
- **Tabs in a column** at the left of the window, which can collapse to icons (Settings → Vertical tabs).
- **Drag and drop.** A drag that rests on a folder opens it (Settings → Files).
- **Keyboard.** Optional Total Commander keys (F5–F8, Insert, Space, *), and Tab can move focus between the tabs, the sidebar and the panes.
- **Status bar** can show the total length of the selected audio and video files.
- **Sound** when a long copy or move finishes (Settings).
- **Screen readers** (Orca) can read the file list, tabs, sidebar and toolbar.

**Updating:** from 0.8.0 or newer, Settings → About → Install (or the dot on Settings, or the status bar's "rfiles 0.16.0 available"). From 0.7.0 or older, install by hand once as below.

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
