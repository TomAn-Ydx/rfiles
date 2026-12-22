//! Shell actions (open, properties). Each call initializes COM on the calling thread,
//! so run them on a worker thread — shell extensions can block for seconds.
// Generated from rf-win's public API by a one-off stub generator, then edited by hand.
// Functions return safe defaults until they get a Linux implementation.
use std::path::Path;
/// Initializes an STA on the current thread (idempotent; errors ignored when already initialized).
pub fn ensure_com() {}
/// Runs a launcher detached; a waiter thread reaps it so no zombie is left behind.
pub(crate) fn spawn_detached(cmd: &mut std::process::Command) -> std::io::Result<()> {
    use std::process::Stdio;
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Like [`spawn_detached`], but hands the process back instead of reaping it: the caller
/// watches it and reaps it by waiting (KIO's launcher exits promptly with the outcome).
pub(crate) fn spawn_tracked(cmd: &mut std::process::Command) -> std::io::Result<std::process::Child> {
    use std::process::Stdio;
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
}

/// KDE's own launcher (KIO's `kioclient exec`) when this system has one: the association,
/// `Exec=` parsing and D-Bus activation are then KDE's, exactly as in Dolphin — there is no
/// maintained Rust binding for `ApplicationLauncherJob`, shelling out to KIO is the
/// practical equivalent. Plasma 6 names it `kioclient` or `kioclient6`, Plasma 5
/// `kioclient5`; the first that exists wins. Cached: the name doesn't change mid-session.
pub fn kioclient() -> Option<&'static str> {
    static KL: std::sync::OnceLock<Option<&'static str>> = std::sync::OnceLock::new();
    *KL.get_or_init(|| ["kioclient6", "kioclient5", "kioclient"].into_iter().find(|n| crate::sandbox::in_path(n)))
}

/// `verb` None = open with the default app (`xdg-open`). "Open with" and the properties
/// dialog are Windows shell verbs: Phase 1 (`.desktop` files) and rfiles' own window.
fn exec(path: &Path, verb: Option<&str>, _args: Option<&str>) -> anyhow::Result<()> {
    match verb {
        None => {
            spawn_detached(crate::sandbox::launch("xdg-open").arg(path))
                .map_err(|e| anyhow::anyhow!("xdg-open: {e}"))
        }
        Some(v) => anyhow::bail!("rf-linux: the `{v}` verb is not implemented on Linux yet"),
    }
}
/// Opens a file with its default handler (same as double-click in Explorer).
///
/// With KIO on the system the job goes through `kioclient exec` — KDE's own launcher,
/// which resolves files, folders and URLs alike, and shows its own error box (carrying
/// rfiles' icon, via `--desktopfile`) when it cannot run the app. Otherwise a file goes
/// to the app rfiles finds for its type (the one Properties shows and sets), not through
/// `xdg-open`: outside GNOME and KDE that asks `file` for the type, which names an
/// MP4 `video/x-m4v`, an alias `xdg-mime` doesn't follow, so the default set for
/// `video/mp4` is passed over. Folders, URLs and types without an app still use `xdg-open`.
pub fn open(path: &Path) -> anyhow::Result<()> {
    match open_watched(path)? {
        Some(mut child) => {
            let path = path.to_path_buf();
            std::thread::spawn(move || {
                if let Ok(s) = child.wait() {
                    if !s.success() {
                        log::warn!("KIO could not launch {}: {s}", path.display());
                    }
                }
            });
            Ok(())
        }
        None => Ok(()),
    }
}

/// The program rfiles would run for `path` (the first word of the app's `Exec=`, or
/// `xdg-open` when no app is associated): lets the caller watch for the app's own
/// process starting, so the "Opening…" feedback covers the app's startup too.
pub fn app_prog(path: &Path) -> Option<String> {
    if let Some(app) = app_to_open(path) {
        let mut words = app.exec.split_whitespace();
        // Flatpak wrappers (`flatpak run … --command=loupe … org.gnome.Loupe`): the
        // process that matters is the one named after --command, not the wrapper
        if let Some(cmd) = words.clone().find(|w| w.starts_with("--command=")) {
            return Some(cmd["--command=".len()..].to_string());
        }
        return words.next().map(|w| w.to_string());
    }
    Some("xdg-open".into())
}

/// One `/proc` scan: is there a process whose command name or executable basename is
/// `name`, and (when `younger_than` is given) younger than that many seconds?
fn process_seen(name: &str, younger_than: Option<f64>) -> bool {
    let now = std::fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next().and_then(|v| v.parse::<f64>().ok()));
    let Some(now) = now else { return false };
    let Ok(rd) = std::fs::read_dir("/proc") else { return false };
    for entry in rd.flatten() {
        let pid = entry.file_name().to_string_lossy().to_string();
        if !pid.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        // stat: "<pid> (<comm>) <state> …"; comm may hold spaces/parens, so
        // split after the last ')'; starttime is field 22, i.e. index 19 after state
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else { continue };
        let Some((_, rest)) = stat.rsplit_once(')') else { continue };
        let Some(t) = rest.split_whitespace().nth(19) else { continue };
        let Ok(t) = t.parse::<f64>() else { continue };
        let start = t / 100.0;
        let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).map(|c| c.trim().to_string()).unwrap_or_default();
        let exe = std::fs::read_link(format!("/proc/{pid}/exe"))
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
            .unwrap_or_default();
        if (comm == name || exe == name) && younger_than.is_none_or(|y| now - start < y) {
            return true;
        }
    }
    false
}

/// The command name to scan `/proc` for: the basename of `prog` (or `prog` itself when
/// it is a bare name).
fn proc_name(prog: &str) -> String {
    Path::new(prog)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| prog.to_string())
}

/// Whether a process for `prog` (by command name or executable basename) started
/// after `started` (the click that launched it). Polls until `timeout`; false when
/// nothing shows up (the app never started, or runs where we cannot see it).
pub fn app_process_started(prog: &str, started: std::time::Instant, timeout: std::time::Duration) -> bool {
    let name = proc_name(prog);
    let deadline = std::time::Instant::now() + timeout;
    loop {
        // a match counts when the process is younger than the click (+1 s slack for
        // the gap between click and this scan)
        let younger_than = started.elapsed().as_secs_f64() + 1.0;
        if process_seen(&name, Some(younger_than)) {
            return true;
        }
        if std::time::Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
}

/// Whether a process for `prog` is running right now (any age).
pub fn app_process_running(prog: &str) -> bool {
    process_seen(&proc_name(prog), None)
}

/// What became of a launch once its process was looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchWatch {
    /// The app's process started and was still there after the settle beat.
    Started,
    /// No process for the app showed up before the timeout.
    NotStarted,
    /// The app's process started but died within the settle beat: it could not
    /// bring itself up (a missing library, a failed GUI init, …).
    Exited,
}

/// Watches the app a launch should have started: waits for its process to show up
/// (`start_timeout`), then gives it `settle` to prove it stayed up — an app that
/// dies right after spawning is a failed launch, not a silent success.
pub fn watch_app(prog: &str, click: std::time::Instant, start_timeout: std::time::Duration, settle: std::time::Duration) -> LaunchWatch {
    if !app_process_started(prog, click, start_timeout) {
        return LaunchWatch::NotStarted;
    }
    std::thread::sleep(settle);
    if app_process_running(prog) {
        LaunchWatch::Started
    } else {
        LaunchWatch::Exited
    }
}

/// [`open`], but with KIO's launcher process handed back (`Some`) so the caller can keep
/// showing "opening…" until the launch is confirmed — `None` means there was nothing to
/// watch (no KIO: the app was spawned directly and owns its own lifetime).
pub fn open_watched(path: &Path) -> anyhow::Result<Option<std::process::Child>> {
    if let Some(kl) = kioclient() {
        let mut cmd = crate::sandbox::launch(kl);
        // `--desktopfile rfiles`: without it KIO's error box wears a placeholder
        // letter icon; with it the box carries rfiles' own icon.
        cmd.args(["--noninteractive", "--desktopfile", "rfiles", "exec"]).arg(path);
        match spawn_tracked(&mut cmd) {
            Ok(child) => return Ok(Some(child)),
            // the launcher itself could not start (removed mid-session?): fall back
            Err(e) => log::warn!("{kl}: {e}"),
        }
    }
    if let Some(app) = app_to_open(path) {
        crate::xdg_apps::launch(app, &[path.to_path_buf()])?;
        return Ok(None);
    }
    exec(path, None, None)?;
    Ok(None)
}

fn app_to_open(path: &Path) -> Option<&'static crate::xdg_apps::App> {
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return None;
    }
    let mime = crate::xdg_apps::mime_for_path(path);
    if mime == "application/octet-stream" {
        return None;
    }
    crate::xdg_apps::default_app(&mime)
}
/// The desktop's own file chooser (the portal), for picking a picture from outside the icon
/// themes; `None` when the chooser was cancelled or is unavailable.
pub fn choose_file() -> Option<std::path::PathBuf> {
    use ashpd::desktop::file_chooser::OpenFileRequest;
    let request = futures::executor::block_on(OpenFileRequest::default().send()).ok()?;
    let selected = request.response().ok()?;
    let uri = selected.uris().first()?.as_str();
    // "file:///home/tim/a%20b.png": the scheme and any host off, the escapes decoded
    let rest = uri.strip_prefix("file://").unwrap_or(uri);
    let rest = match rest.find('/') {
        Some(i) if !rest.starts_with('/') => &rest[i..],
        _ => rest,
    };
    let bytes = rest.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    Some(std::path::PathBuf::from(String::from_utf8_lossy(&out).into_owned()))
}

/// Shows the shell "Open with" dialog.
///
/// Linux: the desktop's own app chooser through the xdg-desktop-portal (`OpenURI` with
/// `ask`), which GNOME, KDE and the GTK portal used on wlroots / Hyprland provide. Blocks
/// until the portal has taken the request (not until the user has chosen).
pub fn open_with(path: &Path) -> anyhow::Result<()> {
    use ashpd::desktop::open_uri::OpenFileRequest;
    let file = std::fs::File::open(path)?;
    futures::executor::block_on(async { OpenFileRequest::default().ask(true).send_file(&file).await })
        .map(|_| ())
        .map_err(|e| anyhow::anyhow!("the desktop's app chooser isn't available ({e})"))
}
/// Shows the Windows properties dialog for the item.
pub fn properties(path: &Path) -> anyhow::Result<()> {
    exec(path, Some("properties"), None)
}
/// Yes/No warning box owned by `owner` (call on the STA shell thread). True on "Yes".
pub fn confirm(_owner: crate::Opaque, _title: &str, _text: &str) -> bool {
    false
}
/// Information box owned by `owner` (call on the STA shell thread).
pub fn alert(_owner: crate::Opaque, _title: &str, _text: &str) {}
/// `shell:Downloads`, `shell:startup`, `shell:sendto`… → file-system path (None for virtual
/// folders like `shell:RecycleBinFolder`). Blocking (shell namespace): off the UI thread.
pub fn resolve_shell_path(_s: &str) -> Option<std::path::PathBuf> {
    None
}
/// No "There is no disk in the drive" / "Insert a disk" system boxes when touching an empty
/// card reader or an ejected disc: such calls just fail (and the app shows "drive not ready").
/// Process-wide; call once at startup.
pub fn suppress_critical_error_dialogs() {}
/// Tells the shell (Explorer windows, desktop, file dialogs) that `dir`'s contents changed,
/// the way the shell's own copy engine does when it finishes.
pub fn notify_updated(_dir: &std::path::Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    /// A private copy of `sleep`, named per test: the settle scan looks for any process
    /// of that name, so parallel tests must not see each other's processes.
    fn unique_sleep(tag: &str) -> std::path::PathBuf {
        let dst = std::env::temp_dir().join(format!("rfiles-watch-{tag}-{}", std::process::id()));
        std::fs::copy("/usr/bin/sleep", &dst).expect("copy sleep for the watch tests");
        dst
    }

    #[test]
    fn watch_app_sees_a_short_lived_process() {
        // the process starts, is caught by the first polls, and dies before the
        // settle beat is over: the watch must report it, not a silent success
        let prog = unique_sleep("short");
        let click = std::time::Instant::now();
        std::process::Command::new(&prog).arg("0.4").spawn().unwrap();
        assert_eq!(
            watch_app(prog.to_str().unwrap(), click, std::time::Duration::from_secs(2), std::time::Duration::from_millis(500)),
            LaunchWatch::Exited
        );
        let _ = std::fs::remove_file(&prog);
    }

    #[test]
    fn watch_app_reports_an_app_that_never_starts() {
        let click = std::time::Instant::now();
        assert_eq!(
            watch_app("rfiles-no-such-app-xyz", click, std::time::Duration::from_millis(600), std::time::Duration::from_millis(100)),
            LaunchWatch::NotStarted
        );
    }

    #[test]
    fn watch_app_reports_a_staying_app() {
        // outlives the settle beat (it dies on its own after 3 s)
        let prog = unique_sleep("staying");
        let click = std::time::Instant::now();
        std::process::Command::new(&prog).arg("3").spawn().unwrap();
        assert_eq!(
            watch_app(prog.to_str().unwrap(), click, std::time::Duration::from_secs(2), std::time::Duration::from_millis(200)),
            LaunchWatch::Started
        );
        let _ = std::fs::remove_file(&prog);
    }
}
