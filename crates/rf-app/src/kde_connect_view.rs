//! KDE Connect devices in the sidebar under Network (`Settings::kde_connect`): paired phones,
//! tablets and computers from the session daemon, with offline or SFTP-less ones dimmed and a
//! note saying why. Opening one mounts its SFTP folder through [`rf_linux::remote`] and browses
//! it as an ordinary folder; its context menu unmounts, rings (with the Find My Phone plugin)
//! and refreshes, and files dropped on it are shared with the device.
//!
//! This is a child module of `workspace` (see the `#[path]` line there), like
//! `sidebar_groups_view.rs`, so the window file stays small.

use super::*;
use crate::places::KdeStatus;
use rf_linux::kdeconnect::{Device, DeviceKind};

/// The device id of a `kdeconnect://<32-hex>[/path]` location (or other virtual URL path).
pub(super) fn kde_device_id(path: &Path) -> Option<&str> {
    let rest = path.to_str()?.strip_prefix("kdeconnect://")?;
    let id = rest.split_once('/').map_or(rest, |(id, _)| id);
    rf_linux::kdeconnect::valid_id(id).then_some(id)
}

/// The device id when `path` is the bare device root (`kdeconnect://<id>`), not a folder inside it.
pub(super) fn kde_device_root_id(path: &Path) -> Option<&str> {
    let id = path.to_str()?.strip_prefix("kdeconnect://")?;
    rf_linux::kdeconnect::valid_id(id).then_some(id)
}

/// The device's icon: by what KDE Connect says it is.
fn kde_device_icon(kind: DeviceKind) -> L {
    match kind {
        DeviceKind::Phone => L::Smartphone,
        DeviceKind::Tablet => L::Tablet,
        DeviceKind::Laptop => L::Laptop,
        DeviceKind::Desktop => L::Monitor,
        DeviceKind::Tv => L::Tv,
        DeviceKind::Unknown => L::MonitorSmartphone,
    }
}

/// Desktop icon-theme names for a device kind (Settings → Appearance → Desktop icons).
fn kde_device_theme(kind: DeviceKind) -> &'static [&'static str] {
    match kind {
        DeviceKind::Phone => &["phone", "computer"],
        DeviceKind::Tablet => &["tablet", "computer"],
        DeviceKind::Laptop => &["computer-laptop", "computer"],
        DeviceKind::Desktop => &["computer", "video-display"],
        DeviceKind::Tv => &["video-display", "computer"],
        DeviceKind::Unknown => &["computer"],
    }
}

/// The SFTP mount's local root, with the daemon's default when the mount point wasn't given.
fn kde_mount_root(device: &Device) -> PathBuf {
    device.mount_point.clone().unwrap_or_else(|| PathBuf::from(format!("/run/user/{}/{}", unsafe { libc::getuid() }, device.id)))
}

/// Whether the open folder is this device's mount (maybe a subfolder): the local mount root,
/// not only the virtual `kdeconnect://` URL the row opens.
fn kde_device_active(device: &Device, cur: &Location) -> bool {
    let Location::Path(p) = cur else { return false };
    let url = format!("kdeconnect://{}", device.id);
    if let Some(s) = p.to_str()
        && (s == url || s.strip_prefix(&url).is_some_and(|rest| rest.starts_with('/')))
    {
        return true;
    }
    if let Some(root) = &device.mount_point
        && p.starts_with(root)
    {
        return true;
    }
    rf_linux::remote::mount_url(p).is_some_and(|(u, _)| u == url)
}

/// A dim one-line status note under the section heading (loading, no devices, daemon off…).
fn kde_status_row(id: &'static str, text: &'static str, detail: Option<String>, p: &Palette) -> AnyElement {
    let row = div()
        .id(id)
        .px_2()
        .py_1()
        .rounded(theme::RADIUS_SM)
        .text_xs()
        .text_color(p.text_tertiary)
        .child(text);
    match detail {
        Some(detail) => row
            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(detail.clone()).build(w, cx))
            .into_any_element(),
        None => row.into_any_element(),
    }
}

impl Workspace {
    /// Adds the KDE Connect section to the sidebar, after Network and independent of whether
    /// Network itself is shown. Turning `Settings::kde_connect` off removes the section and
    /// stops the device polling in [`Places`].
    pub(super) fn append_kde_connect(
        &mut self,
        mut col: Stateful<Div>,
        cur: &Location,
        rail: bool,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (on, folded_key) = {
            let s = cx.global::<crate::settings::Settings>();
            (s.kde_connect, s.sidebar_folded.iter().any(|k| k == "kdeconnect"))
        };
        if !on {
            return col;
        }
        let (status, devices) = {
            let pl = self.places.read(cx);
            (pl.kde_status.clone(), pl.kde_devices.clone())
        };
        let ready_devices = status == KdeStatus::Ready && !devices.is_empty();
        // on the rail the section is icon-only: no headings/notes, and nothing at all without devices
        if rail && !ready_devices {
            return col;
        }
        let folded = !rail && folded_key;
        let header = |t: &'static str| {
            if rail {
                return div().mx_2().my_2().h(px(1.)).bg(p.divider);
            }
            div()
                .px_2()
                .pt_3()
                .pb_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text_tertiary)
                .child(t)
        };
        col = col.child(self.sidebar_fold(header(t!("KDE Connect")), t!("KDE Connect"), "kdeconnect", folded, rail, p, cx));
        if folded {
            return col;
        }
        match status {
            KdeStatus::Off | KdeStatus::Loading => {
                col = col.child(kde_status_row("sb-kde-loading", t!("Looking for devices…"), None, p));
            }
            KdeStatus::Unavailable => {
                col = col.child(kde_status_row("sb-kde-unavailable", t!("KDE Connect isn't running"), None, p));
            }
            KdeStatus::Error(detail) => {
                col = col.child(kde_status_row("sb-kde-error", t!("Couldn't load KDE Connect devices"), Some(detail), p));
            }
            KdeStatus::Ready if devices.is_empty() => {
                col = col.child(kde_status_row("sb-kde-empty", t!("No paired devices"), None, p));
            }
            KdeStatus::Ready => {
                for (i, d) in devices.iter().enumerate() {
                    let browsable = d.reachable && d.sftp;
                    let active = kde_device_active(d, cur);
                    let note = if !d.reachable {
                        Some(div().text_xs().text_color(p.text_tertiary).child(t!("Offline")).into_any_element())
                    } else if !d.sftp {
                        Some(div().text_xs().text_color(p.text_tertiary).child(t!("File transfer off")).into_any_element())
                    } else {
                        None
                    };
                    let icon_color = if browsable { p.text_secondary } else { p.text_tertiary };
                    let loc = Location::Path(PathBuf::from(format!("kdeconnect://{}", d.id)));
                    col = col.child(self.sidebar_item(
                        ("sb-kde", i).into(),
                        kde_device_icon(d.kind),
                        Some(SideThemed::Named(kde_device_theme(d.kind))),
                        icon_color,
                        d.name.clone(),
                        loc,
                        active,
                        note,
                        p,
                        cx,
                    ));
                }
            }
        }
        col
    }

    /// Opens a sidebar KDE Connect location (`kdeconnect://<id>[/path]`) in the active tab or
    /// a new tab, if the paired device is reachable and has its SFTP plugin enabled.
    pub(super) fn kde_open_location(&mut self, target: Location, new_tab: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = target.path().and_then(kde_device_id).map(str::to_owned) else { return };
        let browsable = self.places.read(cx).kde_devices.iter().any(|d| d.id == id && d.reachable && d.sftp);
        if !browsable {
            return;
        }
        if new_tab {
            self.open_tab_beside(target, None, false, true, window, cx);
        } else {
            self.navigate(target, window, cx);
        }
    }

    /// Right-click on a device's sidebar row: Open, Unmount, Ring (when the plugin is there) and
    /// Refresh.
    pub(super) fn kde_device_menu(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        use crate::fluent_menu::{Item, Menu, MenuIcon};
        let Some(dev) = self.places.read(cx).kde_devices.iter().find(|d| d.id == id).cloned() else { return };
        let me = cx.entity().downgrade();
        let browsable = dev.reachable && dev.sftp;
        let mut items = Vec::new();
        {
            let (me_open, open_id) = (me.clone(), id.to_string());
            items.push(
                Item::action(t!("Open"), MenuIcon::Lucide(L::SquareArrowOutUpRight), move |window, cx| {
                    let _ = me_open.update(cx, |ws, cx| {
                        ws.kde_open_location(Location::Path(PathBuf::from(format!("kdeconnect://{open_id}"))), false, window, cx);
                    });
                })
                .enabled(browsable),
            );
            let (me_unmount, unmount_id) = (me.clone(), id.to_string());
            items.push(
                Item::action(t!("Unmount"), MenuIcon::Lucide(L::Unplug), move |window, cx| {
                    let _ = me_unmount.update(cx, |ws, cx| ws.kde_unmount_device(&unmount_id, window, cx));
                })
                .enabled(dev.mounted && dev.sftp),
            );
        }
        if dev.can_ring {
            let (me, id) = (me.clone(), id.to_string());
            items.push(
                Item::action(t!("Ring"), MenuIcon::Lucide(L::BellRing), move |window, cx| {
                    let _ = me.update(cx, |ws, cx| ws.kde_ring_device(&id, window, cx));
                })
                .enabled(dev.reachable),
            );
        }
        items.push(Item::Separator);
        items.push(Item::action(t!("Refresh"), MenuIcon::Lucide(L::RefreshCw), move |_, cx| {
            let _ = me.update(cx, |ws, cx| ws.places.update(cx, |p, cx| p.refresh_kde(cx)));
        }));
        crate::fluent_menu::show(Menu { quick: Vec::new(), items }, window.mouse_position(), window, cx);
    }

    /// Unmounts the device's SFTP folder: panes standing inside it go Home first, then the
    /// daemon unmounts it.
    pub(super) fn kde_unmount_device(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dev) = self.places.read(cx).kde_devices.iter().find(|d| d.id == id).cloned() else { return };
        if !dev.mounted || !dev.sftp {
            return;
        }
        let root = kde_mount_root(&dev);
        super::release_mount(&root, cx);
        let win = window.window_handle();
        let id = dev.id;
        let work = cx.background_spawn(async move { rf_linux::kdeconnect::unmount(&id) });
        cx.spawn(async move |this, cx| {
            let r = work.await;
            let _ = this.update(cx, |ws, cx| {
                ws.places.update(cx, |p, cx| p.refresh_kde(cx));
                if let Err(e) = r {
                    log::warn!("KDE Connect unmount: {e:#}");
                    crate::ops::alert_box(t!("Couldn't unmount the device").to_string(), format!("{e:#}"), win, cx);
                }
            });
        })
        .detach();
    }

    /// Rings the device through KDE Connect's Find My Phone plugin.
    pub(super) fn kde_ring_device(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dev) = self.places.read(cx).kde_devices.iter().find(|d| d.id == id).cloned() else { return };
        if !dev.can_ring || !dev.reachable {
            return;
        }
        let win = window.window_handle();
        let id = dev.id;
        let work = cx.background_spawn(async move { rf_linux::kdeconnect::ring(&id) });
        cx.spawn(async move |this, cx| {
            let r = work.await;
            if let Err(e) = r {
                log::warn!("KDE Connect ring: {e:#}");
                let _ = this.update(cx, |_, cx| {
                    crate::ops::alert_box(t!("Couldn't ring the device").to_string(), format!("{e:#}"), win, cx);
                });
            }
        })
        .detach();
    }

    /// Shares files dropped on a device's sidebar row (or a pin inside one) with the device.
    pub(super) fn kde_share_files(&mut self, id: &str, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let Some(dev) = self.places.read(cx).kde_devices.iter().find(|d| d.id == id).cloned() else { return };
        let win = window.window_handle();
        if !dev.reachable {
            crate::ops::alert_box(t!("Can't share files").to_string(), t!("The device is offline.").to_string(), win, cx);
            return;
        }
        if !dev.can_share {
            crate::ops::alert_box(t!("Can't share files").to_string(), t!("The Share plugin is off for this device.").to_string(), win, cx);
            return;
        }
        let id = dev.id;
        let work = cx.background_spawn(async move { rf_linux::kdeconnect::share(&id, &paths) });
        cx.spawn(async move |this, cx| {
            let r = work.await;
            if let Err(e) = r {
                log::warn!("KDE Connect share: {e:#}");
                let _ = this.update(cx, |_, cx| {
                    crate::ops::alert_box(t!("Couldn't share the files").to_string(), format!("{e:#}"), win, cx);
                });
            }
        })
        .detach();
    }
}
