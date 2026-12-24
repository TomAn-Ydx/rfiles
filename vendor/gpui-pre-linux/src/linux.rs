mod dispatcher;
mod display_connection;
mod headless;
mod keyboard;
mod platform;
#[cfg(any(feature = "wayland", feature = "x11"))]
mod power;
mod system_notifications;
#[cfg(any(feature = "wayland", feature = "x11"))]
mod text_system;
#[cfg(feature = "wayland")]
mod wayland;
#[cfg(feature = "x11")]
mod x11;

#[cfg(any(feature = "wayland", feature = "x11"))]
mod xdg_desktop_portal;

pub use dispatcher::*;
pub use platform::set_busy_cursor;
pub(crate) use display_connection::{Backend, DisplayConnection, select_backend};
pub(crate) use headless::*;
pub(crate) use keyboard::*;
pub(crate) use platform::*;
#[cfg(any(feature = "wayland", feature = "x11"))]
pub(crate) use text_system::*;
#[cfg(feature = "wayland")]
pub(crate) use wayland::*;
#[cfg(feature = "x11")]
pub(crate) use x11::*;

use std::fmt::Debug;
use std::rc::Rc;

use gpui::WindowingModes;


/// Replace the icon of `window` (title bar, taskbar, window switcher).
///
/// `images` are square, premultiplied RGBA8 bitmaps as `(edge_px, scale, pixels)`. `name` is an
/// icon-theme name the compositor may resolve in the user's own theme instead of using the
/// pixels (only Wayland's `xdg_toplevel_icon_v1` can carry it; X11 has no such notion).
/// Returns whether the platform accepted the update (false when the compositor/window manager
/// has no runtime icon support for this window).
pub fn set_window_icon(
    window: &impl raw_window_handle::HasWindowHandle,
    name: Option<&str>,
    images: &[(u32, i32, Vec<u8>)],
) -> bool {
    use raw_window_handle::RawWindowHandle;
    let Ok(handle) = window.window_handle() else {
        crate::dbg_log("icon: dispatch: window_handle FAILED"); // TEMP (icon-debug)
        return false;
    };
    match handle.as_raw() {
        #[cfg(feature = "wayland")]
        RawWindowHandle::Wayland(handle) => {
            // TEMP (icon-debug)
            let ptr = handle.surface.as_ptr();
            let ok = set_window_icon_wayland(ptr, name, images);
            crate::dbg_log(&format!("icon: dispatch wayland surface={ptr:p} -> {ok}"));
            ok
        }
        #[cfg(feature = "x11")]
        RawWindowHandle::Xcb(handle) => set_window_icon_x11(handle.window.get(), images),
        #[cfg(feature = "x11")]
        RawWindowHandle::Xlib(handle) => set_window_icon_x11(handle.window as u32, images),
        other => {
            // TEMP (icon-debug)
            crate::dbg_log(&format!("icon: dispatch: NOT wayland/x11 ({other:?})"));
            false
        }
    }
}

/// How far one wheel notch (or one trackpad swipe) scrolls, as a multiplier of the platform's
/// own speed. `1.0` is untouched.
///
/// The application sets this from its settings; every scroll event the backends below report
/// goes through it, so lists, previews and menus all move together.
static SCROLL_SPEED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1.0f32.to_bits());

/// Sets the scroll speed multiplier used by [`scroll_speed`]. Values outside 0.1…10.0 are
/// clamped; a non-finite value is ignored.
pub fn set_scroll_speed(multiplier: f32) {
    if !multiplier.is_finite() {
        return;
    }
    let m = multiplier.clamp(0.1, 10.0);
    SCROLL_SPEED.store(m.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

/// The scroll speed multiplier (see [`set_scroll_speed`]).
pub fn scroll_speed() -> f32 {
    f32::from_bits(SCROLL_SPEED.load(std::sync::atomic::Ordering::Relaxed))
}

/// `delta` scaled by [`scroll_speed`]. Applied where the backends build a scroll event, the
/// one place every wheel and touchpad scroll passes through. Works for the line counts and the
/// pixel amounts alike.
pub(crate) fn scaled_delta<T: ScrollScale>(delta: gpui::Point<T>) -> gpui::Point<T> {
    let m = scroll_speed();
    if m == 1.0 {
        return delta;
    }
    gpui::point(delta.x.by(m), delta.y.by(m))
}

/// A scroll amount that can be scaled: a line count (`f32`) or a distance (`Pixels`).
pub(crate) trait ScrollScale: Copy + Debug + Default + PartialEq {
    fn by(self, multiplier: f32) -> Self;
}

impl ScrollScale for f32 {
    fn by(self, multiplier: f32) -> Self {
        self * multiplier
    }
}

impl ScrollScale for gpui::Pixels {
    fn by(self, multiplier: f32) -> Self {
        self * multiplier
    }
}

/// Returns the default platform implementation for the current OS.
///
/// A windowed platform connects to the display server the process environment names, or starts
/// headless when it names none, and can switch between those modes later. A headless platform
/// stays headless.
pub fn current_platform(headless: bool) -> Rc<dyn gpui::Platform> {
    if headless || std::env::var_os("ZED_HEADLESS").is_some() {
        linux_platform(WindowingModes::HEADLESS)
    } else {
        linux_platform(WindowingModes::all())
    }
}

/// Returns a platform that may switch among `allowed_modes`.
///
/// It starts windowed in the process's own environment, or headless if that names no allowed
/// display server. Set another initial mode with [`gpui::Application::with_windowing`].
pub fn linux_platform(allowed_modes: WindowingModes) -> Rc<dyn gpui::Platform> {
    Rc::new(LinuxPlatform::new(allowed_modes))
}
