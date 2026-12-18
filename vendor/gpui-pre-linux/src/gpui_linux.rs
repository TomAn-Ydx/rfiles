#![cfg(any(target_os = "linux", target_os = "freebsd"))]
mod linux;

pub use linux::{
    current_platform, linux_platform, scroll_speed, set_busy_cursor, set_scroll_speed,
    set_window_icon,
};
