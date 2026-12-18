//! Formatting removable drives: FAT32, NTFS, exFAT and Btrfs.
//!
//! Formatting erases a device, so the dialog that opens this (workspace.rs) carries the
//! safeguards: only removable drives are offered, the device and its size are repeated, and
//! the only way to the disk is the Format button — after which `pkexec` asks for the
//! desktop password, a second confirmation at the system level.
//!
//! Everything here blocks (a full format zero-fills the whole device): call off the UI thread.

use std::path::{Path, PathBuf};
use std::io::BufRead as _;

use anyhow::{Context as _, anyhow, bail};

/// A file system rfiles can create on a drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fs {
    Fat32,
    Ntfs,
    ExFat,
    Btrfs,
}

impl Fs {
    /// In the order the dialog lists them.
    pub const ALL: [Fs; 4] = [Fs::Fat32, Fs::Ntfs, Fs::ExFat, Fs::Btrfs];

    /// The name the dialog shows.
    pub fn name(self) -> &'static str {
        match self {
            Fs::Fat32 => "FAT32",
            Fs::Ntfs => "NTFS",
            Fs::ExFat => "exFAT",
            Fs::Btrfs => "Btrfs",
        }
    }

    /// The mkfs tool that makes this file system, when it is installed.
    pub fn tool(self) -> Option<&'static str> {
        let t = match self {
            Fs::Fat32 => "mkfs.fat",
            Fs::Ntfs => "mkfs.ntfs",
            Fs::ExFat => "mkfs.exfat",
            Fs::Btrfs => "mkfs.btrfs",
        };
        have(t).then_some(t)
    }

    /// The allocation-unit choices for the dialog, in dropdown order. Empty = the file system
    /// has no choice (Btrfs fixes its own).
    pub fn units(self) -> Vec<(&'static str, Unit)> {
        match self {
            Fs::Fat32 | Fs::Ntfs | Fs::ExFat => vec![
                ("Default", Unit::Default),
                ("4 KB", Unit::Bytes(4096)),
                ("8 KB", Unit::Bytes(8192)),
                ("16 KB", Unit::Bytes(16_384)),
                ("32 KB", Unit::Bytes(32_768)),
            ],
            Fs::Btrfs => Vec::new(),
        }
    }

    /// The package that provides the tool, for the dialog's "not installed" hint.
    pub fn package(self) -> &'static str {
        match self {
            Fs::Fat32 => "dosfstools",
            Fs::Ntfs => "ntfs-3g",
            Fs::ExFat => "exfatprogs",
            Fs::Btrfs => "btrfs-progs",
        }
    }

    /// The longest label the tool accepts.
    pub fn label_limit(self) -> usize {
        match self {
            Fs::Fat32 => 11,
            Fs::Ntfs => 32,
            Fs::ExFat => 128,
            Fs::Btrfs => 64,
        }
    }
}

/// Allocation unit: the tool's own default, or an exact size in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Default,
    Bytes(u64),
}

/// Whether this file system's mkfs tool has a quick format of its own (`mkfs.ntfs -Q`).
/// The others are always quick; a "full" format for them is a zero-fill first ([`format`]).
fn has_quick(fs: Fs) -> bool {
    matches!(fs, Fs::Ntfs)
}

/// The mkfs command line for a format. Pure — unit-tested without a disk in sight.
///
/// `quick = false` means a full format: for NTFS the tool's own slow path (no `-Q`), for the
/// others the caller zero-fills first (see [`format`]).
pub fn command(fs: Fs, device: &Path, label: &str, unit: Unit, quick: bool) -> anyhow::Result<Vec<String>> {
    let tool = fs.tool().ok_or_else(|| anyhow!("{} isn't installed; install the package that provides it first", fs.name()))?;
    let dev = device.to_string_lossy().into_owned();
    // labels longer than the tool accepts are cut to fit, like Windows' format dialog does
    let label: String = label.trim().chars().take(fs.label_limit()).collect();
    let mut c = vec![tool.to_string(), dev];
    match fs {
        Fs::Fat32 => {
            c.extend(["-F".to_string(), "32".to_string()]);
            if !label.is_empty() {
                c.extend(["-n".to_string(), label.clone()]);
            }
            if let Unit::Bytes(b) = unit {
                // mkfs.fat wants sectors per cluster (512-byte sectors), a power of two
                let s = b / 512;
                if !(1..=128).contains(&s) || !s.is_power_of_two() {
                    bail!("the allocation unit must be 512 B, 1 KB, 2 KB … up to 64 KB");
                }
                c.extend(["-s".to_string(), s.to_string()]);
            }
        }
        Fs::Ntfs => {
            if quick {
                c.push("-Q".to_string());
            }
            if !label.is_empty() {
                c.extend(["-L".to_string(), label.clone()]);
            }
            if let Unit::Bytes(b) = unit {
                if b < 512 || b > 64 * 1024 * 1024 || !b.is_power_of_two() {
                    bail!("the allocation unit must be 512 B … 64 MB and a power of two");
                }
                c.extend(["-c".to_string(), b.to_string()]);
            }
        }
        Fs::ExFat => {
            if !label.is_empty() {
                c.extend(["-L".to_string(), label.clone()]);
            }
            if let Unit::Bytes(b) = unit {
                if b < 512 || b > 32 * 1024 * 1024 || !b.is_power_of_two() {
                    bail!("the allocation unit must be 512 B … 32 MB and a power of two");
                }
                c.extend(["-c".to_string(), b.to_string()]);
            }
        }
        Fs::Btrfs => {
            if !label.is_empty() {
                c.extend(["-L".to_string(), label.clone()]);
            }
        }
    }
    Ok(c)
}

/// Progress while formatting: the zero-fill reports how many bytes are written, the mkfs
/// phase reports [`Progress::Making`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Progress {
    ZeroFill { done: u64, total: u64 },
    Making,
}

/// The marker line between the zero-fill and the mkfs command (see [`script`]).
const MKFS_MARKER: &str = "__rfiles_mkfs__";

/// The shell command pkexec runs. Pure — unit-tested. The zero-fill reports its progress on
/// stderr (merged into stdout with `status=progress`) and announces the mkfs phase with the
/// marker line, so the dialog can show a bar during the slow part.
pub fn script(fs: Fs, device: &Path, label: &str, unit: Unit, quick: bool) -> anyhow::Result<String> {
    let mut mkfs = command(fs, device, label, unit, quick)?;
    // run the tool by its full path: root's PATH under pkexec is not guaranteed to have it
    if let Some(path) = resolve(&mkfs[0]) {
        mkfs[0] = path.to_string_lossy().into_owned();
    }
    if !quick && !has_quick(fs) {
        Ok(format!(
            "dd if=/dev/zero of={} bs=4M conv=fsync status=progress 2>&1 && echo {} && {}",
            sq(&device.to_string_lossy()),
            MKFS_MARKER,
            shell_join(&mkfs)
        ))
    } else {
        Ok(shell_join(&mkfs))
    }
}

/// The bytes written so far according to a `dd status=progress` line, when it is one
/// ("67108864 bytes (67 MB, 64 MiB) copied, 3 s, 22.4 MB/s").
fn progress_line(line: &str) -> Option<u64> {
    let s = line.trim_start_matches('\r').trim_start();
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() || !s[digits.len()..].starts_with(" bytes") {
        return None;
    }
    digits.parse().ok()
}

/// The size of a block device: `/sys/class/block/<name>/size` in 512-byte units (stat on a
/// device node does not give it).
fn device_size(dev: &Path) -> u64 {
    let name = dev.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    std::fs::read_to_string(format!("/sys/class/block/{name}/size"))
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|n| n * 512)
        .or_else(|| std::fs::metadata(dev).ok().map(|m| m.len()))
        .unwrap_or(0)
}

/// Formats `device` as `fs`: unmounts its file systems first, then runs mkfs under `pkexec`,
/// whose desktop password prompt is the user's second confirmation. `quick = false` is the
/// slow "full" format. Blocks for the whole format.
pub fn format(fs: Fs, device: &Path, label: &str, unit: Unit, quick: bool) -> anyhow::Result<()> {
    format_with_progress(fs, device, label, unit, quick, |_| {})
}

/// [`format`], reporting progress (the zero-fill's bytes written, then the mkfs phase) through
/// `report` as it happens.
pub fn format_with_progress(fs: Fs, device: &Path, label: &str, unit: Unit, quick: bool, report: impl Fn(Progress) + Send + 'static) -> anyhow::Result<()> {
    if fs.tool().is_none() {
        bail!("{} isn't installed; install the package that provides it first", fs.name());
    }
    // a stick pulled out while the dialog was open: say so instead of failing obscurely later
    if !device.exists() {
        bail!("the drive was removed; connect it again to format it");
    }
    // encrypted partitions are refused: formatting the ciphertext is never what was meant
    if let Some(v) = crate::udisks::volumes().ok().and_then(|all| all.into_iter().find(|v| v.device == device)) {
        if v.locked {
            bail!("{} is encrypted (LUKS); unlock it before formatting", device.display());
        }
        // the partition must be free before mkfs writes to it
        crate::udisks::unmount_device(device)?;
    }
    let script = script(fs, device, label, unit, quick)?;
    let mut child = std::process::Command::new("pkexec").args(["/bin/sh", "-c", &script]).stdout(std::process::Stdio::piped()).spawn().context("could not start pkexec")?;
    let total = device_size(device);
    if let Some(out) = child.stdout.take() {
        for line in std::io::BufReader::new(out).lines() {
            match line {
                Ok(l) => {
                    if l.trim() == MKFS_MARKER {
                        report(Progress::Making);
                    } else if let Some(done) = progress_line(&l) {
                        report(Progress::ZeroFill { done, total });
                    }
                }
                Err(_) => break,
            }
        }
    }
    let st = child.wait().context("could not wait for pkexec")?;
    if !st.success() {
        // pulled out mid-format: the device node is gone, and that is the whole story
        if !device.exists() {
            bail!("the drive was removed during the format; the file system is incomplete");
        }
        bail!("the format did not finish (exit code {:?}); the drive may be in a mixed state", st.code());
    }
    Ok(())
}

/// Whether a "quick format" choice makes sense for this file system (Btrfs has none).
pub fn quick_format_available(fs: Fs) -> bool {
    !matches!(fs, Fs::Btrfs)
}

/// Single-quotes a string for `sh -c` (paths and labels may hold spaces).
fn sq(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn shell_join(args: &[String]) -> String {
    args.iter().map(|a| sq(a)).collect::<Vec<_>>().join(" ")
}

/// The directories a mkfs tool can live in. Desktop session PATHs often leave the sbin
/// directories out (login.defs' `ENV_PATH`), and Debian-style systems put the mkfs tools
/// there and nowhere else — so they are checked beside the PATH.
fn tool_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    dirs.extend(["/sbin", "/usr/sbin", "/usr/local/sbin"].iter().map(PathBuf::from));
    dirs
}

/// Where `bin` is installed, or `None` when it isn't.
fn resolve(bin: &str) -> Option<PathBuf> {
    tool_dirs().into_iter().map(|d| d.join(bin)).find(|p| p.is_file())
}

/// Whether a program is installed.
fn have(bin: &str) -> bool {
    resolve(bin).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d() -> &'static Path {
        Path::new("/dev/sdb1")
    }

    #[test]
    fn fat32_command() {
        // no label, default unit
        assert_eq!(command(Fs::Fat32, d(), "", Unit::Default, true).unwrap(), vec!["mkfs.fat", "/dev/sdb1", "-F", "32"]);
        // label cut to the 11 chars FAT allows, and a 4 KB unit = 8 sectors
        assert_eq!(
            command(Fs::Fat32, d(), "very long label", Unit::Bytes(4096), true).unwrap(),
            vec!["mkfs.fat", "/dev/sdb1", "-F", "32", "-n", "very long l", "-s", "8"]
        );
        // a unit that isn't a power-of-two sector count is refused
        assert!(command(Fs::Fat32, d(), "", Unit::Bytes(3000), true).is_err());
    }

    #[test]
    fn ntfs_command() {
        // quick format, label, 4 KB cluster
        assert_eq!(
            command(Fs::Ntfs, d(), "data", Unit::Bytes(4096), true).unwrap(),
            vec!["mkfs.ntfs", "/dev/sdb1", "-Q", "-L", "data", "-c", "4096"]
        );
        // a full format drops the -Q
        assert_eq!(command(Fs::Ntfs, d(), "", Unit::Default, false).unwrap(), vec!["mkfs.ntfs", "/dev/sdb1"]);
        // absurd clusters are refused
        assert!(command(Fs::Ntfs, d(), "", Unit::Bytes(3000), true).is_err());
    }

    #[test]
    fn exfat_and_btrfs_commands() {
        assert_eq!(command(Fs::ExFat, d(), "stick", Unit::Bytes(32_768), true).unwrap(), vec!["mkfs.exfat", "/dev/sdb1", "-L", "stick", "-c", "32768"]);
        assert_eq!(command(Fs::Btrfs, d(), "big", Unit::Default, true).unwrap(), vec!["mkfs.btrfs", "/dev/sdb1", "-L", "big"]);
        // Btrfs offers no allocation unit and no quick format
        assert!(Fs::Btrfs.units().is_empty());
        assert!(!quick_format_available(Fs::Btrfs));
        assert!(quick_format_available(Fs::Ntfs));
    }

    #[test]
    fn shell_quoting() {
        assert_eq!(sq("a b"), "'a b'");
        assert_eq!(sq("it's"), "'it'\\''s'");
    }

    #[test]
    fn dd_progress_lines_parse() {
        assert_eq!(progress_line("67108864 bytes (67 MB, 64 MiB) copied, 3 s, 22.4 MB/s"), Some(67_108_864));
        // dd separates its updates with carriage returns when not on a terminal
        assert_eq!(progress_line("\r123456 bytes (123 kB) copied, 0 s, 1.2 MB/s"), Some(123_456));
        // mkfs chatter and the marker are not progress
        assert_eq!(progress_line("__rfiles_mkfs__"), None);
        assert_eq!(progress_line("mkfs.fat 4.2 (2021-01-31)"), None);
        assert_eq!(progress_line(""), None);
    }

    #[test]
    fn full_format_zero_fills_and_quick_does_not() {
        let full = script(Fs::Fat32, d(), "x", Unit::Default, false).unwrap();
        assert!(full.contains("dd if=/dev/zero"), "{full}");
        assert!(full.contains("status=progress"), "{full}");
        assert!(full.contains(MKFS_MARKER), "{full}");
        assert!(full.contains("mkfs.fat"), "{full}");
        let quick = script(Fs::Fat32, d(), "x", Unit::Default, true).unwrap();
        assert!(!quick.contains("dd "), "{quick}");
        // NTFS's own full path needs no zero-fill
        let ntfs_full = script(Fs::Ntfs, d(), "", Unit::Default, false).unwrap();
        assert!(!ntfs_full.contains("dd "), "{ntfs_full}");
        assert!(!ntfs_full.contains("-Q"), "{ntfs_full}");
    }

    #[test]
    fn label_limits_match_the_tools() {
        assert_eq!(Fs::Fat32.label_limit(), 11);
        assert_eq!(Fs::Ntfs.label_limit(), 32);
    }
}