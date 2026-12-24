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
#!/bin/sh
# rfiles launcher for native Wayland sessions.
#
# Plasma's task manager ties a window to a .desktop file by the resolved
# executable name of the client process; a binary named "rfiles" matches
# rfiles.desktop, and the taskbar then shows the application icon instead of
# the per-folder icon rfiles sends over xdg_toplevel_icon. Launching through
# a hardlink named ".rf-native" keeps the same inode under a name that does
# not match, so the taskbar wears the folder icon.
#
# cargo replaces target/debug/rfiles with a new inode on every build, so
# re-link whenever the two inodes differ.
SRC=/home/tim/code/rfiles/target/debug/rfiles
LINK="$HOME/.bin/.rf-native"
if [ ! -e "$LINK" ] || [ "$(stat -c %i "$SRC" 2>/dev/null)" != "$(stat -c %i "$LINK" 2>/dev/null)" ]; then
	ln -f "$SRC" "$LINK" || exit 1
fi
exec "$LINK" "$@"
```

Usage: `rf /home/tim/Downloads` — same binary, same window, native Wayland, and
the taskbar wears the folder's icon. Notes:

- The hardlink is a *copy of the name*, not of the bytes: one inode, no extra
  disk. `cargo build` replaces `target/debug/rfiles` with a new inode, and the
  wrapper's inode check re-links on the next run, so a rebuilt binary is picked
  up without manual steps.
- The wrapper is per-machine tooling, not part of the build; nothing in the
  repository depends on it.
- `ps`/`pgrep` show the process as `.rf-native` (the kernel's comm comes from
  the exec'd file); use `pgrep -f rf-native` to find it.
- The menu entry and the installed binary (`/usr/lib/rfiles/rfiles`) are
  unaffected, and XWayland sessions show the folder icon with the real name
  either way.

## Upstream

Not filed yet. The report belongs at bugs.kde.org → plasmashell → Task Manager
(KWin for the protocol side): an explicitly set `xdg_toplevel_icon` should not
be overridden by an application icon found through pid/executable-name
heuristics. Context worth citing: bug 459735 discusses the icon policy, and
Coldplate PR 119 reports the same app-icon-over-window-icon split on Plasma
6.8.1. Until then, native Wayland sessions on Plasma wear the app icon unless
launched through a non-matching executable name, as above.