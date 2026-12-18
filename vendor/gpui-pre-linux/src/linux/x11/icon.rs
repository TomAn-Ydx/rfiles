//! Runtime `_NET_WM_ICON` updates on X11.
//!
//! Windows register here under their X window id, which is what GPUI's
//! `HasWindowHandle` exposes for an X11/XWayland window.

use std::cell::RefCell;
use std::collections::HashMap;

use super::window::X11WindowStatePtr;

thread_local! {
    static WINDOWS: RefCell<HashMap<u32, X11WindowStatePtr>> = RefCell::new(HashMap::new());
}

pub(crate) fn register(window: X11WindowStatePtr) {
    WINDOWS.with(|w| w.borrow_mut().insert(window.x_window, window));
}

pub(crate) fn unregister(window_id: u32) {
    WINDOWS.with(|w| w.borrow_mut().remove(&window_id));
}

/// Set the `_NET_WM_ICON` property of `window_id`.
/// `images` are square, premultiplied RGBA8 bitmaps: `(size, scale, pixels)`.
pub(crate) fn set_icon(window_id: u32, images: &[(u32, i32, Vec<u8>)]) -> bool {
    let window = WINDOWS.with(|w| w.borrow().get(&window_id).cloned());
    let Some(window) = window else {
        return false;
    };
    window.set_icon_property(images)
}
