//! The "Format…" dialog for external drives: the questions Windows asks before erasing a
//! stick — file system, allocation unit, volume label, quick format — on top of
//! [`rf_linux::format`]'s command. The safeguards live here and in the menu that opens it:
//! only removable drives are offered, the device and its size are repeated in the text, the
//! button is a danger one, and `pkexec`'s password prompt is a second confirmation at the
//! system level.

use std::path::PathBuf;
use std::rc::Rc;

use futures::StreamExt as _;
use gpui_kit::*;

use crate::{prompt, t};
use rf_linux::format::{self, Fs, Unit};

/// The allocation-unit choices of a file system as option labels; Btrfs fixes its own.
fn unit_options(fs: Fs) -> Vec<SharedString> {
    let u: Vec<SharedString> = fs.units().into_iter().map(|(label, _)| label.into()).collect();
    if u.is_empty() {
        vec![t!("Chosen by Btrfs").into()]
    } else {
        u
    }
}

/// Opens the format dialog for the removable device `device` (`/dev/sdb1`, shown as `name`,
/// `total` bytes).
pub fn open(device: PathBuf, name: String, total: u64, window: &mut Window, cx: &mut App) {
    let fss: Vec<Fs> = Fs::ALL.into_iter().filter(|f| f.tool().is_some()).collect();
    if fss.is_empty() {
        prompt::show(
            t!("No format tool installed"),
            Some(t!("rfiles formats with a mkfs tool per file system: dosfstools (FAT32), ntfs-3g (NTFS), exfatprogs (exFAT), btrfs-progs (Btrfs). Install one and try again.").to_string()),
            None,
            vec![prompt::Button::cancel()],
            window,
            cx,
        );
        return;
    }
    let fs_ix = Rc::new(std::cell::Cell::new(0));
    let unit_ix = Rc::new(std::cell::Cell::new(0));
    let quick = Rc::new(std::cell::Cell::new(true));
    // Button handlers run inside the dialog's own update: reading or updating the entity
    // from there panics (gpui: no nested lease). The busy state therefore travels through
    // this flag instead of through the entity.
    let busy = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));

    // changing the file system swaps the allocation-unit choices with it
    let on_fs_change = {
        let (unit_ix, fss) = (unit_ix.clone(), fss.clone());
        Rc::new(move |ix: usize, window: &mut Window, cx: &mut App| {
            unit_ix.set(0);
            // the choice fires inside the dialog's own listener: updating the entity right
            // here would nest an update into itself (gpui panics), so swap the unit
            // choices one update later
            let dlg = prompt::current(window, cx);
            let opts = unit_options(fss[ix]);
            cx.defer(move |cx| {
                if let Some(dlg) = dlg {
                    dlg.update(cx, |v, cx| {
                        v.set_options(1, opts);
                        cx.notify();
                    });
                }
            });
        })
    };

    let choices = vec![
        prompt::Choice { label: t!("File system").into(), options: fss.iter().map(|f| f.name().into()).collect(), selected: fs_ix.clone(), on_change: Some(on_fs_change) },
        prompt::Choice { label: t!("Allocation unit").into(), options: unit_options(fss[0]), selected: unit_ix.clone(), on_change: None },
    ];
    let checks = vec![prompt::Check::new(t!("Quick format"), true)];
    let message = t!("This erases everything on {name} ({size}) and cannot be undone.", name = name, size = rf_core::format::size(total));

    let format_btn = {
        let (device, fss, fs_ix, unit_ix, quick, busy) = (device.clone(), fss.clone(), fs_ix.clone(), unit_ix.clone(), quick.clone(), busy.clone());
        prompt::Button::new(t!("Format"), prompt::Kind::Danger, move |label, window, cx| {
            let Some(dlg) = prompt::current(window, cx) else { return Ok(()) };
            // a format that is still running must not start a second one
            if busy.load(std::sync::atomic::Ordering::Relaxed) {
                return Ok(());
            }
            let fs = fss[fs_ix.get()];
            let unit = fs.units().get(unit_ix.get()).map(|(_, u)| *u).unwrap_or(Unit::Default);
            let label = label.unwrap_or_default();
            let quick = quick.get();
            busy.store(true, std::sync::atomic::Ordering::Relaxed);
            let weak = dlg.downgrade();
            let weak_progress = dlg.downgrade();
            let dev = device.clone();
            let base = t!("Erasing {device}…", device = device.display());
            // the button fires inside the dialog's own listener: mark it busy one update
            // later, or the nested update panics (same trap as the file-system choice)
            cx.defer({
                let dlg = dlg.clone();
                let base = base.clone();
                move |cx| {
                    let _ = dlg.update(cx, |v, cx| {
                        v.start(&base);
                        cx.notify();
                    });
                }
            });
            // the format runs off the UI thread; its progress flows back through a channel
            let (tx, mut rx) = futures::channel::mpsc::unbounded::<rf_linux::format::Progress>();
            let work = cx.background_spawn(async move {
                format::format_with_progress(fs, &dev, &label, unit, quick, move |p| {
                    let _ = tx.unbounded_send(p);
                })
            });
            cx.spawn(async move |cx| {
                while let Some(p) = rx.next().await {
                    let (frac, status) = match p {
                        rf_linux::format::Progress::ZeroFill { done, total } if total > 0 => {
                            let f = (done as f64 / total as f64).clamp(0.0, 1.0);
                            (f, format!("{base} {}%", (f * 100.0).round() as u32))
                        }
                        rf_linux::format::Progress::ZeroFill { .. } => (0.0, base.clone()),
                        rf_linux::format::Progress::Making => (1.0, t!("Creating the file system").to_string()),
                    };
                    let _ = weak_progress.update(cx, |v, cx| {
                        // a late tick must not paint a bar over the finished result
                        if v.is_busy() {
                            v.tick(&status, frac as f32);
                            cx.notify();
                        }
                    });
                }
            })
            .detach();
            let busy_done = busy.clone();
            cx.spawn(async move |cx| {
                let result = work.await;
                busy_done.store(false, std::sync::atomic::Ordering::Relaxed);
                let _ = weak.update(cx, |v, cx| {
                    match result {
                        Ok(()) => v.done(&t!("Format complete")),
                        Err(e) => v.failed(&format!("{e:#}")),
                    }
                    cx.notify();
                });
            })
            .detach();
            Ok(())
        })
        .keep_open()
    };

    prompt::show_checked(
        t!("Format {name}", name = name),
        Some(message),
        Some((String::new(), t!("Volume label (optional)").to_string())),
        choices,
        checks,
        // the close button refuses while a format runs, so its outcome can't be missed
        vec![
            prompt::Button::new(t!("Close"), prompt::Kind::Normal, {
                let busy_close = busy.clone();
                move |_, _, _| {
                    if busy_close.load(std::sync::atomic::Ordering::Relaxed) {
                        return Err(t!("The format is still running — wait for it to finish.").to_string());
                    }
                    Ok(())
                }
            }),
            format_btn,
        ],
        window,
        cx,
    );
    // file systems whose tool is missing are absent from the dropdown; say why
    let missing: Vec<String> = Fs::ALL.iter().copied().filter(|f| f.tool().is_none()).map(|f| format!("{} ({})", f.name(), f.package())).collect();
    if !missing.is_empty() {
        if let Some(dlg) = prompt::current(window, cx) {
            let hint = t!("Not installed: {list}", list = missing.join(", "));
            dlg.update(cx, |v, cx| {
                v.done(&hint);
                cx.notify();
            });
        }
    }
}