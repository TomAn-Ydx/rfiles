# rfiles — tomans fork: release notes

Updates on top of upstream **v0.14.3** (merge base `18b54b3`, 2026-12-07),
branch `tomans-updates`. Compiled 2026-12-21.

Upstream has since shipped **v0.14.4**, **v0.15.0**, **v0.16.0** and
**v0.17.0**; all four are merged into this branch — the v0.15.0, v0.16.0 and
v0.17.0 merges are recorded below. Everything below describes the state of
`tomans-updates`.

## Drag and drop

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

## Toolbar, layout and Settings → Toolbars

- **A folder can wear a picture of its own, chosen in the app**: click a
  folder's icon in its Properties (the hand cursor says so) and a
  Dolphin-style picker opens — every installed icon theme in a dropdown,
  categories and a search box over its pictures, Browse… for a picture of
  your own, and the grid fills as it decodes. The picker's OK only stages
  the choice: the Properties window previews it in its header, and nothing
  is written until you press that window's OK or Apply — which writes the
  folder's `.directory` file, the freedesktop way, so the desktop and other
  file managers show the same picture and the file list picks the new
  picture up at once. Pressing Cancel instead closes the window and leaves
  everything exactly as it was. Folders only — Linux has no standard
  per-file picture. The picker is a proper OS-native modal window: the
  desktop blocks the window it was launched from — its owner, the
  Properties window — while the picker is open, and lets that window work
  again the moment the picker closes. The Properties window is modal in the
  same way: while it is open the desktop blocks the main window it was
  opened from, and lets it work again when Properties closes. The picker
  wears the eyedropper (pipette) icon in the taskbar and window switcher.
  Cancel (or the close button) returns without changing anything.
- **The taskbar icon follows the folder**: Plasma and friends show a grouped
  window's launcher icon instead of the window's own, hiding the per-folder
  picture rfiles paints as it navigates; the picture now travels as the X11
  `_NET_WM_ICON` property and, on native Wayland, over the `xdg_toplevel_icon`
  protocol. On Plasma 6.8 the task manager still overrides it with the
  application icon on native Wayland — it ties the window to `rfiles.desktop`
  through the client's executable name, whatever the app id — so native Wayland
  sessions start through the `rf` wrapper or under XWayland; `docs/TASKBAR_ICON.md`
  explains the trap, the wrapper, and the two matching dev desktop entries that
  keep *Pin to Task Manager* working after the window closes. (Flatpak keeps its
  own id — the sandbox requires it.)
- **The Properties window wears the item's own icon**: like the main window, it
  carries the picture of the file or folder it shows — a folder's `.directory`
  entry and well-known names, a file's MIME type's names, a drive's hard-disk
  picture — and follows the icon picker's staged picture, instead of the
  application's.
- **Well-known folders wear their own picture**: the tab strip, the window and
  the taskbar icon used the plain folder for every folder; they now resolve the
  same names the file list does — a folder's `.directory` entry, then the
  well-known folder it is (Pictures, Downloads, …), then the plain folder — so a
  Pictures tab no longer wears a yellow folder.
- **The icon picker wears the folder's picture**: as its own window and taskbar
  icon it now carries the picture of the folder it was opened from, exactly as
  the Properties window wears it, instead of the Lucide pipette.
- **Picker and Properties polish**: the picker's cell labels sit centred under
  their pictures and its footer buttons (Browse…, Cancel, OK) now wear the
  Properties window's button style and size — one shared helper, one size, one
  fill, one hover cue; the Properties window's Apply button no longer reacts to
  the mouse while it is disabled (nothing to apply yet), and the secondary
  buttons (Cancel, enabled Apply) show a visible hover fill — their resting
  fill was already the hover wash, so the old opacity nudge could not be seen.
  A folder's type now reads "Folder" rather than "File folder".
- **The address bar opens pasted files**: paste a file's path or a copied
  `file://` link (or type one) and press Enter — the file opens with its
  associated app exactly like a double-click does: the same "Opening …"
  chip, the same busy cursor, and the same alert when the app fails to
  start. The address bar then shows the contents of the folder that
  contains the file. A path that does not exist no longer errors: the
  address bar quietly falls back to the nearest folder above it and shows
  that. An existing folder still opens as usual.
- **A typed dot in the address bar brings up the dot folders** (Settings →
  Files and Folders → Appearance → Hidden items, on by default): typing `.`
  after a `/` includes names starting with a dot — `.config`, `.git` and the
  like — in the suggestion list even while hidden items stay off; a plain
  prefix like `/co` never mixes them in. Switched off, the list follows
  "Show hidden items" again.
- **The address bar's suggestion list has no eight-entry cap**: it completes
  every matching folder, and a list that outgrows the dropdown scrolls — the
  scrollbar stays in sight for as long as there is something left to see, and
  the Up/Down keys keep the highlighted entry in view.
- **Repeated slashes in the address bar are tidied**: the kernel reads `/home//tim` as
  `/home/tim`, and the address bar agrees now — a slash that would start such a run never
  lands in the box in the first place, and pasted ones collapse to a single slash when
  Enter is pressed. A leading `//` (a UNC share, `//server/share`) and a leading `file://`
  or `smb://` keep their slashes, as they must.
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
  Pause applies per card: pausing one pauses that file alone — the rest of
  the batch runs on, and resuming brings just that card back.
- **The flyout's heading reports the batch**: under the title, how many tasks
  run, the speed right now (bytes/s, files/s, or both added), and the ETA the
  slowest predictable card sets — paused cards step out of the numbers.
- **Cards carry their kind's logo**: a file copy shows Lucide's files, a
  folder copy its folders, and the two moves their arrow pictures — vector
  traces of the original art, bundled as SVG with a stroke thick enough to
  read at 16 px and tinted with the same colour the Lucide glyphs wear, so
  the four cards match); extraction
  and zip wear the file-archive, deletes the trash, and the converters the
  file-pen.
- **A speed graph in every card**: the chevron on a card opens its details —
  the current and the average speed, how much of the work is done, and a
  smooth curve of the speed: it fills the plot from the left for the first
  35 seconds, then the window slides and the old speed leaves at the left
  while the new enters at the right; the time axis stays pinned at 0–35 s
  instead of sliding with the data, the current point marked and its speed
  in a badge above it. Bytes per second where there is payload (copy, move,
  extraction, archive conversion), files per second where there is not
  (delete, picture/text/table/audio conversion); the curve freezes where a
  finished operation ended; a paused one keeps running, falling to zero.
  The vertical axis grows with the speed and its
  labels are whole numbers. Dark and light themes carry their own colors.
  The list grows the same overlay scrollbar the file lists use while it
  scrolls.
- **Settings → Toolbars**: a drag-and-drop editor for the command bar, the
  status bar and a shared button palette. A button lives in exactly one of the
  three and can be dragged between them, keeping its action; separators and a
  spacer can be placed anywhere on the bars; each bar has an on/off switch;
  each has a "Reset to default".
- **The address bar takes any command**: Settings → Toolbars → Address Bar is
  a drag row like the command bar's — any button the palette knows can stand
  on it, with its real action, in its configured order. The hidden buttons wait
  in the shared Command Palette under the bars, and the split view button is
  gone for good (the command bar's dual pane is the same action). The address
  bar keeps its search box, and its on/off is the search icon's own click on
  this card — the icon reads Search: On, and turns into a grey search-x when
  off — while the old Layout toggles and the address bar's own palette migrate
  over.
- **The address row's middle is a breadcrumb that doubles as the address
  field**: at rest the capsule shows the path as clickable segments, a `›`
  chevron before each opening a dropdown of the folders beside it — the one at
  the head of the row the drives — carrying their desktop pictures while
  Settings → Appearance → "Desktop icons" is on. A click on the capsule — or
  Ctrl+L, or the command palette — turns it into the typing field with folder
  suggestions; the search magnifier moved beside it, right of the field. The
  Toolbars page previews the same row in its Address Bar card — nav buttons,
  field and your buttons — and the page's one explanation sits under the
  heading.
- **The address bar's navigation buttons are real buttons**: Back, Forward,
  Up and Refresh join the command universe — dragged onto the bar and back
  off into the palette like any other — and the "#spacer" item of the address
  bar list is the address field itself: the buttons before it stand left of
  the field, the ones after right, the field stretches between them and the
  search magnifier stands next to the field. An old list migrates once: its
  buttons right of the field, the nav left of it.
- **The Toolbars chips explain themselves**: hovering a button chip shows its
  name and a one-line explanation of what it does — the rule and the spacer
  too.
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
- **Menus scroll and give up the window**: a menu level taller than the screen
  grows a vertical overlay scrollbar (the mode from Settings → Layout →
  Scrollbar behavior); alt-tab or a click in another app closes the open menu
  with the window losing focus.
- **Flyouts and menus occlude the file list behind them**: while the Layout
  panel, a toolbar menu or the Status Center flyout is up, its full-window
  layer swallows hover and clicks — no row lights up under the pointer;
  closing the panel, menu or flyout hands the pointer back. The address
  bar's suggestion list likewise no longer passes hover and clicks through
  to the rows behind it.

## Status bar

- With nothing selected, the **hovered file's or folder's name and size** show
  in the status bar; with a selection, the selection's summary.
- The single selected file's name and size; `Calculating…` while a copy or
  move scans the batch; an `Opening …` chip while an app launch is in flight,
  with the theme's busy cursor, like Dolphin.
- **The terminal button's key hint follows Settings**: the status bar's
  terminal button and the terminal pane's hide button now show the key the
  terminal is bound to — your custom binding from Settings → Keyboard
  shortcuts, or the built-in F4 — instead of a hardcoded hint.

## Settings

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
- **A folder's own picture now carries into its tab and the window icon**: a
  folder that customized its icon (its `.directory` entry, the freedesktop way)
  shows it in the tab strip and as the window/taskbar icon too, with the
  Desktop-icons setting on — the same pipeline and caching the rows use; a
  folder without its own entry keeps its kind's picture (house for home,
  server for a network share, …).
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
- **Scrollbar behavior is a setting of its own**: Settings → Layout →
  Scrollbar behavior picks whether the scrollbars are *always* there — a bar
  whenever the surface overflows, away when it fits, the default — or only
  *while scrolling*, appearing while the surface moves and fading out after.
  It governs every scrollbar: the file lists, both side panels, the Overview,
  Settings, Properties, the preview, Trash, the Status Center, the icon
  picker and the dropdowns.
- **Scrolling at the fast settings is 30% faster**: "Fast" and "Faster" in
  Settings → Scrolling now move the lists, previews and menus 2.6 and 3.9
  times as far as the system does, where they moved 2 and 3.

## File list, columns and Trash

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
- **Context menu: "Show target"**: for a symbolic link, the entry opens the
  folder holding the target with the target selected in it; hide it under
  Settings → Context menu. The target resolution lives in one shared helper,
  used by the "Link To" rows below, too.
- **Preview pane and Properties: "Link To"**: both show where a symbolic link
  points, right under the path row — the target as stored, or resolved against
  the link's own folder when it is relative.
- **Preview pane: Path, Resolution, Duration and Location**: the Location row
  is now called Path; pictures and videos gain a Resolution row — a picture's
  size as its own EXIF orientation leaves it, a video's read from its container
  alone, for every format the player's own demuxers open without FFmpeg. Videos
  also show their Duration, and a picture whose EXIF carries a GPS position gets
  a Location row: the coordinates behind a map pin that opens them in Google Maps.
- **Hover tooltips in the list views**: resting the pointer on a row or a
  tile shows the item's full name in Details, Columns and every grid style,
  so a truncated label can always be read in full.
- **Sidebar items show their real path on hover**: the tooltip names the path
  behind a place's label — Home, a pin, a drive, a share — so a place can be
  told from where it is; the rail, which shows no label at all, most of all.

## Apps, startup and stability

- **Dual-pane tabs survive a restart**: the session now saves each tab's right
  pane as well — a tab you left split comes back split, with both folders where
  you left them. (Before, only the left pane's folder was saved, so a dual pane
  was forgotten between launches.) Settings files from before this change load
  fine; their sessions come back single-pane, as before.
- **Same layout in both panes** (Settings → Dual pane, on by default): changing
  the layout in one pane of a split tab — Details, Grid, Cards, List, Photos or
  Columns — changes it in the other at once; switched off, every pane keeps its
  own.
- **rfiles can pick a file for scripts**: `rfiles --pick-file`,
  `--pick-folder` and `--pick-files` open the Open dialog on its own — the
  same picker the portal backend uses — and print the chosen paths on
  stdout, one per line; the exit status is 0 when something was picked, 1
  when the window was closed. `--title=…` names the window, and a folder or
  file as the second argument opens the picker there. Its address bar is the
  browser's own, editable: type a path with completions under it, Enter to go
  there. `--filter=…` (repeatable) offers the types the File type row switches
  between: `*.png;*.jpg`, or `Images:*.png;*.jpg` with a name for the row.
- **The picker carries a toolbar of its own**: right-aligned above the address
  bar — expandable folders, sort and group, layout. These settings belong to
  the picker alone: what changes there never reaches the browser, and what
  changes in the browser never reaches there. The row that repeated the window
  title inside the window is gone.
- **The picker carries the dialog's two boxes**: Name — filled with whatever
  is selected, and on opening a name typed in it is taken when it is a file in
  the folder in view — and File type: the types the calling window passed, of
  which the chosen one filters the files while the folders stay for navigating,
  and an Other type: the box beside the dropdown takes the patterns in the same
  text `--filter` takes, and the list follows as it is typed.
- **The picker's side panel is the browser's**: the same sections — Recent,
  Home, Pinned, Drives, devices, Cloud and Linux, Network — with the same
  headings, icons (the desktop's own pictures when that setting is on) and row
  looks, and clicking one goes there. Where the browser shows its Overview, the
  picker shows **Recent**: the recently used files (folders, when picking a
  folder), newest first — and with nothing saying where to start, the picker
  opens on it.
- **The picker's side panel scrolls**: when its sections run past the bottom
  of the window, the panel gets a scrollbar of its own — shown while scrolling
  it and fading out after, exactly like the browser's, under the same
  Settings → Layout → "Show scrollbar".
- **The recent list is a file browser of its own**: it opens as a proper folder
  view — the toolbar's sort and group, layout, the details header (Name, Size,
  Date) and the same rows with their icons, sizes and dates as any folder's
  listing; what is selected is what Open takes, and a double click picks it
  right there. In the browser, the Overview's **Recent** heading opens the same
  view for the recently used files and folders.
- **Recent and search show where things are**: their details view carries the
  Location column — each row's parent folder — by default, with no setting to
  turn on: there, the column that is Type in folders becomes the place column
  (as it already did for search, and now for the recent list too), shown even
  when Settings has the Type column off, since there it is about *where* an
  item is, not *what* it is — and it stands right after the Name column.
  Hovering a row in the recent list shows its complete path.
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

## Internationalisation and tests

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
- 272 rf-app + 3 ui_strings, 228 rf-linux and 109 rf-core (+ 4 property)
  tests pass.