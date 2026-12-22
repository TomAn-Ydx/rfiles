//! The icon picker: a Dolphin-style window that browses the desktop's icon themes and gives
//! one folder a picture of its own, through the folder's `.directory` file (the freedesktop
//! way — other file managers and the desktop show it too). Folders only: Linux has no standard
//! per-file picture, so files keep their type icon.

use crate::theme::{self, Palette};
use gpui_kit::assets::IconName as L;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::{Icon, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::{Arc, Mutex, OnceLock};

const CELL_W: f32 = 104.;
const CELL_H: f32 = 96.;
const ICON_PX: f32 = 48.;
const ICON_PX_U: u32 = 48;
/// How many pictures the grid shows at once; the rest wait for "Show more…" or a search.
const CHUNK: usize = 600;

/// Decoded pictures by name, so scrolling never rasterises twice.
fn pic_cache() -> &'static Mutex<std::collections::HashMap<String, Option<Arc<RenderImage>>>> {
    static C: OnceLock<Mutex<std::collections::HashMap<String, Option<Arc<RenderImage>>>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Blocks the keyboard for every window but the picker's own while it is open: the main
/// windows' shortcuts (Ctrl+T, Delete, …) are taken before their bindings resolve, so a stray
/// keystroke after alt-tabbing to the main window cannot act on the folder list. The picker's
/// window (search box, arrows, …) keeps its keys. Registered once at startup.
pub fn intercept(cx: &mut App) {
    cx.intercept_keystrokes(|_ev, window, cx| {
        if !PICKER_OPEN.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let in_picker = window.root::<Picker>().map(|r| r.is_some()).unwrap_or(false);
        if !in_picker {
            cx.stop_propagation();
        }
    })
    .detach();
}

/// While the picker's window lives, every main window blocks input (modality): the workspace
/// paints a blocker over its content and parks the keyboard focus on it. Cleared on every way
/// out — OK, Cancel, the title bar's close — and by the view's Drop as a backstop.
pub static PICKER_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn open(current: Option<String>, on_pick: Box<dyn Fn(String, &mut App) + 'static>, cx: &mut App) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(size(px(880.), px(640.)), cx)),
        window_min_size: Some(size(px(560.), px(420.))),
        window_background: WindowBackgroundAppearance::MicaBackdrop,
        // its own app id, so tiling compositors float it like the other dialogs
        app_id: Some("rfiles-dialog".into()),
        kind: WindowKind::Dialog,
        ..TitleBar::window_options()
    };
    if PICKER_OPEN.load(std::sync::atomic::Ordering::Relaxed) {
        // a picker is already up (its window blocks the others); no second one
        return;
    }
    PICKER_OPEN.store(true, std::sync::atomic::Ordering::Relaxed);
    // the main windows repaint their blocker now, not at some later frame
    crate::folder_view::refresh_windows(cx);
    let res = gpui_kit::open_window(options, cx, move |window, cx| cx.new(|cx| Picker::new(current, on_pick, window, cx)));
    if res.is_err() {
        // no window came up: don't leave the main windows blocked
        PICKER_OPEN.store(false, std::sync::atomic::Ordering::Relaxed);
        crate::folder_view::refresh_windows(cx);
    }
}

pub struct Picker {
    /// Hands the chosen picture to the window that opened the picker (Properties), which
    /// previews it there; nothing is written until that window's OK or Apply.
    on_pick: Box<dyn Fn(String, &mut App) + 'static>,
    themes: Vec<String>,
    theme: String,
    cats: Vec<String>,
    /// 0 is "All"; otherwise the index into `cats`
    cat: usize,
    query: Entity<InputState>,
    names: Vec<String>,
    /// the theme `names` was walked from
    names_for: String,
    filtered: Vec<String>,
    shown: usize,
    selected: Option<String>,
    /// which dropdown is open: 0 none, 1 theme, 2 category
    menu: u8,
    decoding: bool,
    /// the grid's scroll position, for the overlay scrollbar
    scroll: ScrollHandle,
    /// the two dropdown lists' scroll positions, for their overlay scrollbars
    dd_scroll1: ScrollHandle,
    dd_scroll2: ScrollHandle,
}

impl Picker {
    fn new(current: Option<String>, on_pick: Box<dyn Fn(String, &mut App) + 'static>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let themes = rf_linux::xdg_icons::installed_themes();
        let cur = rf_linux::xdg_icons::current_theme_name();
        let theme = if themes.contains(&cur) { cur } else { themes.first().cloned().unwrap_or_default() };
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(crate::t!("Search icons…")));
        cx.subscribe_in(&query, window, |this: &mut Self, input: &Entity<InputState>, ev: &InputEvent, _window, cx| {
            if matches!(ev, InputEvent::Change) {
                let q = input.read(cx).value().to_lowercase();
                this.refilter(&q, cx);
                cx.notify();
            }
        })
        .detach();
        // the title bar's close button: wake the blocked windows up before the picker goes
        window.on_window_should_close(cx, |_window, cx| {
            PICKER_OPEN.store(false, std::sync::atomic::Ordering::Relaxed);
            crate::folder_view::refresh_windows(cx);
            true
        });
        let mut this = Self {
            on_pick,
            themes,
            theme,
            cats: Vec::new(),
            cat: 0,
            query,
            names: Vec::new(),
            names_for: String::new(),
            filtered: Vec::new(),
            shown: 0,
            selected: current,
            menu: 0,
            decoding: false,
            scroll: ScrollHandle::new(),
            dd_scroll1: ScrollHandle::new(),
            dd_scroll2: ScrollHandle::new(),
        };
        this.load_theme(cx);
        this
    }

    /// Walk the theme's pictures in the background; the grid fills as they arrive.
    fn load_theme(&mut self, cx: &mut Context<Self>) {
        if self.names_for == self.theme && !self.names.is_empty() {
            return;
        }
        self.names_for = self.theme.clone();
        self.names = Vec::new();
        self.cats = Vec::new();
        let theme = self.theme.clone();
        let check = theme.clone();
        cx.spawn(async move |this, cx| {
            let names = cx.background_spawn(async move { rf_linux::xdg_icons::list_icon_names(&theme) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.names_for != check {
                    return;
                }
                this.cats = rf_linux::xdg_icons::name_categories(&names);
                this.names = names;
                // the picker opens on the folder category — the pictures that matter here —
                // while no category was picked; a theme without one keeps "All"
                if this.cat == 0 {
                    this.cat = this.cats.iter().position(|c| c == "folder").map_or(0, |i| i + 1);
                }
                this.refilter(&"", cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn refilter(&mut self, q: &str, cx: &mut Context<Self>) {
        let cat = self.cat;
        let cats = self.cats.clone();
        self.filtered = self
            .names
            .iter()
            .filter(|n| {
                if cat > 0 && n.split('-').next().unwrap_or("") != cats.get(cat - 1).map(String::as_str).unwrap_or("") {
                    return false;
                }
                q.is_empty() || n.to_lowercase().contains(q)
            })
            .cloned()
            .collect();
        self.shown = self.filtered.len().min(CHUNK);
        let _ = cx;
    }

    /// Decode the shown pictures that are not decoded yet, a batch at a time.
    fn decode_shown(&mut self, cx: &mut Context<Self>) {
        if self.decoding {
            return;
        }
        let cache = pic_cache();
        let todo: Vec<String> = self.filtered[..self.shown]
            .iter()
            .filter(|n| !cache.lock().unwrap_or_else(|e| e.into_inner()).contains_key(n.as_str()))
            .take(240)
            .cloned()
            .collect();
        if todo.is_empty() {
            return;
        }
        self.decoding = true;
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_spawn(async move {
                    let mut out = Vec::with_capacity(todo.len());
                    for name in &todo {
                        let pic = rf_linux::xdg_icons::find_icon(name, ICON_PX_U)
                            .and_then(|p| rf_linux::xdg_icons::render_file(&p, ICON_PX_U))
                            .and_then(|b| crate::image_cache::to_render_image(&b));
                        out.push((name.clone(), pic));
                    }
                    out
                })
                .await;
            {
                let mut cache = pic_cache().lock().unwrap_or_else(|e| e.into_inner());
                for (name, pic) in done {
                    cache.insert(name, pic);
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.decoding = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn cell(&self, name: &str, idx: usize, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let sel = self.selected.as_deref() == Some(name);
        let pic = pic_cache().lock().unwrap_or_else(|e| e.into_inner()).get(name).cloned().flatten();
        let icon: AnyElement = match pic {
            Some(im) => img(im).size(px(ICON_PX)).object_fit(ObjectFit::Contain).into_any_element(),
            None => div().size(px(ICON_PX)).into_any_element(),
        };
        let name = name.to_string();
        let label = name.clone();
        div()
            .id(("icon-cell", idx))
            .w(px(CELL_W))
            .h(px(CELL_H))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_1()
            .px_1()
            .rounded(theme::RADIUS_SM)
            .border_1()
            .border_color(if sel { p.accent } else { Hsla::default() })
            .when(sel, |d| d.bg(p.selection))
            .hover(|s| if !sel { s.bg(p.hover) } else { s })
            .on_click(cx.listener(move |this: &mut Picker, _, _, cx| {
                this.selected = Some(name.clone());
                cx.notify();
            }))
            .child(icon)
            .child(div().w_full().text_xs().text_color(p.text_secondary).truncate().child(label))
            .into_any_element()
    }

    /// One of the two dropdown buttons: carries the current value and toggles its list.
    fn dropdown_btn(&self, which: u8, label: String, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .id(("picker-dd", which as usize))
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .rounded(theme::RADIUS_SM)
            .border_1()
            .border_color(p.border)
            .bg(p.card_bg)
            .hover(|s| s.bg(p.hover))
            .text_color(p.text)
            .child(div().truncate().child(label))
            .child(Icon::new(L::ChevronDown).size(px(14.)).text_color(p.text_secondary))
            .on_click(cx.listener(move |this: &mut Picker, _, _, cx| {
                this.menu = if this.menu == which { 0 } else { which };
                // the root's click-away must not see this click and close what it just opened
                cx.stop_propagation();
                cx.notify();
            }))
            .into_any_element()
    }

    /// The open dropdown's list, hanging under its button (the button's wrapper is `relative`)
    /// and painted over everything through `deferred`.
    fn dropdown_list(
        &self,
        which: u8,
        items: Vec<String>,
        selected: usize,
        p: &Palette,
        scroll: &ScrollHandle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut list = v_flex()
            .id("picker-ddlist")
            .absolute()
            .top(px(42.))
            .left_0()
            .w(px(260.))
            .max_h(px(340.))
            .overflow_y_scroll()
            .track_scroll(scroll)
            .py_1()
            .rounded(theme::RADIUS_SM)
            .border_1()
            .border_color(p.border)
            .bg(p.card_bg)
            .shadow_lg();
        for (i, item) in items.iter().enumerate() {
            let on = i == selected;
            let picked = item.clone();
            list = list.child(
                h_flex()
                    .id(("picker-item", i))
                    .px_3()
                    .py_2()
                    .gap_2()
                    .hover(|s| s.bg(p.hover))
                    .when(on, |d| d.bg(p.selection).text_color(p.accent))
                    .text_color(p.text)
                    .child(div().flex_1().truncate().child(item.clone()))
                    .when(on, |d| d.child(Icon::new(L::Check).size(px(14.)).text_color(p.accent)))
                    .on_click(cx.listener(move |this: &mut Picker, _, _, cx| {
                        this.menu = 0;
                        if which == 1 {
                            if let Some(t) = Some(picked.clone()) {
                                this.theme = t;
                                this.cat = 0;
                                this.load_theme(cx);
                            }
                        } else {
                            this.cat = i;
                            let q = this.query.read(cx).value().to_lowercase();
                            this.refilter(&q, cx);
                        }
                        cx.notify();
                    })),
            );
        }
        // the overlay scrollbar, like the icon grid's: last child, painted over the list
        list = list.child(
            Scrollbar::vertical(scroll).id(("picker-ddscroll", which as usize)).mode(ScrollbarMode::Scrolling),
        );
        list.into_any_element()
    }

    /// Browse…: the desktop's own file chooser portal, filtered to pictures.
    fn browse(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let picked = cx.background_spawn(async move { rf_linux::shell::choose_file() }).await;
            let _ = this.update(cx, |this, cx| {
                let ok = picked.as_ref().is_some_and(|p| {
                    p.extension().is_some_and(|e| {
                        matches!(
                            e.to_string_lossy().to_ascii_lowercase().as_str(),
                            "png" | "svg" | "svgz" | "jpg" | "jpeg" | "webp" | "xpm" | "ico"
                        )
                    })
                });
                if ok {
                    this.selected = picked.map(|p| p.to_string_lossy().into_owned());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(icon) = self.selected.clone() else { return };
        // the picture is handed to the window that opened the picker, which previews it
        // there: the file list only changes when that window's OK or Apply is pressed,
        // and its Cancel leaves everything exactly as it was
        (self.on_pick)(icon, cx);
        // the main windows stop blocking (the picker has returned) and repaint
        PICKER_OPEN.store(false, std::sync::atomic::Ordering::Relaxed);
        crate::folder_view::refresh_windows(cx);
        window.remove_window();
    }
}

/// However the picker's window ends — OK, Cancel, the close button, the app quitting — the
/// flag cannot outlive the view, so the main windows never stay blocked by a ghost picker.
impl Drop for Picker {
    fn drop(&mut self) {
        PICKER_OPEN.store(false, std::sync::atomic::Ordering::Relaxed);
    }
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_window(window);
        self.decode_shown(cx);
        let grid: Vec<AnyElement> = self.filtered[..self.shown].iter().enumerate().map(|(idx, n)| self.cell(n, idx, &p, cx)).collect();
        let more = self.filtered.len() > self.shown;
        let mut cat_items = vec![crate::t!("All").to_string()];
        cat_items.extend(self.cats.iter().cloned());

        // each dropdown: the button in a `relative` wrapper, its list hanging under the button
        // and painted over everything through `deferred` — so it sits right below the button,
        // whatever width the button has
        let mut dd1 = div().relative().child(self.dropdown_btn(1, self.theme.clone(), &p, cx));
        if self.menu == 1 {
            let sel = self.themes.iter().position(|t| *t == self.theme).unwrap_or(0);
            dd1 = dd1.child(deferred(self.dropdown_list(1, self.themes.clone(), sel, &p, &self.dd_scroll1, cx)).with_priority(2));
        }
        let cat_label =
            if self.cat == 0 { crate::t!("All").to_string() } else { self.cats.get(self.cat - 1).cloned().unwrap_or_default() };
        let mut dd2 = div().relative().child(self.dropdown_btn(2, cat_label, &p, cx));
        if self.menu == 2 {
            dd2 = dd2.child(deferred(self.dropdown_list(2, cat_items, self.cat, &p, &self.dd_scroll2, cx)).with_priority(2));
        }

        let header = h_flex()
            .gap_3()
            .items_center()
            .pb_3()
            .child(dd1)
            .child(dd2)
            .child(div().flex_1().min_w_0().child(self.query.clone()));

        let mut inner = v_flex().child(div().flex().flex_wrap().content_start().gap_2().children(grid));
        if more {
            inner = inner.child(
                h_flex()
                    .id("picker-more")
                    .w_full()
                    .justify_center()
                    .py_2()
                    .on_click(cx.listener(|this: &mut Picker, _, _, cx| {
                        this.shown = (this.shown + CHUNK).min(this.filtered.len());
                        cx.notify();
                    }))
                    .child(div().text_color(p.accent).child(crate::t!("Show more…"))),
            );
        }
        // the overlay scrollbar: last child, painted over the grid, like the folder list's
        let body = v_flex()
            .id("picker-grid")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(inner)
            .child(Scrollbar::vertical(&self.scroll).id("picker-scrollbar").mode(ScrollbarMode::Scrolling));

        let footer = h_flex()
            .items_center()
            .gap_2()
            .pt_3()
            .child(
                h_flex()
                    .id("picker-browse")
                    .items_center()
                    .gap_2()
                    .px_4()
                    .py_2()
                    .rounded(theme::RADIUS_SM)
                    .border_1()
                    .border_color(p.border)
                    .bg(p.card_bg)
                    .text_color(p.text)
                    .hover(|s| s.opacity(0.9))
                    .on_click(cx.listener(|this: &mut Picker, _, _, cx| this.browse(cx)))
                    .child(Icon::new(L::FolderOpen).size(px(14.)).text_color(p.text_secondary))
                    .child(div().child(crate::t!("Browse…"))),
            )
            .child(div().flex_1())
            .child(
                h_flex()
                    .id("picker-cancel")
                    .items_center()
                    .gap_2()
                    .px_4()
                    .py_2()
                    .rounded(theme::RADIUS_SM)
                    .border_1()
                    .border_color(p.border)
                    .bg(p.card_bg)
                    .text_color(p.text)
                    .hover(|s| s.opacity(0.9))
                    .on_click(cx.listener(|this: &mut Picker, _, window, cx| {
                        if this.menu != 0 {
                            // the first click only dismisses an open dropdown
                            this.menu = 0;
                            cx.notify();
                        } else {
                            // Cancel: the picker returns nothing and the main windows wake up
                            PICKER_OPEN.store(false, std::sync::atomic::Ordering::Relaxed);
                            crate::folder_view::refresh_windows(cx);
                            window.remove_window();
                        }
                    }))
                    .child(div().child(crate::t!("Cancel"))),
            )
            .child(
                h_flex()
                    .id("picker-ok")
                    .items_center()
                    .gap_2()
                    .px_4()
                    .py_2()
                    .rounded(theme::RADIUS_SM)
                    .bg(p.accent)
                    .text_color(p.accent_text)
                    .hover(|s| s.opacity(0.9))
                    .when(self.selected.is_none(), |d| d.opacity(0.5))
                    .on_click(cx.listener(|this: &mut Picker, _, window, cx| {
                        if this.selected.is_some() {
                            this.apply(window, cx);
                        }
                    }))
                    .child(Icon::new(L::Check).size(px(14.)).text_color(p.accent_text))
                    .child(div().child(crate::t!("OK"))),
            );

        // a solid surface: the picker floats over the desktop, it does not blur it. A click
        // anywhere that is not a button or a list row bubbles to here and closes an open
        // dropdown (the dropdown buttons stop propagation, so opening one survives its own
        // click); the grid behind keeps scrolling, which a full-window layer used to disturb.
        let root = v_flex()
            .id("picker-root")
            .size_full()
            .p_4()
            .bg(p.card_bg)
            .on_click(cx.listener(|this: &mut Picker, _, _, cx| {
                if this.menu != 0 {
                    this.menu = 0;
                    cx.notify();
                }
            }))
            .child(
                v_flex()
                    .pb_2()
                    .child(div().text_base().font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(crate::t!("Select Icon"))),
            )
            .child(header)
            .child(body)
            .child(footer);
        root
    }
}