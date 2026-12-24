//! Toplevel window icons through `xdg_toplevel_icon_manager_v1` (Wayland staging).
//!
//! The app sets the icon of its window as it navigates (the icon of the current folder).
//! The protocol object lives on the compositor connection owned by the window, so the
//! window registers itself here under the raw surface pointer that GPUI exposes as its
//! window handle.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write;
use std::os::fd::AsFd;
use std::sync::atomic::{AtomicU64, Ordering};

use wayland_backend::client::Backend;
use wayland_client::Proxy;
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_shm::Format;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_protocols::xdg::shell::client::xdg_toplevel::XdgToplevel;
use wayland_protocols::xdg::toplevel_icon::v1::client::xdg_toplevel_icon_v1::XdgToplevelIconV1;

use crate::linux::Globals;
use crate::linux::wayland::window::WaylandWindowStatePtr;

thread_local! {
    static WINDOWS: RefCell<HashMap<usize, WaylandWindowStatePtr>> = RefCell::new(HashMap::new());
}

fn surface_key(surface: &WlSurface) -> usize {
    surface.id().as_ptr() as usize
}

pub(crate) fn register(window: WaylandWindowStatePtr) {
    let key = surface_key(&window.surface());
    WINDOWS.with(|w| w.borrow_mut().insert(key, window));
}

pub(crate) fn unregister_surface(surface: &WlSurface) {
    WINDOWS.with(|w| w.borrow_mut().remove(&surface_key(surface)));
}

/// Set the toplevel icon of the window owning `surface_ptr`.
/// `name` is an icon-theme name the compositor may resolve itself (sent before the buffers,
/// which the protocol forbids changing once the icon is assigned); `images` are square,
/// premultiplied RGBA8 bitmaps: `(size, scale, pixels)`.
pub(crate) fn set_icon(
    surface_ptr: *mut std::ffi::c_void,
    name: Option<&str>,
    images: &[(u32, i32, Vec<u8>)],
) -> bool {
    let key = surface_ptr as usize;
    let window = WINDOWS.with(|w| w.borrow().get(&key).cloned());
    let Some(window) = window else {
        // TEMP (icon-debug)
        crate::dbg_log(&format!(
            "icon::set_icon: NO window for surface {key:#x} ({} registered)",
            WINDOWS.with(|w| w.borrow().len())
        ));
        return false;
    };
    window.set_window_icon(name, images)
}

/// An icon object assigned to a toplevel, with the shm buffers backing it.
pub(crate) struct IconState {
    icon: XdgToplevelIconV1,
    buffers: Vec<WlBuffer>,
    backend: Backend,
}

impl Drop for IconState {
    fn drop(&mut self) {
        // The icon can be destroyed while assigned; its buffers must outlive the icon.
        self.icon.destroy();
        for buffer in self.buffers.drain(..) {
            buffer.destroy();
        }
        let _ = self.backend.flush();
    }
}

static FILE_SERIAL: AtomicU64 = AtomicU64::new(0);

/// An unlinked, mmap-able file holding the icon pixels for `wl_shm`.
pub(crate) fn shm_file(pixels: &[u8]) -> Option<std::fs::File> {
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::FromRawFd;
        let name = b"rfiles-icon\0";
        let fd = unsafe {
            libc::memfd_create(name.as_ptr() as *const libc::c_char, libc::MFD_CLOEXEC)
        };
        if fd >= 0 {
            let mut file = unsafe { std::fs::File::from_raw_fd(fd) };
            file.set_len(pixels.len() as u64).ok()?;
            file.write_all(pixels).ok()?;
            return Some(file);
        }
    }
    // Fallback (also for non-Linux BSDs): a temporary file, unlinked immediately.
    let serial = FILE_SERIAL.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "rfiles-icon-{}-{serial}.argb",
        std::process::id()
    ));
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .ok()?;
    let _ = std::fs::remove_file(&path);
    file.write_all(pixels).ok()?;
    Some(file)
}

/// Create an icon on the compositor connection and assign it to `toplevel`.
pub(crate) fn make_icon(
    globals: &Globals,
    toplevel: &XdgToplevel,
    name: Option<&str>,
    images: &[(u32, i32, Vec<u8>)],
) -> Option<IconState> {
    let Some(manager) = globals.toplevel_icon_manager.as_ref() else {
        // TEMP (icon-debug)
        crate::dbg_log("icon: make_icon: NO manager global");
        return None;
    };
    let icon = manager.create_icon(&globals.qh, ());
    // The name goes on before the icon is assigned: after `set_icon` the object is immutable
    // and a second `set_name` would be a protocol error. A compositor that cannot resolve it
    // falls back to the buffers below.
    if let Some(name) = name {
        icon.set_name(name.to_string());
    }
    let mut buffers = Vec::new();
    for (size, scale, rgba) in images {
        let size = *size as usize;
        if size == 0 || rgba.len() != size * size * 4 {
            continue;
        }
        // wl_shm ARGB8888 is premultiplied, little-endian [B, G, R, A].
        let mut pixels = Vec::with_capacity(rgba.len());
        for px in rgba.chunks_exact(4) {
            pixels.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
        let Some(file) = shm_file(&pixels) else { continue };
        let stride = (size * 4) as i32;
        let pool = globals
            .shm
            .create_pool(file.as_fd(), pixels.len() as i32, &globals.qh, ());
        let buffer = pool.create_buffer(
            0,
            size as i32,
            size as i32,
            stride,
            Format::Argb8888,
            &globals.qh,
            (),
        );
        pool.destroy();
        if buffer.id().is_null() {
            continue;
        }
        icon.add_buffer(&buffer, *scale);
        buffers.push(buffer);
    }
    if buffers.is_empty() {
        // TEMP (icon-debug)
        crate::dbg_log("icon: make_icon: NO buffers (shm/memfd/create_buffer failed)");
        icon.destroy();
        return None;
    }
    manager.set_icon(toplevel, Some(&icon));
    let Some(backend) = toplevel.backend().upgrade() else {
        // TEMP (icon-debug)
        crate::dbg_log("icon: make_icon: backend gone");
        return None;
    };
    let _ = backend.flush();
    // TEMP (icon-debug)
    crate::dbg_log(&format!("icon: make_icon: OK buffers={}", buffers.len()));
    Some(IconState {
        icon,
        buffers,
        backend,
    })
}
