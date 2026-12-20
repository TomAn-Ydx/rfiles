//! The drag-and-drop keys, relayed between rfiles instances.
//!
//! While a native drag runs, the compositor sends the keys to the window under the pointer —
//! once the pointer is over another window (or another instance's window) the instance that
//! owns the drag stops seeing them. The window that does see them says so on the session bus
//! (a signal, so nothing to register and any number of instances can listen), and the owner
//! keeps its ghost picture's link badge in step with the keys on screen (see
//! `rf_app::file_drag`).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

const PATH: &str = "/org/rfiles/Drag";
const IFACE: &str = "org.rfiles.Drag";
const KEYS: &str = "Keys";

fn connection() -> Option<&'static zbus::blocking::Connection> {
    static CONN: OnceLock<Option<zbus::blocking::Connection>> = OnceLock::new();
    CONN.get_or_init(|| match zbus::blocking::Connection::session() {
        Ok(c) => Some(c),
        Err(e) => {
            log::warn!("session bus for the drag keys: {e}");
            None
        }
    })
    .as_ref()
}

/// Tells the other instances which keys are held (bit 0 Shift, bit 1 Ctrl, bit 2 Alt, as
/// `rf_app::sys` numbers them). Only a change goes out: the keys are reported on every mouse
/// move, and a drag over us reports a great many of those.
pub fn send(keys: u8) {
    static LAST: AtomicU8 = AtomicU8::new(u8::MAX);
    if LAST.swap(keys, Ordering::Relaxed) == keys {
        return;
    }
    let Some(conn) = connection() else { return };
    // the pid lets a listener skip its own echo (one process, any number of windows)
    let body = (std::process::id(), keys);
    if let Err(e) = conn.emit_signal(None::<&str>, PATH, IFACE, KEYS, &body) {
        log::warn!("drag keys: {e}");
    }
}

/// Calls `on_keys` with the keys every other instance reports, on a thread of its own (the
/// caller hands them to the UI thread). `false` when the session bus or a thread is missing:
/// the drag icon then stays on the keys our own window last saw.
pub fn listen<F: Fn(u8) + Send + 'static>(on_keys: F) -> bool {
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(IFACE)
        .and_then(|r| r.member(KEYS))
        .map(|r| r.build());
    let Ok(rule) = rule else { return false };
    std::thread::Builder::new()
        .name("rfiles-drag-keys".into())
        .spawn(move || {
            let Some(conn) = connection() else { return };
            let Ok(messages) = zbus::blocking::MessageIterator::for_match_rule(rule, conn, Some(16))
            else {
                log::warn!("could not watch the session bus for the drag keys");
                return;
            };
            for msg in messages {
                let Ok(msg) = msg else { continue };
                let Ok((pid, keys)) = msg.body().deserialize::<(u32, u8)>() else { continue };
                if pid != std::process::id() {
                    on_keys(keys & 7);
                }
            }
        })
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::{IFACE, KEYS, PATH, connection, listen};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// Another instance's keys reach `listen`, and our own pid is skipped. Runs on the
    /// session bus; where there is none (a bare test environment) there is nothing to check.
    #[test]
    fn keys_from_another_instance_arrive() {
        let Some(conn) = connection() else { return };
        let (tx, rx) = mpsc::channel();
        assert!(listen(move |keys| {
            let _ = tx.send(keys);
        }));
        // the listener adds its match rule on its own thread: keep saying it until heard
        let body = (std::process::id() + 1, 4u8);
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            conn.emit_signal(None::<&str>, PATH, IFACE, KEYS, &body).unwrap();
            if rx.recv_timeout(Duration::from_millis(100)).is_ok() {
                break;
            }
            assert!(Instant::now() < deadline, "relayed keys never arrived");
        }
    }
}
