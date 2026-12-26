# The taskbar icon on Linux, and why native Wayland needs a launcher wrapper

Recorded 2026-12-24 on CachyOS with KDE Plasma 6.8.4 / KWin 6.8.4 (Wayland session,
single 3840x2160 panel at 209% scale), after a long investigation into why the
taskbar showed the application icon instead of the folder's picture.

## What the feature sends

rfiles repaints its window icon as it navigates: the current folder's picture,
rendered into six square premultiplied RGBA buffers (32/64/128 logical px at 1x
and 2x) plus the icon-theme name of that picture. Two transports exist:

- **X11 / XWayland** — the `_NET_WM_ICON` property on the window, set through
  xcb. This path needs nothing else: every taskbar that reads X11 window icons
  shows the picture.
- **Native Wayland** — the staging protocol `xdg_toplevel_icon_manager_v1`:
  `create_icon`, then `set_name` (the theme name), then `add_buffer` per buffer
  (both must happen before assignment — the object is immutable afterwards),
  then `manager.set_icon(toplevel, icon)` and a `wl_surface.commit` on the
  toplevel's own surface, because the assignment is double-buffered and only
  takes effect on that commit. KWin 6.7+ advertises the manager; 6.8.4 answers
  a bind with an `icon_size(96)` preference.

## How Plasma chooses the taskbar icon

plasmashell's task manager prefers an *application* icon over the window's own
icon whenever it can tie the window to a `.desktop` file (`WaylandTasksModel::
icon()` returns the app data's icon when it is not null). The tie is looked up
in `windowUrlFromMetadata()` (libtaskmanager/tasktools.cpp): StartupWMClass
matches, mapping rules, and — absolutely last — a fallback from the window's
pid (`servicesFromPid`), which ends up comparing the **client process's
executable** against the `Exec=` lines of installed desktop files.

## What was measured

A client-side wire capture (`WAYLAND_DEBUG=1`) shows the Wayland sequence above
leaving the app in exactly the protocol's required order, with no protocol
error and the connection alive — including a re-apply long after the window was
mapped and configured. The taskbar ignored it anyway. The discriminator, tested
four ways on the same build:

| Launch | argv[0] | resolved exe | Taskbar icon |
|---|---|---|---|
| real binary, XWayland | `…/rfiles` | `…/rfiles` | folder |
| real binary, native Wayland | `…/rfiles` | `…/rfiles` | **app** |
| renamed copy, native Wayland | `rf-probe` | `rf-probe` | folder |
| symlink, native Wayland | `rf` | `…/rfiles` | **app** |

Read together: the matcher is not the command line and not argv[0] — it is the
**resolved executable name** (`/proc/<pid>/exe`). XWayland escapes it because
the pid Plasma sees for an XWayland client is not the app's own, so no desktop
file matches and `_NET_WM_ICON` shows through. On native Wayland the app's own
pid is matched, its basename `rfiles` equals the `Exec=` token of
`rfiles.desktop`, and the app icon wins over the toplevel icon the protocol
carried — which is why the unmatched `app_id` ("rfiles-main") never helped here.
`taskmanagerrulesrc`'s `Settings/ManualOnly` was also tried (rule set, plasmashell
restarted): no effect on 6.8.4, it gates a different layer, and was reverted.

The conclusion: on native Wayland under Plasma 6.8, any binary whose resolved
executable name matches a desktop file's `Exec=` gets the application icon in
the taskbar, however correctly the client sends `xdg_toplevel_icon`. Without
patching Plasma, the executable name is the only lever.

## The `rf` wrapper

On this machine the build is launched on native Wayland through
`~/.bin/rf` (on PATH via fish's `fish_add_path $HOME/.bin`), a hardlink of the
same inode under a name that matches no desktop file:

```sh
#!/bin/bash
# rfiles launcher for native Wayland sessions.
#
# Plasma's task manager ties a window to a .desktop file by the resolved
# executable name of the client process; a binary named "rfiles" matches
# rfiles.desktop, and the taskbar then shows the application icon instead of
# the per-folder icon rfiles sends over xdg_toplevel_icon. Launching through
# a hardlink named ".rf-native" keeps the same inode under a name that does
# not match, so the taskbar wears the folder icon.
#
# Pinning needs a valid launcher URL too. The task manager derives it from
# the process metadata: normally an executable path, which KService cannot
# launch after the window closes. We point argv[0] at the icon-less metadata
# desktop file below. Its basename matches the real rfiles-dev.desktop in
# ~/.local/share/applications, so Plasma resolves the window's LauncherUrl to
# applications:rfiles-dev.desktop (a real, launchable entry), while the
# window itself gets no application icon and therefore keeps the folder
# picture. The real entry supplies the rfiles icon and Exec line for the
# pinned launcher once the window is closed.
#
# cargo replaces target/debug/rfiles with a new inode on every build, so
# re-link whenever the two inodes differ.
SRC=/home/tim/code/rfiles/target/debug/rfiles
LINK="$HOME/.bin/.rf-native"
META="$HOME/.bin/.rf-meta/rfiles-dev.desktop"
if [ ! -e "$LINK" ] || [ "$(stat -c %i "$SRC" 2>/dev/null)" != "$(stat -c %i "$LINK" 2>/dev/null)" ]; then
	ln -f "$SRC" "$LINK" || exit 1
fi
if [ ! -x "$META" ]; then
	echo "rf: missing executable metadata desktop file: $META (see docs/TASKBAR_ICON.md)" >&2
	exit 1
fi
# rfiles starts DirectLook from the running binary's own directory (ipc::exe
# looks for "directlook" next to current_exe), so ~/.bin needs one too. Here a
# plain symlink suffices — no desktop file fights over the name "directlook",
# DirectLook's current_exe resolves back into target/debug (its settings
# button finds rfiles there), and it always points at the newest build, so no
# inode check is needed.
ln -sfn /home/tim/code/rfiles/target/debug/directlook "$HOME/.bin/directlook"
exec -a "$META" "$LINK" "$@"
```

Usage: `rf /home/tim/Downloads` — same binary, same window, native Wayland, and
the taskbar wears the folder's icon. Notes:

- The hardlink is a *copy of the name*, not of the bytes: one inode, no extra
  disk. `cargo build` replaces `target/debug/rfiles` with a new inode, and the
  wrapper's inode check re-links on the next run, so a rebuilt binary is picked
  up without manual steps.
- The wrapper is per-machine tooling, not part of the build; nothing in the
  repository depends on it.
- The kernel's comm (and `ps`/`top`) is `.rf-native` (from the exec'd file),
  while the command line's `argv[0]` is the metadata desktop file path; use
  `pgrep -f rfiles-dev.desktop` or `pgrep -x .rf-native` to find it.
- The installed release menu entry and binary (`/usr/lib/rfiles/rfiles`) are
  unaffected; the dev build gets its own `rfiles (dev)` menu entry from the
  launcher desktop file below. XWayland sessions show the folder icon with the
  real name either way.

## Pinning the dev launcher to the taskbar

Before the pinning fix, right-clicking a running `rf` window and choosing *Pin
to Task Manager* stored `file:///home/tim/.bin/.rf-native`. That URL came from
the task manager's synthetic service for the client executable (the pid
fallback in `windowUrlFromMetadata`). It showed the folder icon while the
window was open, but after closing it had no `.desktop` service to resolve:
the icon fell back to `unknown`, and clicking it could not launch anything.

The fix uses two desktop files with the same basename, `rfiles-dev.desktop`:

1. **The real launcher entry** lives in
   `~/.local/share/applications/rfiles-dev.desktop`. It has
   `Exec=/home/tim/.bin/rf %U`, `Icon=rfiles`, and no `StartupWMClass`
   matching the app id. `LauncherTasksModel` resolves it when a pinned
   launcher needs its icon and launch target.
2. **The metadata entry** lives outside the application directories at
   `~/.bin/.rf-meta/rfiles-dev.desktop`, is executable (`chmod 755`), and has
   **no `Icon=` key**. It is not scanned by KService into the application
   database.

```ini
# ~/.local/share/applications/rfiles-dev.desktop
[Desktop Entry]
Type=Application
Name=rfiles (dev)
GenericName=File Manager
Comment=Dev build of rfiles with per-folder taskbar icon
Exec=/home/tim/.bin/rf %U
Icon=rfiles
Terminal=false
Categories=System;FileTools;FileManager;
MimeType=inode/directory;
Keywords=files;folders;explorer;browser;manager;
StartupNotify=true
Actions=new-window;

[Desktop Action new-window]
Name=New Window
Exec=/home/tim/.bin/rf --new-window
```

```ini
# ~/.bin/.rf-meta/rfiles-dev.desktop
[Desktop Entry]
Type=Application
Name=rfiles (dev)
GenericName=File Manager
Exec=/home/tim/.bin/rf %U
Terminal=false
NoDisplay=true
```

The wrapper sets the client's `argv[0]` to the metadata entry path with
`exec -a`. The task manager's pid fallback therefore builds
`file:///home/tim/.bin/.rf-meta/rfiles-dev.desktop`. When `appDataFromUrl`
reads that local desktop file, its basename finds the real entry by storage id
and resolves the window's `LauncherUrl` to
`applications:rfiles-dev.desktop` — so *Pin to Task Manager* saves a valid,
launchable application URL. Because the metadata path is not the real entry's
path, the icon is read from the icon-less metadata copy instead, leaving
`AppData::icon` null; `WaylandTasksModel::icon()` then falls back to the
window's `xdg_toplevel_icon`, preserving the per-folder picture.

While the app is running, the window and pinned launcher match and group;
once the window closes, the pinned launcher remains with the rfiles icon from
the real entry and clicking it runs `/home/tim/.bin/rf`, starting the wrapper
again. After creating or changing either file, rebuild the service cache with
`kbuildsycoca6 --noincremental`. If an old broken `.rf-native` pin is still on
the taskbar, unpin it and pin the running window again.

## Upstream

Not filed yet. The report belongs at bugs.kde.org → plasmashell → Task Manager
(KWin for the protocol side): an explicitly set `xdg_toplevel_icon` should not
be overridden by an application icon found through pid/executable-name
heuristics. Context worth citing: bug 459735 discusses the icon policy, and
Coldplate PR 119 reports the same app-icon-over-window-icon split on Plasma
6.8.1. Until then, native Wayland sessions on Plasma wear the app icon unless
launched through a non-matching executable name, as above.