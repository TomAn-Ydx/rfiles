# Draft pull request — tomans fork updates on top of v0.14.3

> Working draft for the PR to `benjaminfenech/rfiles`. Before the real PR:
> strip the two TEMPORARY drag-debug-logging commits (`da10ad7`, `bc2c8d0`),
> commit the pending work, and merge/rebase onto current `main` (upstream has
> since shipped 0.14.4–0.16.0 — the overlap was analysed and is tractable:
> 12 conflicted files, ~71 hunks, concentrated in `folder_view.rs` and
> `workspace.rs`; no vendor or drag-file conflicts).

---

**Suggested title:** Fork updates on top of v0.14.3: drag & drop rules, a Toolbars editor, status-bar and Settings improvements

**Suggested base/head:** `main` ← `tomans-updates` (from Tim's fork)

---

Hi Benjamin — thank you for rfiles! We run a fork (`tomans-updates`, based on
v0.14.3) that carries about 60 commits of our own changes and fixes. The full
list is in [`docs/fork-release-notes.md`](fork-release-notes.md) on the
branch; here is the summary.

## What the fork adds

### Drag and drop
- Drag-and-drop rules with their own settings page (copy / move / link / ask /
  off per modifier).
- Action badges on the drag ghost (`+` for copy, a link mark for link); the
  ghost shows the item's own icon and name in the folder view's look.
- Drag-cursor fixes: the cursor follows the settings and answers modifier
  keys mid-drag; held keys survive a trip outside the window; KWin keeps its
  default cursor.
- Same-folder drops allowed in copy mode, with `(1)`, `(2)`, … numbering.
- A second launch can open its own window (setting).

### Toolbar, layout, Settings → Toolbars
- A drag-and-drop editor for the command bar, the status bar and a shared
  button palette: buttons move between the three keeping their action,
  separators and a spacer are placeable, both bars have on/off switches and
  reset; overflow wraps instead of scrolling.
- The internal terminal pane gets a toolbar button with a pressed state.
- Layout button icon + tooltip, right-aligned flyout on resize, draggable Size
  slider in all layouts.

### Status bar
- Hovered file/folder name·size when nothing is selected; `Calculating…`
  during batch scans; an `Opening …` chip with the busy cursor during app
  launches.

### Settings
- Date-format pattern help as a standard collapsible card (searchable while
  closed).
- Desktop icons as a collapsible card, plus a new "Desktop icons in
  Overview" option: the Overview's pins, drives, network shares and recent
  files use the desktop's pictures.
- Ellipsis position; scrollbars for the sidebar, the Overview and Settings
  pages (horizontal below 500 px content width, vertical always reachable,
  DPI-aware).

### File list, columns, Trash
- Columns resize from their right edge (Name column width saved); grid size
  stops cleaned up; Trash page headers, scrollbar, desktop icons, `trash:/`
  support, symlink-following; `Format…` only for external drives.

### Stability
- App launches via KIO's `kioclient`, live X11 cookie refresh, error box on
  failed launch, crash fix on finished launches; resize freeze/redesign;
  startup stderr silencing.

## Notes for the discussion

- The branch is based on v0.14.3; we plan to merge your 0.14.4–0.16.0 into it
  (we've mapped the conflicts) before this becomes a final PR.
- Some pieces are fork-specific (our Turkish locale updates, the Toolbars
  editor). If a single large PR isn't welcome, we're happy to split out
  self-contained fixes instead — for example the same-folder copy numbering
  in `rf-linux` and the startup stderr fix touch files you haven't changed
  and would apply cleanly.
- Which parts would you like upstreamed, and in what shape?