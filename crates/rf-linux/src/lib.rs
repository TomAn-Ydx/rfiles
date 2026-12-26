//! rf-linux: rfiles' platform layer (files, drives, trash, icons, thumbnails, the desktop).
//! It began as a copy of upstream's Windows layer (rf-win) with the same modules and
//! functions; the Windows-only ones are being removed (see docs/LINUX_PORT.md).
//!
//! Every function here may block (disk, network, shell extensions). Never call them on the UI thread.

/// Stands in for Windows handles (HWND and friends) in signatures kept from rf-win.
pub type Opaque = isize;

/// Screen rectangle with the same field names as Windows' `RECT`, so rf-app can build one
/// the same way on both platforms.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
pub mod accent;
pub mod apps;
pub mod cert;
pub mod clipboard;
pub mod complete;
pub mod content_search;
pub mod convert;
pub mod convert_audio;
pub mod convert_documents;
pub mod ctxmenu;
pub mod default_fm;
pub mod dialogs;
pub mod diskusage;
pub mod duplicates;
pub mod dnd;
pub mod dnd_mods;
pub mod drives;
pub mod format;
pub mod encoding;
pub mod fastcopy;
pub mod fastdelete;
pub mod fileops;
pub mod foldersize;
pub mod sysparams;
pub mod git;
pub mod hash;
pub mod apppkg;
pub mod elf;
pub mod design;
pub mod devices;
pub mod journal;
pub mod kdeconnect;
pub mod known;
pub mod keys;
pub mod look;
pub mod listing;
pub mod locale_time;
pub mod localized;
pub mod network;
pub mod sound;
pub mod pe;
pub mod private_tmp;
pub mod fileactions;
pub mod file_chooser;
pub mod fileinfo;
/// Linux only: org.freedesktop.FileManager1 ("Show in folder") while we are the default.
pub mod fm_service;
pub mod udisks;
pub mod usershare;
pub mod indexer;
pub mod nameindex;
pub mod remote;
pub mod folder_custom;
pub mod perms;
pub mod sandbox;
pub mod props;
pub mod recycle;
pub mod search;
pub mod servicemenus;
pub mod shell;
pub mod single_instance;
pub mod sta;
pub mod global_shortcuts;
pub mod taskbar_progress;
pub mod templates;
pub mod terminal;
pub mod rotate;
pub mod thumbs;
/// Linux only: running command-line tools.
pub mod tool;
/// Updates from GitHub Releases.
pub mod update;
pub mod tray;
pub mod watch;
pub mod window;
pub mod volume;
pub mod wide;
pub mod xdg_apps;
pub mod xdg_icons;
pub mod xdg_thumbs;

/// A file time in Unix milliseconds. A time before 1970 is negative, a real date; 0 stands for no time.
pub(crate) fn time_ms(t: std::io::Result<std::time::SystemTime>) -> i64 {
    match t {
        Ok(t) => match t.duration_since(std::time::UNIX_EPOCH) {
            Ok(d) => d.as_millis() as i64,
            Err(before) => -(before.duration().as_millis() as i64),
        },
        Err(_) => 0,
    }
}
pub use drives::{Drive, DriveKind, list_drives};
pub use known::{KnownFolder, known_folders};
pub use listing::{ListError, list_dir, stat_entry};

/// Milliseconds since this process was created (start-up timing): `/proc/self/stat`'s start
/// time (clock ticks after boot) against the boot clock.
pub fn process_age_ms() -> u64 {
    let Ok(stat) = std::fs::read_to_string("/proc/self/stat") else { return 0 };
    // the command name may hold spaces and parentheses: fields count from the last ')'
    let Some(start) = stat.rsplit_once(')').and_then(|(_, rest)| rest.split_whitespace().nth(19)).and_then(|f| f.parse::<u64>().ok()) else {
        return 0;
    };
    // SAFETY: plain calls filling a local struct
    let (ticks, now) = unsafe {
        let mut ts: libc::timespec = std::mem::zeroed();
        libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut ts);
        (libc::sysconf(libc::_SC_CLK_TCK).max(1) as u64, ts.tv_sec as u64 * 1000 + ts.tv_nsec as u64 / 1_000_000)
    };
    now.saturating_sub(start * 1000 / ticks)
}

#[cfg(test)]
mod tests {
    #[test]
    fn process_age_is_plausible() {
        let a = super::process_age_ms();
        assert!(a > 0 && a < 3_600_000, "{a} ms");
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(super::process_age_ms() >= a + 40);
    }

    #[test]
    fn a_time_before_1970_is_a_negative_date() {
        use std::time::{Duration, UNIX_EPOCH};
        let dir = std::env::temp_dir().join(format!("rf-linux-1965-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("old.txt");
        std::fs::write(&f, b"x").unwrap();
        // 1965-06-15 12:00 UTC
        let t = UNIX_EPOCH - Duration::from_secs(143_467_200);
        std::fs::File::options().write(true).open(&f).unwrap().set_modified(t).unwrap();
        assert_eq!(super::time_ms(std::fs::metadata(&f).and_then(|m| m.modified())), -143_467_200_000);
        assert_eq!(super::time_ms(Ok(UNIX_EPOCH + Duration::from_millis(1500))), 1500);
        assert_eq!(super::time_ms(Err(std::io::Error::other("no time"))), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
