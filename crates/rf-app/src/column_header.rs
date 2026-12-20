//! The details view's column header bar: one implementation, used by the folder's details
//! list and by the Trash page, so both sort, resize, fit and reorder their columns the
//! same way. The host pushes a [`Spec`] before each render and reacts to [`Event`]s: the
//! header owns the look and the interaction, the host owns what the columns mean.

use gpui_kit::assets::IconName as L;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_core::SortDir;

use crate::theme::{self, Palette};

/// A column's width bounds, px: narrow enough to fold away, wide enough to read.
pub(crate) const MIN_W: f32 = 70.;
pub(crate) const MAX_W: f32 = 1000.;

/// A resize in flight: (the host's column index, where the pointer went down in px, how
/// wide the column was then).
pub(crate) type ResizeDrag = (usize, f32, f32);

/// One header cell as the host describes it.
#[derive(Clone, Copy)]
pub(crate) struct Cell {
    /// Element id ("h-name", "rb-h-loc", …).
    pub id: &'static str,
    /// The label (t!() text).
    pub label: &'static str,
    /// Sortable: gets the click, the hover and the sort arrow.
    pub sortable: bool,
    /// Where the column sorts: (its place among the sort keys, the arrow's direction);
    /// None: the column does not sort.
    pub place: Option<(usize, SortDir)>,
    /// Width in px (the flexing Name column ignores it).
    pub width: f32,
    /// The text hugs the right edge (the Size column).
    pub right: bool,
    /// A resize handle stands on its right edge.
    pub resize: bool,
    /// The column can be dragged onto another header to take its place.
    pub reorderable: bool,
    /// The host's own index for this column: what the events carry.
    pub ix: usize,
}

/// Everything the header renders from; the host pushes it before each render.
#[derive(Clone)]
pub(crate) struct Spec {
    /// The Name column: first, and standing still while the rest scroll.
    pub name: Cell,
    /// The Name column takes the leftover width (the Trash) instead of a fixed one.
    pub name_flex: bool,
    /// The columns after Name, left to right, in the order they show.
    pub cells: Vec<Cell>,
    /// How far the strip after Name is scrolled sideways, px.
    pub h_off: f32,
    /// More than one column sorts: the marks carry each sorting column's number.
    pub multi: bool,
    /// Right-click on the bar asks the host for its menu.
    pub menu: bool,
}

/// What the header asks of its host.
pub(crate) enum Event {
    /// A sortable header was clicked (the host's column index).
    Sort(usize),
    /// A sortable header was clicked with Shift held: the host adds it to the sort.
    SortAdded(usize),
    /// A column was dragged to `w` px — live, while the handle moves.
    Resize(usize, f32),
    /// A handle was double-clicked: fit that column to its contents.
    Fit(usize),
    /// A header was dropped on another: (moved column, target column).
    Reorder(usize, usize),
    /// Right-click on the bar: the host may show its menu.
    MenuRight,
}

impl EventEmitter<Event> for ColumnHeader {}

/// Drag payload of a header column's right edge.
#[derive(Clone)]
pub(crate) struct ColumnResize;

/// The resize / column-move drag's empty ghost.
pub(crate) struct ColumnGhost;

impl Render for ColumnGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// A header column in the hand, to be put in another place (as Explorer moves a column by
/// dragging its header). From rustyfiles 1.0.2.
#[derive(Clone, Copy)]
pub(crate) struct CellMove(pub usize);

pub(crate) struct ColumnHeader {
    spec: Spec,
    drag: Option<ResizeDrag>,
}

impl ColumnHeader {
    pub(crate) fn new(spec: Spec) -> Self {
        Self { spec, drag: None }
    }

    /// The host's view of the columns, pushed before each render.
    pub(crate) fn set_spec(&mut self, spec: Spec, cx: &mut Context<Self>) {
        self.spec = spec;
        cx.notify();
    }
}

impl Render for ColumnHeader {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_window(window);
        let spec = self.spec.clone();
        // drag handle on a column's right edge: dragging right widens it (the sideways room
        // shrinks); the handle belongs to the column it stands on, as in a table
        let handle = |ix: usize, w: f32, cx: &mut Context<Self>| {
            div()
                .id(("col-resize", ix))
                .absolute()
                .right(px(-4.))
                .top_0()
                .h_full()
                .w(px(8.))
                .cursor_col_resize()
                .child(div().mx_auto().w(px(1.)).h_full().bg(p.divider))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        // a double click fits the column to what's in it, as Excel does
                        if ev.click_count == 2 {
                            this.drag = None;
                            cx.emit(Event::Fit(ix));
                            return;
                        }
                        this.drag = Some((ix, f32::from(ev.position.x), w));
                    }),
                )
                .on_drag(ColumnResize, |_, _, _, cx| cx.new(|_| ColumnGhost))
        };
        // one cell: the label, the sort arrow when it carries the sort, the click that sorts
        let cell_el = |c: &Cell, flex: bool, cx: &mut Context<Self>| -> Stateful<Div> {
            if !c.sortable {
                // a plain label (the details view's tag/git/sync columns): no click, no arrow
                return h_flex()
                    .id(c.id)
                    .h_full()
                    .px_2()
                    .items_center()
                    .w(px(c.width))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .text_color(p.text_secondary)
                    .child(div().min_w_0().whitespace_nowrap().overflow_hidden().text_overflow(crate::theme::ellipsis()).child(c.label))
                    .relative();
            }
            let ix = c.ix;
            let d = h_flex()
                .id(c.id)
                .h_full()
                .px_2()
                .gap_1()
                .items_center()
                .rounded(theme::RADIUS_SM)
                .cursor_pointer()
                .hover(|s| s.bg(p.hover))
                .text_color(if c.place.is_some() { p.text } else { p.text_secondary })
                .when(c.right, |d| d.justify_end())
                .overflow_hidden()
                .child(div().min_w_0().whitespace_nowrap().overflow_hidden().text_overflow(crate::theme::ellipsis()).child(c.label))
                .when_some(c.place, |d, place| {
                    // the column's own arrow, and its number once more than one column sorts
                    let arrow = if place.1 == SortDir::Asc { L::ChevronUp } else { L::ChevronDown };
                    d.child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .child(Icon::new(arrow).size(px(12.)).flex_shrink_0().text_color(p.text_secondary))
                            .when(spec.multi, |d| d.child(div().text_size(px(10.)).text_color(p.text_secondary).child(format!("{}", place.0 + 1)))),
                    )
                })
                // (Shift: one more column in the sort, or flips the direction of one that is)
                .on_click(cx.listener(move |_, ev: &ClickEvent, _, cx| {
                    if ev.modifiers().shift { cx.emit(Event::SortAdded(ix)) } else { cx.emit(Event::Sort(ix)) }
                }));
            // every column stands at its width: they keep to the left and the leftover space
            // stays empty on the right — the flexing Name takes what's left
            if flex {
                d.flex_1().min_w_0()
            } else {
                d.w(px(c.width)).flex_shrink_0()
            }
        };
        let mut row = h_flex()
            .h(px(30.))
            .px(px(10.))
            .overflow_hidden()
            .text_xs()
            .border_b_1()
            .border_color(p.divider)
            .on_drag_move(cx.listener(|this, e: &DragMoveEvent<ColumnResize>, _, cx| {
                let Some((ix, sx, sw)) = this.drag else { return };
                // the column grows with the pointer, clamped to the drag's bounds
                let w = (sw + (f32::from(e.event.position.x) - sx)).clamp(MIN_W, MAX_W).round();
                cx.emit(Event::Resize(ix, w));
            }));
        if spec.menu {
            row = row.on_mouse_down(
                MouseButton::Right,
                cx.listener(|_, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(Event::MenuRight);
                }),
            );
        }
        let name = cell_el(&spec.name, spec.name_flex, cx);
        let name = if spec.name.resize {
            name.relative().child(handle(spec.name.ix, spec.name.width, cx))
        } else {
            name.relative()
        };
        // the columns after Name: clipped to what the pane shows and scrolled sideways as the
        // rows are (Name stands still)
        let (drop_bg, drop_line) = (p.hover, p.accent);
        let mut els: Vec<AnyElement> = Vec::with_capacity(spec.cells.len());
        for c in &spec.cells {
            let el = cell_el(c, false, cx);
            let el = if c.resize { el.relative().child(handle(c.ix, c.width, cx)) } else { el.relative() };
            // a header picked up and dropped on another takes its place
            let el = if c.reorderable {
                let to = c.ix;
                let from = c.ix;
                el.on_drag(CellMove(from), |_, _, _, cx| cx.new(|_| ColumnGhost))
                    .drag_over::<CellMove>(move |s, _, _, _| s.bg(drop_bg).border_l_2().border_color(drop_line))
                    .on_drop(cx.listener(move |_this, m: &CellMove, _, cx| cx.emit(Event::Reorder(m.0, to))))
            } else {
                el
            };
            els.push(el.into_any_element());
        }
        row.child(name.into_any_element()).child(
            div()
                .h_full()
                .flex()
                .flex_shrink(1.)
                .min_w_0()
                .overflow_hidden()
                .child(h_flex().h_full().flex_shrink_0().relative().left(px(-spec.h_off)).children(els)),
        )
    }
}

/// The pixel width `s` takes in the window's UI font at `size` px (`mono`: the monospace
/// font, as the permissions column uses).
pub(crate) fn text_px(window: &mut Window, s: &str, size: f32, mono: bool) -> f32 {
    if s.is_empty() {
        return 0.;
    }
    let mut f = window.text_style().font();
    if mono {
        f.family = "monospace".into();
    }
    let run = TextRun { len: s.len(), font: f, color: Hsla::default(), background_color: None, underline: None, strikethrough: None };
    f32::from(window.text_system().shape_line(s.to_string().into(), px(size), &[run], None).width)
}

/// The width a column fits at: its header's width (plus the room for the sort arrow)
/// against its widest cell, plus padding and a pixel of slack, clamped to the drag's bounds.
pub(crate) fn fit_px(widest: f32) -> f32 {
    (widest + 16. + 6.).clamp(MIN_W, MAX_W).round()
}
