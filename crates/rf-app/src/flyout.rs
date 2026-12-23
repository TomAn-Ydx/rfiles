//! Flyouts with arbitrary content (the "Layout" panel…): a panel under a toolbar button, drawn
//! on the workspace's top layer ([`current`]), closed by clicking elsewhere or Esc. Menus use
//! `fluent_menu`; this is for panels with controls.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::v_flex;
use gpui_kit::*;

use crate::theme::Palette;

/// Builds the flyout content on every frame (so it always shows the current state).
pub type Body = Rc<dyn Fn(&Palette, &mut Window, &mut App) -> AnyElement>;

/// A flyout drawn inside its owner window.
struct Inline {
    owner: AnyWindowHandle,
    /// Top-left in the owner's window coordinates (the x is ignored when `right` is set).
    pos: Point<Pixels>,
    /// When the flyout opened against the window's right edge: its inset from that edge, so
    /// it stays right-aligned as the window is resized.
    right: Option<Pixels>,
    width: f32,
    body: Body,
    focus: FocusHandle,
    /// Focus to give back on close.
    restore: Option<FocusHandle>,
}

struct Host {
    inline: Option<Inline>,
    key: &'static str,
    /// When a flyout closed itself (focus left): a click on its button right after is the
    /// click that closed it, not a request to reopen.
    closed: Option<(&'static str, Instant)>,
}
impl Global for Host {}

fn host(cx: &mut App) -> &mut Host {
    if !cx.has_global::<Host>() {
        cx.set_global(Host { inline: None, key: "", closed: None });
    }
    cx.global_mut::<Host>()
}

/// Whether a flyout is open (toolbar buttons hide their tooltips meanwhile).
pub fn is_open(cx: &App) -> bool {
    cx.try_global::<Host>().is_some_and(|h| h.inline.is_some())
}

/// Closes the open flyout, if any.
pub fn close(cx: &mut App) {
    if let Some(i) = host(cx).inline.take() {
        // after the current update: the owner may be the window being updated
        cx.defer(move |cx| {
            let _ = i.owner.update(cx, |_, window, cx| {
                if let Some(f) = &i.restore {
                    window.focus(f, cx);
                }
                window.refresh();
            });
        });
    }
}

/// Opens (or, when the same one is open, closes) the flyout `key` under `pos` (owner window
/// coordinates, the flyout's top-left), `width` logical pixels wide.
pub fn toggle(key: &'static str, pos: Point<Pixels>, width: f32, body: Body, owner: &mut Window, cx: &mut App) {
    let h = host(cx);
    if h.inline.is_some() && h.key == key {
        close(cx);
        return;
    }
    if h.closed.is_some_and(|(k, t)| k == key && t.elapsed() < Duration::from_millis(350)) {
        h.closed = None;
        return;
    }
    close(cx);
    let vw = f32::from(owner.viewport_size().width);
    let min_x = 8.;
    let fits_x = vw - width - 8.;
    let max_x = fits_x.max(min_x);
    let want_x = f32::from(pos.x);
    // Clamped against the right edge (where the command bar's Layout button sits): remember
    // the edge alignment rather than the fixed x, so resizing the window moves the panel
    // with it instead of leaving it behind.
    let (x, right) = if want_x > max_x && fits_x >= min_x {
        (max_x, Some(px(vw - max_x - width)))
    } else {
        (want_x.clamp(min_x, max_x), None)
    };
    let focus = cx.focus_handle();
    let restore = owner.focused(cx);
    owner.focus(&focus, cx);
    let h = host(cx);
    h.inline = Some(Inline { owner: owner.window_handle(), pos: point(px(x), pos.y), right, width, body, focus, restore });
    h.key = key;
    owner.refresh();
}

/// The in-window flyout, if one is open in `window`: a click-away layer with the panel on it.
/// The workspace paints it as one of its top layers.
pub fn current(window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let (pos, right, width, body, focus, key) = {
        let i = cx.try_global::<Host>()?.inline.as_ref()?;
        if i.owner != window.window_handle() {
            return None;
        }
        (i.pos, i.right, i.width, i.body.clone(), i.focus.clone(), cx.global::<Host>().key)
    };
    let x = match right {
        // right-aligned: follow the window's current width
        Some(inset) => (f32::from(window.viewport_size().width) - width - f32::from(inset)).max(8.),
        None => f32::from(pos.x),
    };
    let p = Palette::for_window(window);
    let content = body(&p, window, cx);
    let dismiss = move |cx: &mut App| {
        // the click that closes it may land on the flyout's own button: don't reopen there
        host(cx).closed = Some((key, Instant::now()));
        close(cx);
    };
    Some(
        div()
            .id("flyout-layer")
            .absolute()
            .inset_0()
            // swallow hover and clicks so the file list behind stays inert while the panel is up;
            // once it closes the layer is gone and the list reacts again
            .occlude()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| dismiss(cx))
            .on_mouse_down(MouseButton::Right, move |_, _, cx| dismiss(cx))
            .child(
                v_flex()
                    .id("flyout-panel")
                    .absolute()
                    .left(px(x))
                    .top(pos.y)
                    .w(px(width))
                    .max_h(window.viewport_size().height - pos.y - px(8.))
                    .overflow_y_scroll()
                    .rounded(crate::theme::RADIUS)
                    .bg(p.card_bg)
                    .border_1()
                    .border_color(p.border)
                    .shadow_lg()
                    .text_color(p.text)
                    .track_focus(&focus)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .on_scroll(|_, _, cx| cx.stop_propagation())
                    .on_key_down(|ev: &KeyDownEvent, _, cx| {
                        if ev.keystroke.key == "escape" {
                            close(cx);
                        }
                    })
                    .child(content),
            )
            .into_any_element(),
    )
}
