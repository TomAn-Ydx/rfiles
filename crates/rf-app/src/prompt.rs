//! A small Fluent dialog (title, message, optional text box, buttons) drawn by the app, so
//! questions look like the rest of rfiles instead of a Win32 message box. One at a time;
//! the workspace of its window paints it on top.

use std::rc::Rc;

use gpui_kit::assets::IconName as L;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::theme::{self, Palette};

/// Button handler: gets the text box value (if any). `Err(message)` keeps the dialog open and
/// shows the message under the text box (invalid input).
pub type OnButton = Rc<dyn Fn(Option<String>, &mut Window, &mut App) -> Result<(), String>>;

pub struct Button {
    pub label: SharedString,
    pub kind: Kind,
    pub run: OnButton,
    /// Enter presses it (a Primary button is pressed by Enter anyway).
    pub enter: bool,
    /// A successful `run` leaves the dialog open (the button started something that reports
    /// its outcome through [`DialogView::set_status`] / [`DialogView::set_error`]).
    pub keep_open: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Normal,
    Danger,
}

impl Button {
    pub fn new(label: impl Into<SharedString>, kind: Kind, run: impl Fn(Option<String>, &mut Window, &mut App) -> Result<(), String> + 'static) -> Self {
        Self { label: label.into(), kind, run: Rc::new(run), enter: false, keep_open: false }
    }
    /// Keeps the dialog open after a successful press (see [`Button::keep_open`]).
    pub fn keep_open(mut self) -> Self {
        self.keep_open = true;
        self
    }
    /// Enter presses this button even though it isn't the Primary one (a Danger button the
    /// user has just asked for, like Delete permanently).
    pub fn on_enter(mut self) -> Self {
        self.enter = true;
        self
    }
    /// A button that just closes.
    pub fn cancel() -> Self {
        Self::new(crate::t!("Cancel"), Kind::Normal, |_, _, _| Ok(()))
    }
}

/// A labelled row of mutually exclusive options (segmented control). The caller keeps the
/// `selected` cell and reads it in its button handler.
pub struct Choice {
    pub label: SharedString,
    pub options: Vec<SharedString>,
    pub selected: Rc<std::cell::Cell<usize>>,
    /// Called when the user picks another option (the format dialog swaps the unit choices
    /// with the file system).
    pub on_change: Option<Rc<dyn Fn(usize, &mut Window, &mut App)>>,
}

/// A checkbox row. The caller keeps the `on` cell and reads it in its button handler.
pub struct Check {
    pub label: SharedString,
    pub on: Rc<std::cell::Cell<bool>>,
}

impl Check {
    pub fn new(label: impl Into<SharedString>, on: bool) -> Self {
        Self { label: label.into(), on: Rc::new(std::cell::Cell::new(on)) }
    }
}

pub struct DialogView {
    title: SharedString,
    message: Option<SharedString>,
    error: Option<SharedString>,
    status: Option<SharedString>,
    progress: Option<f32>,
    busy: bool,
    input: Option<Entity<InputState>>,
    /// A box of several lines in place of the text box (`show_lines`): Enter starts a new line there.
    area: Option<Entity<TextareaState>>,
    choices: Vec<Choice>,
    checks: Vec<Check>,
    buttons: Vec<Button>,
    focus: FocusHandle,
    _sub: Option<Subscription>,
}

struct Host(Option<(AnyWindowHandle, Entity<DialogView>, Option<FocusHandle>)>);
impl Global for Host {}

/// Shows a dialog. `input = Some(initial)` adds a text box (Enter = first Primary button).
pub fn show(
    title: impl Into<SharedString>,
    message: Option<String>,
    input: Option<(String, String)>,
    buttons: Vec<Button>,
    window: &mut Window,
    cx: &mut App,
) {
    show_with(title, message, input, Vec::new(), buttons, window, cx)
}

/// `show` plus option rows under the text box.
pub fn show_with(
    title: impl Into<SharedString>,
    message: Option<String>,
    input: Option<(String, String)>,
    choices: Vec<Choice>,
    buttons: Vec<Button>,
    window: &mut Window,
    cx: &mut App,
) {
    show_inner(title, message, input, false, choices, Vec::new(), buttons, window, cx)
}

/// `show_with` plus checkbox rows under the option rows, and a status line a background task
/// can update while the dialog stays open ([`Button::keep_open`]).
pub fn show_checked(
    title: impl Into<SharedString>,
    message: Option<String>,
    input: Option<(String, String)>,
    choices: Vec<Choice>,
    checks: Vec<Check>,
    buttons: Vec<Button>,
    window: &mut Window,
    cx: &mut App,
) {
    show_inner(title, message, input, false, choices, checks, buttons, window, cx)
}

/// A dialog whose text box hides what is typed (passwords).
pub fn show_secret(title: impl Into<SharedString>, message: Option<String>, placeholder: String, buttons: Vec<Button>, window: &mut Window, cx: &mut App) {
    show_inner(title, message, Some((String::new(), placeholder)), true, Vec::new(), Vec::new(), buttons, window, cx)
}

#[allow(clippy::too_many_arguments)]
fn show_inner(
    title: impl Into<SharedString>,
    message: Option<String>,
    input: Option<(String, String)>,
    masked: bool,
    choices: Vec<Choice>,
    checks: Vec<Check>,
    buttons: Vec<Button>,
    window: &mut Window,
    cx: &mut App,
) {
    let restore = window.focused(cx);
    let view = cx.new(|cx| {
        let input = input.map(|(initial, placeholder)| {
            cx.new(|cx| {
                let mut s = InputState::new(window, cx).placeholder(placeholder).masked(masked);
                s.set_value(initial, window, cx);
                s
            })
        });
        let sub = input.as_ref().map(|i| {
            cx.subscribe_in(i, window, |this: &mut DialogView, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.press_primary(window, cx);
                } else if let InputEvent::Change = ev {
                    if this.error.take().is_some() {
                        cx.notify();
                    }
                }
            })
        });
        DialogView {
            title: title.into(),
            message: message.map(Into::into),
            error: None,
            status: None,
            progress: None,
            busy: false,
            input,
            area: None,
            choices,
            checks,
            buttons,
            focus: cx.focus_handle(),
            _sub: sub,
        }
    });
    match view.read(cx).input.clone() {
        Some(i) => i.update(cx, |s, cx| s.focus(window, cx)),
        None => window.focus(&view.read(cx).focus.clone(), cx),
    }
    cx.set_global(Host(Some((window.window_handle(), view, restore))));
    window.refresh();
}

/// A dialog with a box of several lines (its placeholder `placeholder`); the buttons get its text.
pub fn show_lines(title: impl Into<SharedString>, message: Option<String>, placeholder: String, buttons: Vec<Button>, window: &mut Window, cx: &mut App) {
    let restore = window.focused(cx);
    let view = cx.new(|cx| {
        let area = cx.new(|cx| TextareaState::new(window, cx).placeholder(placeholder));
        DialogView {
            title: title.into(),
            message: message.map(Into::into),
            error: None,
            status: None,
            progress: None,
            busy: false,
            input: None,
            area: Some(area),
            choices: Vec::new(),
            checks: Vec::new(),
            buttons,
            focus: cx.focus_handle(),
            _sub: None,
        }
    });
    if let Some(a) = view.read(cx).area.clone() {
        a.update(cx, |s, cx| s.focus(window, cx));
    }
    cx.set_global(Host(Some((window.window_handle(), view, restore))));
    window.refresh();
}

pub fn current(window: &Window, cx: &App) -> Option<Entity<DialogView>> {
    let (handle, view, _) = cx.try_global::<Host>()?.0.as_ref()?;
    (*handle == window.window_handle()).then(|| view.clone())
}

pub fn close(window: &mut Window, cx: &mut App) {
    let Some(Some((_, _, restore))) = cx.try_global::<Host>().map(|h| h.0.clone()) else { return };
    cx.set_global(Host(None));
    if let Some(f) = restore {
        window.focus(&f, cx);
    }
    window.refresh();
}

impl DialogView {
    fn value(&self, cx: &App) -> Option<String> {
        self.input.as_ref().map(|i| i.read(cx).value().to_string()).or_else(|| self.area.as_ref().map(|a| a.read(cx).value().to_string()))
    }

    fn press(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.buttons.get(ix) else { return };
        let (run, value) = (b.run.clone(), self.value(cx));
        match run(value, window, cx) {
            Ok(()) if !b.keep_open => close(window, cx),
            Ok(()) => {}
            Err(e) => {
                self.error = Some(e.into());
                cx.notify();
            }
        }
    }

    fn press_primary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ix = self.buttons.iter().position(|b| b.enter).or_else(|| self.buttons.iter().position(|b| b.kind == Kind::Primary));
        if let Some(ix) = ix {
            self.press(ix, window, cx);
        }
    }

    /// The selected option of the `ix`th [`Choice`].
    pub fn choice_ix(&self, ix: usize) -> usize {
        self.choices.get(ix).map(|c| c.selected.get()).unwrap_or(0)
    }

    /// Replaces the options of the `ix`th [`Choice`] and puts the selection back on the first.
    pub fn set_options(&mut self, ix: usize, options: Vec<SharedString>) {
        if let Some(c) = self.choices.get_mut(ix) {
            c.options = options;
            c.selected.set(0);
        }
    }

    /// The text box value ("" when the dialog has none).
    pub fn input_text(&self, cx: &App) -> String {
        self.input.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default()
    }

    /// Whether the `ix`th [`Check`] is ticked.
    pub fn check_on(&self, ix: usize) -> bool {
        self.checks.get(ix).is_some_and(|c| c.on.get())
    }

    /// Whether a button started work that the dialog is waiting for.
    pub fn is_busy(&self) -> bool {
        self.busy
    }

    /// Marks the dialog busy and shows `status` under the options.
    pub fn start(&mut self, status: &str) {
        self.busy = true;
        self.error = None;
        self.status = Some(status.into());
    }

    /// Ends the busy state with a success line (the dialog stays open).
    pub fn done(&mut self, status: &str) {
        self.busy = false;
        self.progress = None;
        self.status = Some(status.into());
    }

    /// Ends the busy state with an error (shown in red under the input).
    pub fn failed(&mut self, error: &str) {
        self.busy = false;
        self.progress = None;
        self.status = None;
        self.error = Some(error.into());
    }

    /// While busy: shows `status` and a progress bar filling to `frac` (0…1).
    pub fn tick(&mut self, status: &str, frac: f32) {
        self.status = Some(status.into());
        self.progress = Some(frac.clamp(0.0, 1.0));
    }
}

impl Render for DialogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_window(window);
        let mut buttons = h_flex().gap_2().justify_end();
        for (ix, b) in self.buttons.iter().enumerate() {
            let (bg, fg) = match b.kind {
                Kind::Primary => (p.accent, p.accent_text),
                Kind::Danger => (p.danger, p.accent_text),
                Kind::Normal => (p.hover, p.text),
            };
            buttons = buttons.child(
                div()
                    .id(("dlg-btn", ix))
                    .min_w(px(96.))
                    .h(px(32.))
                    .px_4()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme::RADIUS_SM)
                    .text_sm()
                    .bg(bg)
                    .text_color(fg)
                    .when(b.kind == Kind::Normal, |d| d.border_1().border_color(p.border))
                    .hover(|s| s.opacity(0.9))
                    .active(|s| s.opacity(0.8))
                    .child(b.label.clone())
                    .on_click(cx.listener(move |this, _, window, cx| this.press(ix, window, cx))),
            );
        }
        let mut choice_rows = Vec::new();
        for (ci, c) in self.choices.iter().enumerate() {
            let mut seg = h_flex().flex_wrap().p(px(2.)).gap(px(2.)).rounded(theme::RADIUS_SM).bg(p.content_bg).border_1().border_color(p.border);
            let cur = c.selected.get();
            for (oi, o) in c.options.iter().enumerate() {
                let on = oi == cur;
                let cell = c.selected.clone();
                seg = seg.child(
                    div()
                        .id(SharedString::from(format!("dlg-ch-{ci}-{oi}")))
                        .flex_1()
                        .h(px(28.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .text_sm()
                        .when(on, |d| d.bg(p.card_bg).shadow_sm().font_weight(FontWeight::MEDIUM))
                        .when(!on, |d| d.text_color(p.text_secondary).hover(|s| s.bg(p.hover)))
                        .child(o.clone())
                        .on_click(cx.listener({
                            let hook = c.on_change.clone();
                            move |_, _, window, cx| {
                                cell.set(oi);
                                if let Some(hook) = &hook {
                                    hook(oi, window, cx);
                                }
                                cx.notify();
                            }
                        })),
                );
            }
            choice_rows.push(
                v_flex()
                    .gap_1()
                    .child(div().text_xs().text_color(p.text_secondary).child(c.label.clone()))
                    .child(seg),
            );
        }
        let mut check_rows = Vec::new();
        for (ki, k) in self.checks.iter().enumerate() {
            let on = k.on.get();
            let cell = k.on.clone();
            check_rows.push(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .cursor_pointer()
                    .child(
                        div()
                            .id(("dlg-check", ki))
                            .w(px(14.))
                            .h(px(14.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(3.))
                            .border_1()
                            .when(on, |d| d.bg(p.accent).border_color(p.accent))
                            .when(!on, |d| d.border_color(p.text_secondary).hover(|s| s.border_color(p.text)))
                            .when(on, |d| d.child(Icon::new(L::Check).size(px(10.)).text_color(p.accent_text)))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cell.set(!cell.get());
                                cx.notify();
                            })),
                    )
                    .child(div().text_sm().child(k.label.clone())),
            );
        }
        div()
            .id("dialog-layer")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(hsla(0., 0., 0., 0.35))
            .track_focus(&self.focus)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| match ev.keystroke.key.as_str() {
                // a dialog with work running (a format) stays open until it reports back
                "escape" if !this.busy => {
                    close(window, cx);
                    cx.stop_propagation();
                }
                "enter" if this.input.is_none() && this.area.is_none() => {
                    this.press_primary(window, cx);
                    cx.stop_propagation();
                }
                _ => {}
            }))
            .child(
                v_flex()
                    .w(px(440.))
                    .rounded(theme::RADIUS)
                    .bg(p.card_bg)
                    .border_1()
                    .border_color(p.border)
                    .shadow_lg()
                    .overflow_hidden()
                    .text_color(p.text)
                    .child(
                        v_flex()
                            .p_6()
                            .gap_3()
                            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(self.title.clone()))
                            .children(self.message.clone().map(|m| div().text_sm().text_color(p.text_secondary).child(m)))
                            .children(self.input.as_ref().map(|i| {
                                div()
                                    .h(px(34.))
                                    .px_2()
                                    .flex()
                                    .items_center()
                                    .rounded(theme::RADIUS_SM)
                                    .bg(p.content_bg)
                                    .border_1()
                                    .border_color(if self.error.is_some() { p.danger } else { p.accent })
                                    .child(Input::new(i).appearance(false))
                            }))
                            .children(self.area.as_ref().map(|a| {
                                div()
                                    .h(px(180.))
                                    .p_2()
                                    .rounded(theme::RADIUS_SM)
                                    .bg(p.content_bg)
                                    .border_1()
                                    .border_color(if self.error.is_some() { p.danger } else { p.accent })
                                    .child(Textarea::new(a).appearance(false).h_full())
                            }))
                            .children(self.error.clone().map(|e| div().text_xs().text_color(p.danger).child(e)))
                            .children(choice_rows)
                            .children(check_rows)
                            .children(self.status.clone().map(|s| div().text_sm().text_color(p.text_secondary).child(s)))
                            .children(self.progress.map(|f| {
                                // the bar fills the dialog's inner width (440 minus the 24 padding)
                                div()
                                    .h(px(6.))
                                    .w_full()
                                    .rounded(px(3.))
                                    .bg(p.hover)
                                    .overflow_hidden()
                                    .child(div().h(px(6.)).w(px(392. * f)).bg(p.accent))
                            })),
                    )
                    .child(div().px_6().py_4().bg(p.hover).border_t_1().border_color(p.divider).child(buttons))
                    .with_animation("dialog-in", Animation::new(std::time::Duration::from_millis(160)).with_easing(ease_out_quint()), |el, t| {
                        el.opacity(t).mt(px(10. * (1. - t)))
                    }),
            )
    }
}
