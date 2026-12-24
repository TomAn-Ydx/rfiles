//! The Open/Save dialog other apps get when rfiles is their portal's FileChooser
//! (`rfiles --file-chooser-service`, see rf-linux `file_chooser`). One window per request:
//! places on the left, the folder list (a [`FolderView`] in picker mode) and, at the bottom,
//! the file name (saving), the file type and the buttons.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use futures::channel::oneshot;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::{Icon, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_core::history::Location;
use rf_linux::file_chooser::{Filter, Kind, Outcome, Pattern, Request};

use crate::folder_view::{FolderEvent, FolderView, GridStyle, ViewMode};
use crate::image_cache::ImageCache;
use crate::places::Places;
use crate::select_box::{Choice, select_box};
use crate::t;
use crate::theme::{self, Palette};
use gpui_kit::assets::IconName as L;

/// Pickers open now (the service quits once none has been open for a while).
static OPEN: AtomicUsize = AtomicUsize::new(0);

/// The service quits after this long with no picker open.
const IDLE: Duration = Duration::from_secs(120);

/// Starts answering the portal's calls in this (windowless) app: each opens a picker. Quits
/// when idle, and at once if another rfiles already serves the portal.
pub(crate) fn serve(cx: &mut App) {
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<(Request, oneshot::Sender<Outcome>, oneshot::Receiver<()>)>();
    let handler: rf_linux::file_chooser::Handler = std::sync::Arc::new(move |req, reply, close| {
        let _ = tx.unbounded_send((req, reply, close));
    });
    if let Err(e) = rf_linux::file_chooser::serve(handler) {
        log::warn!("{}: {e:#}", rf_linux::file_chooser::BUS_NAME);
        cx.quit();
        return;
    }
    let images = cx.new(ImageCache::new);
    let places = cx.new(Places::new);
    cx.spawn(async move |cx| {
        use futures::StreamExt;
        while let Some((req, reply, close)) = rx.next().await {
            let (images, places) = (images.clone(), places.clone());
            let _ = cx.update(|cx| open(req, reply, close, places, images, cx));
        }
    })
    .detach();
    // idle: no picker for a while
    cx.spawn(async move |cx| {
        let mut idle_since = Instant::now();
        loop {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            if OPEN.load(Ordering::Relaxed) > 0 {
                idle_since = Instant::now();
            } else if idle_since.elapsed() > IDLE {
                cx.update(|cx| cx.quit());
                break;
            }
        }
    })
    .detach();
}

/// What the command line asks for (`rfiles --pick-file` and friends).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// One existing file.
    File,
    /// One folder.
    Folder,
    /// Several existing files.
    Files,
}

/// The standalone picker — `rfiles --pick-file`, `--pick-folder`, `--pick-files`: the Open
/// dialog a script would reach for zenity or kdialog, in rfiles' own look. The chosen paths
/// go to stdout, one per line, and the process exits — 0 with a choice, 1 when the window is
/// closed or cancelled. No portal, no D-Bus: the request is built here, and the outcome never
/// leaves the process but the printer.
/// One filter's text, as the CLI's `--filter=…` and the "Other" box take it: the patterns
/// between `;` or `,`, and a name for the File type row before the first `:` or `|` when
/// that part holds no glob character (`Images:*.png;*.jpg`, `*.png;*.jpg`).
fn cli_filter(spec: &str) -> Option<Filter> {
    let cut = spec
        .find([':', '|'])
        .filter(|i| !spec[..*i].is_empty() && !spec[..*i].contains(['*', '?', '[', '\\']));
    let (name, pats) = match cut {
        Some(i) => (spec[..i].to_string(), &spec[i + 1..]),
        None => (spec.to_string(), spec),
    };
    let patterns: Vec<Pattern> = pats
        .split([';', ','])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| Pattern::Glob(p.to_string()))
        .collect();
    (!patterns.is_empty()).then_some(Filter { name, patterns })
}

pub(crate) fn pick_cli(ask: Ask, title: String, start: Option<PathBuf>, filters: Vec<String>, cx: &mut App) {
    let (current_folder, current_file) = match start {
        Some(p) if p.is_dir() => (Some(p), None),
        Some(p) => (p.parent().map(Path::to_path_buf), Some(p)),
        None => (None, None),
    };
    let req = Request {
        kind: Kind::Open,
        app_id: "rfiles-pick".into(),
        parent_window: String::new(),
        title,
        accept_label: None,
        multiple: ask == Ask::Files,
        directory: ask == Ask::Folder,
        filters: filters.iter().filter_map(|f| cli_filter(f)).collect(),
        current_filter: None,
        current_name: None,
        current_folder,
        current_file,
        files: Vec::new(),
        choices: Vec::new(),
    };
    let (reply, got) = oneshot::channel();
    // nothing takes the request back outside the portal, so the close receiver never fires
    let (close_tx, close_rx) = oneshot::channel::<()>();
    drop(close_tx);
    let images = cx.new(ImageCache::new);
    let places = cx.new(Places::new);
    if open(req, reply, close_rx, places, images, cx).is_err() {
        std::process::exit(1);
    }
    cx.spawn(async move |_cx| {
        let paths = match got.await.ok() {
            Some(Outcome::Picked { paths, .. }) if !paths.is_empty() => paths,
            _ => std::process::exit(1),
        };
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        for p in &paths {
            let _ = writeln!(out, "{}", p.display());
        }
        let _ = out.flush();
        std::process::exit(0);
    })
    .detach();
}

fn open(req: Request, reply: oneshot::Sender<Outcome>, close: oneshot::Receiver<()>, places: Entity<Places>, images: Entity<ImageCache>, cx: &mut App) -> anyhow::Result<()> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(size(px(960.), px(620.)), cx)),
        window_min_size: Some(size(px(560.), px(380.))),
        window_background: WindowBackgroundAppearance::MicaBackdrop,
        // its own app id, so tiling compositors can float it by rule (they can't tell it's a
        // dialog: Wayland gives it no parent in another app)
        app_id: Some("rfiles-dialog".into()),
        // a dialog: tiling compositors float it (Wayland's xdg-dialog)
        kind: WindowKind::Dialog,
        ..TitleBar::window_options()
    };
    let opened = gpui_kit::open_window(options, cx, move |window, cx| cx.new(|cx| PickerView::new(req, reply, places, images, window, cx)));
    match opened {
        Ok(handle) => {
            // the portal took the request back (the app gave up): close the window
            cx.spawn(async move |cx| {
                if close.await.is_ok() {
                    let _ = cx.update(|cx| handle.0.update(cx, |_, window, _| window.remove_window()));
                }
            })
            .detach();
            Ok(())
        }
        Err(e) => {
            log::error!("file chooser window: {e:#}");
            Err(e)
        }
    }
}

pub(crate) struct PickerView {
    req: Request,
    reply: Option<oneshot::Sender<Outcome>>,
    view: Entity<FolderView>,
    places: Entity<Places>,
    name: Entity<InputState>,
    filter: Option<usize>,
    /// Saving over this existing file: asked first.
    confirm_replace: Option<PathBuf>,
    error: Option<String>,
    /// A name to put in the box at the next render (a file picked in the list).
    pending_name: Option<String>,
    /// The File type row's "Other": the patterns typed in the box beside the dropdown.
    other: Option<String>,
    type_input: Entity<InputState>,
    /// The side panel's "Recent" entry: the content is the recently used list (files, or
    /// folders when picking folders) instead of a folder's listing.
    recent_on: bool,
    recent_sel: Option<usize>,
    /// The icon cache, for the side panel's desktop pictures as in the browser.
    images: Entity<ImageCache>,
    /// The address box: the folder in view, editable, with the browser's completion.
    address: Entity<InputState>,
    editing_address: bool,
    addr_suggest: Vec<PathBuf>,
    addr_sel: Option<usize>,
    addr_scroll: ScrollHandle,
    _addr_task: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl PickerView {
    fn new(req: Request, reply: oneshot::Sender<Outcome>, places: Entity<Places>, images: Entity<ImageCache>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        OPEN.fetch_add(1, Ordering::Relaxed);
        let start = req
            .current_file
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .or_else(|| req.current_folder.clone())
            .filter(|d| d.is_dir())
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("/"));
        let start_text = start.to_string_lossy().into_owned();
        let view = cx.new(|cx| FolderView::new(Location::Path(start), places.clone(), images.clone(), cx));
        let suggested = req.current_name.clone().or_else(|| req.current_file.as_deref().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
        let name = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(t!("File name"));
            s.set_value(suggested.clone(), window, cx);
            s
        });
        let mut subs = vec![cx.subscribe_in(&view, window, |this, _, ev: &FolderEvent, window, cx| match ev {
            FolderEvent::Picked(paths) => this.accept_paths(paths.clone(), window, cx),
            FolderEvent::OpenInNewTab(Location::Path(p)) | FolderEvent::OpenInNewWindow(Location::Path(p)) => {
                let p = p.clone();
                this.view.update(cx, |v, cx| v.navigate(Location::Path(p), cx));
            }
            _ => {}
        })];
        subs.push(cx.subscribe_in(&name, window, |this, _, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.accept(window, cx);
            }
            if let InputEvent::Change = ev {
                this.confirm_replace = None;
                this.error = None;
                cx.notify();
            }
        }));
        // a file picked in the list while saving: its name, to save over it
        subs.push(cx.observe(&view, |this, view, cx| {
            // the name box takes what is selected, as in the GTK dialog: a file for saving,
            // anything for opening (a folder's name to go there or type over)
            if this.req.kind != Kind::SaveFiles
                && let [p] = view.read(cx).selection_paths().as_slice()
                && (this.req.kind == Kind::Open || !p.is_dir())
                && let Some(n) = p.file_name()
            {
                let n = n.to_string_lossy().into_owned();
                this.pending_name = Some(n);
            }
            cx.notify();
        }));
        // the address box, as in the browser: the folder in view, editable, with completions
        let address = cx.new(|cx| InputState::new(window, cx).placeholder(t!("Enter a path")));
        address.update(cx, |s, cx| s.set_value(start_text, window, cx));
        subs.push(cx.subscribe_in(&address, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } => {
                this.editing_address = false;
                this.clear_addr_suggestions();
                this.accept_addr(window, cx);
            }
            InputEvent::Change => {
                this.editing_address = true;
                this.addr_sel = None;
                let text = this.address.read(cx).value().to_string();
                // the browser's rule: a slash that would start a run never lands in the box
                let tidy = crate::workspace::tidy_slashes(&text);
                if tidy != text {
                    this.address.update(cx, |i, cx| i.set_value(tidy.clone(), window, cx));
                }
                this.update_addr_suggestions(tidy, cx);
            }
            InputEvent::Focus => {
                this.editing_address = true;
                cx.notify();
            }
            InputEvent::Blur => {
                this.editing_address = false;
                this.clear_addr_suggestions();
                cx.notify();
            }
        }));
        // the "Other" type's box: whatever is typed in it is the filter, live
        let type_input = cx.new(|cx| InputState::new(window, cx).placeholder("*.png;*.jpg"));
        // with nothing saying where to start, the picker opens on the recent list
        let start_free = req.kind == Kind::Open && req.current_folder.is_none() && req.current_file.is_none();
        subs.push(cx.subscribe_in(&type_input, window, |this, _, ev: &InputEvent, _, cx| {
            if let InputEvent::Change = ev {
                let v = this.type_input.read(cx).value().to_string();
                this.other = Some(v);
                this.apply_filter(cx);
                cx.notify();
            }
        }));
        let mut this = Self {
            req,
            reply: Some(reply),
            view,
            places,
            name,
            images,
            filter: None,
            confirm_replace: None,
            error: None,
            address,
            editing_address: false,
            addr_suggest: Vec::new(),
            addr_sel: None,
            addr_scroll: ScrollHandle::new(),
            _addr_task: None,
            _subs: subs,
            pending_name: None,
            other: None,
            type_input,
            // with nothing saying where to start, the picker opens on the recent list
            recent_on: start_free,
            recent_sel: None,
        };
        this.filter = this.req.current_filter.or((!this.req.filters.is_empty()).then_some(0));
        this.apply_filter(cx);
        // the picker's own toolbar state, kept apart from the browser's
        let prefs = cx.global::<crate::settings::Settings>().picker.clone();
        this.view.update(cx, |v, cx| v.apply_picker_prefs(&prefs, cx));
        if this.req.kind == Kind::Save {
            // the name, without its extension, ready to type over
            this.name.update(cx, |s, cx| s.focus(window, cx));
        } else {
            let focus = this.view.read(cx).focus.clone();
            window.focus(&focus, cx);
        }
        this
    }

    fn apply_filter(&mut self, cx: &mut Context<Self>) {
        // the "Other" box first when it stands, then the chosen type of the caller's
        let spec = self
            .other
            .as_deref()
            .and_then(cli_filter)
            .or_else(|| self.filter.and_then(|i| self.req.filters.get(i).cloned()))
            .map(|f| f.glob_spec())
            .unwrap_or_default();
        let folders_only = self.req.directory;
        self.view.update(cx, |v, cx| v.set_picker(spec, folders_only, cx));
    }

    /// A toolbar button of the picker's own strip, with the browser's "on" look.
    fn tool_button(
        &self,
        id: &'static str,
        icon: L,
        tip: &'static str,
        on: bool,
        p: &Palette,
        cx: &mut Context<Self>,
        f: impl Fn(&mut PickerView, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::RADIUS_SM)
            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip).build(w, cx))
            .when(on, |d| d.bg(p.selection).text_color(p.accent))
            .when(!on, |d| d.hover(|s| s.bg(p.hover)).cursor_pointer())
            .child(Icon::new(icon).size(px(16.)))
            .on_click(cx.listener(move |this, _, window, cx| f(this, window, cx)))
    }

    /// The toolbar's state to the picker's own prefs (sort, group and layout get there by
    /// themselves through `FolderView::remember_layout`).
    fn save_picker_prefs(&mut self, cx: &mut Context<Self>) {
        let prefs = {
            let v = self.view.read(cx);
            crate::settings::PickerPrefs {
                view_mode: v.view_mode,
                grid_style: v.grid_style,
                sort: v.sort,
                group: v.group,
                expand_folders: v.picker_expand,
            }
        };
        crate::settings::update(cx, |s| s.picker = prefs);
    }

    fn dir(&self, cx: &App) -> Option<PathBuf> {
        self.view.read(cx).location().path().map(Path::to_path_buf)
    }

    fn clear_addr_suggestions(&mut self) {
        self.addr_suggest.clear();
        self.addr_sel = None;
        self._addr_task = None;
    }

    /// The browser's completion: every matching folder, computed off the UI thread, stale
    /// answers dropped with the task.
    fn update_addr_suggestions(&mut self, text: String, cx: &mut Context<Self>) {
        let expanded = crate::workspace::expand_env(text.trim());
        if !rf_linux::complete::completable(&expanded) {
            self.clear_addr_suggestions();
            cx.notify();
            return;
        }
        let s = cx.global::<crate::settings::Settings>();
        let typed_dot = expanded.rsplit(['/', '\\']).next().is_some_and(|t| t.starts_with('.'));
        let hidden = s.show_hidden || (s.addr_show_dot_files && typed_dot);
        let work = cx.background_spawn(async move { rf_linux::complete::complete_dirs(&expanded, usize::MAX / 4, hidden) });
        self._addr_task = Some(cx.spawn(async move |this, cx| {
            let list = work.await;
            let _ = this.update(cx, |p, cx| {
                if p.editing_address {
                    p.addr_suggest = list;
                    p.addr_sel = None;
                    p.addr_scroll.scroll_to_item(0);
                    cx.notify();
                }
            });
        }));
    }

    /// Enter, or a clicked suggestion: go where the box says — a folder as it is, a file to
    /// the folder holding it, a missing path to the nearest folder above it.
    fn accept_addr(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        // going somewhere by hand leaves the recent list
        self.recent_on = false;
        let target = match self.addr_sel.and_then(|i| self.addr_suggest.get(i)) {
            Some(p) => p.clone(),
            None => {
                let text = self.address.read(cx).value().to_string();
                let expanded = crate::workspace::expand_env(crate::workspace::tidy_slashes(&text).trim().trim_matches('"'));
                let mut p = PathBuf::from(&expanded);
                if let Some(rest) = expanded.strip_prefix('~')
                    && let Some(h) = dirs::home_dir()
                {
                    p = PathBuf::from(format!("{}{rest}", h.display()));
                }
                if p.is_dir() {
                    p
                } else if p.is_file() {
                    match p.parent() {
                        Some(d) => d.to_path_buf(),
                        None => return,
                    }
                } else {
                    match crate::workspace::nearest_existing_folder(&p) {
                        Some(d) => d,
                        None => return,
                    }
                }
            }
        };
        self.clear_addr_suggestions();
        self.view.update(cx, |v, cx| v.navigate(Location::Path(target), cx));
    }

    /// The browser's address keys: the slash rule, Up/Down through the suggestions, and
    /// Escape closing the list before the window's own Escape cancels the picker. True when
    /// the key was handled and must not go on.
    fn address_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if !self.editing_address {
            return false;
        }
        match ev.keystroke.key.as_str() {
            "/" if !ev.keystroke.modifiers.modified() => {
                let value = self.address.read(cx).value().to_string();
                let range = self.address.read(cx).selected_range();
                let mut typed = String::with_capacity(value.len() + 1);
                typed.push_str(&value[..range.start.min(value.len())]);
                typed.push('/');
                typed.push_str(&value[range.end.min(value.len())..]);
                if crate::workspace::tidy_slashes(&typed) != typed {
                    cx.stop_propagation();
                    return true;
                }
                false
            }
            "down" | "up" if !self.addr_suggest.is_empty() => {
                let n = self.addr_suggest.len();
                let ix = if ev.keystroke.key == "down" {
                    self.addr_sel.map_or(0, |i| (i + 1) % n)
                } else {
                    self.addr_sel.map_or(n - 1, |i| (i + n - 1) % n)
                };
                self.addr_sel = Some(ix);
                self.addr_scroll.scroll_to_item(ix);
                cx.stop_propagation();
                true
            }
            "escape" if !self.addr_suggest.is_empty() => {
                self.clear_addr_suggestions();
                cx.stop_propagation();
                true
            }
            _ => false,
        }
    }

    /// The completion list under the address box — the browser's, with its rules: occluding,
    /// scrolling, and the scrollbar in sight once the list outgrows the box.
    fn render_addr_suggestions(&self, p: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut rows: Vec<Stateful<Div>> = Vec::new();
        for (i, path) in self.addr_suggest.iter().enumerate() {
            let sel = self.addr_sel == Some(i);
            let target = path.clone();
            rows.push(
                h_flex()
                    .id(("pick-addr-sug", i))
                    .mx_1()
                    .px_2()
                    .h(px(28.))
                    .gap_2()
                    .items_center()
                    .rounded(theme::RADIUS_SM)
                    .text_sm()
                    .when(sel, |d| d.bg(p.selection))
                    .hover(|s| s.bg(p.hover))
                    .cursor_pointer()
                    .child(Icon::new(L::Folder).size(px(14.)).text_color(p.accent))
                    .child(
                        div()
                            .overflow_hidden()
                            .text_overflow(crate::theme::ellipsis())
                            .whitespace_nowrap()
                            .child(path.to_string_lossy().into_owned()),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.editing_address = false;
                            this.clear_addr_suggestions();
                            this.view.update(cx, |v, cx| v.navigate(Location::Path(target.clone()), cx));
                            cx.notify();
                        }),
                    ),
            );
        }
        let max_px = (f32::from(window.viewport_size().height) * 0.5).min(344.0);
        let mut list = v_flex()
            .absolute()
            // below the toolbar strip and the address row
            .top(px(34. + 44.))
            .left_0()
            .right_0()
            // hover and clicks stay on the list: nothing behind lights up while it is up
            .occlude()
            .rounded(theme::RADIUS)
            .bg(p.card_bg)
            .border_1()
            .border_color(p.border)
            .shadow_lg()
            .child(
                v_flex()
                    .id("pick-addr-sug-scroll")
                    .py_1()
                    .max_h(px(max_px))
                    .overflow_y_scroll()
                    .track_scroll(&self.addr_scroll)
                    .children(rows),
            );
        if self.addr_suggest.len() as f32 * 28.0 + 8.0 > max_px {
            list = list.child(
                Scrollbar::vertical(&self.addr_scroll)
                    .id("pick-addr-sug-scrollbar")
                    .mode(ScrollbarMode::Always),
            );
        }
        list
    }

    fn finish(&mut self, outcome: Outcome, window: &mut Window) {
        if let Some(r) = self.reply.take() {
            let _ = r.send(outcome);
        }
        window.remove_window();
    }

    fn cancel(&mut self, window: &mut Window) {
        self.finish(Outcome::Cancelled, window);
    }

    /// Paths opened in the list (double-click, Enter on files).
    fn accept_paths(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        match self.req.kind {
            Kind::Open if !self.req.directory => {
                let paths = if self.req.multiple { paths } else { paths.into_iter().take(1).collect() };
                self.finish(Outcome::Picked { paths, filter: self.filter }, window);
            }
            // saving: a file opened in the list is the one to save over
            Kind::Save => {
                if let Some(n) = paths.first().and_then(|p| p.file_name()) {
                    let n = n.to_string_lossy().into_owned();
                    self.name.update(cx, |s, cx| s.set_value(n, window, cx));
                }
                self.accept(window, cx);
            }
            _ => {}
        }
    }

    /// The accept button (Open / Save / Select).
    fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // the recent list stands in for the folder: what is selected is what gets picked
        if self.recent_on {
            if let Some(i) = self.recent_sel
                && let Some(r) = self.recent_items(cx).get(i)
            {
                let target = r.target.clone();
                self.accept_paths(vec![target], window, cx);
            }
            return;
        }
        let Some(dir) = self.dir(cx) else { return };
        let selected = self.view.read(cx).selection_paths();
        match self.req.kind {
            Kind::Open if self.req.directory => {
                let dirs: Vec<PathBuf> = selected.into_iter().filter(|p| p.is_dir()).collect();
                let paths = if dirs.is_empty() { vec![dir] } else if self.req.multiple { dirs } else { dirs.into_iter().take(1).collect() };
                self.finish(Outcome::Picked { paths, filter: self.filter }, window);
            }
            Kind::Open => {
                // one folder selected: go into it, like a double-click
                if let [only] = selected.as_slice()
                    && only.is_dir()
                {
                    let p = only.clone();
                    self.view.update(cx, |v, cx| v.navigate(Location::Path(p), cx));
                    return;
                }
                // a name typed in the box: taken when it is a file in the folder in view
                let typed = self.name.read(cx).value().trim().to_string();
                if !typed.is_empty() {
                    let target = if typed.starts_with('/') { PathBuf::from(&typed) } else { dir.join(&typed) };
                    if target.is_file() {
                        self.accept_paths(vec![target], window, cx);
                        return;
                    }
                }
                let files: Vec<PathBuf> = selected.into_iter().filter(|p| !p.is_dir()).collect();
                if !files.is_empty() {
                    self.accept_paths(files, window, cx);
                }
            }
            Kind::SaveFiles => {
                let target = match selected.as_slice() {
                    [only] if only.is_dir() => only.clone(),
                    _ => dir,
                };
                self.finish(Outcome::Picked { paths: vec![target], filter: self.filter }, window);
            }
            Kind::Save => {
                let name = self.name.read(cx).value().trim().to_string();
                if name.is_empty() {
                    return;
                }
                if name.contains('/') && !name.starts_with('/') && !Path::new(&dir).join(&name).parent().is_some_and(Path::is_dir) {
                    self.error = Some(t!("That folder doesn't exist").to_string());
                    cx.notify();
                    return;
                }
                let target = if name.starts_with('/') { PathBuf::from(&name) } else { dir.join(&name) };
                if target.is_dir() {
                    // a folder's name typed: go there
                    self.name.update(cx, |s, cx| s.set_value("", window, cx));
                    self.view.update(cx, |v, cx| v.navigate(Location::Path(target), cx));
                    return;
                }
                if target.exists() && self.confirm_replace.as_deref() != Some(&target) {
                    self.confirm_replace = Some(target);
                    cx.notify();
                    return;
                }
                self.finish(Outcome::Picked { paths: vec![target], filter: self.filter }, window);
            }
        }
    }

    fn accept_label(&self) -> String {
        if let Some(l) = &self.req.accept_label {
            // GTK mnemonics: "_Open"
            return l.replace('_', "");
        }
        match self.req.kind {
            Kind::Open if self.req.directory => t!("Select").to_string(),
            Kind::Open => t!("Open").to_string(),
            Kind::Save | Kind::SaveFiles => t!("Save").to_string(),
        }
    }

    fn title(&self) -> String {
        if !self.req.title.is_empty() {
            return self.req.title.clone();
        }
        match self.req.kind {
            Kind::Open if self.req.directory => t!("Select a folder").to_string(),
            Kind::Open => t!("Open").to_string(),
            Kind::Save | Kind::SaveFiles => t!("Save").to_string(),
        }
    }

    fn sidebar(&mut self, p: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let here = self.dir(cx);
        let places = self.places.read(cx);
        let pinned = places.pinned.clone();
        let cloud = places.cloud.clone();
        let network = places.network.clone();
        let servers = places.servers.clone();
        let offline = places.offline.clone();
        let drives_all = places.drives.clone();
        let devices = places.devices.clone();
        let (hidden, side_icons) = {
            let s = cx.global::<crate::settings::Settings>();
            (s.sidebar_hidden.clone(), s.sidebar_desktop_icons)
        };
        let shown = |k: &str| !hidden.iter().any(|h| h == k);
        let images = self.images.clone();
        // the desktop's own picture for a place, as in the browser, when the setting is on
        let icon_of = |icon: L, named: Option<Vec<&'static str>>, folder: Option<Vec<String>>, color: Hsla, cx: &mut Context<Self>| -> AnyElement {
            let mut el: AnyElement = Icon::new(icon).size(px(16.)).text_color(color).into_any_element();
            if side_icons {
                let got = named
                    .and_then(|n| images.update(cx, |c, cx| c.theme_icon(&n, 32, cx)))
                    .or_else(|| folder.and_then(|n| images.update(cx, |c, cx| c.theme_icon_named(&n, 32, cx))));
                if let Some(im) = got {
                    el = img(im).size(px(16.)).flex_shrink_0().into_any_element();
                }
            }
            el
        };
        let header = |t: &'static str| {
            div()
                .px_2()
                .pt_3()
                .pb_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text_tertiary)
                .child(t)
        };
        let mut col = v_flex().id("pick-sidebar").w(px(200.)).flex_none().h_full().py_1().px_2().gap_0p5().overflow_y_scroll();
        // the picker's own first entry, in the place of the browser's overview: the recent list
        col = col.child(
            self.side_row(
                "pick-sb-recent".into(),
                icon_of(L::Clock, None, None, p.accent, cx),
                t!("Recent").to_string().into(),
                None,
                self.recent_on,
                None,
                p,
            )
            .on_click(cx.listener(|this: &mut PickerView, _, _, cx| {
                this.recent_on = true;
                this.recent_sel = None;
                cx.notify();
            })),
        );
        if let Some(home) = dirs::home_dir() {
            let active = !self.recent_on && here.as_deref() == Some(home.as_path());
            col = col.child(
                self.side_row(
                    "pick-sb-home".into(),
                    icon_of(L::House, Some(vec!["user-home", "folder-home"]), None, p.accent, cx),
                    t!("Home").to_string().into(),
                    Some(home.display().to_string()),
                    active,
                    None,
                    p,
                )
                .on_click(cx.listener(move |this: &mut PickerView, _, _, cx| {
                    this.recent_on = false;
                    let path = home.clone();
                    this.view.update(cx, |v, cx| v.navigate(Location::Path(path), cx));
                })),
            );
        }
        if !pinned.is_empty() {
            col = col.child(header(t!("Pinned")));
            for (i, f) in pinned.into_iter().enumerate() {
                let active = !self.recent_on && here.as_deref() == Some(f.path.as_path());
                col = col.child(
                    self.side_row(
                        ("pick-sb-pin", i).into(),
                        icon_of(f.icon, None, Some(f.theme.clone()), p.accent, cx),
                        crate::i18n::td(&f.title).into(),
                        Some(f.path.display().to_string()),
                        active,
                        None,
                        p,
                    )
                    .on_click(cx.listener(move |this: &mut PickerView, _, _, cx| {
                    this.recent_on = false;
                    let path = f.path.clone();
                    this.view.update(cx, |v, cx| v.navigate(Location::Path(path), cx));
                })),
                );
            }
        }
        let (shares, drives): (Vec<_>, Vec<_>) = drives_all.into_iter().partition(|d| d.kind == rf_linux::DriveKind::Network);
        let drives = if shown("drives") { drives } else { Vec::new() };
        let devices = if shown("drives") { devices } else { Vec::new() };
        if (!drives.is_empty() || !devices.is_empty()) && shown("drives") {
            col = col.child(header(t!("Drives")));
        }
        for (i, d) in drives.into_iter().enumerate() {
            let d = &d;
            let frac = d.used_fraction();
            let bar = (d.total > 0 && !crate::places::unmounted(d)).then(|| {
                div()
                    .mt(px(5.))
                    .h(px(2.))
                    .w_full()
                    .rounded_full()
                    .bg(p.pressed)
                    .child(div().h_full().rounded_full().bg(if frac > 0.9 { p.danger } else { p.accent }).w(relative(frac)))
                    .into_any_element()
            });
            let active = !self.recent_on && here.as_deref() == Some(d.root.as_path());
            let root = d.root.clone();
            col = col.child(
                self.side_row(
                    ("pick-sb-drive", i).into(),
                    icon_of(
                        crate::places::drive_icon(d),
                        Some(crate::places::drive_theme(d).to_vec()),
                        None,
                        p.text_secondary,
                        cx,
                    ),
                    crate::places::drive_name(d).to_string().into(),
                    Some(d.root.display().to_string()),
                    active,
                    bar,
                    p,
                )
                .on_click(cx.listener(move |this: &mut PickerView, _, _, cx| {
                    this.recent_on = false;
                    let path = root.clone();
                    this.view.update(cx, |v, cx| v.navigate(Location::Path(path), cx));
                })),
            );
        }
        for (i, d) in devices.into_iter().enumerate() {
            let d = &d;
            let url = PathBuf::from(&d.url);
            let active = !self.recent_on && here.as_deref() == Some(url.as_path());
            col = col.child(
                self.side_row(
                    ("pick-sb-device", i).into(),
                    icon_of(
                        crate::places::device_icon(d),
                        Some(crate::places::device_theme(d).to_vec()),
                        None,
                        p.text_secondary,
                        cx,
                    ),
                    d.name.clone().into(),
                    Some(d.url.clone()),
                    active,
                    None,
                    p,
                )
                .on_click(cx.listener(move |this: &mut PickerView, _, _, cx| {
                    this.recent_on = false;
                    let path = url.clone();
                    this.view.update(cx, |v, cx| v.navigate(Location::Path(path), cx));
                })),
            );
        }
        if !cloud.is_empty() && shown("cloud") {
            col = col.child(header(t!("Cloud and Linux")));
            for (i, c) in cloud.into_iter().enumerate() {
                let active = !self.recent_on && here.as_deref() == Some(c.path.as_path());
                col = col.child(
                    self.side_row(
                        ("pick-sb-cloud", i).into(),
                        icon_of(c.icon, None, Some(c.theme.clone()), p.accent, cx),
                        crate::i18n::td(&c.title).into(),
                        Some(c.path.display().to_string()),
                        active,
                        None,
                        p,
                    )
                    .on_click(cx.listener(move |this: &mut PickerView, _, _, cx| {
                    this.recent_on = false;
                    let path = c.path.clone();
                    this.view.update(cx, |v, cx| v.navigate(Location::Path(path), cx));
                })),
                );
            }
        }
        // servers found on the network that aren't a saved location already, as in the browser
        let servers: Vec<_> = servers
            .iter()
            .filter(|s| !network.iter().any(|(_, t)| t.to_str().is_some_and(|t| t.trim_end_matches('/') == s.url.trim_end_matches('/'))))
            .cloned()
            .collect();
        if (!network.is_empty() || !shares.is_empty() || !servers.is_empty()) && shown("network") {
            col = col.child(header(t!("Network")));
            for (i, d) in shares.into_iter().enumerate() {
            let d = &d;
                let off = offline.contains_key(&d.root);
                let note = off.then(|| div().text_xs().text_color(p.text_tertiary).child(t!("Offline")).into_any_element());
                let active = !self.recent_on && here.as_deref() == Some(d.root.as_path());
                let root = d.root.clone();
                col = col.child(
                    self.side_row(
                        ("pick-sb-share", i).into(),
                        icon_of(
                            crate::places::drive_icon(d),
                            Some(crate::places::drive_theme(d).to_vec()),
                            None,
                            if off { p.text_tertiary } else { p.text_secondary },
                            cx,
                        ),
                        crate::places::drive_name(d).to_string().into(),
                        Some(d.root.display().to_string()),
                        active,
                        note,
                        p,
                    )
                    .on_click(cx.listener(move |this: &mut PickerView, _, _, cx| {
                    this.recent_on = false;
                    let path = root.clone();
                    this.view.update(cx, |v, cx| v.navigate(Location::Path(path), cx));
                })),
                );
            }
            for (i, (name, target)) in network.into_iter().enumerate() {
                let active = !self.recent_on && here.as_deref() == Some(target.as_path());
                col = col.child(
                    self.side_row(
                        ("pick-sb-net", i).into(),
                        icon_of(L::Network, Some(vec!["folder-remote", "network-workgroup"]), None, p.text_secondary, cx),
                        name.clone().into(),
                        Some(target.display().to_string()),
                        active,
                        None,
                        p,
                    )
                    .on_click(cx.listener(move |this: &mut PickerView, _, _, cx| {
                    this.recent_on = false;
                    let path = target.clone();
                    this.view.update(cx, |v, cx| v.navigate(Location::Path(path), cx));
                })),
                );
            }
            for (i, sv) in servers.into_iter().enumerate() {
                let url = PathBuf::from(&sv.url);
                let scheme = sv.url.split_once("://").map_or("", |(s, _)| s).to_ascii_uppercase();
                let tag = div().px(px(5.)).rounded(px(4.)).bg(p.sidebar_bg).text_size(px(10.)).text_color(p.text_tertiary).child(scheme).into_any_element();
                let active = !self.recent_on && here.as_deref() == Some(url.as_path());
                col = col.child(
                    self.side_row(
                        ("pick-sb-server", i).into(),
                        icon_of(L::Server, Some(vec!["network-server", "folder-remote"]), None, p.text_secondary, cx),
                        sv.name.clone().into(),
                        Some(sv.url.clone()),
                        active,
                        Some(tag),
                        p,
                    )
                    .on_click(cx.listener(move |this: &mut PickerView, _, _, cx| {
                    this.recent_on = false;
                    let path = url.clone();
                    this.view.update(cx, |v, cx| v.navigate(Location::Path(path), cx));
                })),
                );
            }
        }
        col
    }

    /// One row of the side panel, in the browser's look: the icon (the desktop's own picture
    /// when the setting is on), the name, the real path as the tip, the selected row's pill
    /// and the hover of the rest.
    fn side_row(
        &self,
        id: ElementId,
        icon: AnyElement,
        label: SharedString,
        tip: Option<String>,
        active: bool,
        extra: Option<AnyElement>,
        p: &Palette,
    ) -> Stateful<Div> {
        h_flex()
            .id(id)
            .min_h(px(32.))
            .px_2()
            .py_1()
            .gap_2()
            .items_center()
            .rounded(theme::RADIUS_SM)
            .text_sm()
            .when(active, |d| d.bg(p.selection).child(theme::selection_pill(p)))
            .when(!active, |d| d.hover(|s| s.bg(p.hover)))
            .cursor_pointer()
            .child(div().relative().flex_shrink_0().child(icon))
            .when_some(tip, |d, tip| d.tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)))
            .child(
                v_flex()
                    .flex_1()
                    .overflow_hidden()
                    .child(div().whitespace_nowrap().overflow_hidden().text_overflow(crate::theme::ellipsis()).child(label))
                    .children(extra),
            )
    }

    /// The recently used files (or folders, when picking folders), newest first — the side
    /// panel's "Recent" entry, and what the picker opens on when nothing says where to start.
    fn recent_items(&self, cx: &App) -> Vec<crate::places::Recent> {
        self.places.read(cx).recent.iter().filter(|r| r.is_dir == self.req.directory).cloned().collect()
    }

    /// The recent list in the content's place: one row per recently used file (or folder),
    /// a click selects, a double click opens it.
    fn render_recent(&self, p: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let items = self.recent_items(cx);
        let sel = self.recent_sel;
        let rows: Vec<AnyElement> = items
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let target = r.target.clone();
                let ext = r.name.rsplit_once('.').map_or("", |(e, _)| e);
                let icon = if r.is_dir { L::Folder } else { crate::icons::icon_for(crate::icons::category_for_ext(ext)) };
                let on = sel == Some(i);
                let tip = r.target.display().to_string();
                h_flex()
                    .id(("pick-recent", i))
                    .min_h(px(32.))
                    .px_2()
                    .py_1()
                    .gap_2()
                    .items_center()
                    .rounded(theme::RADIUS_SM)
                    .text_sm()
                    .when(on, |d| d.bg(p.selection))
                    .when(!on, |d| d.hover(|s| s.bg(p.hover)))
                    .cursor_pointer()
                    .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
                    .child(Icon::new(icon).size(px(16.)).text_color(p.accent))
                    .child(div().flex_1().min_w_0().overflow_hidden().child(div().whitespace_nowrap().overflow_hidden().text_overflow(crate::theme::ellipsis()).child(r.name.clone())))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        if ev.click_count() == 2 {
                            this.recent_sel = Some(i);
                            this.accept_paths(vec![target.clone()], window, cx);
                        } else {
                            this.recent_sel = Some(i);
                            cx.notify();
                        }
                    }))
                    .into_any_element()
            })
            .collect();
        v_flex()
            .id("pick-recent-list")
            .size_full()
            .p_2()
            .gap_0p5()
            .overflow_y_scroll()
            .children(rows)
            .when(items.is_empty(), |d| {
                d.child(div().m_4().text_sm().text_color(p.text_tertiary).child(t!("Nothing recent yet")))
            })
    }
}

impl Drop for PickerView {
    fn drop(&mut self) {
        OPEN.fetch_sub(1, Ordering::Relaxed);
        // closed with the window's own close button
        if let Some(r) = self.reply.take() {
            let _ = r.send(Outcome::Cancelled);
        }
    }
}

fn button(id: &'static str, label: String, primary: bool, p: &Palette) -> Stateful<Div> {
    h_flex()
        .id(id)
        .h(px(32.))
        .px_4()
        .items_center()
        .justify_center()
        .min_w(px(96.))
        .rounded(theme::RADIUS_SM)
        .text_sm()
        .cursor_pointer()
        .when(primary, |d| d.bg(p.accent).text_color(p.accent_text).hover(|s| s.opacity(0.9)))
        .when(!primary, |d| d.bg(p.hover).border_1().border_color(p.border).hover(|s| s.bg(p.pressed)))
        .child(label)
}

impl Render for PickerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_window(window);
        // the box follows the list while the user is not typing in it
        if !self.editing_address
            && let Some(here) = self.dir(cx)
        {
            let here = here.to_string_lossy().into_owned();
            if self.address.read(cx).value().to_string() != here {
                self.address.update(cx, |s, cx| s.set_value(here, window, cx));
            }
        }
        if let Some(n) = self.pending_name.take() {
            self.name.update(cx, |s, cx| s.set_value(n, window, cx));
        }
        let title = self.title();
        window.set_window_title(&title);
        let here = self.dir(cx);
        let (can_back, can_up) = {
            let v = self.view.read(cx);
            (v.history.can_back(), here.as_deref().and_then(Path::parent).is_some())
        };
        let nav = |id: &'static str, icon: L, enabled: bool| {
            h_flex()
                .id(id)
                .size(px(30.))
                .items_center()
                .justify_center()
                .rounded(theme::RADIUS_SM)
                .when(enabled, |d| d.hover(|s| s.bg(p.hover)).cursor_pointer())
                .when(!enabled, |d| d.opacity(0.4))
                .child(Icon::new(icon).size(px(16.)))
        };
        let header = v_flex()
            .child(
                // the picker's own toolbar, right-aligned above the address box: its settings
                // are the picker's alone, kept apart from the browser's
                h_flex()
                    .h(px(34.))
                    .px_3()
                    .gap_1()
                    .justify_end()
                    .items_center()
                    .border_b_1()
                    .border_color(p.divider)
                    .child(self.tool_button(
                        "pick-tb-tree",
                        L::FolderTree,
                        t!("Expandable folders"),
                        self.view.read(cx).picker_expand,
                        &p,
                        cx,
                        |this: &mut PickerView, _: &mut Window, cx: &mut Context<Self>| {
                            let on = !this.view.read(cx).picker_expand;
                            this.view.update(cx, |v, cx| {
                                v.picker_expand = on;
                                cx.notify();
                            });
                            this.save_picker_prefs(cx);
                        },
                    ))
                    .child(self.tool_button(
                        "pick-tb-sort",
                        L::ArrowUpDown,
                        t!("Sort and group"),
                        false,
                        &p,
                        cx,
                        |this: &mut PickerView, window: &mut Window, cx: &mut Context<Self>| {
                            let pos = window.mouse_position();
                            this.view.update(cx, |v, cx| v.show_bar_menu(crate::ctx_menu::BarMenu::Sort, pos, window, cx));
                        },
                    ))
                    .child(self.tool_button(
                        "pick-tb-view",
                        L::LayoutGrid,
                        t!("Layout"),
                        false,
                        &p,
                        cx,
                        |this: &mut PickerView, window: &mut Window, cx: &mut Context<Self>| {
                            let pos = window.mouse_position();
                            let vw = this.view.downgrade();
                            let body: crate::flyout::Body = Rc::new(move |p, window, cx| {
                                let Some(v) = vw.upgrade() else { return div().into_any_element() };
                                picker_layout_body(&v, p, window, cx).into_any_element()
                            });
                            crate::flyout::toggle("pick-view", pos, 400., body, window, cx);
                        },
                    )),
            )
            .child(h_flex()
            .h(px(44.))
            .px_3()
            .gap_1()
            .items_center()
            .border_b_1()
            .border_color(p.divider)
            .child(nav("pick-back", L::ArrowLeft, can_back).on_click(cx.listener(|this, _, _, cx| this.view.update(cx, |v, cx| v.back(cx)))))
            .child(nav("pick-up", L::ArrowUp, can_up).on_click(cx.listener(|this, _, _, cx| this.view.update(cx, |v, cx| v.up(cx)))))
            // the editable address box, as in the browser
            .child(div().flex_1().min_w_0().child(Input::new(&self.address))))
            ;
        let filters: Vec<(usize, String)> = self.req.filters.iter().enumerate().map(|(i, f)| (i, f.name.clone())).collect();
        // the File type dropdown: every file shown, the caller's types, and "Other" — whose
        // box takes the patterns in the same text the CLI's --filter takes
        let type_select = {
            let current = self.filter;
            let other_on = self.other.is_some();
            let label = if other_on {
                t!("Other").to_string()
            } else if let Some(i) = current {
                filters.get(i).map(|f| f.1.clone()).unwrap_or_default()
            } else {
                t!("All Files").to_string()
            };
            let me = cx.entity().downgrade();
            select_box("pick-filter", &p, label, move |_| {
                let me_all = me.clone();
                let mut choices: Vec<Choice> = vec![Choice::new(
                    t!("All Files").to_string(),
                    !other_on && current.is_none(),
                    move |_, cx| {
                        let _ = me_all.update(cx, |this, cx| {
                            this.other = None;
                            this.filter = None;
                            this.apply_filter(cx);
                        });
                    },
                )];
                choices.extend(filters.iter().map(|(i, name)| {
                    let (i, me) = (*i, me.clone());
                    Choice::new(name.clone(), !other_on && current == Some(i), move |_, cx| {
                        let _ = me.update(cx, |this, cx| {
                            this.other = None;
                            this.filter = Some(i);
                            this.apply_filter(cx);
                        });
                    })
                }));
                let me_other = me.clone();
                choices.push(Choice::new(t!("Other").to_string(), other_on, move |window, cx| {
                    let _ = me_other.update(cx, |this, cx| {
                        this.other = Some(String::new());
                        this.filter = None;
                        this.apply_filter(cx);
                        this.type_input.update(cx, |s, cx| s.set_value("", window, cx));
                        this.type_input.update(cx, |s, cx| s.focus(window, cx));
                    });
                }));
                choices
            })
        };
        let show_name = self.req.kind == Kind::Save || (self.req.kind == Kind::Open && !self.req.directory);
        // on the recent list with nothing selected there is nothing to open
        let accept_on = self.req.kind != Kind::Open || !self.recent_on || self.recent_sel.is_some();
        let replace = self.confirm_replace.as_ref().and_then(|t| t.file_name()).map(|n| n.to_string_lossy().into_owned());
        let bottom = v_flex()
            .px_4()
            .py_3()
            .gap_2()
            .border_t_1()
            .border_color(p.divider)
            .children(replace.map(|n| {
                div().text_sm().text_color(p.danger).child(format!("{} {}", n, t!("already exists. Save again to replace it.")))
            }))
            .children(self.error.clone().map(|e| div().text_sm().text_color(p.danger).child(e)))
            .children((self.req.kind == Kind::SaveFiles && !self.req.files.is_empty()).then(|| {
                div().text_sm().text_color(p.text_secondary).child(format!("{}: {}", t!("Files to save"), self.req.files.join(", ")))
            }))
            .children(show_name.then(|| {
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().text_sm().child(t!("Name")))
                    .child(div().flex_1().min_w_0().child(Input::new(&self.name)))
            }))
            .children((!self.req.filters.is_empty() || !self.req.directory).then(|| {
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().text_sm().child(t!("File type")))
                    .child(type_select)
                    .when(self.other.is_some(), |d| d.child(div().w(px(280.)).child(Input::new(&self.type_input))))
            }))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().flex_1())
                    .child(button("pick-cancel", t!("Cancel").to_string(), false, &p).on_click(cx.listener(|this, _, window, _| this.cancel(window))))
                    .child(button("pick-accept", self.accept_label(), accept_on, &p).on_click(cx.listener(|this, _, window, cx| this.accept(window, cx)))),
            );

        v_flex()
            .size_full()
            .relative()
            .bg(p.window_bg)
            .text_color(p.text)
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                // the address box's keys first (slash rule, Up/Down, Escape-closes-list),
                // then the window's own Escape
                if this.address_key(ev, cx) {
                    return;
                }
                if ev.keystroke.key == "escape" && !crate::fluent_menu::is_open(cx) {
                    this.cancel(window);
                }
            }))
            .child(header)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.sidebar(&p, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .mr_2()
                            .rounded(theme::RADIUS)
                            .overflow_hidden()
                            .bg(p.content_bg)
                            .child(if self.recent_on {
                                self.render_recent(&p, cx).into_any_element()
                            } else {
                                self.view.clone().into_any_element()
                            }),
                    ),
            )
            .child(bottom)
            .when(self.editing_address && !self.addr_suggest.is_empty(), |d| {
                d.child(self.render_addr_suggestions(&p, window, cx))
            })
            // last children = painted on top
            .children(crate::fluent_menu::current(window, cx))
            .children(crate::prompt::current(window, cx))
            .children(crate::conflict_dialog::current(window, cx))
            .children(crate::flyout::current(window, cx))
            .children(crate::select_box::current(window, cx))
    }
}

/// The picker's own layout flyout: the view tiles, each applying to the picker's list alone
/// (the browser's flyout writes to the shared Settings; this one does not).
fn picker_layout_body(v: &Entity<FolderView>, p: &Palette, _window: &mut Window, cx: &mut App) -> Div {
    let (mode, style) = {
        let g = v.read(cx);
        (g.view_mode, g.grid_style)
    };
    let tile = |id: &'static str, icon: L, label: &'static str, m: ViewMode, st: GridStyle| {
        let on = mode == m && (m != ViewMode::Grid || style == st);
        let w = v.downgrade();
        v_flex()
            .id(id)
            .w(px(60.))
            .h(px(60.))
            .gap_1()
            .items_center()
            .justify_center()
            .rounded(theme::RADIUS)
            .text_xs()
            .when(on, |d| d.bg(p.accent).text_color(p.accent_text))
            .when(!on, |d| d.bg(p.hover).hover(|s| s.bg(p.pressed)))
            .child(Icon::new(icon).size(px(18.)))
            .child(label)
            .on_click(move |_, window, cx| {
                let _ = w.update(cx, |v, cx| v.set_layout(m, st, cx));
                window.refresh();
            })
    };
    v_flex()
        .w_full()
        .pb_2()
        .child(
            div()
                .px_4()
                .pt_3()
                .pb_2()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(t!("Layout").to_string()),
        )
        .child(
            h_flex()
                .px_3()
                .gap_2()
                .justify_between()
                .child(tile("pk-details", L::List, t!("Details"), ViewMode::Details, GridStyle::Tiles))
                .child(tile("pk-grid", L::LayoutGrid, t!("Grid"), ViewMode::Grid, GridStyle::Tiles))
                .child(tile("pk-cards", L::LayoutList, t!("Cards"), ViewMode::Grid, GridStyle::Cards))
                .child(tile("pk-list", L::TextAlignJustify, t!("List"), ViewMode::Grid, GridStyle::List))
                .child(tile("pk-cols", L::Columns3, t!("Columns"), ViewMode::Columns, GridStyle::Tiles)),
        )
}
