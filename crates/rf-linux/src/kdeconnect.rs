//! KDE Connect devices through the daemon's session D-Bus objects
//! (`org.kde.kdeconnect`, `/modules/kdeconnect/...`).
//!
//! Everything here blocks on D-Bus and on the phone (mounting can wait for the SFTP
//! handshake): call off the UI thread.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{Context as _, anyhow, bail};
use zbus::blocking::Connection;
use zbus::zvariant::{DynamicType, OwnedValue, Value};

const DEST: &str = "org.kde.kdeconnect";
const DAEMON_PATH: &str = "/modules/kdeconnect";
const DAEMON_IFACE: &str = "org.kde.kdeconnect.daemon";
const DEVICE_IFACE: &str = "org.kde.kdeconnect.device";
const SFTP_IFACE: &str = "org.kde.kdeconnect.device.sftp";
const FINDMYPHONE_IFACE: &str = "org.kde.kdeconnect.device.findmyphone";
const SHARE_IFACE: &str = "org.kde.kdeconnect.device.share";
const PROPERTIES_IFACE: &str = "org.freedesktop.DBus.Properties";

/// Device listing has to answer quickly (the sidebar polls it while enabled).
const FAST_TIMEOUT: Duration = Duration::from_secs(5);
/// Mounting and actions talk to the phone and may take a while.
const SLOW_TIMEOUT: Duration = Duration::from_secs(30);

/// The KDE Connect daemon isn't running (or isn't installed on this system).
#[derive(Debug, Clone, Copy)]
pub struct Unavailable;

impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KDE Connect is not running.")
    }
}
impl std::error::Error for Unavailable {}

/// Whether `e` says that KDE Connect isn't running.
pub fn is_unavailable(e: &anyhow::Error) -> bool {
    e.downcast_ref::<Unavailable>().is_some()
}

/// What kind of device KDE Connect says it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Phone,
    Tablet,
    Laptop,
    Desktop,
    Tv,
    Unknown,
}

impl DeviceKind {
    fn from_type(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "phone" => Self::Phone,
            "tablet" => Self::Tablet,
            "laptop" => Self::Laptop,
            "desktop" => Self::Desktop,
            "tv" => Self::Tv,
            _ => Self::Unknown,
        }
    }
}

/// A paired KDE Connect device and what its enabled plugins allow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub paired: bool,
    pub reachable: bool,
    /// The SFTP plugin is enabled.
    pub sftp: bool,
    pub mounted: bool,
    pub mount_point: Option<PathBuf>,
    pub can_ring: bool,
    pub can_share: bool,
}

/// A KDE Connect device id: exactly 32 hexadecimal characters (it goes into an object path).
pub fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn check_id(id: &str) -> anyhow::Result<()> {
    if valid_id(id) {
        Ok(())
    } else {
        bail!("{id:?} is not a KDE Connect device id.");
    }
}

fn device_path(id: &str) -> String {
    format!("/modules/kdeconnect/devices/{id}")
}

fn sftp_path(id: &str) -> String {
    format!("{}/sftp", device_path(id))
}

fn conn(cache: &'static Mutex<Option<Connection>>, timeout: Duration) -> anyhow::Result<Connection> {
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(c) = &*c {
        return Ok(c.clone());
    }
    let new = zbus::blocking::connection::Builder::session()?
        .method_timeout(timeout)
        .build()
        .context("session bus")?;
    *c = Some(new.clone());
    Ok(new)
}

fn fast_conn() -> anyhow::Result<Connection> {
    static C: Mutex<Option<Connection>> = Mutex::new(None);
    conn(&C, FAST_TIMEOUT)
}

fn slow_conn() -> anyhow::Result<Connection> {
    static C: Mutex<Option<Connection>> = Mutex::new(None);
    conn(&C, SLOW_TIMEOUT)
}

/// KDE Connect isn't running (service unknown / no owner) or another D-Bus error as a
/// sentence for the user.
fn explain(e: zbus::Error) -> anyhow::Error {
    if let zbus::Error::MethodError(name, msg, _) = &e {
        return match name.as_str() {
            "org.freedesktop.DBus.Error.ServiceUnknown" | "org.freedesktop.DBus.Error.NameHasNoOwner" => anyhow::Error::new(Unavailable),
            _ => match msg {
                Some(m) if !m.trim().is_empty() => anyhow!("{}", m.trim()),
                _ => anyhow!("{name}"),
            },
        };
    }
    anyhow!(e)
}

fn call<B: serde::ser::Serialize + DynamicType>(
    c: &Connection,
    path: &str,
    iface: &str,
    method: &str,
    body: &B,
) -> anyhow::Result<zbus::Message> {
    c.call_method(Some(DEST), path, Some(iface), method, body).map_err(explain)
}

fn body<T: for<'de> serde::Deserialize<'de> + zbus::zvariant::Type>(m: zbus::Message, what: &str) -> anyhow::Result<T> {
    m.body().deserialize().map_err(explain).with_context(|| what.to_string())
}

fn prop<'a>(p: &'a HashMap<String, OwnedValue>, k: &str) -> Option<&'a Value<'a>> {
    p.get(k).map(|v| &**v)
}

fn prop_string(p: &HashMap<String, OwnedValue>, k: &str) -> Option<String> {
    match prop(p, k) {
        Some(Value::Str(v)) => Some(v.to_string()),
        _ => None,
    }
}

fn prop_bool(p: &HashMap<String, OwnedValue>, k: &str) -> bool {
    matches!(prop(p, k), Some(Value::Bool(true)))
}

fn sftp_bool(c: &Connection, id: &str, method: &str) -> anyhow::Result<bool> {
    let m = call(c, &sftp_path(id), SFTP_IFACE, method, &())?;
    body(m, "KDE Connect SFTP")
}

fn sftp_string(c: &Connection, id: &str, method: &str) -> anyhow::Result<String> {
    let m = call(c, &sftp_path(id), SFTP_IFACE, method, &())?;
    body(m, "KDE Connect SFTP")
}

fn plugin_enabled(c: &Connection, id: &str, plugin: &str) -> anyhow::Result<bool> {
    let m = call(c, &device_path(id), DEVICE_IFACE, "isPluginEnabled", &(plugin,))?;
    body(m, "KDE Connect device")
}

fn load_device(c: &Connection, id: &str) -> anyhow::Result<Option<Device>> {
    let path = device_path(id);
    let m = call(c, &path, PROPERTIES_IFACE, "GetAll", &(DEVICE_IFACE,))?;
    let props: HashMap<String, OwnedValue> = body(m, "KDE Connect device")?;
    if !prop_bool(&props, "isPaired") {
        return Ok(None);
    }
    let name = prop_string(&props, "name").filter(|n| !n.is_empty()).unwrap_or_else(|| id.to_string());
    let kind = DeviceKind::from_type(&prop_string(&props, "type").unwrap_or_default());
    let reachable = prop_bool(&props, "isReachable");
    let sftp = plugin_enabled(c, id, "kdeconnect_sftp")?;
    let can_ring = plugin_enabled(c, id, "kdeconnect_findmyphone")?;
    let can_share = plugin_enabled(c, id, "kdeconnect_share")?;
    let mut mounted = false;
    let mut mount_point = None;
    if sftp {
        mounted = sftp_bool(c, id, "isMounted")?;
        if mounted {
            let p = sftp_string(c, id, "mountPoint")?;
            if !p.is_empty() {
                mount_point = Some(PathBuf::from(p));
            }
        }
    }
    Ok(Some(Device {
        id: id.to_string(),
        name,
        kind,
        paired: true,
        reachable,
        sftp,
        mounted,
        mount_point,
        can_ring,
        can_share,
    }))
}

/// Paired KDE Connect devices, reachable ones first and then by name.
/// Fails with [`Unavailable`] when the daemon isn't running.
pub fn list_devices() -> anyhow::Result<Vec<Device>> {
    let c = fast_conn()?;
    let m = call(&c, DAEMON_PATH, DAEMON_IFACE, "devices", &())?;
    let ids: Vec<String> = body(m, "KDE Connect device list")?;
    let mut out = Vec::new();
    for id in ids {
        if !valid_id(&id) {
            continue;
        }
        match load_device(&c, &id) {
            Ok(Some(d)) => out.push(d),
            Ok(None) => {}
            // a device that vanished between the list and its properties is simply gone
            Err(e) if is_unavailable(&e) => return Err(e),
            Err(e) => log::debug!("KDE Connect device {id}: {e:#}"),
        }
    }
    out.sort_by(|a, b| {
        b.reachable
            .cmp(&a.reachable)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(out)
}

/// Mounts the device's SFTP folder and returns its local path.
pub fn mount(id: &str) -> anyhow::Result<PathBuf> {
    check_id(id)?;
    let c = slow_conn()?;
    if sftp_bool(&c, id, "isMounted")? {
        let p = sftp_string(&c, id, "mountPoint")?;
        if !p.is_empty() {
            return Ok(PathBuf::from(p));
        }
    }
    let ok = sftp_bool(&c, id, "mountAndWait")?;
    if !ok {
        let msg = sftp_string(&c, id, "getMountError").unwrap_or_default();
        if !msg.trim().is_empty() {
            bail!("{}", msg.trim());
        }
        bail!("KDE Connect couldn't mount the device.");
    }
    let p = sftp_string(&c, id, "mountPoint")?;
    if p.is_empty() {
        let msg = sftp_string(&c, id, "getMountError").unwrap_or_default();
        if !msg.trim().is_empty() {
            bail!("{}", msg.trim());
        }
        bail!("KDE Connect mounted the device but gave no folder.");
    }
    // lets the phone show its file browser: not needed for the folder to work
    let _ = call(&c, &sftp_path(id), SFTP_IFACE, "startBrowsing", &());
    Ok(PathBuf::from(p))
}

/// Unmounts the device's SFTP folder.
pub fn unmount(id: &str) -> anyhow::Result<()> {
    check_id(id)?;
    let c = slow_conn()?;
    call(&c, &sftp_path(id), SFTP_IFACE, "unmount", &())?;
    Ok(())
}

/// Rings the device (the Find My Phone plugin).
pub fn ring(id: &str) -> anyhow::Result<()> {
    check_id(id)?;
    let c = slow_conn()?;
    call(&c, &format!("{}/findmyphone", device_path(id)), FINDMYPHONE_IFACE, "ring", &())?;
    Ok(())
}

/// A path as a `file://` URI (each byte outside the unreserved set escaped).
fn file_uri(p: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    format!("file://{}", rf_core::uri::encode(p.as_os_str().as_bytes(), b"/-._~"))
}

/// Shares local files with the device (the Share plugin).
pub fn share(id: &str, paths: &[PathBuf]) -> anyhow::Result<()> {
    check_id(id)?;
    if paths.is_empty() {
        return Ok(());
    }
    let urls: Vec<String> = paths.iter().map(|p| file_uri(p)).collect();
    let c = slow_conn()?;
    call(&c, &format!("{}/share", device_path(id)), SHARE_IFACE, "shareUrls", &(urls,))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_thirty_two_hex_characters() {
        assert!(valid_id("b0d81c3c6b914a0593a81c6e59161a8e"));
        assert!(valid_id("0123456789abcdefABCDEF0123456789"));
        assert!(!valid_id(""));
        assert!(!valid_id("b0d81c3c6b914a0593a81c6e59161a8"));
        assert!(!valid_id("b0d81c3c6b914a0593a81c6e59161a8e0"));
        assert!(!valid_id("b0d81c3c6b914a0593a81c6e59161a8g"));
        assert!(!valid_id("b0d81c3c6b914a0593a81c6e59161a8/"));
    }

    #[test]
    fn kinds_and_uris() {
        assert_eq!(DeviceKind::from_type("phone"), DeviceKind::Phone);
        assert_eq!(DeviceKind::from_type("Tablet"), DeviceKind::Tablet);
        assert_eq!(DeviceKind::from_type("laptop"), DeviceKind::Laptop);
        assert_eq!(DeviceKind::from_type("desktop"), DeviceKind::Desktop);
        assert_eq!(DeviceKind::from_type("tv"), DeviceKind::Tv);
        assert_eq!(DeviceKind::from_type("printer"), DeviceKind::Unknown);
        assert_eq!(file_uri(Path::new("/home/me/My Photo#1.png")), "file:///home/me/My%20Photo%231.png");
        assert!(is_unavailable(&anyhow::Error::new(Unavailable)));
        assert!(!is_unavailable(&anyhow!("something else")));
    }

    #[test]
    fn unavailable_is_detected_through_context() {
        let e = Err::<(), _>(anyhow::Error::new(Unavailable)).context("listing").unwrap_err();
        assert!(is_unavailable(&e));
    }
}
