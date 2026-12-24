//! Recycle Bin page: list deleted items, restore, empty. All shell work off the UI thread.
//!
//! The list looks like the folder's: the details view's own column header (the shared
//! component — click to sort, drag the edge to resize, double-click to fit), the scrollbar
//! Settings → "Show scrollbar" asks for, and the desktop's own pictures for the items (the
//! same cache the file list draws from), with the bundled glyph standing in while a picture loads.

use crate::t;
use std::collections::HashSet;
use std::path::Path;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_core::{format, SortDir};
use rf_core::{Entry, EntryKind};
use rf_linux::recycle::RecycleItem;

use crate::column_header::{self, Cell, ColumnHeader, Event as HeaderEvent, Spec};
use crate::image_cache::ImageCache;
use crate::theme::{self, Palette};

/// The Trash's columns, as their headers sort them.
#[derive(Clone, Copy, PartialEq)]
enum SortCol {
    Name,
    Location,
    Deleted,
    Size,
}

pub struct RecycleView {
    /// The file list's picture cache: the rows wear the desktop's own icons.
    images: Entity<ImageCache>,
    /// The list's scroll position, so the scrollbar can follow it.
    scroll: UniformListScrollHandle,
    /// The column header — the details view's own component.
    header: Option<Entity<ColumnHeader>>,
    /// The items in load order (newest deleted first); the rows follow `order`.
    items: Vec<RecycleItem>,
    /// The rows' order: indices into `items`, per the header's sort.
    order: Vec<usize>,
    /// The column the rows are sorted by, and its direction.
    sort: (SortCol, SortDir),
    /// Widths (px) of the Original location, Date deleted and Size columns, dragged in the header.
    col_w: [f32; 3],
    selected: HashSet<usize>,
    loading: bool,
    busy: bool,
    _task: Option<Task<()>>,
}

impl RecycleView {
    pub fn new(images: Entity<ImageCache>, cx: &mut Context<Self>) -> Self {
        // pictures are read in the background: repaint when the cache gains one
        cx.observe(&images, |_, _, cx| cx.notify()).detach();
        let mut this = Self {
            images,
            scroll: UniformListScrollHandle::new(),
            header: None,
            items: Vec::new(),
            order: Vec::new(),
            // newest deleted first, as the page has always shown them
            sort: (SortCol::Deleted, SortDir::Desc),
            col_w: [260., 130., 90.],
            selected: HashSet::new(),
            loading: true,
            busy: false,
            _task: None,
        };
        this.reload(cx);
        this
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        let work = cx.background_spawn(async move {
            rf_linux::shell::ensure_com();
            rf_linux::recycle::list().unwrap_or_default()
        });
        self._task = Some(cx.spawn(async move |this, cx| {
            let mut items = work.await;
            items.sort_by(|a, b| b.deleted_ms.cmp(&a.deleted_ms));
            let _ = this.update(cx, |v, cx| {
                v.items = items;
                v.order = (0..v.items.len()).collect();
                v.reorder();
                v.selected.clear();
                v.loading = false;
                v.busy = false;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn run(&mut self, cx: &mut Context<Self>, f: impl FnOnce() -> anyhow::Result<()> + Send + 'static) {
        self.busy = true;
        let work = cx.background_spawn(async move {
            rf_linux::shell::ensure_com();
            if let Err(e) = f() {
                log::warn!("recycle: {e:#}");
            }
        });
        cx.spawn(async move |this, cx| {
            work.await;
            let _ = this.update(cx, |v, cx| v.reload(cx));
        })
        .detach();
        cx.notify();
    }

    fn restore_selected(&mut self, cx: &mut Context<Self>) {
        let items: Vec<RecycleItem> = self.selected.iter().filter_map(|&i| self.items.get(i).cloned()).collect();
        if !items.is_empty() {
            self.run(cx, move || rf_linux::recycle::restore(&items));
        }
    }

    fn empty_bin(&mut self, cx: &mut Context<Self>) {
        // confirm = true → Windows asks the user first
        self.run(cx, || rf_linux::recycle::empty(true));
    }

    /// Puts `order` in the header's sort order; equal items keep the load order.
    fn reorder(&mut self) {
        let (col, dir) = self.sort;
        let items = &self.items;
        self.order.sort_by(|&a, &b| {
            let (a, b) = (&items[a], &items[b]);
            let c = match col {
                SortCol::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                SortCol::Location => a
                    .original_location
                    .to_lowercase()
                    .cmp(&b.original_location.to_lowercase())
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
                SortCol::Deleted => a.deleted_ms.cmp(&b.deleted_ms),
                SortCol::Size => a.size.cmp(&b.size),
            };
            if dir == SortDir::Desc {
                c.reverse()
            } else {
                c
            }
        });
    }

    /// A header was clicked: the same column flips its way, another starts as the details
    /// view starts it (dates and sizes newest/biggest first).
    fn set_sort(&mut self, col: SortCol, cx: &mut Context<Self>) {
        let (key, dir) = self.sort;
        self.sort = if key == col {
            (col, dir.flip())
        } else {
            (col, match col {
                SortCol::Deleted | SortCol::Size => SortDir::Desc,
                _ => SortDir::Asc,
            })
        };
        self.reorder();
        cx.notify();
    }

    /// What the shared column header asks of the Trash.
    fn header_event(&mut self, _source: &Entity<ColumnHeader>, ev: &HeaderEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            HeaderEvent::Sort(ix) => {
                let col = match ix {
                    0 => SortCol::Location,
                    1 => SortCol::Deleted,
                    2 => SortCol::Size,
                    3 => SortCol::Name,
                    _ => return,
                };
                self.set_sort(col, cx);
            }
            // the Trash sorts by a single column: Shift has nothing to add
            HeaderEvent::SortAdded(_) => {}
            HeaderEvent::Resize(ix, w) => {
                self.col_w[*ix] = *w;
                cx.notify();
            }
            HeaderEvent::Fit(ix) => {
                self.col_w[*ix] = self.fit_column(*ix, window);
                cx.notify();
            }
            // the Trash's columns don't move about
            HeaderEvent::Reorder(..) => {}
            HeaderEvent::MenuRight => {
                // the same menu as the details view: fit every column to its contents
                let me = cx.entity().downgrade();
                let fit = crate::fluent_menu::Item::action(t!("Size all columns to fit"), crate::fluent_menu::MenuIcon::Lucide(L::MoveHorizontal), move |window, cx| {
                    let _ = me.update(cx, |v, cx| {
                        for ix in 0..3 {
                            let w = v.fit_column(ix, window);
                            v.col_w[ix] = w;
                        }
                        cx.notify();
                    });
                });
                crate::fluent_menu::show(crate::fluent_menu::Menu { quick: Vec::new(), items: vec![fit] }, window.mouse_position(), window, cx);
            }
        }
    }

    /// The width column `ix` needs for its title and its widest entry, px — measured as the
    /// details view measures its columns.
    fn fit_column(&self, ix: usize, window: &mut Window) -> f32 {
        let rem = f32::from(window.rem_size());
        let header = match ix {
            0 => t!("Original location"),
            1 => t!("Date deleted"),
            _ => t!("Size"),
        };
        // the label, and the sort arrow it may carry
        let mut widest = column_header::text_px(window, header, rem * 0.75, false) + 16.;
        for &i in &self.order {
            let it = &self.items[i];
            let (date, size) = (format::datetime(it.deleted_ms), format::size(it.size));
            let text = match ix {
                0 => it.original_location.as_str(),
                1 => date.as_str(),
                _ => size.as_str(),
            };
            widest = widest.max(column_header::text_px(window, text, rem * 0.875, false));
        }
        column_header::fit_px(widest)
    }
}

fn button(id: &'static str, icon: L, label: &'static str, enabled: bool, p: &Palette) -> Stateful<Div> {
    h_flex()
        .id(id)
        .h(px(30.))
        .px_3()
        .gap_2()
        .items_center()
        .rounded(theme::RADIUS_SM)
        .text_sm()
        .bg(p.hover)
        .when(enabled, |d| d.hover(|s| s.bg(p.pressed)).cursor_pointer())
        .when(!enabled, |d| d.opacity(0.5))
        .child(Icon::new(icon).size(px(14.)))
        .child(label)
}

impl Render for RecycleView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_window(window);
        let total: u64 = self.items.iter().map(|i| i.size).sum();
        let has_sel = !self.selected.is_empty();
        let top = h_flex()
            .px_4()
            .py_3()
            .gap_2()
            .items_center()
            .border_b_1()
            .border_color(p.divider)
            .child(Icon::new(L::Trash).size(px(18.)).text_color(p.text_secondary))
            .child(
                v_flex()
                    .flex_1()
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(t!("Trash")))
                    .child(div().text_xs().text_color(p.text_secondary).child(format!(
                        "{} · {}",
                        crate::i18n::items(self.items.len()),
                        format::size(total)
                    ))),
            )
            .child(
                button("rb-restore", L::Undo2, t!("Restore"), has_sel && !self.busy, &p)
                    .on_click(cx.listener(|this, _, _, cx| this.restore_selected(cx))),
            )
            .child(
                button("rb-empty", L::Trash, t!("Empty Trash"), !self.items.is_empty() && !self.busy, &p)
                    .on_click(cx.listener(|this, _, _, cx| this.empty_bin(cx))),
            );

        // the columns' header — the details view's own component: click sorts, the edge
        // resizes, a double click fits, right-click fits all
        let spec = Spec {
            name: Cell { id: "rb-h-name", label: t!("Name"), sortable: true, place: (self.sort.0 == SortCol::Name).then(|| (0, self.sort.1)), width: 0., right: false, resize: false, reorderable: false, ix: 3 },
            // the Name takes the leftover room; the three data columns stand at their widths
            name_flex: true,
            cells: vec![
                Cell { id: "rb-h-loc", label: t!("Original location"), sortable: true, place: (self.sort.0 == SortCol::Location).then(|| (0, self.sort.1)), width: self.col_w[0], right: false, resize: true, reorderable: false, ix: 0 },
                Cell { id: "rb-h-deleted", label: t!("Date deleted"), sortable: true, place: (self.sort.0 == SortCol::Deleted).then(|| (0, self.sort.1)), width: self.col_w[1], right: false, resize: true, reorderable: false, ix: 1 },
                Cell { id: "rb-h-size", label: t!("Size"), sortable: true, place: (self.sort.0 == SortCol::Size).then(|| (0, self.sort.1)), width: self.col_w[2], right: true, resize: true, reorderable: false, ix: 2 },
            ],
            h_off: 0.,
            // the Trash sorts by a single column: no numbered marks
            multi: false,
            menu: true,
        };
        let header = match self.header.clone() {
            Some(h) => {
                h.update(cx, |h, cx| h.set_spec(spec, cx));
                h
            }
            None => {
                let h = cx.new(|_| ColumnHeader::new(spec));
                cx.subscribe_in(&h, window, Self::header_event).detach();
                self.header = Some(h.clone());
                h
            }
        };

        let body: AnyElement = if self.loading && self.items.is_empty() {
            div().p_6().text_sm().text_color(p.text_secondary).child(t!("Loading…")).into_any_element()
        } else if self.items.is_empty() {
            v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_2()
                .child(Icon::new(L::Trash).size(px(40.)).text_color(p.text_tertiary))
                .child(div().text_color(p.text_secondary).child(t!("The Trash is empty")))
                .into_any_element()
        } else {
            // the list in a relative box, the scrollbar painted over its right edge — the
            // folder view's arrangement, shown as Settings → "Show scrollbar" asks
            let bars = cx.global::<crate::settings::Settings>().show_scrollbar;
            let n = self.items.len();
            v_flex()
                .flex_1()
                .min_h_0()
                .relative()
                .child(
                    uniform_list(
                        "recycle-rows",
                        n,
                        cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                            let p = Palette::for_window(window);
                            range
                                .map(|vi| {
                                    // the row's place in the header's sort order
                                    let i = this.order[vi];
                                    let it = &this.items[i];
                                    let sel = this.selected.contains(&i);
                                    // the item's own picture, as the file list draws it: the trash
                                    // copy on disk answers for its type, like any listed file
                                    let ppath = Path::new(&it.parsing_path);
                                    let entry = Entry::new(
                                        ppath.file_name().and_then(|n| n.to_str()).unwrap_or(&it.name),
                                        if it.is_dir { EntryKind::Dir } else { EntryKind::File },
                                        it.size,
                                        it.deleted_ms,
                                        0,
                                        0,
                                    );
                                    let icon = ppath.parent().and_then(|d| this.images.update(cx, |c, cx| c.icon(d, &entry, cx)));
                                    let cat = crate::icons::category(&entry);
                                    let visual: AnyElement = match icon {
                                        Some(im) => img(im).size(px(16.)).flex_shrink_0().into_any_element(),
                                        None => Icon::new(crate::icons::icon_for(cat))
                                            .size(px(16.))
                                            .text_color(theme::kind_color(cat, p.dark))
                                            .into_any_element(),
                                    };
                                    h_flex()
                                        .id(("rb", i))
                                        .w_full()
                                        .h(theme::ROW_H)
                                        // the details view's row shape: no gaps, the cells pad
                                        // themselves, so the header's cells line up with these
                                        .px(px(4.))
                                        .items_center()
                                        .rounded(theme::RADIUS_SM)
                                        .text_sm()
                                        .when(sel, |d| d.bg(p.selection))
                                        .when(!sel, |d| d.hover(|s| s.bg(p.hover)))
                                        .child(visual)
                                        .child(div().flex_1().min_w_0().overflow_hidden().text_overflow(crate::theme::ellipsis()).whitespace_nowrap().child(it.name.clone()))
                                        .child(
                                            div()
                                                .w(px(this.col_w[0]))
                                                .flex_shrink_0()
                                                .px_2()
                                                .overflow_hidden()
                                                .text_overflow(crate::theme::ellipsis())
                                                .whitespace_nowrap()
                                                .text_color(p.text_secondary)
                                                .child(it.original_location.clone()),
                                        )
                                        .child(div().w(px(this.col_w[1])).flex_shrink_0().px_2().text_color(p.text_secondary).child(format::datetime(it.deleted_ms)))
                                        .child(
                                            div()
                                                .w(px(this.col_w[2]))
                                                .flex_shrink_0()
                                                .px_2()
                                                .flex()
                                                .justify_end()
                                                .whitespace_nowrap()
                                                .overflow_hidden()
                                                .text_color(p.text_secondary)
                                                .child(format::size(it.size)),
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                                if ev.modifiers.control {
                                                    if !this.selected.remove(&i) {
                                                        this.selected.insert(i);
                                                    }
                                                } else {
                                                    this.selected.clear();
                                                    this.selected.insert(i);
                                                }
                                                cx.notify();
                                            }),
                                        )
                                        .into_any_element()
                                })
                                .collect::<Vec<_>>()
                        }),
                    )
                    .track_scroll(&self.scroll)
                    .flex_1()
                    .p_1p5(),
                )
                .when(bars, |d| d.child(Scrollbar::vertical(&self.scroll).id("recycle-scrollbar").mode(cx.global::<crate::settings::Settings>().scrollbar_mode())))
                .into_any_element()
        };
        v_flex()
            .size_full()
            .child(top)
            // no column header over a loading or empty page
            .when(!self.items.is_empty(), |d| d.child(header))
            .child(body)
    }
}